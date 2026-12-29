//! For tools/lab/erase-vm: what the session does with drives, asked of a real
//! udisks in a virtual machine. `made DISK TYPE NAME` mounts the volume just
//! made, `eject FOLDER` and `eject-drive DISK` let go; how it ended and how
//! long it took go to standard output. `automount SECONDS` mounts what is plugged
//! in as the session does, for that long, and says when it did what.

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let began = std::time::Instant::now();
    let said = match words[..] {
        ["automount", seconds] => {
            std::thread::spawn(move || {
                vergence_media::automount(move |what| println!("{} {what}", began.elapsed().as_secs()));
            });
            std::thread::sleep(std::time::Duration::from_secs(seconds.parse().unwrap_or(60)));
            "stopped".to_string()
        }
        ["made", disk, kind, name] => format!("{}", vergence_media::mount_made(disk, kind, name)),
        ["eject", folder] => format!("{:?}", vergence_media::eject(std::path::Path::new(folder))),
        // Let go of with the drive left on; then mounted once more, its trash
        // emptied and let go of for good, or only powered off.
        ["eject-kept", folder, then] => {
            let folder = std::path::Path::new(folder);
            let kept = vergence_media::eject_kept(folder);
            let mounted = vergence_media::drives::mounts().iter().any(|m| m.at == folder);
            println!("kept {} mounted {mounted}", matches!(kept, Ok(Some(_))));
            let _ = std::io::stdin().read_line(&mut String::new());
            match (kept, then) {
                (Ok(Some(kept)), "empty") => match vergence_media::mount_again(&kept) {
                    Ok(top) => {
                        let stay = vergence_media::trash::at(&top).map(|dir| vergence_media::trash::empty(&dir));
                        format!("{} stayed {stay:?} {:?}", top.display(), vergence_media::eject(&top))
                    }
                    Err(e) => format!("not mounted: {e}"),
                },
                (Ok(Some(kept)), _) => {
                    vergence_media::power_off(&kept);
                    "off".to_string()
                }
                (r, _) => format!("{r:?}"),
            }
        }
        ["eject-drive", disk] => format!("{:?}", vergence_media::eject_drive(disk)),
        _ => std::process::exit(2),
    };
    println!("{said} after {} s", began.elapsed().as_secs());
}

#[cfg(not(target_os = "linux"))]
fn main() {}
