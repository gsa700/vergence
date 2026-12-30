//! Passwords: the window to the saved passwords (lib.rs).

fn main() {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("vergence-passwords {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // The file is one others may run and not read, so the kernel lets nobody of
    // the same user attach. One that was there from the start is the exception.
    vergence_dm::sys::no_core_files();
    if !vergence_dm::sys::no_debugger() || vergence_passwords::traced() {
        eprintln!("vergence-passwords: another program watches this one: not started");
        std::process::exit(1);
    }
    let socket = vergence_dm::keys::socket(vergence_dm::sys::euid());
    if let Err(e) = vergence_passwords::run(socket, true) {
        eprintln!("vergence-passwords: {e}");
        std::process::exit(1);
    }
}
