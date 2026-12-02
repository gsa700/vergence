//! vdm-wifi: wpa_supplicant's control sockets offered with only Vergence's
//! commands passed on (vergence_dm::wifi). Root's; started and kept by vdm.

fn main() {
    // SAFETY: getuid has no preconditions.
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    if unsafe { getuid() } != 0 {
        eprintln!("vdm-wifi: runs as root (vdm starts it)");
        std::process::exit(2);
    }
    vergence_dm::wifi::run()
}
