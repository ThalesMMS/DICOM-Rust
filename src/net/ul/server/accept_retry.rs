use super::super::association::Listener;
use super::super::conn::Ctx;
use std::time::Duration;
#[cfg(windows)]
pub(super) const FATAL_ACCEPT_ERRORS: &[i32] = &[10009, 10014, 10022, 10038, 10045, 10093];
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) const FATAL_ACCEPT_ERRORS: &[i32] = &[9, 14, 22, 88, 95];
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
pub(super) const FATAL_ACCEPT_ERRORS: &[i32] = &[9, 14, 22, 38, 102];
#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
pub(super) const FATAL_ACCEPT_ERRORS: &[i32] = &[];
pub(crate) fn accept_error_is_fatal(e: &std::io::Error) -> bool {
    e.raw_os_error()
        .is_some_and(|code| FATAL_ACCEPT_ERRORS.contains(&code))
}
const FIRST_DELAY: Duration = Duration::from_millis(5);
const MAX_DELAY: Duration = Duration::from_secs(1);
const STEP: Duration = Duration::from_millis(5);
#[derive(Debug, Default)]
pub(super) struct AcceptBackoff {
    next: Option<Duration>,
}
impl AcceptBackoff {
    pub(super) fn reset(&mut self) {
        self.next = None;
    }
    pub(super) fn advance(&mut self) -> Duration {
        let delay = self.next.unwrap_or(FIRST_DELAY);
        self.next = Some((delay * 2).min(MAX_DELAY));
        delay
    }
    pub(super) fn wait(&mut self, ctx: &Ctx, listener: &Listener) {
        let mut left = self.advance();
        while !left.is_zero() && ctx.err().is_none() && !listener.is_closed() {
            let step = left.min(STEP);
            std::thread::sleep(step);
            left -= step;
        }
    }
}
