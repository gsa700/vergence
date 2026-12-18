//! shell.conf and prompt themes for Settings > Shell, without the page:
//! reading the file as the shell setups do (data/shell/zshrc and bashrc),
//! changing one setting while every other line stays as it was, and the
//! themes (built in, and the person's own in ~/.config/vergence/shell-themes).
//!
//! The person's files are theirs: ~/.zshrc and ~/.bashrc are never written;
//! in shell.conf a line this code does not understand (a comment, an unknown
//! key, a hand-written alias) stays where it is, a setting back at its
//! default loses its line, and the file is replaced whole by a new one
//! written beside it, never cut short in place.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Every setting the shell setups read, with their built-in defaults (the
/// shell files' VG_DEFAULTS; a test holds the three copies together).
pub const KEYS: [(&str, &str); 20] = [
    ("prompt.layout", "vergence"),
    ("prompt.blank_line", "yes"),
    ("prompt.user_color", "2"),
    ("prompt.host_color", "13"),
    ("prompt.dir_color", "2"),
    ("prompt.sep_color", "15"),
    ("prompt.root_red", "yes"),
    ("prompt.root_color", "9"),
    ("history.file", "~/.zsh_history"),
    ("history.size", "10000"),
    ("history.share", "no"),
    ("history.ignore_dups", "yes"),
    ("keys.mode", "emacs"),
    ("completion.ignore_case", "yes"),
    ("completion.menu", "yes"),
    ("welcome.fortune", "no"),
    ("welcome.date", "no"),
    ("terminal.integration", "yes"),
    ("editor.terminal", "nano"),
    ("editor.visual", "vergence-edit"),
];

/// The default aliases (the shell files' VG_ALIASES). Where `ls` has no
/// --color the shells use `ls -G` instead.
pub const ALIASES: [(&str, &str); 5] =
    [("ls", "ls --color=auto"), ("grep", "grep --color=auto"), ("df", "df -h"), ("..", "cd .."), ("...", "cd ../..")];

/// The settings a prompt theme holds.
pub const THEME_KEYS: [&str; 8] = [
    "prompt.layout",
    "prompt.blank_line",
    "prompt.user_color",
    "prompt.host_color",
    "prompt.dir_color",
    "prompt.sep_color",
    "prompt.root_red",
    "prompt.root_color",
];

/// The color names the shells know, by number.
pub const COLOR_NAMES: [&str; 8] = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

pub fn default_of(key: &str) -> Option<&'static str> {
    KEYS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// One line read as the shells read it: Some((key, value)) for a setting
/// line (the key with every space taken out, the value trimmed), None for a
/// blank line, a comment or anything else.
fn setting_of(line: &str) -> Option<(String, &str)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    let (k, v) = line.split_once('=')?;
    Some((k.chars().filter(|c| !c.is_whitespace()).collect(), v.trim()))
}

/// shell.conf as its lines, changed one setting at a time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Conf {
    lines: Vec<String>,
}

impl Conf {
    pub fn parse(text: &str) -> Conf {
        Conf { lines: text.lines().map(str::to_string).collect() }
    }

    pub fn text(&self) -> String {
        let mut s = self.lines.join("\n");
        if !s.is_empty() {
            s.push('\n');
        }
        s
    }

    /// What the file says for a key: its last line, as the shells take it.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines.iter().rev().find_map(|l| setting_of(l).filter(|(k, _)| k == key).map(|(_, v)| v))
    }

    /// What is in effect: the file's value, else the default.
    pub fn value(&self, key: &str) -> String {
        self.get(key).or_else(|| default_of(key)).unwrap_or("").to_string()
    }

    /// Whether the file names the key at all.
    #[cfg(test)]
    pub fn names(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Sets a key: at its default, the key's lines go (an earlier one would
    /// take over otherwise); else its last line is changed in place, or a
    /// line is added at the end.
    pub fn set(&mut self, key: &str, value: &str) {
        let value = value.trim();
        let default = if let Some(name) = key.strip_prefix("alias.") {
            ALIASES.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
        } else {
            default_of(key)
        };
        if default == Some(value) {
            self.remove(key);
        } else {
            self.put(key, value);
        }
    }

    /// The key's lines removed, whatever they say.
    pub fn remove(&mut self, key: &str) {
        self.lines.retain(|l| setting_of(l).is_none_or(|(k, _)| k != key));
    }

    fn put(&mut self, key: &str, value: &str) {
        let line = format!("{key}={value}");
        match self.lines.iter().rposition(|l| setting_of(l).is_some_and(|(k, _)| k == key)) {
            Some(i) => self.lines[i] = line,
            None => self.lines.push(line),
        }
    }

    /// The aliases in effect, defaults first in their order, then the
    /// file's own by name: (name, command, a default's name). A default
    /// turned off (`alias.df=`) is listed with an empty command.
    pub fn aliases(&self) -> Vec<(String, String, bool)> {
        let mut out: Vec<(String, String, bool)> =
            ALIASES.iter().map(|(n, v)| (n.to_string(), self.alias_value(n, v), true)).collect();
        let mut own: Vec<String> = self
            .lines
            .iter()
            .filter_map(|l| setting_of(l).and_then(|(k, _)| k.strip_prefix("alias.").map(str::to_string)))
            .filter(|n| !n.is_empty() && !ALIASES.iter().any(|(d, _)| d == n))
            .collect();
        own.sort();
        own.dedup();
        for n in own {
            let v = self.get(&format!("alias.{n}")).unwrap_or("").to_string();
            if !v.is_empty() {
                out.push((n, v, false));
            }
        }
        out
    }

    fn alias_value(&self, name: &str, default: &str) -> String {
        self.get(&format!("alias.{name}")).unwrap_or(default).to_string()
    }

    /// An alias set (Some) or taken away (None: a default is turned off
    /// with an empty value, one of the person's loses its lines).
    pub fn set_alias(&mut self, name: &str, command: Option<&str>) {
        let key = format!("alias.{name}");
        match command {
            Some(c) => self.set(&key, c),
            None if ALIASES.iter().any(|(n, _)| *n == name) => self.put(&key, ""),
            None => self.remove(&key),
        }
    }
}

