//! Where an app's start goes, for measuring (perception milestone 1): with
//! VERGENCE_FRAME_TIMES set, each stage of the toolkit's start is said on
//! stderr in milliseconds since the toolkit began (`run`), and at that
//! moment how old the process already was (the program's own start before
//! the toolkit: libraries loaded, its own setup). Nothing otherwise.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ON: OnceLock<bool> = OnceLock::new();

fn on() -> bool {
    *ON.get_or_init(|| std::env::var_os("VERGENCE_FRAME_TIMES").is_some())
}

/// The toolkit begins: the time stages are counted from.
pub(crate) fn begin() {
    START.get_or_init(Instant::now);
    if on() {
        let age = process_age_ms().map_or("?".to_string(), |ms| format!("{ms:.0}"));
        eprintln!("startup: {:>7.1} ms  the toolkit begins (the process {age} ms old)", 0.0);
    }
}

/// A stage reached.
pub(crate) fn mark(what: &str) {
    if on() {
        let ms = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
        eprintln!("startup: {ms:>7.1} ms  {what}");
    }
}

/// A stage said once only (the first of many: the first frame).
pub(crate) fn once(flag: &AtomicBool, what: &str) {
    if on() && !flag.swap(true, Ordering::Relaxed) {
        mark(what);
    }
}

/// How long ago the process began, from the kernel's start time and the
/// clock since boot (/proc: ticks of 1/100 s, so to 10 ms).
fn process_age_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after = &stat[stat.rfind(')')? + 2..];
    let start_ticks: f64 = after.split_whitespace().nth(19)?.parse().ok()?;
    let uptime: f64 = std::fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    Some((uptime - start_ticks / 100.0) * 1000.0)
}
