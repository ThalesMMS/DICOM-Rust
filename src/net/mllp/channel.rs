pub use super::server::serve_local_for;
use super::{
    Reader,
    incremental::{Advice, Retry, capture},
};
use crate::hl7;
use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
pub fn bind_local(address: SocketAddr) -> std::io::Result<TcpListener> {
    if !address.ip().is_loopback() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    TcpListener::bind(address)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub waiting: usize,
    pub pending: usize,
    pub mismatched: usize,
    pub late: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultCode {
    Closed,
    Canceled,
    Invalid,
    Duplicate,
    Timeout,
    Mismatch,
    Suppressed,
    Ack(&'static str),
}
#[derive(Default)]
struct Inner {
    closed: bool,
    current: Option<String>,
    result: Option<ResultCode>,
    stats: Stats,
}
#[derive(Default)]
struct Shared {
    state: Mutex<Inner>,
    changed: Condvar,
}
impl Shared {
    fn dispatch(&self, ack: hl7::Acknowledgment) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.current.is_none() || s.result.is_some() {
            s.stats.late += 1;
        } else if s.current.as_deref() != Some(&ack.control_id) {
            s.stats.mismatched += 1;
        } else if let Some(code) = ["AA", "AE", "AR", "CA", "CE", "CR"]
            .into_iter()
            .find(|c| *c == ack.code)
        {
            s.result = Some(ResultCode::Ack(code));
            self.changed.notify_all();
        }
    }
    fn close(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        self.changed.notify_all();
    }
}
struct Input {
    socket: TcpStream,
    shared: Arc<Shared>,
}
impl Read for Input {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        loop {
            if self
                .shared
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closed
            {
                return Ok(0);
            }
            match self.socket.read(bytes) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }
}
pub struct Local {
    socket: TcpStream,
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Local {
    pub fn open(address: SocketAddr, timeout: Duration) -> std::io::Result<Self> {
        if !address.ip().is_loopback() {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        let socket = TcpStream::connect_timeout(&address, timeout)?;
        socket.set_write_timeout(Some(timeout))?;
        let receive = socket.try_clone()?;
        receive.set_read_timeout(Some(Duration::from_millis(100)))?;
        let shared = Arc::new(Shared::default());
        let mut reader = Reader::new(
            Input {
                socket: receive,
                shared: Arc::clone(&shared),
            },
            1 << 20,
        );
        let observer = Arc::clone(&shared);
        let worker = thread::Builder::new().spawn(move || {
            while let Ok(raw) = reader.read_frame() {
                let Ok(ack) = hl7::parse(&raw).and_then(|m| hl7::parse_acknowledgment(&m)) else {
                    break;
                };
                observer.dispatch(ack);
            }
            let _ = reader.r.socket.shutdown(Shutdown::Both);
            observer.close();
        })?;
        Ok(Self {
            socket,
            shared,
            worker: Some(worker),
        })
    }
    pub fn stats(&self) -> Stats {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stats
    }
    pub fn close(&self) {
        self.shared.close();
        let _ = self.socket.shutdown(Shutdown::Both);
    }
    pub fn send(
        &self,
        msg: &hl7::Message,
        timeout: Duration,
        cancel: &AtomicBool,
        retry: Retry,
        attempts: usize,
    ) -> ResultCode {
        let Ok(policy) = hl7::read_ack_policy(msg) else {
            return ResultCode::Invalid;
        };
        let id = msg.header().control_id;
        if timeout.is_zero() || id.is_empty() || attempts == 0 {
            return ResultCode::Invalid;
        }
        let Ok(raw) = msg.marshal_with_limit(1 << 20) else {
            return ResultCode::Invalid;
        };
        let Ok(wire) = capture(&raw, false) else {
            return ResultCode::Invalid;
        };
        let mut inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let capacity = Instant::now();
        while let Some(existing) = inner.current.as_ref() {
            if existing == &id {
                return ResultCode::Duplicate;
            }
            if inner.closed {
                return ResultCode::Closed;
            }
            if cancel.load(Ordering::Acquire) {
                return ResultCode::Canceled;
            }
            let left = timeout.saturating_sub(capacity.elapsed());
            if left.is_zero() {
                return ResultCode::Timeout;
            }
            inner.stats.waiting += 1;
            inner = self
                .shared
                .changed
                .wait_timeout(inner, left.min(Duration::from_millis(10)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
            inner.stats.waiting -= 1;
        }
        if inner.closed {
            return ResultCode::Closed;
        }
        if cancel.load(Ordering::Acquire) {
            return ResultCode::Canceled;
        }
        inner.current = Some(id);
        inner.stats.pending = 1;
        let mismatches = inner.stats.mismatched;
        let mut count = 0;
        let result = 'attempt: loop {
            count += 1;
            drop(inner);
            let sent = (&self.socket).write_all(&wire);
            inner = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if sent.is_err() {
                inner.closed = true;
                break ResultCode::Closed;
            }
            if policy.enhanced() && !["AA", "AE", "CA", "CE"].iter().any(|c| policy.wants(c)) {
                break ResultCode::Suppressed;
            }
            let start = Instant::now();
            loop {
                if let Some(result) = inner.result.take() {
                    break 'attempt result;
                }
                if inner.closed {
                    break 'attempt ResultCode::Closed;
                }
                if cancel.load(Ordering::Acquire) {
                    break 'attempt ResultCode::Canceled;
                }
                let left = timeout.saturating_sub(start.elapsed());
                if left.is_zero() {
                    if count < attempts && retry.advise(msg, count, false) == Advice::Retry {
                        continue 'attempt;
                    }
                    break 'attempt if inner.stats.mismatched > mismatches {
                        ResultCode::Mismatch
                    } else {
                        ResultCode::Timeout
                    };
                }
                inner = self
                    .shared
                    .changed
                    .wait_timeout(inner, left.min(Duration::from_millis(10)))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        inner.current = None;
        inner.stats.pending = 0;
        inner.result = None;
        self.shared.changed.notify_all();
        result
    }
}
impl Drop for Local {
    fn drop(&mut self) {
        self.close();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
pub fn serialized(handler: super::Handler, stop: Arc<super::Shutdown>) -> super::Handler {
    let gate = Mutex::new(());
    Arc::new(move |request| {
        let refused = || {
            Some(hl7::new_ack(
                &request.message,
                "AR",
                &hl7::AckOptions::default(),
            ))
        };
        let Ok(_permit) = gate.lock() else {
            return refused();
        };
        if stop.is_cancelled() {
            return refused();
        }
        handler(request)
    })
}
pub struct Reconnecting {
    address: SocketAddr,
    session: Option<Local>,
}
impl Reconnecting {
    pub fn open(address: SocketAddr, timeout: Duration) -> io::Result<Self> {
        Ok(Self {
            address,
            session: Some(Local::open(address, timeout)?),
        })
    }
    pub fn disconnected(&self) -> bool {
        self.session.as_ref().is_none_or(|s| {
            s.shared
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .closed
        })
    }
    pub fn send(
        &mut self,
        message: &hl7::Message,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> ResultCode {
        if cancel.load(Ordering::Acquire) {
            return ResultCode::Canceled;
        }
        if timeout.is_zero() {
            return ResultCode::Invalid;
        }
        let start = Instant::now();
        if self.disconnected() {
            self.session = Local::open(self.address, timeout).ok();
        }
        let Some(session) = self.session.as_ref() else {
            return ResultCode::Closed;
        };
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() {
            return ResultCode::Timeout;
        }
        session.send(message, left, cancel, Retry::Never, 1)
    }
    pub fn disconnect(self) {
        drop(self)
    }
}