/// An alias name Settings lets a person add: what any shell takes without
/// quoting (letters, digits, '.', '_', '-'), at most 40.
pub fn valid_alias_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && !n.starts_with('-')
        && n.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// A color value as a terminal color number, 0 to 255; None for the
/// terminal's own text color ("default") or a value the shells would not
/// take (they fall back to the setting's default: `fallback`).
pub fn color_index(value: &str, fallback: &str) -> Option<u8> {
    let v = value.trim().to_ascii_lowercase();
    if v == "default" {
        return None;
    }
    if let Some(i) = COLOR_NAMES.iter().position(|n| *n == v) {
        return Some(i as u8);
    }
    match v.parse::<u16>() {
        Ok(n) if n <= 255 && v.len() <= 3 => Some(n as u8),
        _ if fallback != value => color_index(fallback, fallback),
        _ => None,
    }
}

/// A prompt as the shells draw it, as pieces of text with their colors
/// (None: the terminal's own), for the preview: `values` reads a setting.
pub fn prompt_pieces(
    values: &dyn Fn(&str) -> String,
    root: bool,
    user: &str,
    host: &str,
    dir: &str,
) -> Vec<(String, Option<u8>)> {
    let color = |k: &str| color_index(&values(k), default_of(k).unwrap_or("default"));
    let (mut u, mut s) = (color("prompt.user_color"), color("prompt.sep_color"));
    let (h, d) = (color("prompt.host_color"), color("prompt.dir_color"));
    if root && yes(&values("prompt.root_red")) {
        u = color("prompt.root_color");
        s = u;
    }
    let mut p = Vec::new();
    if values("prompt.layout").eq_ignore_ascii_case("classic") {
        let end = if root { "# " } else { "$ " };
        p.extend([
            (user.to_string(), u),
            ("@".into(), s),
            (host.to_string(), h),
            (":".into(), s),
            (dir.to_string(), d),
            (end.into(), s),
        ]);
    } else {
        p.extend([
            (user.to_string(), u),
            (" @ ".into(), s),
            (host.to_string(), h),
            (" : ".into(), s),
            (dir.to_string(), d),
            (" : ".into(), s),
        ]);
    }
    p
}

/// A switch's value as the shells read it.
pub fn yes(v: &str) -> bool {
    matches!(v.trim().to_ascii_lowercase().as_str(), "yes" | "on" | "true" | "1")
}

// ---- Themes ----------------------------------------------------------------

/// A prompt theme: its name, its prompt settings, and whether it is one of
/// Vergence's (those cannot be changed or deleted; Save as makes a copy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub builtin: bool,
    values: Vec<(String, String)>,
}

impl Theme {
    fn from_text(name: &str, builtin: bool, text: &str) -> Theme {
        let c = Conf::parse(text);
        let values = THEME_KEYS.iter().filter_map(|k| c.get(k).map(|v| (k.to_string(), v.to_string()))).collect();
        Theme { name: name.to_string(), builtin, values }
    }

    /// A theme's value for a key: its own, else the default.
    pub fn value(&self, key: &str) -> String {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .or_else(|| default_of(key).map(str::to_string))
            .unwrap_or_default()
    }

    /// Whether shell.conf shows this theme now.
    pub fn shown_by(&self, conf: &Conf) -> bool {
        THEME_KEYS.iter().all(|k| self.value(k).eq_ignore_ascii_case(&conf.value(k)))
    }

