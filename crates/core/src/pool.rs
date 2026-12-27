use std::sync::OnceLock;

use rayon::{ThreadPool, ThreadPoolBuilder};

/// Work stealing nests recursive walks on one stack, so the default 2 MB is
/// not enough for a deep `node_modules`.
const STACK_BYTES: usize = 16 * 1024 * 1024;

/// Runs disk work away from the global rayon pool, which the app may be using.
pub(crate) fn run<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    run_in(&POOL, "novilune-io", work)
}

/// Runs work that takes long on threads of its own: in the pool of [`run`], a
/// thread that waits for a short task would pick up a long one meanwhile.
pub(crate) fn run_aside<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    run_in(&POOL, "novilune-aside", work)
}

fn run_in<R: Send>(
    pool: &OnceLock<Option<ThreadPool>>,
    name: &'static str,
    work: impl FnOnce() -> R + Send,
) -> R {
    let pool = pool.get_or_init(|| {
        ThreadPoolBuilder::new()
            .stack_size(STACK_BYTES)
            .thread_name(move |index| format!("{name}-{index}"))
            .build()
            .ok()
    });
    match pool {
        Some(pool) => pool.install(work),
        None => work(),
    }
}
