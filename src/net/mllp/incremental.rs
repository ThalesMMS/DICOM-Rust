use super::{CARRIAGE_RETURN as CR, END_BLOCK as END, START_BLOCK as START};
use std::collections::VecDeque;
use std::fmt;
use std::sync::{
    Condvar, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub message: usize,
    pub bytes: usize,
    pub pending: usize,
    pub junk: usize,
    pub idle: u64,
    pub recover: bool,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            message: 16 << 20,
            bytes: 32 << 20,
            pending: 64,
            junk: 4096,
            idle: 60,
            recover: false,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Configuration,
    Message,
    Capacity,
    Pending,
    Junk,
    Nested,
    Trailer,
    Truncated,
    Closed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub reason: Reason,
    pub offset: usize,
}
impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MLLP {:?} at byte {}", self.reason, self.offset)
    }
}
impl std::error::Error for Failure {}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loss {
    pub reason: Reason,
    pub offset: usize,
    pub bytes: usize,
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub bytes: usize,
    pub frames: usize,
    pub junk: usize,
    pub dropped: usize,
    pub losses: Vec<Loss>,
}
#[derive(PartialEq, Eq)]
pub struct Frame {
    pub payload: Vec<u8>,
    pub sequence: usize,
    pub offset: usize,
    pub junk: usize,
    pub dropped: usize,
}
impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Frame")
            .field("sequence", &self.sequence)
            .field("offset", &self.offset)
            .field("bytes", &self.payload.len())
            .field("junk", &self.junk)
            .field("dropped", &self.dropped)
            .finish()
    }
}
#[derive(Clone, Copy, Default)]
enum State {
    #[default]
    Outside,
    Payload,
    Trailer,
    Discard(Reason),
    DiscardTrailer(Reason),
}
#[derive(Clone, Default)]
pub struct Decoder {
    policy: Limits,
    state: State,
    report: Report,
    start: usize,
    payload: Vec<u8>,
    junk: usize,
    dropped: usize,
    error: Option<Failure>,
    done: bool,
}
impl Decoder {
    pub fn new(policy: Limits) -> Self {
        Self {
            policy,
            ..Self::default()
        }
    }
    pub fn report(&self) -> &Report {
        &self.report
    }
    pub fn buffered(&self) -> usize {
        self.payload.len()
    }
    pub fn idle(&self, last: u64, now: u64) -> bool {
        now.checked_sub(last).is_some_and(|n| n >= self.policy.idle)
    }
    fn lose(&mut self, reason: Reason, end: usize) {
        let bytes = end - self.start;
        self.report.dropped += bytes;
        self.dropped += bytes;
        if let Some(previous) = self.report.losses.last_mut()
            && previous.offset + previous.bytes == self.start
            && previous.reason == reason
        {
            previous.bytes += bytes;
        } else if self.report.losses.len() < 64 {
            self.report.losses.push(Loss {
                reason,
                offset: self.start,
                bytes,
            });
        }
        self.payload.clear();
        self.state = State::Outside;
    }
    fn reject(&mut self, reason: Reason) -> Failure {
        let e = Failure {
            reason,
            offset: self.report.bytes,
        };
        self.error = Some(e);
        self.payload.clear();
        e
    }
    pub fn feed(&mut self, input: &[u8]) -> Result<Vec<Frame>, Failure> {
        self.ingest(input, 0, 0, false)
    }
    fn ingest(
        &mut self,
        input: &[u8],
        mut retained: usize,
        pending: usize,
        queued: bool,
    ) -> Result<Vec<Frame>, Failure> {
        if let Some(e) = self.error {
            return Err(e);
        }
        if self.done {
            return Err(Failure {
                reason: Reason::Closed,
                offset: self.report.bytes,
            });
        }
        if self.policy.bytes == 0 || self.policy.pending == 0 {
            return Err(self.reject(Reason::Configuration));
        }
        let mut ready = Vec::new();
        for &byte in input {
            let offset = self.report.bytes;
            if byte == START {
                let loss = match self.state {
                    State::Outside => None,
                    State::Payload => Some(Reason::Nested),
                    State::Trailer => Some(Reason::Trailer),
                    State::Discard(reason) | State::DiscardTrailer(reason) => Some(reason),
                };
                if let Some(reason) = loss {
                    if !self.policy.recover {
                        return Err(self.reject(reason));
                    }
                    self.lose(reason, offset);
                }
                self.start = offset;
                self.state = State::Payload;
            } else {
                match self.state {
                    State::Outside => {
                        if self.junk >= self.policy.junk {
                            return Err(self.reject(Reason::Junk));
                        }
                        self.junk += 1;
                        self.report.junk += 1;
                    }
                    State::Payload if byte == END => self.state = State::Trailer,
                    State::Payload => {
                        let limit = if self.payload.len() >= self.policy.message {
                            Some(Reason::Message)
                        } else if self.payload.len() >= self.policy.bytes.saturating_sub(retained) {
                            Some(Reason::Capacity)
                        } else {
                            None
                        };
                        if let Some(reason) = limit {
                            if !self.policy.recover || (queued && reason == Reason::Capacity) {
                                return Err(self.reject(reason));
                            }
                            self.payload.clear();
                            self.state = State::Discard(reason);
                        } else {
                            self.payload.push(byte);
                        }
                    }
                    State::Trailer if byte == CR => {
                        if pending + ready.len()
                            >= if queued {
                                self.policy.pending
                            } else {
                                self.policy
                                    .pending
                                    .max(self.policy.bytes / std::mem::size_of::<Frame>())
                            }
                        {
                            return Err(self.reject(Reason::Pending));
                        }
                        retained += self.payload.len();
                        self.report.frames += 1;
                        ready.push(Frame {
                            payload: std::mem::take(&mut self.payload),
                            sequence: self.report.frames,
                            offset: self.start,
                            junk: std::mem::take(&mut self.junk),
                            dropped: std::mem::take(&mut self.dropped),
                        });
                        self.state = State::Outside;
                    }
                    State::Trailer => {
                        if !self.policy.recover {
                            return Err(self.reject(Reason::Trailer));
                        }
                        self.payload.clear();
                        self.state = if byte == END {
                            State::DiscardTrailer(Reason::Trailer)
                        } else {
                            State::Discard(Reason::Trailer)
                        };
                    }
                    State::DiscardTrailer(reason) if byte == CR => self.lose(reason, offset + 1),
                    State::Discard(reason) | State::DiscardTrailer(reason) => {
                        self.state = if byte == END {
                            State::DiscardTrailer(reason)
                        } else {
                            State::Discard(reason)
                        };
                    }
                }
            }
            self.report.bytes += 1;
        }
        Ok(ready)
    }
    pub fn finish(&mut self) -> Result<&Report, Failure> {
        if let Some(e) = self.error {
            return Err(e);
        }
        self.done = true;
        match self.state {
            State::Outside => {}
            State::Discard(reason) | State::DiscardTrailer(reason) => {
                self.lose(reason, self.report.bytes)
            }
            _ if self.policy.recover => self.lose(Reason::Truncated, self.report.bytes),
            _ => return Err(self.reject(Reason::Truncated)),
        }
        Ok(&self.report)
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub report: Report,
    pub pending: usize,
    pub buffered: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Flow {
    Accepted(usize),
    Resume,
    Pause,
}
#[derive(Default)]
struct Inner {
    stream: Decoder,
    waiting: VecDeque<Frame>,
    delivered: VecDeque<usize>,
    retained: usize,
}
impl Inner {
    fn pending(&self) -> usize {
        self.waiting.len() + self.delivered.len()
    }
    fn full(&self) -> bool {
        self.pending() >= self.stream.policy.pending
            || self.retained + self.stream.buffered() >= self.stream.policy.bytes
    }
}
#[derive(Default)]
pub struct Queue {
    inner: Mutex<Inner>,
    available: Condvar,
}
impl Queue {
    pub fn new(policy: Limits) -> Self {
        Self {
            inner: Mutex::new(Inner {
                stream: Decoder::new(policy),
                ..Inner::default()
            }),
            available: Condvar::new(),
        }
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn stats(&self) -> Stats {
        let q = self.lock();
        Stats {
            report: q.stream.report.clone(),
            pending: q.pending(),
            buffered: q.retained + q.stream.buffered(),
        }
    }
    pub fn feed(&self, input: &[u8]) -> Result<Flow, Failure> {
        let mut q = self.lock();
        if !q.stream.done
            && q.stream.error.is_none()
            && q.pending() > 0
            && q.pending() >= q.stream.policy.pending
        {
            return Err(Failure {
                reason: Reason::Pending,
                offset: q.stream.report.bytes,
            });
        }
        let mut next = q.stream.clone();
        let ready = match next.ingest(input, q.retained, q.pending(), true) {
            Ok(v) => v,
            Err(e) if matches!(e.reason, Reason::Pending | Reason::Capacity) => return Err(e),
            Err(e) => {
                q.stream = next;
                self.available.notify_all();
                return Err(e);
            }
        };
        let n = ready.len();
        q.stream = next;
        q.retained += ready.iter().map(|f| f.payload.len()).sum::<usize>();
        q.waiting.extend(ready);
        if n != 0 {
            self.available.notify_all();
        }
        Ok(if q.full() {
            Flow::Pause
        } else {
            Flow::Accepted(n)
        })
    }
    pub fn receive(&self, cancel: &AtomicBool) -> Option<Frame> {
        let mut q = self.lock();
        while !cancel.load(Ordering::Acquire) {
            if let Some(frame) = q.waiting.pop_front() {
                q.delivered.push_back(frame.payload.len());
                return Some(frame);
            }
            if q.stream.done || q.stream.error.is_some() {
                break;
            }
            q = self
                .available
                .wait_timeout(q, Duration::from_millis(25))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        None
    }
    pub fn consumed(&self) -> Flow {
        let mut q = self.lock();
        if let Some(size) = q.delivered.pop_front() {
            q.retained -= size;
        }
        if q.full() { Flow::Pause } else { Flow::Resume }
    }
    pub fn close(&self) -> Result<Report, Failure> {
        let result = self.lock().stream.finish().cloned();
        self.available.notify_all();
        result
    }
    pub fn discard(&self) {
        let mut q = self.lock();
        let _ = q.stream.finish();
        q.delivered.clear();
        q.waiting.clear();
        q.retained = 0;
        self.available.notify_all();
    }
}
pub fn capture(payload: &[u8], preserve_damage: bool) -> Result<Vec<u8>, super::Error> {
    if !payload.is_empty() && !preserve_damage {
        super::validate_frame_payload(payload)?;
    }
    let mut out = Vec::with_capacity(payload.len() + 3);
    out.push(START);
    out.extend_from_slice(payload);
    out.extend_from_slice(&[END, CR]);
    Ok(out)
}
pub enum Outcome<'a> {
    Applied,
    Invalid,
    Rejected,
    Failed,
    Uncertain(&'a str),
}
impl Outcome<'_> {
    pub fn code(&self, policy: &crate::hl7::AckPolicy, commit: bool) -> Option<&'static str> {
        let code = match (commit && policy.enhanced(), self) {
            (true, Self::Applied) => "CA",
            (true, Self::Invalid) => "CR",
            (true, _) => "CE",
            (false, Self::Applied) => "AA",
            (false, Self::Invalid) => "AR",
            (false, _) => "AE",
        };
        policy.wants(code).then_some(code)
    }
    pub fn reply(
        &self,
        original: &crate::hl7::Message,
        commit: bool,
        missing: Option<&crate::hl7::ErrorLocation>,
    ) -> Result<Option<crate::hl7::Message>, crate::hl7::Error> {
        use crate::hl7::{self, AckOptions};
        let Some(code) = self.code(&hl7::read_ack_policy(original)?, commit) else {
            return Ok(None);
        };
        let mut options = AckOptions::default();
        if let Some(loc) = missing {
            options.error_location = loc.clone();
            options.error_code = hl7::ERROR_CODE_REQUIRED_FIELD_MISSING.to_owned();
        }
        let mut ack = hl7::new_ack(original, code, &options);
        if missing.is_some() && ack.segment("ERR").is_none() {
            let err = ack.add("ERR");
            err.set_field(
                3,
                hl7::components(&[&options.error_code, "Required field missing", "HL70357"]),
            );
            err.set_value(4, "W");
        }
        if matches!(ack.header().version.as_str(), "2.3" | "2.3.1" | "2.4")
            && let Some(err) = ack.segments.iter_mut().find(|s| s.name == "ERR")
        {
            let loc = &options.error_location;
            let mut legacy = hl7::components(&[
                &loc.segment,
                &loc.sequence.max(1).to_string(),
                &loc.field.to_string(),
            ]);
            legacy[0].push(err.field(3)[0].iter().map(|c| c[0].clone()).collect());
            err.fields = vec![legacy];
        }
        Ok(Some(ack))
    }
}
#[derive(Default, Clone, Copy)]
pub enum Retry {
    #[default]
    Never,
    Unsent,
    Idempotent,
}
#[derive(PartialEq, Eq)]
pub enum Advice {
    Stop,
    Retry,
    Reconcile(String),
}
impl fmt::Debug for Advice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stop => "stop",
            Self::Retry => "retry",
            Self::Reconcile(_) => "reconcile",
        })
    }
}
impl Retry {
    pub fn advise(self, request: &crate::hl7::Message, attempts: usize, unsent: bool) -> Advice {
        let header = request.header();
        let idempotent = matches!(header.message_type.code.as_str(), "ADT" | "ACK" | "QBP");
        if !unsent && !idempotent {
            return Advice::Reconcile(header.control_id);
        }
        if attempts >= 3 {
            return Advice::Stop;
        }
        match self {
            Self::Unsent if unsent => Advice::Retry,
            Self::Idempotent if idempotent => Advice::Retry,
            _ => Advice::Stop,
        }
    }
}
