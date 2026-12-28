//! vergence-meter: the colorimeter plugged in, from the command line.
//!
//!   vergence-meter            who it is, and whether it is locked
//!   vergence-meter unlock     unlocked, by Argyll's spotread if it is installed
//!   vergence-meter color [n]  the light in front of it: X Y Z, nits, x and y
//!   vergence-meter raw [n]    its three sensors' pulses a second, n times
//!   vergence-meter memory DIR what it remembers, as two files there

use std::path::Path;

use vergence_meter::{Meter, hid, sensors::Sensors, unlock};

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if args[..] == ["unlock"] {
        unlock::with_argyll().map_err(|e| format!("spotread (Argyll) cannot be run: {e}"))?;
    }
    let Some(path) = hid::found().into_iter().next() else { return Err("no meter is plugged in".into()) };
    let link = hid::Hid::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut meter = Meter::new(link);
    match args[..] {
        [] => {
            let id = meter.identity()?;
            println!("{} (kind {}), firmware {} of {}", id.name, id.kind, id.firmware, id.firmware_date);
            println!("{}", if meter.locked()? { "locked: it measures nothing yet" } else { "unlocked" });
            println!("the white dome is {}", if meter.dome_over()? { "over the sensor" } else { "out of the way" });
        }
        ["unlock"] => println!("{}", if meter.locked()? { "still locked" } else { "unlocked" }),
        ["color", ref n @ ..] => {
            let n = n.first().map_or(Ok(1), |n| n.parse::<u32>())?;
            let sensors = Sensors::from_memory(&meter.memory()?.1)?;
            for _ in 0..n {
                let c = sensors.color(&meter.raw()?);
                let [x, y, z] = c.0;
                let (cx, cy) = c.xy().unwrap_or_default();
                println!("{x:.4} {y:.4} {z:.4}  {:.4} nits  {cx:.4} {cy:.4}", c.nits());
            }
        }
        ["raw", ref n @ ..] => {
            let n = n.first().map_or(Ok(1), |n| n.parse::<u32>())?;
            for _ in 0..n {
                let [r, g, b] = meter.raw()?.0;
                println!("{r:.3} {g:.3} {b:.3}");
            }
        }
        ["memory", dir] => {
            let (inner, outer) = meter.memory()?;
            std::fs::write(Path::new(dir).join("inner.bin"), inner)?;
            std::fs::write(Path::new(dir).join("outer.bin"), outer)?;
        }
        _ => return Err("vergence-meter [unlock | color [times] | raw [times] | memory <folder>]".into()),
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vergence-meter: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
