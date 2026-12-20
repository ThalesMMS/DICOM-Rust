use super::*;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
const COOLDOWN: Duration = Duration::from_secs(5);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Throttled,
    Transient,
    Neutral,
}
impl Outcome {
    pub fn status(code: i64) -> Self {
        match code {
            200..=299 => Self::Success,
            429 | 503 => Self::Throttled,
            408 | 425 | 500..=599 => Self::Transient,
            _ => Self::Neutral,
        }
    }
}
pub fn retry_delay(raw: &str, unix: i64) -> Option<Duration> {
    let raw = raw.trim();
    let seconds = if raw.bytes().all(|b| b.is_ascii_digit()) {
        raw.parse::<u64>().ok()?
    } else {
        let date = chrono::NaiveDateTime::parse_from_str(raw, "%a, %d %b %Y %H:%M:%S GMT").ok()?;
        date.and_utc().timestamp().saturating_sub(unix).max(0) as u64
    };
    Some(Duration::from_secs(seconds.min(60)))
}
#[derive(Default)]
struct Window {
    adaptive: bool,
    limit: usize,
    size: usize,
    occupied: usize,
    updated: Duration,
    resume: Duration,
    next_change: Duration,
    best: Option<Duration>,
    replies: usize,
    backoff: u64,
}
pub struct Pool {
    states: Mutex<HashMap<String, Window>>,
    now: Box<dyn Fn() -> Duration + Send + Sync>,
}
impl Default for Pool {
    fn default() -> Self {
        let epoch = Instant::now();
        Self::with_clock(move || epoch.elapsed())
    }
}
impl Pool {
    pub fn with_clock(now: impl Fn() -> Duration + Send + Sync + 'static) -> Self {
        Self {
            states: Mutex::default(),
            now: Box::new(now),
        }
    }
}
pub struct Gate<'a> {
    pub pool: &'a Pool,
    pub node: &'a str,
    pub limit: usize,
}
#[must_use]
pub struct Permit<'a> {
    pool: &'a Pool,
    node: &'a str,
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        if let Some(w) = self.pool.states.lock().unwrap().get_mut(self.node) {
            w.occupied = w.occupied.saturating_sub(1)
        }
    }
}
impl Gate<'_> {
    pub fn try_acquire(&self, mode: Mode) -> Option<Permit<'_>> {
        let mut states = self.pool.states.lock().unwrap();
        let w = states.entry(self.node.into()).or_default();
        let now = (self.pool.now)();
        let limit = self.limit.max(1);
        let adaptive = mode == Mode::Automatic;
        if w.limit == 0
            || adaptive != w.adaptive
            || (w.occupied == 0 && now.saturating_sub(w.updated) >= Duration::from_secs(300))
        {
            *w = Window {
                adaptive,
                size: limit,
                occupied: w.occupied,
                ..Default::default()
            };
        }
        w.limit = limit;
        w.size = if adaptive { w.size.min(limit) } else { limit };
        w.updated = now;
        if now < w.resume || w.occupied >= w.size {
            return None;
        }
        w.occupied += 1;
        Some(Permit {
            pool: self.pool,
            node: self.node,
        })
    }
    pub fn acquire(&self, ctx: &Ctx, mode: Mode) -> Result<Permit<'_>, Failure> {
        let mut delay = 0;
        loop {
            if let Some(reason) = sleep_context(ctx, delay) {
                return Err(context_request_error("", &reason).into());
            }
            if let Some(permit) = self.try_acquire(mode) {
                return Ok(permit);
            }
            delay = 10_000_000;
        }
    }
    pub fn pause(&self) -> Duration {
        let now = (self.pool.now)();
        self.pool
            .states
            .lock()
            .unwrap()
            .get(self.node)
            .map_or(Duration::ZERO, |w| w.resume.saturating_sub(now))
    }
    pub fn report(&self, outcome: Outcome, latency: Duration, retry_after: Option<&str>) -> usize {
        let mut states = self.pool.states.lock().unwrap();
        let Some(w) = states.get_mut(self.node) else {
            return 0;
        };
        if !w.adaptive {
            return 0;
        }
        let now = (self.pool.now)();
        w.updated = now;
        match outcome {
            Outcome::Transient | Outcome::Throttled => {
                if now >= w.next_change {
                    w.size = (w.size / 2).max(1);
                    w.next_change = now.saturating_add(COOLDOWN);
                }
                w.replies = 0;
                let delay = retry_after
                    .and_then(|s| retry_delay(s, chrono::Utc::now().timestamp()))
                    .unwrap_or_else(|| {
                        w.backoff = w.backoff.saturating_mul(2).clamp(1, 30);
                        Duration::from_secs(w.backoff)
                    });
                w.resume = w.resume.max(now.saturating_add(delay));
            }
            Outcome::Success => {
                w.backoff = 0;
                if latency > Duration::ZERO {
                    w.best = Some(w.best.map_or(latency, |t| t.min(latency)));
                }
                if now >= w.next_change {
                    if w.best.is_some_and(|t| latency > t.saturating_mul(4)) {
                        w.size = w.size.saturating_sub(1).max(1);
                        w.next_change = now.saturating_add(COOLDOWN);
                        w.replies = 0;
                    } else {
                        w.replies += 1;
                        if w.replies >= w.size {
                            w.size = w.size.saturating_add(1).min(w.limit);
                            w.replies = 0;
                        }
                    }
                }
            }
            Outcome::Neutral => {}
        }
        w.size
    }
}
impl Session {
    fn limited<T>(
        &self,
        gate: &Gate<'_>,
        ctx: &Ctx,
        mut send: impl FnMut() -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut remaining = 2;
        loop {
            let permit = gate.acquire(ctx, self.mode)?;
            let started = Instant::now();
            let result = send();
            let (outcome, retry) = match &result {
                Ok(_) => (Outcome::Success, None),
                Err(e) => (Outcome::status(e.status), e.retry_after.as_deref()),
            };
            gate.report(outcome, started.elapsed(), retry);
            drop(permit);
            if self.mode != Mode::Automatic
                || remaining == 0
                || !matches!(outcome, Outcome::Throttled | Outcome::Transient)
            {
                return result;
            }
            remaining -= 1;
        }
    }
    pub fn studies_limited(
        &self,
        gate: &Gate<'_>,
        ctx: &Ctx,
        params: &Values,
    ) -> Result<SearchPage, Failure> {
        self.limited(gate, ctx, || self.studies(ctx, params))
    }
    pub fn retrieve_limited(
        &self,
        gate: &Gate<'_>,
        ctx: &Ctx,
        study: &str,
        options: &RetrieveOptions,
        handle: &mut dyn FnMut(PartStream<'_>) -> Result<(), ClientError>,
    ) -> Result<(), Failure> {
        let mut delivered = false;
        self.limited(gate, ctx, || {
            if delivered {
                return Err(request_failure("partial retrieval cannot be replayed").into());
            }
            self.retrieve(ctx, study, options, &mut |part| {
                delivered = true;
                handle(part)
            })
        })
    }
}
