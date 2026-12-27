//! What sound servers play, summed up, for the display suite:
//!
//!     heard SECONDS RUNTIME-DIR...
//!
//! A line for each: the loudest sample of each side, the left's waves a
//! second, and its breaks: places where a steady tone does not go on as it
//! was. With two, the time from a loud moment in the first to the same one in
//! the second: how late a viewer hears what the far computer plays.

use std::time::{Duration, Instant};

const RATE: u32 = 48_000;
const LOUD: i16 = 6000;

/// Left and right samples, and when each loud moment came (seconds).
type Heard = (Vec<i16>, Vec<i16>, Vec<f64>);

fn listen(dir: std::path::PathBuf, start: Instant, until: Instant) -> std::io::Result<Heard> {
    let mut from = vergence_sound::capture(&dir, RATE, 2, Duration::from_millis(5), "Heard")?;
    let (tx, rx) = std::sync::mpsc::channel();
    // On a thread left behind: a silent server may never answer it.
    std::thread::spawn(move || while from.read().is_ok_and(|s| tx.send((Instant::now(), s)).is_ok()) {});
    let (mut left, mut right, mut loud) = (Vec::new(), Vec::new(), Vec::<f64>::new());
    while let Ok((at, s)) = rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
        let frames = s.len() / 2;
        for (i, f) in s.as_chunks::<2>().0.iter().enumerate() {
            // The last of a piece came now, the ones before it that much earlier.
            let t = (at - start).as_secs_f64() - (frames - i) as f64 / RATE as f64;
            if f[0].abs() > LOUD && loud.last().is_none_or(|l| t - l > 0.4) {
                loud.push(t);
            }
            left.push(f[0]);
            right.push(f[1]);
        }
    }
    Ok((left, right, loud))
}

/// Places where a sine of `hz` does not follow from its last two samples, as
/// (which sample, how many zeros before it), from where the sound begins: a
/// recording's own beginning is a silence of a moment.
fn breaks(s: &[i16], hz: f64) -> Vec<(usize, usize)> {
    let begins = s.iter().position(|v| *v != 0).unwrap_or(0) + 1;
    let s = &s[begins.min(s.len())..];
    let k = 2.0 * (2.0 * std::f64::consts::PI * hz / RATE as f64).cos();
    let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) as f64;
    let off = |w: &[i16]| (k * w[1] as f64 - w[0] as f64 - w[2] as f64).abs() > peak * 0.02 + 4.0;
    let (mut found, mut last) = (Vec::new(), None);
    for (i, w) in s.windows(3).enumerate() {
        if off(w) {
            if last.is_none_or(|l| i - l > 100) {
                found.push((i + begins, s[..i].iter().rev().take_while(|v| **v == 0).count()));
            }
            last = Some(i);
        }
    }
    found
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds: f64 = args.first().and_then(|s| s.parse().ok()).expect("heard SECONDS RUNTIME-DIR...");
    let start = Instant::now();
    let until = start + Duration::from_secs_f64(seconds);
    let all: Vec<_> = args[1..]
        .iter()
        .map(|d| {
            let d = std::path::PathBuf::from(d);
            std::thread::spawn(move || listen(d, start, until))
        })
        .collect();
    let all: Vec<Heard> = all.into_iter().map(|t| t.join().expect("a listener").expect("the sound server")).collect();
    for (left, right, _) in &all {
        let peak = |s: &[i16]| s.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let waves = left.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        let hz = waves * RATE as usize / left.len().max(1);
        let broken = breaks(left, 440.0);
        println!("left {} right {} hz {hz} breaks {}", peak(left), peak(right), broken.len());
        if !broken.is_empty() {
            eprintln!("breaks (sample, zeros before): {:?}", &broken[..broken.len().min(20)]);
        }
    }
    if let [(.., far), (.., near)] = &all[..] {
        let mut late: Vec<f64> = far
            .iter()
            .filter_map(|f| near.iter().find(|n| **n >= *f && **n - *f < 0.9).map(|n| (n - f) * 1000.0))
            .collect();
        late.sort_by(f64::total_cmp);
        match late.len() {
            0 => println!("delay none"),
            n => println!("delay {:.0} ms ({:.0} to {:.0}, {n} times)", late[n / 2], late[0], late[n - 1]),
        }
    }
}