    /// Its settings written into shell.conf (each at its default loses its line).
    pub fn apply(&self, conf: &mut Conf) {
        for k in THEME_KEYS {
            conf.set(k, &self.value(k));
        }
    }
}

/// Vergence's themes, from data/shell/themes.
pub fn builtin_themes() -> Vec<Theme> {
    [
        ("Vergence", include_str!("../../../data/shell/themes/vergence.conf")),
        ("Plain", include_str!("../../../data/shell/themes/plain.conf")),
        ("Classic", include_str!("../../../data/shell/themes/classic.conf")),
    ]
    .into_iter()
    .map(|(n, t)| Theme::from_text(n, true, t))
    .collect()
}

/// The person's own themes, one file each (NAME.conf), by name.
pub fn own_themes(dir: &Path) -> Vec<Theme> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Theme> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?.strip_suffix(".conf")?.to_string();
            if !valid_theme_name(&name) {
                return None;
            }
            let text = std::fs::read_to_string(&p).ok()?;
            Some(Theme::from_text(&name, false, &text))
        })
        .collect();
    out.sort_by_key(|t| t.name.to_lowercase());
    out
}

/// A theme's name as a file's: letters, digits, spaces, '-' and '_', 1 to
/// 40, not starting with a space or '.'.
pub fn valid_theme_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars().count() <= 40
        && !n.starts_with(' ')
        && !n.ends_with(' ')
        && n.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

/// shell.conf's prompt settings saved as a theme of the person's: a new
/// file, never one written over (nor a built-in's name).
pub fn save_theme(dir: &Path, name: &str, conf: &Conf) -> Result<Theme, String> {
    let name = name.trim();
    if !valid_theme_name(name) {
        return Err("a theme's name is letters, digits, spaces, - and _ (at most 40)".into());
    }
    if builtin_themes().iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
        return Err(format!("\u{201c}{name}\u{201d} is one of Vergence's themes; choose another name"));
    }
    if own_themes(dir).iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
        return Err(format!("you have a theme named \u{201c}{name}\u{201d} already"));
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut text = format!("# Prompt theme \u{201c}{name}\u{201d}, saved by Settings > Shell.\n");
    for k in THEME_KEYS {
        text += &format!("{k}={}\n", conf.value(k));
    }
    let path = dir.join(format!("{name}.conf"));
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Theme::from_text(name, false, &text))
}

/// One of the person's themes deleted (never a built-in).
pub fn delete_theme(dir: &Path, theme: &Theme) -> Result<(), String> {
    if theme.builtin || !valid_theme_name(&theme.name) {
        return Err("Vergence's themes cannot be deleted".into());
    }
    std::fs::remove_file(dir.join(format!("{}.conf", theme.name))).map_err(|e| e.to_string())
}

// ---- The file --------------------------------------------------------------

/// shell.conf read: empty if there is none; an error, and nothing to be
/// written, if it cannot be read as text.
pub fn read(path: &Path) -> Result<Conf, String> {
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(t) if !t.contains('\0') => Ok(Conf::parse(&t)),
            _ => Err(format!("{} is not plain text; Settings leaves it as it is", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Conf::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// shell.conf written: a new file beside the real one (a link's target,
/// so a link kept by a dotfiles tool stays a link), then renamed over it,
/// keeping its permissions; the old file is never cut short in place.
pub fn write(path: &Path, conf: &Conf) -> Result<(), String> {
    let real: PathBuf = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)
            .map_err(|_| format!("{} is a link to nothing; Settings leaves it as it is", path.display()))?,
        _ => path.to_path_buf(),
    };
    let dir = real.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mode = std::fs::metadata(&real).map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()));
    let tmp = dir.join(format!(".shell.conf.new-{}", std::process::id()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        if let Ok(m) = mode {
            f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(m & 0o7777))?;
        }
        f.write_all(conf.text().as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, &real)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(|e| e.to_string())
}

// ---- The person's rc file --------------------------------------------------

/// The one-line ~/.zshrc or ~/.bashrc that loads Vergence's setup (as
/// tools/vergence-setup writes it): `shell` is "zsh" or "bash".
pub fn starter(shell: &str, setup: &str) -> String {
    format!(
        "# Vergence's {shell} setup. Your choices go in ~/.config/vergence/shell.conf (Settings > Shell);\n\
         # this file is yours: add your own lines below.\nsource {setup}\n"
    )
}

/// A new rc file: written only where there is none.
pub fn make_rc(path: &Path, text: &str) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} is there already; it stays as it is", path.display()),
        _ => e.to_string(),
    })?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

