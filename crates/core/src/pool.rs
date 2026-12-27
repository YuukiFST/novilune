use std::sync::OnceLock;

use rayon::{ThreadPool, ThreadPoolBuilder};

/// Work stealing nests recursive walks on one stack, so the default 2 MB is
/// not enough for a deep `node_modules`.
const STACK_BYTES: usize = 16 * 1024 * 1024;

/// Runs disk work away from the global rayon pool, which the app may be using.
pub(crate) fn run<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    static POOL: OnceLock<Option<ThreadPool>> = OnceLock::new();
    run_in(POOL.get_or_init(|| pool("novilune-io")).as_ref(), work)
}

/// Runs work that takes long on threads of its own: in the pool of [`run`], a
/// thread that waits for a short task would pick up a long one meanwhile. The
/// threads end with the work: it is done once per scan.
pub(crate) fn run_aside<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    run_in(pool("novilune-aside").as_ref(), work)
}

fn pool(name: &'static str) -> Option<ThreadPool> {
    ThreadPoolBuilder::new()
        .stack_size(STACK_BYTES)
        .thread_name(move |index| format!("{name}-{index}"))
        .build()
        .ok()
}

fn run_in<R: Send>(pool: Option<&ThreadPool>, work: impl FnOnce() -> R + Send) -> R {
    match pool {
        Some(pool) => pool.install(work),
        None => work(),
    }
}
