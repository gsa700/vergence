//! The zsh setup's reports to Terminal (data/shell/zshrc) carry what was typed, the command and
//! the folder as text: a `\e` or `\a` in them must reach Terminal as those characters, never as
//! a real escape the person's own shell sends (a pasted `\e]52;...` setting the clipboard on
//! each keystroke). Runs the real zshrc in zsh; skipped where there is no zsh.

use std::process::Command;

#[test]
fn typed_escapes_reach_terminal_as_text() {
    if Command::new("zsh").arg("-fc").arg("true").output().is_err() {
        eprintln!("no zsh: skipped");
        return;
    }
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let home = std::env::temp_dir().join(format!("vergence-zshrc-test-{}", std::process::id()));
    std::fs::create_dir_all(home.join("dir \\e]9;x\\a")).unwrap();
    let script = r#"source data/shell/zshrc
VG[terminal.integration]=yes
BUFFER='printf "\e]9;hi\a" 50%'; CURSOR=5
_vg_line_report
_vg_preexec 'echo \e]52;c;eA==\a'
cd ~/'dir \e]9;x\a'
_vg_precmd"#;
    let out = Command::new("zsh")
        .args(["-f", "-i", "-c", script])
        .current_dir(root)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin:/usr/local/bin")
        .env("TERM", "xterm-256color")
        .env("TERM_PROGRAM", "vergence-term")
        .env("HOST", "box")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&home);
    let got = String::from_utf8_lossy(&out.stdout).into_owned();
    let line = "\x1b]6973;L;5;printf \"\\e]9%3Bhi\\a\" 50%25\x07";
    let running = "\x1b]133;C\x07\x1b]2;echo \\e]52;c;eA==\\a\x07";
    let title = "\x1b]2;~/dir \\e]9;x\\a\x07";
    for want in [line, running, title] {
        assert!(got.contains(want), "{want:?} not in {got:?}");
    }
    // Only the reports' own escapes: three for the line, the run and its title, three after it
    // (133 D, the folder as OSC 7, the title).
    assert_eq!(got.matches('\x1b').count(), 7, "{got:?}");
    assert_eq!(got.matches('\x07').count(), 5, "{got:?}");
}
