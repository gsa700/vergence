//! When pages draw: WPE's screen sync observer, ticking at the monitors' own
//! rate, so a page on a 120 Hz screen draws 120 frames a second.
//!
//! WPE's own observer waits for the kernel's vertical blank. It needs the
//! display device, which only the server may have; it finds the monitor by
//! its size in millimeters, which two may share; and on a screen of variable
//! refresh the blanks come slower the less is drawn, so a page would slow
//! itself down. With none, WebKit sleeps 16 ms between frames, 62.5 a second,
//! on every screen.
//!
//! The fastest monitor's rate is used: on a slower one the server's frame
//! events, one a drawn frame, hold the page back.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::ffi::{GPointer, GType};
use crate::platform::{lib, register, set_vfunc, vfunc_offset};

// WPEScreenSyncObserver's virtual functions, by their place in its class.
const START: usize = 0;
const STOP: usize = 1;
const SYNC: usize = 2;
/// The class: GObject's, the three functions, 8 pointers of padding.
const CLASS_SIZE: usize = vfunc_offset(3 + 8);

/// The rate when no monitor tells one.
const DEFAULT_MHZ: u32 = 60_000;

/// Ticks a thousand seconds.
static RATE_MHZ: AtomicU32 = AtomicU32::new(DEFAULT_MHZ);
/// Whether WebKit wants ticks now.
static WANTED: Mutex<bool> = Mutex::new(false);
static CHANGED: Condvar = Condvar::new();

/// The monitors' rate, in millihertz (0 or less: unknown); from the next tick.
pub(crate) fn set_rate(mhz: i32) {
    let mhz = u32::try_from(mhz).ok().filter(|&m| m > 0).unwrap_or(DEFAULT_MHZ);
    // Kept to what a monitor can be, whatever was told.
    RATE_MHZ.store(mhz.clamp(10_000, 1_000_000), Ordering::Relaxed);
}

/// The observer, made once and kept for the process; null where this WPE has
/// none or another class than ours expects (WebKit then keeps its own timer).
pub(crate) fn observer() -> GPointer {
    static OBSERVER: OnceLock<usize> = OnceLock::new();
    *OBSERVER.get_or_init(|| make().unwrap_or(0)) as GPointer
}

fn make() -> Option<usize> {
    let lib = lib();
    let get_type = lib.optional.wpe_screen_sync_observer_get_type?;
    // SAFETY: WPE's get_type takes nothing.
    let parent: GType = unsafe { get_type() };
    let t = register(lib, parent, "VergenceWebSyncObserver", CLASS_SIZE, class_init)
        .inspect_err(|e| eprintln!("vergence-web: pages keep to 60 frames a second: {e}"))
        .ok()?;
    // SAFETY: our type, no properties; the reference is kept for good.
    let observer = unsafe { (lib.g_object_new)(t, std::ptr::null::<std::ffi::c_char>()) } as usize;
    if observer == 0 {
        return None;
    }
    std::thread::Builder::new().name("page-frames".into()).spawn(move || ticks(observer)).ok()?;
    Some(observer)
}

unsafe extern "C" fn class_init(class: GPointer, _: GPointer) {
    // SAFETY: GObject calls this with our class, its size checked in register.
    unsafe {
        set_vfunc(class, START, start as *const ());
        set_vfunc(class, STOP, stop as *const ());
    }
}

unsafe extern "C" fn start(_: GPointer) {
    want(true);
}

/// Also called from inside a tick: it only leaves word.
unsafe extern "C" fn stop(_: GPointer) {
    want(false);
}

fn want(on: bool) {
    *WANTED.lock().unwrap_or_else(PoisonError::into_inner) = on;
    CHANGED.notify_all();
}

/// The ticks' thread: asleep, with no wakeups, while no page draws.
fn ticks(observer: usize) {
    let mut last = Instant::now();
    loop {
        {
            let mut on = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
            while !*on {
                on = CHANGED.wait(on).unwrap_or_else(PoisonError::into_inner);
            }
        }
        let now = Instant::now();
        let next = next_tick(last, now, RATE_MHZ.load(Ordering::Relaxed));
        std::thread::sleep(next.saturating_duration_since(now));
        last = next;
        // No lock is held: WebKit may start or stop us from inside.
        if *WANTED.lock().unwrap_or_else(PoisonError::into_inner) {
            // SAFETY: our observer, alive for the process; its class starts
            // with the pointer in its first word, and `sync` is the parent's,
            // which tells each callback (and may be called from any thread).
            unsafe {
                let class = *(observer as *const *const u8);
                let sync = *(class.add(vfunc_offset(SYNC)) as *const Option<unsafe extern "C" fn(GPointer)>);
                if let Some(sync) = sync {
                    sync(observer as GPointer);
                }
            }
        }
    }
}

/// The tick after `last`: a whole number of frames later, so a late one
/// shifts none of those after it, and always ahead of `now`.
fn next_tick(last: Instant, now: Instant, mhz: u32) -> Instant {
    let frame = Duration::from_nanos(1_000_000_000_000 / u64::from(mhz.max(1)));
    let gone = now.saturating_duration_since(last).as_nanos() / frame.as_nanos();
    // Long asleep: started afresh rather than counted up to.
    match u32::try_from(gone) {
        Ok(n) if n < 1000 => last + frame * (n + 1),
        _ => now + frame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_size_matches_wpe_2_54() {
        assert_eq!(CLASS_SIZE, 224);
    }

    #[test]
    fn ticks_keep_their_beat() {
        let t = Instant::now();
        let frame = Duration::from_nanos(8_333_333);
        // On time, and a little late: the same beat.
        assert_eq!(next_tick(t, t, 120_000), t + frame);
        assert_eq!(next_tick(t, t + Duration::from_millis(3), 120_000), t + frame);
        // One missed: the next on the beat, not two at once.
        assert_eq!(next_tick(t, t + Duration::from_millis(10), 120_000), t + frame * 2);
        // After a long sleep: a frame from now.
        let late = t + Duration::from_secs(3600);
        assert_eq!(next_tick(t, late, 120_000), late + frame);
    }

    #[test]
    fn a_rate_is_a_monitors() {
        for (told, kept) in [(119_880, 119_880), (0, 60_000), (-5, 60_000), (1, 10_000), (i32::MAX, 1_000_000)] {
            set_rate(told);
            assert_eq!(RATE_MHZ.load(Ordering::Relaxed), kept);
        }
        set_rate(0);
    }
}
