//! For tools/lab/erase-vm: what the session does with drives, asked of a real
//! udisks in a virtual machine. `made DISK TYPE NAME` mounts the volume just
//! made, `eject FOLDER` and `eject-drive DISK` let go; how it ended and how
//! long it took go to standard output.

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let began = std::time::Instant::now();
    let said = match words[..] {
        ["made", disk, kind, name] => format!("{}", vergence_media::mount_made(disk, kind, name)),
        ["eject", folder] => format!("{:?}", vergence_media::eject(std::path::Path::new(folder))),
        ["eject-drive", disk] => format!("{:?}", vergence_media::eject_drive(disk)),
        _ => std::process::exit(2),
    };
    println!("{said} after {} s", began.elapsed().as_secs());
}

#[cfg(not(target_os = "linux"))]
fn main() {}
