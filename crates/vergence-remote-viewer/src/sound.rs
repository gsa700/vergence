//! The far computer's sound, played here (vergence-remote's ear.rs has it
//! from the host). A thread of its own writes it to the default output, which
//! paces it.

use std::time::Duration;

use vergence_remote::ear::{Ear, Next};
use vergence_remote::sound::{CHANNELS, RATE, stretched};
use vergence_sound::Stream;

/// What the output buffers: little, since all of it is delay.
const OUTPUT: Duration = Duration::from_millis(30);
/// The output let go after this long with nothing to play, so the sound card
/// can rest.
const REST: Duration = Duration::from_secs(5);

/// The sound that `command` brings, played until the [`Ear`] is closed.
pub fn listen(command: &[String], wake: impl Fn() + Send + 'static) -> Ear {
    let ear = Ear::connect(command, OUTPUT, wake);
    let from = ear.clone();
    std::thread::spawn(move || {
        let mut out: Option<Box<dyn Stream>> = None;
        let mut said = false;
        loop {
            let block = match from.next(REST) {
                Next::Play(b) => b,
                Next::Nothing => {
                    out = None;
                    continue;
                }
                Next::Over => break,
            };
            if out.is_none() {
                match vergence_sound::buffered_stream(RATE, CHANNELS as u32, "Vergence Remote", OUTPUT) {
                    Ok(s) => out = Some(s),
                    Err(e) => {
                        if !said {
                            eprintln!("vergence-remote-viewer: the sound cannot be played here: {e}");
                        }
                        said = true;
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                }
            }
            let Some(s) = &mut out else { continue };
            if let Err(e) = s.write(&fitted(&block, s.rate(), s.channels())) {
                eprintln!("vergence-remote-viewer: the sound output: {e}");
                out = None;
            }
        }
        let (dry, late) = from.troubles();
        if dry > 0 || late > 0 {
            eprintln!("vergence-remote-viewer: the sound ran dry {dry} time(s), {late} frame(s) came too late");
        }
    });
    ear
}

/// A block as an output that takes another rate or number of channels wants it.
fn fitted(block: &[i16], rate: u32, channels: u32) -> Vec<i16> {
    let frames = (block.len() / CHANNELS) as u64;
    let to = if rate == RATE { frames } else { frames * rate as u64 / RATE as u64 };
    let sound = stretched(block, to as usize);
    if channels as usize == CHANNELS {
        return sound;
    }
    let pairs = sound.as_chunks::<CHANNELS>().0.iter();
    pairs
        .flat_map(|[l, r]| {
            let (l, r) = (*l, *r);
            (0..channels).map(move |c| match (channels, c) {
                (1, _) => ((l as i32 + r as i32) / 2) as i16,
                (_, 0) => l,
                (_, 1) => r,
                _ => 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_fits_the_output() {
        let block = [100i16, 200].repeat(480);
        assert_eq!(fitted(&block, RATE, 2), block);
        assert_eq!(fitted(&block, RATE, 1), [150].repeat(480));
        assert_eq!(fitted(&block, 44_100, 2).len(), 441 * 2);
        assert_eq!(fitted(&block, RATE, 4)[..4], [100, 200, 0, 0]);
    }
}
