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
        ["eject-drive", disk] => format!("{:?}", vergence_media::eject_drive(disk)),
        _ => std::process::exit(2),
    };
    println!("{said} after {} s", began.elapsed().as_secs());
}

#[cfg(not(target_os = "linux"))]
fn main() {}
