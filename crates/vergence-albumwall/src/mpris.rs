//! AlbumWall on the session bus as a media player (MPRIS): who it is there, and
//! the command-line flags a second start hands to the first (CommandLine.cs,
//! SingleInstance.cs). The protocol and the thread that serves it are
//! vergence-dbus's (`vergence_dbus::mpris`), shared with Vergence's other players.

use vergence_dbus::client::Client;
pub use vergence_dbus::mpris::{ArtFile, Cmd, Out, PATH, PLAYER, ROOT, Service, Start, State, Who, file_url};

/// AlbumWall on the bus.
pub const WHO: Who = Who { name: "albumwall", identity: "AlbumWall", desktop_entry: "vergence-albumwall" };

/// Who this start is: the first (it owns the name now, and serves), a second (the
/// first has it), or one with no session bus (it runs on its own, as before).
pub fn claim() -> Start {
    vergence_dbus::mpris::claim(&WHO)
}

/// The command-line flags the running AlbumWall takes (CommandLine.cs), and the
/// MPRIS method each is carried as.
pub const COMMANDS: [(&str, &str, &str, &str); 8] = [
    ("--play-pause", PLAYER, "PlayPause", "Play or pause."),
    ("--play", PLAYER, "Play", "Play, after a pause."),
    ("--pause", PLAYER, "Pause", "Pause."),
    ("--next", PLAYER, "Next", "Next track."),
    ("--previous", PLAYER, "Previous", "Previous track."),
    ("--stop", PLAYER, "Stop", "Stop."),
    ("--show", ROOT, "Raise", "Bring the window forward. Starting the app again while it runs does the same."),
    ("--quit", ROOT, "Quit", "Close the app."),
];

/// The command in the arguments: its flag, interface and method.
pub fn command_of(args: &[String]) -> Option<(&'static str, &'static str, &'static str)> {
    args.iter().find_map(|a| {
        let a = a.to_ascii_lowercase();
        COMMANDS.iter().find(|c| c.0 == a).map(|c| (c.0, c.1, c.2))
    })
}

/// Calls `method` on the running AlbumWall.
pub fn ask(c: &mut Client, interface: &str, method: &str) -> Result<(), String> {
    vergence_dbus::mpris::ask(&WHO, c, interface, method)
}

/// --help.
pub fn help() -> String {
    let width = COMMANDS.iter().map(|c| c.0.len()).max().unwrap_or(0) + 3;
    let mut out = vec![
        format!("AlbumWall for Vergence {}", env!("CARGO_PKG_VERSION")),
        String::new(),
        "Run with nothing to open the wall, or to bring it forward if it is already open.".into(),
        "Given to the copy that is running (they never start one):".into(),
        String::new(),
    ];
    out.extend(COMMANDS.iter().map(|c| format!("  {:width$}{}", c.0, c.3)));
    out.push(String::new());
    out.push(format!("  {:width$}{}", "--help", "This list."));
    out.push(format!("  {:width$}{}", "--version", "The version."));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line() {
        let a = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(command_of(&a(&["--next"])), Some(("--next", PLAYER, "Next")));
        assert_eq!(command_of(&a(&["--SHOW"])), Some(("--show", ROOT, "Raise")));
        assert_eq!(command_of(&a(&["--scan", "/m"])), None);
        assert!(help().contains("--play-pause"));
    }
}
