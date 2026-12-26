use std::thread::{Builder, Scope, ScopedJoinHandle};
#[cfg(test)]
thread_local! {
    static LAUNCH_BUDGET: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub(super) fn limit_launches<T>(limit: usize, f: impl FnOnce() -> T) -> T {
    struct Reset(Option<usize>);
    impl Drop for Reset {
        fn drop(&mut self) {
            LAUNCH_BUDGET.set(self.0);
        }
    }
    let _reset = Reset(LAUNCH_BUDGET.replace(Some(limit)));
    let value = f();
    assert_eq!(LAUNCH_BUDGET.get(), Some(0));
    value
}
pub(super) fn helpers<'scope, T: Send + 'scope>(
    scope: &'scope Scope<'scope, '_>,
    threads: usize,
    work: impl Fn() -> T + Copy + Send + 'scope,
) -> Vec<ScopedJoinHandle<'scope, T>> {
    let mut workers = Vec::new();
    for _ in 1..threads {
        #[cfg(test)]
        if let Some(left) = LAUNCH_BUDGET.get() {
            if left == 0 {
                break;
            }
            LAUNCH_BUDGET.set(left.checked_sub(1));
        }
        match Builder::new().spawn_scoped(scope, work) {
            Ok(worker) => workers.push(worker),
            Err(_) => break,
        }
    }
    workers
}
pub(super) fn row_runs<T: Send>(
    grid: &mut [T],
    width: usize,
    threads: usize,
    work: impl Fn(usize, &mut [T]) + Sync,
) {
    let rows = grid.len().checked_div(width).unwrap_or(0);
    let threads = threads.min(rows);
    if threads <= 1 {
        work(0, grid);
        return;
    }
    let per = rows.div_ceil(threads);
    let mut runs = grid.chunks_mut(per.saturating_mul(width)).enumerate();
    let first = runs.next();
    let pending = std::sync::Mutex::new(runs);
    let drain = || loop {
        let next = pending.lock().unwrap_or_else(|e| e.into_inner()).next();
        let Some((k, run)) = next else { break };
        work(k.saturating_mul(per), run);
    };
    std::thread::scope(|scope| {
        let _workers = helpers(scope, threads, drain);
        if let Some((_, run)) = first {
            work(0, run);
        }
        drain();
    });
}
pub(super) fn each<T: Send>(items: &mut [T], threads: usize, work: impl Fn(usize, &mut T) + Sync) {
    row_runs(items, 1, threads, |first, run| {
        for (k, item) in run.iter_mut().enumerate() {
            work(first.saturating_add(k), item);
        }
    });
}
pub(super) fn worth(threads: usize, amount: usize, per_thread: usize) -> usize {
    threads
        .min(amount.checked_div(per_thread).unwrap_or(amount))
        .max(1)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refused_row_helpers_leave_no_gaps_or_duplicates() {
        for limit in [0, 1] {
            let mut grid = [0; 51];
            limit_launches(limit, || {
                row_runs(&mut grid, 3, 5, |first, run| {
                    for (i, v) in run.iter_mut().enumerate() {
                        *v += first * 3 + i + 1;
                    }
                })
            });
            assert_eq!(grid, std::array::from_fn(|i| i + 1));
        }
        for n in [0, 1] {
            let mut grid = [0; 8];
            let caller = std::thread::current().id();
            row_runs(&mut grid, 1, n, |first, run| {
                assert_eq!(first, 0);
                assert_eq!(std::thread::current().id(), caller);
                assert_eq!(run.len(), 8);
            });
        }
    }
}
