//! Times of the launch for `.perf/bin/launch.mjs`, printed only when
//! `PERF_MARKS` is set.

use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

static STARTED: OnceLock<Instant> = OnceLock::new();

/// The first statement of `main`: every mark counts from here.
pub fn start() {
    if std::env::var_os("PERF_MARKS").is_some() {
        STARTED.get_or_init(Instant::now);
    }
}

pub fn mark(name: &str) {
    if let Some(started) = STARTED.get() {
        print(&format!("mark {name} {}", started.elapsed().as_micros()));
    }
}

/// The launch is over.
pub fn done() {
    if STARTED.get().is_some() {
        print("done");
    }
}

fn print(event: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "@perf {event}").and_then(|()| out.flush());
}