/// The person's rc file kept under a new name (NAME.pre-vergence, or -2,
/// -3 ... where that is taken: never over a file), then a starter in its
/// place. The rename is a link made then the old name removed, so a name
/// taken meanwhile is never written over; a link (a dotfiles tool's) moves
/// as the link. Returns the name it is kept under.
pub fn start_fresh(path: &Path, text: &str) -> Result<PathBuf, String> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("no file name")?;
    let dir = path.parent().ok_or("no folder")?;
    let mut kept = None;
    for n in 1..100 {
        let candidate =
            dir.join(if n == 1 { format!("{name}.pre-vergence") } else { format!("{name}.pre-vergence-{n}") });
        match std::fs::hard_link(path, &candidate) {
            Ok(()) => {
                kept = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    let kept = kept.ok_or("too many earlier copies")?;
    std::fs::remove_file(path).map_err(|e| e.to_string())?;
    make_rc(path, text)?;
    Ok(kept)
}

// ---- What the person's rc file sets itself -----------------------------------

/// A line of the person's rc file, below the one that loads Vergence's
/// setup, that sets what a setting sets: it runs after the setup, so it
/// wins in their shells. `key` is a setting's ("alias.NAME", "keys.mode")
/// or "prompt" for the prompt's look as a whole; `line` counts from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Override {
    pub key: String,
    pub line: usize,
    pub text: String,
}

/// The person's lines that win over settings (read only, never changed).
/// Only simple lines at the top level are read: what a function, a
/// condition or a loop does depends on more than its text. A line is read
/// command by command (`;`, `&&`, `||`): `command -v starship && eval
/// "$(starship init zsh)"` loads a prompt as surely as the eval alone.
/// A prompt framework counts as setting the prompt (prompt_framework).
pub fn overrides(rc: &str, setup: &str) -> Vec<Override> {
    let lines: Vec<&str> = rc.lines().collect();
    let Some(start) = lines.iter().position(|l| !l.trim_start().starts_with('#') && l.contains(setup)) else {
        return Vec::new();
    };
    let mut out: Vec<Override> = Vec::new();
    let mut depth: i32 = 0;
    for (i, raw) in lines.iter().enumerate().skip(start + 1) {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == ';').filter(|w| !w.is_empty()).collect();
        let opens = words
            .iter()
            .filter(|w| matches!(**w, "if" | "case" | "for" | "while" | "until" | "select") || w.ends_with('{'))
            .count() as i32;
        let closes =
            words.iter().filter(|w| matches!(**w, "fi" | "esac" | "done") || w.starts_with('}')).count() as i32;
        let top = depth == 0 && opens == 0 && closes == 0;
        depth = (depth + opens - closes).max(0);
        if !top {
            continue;
        }
        let mut keys: Vec<String> = Vec::new();
        for command in commands(t) {
            let words: Vec<&str> = command.split_whitespace().collect();
            let mut set = keys_set_by(command, &words);
            if prompt_framework(command, &words, &lines[..i]) {
                set.push("prompt".to_string());
            }
            for k in set {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        for key in keys {
            out.retain(|o| o.key != key);
            out.push(Override { key, line: i + 1, text: t.to_string() });
        }
    }
    out
}

/// A line's commands, split at `;`, `&&` and `||` outside quotes (a pipe
/// stays one command: its first word is what runs in the shell).
fn commands(line: &str) -> Vec<&str> {
    let b = line.as_bytes();
    let (mut out, mut start, mut quote, mut i) = (Vec::new(), 0, None, 0);
    while i < b.len() {
        let c = b[i];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'\'' || c == b'"' => quote = Some(c),
            None if c == b';' || (i + 1 < b.len() && (&b[i..i + 2] == b"&&" || &b[i..i + 2] == b"||")) => {
                out.push(line[start..i].trim());
                i += if c == b';' { 1 } else { 2 };
                start = i;
                continue;
            }
            None => {}
        }
        i += 1;
    }
    out.push(line[start..].trim());
    out.retain(|c| !c.is_empty());
    out
}

/// Whether a command hands the prompt to a prompt framework, which then
/// draws it whatever the setting says: starship's or oh-my-posh's init;
/// powerlevel10k, its ~/.p10k.zsh or spaceship sourced; oh-my-zsh, oh-my-bash
/// or bash-it loaded with a theme set above it (`ZSH_THEME`, `OSH_THEME`,
/// `BASH_IT_THEME`: without one they leave the prompt alone); a plugin
/// manager loading a prompt theme. zsh's own `prompt NAME` is keys_set_by's.
fn prompt_framework(command: &str, words: &[&str], above: &[&str]) -> bool {
    const THEMES: [&str; 5] = ["powerlevel10k", "p10k.zsh", "spaceship", "sindresorhus/pure", "starship"];
    const MANAGERS: [&str; 9] = ["zinit", "zi", "antigen", "antidote", "zplug", "zgen", "zgenom", "znap", "zplugin"];
    let first = words.first().copied().unwrap_or("");
    let names = |w: &[&str]| w.iter().any(|w| THEMES.iter().any(|t| w.contains(t)));
    // A theme named by a later line's assignment, the last one above: set and not empty.
    let theme_set = |name: &str| {
        above
            .iter()
            .rev()
            .filter_map(|l| {
                let l = l.trim();
                let l = l.strip_prefix("export ").map(str::trim_start).unwrap_or(l);
                l.strip_prefix(name)?.strip_prefix('=')
            })
            .next()
            .is_some_and(|v| {
                !v.split('#').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').is_empty()
            })
    };
    // eval "$(starship init zsh)", or source <(starship init bash): run, not merely named.
    if (command.contains("starship init") || command.contains("oh-my-posh init"))
        && matches!(first, "eval" | "source" | ".")
    {
        return true;
    }
    match first {
        "source" | "." => {
            let path = words.get(1).copied().unwrap_or("");
            names(&words[1..])
                || (path.ends_with("oh-my-zsh.sh") && theme_set("ZSH_THEME"))
                || (path.ends_with("oh-my-bash.sh") && theme_set("OSH_THEME"))
                || (path.ends_with("bash_it.sh") && theme_set("BASH_IT_THEME"))
        }
        m if MANAGERS.contains(&m) => words.get(1) == Some(&"theme") || names(&words[1..]),
        _ => false,
    }
}

/// The settings one simple line sets.
fn keys_set_by(t: &str, words: &[&str]) -> Vec<String> {
    let first = words.first().copied().unwrap_or("");
    let one = |k: &str| vec![k.to_string()];
    match first {
        "alias" => {
            let rest = words.iter().skip(1).find(|w| !w.starts_with('-')).copied().unwrap_or("");
            let name = rest.split('=').next().unwrap_or("").trim_matches(|c| c == '\'' || c == '"');
            if rest.contains('=') && valid_alias_name(name) { one(&format!("alias.{name}")) } else { Vec::new() }
        }
        "fortune" => one("welcome.fortune"),
        "date" => one("welcome.date"),
        "prompt" => one("prompt"),
        "bindkey" if matches!(words, ["bindkey", "-v" | "-e"] | ["bindkey", "-A", _, "main"]) => one("keys.mode"),
        "set" if matches!(words, ["set", "-o", "vi" | "emacs"]) => one("keys.mode"),
        "setopt" | "unsetopt" => words[1..]
            .iter()
            .filter_map(|w| {
                let o = w.to_ascii_lowercase().replace('_', "");
                let o = o
                    .strip_prefix("no")
                    .filter(|r| r.starts_with("hist") || r.starts_with("share"))
                    .unwrap_or(&o)
                    .to_string();
                match o.as_str() {
                    "sharehistory" => Some("history.share".to_string()),
                    "histignorealldups" | "histignoredups" => Some("history.ignore_dups".to_string()),
                    _ => None,
                }
            })
            .collect(),
        "zstyle" if t.contains(":completion:") && t.contains("matcher-list") => one("completion.ignore_case"),
        "zstyle" if t.contains(":completion:") && words.get(2) == Some(&"menu") => one("completion.menu"),
        _ => {
            // NAME=value, after export or typeset if any.
            let w = if matches!(first, "export" | "typeset" | "declare" | "local") {
                words.iter().skip(1).find(|w| !w.starts_with('-')).copied().unwrap_or("")
            } else {
                first
            };
            match w.split_once('=').map(|(n, _)| n).unwrap_or("") {
                "EDITOR" => one("editor.terminal"),
                "VISUAL" => one("editor.visual"),
                "PROMPT" | "PS1" => one("prompt"),
                "HISTSIZE" | "SAVEHIST" | "HISTFILESIZE" => one("history.size"),
                "HISTFILE" => one("history.file"),
                "HISTCONTROL" => one("history.ignore_dups"),
                _ => Vec::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defaults in a shell file's table: `key value` (zsh) or
    /// `[key]=value` (bash) lines between its opening line and `)`.
    fn table(text: &str, open: &str) -> Vec<(String, String)> {
        let start = text.find(open).unwrap_or_else(|| panic!("{open}")) + open.len();
        let body = &text[start..start + text[start..].find("\n)").unwrap()];
        body.lines()
            .map(|l| l.split(" #").next().unwrap().trim())
            .filter(|l| !l.is_empty())
            .map(|l| {
                let (k, v) = match l.strip_prefix('[') {
                    Some(r) => r.split_once("]=").unwrap(),
                    None => l.split_once(char::is_whitespace).unwrap(),
                };
                (k.trim().to_string(), v.trim().trim_matches('\'').to_string())
            })
            .collect()
    }

    #[test]
    fn the_defaults_are_the_shell_files_own() {
        let zsh = include_str!("../../../data/shell/zshrc");
        let bash = include_str!("../../../data/shell/bashrc");
        let ours: Vec<(String, String)> = KEYS.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut z = table(zsh, "typeset -gA VG_DEFAULTS=(");
        let mut b = table(bash, "declare -gA VG_DEFAULTS=(");
        let mut o = ours.clone();
        z.sort();
        b.sort();
        o.sort();
        assert_eq!(z, o, "zshrc");
        assert_eq!(b, o, "bashrc");
        let aliases: Vec<(String, String)> = ALIASES.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        assert_eq!(table(zsh, "typeset -gA VG_ALIASES=("), aliases, "zshrc aliases");
        assert_eq!(table(bash, "declare -gA VG_ALIASES=("), aliases, "bashrc aliases");
        for k in THEME_KEYS {
            assert!(default_of(k).is_some(), "{k}");
        }
    }

    #[test]
    fn a_change_keeps_every_other_line() {
        let text = "# mine\nalias.rm = rm -I\n\nnot a setting\nunknown.key=1\nhistory.share=yes\nprompt.dir_color=4\n";
        let mut c = Conf::parse(text);
        assert_eq!(c.value("prompt.dir_color"), "4");
        assert_eq!(c.value("prompt.user_color"), "2", "default");
        c.set("prompt.dir_color", "6");
        assert_eq!(
            c.text(),
            "# mine\nalias.rm = rm -I\n\nnot a setting\nunknown.key=1\nhistory.share=yes\nprompt.dir_color=6\n",
            "changed in place"
        );
        c.set("keys.mode", "vi");
        assert!(c.text().ends_with("prompt.dir_color=6\nkeys.mode=vi\n"), "added at the end");
        c.set("history.share", "no");
        assert!(!c.text().contains("history.share"), "back at the default: the line goes");
        assert!(c.text().starts_with("# mine\nalias.rm = rm -I\n\nnot a setting\nunknown.key=1\n"));
    }

    #[test]
    fn the_last_line_counts_and_a_default_clears_all() {
        let mut c = Conf::parse("keys.mode=vi\n# x\n keys.mode = emacs\nkeys . mode=vi\n");
        assert_eq!(c.get("keys.mode"), Some("vi"), "spaces in a key are taken out, as the shells do");
        c.set("keys.mode", "vi");
        assert_eq!(c.text(), "keys.mode=vi\n# x\n keys.mode = emacs\nkeys.mode=vi\n", "the last one changed");
        c.set("keys.mode", "emacs");
        assert_eq!(c.text(), "# x\n", "every line of the key goes, or an earlier one would count");
        assert_eq!(Conf::parse("").text(), "");
    }

    #[test]
    fn aliases_defaults_off_and_own() {
        let mut c = Conf::parse("alias.rm=rm -I\nalias.ll = ls -l\n");
        let a = c.aliases();
        assert_eq!(a[0], ("ls".into(), "ls --color=auto".into(), true));
        assert_eq!(&a[5..], &[("ll".into(), "ls -l".into(), false), ("rm".into(), "rm -I".into(), false)]);
        c.set_alias("df", None);
        assert_eq!(c.get("alias.df"), Some(""), "a default turned off");
        assert_eq!(c.aliases()[2], ("df".into(), "".into(), true));
        c.set_alias("df", Some("df -h"));
        assert!(!c.names("alias.df"), "back to the default: no line");
        c.set_alias("rm", None);
        assert!(!c.names("alias.rm"), "one of theirs removed");
        c.set_alias("ll", Some("ls -lh"));
        assert_eq!(c.text(), "alias.ll=ls -lh\n");
        assert!(valid_alias_name("ll") && valid_alias_name("...") && !valid_alias_name("a b"));
        assert!(!valid_alias_name("x=y") && !valid_alias_name("-x") && !valid_alias_name(""));
    }

    #[test]
    fn colors_as_the_shells_take_them() {
        assert_eq!(color_index("2", "2"), Some(2));
        assert_eq!(color_index("Magenta", "2"), Some(5));
        assert_eq!(color_index("default", "2"), None);
        assert_eq!(color_index("208", "2"), Some(208));
        assert_eq!(color_index("}evil", "13"), Some(13), "falls back");
        assert_eq!(color_index("256", "15"), Some(15));
        assert_eq!(color_index("0002", "9"), Some(9), "more than three digits");
    }

    #[test]
    fn the_preview_s_prompt() {
        let c = Conf::parse("");
        let v = |k: &str| c.value(k);
        let text = |p: Vec<(String, Option<u8>)>| p.iter().map(|(t, _)| t.as_str()).collect::<String>();
        let p = prompt_pieces(&v, false, "dave", "box", "~/src");
        assert_eq!(text(p.clone()), "dave @ box : ~/src : ");
        assert_eq!(p[0].1, Some(2));
        assert_eq!(p[1].1, Some(15));
        let r = prompt_pieces(&v, true, "root", "box", "/etc");
        assert_eq!((r[0].1, r[1].1, r[2].1), (Some(9), Some(9), Some(13)), "red root: name and separators");
        let classic = builtin_themes().into_iter().find(|t| t.name == "Classic").unwrap();
        let v = |k: &str| classic.value(k);
        assert_eq!(text(prompt_pieces(&v, false, "dave", "box", "~")), "dave@box:~$ ");
        assert_eq!(text(prompt_pieces(&v, true, "root", "box", "~")), "root@box:~# ");
        assert_eq!(prompt_pieces(&v, false, "d", "b", "~")[1].1, None, "default: the terminal's own");
    }

    #[test]
    fn themes_apply_and_are_recognized() {
        let themes = builtin_themes();
        assert_eq!(themes.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Vergence", "Plain", "Classic"]);
        for t in &themes {
            for k in THEME_KEYS {
                assert!(t.values.iter().any(|(tk, _)| tk == k), "{} names {k}", t.name);
            }
        }
        let mut c = Conf::parse("# mine\nkeys.mode=vi\n");
        assert!(themes[0].shown_by(&c), "no prompt lines: Vergence's");
        themes[2].apply(&mut c);
        assert!(themes[2].shown_by(&c) && !themes[0].shown_by(&c));
        assert!(c.text().starts_with("# mine\nkeys.mode=vi\nprompt.layout=classic\n"));
        themes[0].apply(&mut c);
        assert_eq!(c.text(), "# mine\nkeys.mode=vi\n", "Vergence's: all defaults, no lines");
    }

    #[test]
    fn own_themes_saved_listed_deleted() {
        let dir = std::env::temp_dir().join(format!("vergence-shell-themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = Conf::default();
        c.set("prompt.dir_color", "4");
        let t = save_theme(&dir, "Blue path", &c).unwrap();
        assert!(t.shown_by(&c) && !t.builtin);
        assert!(save_theme(&dir, "blue PATH", &c).is_err(), "a name in use");
        assert!(save_theme(&dir, "classic", &c).is_err(), "a built-in's name");
        assert!(save_theme(&dir, "../x", &c).is_err());
        assert!(save_theme(&dir, ".hidden", &c).is_err());
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        let own = own_themes(&dir);
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].value("prompt.dir_color"), "4");
        assert!(delete_theme(&dir, &builtin_themes()[0]).is_err());
        delete_theme(&dir, &own[0]).unwrap();
        assert!(own_themes(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_rc_file_is_kept_never_written_over() {
        let dir = std::env::temp_dir().join(format!("vergence-shell-rc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        let text = starter("zsh", "/usr/share/vergence/zshrc");
        assert!(text.ends_with("this file is yours: add your own lines below.\nsource /usr/share/vergence/zshrc\n"));
        make_rc(&rc, &text).unwrap();
        assert!(make_rc(&rc, "other").is_err(), "never over a file");
        std::fs::write(&rc, "my own zshrc\n").unwrap();
        std::fs::write(dir.join(".zshrc.pre-vergence"), "an older copy\n").unwrap();
        let kept = start_fresh(&rc, &text).unwrap();
        assert_eq!(kept, dir.join(".zshrc.pre-vergence-2"), "the older copy is not written over");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "my own zshrc\n");
        assert_eq!(std::fs::read_to_string(dir.join(".zshrc.pre-vergence")).unwrap(), "an older copy\n");
        assert_eq!(std::fs::read_to_string(&rc).unwrap(), text);
        // A dotfiles link moves as the link; its target is untouched.
        let target = dir.join("dotfiles-zshrc");
        std::fs::write(&target, "linked\n").unwrap();
        std::fs::remove_file(&rc).unwrap();
        std::os::unix::fs::symlink(&target, &rc).unwrap();
        let kept = start_fresh(&rc, &text).unwrap();
        assert!(std::fs::symlink_metadata(&kept).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "linked\n");
        assert!(!std::fs::symlink_metadata(&rc).unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_person_s_rc_sets_itself() {
        let rc = "export EDITOR=vi
alias ll='ls -l'
# Vergence's zsh setup.
source /usr/share/vergence/zshrc

codex() {
  EDITOR=x command codex \"$@\"
}
if [ -n \"$SSH\" ]; then
  PROMPT='ssh> '
fi
alias rm='rm -I'
alias ls='ls -AFGhl --color --group-directories-first'
alias -g G='| grep'
export EDITOR=nano
bindkey -A viins main
bindkey '^R' history-incremental-search-backward
setopt SHARE_HISTORY no_hist_ignore_all_dups
HISTSIZE=100000
fortune | cowsay
echo \"\"
date && date -u
alias rm='rm -i'
";
        let o = overrides(rc, "/usr/share/vergence/zshrc");
        let keys: Vec<(&str, usize)> = o.iter().map(|o| (o.key.as_str(), o.line)).collect();
        assert_eq!(
            keys,
            [
                ("alias.ls", 13),
                ("alias.G", 14),
                ("editor.terminal", 15),
                ("keys.mode", 16),
                ("history.share", 18),
                ("history.ignore_dups", 18),
                ("history.size", 19),
                ("welcome.fortune", 20),
                ("welcome.date", 22),
                ("alias.rm", 23),
            ],
            "above the setup's line, in a function or a condition: not counted; the last line wins"
        );
        assert_eq!(o.last().unwrap().text, "alias rm='rm -i'");
        assert!(overrides("alias rm='rm -I'\n", "/usr/share/vergence/zshrc").is_empty(), "no setup line");
        let bash = overrides(
            "source /usr/share/vergence/bashrc\nset -o vi\nPS1='\\u$ '\nexport HISTCONTROL=ignoreboth\n",
            "/usr/share/vergence/bashrc",
        );
        assert_eq!(
            bash.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["keys.mode", "prompt", "history.ignore_dups"]
        );
    }

    #[test]
    fn prompt_frameworks_set_the_prompt() {
        let setup = "/usr/share/vergence/zshrc";
        let prompt_lines = |rc: &str| -> Vec<usize> {
            overrides(rc, setup).iter().filter(|o| o.key == "prompt").map(|o| o.line).collect()
        };
        let rc = format!(
            "ZSH_THEME=\"robbyrussell\"
source {setup}
source $ZSH/oh-my-zsh.sh
eval \"$(starship init zsh)\"
command -v oh-my-posh >/dev/null && eval \"$(oh-my-posh init zsh --config ~/x.omp.json)\"
source ~/powerlevel10k/powerlevel10k.zsh-theme
[[ ! -f ~/.p10k.zsh ]] || source ~/.p10k.zsh
zinit light romkatv/powerlevel10k
antigen theme robbyrussell
autoload -U promptinit; promptinit; prompt pure
alias ll='ls -l'; echo \"starship init is in quotes; not a command\"
"
        );
        // The last line that sets it wins, as for PROMPT=; each is seen alone below.
        assert_eq!(prompt_lines(&rc), [10]);
        for (line, wanted) in rc.lines().enumerate().skip(2) {
            let one = format!("ZSH_THEME=\"robbyrussell\"\nsource {setup}\n{wanted}\n");
            let expect: &[usize] = if line == 10 { &[] } else { &[3] };
            assert_eq!(prompt_lines(&one), expect, "{wanted}");
        }
        // oh-my-zsh with no theme leaves the prompt alone; an empty one too.
        assert!(prompt_lines(&format!("source {setup}\nsource $ZSH/oh-my-zsh.sh\n")).is_empty());
        assert!(prompt_lines(&format!("ZSH_THEME=\"\"\nsource {setup}\nsource $ZSH/oh-my-zsh.sh\n")).is_empty());
        assert!(
            prompt_lines(&format!("export ZSH_THEME=\"agnoster\"\nsource {setup}\nsource $ZSH/oh-my-zsh.sh\n")) == [3]
        );
        // Above the setup's line, or inside a condition: not counted.
        assert!(prompt_lines(&format!("eval \"$(starship init zsh)\"\nsource {setup}\n")).is_empty());
        assert!(
            prompt_lines(&format!("source {setup}\nif true; then\n  eval \"$(starship init zsh)\"\nfi\n")).is_empty()
        );
        // bash: starship, oh-my-bash and bash-it with a theme.
        let b = "/usr/share/vergence/bashrc";
        let bash = |rc: &str| overrides(rc, b).iter().filter(|o| o.key == "prompt").count();
        assert_eq!(bash(&format!("source {b}\neval \"$(starship init bash)\"\n")), 1);
        assert_eq!(bash(&format!("OSH_THEME=\"font\"\nsource {b}\nsource \"$OSH\"/oh-my-bash.sh\n")), 1);
        assert_eq!(bash(&format!("export BASH_IT_THEME='bobby'\nsource {b}\nsource \"$BASH_IT\"/bash_it.sh\n")), 1);
        // A line's other commands still count: alias then a prompt.
        let both = overrides(&format!("source {setup}\nalias ll='ls -l'; eval \"$(starship init zsh)\"\n"), setup);
        assert_eq!(both.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["alias.ll", "prompt"]);
    }

    #[test]
    fn the_file_is_replaced_whole_and_links_stay() {
        let dir = std::env::temp_dir().join(format!("vergence-shell-conf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
        let real = dir.join("dotfiles/shell.conf");
        std::fs::write(&real, "# kept\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("shell.conf");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let mut c = read(&link).unwrap();
        c.set("keys.mode", "vi");
        write(&link, &c).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "still a link");
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "# kept\nkeys.mode=vi\n");
        assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600, "its permissions kept");
        assert_eq!(std::fs::read_dir(dir.join("dotfiles")).unwrap().count(), 1, "nothing left beside it");
        std::fs::write(&real, b"a\0b").unwrap();
        assert!(read(&real).is_err(), "not text: not touched");
        assert_eq!(read(&dir.join("none")).unwrap(), Conf::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
