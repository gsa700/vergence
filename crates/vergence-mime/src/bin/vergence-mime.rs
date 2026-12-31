//! `vergence-mime` (libexec): reads mail messages from its standard input
//! and answers each on its standard output, confined and apart from the
//! program that asked (vergence-mime's helper.rs).

fn main() -> std::process::ExitCode {
    vergence_mime::helper::helper_main()
}
