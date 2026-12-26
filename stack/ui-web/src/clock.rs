//! The time that the app's timers go by.
//!
//! Owns: the time since a fixed start, and how long the host should wait, in
//! whole milliseconds. Never absorbs: the timers, which are
//! `ui_state::timers`, or the wake-up itself, which is `ui.js`.

use std::cell::Cell;
use std::time::Duration;

thread_local! {
    static TOLD: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Takes the time in milliseconds since any fixed start. `ui.js` calls it with
/// `performance.now()` before each call that runs the app, because there is no
/// clock inside a WebAssembly module. A native host need not: without it, the
/// time is the system's own.
#[cfg_attr(target_arch = "wasm32", unsafe(no_mangle))]
pub extern "C" fn ui_clock(ms: f64) {
    if let Ok(now) = Duration::try_from_secs_f64(ms / 1000.0) {
        TOLD.set(Some(now));
    }
}

pub(crate) fn now() -> Duration {
    TOLD.get().unwrap_or_else(system)
}

#[cfg(target_arch = "wasm32")]
fn system() -> Duration {
    Duration::ZERO
}

#[cfg(not(target_arch = "wasm32"))]
fn system() -> Duration {
    use std::sync::LazyLock;
    use std::time::Instant;
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed()
}

/// `wait` as the host's timer takes it: rounded up, so that it is not early,
/// and at most the longest that `setTimeout` can wait. It asks again then.
pub(crate) fn whole_ms(wait: Duration) -> u64 {
    let part = u64::from(wait.subsec_nanos().div_ceil(1_000_000));
    wait.as_secs().saturating_mul(1000).saturating_add(part).min(i32::MAX as u64)
}
