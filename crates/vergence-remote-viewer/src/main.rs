//! Vergence Remote's viewer on Vergence (remote milestone 1, step 4):
//! another Vergence machine's desktop in a
//! window, used as if sitting at it, over SSH.
//!
//!     vergence-remote-viewer            the machine list
//!     vergence-remote-viewer HOST       straight to HOST (ssh HOST vergence-remote)
//!     vergence-remote-viewer localhost  this machine's own session
//!     vergence-remote-viewer /FILE      a shortcut to one (vergence_types::shortcut)
//!
//! session.rs is a session's window (the shell for Vergence over the
//! portable core, vergence-remote's client.rs); sound.rs plays what the other
//! machine plays; clip.rs shares the clipboard, and copied files with it;
//! carrying.rs shows those on their way; machines.rs the list; door.rs keeps to
//! one window a computer; unlisted.rs asks before a shortcut to a stranger's.

mod carrying;
mod clip;
mod door;
mod machines;
mod session;
mod sound;
mod unlisted;

use vergence_types::shortcut::To;

/// The list's size at first.
const LIST: (u32, u32) = (420, 480);

fn main() -> std::process::ExitCode {
    let arg = std::env::args().nth(1);
    // The Dock's menu follows a list changed by hand, or by a version before it.
    if !matches!(arg.as_deref(), Some("--help" | "-h" | "--command")) {
        machines::tell_dock();
    }
    let result = match arg.as_deref() {
        Some("--help" | "-h") => {
            println!(
                "usage: vergence-remote-viewer [HOST | /SHORTCUT]   (ssh HOST vergence-remote; localhost for this machine)"
            );
            return std::process::ExitCode::SUCCESS;
        }
        // For the tests: a stand-in for a host, as any command.
        Some("--command") => {
            let command: Vec<String> = std::env::args().skip(2).collect();
            vergence_ui::run(&mut session::Viewer::with_command("stand-in", command), (1280, 760))
        }
        // A shortcut's file, or its address from the Dock's menu ('/' and that
        // beginning are in no destination).
        Some(from) if from.starts_with('/') || from.starts_with("vergence-remote:") => {
            let to = match from.starts_with('/') {
                true => vergence_types::shortcut::read(std::path::Path::new(from)).map(|s| s.to),
                false => To::from_address(from),
            };
            match to {
                Some(To::Computer(host)) if door::knock(&host) => return std::process::ExitCode::SUCCESS,
                Some(To::Computer(host)) if machines::listed(&host) => {
                    vergence_ui::run(&mut session::Viewer::new(&host), (1280, 760))
                }
                Some(To::Computer(host)) => {
                    let ask = unlisted::Unlisted::new(&host);
                    let size = ask.size();
                    vergence_widgets::run(ask, size)
                }
                _ => vergence_widgets::run(machines::Machines::with_notice("That is no shortcut to a computer."), LIST),
            }
        }
        Some(host) if door::knock(host) => {
            println!("{host} is open already.");
            return std::process::ExitCode::SUCCESS;
        }
        Some(host) => vergence_ui::run(&mut session::Viewer::new(host), (1280, 760)),
        None => vergence_widgets::run(machines::Machines::new(), LIST),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vergence-remote-viewer: {e}");
            std::process::ExitCode::from(1)
        }
    }
}
