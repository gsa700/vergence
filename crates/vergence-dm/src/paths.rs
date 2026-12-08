//! Where vdm's sockets and state are, by platform.

/// The unlock socket: any local user may connect; vdm answers only for the
/// caller's own account (threat model T7).
#[cfg(target_os = "linux")]
pub const UNLOCK_SOCKET: &str = "/run/vdm/unlock";
#[cfg(not(target_os = "linux"))]
pub const UNLOCK_SOCKET: &str = "/var/run/vdm/unlock";

/// The session socket (step 2, review C4): each user's server stays
/// connected, so vdm can lock them all before the machine sleeps.
#[cfg(target_os = "linux")]
pub const SESSION_SOCKET: &str = "/run/vdm/session";
#[cfg(not(target_os = "linux"))]
pub const SESSION_SOCKET: &str = "/var/run/vdm/session";

/// The power socket (step 6): Sleep, Restart, Shut Down; any local account
/// may connect, vdm decides by who it is (power.rs).
#[cfg(target_os = "linux")]
pub const POWER_SOCKET: &str = "/run/vdm/power";
#[cfg(not(target_os = "linux"))]
pub const POWER_SOCKET: &str = "/var/run/vdm/power";

/// The elevate socket (elevation milestone 1, review M7): programs ask for
/// named actions; the person's server answers the prompt. Anyone may
/// connect; vdm decides by who it is.
#[cfg(target_os = "linux")]
pub const ELEVATE_SOCKET: &str = "/run/vdm/elevate";
#[cfg(not(target_os = "linux"))]
pub const ELEVATE_SOCKET: &str = "/var/run/vdm/elevate";

/// vdm-wifi's sockets, one per interface (wifi.rs): wpa_supplicant's
/// control protocol with only Vergence's commands passed on. Group wheel.
#[cfg(target_os = "linux")]
pub const WIFI_DIR: &str = "/run/vdm/wifi";
#[cfg(not(target_os = "linux"))]
pub const WIFI_DIR: &str = "/var/run/vdm/wifi";

/// vdm-wifi's own sockets towards wpa_supplicant, one per client: root's.
#[cfg(target_os = "linux")]
pub const WIFI_UP_DIR: &str = "/run/vdm/wifi-up";
#[cfg(not(target_os = "linux"))]
pub const WIFI_UP_DIR: &str = "/var/run/vdm/wifi-up";

/// vdm-bluetooth's socket (vergence-bluetooth's helper.rs): BlueZ asked for
/// the people at the machine. Any local account may connect; the helper
/// decides by who it is, on vdm's word.
#[cfg(target_os = "linux")]
pub const BLUETOOTH_SOCKET: &str = "/run/vdm/bluetooth";
#[cfg(not(target_os = "linux"))]
pub const BLUETOOTH_SOCKET: &str = "/var/run/vdm/bluetooth";

/// The PAM service the elevation prompt's check runs.
pub const ELEVATE_SERVICE: &str = "vdm-elevate";

/// The administrators' group: who may approve an elevation (decision 1 a in
/// elevation milestone 1).
pub const ADMIN_GROUP: &str = "wheel";

/// The greeter socket: the login screen's (_vdm's) only.
#[cfg(target_os = "linux")]
pub const GREETER_SOCKET: &str = "/run/vdm/greeter";
#[cfg(not(target_os = "linux"))]
pub const GREETER_SOCKET: &str = "/var/run/vdm/greeter";

/// The PAM service logging in runs (our own file, review I2).
pub const LOGIN_SERVICE: &str = "vdm";

/// The PAM service the login screen's own session runs (no check; a
/// session for logind, review I4).
pub const GREETER_SERVICE: &str = "vdm-greeter";

/// When this file is there, vdm starts the login screen itself when it
/// starts (at boot): `tools/install.sh --vdm` makes it, `--no-vdm` removes it.
pub fn login_screen_file() -> std::path::PathBuf {
    std::path::Path::new(STATE_DIR).join("login-screen")
}

/// The login screen's look the machine's administrator chose (defaults
/// milestone 1, step 8): root's directory, readable by all, since what it
/// holds is shown to anyone at the machine. vdm writes the picture there as a
/// copy it read as the person who chose it; root never decodes it.
#[cfg(target_os = "linux")]
pub const LOOK_DIR: &str = "/var/lib/vdm-look";
#[cfg(not(target_os = "linux"))]
pub const LOOK_DIR: &str = "/var/db/vdm-look";

/// The login screen's picture file names, one per kind vdm accepts.
pub const LOGIN_WALLPAPER_NAMES: [&str; 4] =
    ["login-wallpaper.png", "login-wallpaper.jpg", "login-wallpaper.webp", "login-wallpaper.svg"];

/// The login screen's chosen picture, if one was chosen: a plain file (not a
/// link) in LOOK_DIR.
pub fn login_wallpaper() -> Option<std::path::PathBuf> {
    LOGIN_WALLPAPER_NAMES
        .iter()
        .map(|n| std::path::Path::new(LOOK_DIR).join(n))
        .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()))
}

/// What the login screen keeps between starts (its text size), _vdm's own:
/// beside vdm's state directory, which is root's alone.
#[cfg(target_os = "linux")]
pub const GREETER_KEEP: &str = "/var/lib/vdm-greeter";
#[cfg(not(target_os = "linux"))]
pub const GREETER_KEEP: &str = "/var/db/vdm-greeter";

/// The PAM service an automatic login runs (no check: auth is pam_permit;
/// the account and session stacks are the system's login's).
pub const AUTOLOGIN_SERVICE: &str = "vdm-autologin";

/// Automatic login (step 8): the one person's name, when it is turned on
/// (`vdm autologin on`, root's); vdm checks the rules again at every boot.
pub fn autologin_file() -> std::path::PathBuf {
    std::path::Path::new(STATE_DIR).join("autologin")
}

/// The greeter's account.
pub const GREETER_USER: &str = "_vdm";

/// The control socket: root's only (`vdm before-sleep`, from the system's
/// sleep hooks).
#[cfg(target_os = "linux")]
pub const CONTROL_SOCKET: &str = "/run/vdm/control";
#[cfg(not(target_os = "linux"))]
pub const CONTROL_SOCKET: &str = "/var/run/vdm/control";

/// vdm's own state: the pause after failures per uid, kept across restarts (review M1).
#[cfg(target_os = "linux")]
pub const STATE_DIR: &str = "/var/lib/vdm";
#[cfg(not(target_os = "linux"))]
pub const STATE_DIR: &str = "/var/db/vdm";

/// The PAM service the unlock check runs (our own file, review I2): vdm
/// refuses to start without it rather than fall back to "other".
pub const UNLOCK_SERVICE: &str = "vdm-unlock";

/// Where PAM's service files are: the system's, and on FreeBSD also
/// /usr/local/etc/pam.d, where a package puts its own (OpenPAM looks there
/// too, after /etc/pam.d).
#[cfg(target_os = "freebsd")]
pub const PAM_DIRS: &[&str] = &["/etc/pam.d", "/usr/local/etc/pam.d"];
#[cfg(not(target_os = "freebsd"))]
pub const PAM_DIRS: &[&str] = &["/etc/pam.d"];

/// Is there a PAM service file for `service`, where PAM looks?
pub fn pam_service_exists(service: &str) -> bool {
    PAM_DIRS.iter().any(|d| std::path::Path::new(d).join(service).is_file())
}

/// Below this uid an account is a system account: no unlock, no login
/// (review I10; root is refused by uid 0 and by name, FreeBSD's `toor`
/// shares uid 0).
pub const MIN_UID: u32 = 1000;
