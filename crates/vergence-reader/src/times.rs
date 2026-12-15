//! Where opening a document's time goes, for measuring (perception
//! milestone 1, step 4): with VERGENCE_FRAME_TIMES set, each stage is said
//! on stderr with the milliseconds since Reader started. Nothing otherwise.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ON: OnceLock<bool> = OnceLock::new();

/// Reader started (main): the time stages are counted from.
pub(crate) fn start() {
    START.get_or_init(Instant::now);
}

/// A stage reached.
pub(crate) fn mark(what: &str) {
    if *ON.get_or_init(|| std::env::var_os("VERGENCE_FRAME_TIMES").is_some()) {
        let ms = START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
        eprintln!("reader-times: {ms:8.1} ms  {what}");
    }
}
