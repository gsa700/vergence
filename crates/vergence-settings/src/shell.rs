// Settings > Shell: the prompt's theme (picked, designed, saved), the login
// shell (zsh or bash), and the rest of shell.conf: history, keys,
// completion, the welcome, editors and aliases. Both shell setups
// (data/shell/zshrc, bashrc) read ~/.config/vergence/shell.conf and pick a
// change up at their next prompt; this page writes only that file and the
// person's own themes (shellconf.rs), never ~/.zshrc or ~/.bashrc. The
// login shell goes through vdm's prompt (login-shell.set).

use super::*;
use crate::shellconf::{self, Conf, Theme as PromptTheme};

/// The choices for history.size; a value set by hand is shown as it is.
const HISTORY_SIZES: [(&str, u64); 5] =
    [("500", 500), ("1,000", 1000), ("2,000", 2000), ("5,000", 5000), ("10,000", 10_000)];

/// The colors a prompt theme picks from: the terminal's 16.
const COLOR_KEYS: [(&str, &str); 5] = [
    ("prompt.user_color", "Your name"),
    ("prompt.host_color", "Computer"),
    ("prompt.dir_color", "Folder"),
    ("prompt.sep_color", "Separators"),
    ("prompt.root_color", "As root"),
];

/// What the page holds between frames.
#[derive(Default)]
pub struct ShellState {
    /// shell.conf as read, or why it is left alone.
    conf: Option<Result<Conf, String>>,
    themes: Vec<PromptTheme>,
    theme_name: String,
    /// A change waiting for a second click: a theme to delete, or a smaller history.
    confirm: Option<Confirm>,
    alias_name: String,
    alias_command: String,
    editor_terminal: String,
    editor_visual: String,
    history_file: String,
    /// The login shell's path (/etc/passwd).
    login: Option<String>,
    /// The offered shells that are installed: name and path.
    shells: Vec<(&'static str, String)>,
    copied: bool,
    /// The login shell's rc file ("~/.zshrc"), and its lines that set
    /// what settings set, below the setup's line (they win there).
    rc_label: String,
    overrides: Vec<shellconf::Override>,
    /// A login shell just changed: its name, for the dialog main.rs opens
    /// (it has the window).
    pub logout_ask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Confirm {
    DeleteTheme(String),
    HistorySize(u64),
    /// The rc file kept under another name and a starter written.
    StartFresh,
}

/// Whether the login shell's own rc file loads Vergence's setup; nothing
/// on the page reaches the shell where it does not.
struct RcStatus {
    shell: String,
    rc_name: &'static str,
    setup: String,
    /// There is a file (or a link) by that name.
    exists: bool,
}

#[derive(Debug, Clone)]
pub enum ShellMsg {
    Theme(usize),
    ThemeName(String),
    SaveTheme,
    /// One of the person's themes, by name (asks first).
    DeleteTheme(String),
    /// The waiting change done (true) or dropped.
    Confirm(bool),
    Layout(usize),
    Color(&'static str, Option<u8>),
    Switch(&'static str, bool),
    HistorySize(usize),
    Keys(usize),
    EditorTerminal(String),
    EditorVisual(String),
    HistoryFile(String),
    /// A text setting's field submitted: its key.
    Submit(&'static str),
    AliasName(String),
    AliasCommand(String),
    AddAlias,
    /// No rc file: the starter written.
    MakeRc,
    /// The rc file kept under another name, after asking.
    StartFresh,
    /// A default alias on or off.
    AliasSwitch(String, bool),
    RemoveAlias(String),
    LoginShell(usize),
    Elevated(Result<String, String>),
    /// A line to the clipboard (main.rs's update has the window).
    Copy(String),
    /// The Log Out dialog could not be opened from the login shell's dialog: why.
    LogOutFailed(String),
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
        .join("vergence")
}

fn conf_path() -> PathBuf {
    config_dir().join("shell.conf")
}

fn themes_dir() -> PathBuf {
    config_dir().join("shell-themes")
}

/// The account's login shell, as /etc/passwd says.
fn login_shell() -> Option<String> {
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid cannot fail.
    let uid = unsafe { getuid() };
    passwd_shell(&std::fs::read_to_string("/etc/passwd").ok()?, uid)
}

fn passwd_shell(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 7 && f[2].parse::<u32>().ok() == Some(uid)).then(|| f[6].trim().to_string())
    })
}

/// The installed setup file a shell's rc loads (`zshrc` or `bashrc`).
fn setup_file(shell: &str) -> Option<String> {
    ["/usr/share/vergence", "/usr/local/share/vergence"]
        .iter()
        .map(|d| format!("{d}/{shell}rc"))
        .find(|p| Path::new(p).is_file())
}

/// This computer's short name, as a prompt shows it.
fn host_name() -> String {
    let full = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .unwrap_or_default();
    let short = full.trim().split('.').next().unwrap_or("").to_string();
    if short.is_empty() { "computer".into() } else { short }
}

fn user_name() -> String {
    std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "you".into())
}

impl App {
    /// The login shell just changed (or a test asked): log out now, or later.
    pub fn login_shell_dialog(&mut self, window: &mut Window) {
        if let Some(shell) = self.shell.logout_ask.take() {
            window.open_window(vergence_widgets::window(LoginShellDialog {
                mail: self.mail.clone(),
                theme: Program::theme(self),
                shell,
            }));
        }
    }

    pub fn shell_read(&mut self) {
        let conf = shellconf::read(&conf_path());
        let s = &mut self.shell;
        if let Ok(c) = &conf {
            s.editor_terminal = c.value("editor.terminal");
            s.editor_visual = c.value("editor.visual");
            s.history_file = c.value("history.file");
        }
        s.conf = Some(conf);
        s.themes = shellconf::builtin_themes();
        s.themes.extend(shellconf::own_themes(&themes_dir()));
        s.login = login_shell();
        s.shells = vergence_dm::elevate::LOGIN_SHELLS
            .iter()
            .filter_map(|n| vergence_dm::elevate::login_shell_path(n).map(|p| (*n, p)))
            .collect();
        s.confirm = None;
        s.copied = false;
        // What the person's own rc file sets itself: shown, never changed.
        s.overrides = Vec::new();
        s.rc_label = String::new();
        if let Some(shell) = s.login.as_deref().and_then(|l| Path::new(l).file_name()).and_then(|n| n.to_str()) {
            let rc = match shell {
                "zsh" => Some(".zshrc"),
                "bash" => Some(".bashrc"),
                _ => None,
            };
            if let (Some(rc), Some(setup)) = (rc, setup_file(shell)) {
                s.rc_label = format!("~/{rc}");
                if let Ok(text) = std::fs::read_to_string(home().join(rc)) {
                    s.overrides = shellconf::overrides(&text, &setup);
                }
            }
        }
    }

    /// A change to shell.conf, written at once; the open shells take it at
    /// their next prompt.
    fn shell_change(&mut self, f: impl FnOnce(&mut Conf)) {
        let path = conf_path();
        let Some(Ok(conf)) = &mut self.shell.conf else { return };
        f(conf);
        match shellconf::write(&path, conf) {
            Ok(()) => self.status.clear(),
            Err(e) => {
                self.status = format!("Not saved: {e}.");
                self.shell_read();
            }
        }
    }

    fn shell_conf(&self) -> Conf {
        match &self.shell.conf {
            Some(Ok(c)) => c.clone(),
            _ => Conf::default(),
        }
    }

    pub fn shell_message(&mut self, m: ShellMsg) {
        match m {
            ShellMsg::Theme(i) => {
                if let Some(t) = self.shell.themes.get(i).cloned() {
                    self.shell_change(|c| t.apply(c));
                }
            }
            ShellMsg::ThemeName(n) => self.shell.theme_name = n,
            ShellMsg::SaveTheme => {
                let name = self.shell.theme_name.trim().to_string();
                match shellconf::save_theme(&themes_dir(), &name, &self.shell_conf()) {
                    Ok(_) => {
                        self.shell.theme_name.clear();
                        self.shell_read();
                        self.status = format!("Saved the theme \u{201c}{name}\u{201d}.");
                    }
                    Err(e) => self.status = format!("Not saved: {e}."),
                }
            }
            ShellMsg::DeleteTheme(name) => {
                if self.shell.themes.iter().any(|t| !t.builtin && t.name == name) {
                    self.shell.confirm = Some(Confirm::DeleteTheme(name));
                }
            }
            ShellMsg::Confirm(yes) => match self.shell.confirm.take() {
                Some(Confirm::DeleteTheme(name)) if yes => {
                    if let Some(t) = self.shell.themes.iter().find(|t| t.name == name && !t.builtin).cloned() {
                        match shellconf::delete_theme(&themes_dir(), &t) {
                            Ok(()) => {
                                self.shell_read();
                                self.status =
                                    format!("Deleted the theme \u{201c}{name}\u{201d}; your prompt looks as it did.");
                            }
                            Err(e) => self.status = format!("Not deleted: {e}."),
                        }
                    }
                }
                Some(Confirm::HistorySize(n)) if yes => self.shell_change(|c| c.set("history.size", &n.to_string())),
                Some(Confirm::StartFresh) if yes => {
                    if let Some(rc) = self.shell_rc_status().filter(|r| r.exists) {
                        let path = home().join(rc.rc_name);
                        self.status = match shellconf::start_fresh(&path, &shellconf::starter(&rc.shell, &rc.setup)) {
                            Ok(kept) => format!(
                                "Your old ~/{} is kept as ~/{}; the new one loads Vergence's setup. New terminals use it.",
                                rc.rc_name,
                                kept.file_name().and_then(|n| n.to_str()).unwrap_or("")
                            ),
                            Err(e) => format!("Nothing changed: {e}."),
                        };
                    }
                }
                _ => {}
            },
            ShellMsg::Layout(i) => {
                let v = if i == 1 { "classic" } else { "vergence" };
                self.shell_change(|c| c.set("prompt.layout", v));
            }
            ShellMsg::Color(key, i) => {
                let v = i.map(|i| i.to_string()).unwrap_or_else(|| "default".into());
                self.shell_change(|c| c.set(key, &v));
            }
            ShellMsg::Switch(key, on) => self.shell_change(|c| c.set(key, if on { "yes" } else { "no" })),
            ShellMsg::HistorySize(i) => {
                let Some((_, n)) = HISTORY_SIZES.get(i) else { return };
                let now = self.shell_conf().value("history.size").parse::<u64>().unwrap_or(10_000);
                // Fewer lines is the one change that loses something: the
                // shells cut their history file down to the new size.
                if *n < now {
                    self.shell.confirm = Some(Confirm::HistorySize(*n));
                } else {
                    self.shell_change(|c| c.set("history.size", &n.to_string()));
                }
            }
            ShellMsg::Keys(i) => self.shell_change(|c| c.set("keys.mode", if i == 1 { "vi" } else { "emacs" })),
            ShellMsg::EditorTerminal(t) => self.shell.editor_terminal = t,
            ShellMsg::EditorVisual(t) => self.shell.editor_visual = t,
            ShellMsg::HistoryFile(t) => self.shell.history_file = t,
            ShellMsg::Submit(key) => {
                let v = match key {
                    "editor.terminal" => self.shell.editor_terminal.clone(),
                    "editor.visual" => self.shell.editor_visual.clone(),
                    "history.file" => self.shell.history_file.clone(),
                    _ => return,
                };
                let v = if v.trim().is_empty() { shellconf::default_of(key).unwrap_or("").to_string() } else { v };
                self.shell_change(|c| c.set(key, &v));
                self.shell_read();
            }
            ShellMsg::AliasName(t) => self.shell.alias_name = t,
            ShellMsg::AliasCommand(t) => self.shell.alias_command = t,
            ShellMsg::AddAlias => {
                let (name, command) =
                    (self.shell.alias_name.trim().to_string(), self.shell.alias_command.trim().to_string());
                if let Some(o) = self.shell_override(&format!("alias.{name}")) {
                    self.status = format!(
                        "Line {} of your {} sets \u{201c}{name}\u{201d}; change it there.",
                        o.line, self.shell.rc_label
                    );
                } else if !shellconf::valid_alias_name(&name) {
                    self.status = "An alias's name is letters, digits, '.', '_' and '-'.".into();
                } else if command.is_empty() {
                    self.status = format!("Type the command \u{201c}{name}\u{201d} stands for.");
                } else {
                    self.shell_change(|c| c.set_alias(&name, Some(&command)));
                    self.shell.alias_name.clear();
                    self.shell.alias_command.clear();
                }
            }
            ShellMsg::AliasSwitch(name, on) => {
                let default = shellconf::ALIASES.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
                self.shell_change(|c| c.set_alias(&name, if on { default } else { None }));
            }
            ShellMsg::RemoveAlias(name) => self.shell_change(|c| c.set_alias(&name, None)),
            ShellMsg::LoginShell(i) => {
                let Some((name, path)) = self.shell.shells.get(i).cloned() else { return };
                if self.shell.login.as_deref() == Some(path.as_str()) {
                    return;
                }
                self.status = "Waiting for your answer at the prompt\u{2026}".into();
                let mail = self.mail.clone();
                let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
                    let r = vergence_dm::elevate::request(&["login-shell.set", name]);
                    mail.send(Message::Shell(ShellMsg::Elevated(r)));
                });
            }
            ShellMsg::Elevated(r) => {
                // The new shell's rc file, and what it sets, read at once.
                self.shell_read();
                if r.is_ok() {
                    let name =
                        self.shell.login.as_deref().and_then(|l| Path::new(l).file_name()).and_then(|n| n.to_str());
                    self.shell.logout_ask = Some(name.unwrap_or("the new shell").to_string());
                }
                self.status = match r {
                    // Terminal starts $SHELL, which is set when the session begins.
                    Ok(t) => format!(
                        "Done: {t}. Log out and back in to start it; terminals open now keep the shell they have."
                    ),
                    Err(t) => format!("Not done: {t}."),
                };
            }
            ShellMsg::Copy(_) => self.shell.copied = true,
            ShellMsg::LogOutFailed(why) => self.status = format!("Log out from the menu instead: {why}."),
            ShellMsg::MakeRc => {
                if let Some(rc) = self.shell_rc_status().filter(|r| !r.exists) {
                    let path = home().join(rc.rc_name);
                    self.status = match shellconf::make_rc(&path, &shellconf::starter(&rc.shell, &rc.setup)) {
                        Ok(()) => format!("Made ~/{}. New terminals load Vergence's setup.", rc.rc_name),
                        Err(e) => format!("Not made: {e}."),
                    };
                }
            }
            ShellMsg::StartFresh => {
                if self.shell_rc_status().is_some_and(|r| r.exists) {
                    self.shell.confirm = Some(Confirm::StartFresh);
                }
            }
        }
    }

    pub fn shell_page(&self) -> Element<Message> {
        let conf = match &self.shell.conf {
            Some(Ok(c)) => c.clone(),
            Some(Err(e)) => {
                return self.page_layout(
                    "Shell",
                    "Your shell's prompt, history, keys and aliases.",
                    vec![self.group(None, vec![setting("Your settings could not be read", e, space())])],
                );
            }
            None => Conf::default(),
        };
        // Which shell, and whether it loads the setup, before all that needs it.
        let mut items: Vec<Element<Message>> = vec![self.shell_login_group()];
        if !self.shell.overrides.is_empty() {
            let n = self.shell.overrides.len();
            let rc = &self.shell.rc_label;
            items.push(self.group(None, vec![setting(
                &format!("Your {rc} sets {n} of these {} itself", if n == 1 { "setting" } else { "settings" }),
                &format!("Its lines below the one that loads Vergence's setup run after it, so they win in your shells. Those settings show here as yours: change them in your {rc}, or take a line out there and this page sets that again."),
                space(),
            )]));
        }
        items.extend([
            self.group(None, vec![self.shell_preview(&conf)]),
            self.shell_theme_group(&conf),
            self.shell_look_group(&conf),
            self.shell_history_group(&conf),
            self.group(Some("Keys and completion"), vec![
                self.shell_row(
                    "keys.mode",
                    "Editing keys",
                    "How keys edit the command line: Emacs's (Ctrl+A, Ctrl+E) or vi's (Esc, then vi's keys).",
                    choice(
                        vec!["Emacs".into(), "vi".into()],
                        Some(usize::from(conf.value("keys.mode").eq_ignore_ascii_case("vi"))),
                        |i| Message::Shell(ShellMsg::Keys(i)),
                    )
                    .width(Length::Fixed(120.0))
                    .name("Editing keys"),
                ),
                self.shell_switch(&conf, "completion.ignore_case", "Completion ignores case", "Tab completes doc to Documents."),
                self.shell_switch(&conf, "completion.menu", "Completion menu", "Tab twice shows a menu to move through with the arrows. zsh only."),
            ]),
            self.group(Some("When a terminal opens"), vec![
                self.shell_switch(&conf, "welcome.fortune", "A fortune", "A saying from fortune, if it is installed (in cowsay's balloon if that is too)."),
                self.shell_switch(&conf, "welcome.date", "The date", "Today's date and time here and in UTC."),
            ]),
            self.group(Some("Editors"), vec![
                self.shell_field("Terminal editor", "EDITOR: what git and others open in the terminal. Used only if it is installed.", &self.shell.editor_terminal, "editor.terminal", ShellMsg::EditorTerminal),
                self.shell_field("Window editor", "VISUAL: the editor in a window of its own. Used only if it is installed.", &self.shell.editor_visual, "editor.visual", ShellMsg::EditorVisual),
            ]),
            self.shell_alias_group(&conf),
            self.advanced("shell", vec![self.shell_switch(
                &conf,
                "terminal.integration",
                "Tell Terminal where you are",
                "The folder (new tabs open there), where each prompt starts (Ctrl+Shift+Up and Down move between them) and the tab's title.",
            )]),
            self.status_line(),
        ]);
        self.page_layout(
            "Shell",
            "Your shell's prompt, history, keys and aliases, for zsh and bash alike. Open terminals take a change at their next prompt.",
            items,
        )
    }

    /// The terminal's colors as Terminal draws them now (vergence-look).
    fn shell_term_colors(&self) -> vergence_look::TermColors {
        let text = toml::to_string(&self.desktop).unwrap_or_default();
        vergence_look::term_colors(&text, vergence_ui::content_light(&text, "[terminal]", false))
    }

    /// The prompt as you and as root, in Terminal's colors and font.
    fn shell_preview(&self, conf: &Conf) -> Element<Message> {
        let tc = self.shell_term_colors();
        let (user, host) = (user_name(), host_name());
        let v = |k: &str| conf.value(k);
        let blank = shellconf::yes(&conf.value("prompt.blank_line"));
        let mine = shellconf::prompt_pieces(&v, false, &user, &host, "~/Projects");
        let root = shellconf::prompt_pieces(&v, true, "root", &host, "/etc");
        // "hello", (blank), your prompt, (blank), root's.
        let rows = if blank { 5.0 } else { 3.0 };
        let size = self.theme().mono_size.max(9.0);
        let line_h = (size * 1.45).round();
        let floor = if tc.light { vergence_look::TERM_LIGHT_FLOOR } else { 0.0 };
        let rgb = |v: u32| vergence_look::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        let ink = move |c: Option<u8>| {
            let r = match c {
                Some(i) => vergence_look::readable(rgb(vergence_look::term_indexed(&tc, i)), rgb(tc.bg), floor),
                None => rgb(tc.fg),
            };
            Color::rgb(r.0, r.1, r.2)
        };
        drawing(move |scene: &mut Scene, fonts: &mut Fonts, r: Rect, t: &Theme| {
            let bg = rgb(tc.bg);
            scene.fill_rounded(r, 8.0, Color::rgb(bg.0, bg.1, bg.2));
            let Some(face) = fonts.face(&t.mono, 400, false).or_else(|| fonts.face("monospace", 400, false)) else {
                return;
            };
            let m = fonts.metrics(face, size);
            let mut y = r.y + 12.0;
            for (pieces, after, earlier) in [(&mine, "ls", "hello"), (&root, "", "")] {
                // A line of the last command's output, so the blank line shows.
                if !earlier.is_empty() {
                    text(scene, fonts, face, size, ink(None), Point::new(r.x + 14.0, (y + m.ascent).round()), earlier);
                    y += line_h;
                }
                if blank {
                    y += line_h;
                }
                let mut x = r.x + 14.0;
                let base = (y + m.ascent).round();
                for (s, c) in pieces.iter() {
                    x += text(scene, fonts, face, size, ink(*c), Point::new(x.round(), base), s);
                }
                text(scene, fonts, face, size, ink(None), Point::new(x.round(), base), after);
                y += line_h;
            }
        })
        .width(Length::FILL)
        .height(Length::Fixed(24.0 + rows * line_h))
        .name("Prompt preview")
    }

    fn shell_theme_group(&self, conf: &Conf) -> Element<Message> {
        let mut names: Vec<String> = self.shell.themes.iter().map(|t| t.name.clone()).collect();
        let shown = self.shell.themes.iter().position(|t| t.shown_by(conf));
        let at = shown.unwrap_or_else(|| {
            names.push("Your own (not saved)".into());
            names.len() - 1
        });
        let controls = vec![
            choice(names, Some(at), |i| Message::Shell(ShellMsg::Theme(i)))
                .width(Length::Fixed(200.0))
                .name("Prompt theme"),
        ];
        let mut rows = vec![
            self.shell_row(
                "prompt",
                "Theme",
                "The prompt's layout and colors. Vergence's themes stay as they are; change one, then save it under a name of yours.",
                row(controls).spacing(8.0).align(Align::Center),
            ),
            setting(
                "Save as",
                "Your themes are files in ~/.config/vergence/shell-themes, to copy to other computers.",
                row(vec![
                    field(self.shell.theme_name.clone(), |s| Message::Shell(ShellMsg::ThemeName(s)))
                        .placeholder("Name")
                        .on_submit(Message::Shell(ShellMsg::SaveTheme))
                        .width(Length::Fixed(160.0))
                        .name("New theme's name"),
                    button(label("Save").size(12.0))
                        .on_press_if(!self.shell.theme_name.trim().is_empty(), Message::Shell(ShellMsg::SaveTheme))
                        .name("Save the theme"),
                ])
                .spacing(8.0)
                .align(Align::Center),
            ),
        ];
        // The person's own themes, each deletable without applying it first.
        for (i, t) in self.shell.themes.iter().enumerate().filter(|(_, t)| !t.builtin) {
            if self.shell.confirm == Some(Confirm::DeleteTheme(t.name.clone())) {
                rows.push(self.shell_confirm_row(&Confirm::DeleteTheme(t.name.clone())));
                continue;
            }
            rows.push(setting(
                &t.name,
                if shown == Some(i) { "Your theme, shown now." } else { "Your theme." },
                button(label("Delete").size(12.0))
                    .on_press(Message::Shell(ShellMsg::DeleteTheme(t.name.clone())))
                    .name(format!("Delete the theme {}", t.name)),
            ));
        }
        self.group(Some("Prompt theme"), rows)
    }

    fn shell_look_group(&self, conf: &Conf) -> Element<Message> {
        let tc = self.shell_term_colors();
        let classic = conf.value("prompt.layout").eq_ignore_ascii_case("classic");
        let mut rows = vec![
            self.shell_row(
                "prompt.layout",
                "Layout",
                if classic { "user@computer:folder$, # as root." } else { "user @ computer : folder :" },
                choice(vec!["Vergence".into(), "Classic".into()], Some(usize::from(classic)), |i| {
                    Message::Shell(ShellMsg::Layout(i))
                })
                .width(Length::Fixed(120.0))
                .name("Prompt layout"),
            ),
            self.shell_switch(
                conf,
                "prompt.blank_line",
                "Blank line",
                "An empty line before each prompt, between one command's output and the next.",
            ),
        ];
        for (key, name) in COLOR_KEYS {
            if key == "prompt.root_color" {
                rows.push(self.shell_switch(
                    conf,
                    "prompt.root_red",
                    "Red as root",
                    "As root your name and the separators take the color below, as Terminal's tab turns red.",
                ));
            }
            rows.push(self.shell_row(key, name, "", self.shell_swatches(conf, key, name, &tc)));
        }
        self.group(Some("Prompt look"), rows)
    }

    /// The terminal's 16 colors and "the terminal's own" for one setting.
    fn shell_swatches(
        &self,
        conf: &Conf,
        key: &'static str,
        name: &str,
        tc: &vergence_look::TermColors,
    ) -> Element<Message> {
        let now = shellconf::color_index(&conf.value(key), shellconf::default_of(key).unwrap_or("default"));
        let edge = self.text_color();
        let line = self.line_color();
        let fg = Color::rgb((tc.fg >> 16) as u8, (tc.fg >> 8) as u8, tc.fg as u8);
        let bg = Color::rgb((tc.bg >> 16) as u8, (tc.bg >> 8) as u8, tc.bg as u8);
        let mut cells = vec![
            button(label("Aa").size(9.0).color(fg))
                .padding(0.0)
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(16.0))
                .look(ButtonLook::Custom {
                    fill: Some(bg),
                    edge: Some(if now.is_none() { (edge, 2.0) } else { (line, 1.0) }),
                    radius: 4.0,
                })
                .on_press(Message::Shell(ShellMsg::Color(key, None)))
                .name(format!("{name}: the terminal's own text color")),
        ];
        for i in 0..16u8 {
            let v = tc.ansi[i as usize];
            cells.push(
                button(space())
                    .padding(0.0)
                    .width(Length::Fixed(16.0))
                    .height(Length::Fixed(16.0))
                    .look(ButtonLook::Custom {
                        fill: Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)),
                        edge: Some(if now == Some(i) { (edge, 2.0) } else { (line, 1.0) }),
                        radius: 4.0,
                    })
                    .on_press(Message::Shell(ShellMsg::Color(key, Some(i))))
                    .name(format!("{name}: {}", color_word(i))),
            );
        }
        if let Some(i) = now.filter(|i| *i >= 16) {
            cells.push(label(format!("{i}")).size(11.0).dim());
        }
        row(cells).spacing(3.0).align(Align::Center)
    }

    fn shell_login_group(&self) -> Element<Message> {
        let s = &self.shell;
        let mut names: Vec<String> = s.shells.iter().map(|(n, _)| n.to_string()).collect();
        let login = s.login.clone().unwrap_or_default();
        let login_name = Path::new(&login).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let at = s.shells.iter().position(|(n, p)| *p == login || *n == login_name).unwrap_or_else(|| {
            names.push(if login.is_empty() { "Unknown".into() } else { login.clone() });
            names.len() - 1
        });
        let mut rows = vec![setting(
            "Login shell",
            "The shell your terminals start. Changing it asks for your password, and takes effect the next time you log in.",
            choice(names, Some(at), |i| Message::Shell(ShellMsg::LoginShell(i)))
                .width(Length::Fixed(120.0))
                .name("Login shell"),
        )];
        rows.extend(self.shell_rc_rows());
        self.group(Some("Login shell"), rows)
    }

    /// The login shell's rc file and Vergence's setup, if it does not load it.
    fn shell_rc_status(&self) -> Option<RcStatus> {
        let login = self.shell.login.clone()?;
        let shell = Path::new(&login).file_name()?.to_str()?.to_string();
        let rc_name = match shell.as_str() {
            "zsh" => ".zshrc",
            "bash" => ".bashrc",
            _ => return None,
        };
        let setup = setup_file(&shell)?;
        let rc = home().join(rc_name);
        if std::fs::read_to_string(&rc).is_ok_and(|t| t.contains(&setup)) {
            return None;
        }
        Some(RcStatus { exists: std::fs::symlink_metadata(&rc).is_ok(), shell, rc_name, setup })
    }

    /// Under the login shell, when its rc file does not load the setup:
    /// without it nothing on the page reaches the shell. The person's file is never edited; it can
    /// be kept under another name for a fresh one, after asking.
    fn shell_rc_rows(&self) -> Vec<Element<Message>> {
        let Some(rc) = self.shell_rc_status() else { return Vec::new() };
        let line = format!("source {}", rc.setup);
        let copy = button(label(if self.shell.copied { "Copied" } else { "Copy the line" }).size(12.0))
            .on_press(Message::Shell(ShellMsg::Copy(line.clone())))
            .name("Copy the line");
        let (n, sh) = (rc.rc_name, rc.shell.as_str());
        let rows = if rc.exists {
            vec![
                setting(
                    &format!("Your ~/{n} does not load Vergence's setup"),
                    &format!(
                        "So these settings do not reach {sh}. Add this line {} your ~/{n}: {line}",
                        if sh == "bash" { "at the end of" } else { "to" }
                    ),
                    copy,
                ),
                if self.shell.confirm == Some(Confirm::StartFresh) {
                    self.shell_confirm_row(&Confirm::StartFresh)
                } else {
                    setting(
                        "Or start fresh",
                        &format!(
                            "Your ~/{n} is kept as ~/{n}.pre-vergence, and a new one loads Vergence's setup. Copy what you want from the old one into the new one, below its line."
                        ),
                        button(label("Start Fresh").size(12.0))
                            .on_press(Message::Shell(ShellMsg::StartFresh))
                            .name("Start fresh"),
                    )
                },
            ]
        } else {
            vec![setting(
                &format!("You have no ~/{n}"),
                &format!(
                    "So these settings do not reach {sh}. Make one that loads Vergence's setup ({line}); it is yours to add to."
                ),
                row(vec![
                    copy,
                    button(label(format!("Make ~/{n}")).size(12.0))
                        .on_press(Message::Shell(ShellMsg::MakeRc))
                        .name(format!("Make ~/{n}")),
                ])
                .spacing(8.0),
            )]
        };
        rows
    }

    fn shell_history_group(&self, conf: &Conf) -> Element<Message> {
        let size = conf.value("history.size").parse::<u64>().unwrap_or(10_000);
        let mut labels: Vec<String> = HISTORY_SIZES.iter().map(|(l, _)| l.to_string()).collect();
        let at = HISTORY_SIZES.iter().position(|(_, n)| *n == size).unwrap_or_else(|| {
            labels.push(size.to_string());
            labels.len() - 1
        });
        self.group(
            Some("History"),
            vec![
                self.shell_row(
                    "history.size",
                    "Commands kept",
                    "How many of your commands the history file keeps.",
                    choice(labels, Some(at), |i| Message::Shell(ShellMsg::HistorySize(i)))
                        .width(Length::Fixed(120.0))
                        .name("Commands kept"),
                ),
                match &self.shell.confirm {
                    Some(c @ Confirm::HistorySize(_)) => self.shell_confirm_row(c),
                    _ => space(),
                },
                self.shell_switch(
                    conf,
                    "history.share",
                    "Share between terminals",
                    "Up arrow brings back commands typed in other terminals too. Off: each terminal's own, all saved.",
                ),
                self.shell_switch(conf, "history.ignore_dups", "Skip repeats", "A command typed again is kept once."),
                self.shell_field(
                    "History file",
                    "zsh only; new terminals only. bash keeps ~/.bash_history.",
                    &self.shell.history_file,
                    "history.file",
                    ShellMsg::HistoryFile,
                ),
            ],
        )
    }

    fn shell_alias_group(&self, conf: &Conf) -> Element<Message> {
        let mut rows: Vec<Element<Message>> = Vec::new();
        for (name, command, default) in conf.aliases() {
            let control = if default {
                let n = name.clone();
                switch(!command.is_empty(), move |on| Message::Shell(ShellMsg::AliasSwitch(n.clone(), on)))
                    .name(format!("Alias {name}"))
            } else {
                button(label("Remove").size(12.0))
                    .on_press(Message::Shell(ShellMsg::RemoveAlias(name.clone())))
                    .name(format!("Remove the alias {name}"))
            };
            let detail = if command.is_empty() { "Off.".to_string() } else { command.clone() };
            rows.push(self.shell_row(&format!("alias.{name}"), &name, &detail, control));
        }
        // The person's own aliases the page has no line for: theirs, listed
        // so a name in use is seen before one is added.
        let listed: Vec<String> = conf.aliases().into_iter().map(|(n, ..)| format!("alias.{n}")).collect();
        for o in self.shell.overrides.iter().filter(|o| o.key.starts_with("alias.") && !listed.contains(&o.key)) {
            rows.push(self.shell_row(&o.key, &o.key["alias.".len()..], "", space()));
        }
        rows.push(setting(
            "Add",
            "A short word for a command. Adding one by a name in use changes it.",
            row(vec![
                field(self.shell.alias_name.clone(), |s| Message::Shell(ShellMsg::AliasName(s)))
                    .placeholder("ll")
                    .width(Length::Fixed(70.0))
                    .name("Alias name"),
                field(self.shell.alias_command.clone(), |s| Message::Shell(ShellMsg::AliasCommand(s)))
                    .placeholder("ls -l")
                    .on_submit(Message::Shell(ShellMsg::AddAlias))
                    .width(Length::Fixed(160.0))
                    .name("Alias command"),
                button(label("Add").size(12.0)).on_press(Message::Shell(ShellMsg::AddAlias)).name("Add the alias"),
            ])
            .spacing(6.0)
            .align(Align::Center),
        ));
        self.group(Some("Aliases"), rows)
    }

    /// The line of the person's rc file that sets a setting itself, if one does.
    fn shell_override(&self, key: &str) -> Option<&shellconf::Override> {
        self.shell.overrides.iter().find(|o| o.key == key || (o.key == "prompt" && key.starts_with("prompt")))
    }

    /// A setting's row; where the person's rc file sets it itself (and so
    /// wins), the line that does, in place of a control that would not take.
    fn shell_row(&self, key: &str, name: &str, detail: &str, control: Element<Message>) -> Element<Message> {
        match self.shell_override(key) {
            Some(o) => setting(
                name,
                &format!("Set by line {} of your {}: {}", o.line, self.shell.rc_label, short_name(&o.text, 70)),
                label(format!("In your {}", self.shell.rc_label)).size(11.0).dim(),
            ),
            None => setting(name, detail, control),
        }
    }

    /// A change that waits for a second click, as a row in its own group.
    fn shell_confirm_row(&self, c: &Confirm) -> Element<Message> {
        // A short question (a setting's name does not wrap), what it means below.
        let (what, why, yes) = match c {
            Confirm::DeleteTheme(n) => (
                format!("Delete \u{201c}{n}\u{201d}?"),
                "The theme's file goes; your prompt keeps its look.".to_string(),
                "Delete",
            ),
            Confirm::StartFresh => {
                let n = self.shell_rc_status().map(|r| r.rc_name).unwrap_or(".zshrc");
                (
                    "Start fresh?".to_string(),
                    format!(
                        "Your ~/{n} is kept as ~/{n}.pre-vergence, nothing in it deleted, and a new one loads Vergence's setup."
                    ),
                    "Start Fresh",
                )
            }
            Confirm::HistorySize(n) => (
                format!("Keep only {n} commands?"),
                "Older ones are dropped from your history file the next time a shell saves it.".to_string(),
                "Keep fewer",
            ),
        };
        setting(
            &what,
            &why,
            row(vec![
                button(label("Cancel").size(12.0)).on_press(Message::Shell(ShellMsg::Confirm(false))).name("Cancel"),
                button(label(yes).size(12.0)).on_press(Message::Shell(ShellMsg::Confirm(true))).name(yes),
            ])
            .spacing(8.0),
        )
    }

    fn shell_switch(&self, conf: &Conf, key: &'static str, name: &str, detail: &str) -> Element<Message> {
        self.shell_row(
            key,
            name,
            detail,
            switch(shellconf::yes(&conf.value(key)), move |on| Message::Shell(ShellMsg::Switch(key, on))).name(name),
        )
    }

    fn shell_field(
        &self,
        name: &str,
        detail: &str,
        value: &str,
        key: &'static str,
        msg: fn(String) -> ShellMsg,
    ) -> Element<Message> {
        self.shell_row(
            key,
            name,
            detail,
            field(value.to_string(), move |s| Message::Shell(msg(s)))
                .placeholder(shellconf::default_of(key).unwrap_or(""))
                .on_submit(Message::Shell(ShellMsg::Submit(key)))
                .width(Length::Fixed(200.0))
                .name(name),
        )
    }
}

/// After the login shell changed: it starts at the next login (Terminal
/// starts the $SHELL the session began with), so the dialog offers to log
/// out now. Log Out… opens the desktop's own Log Out dialog (bus v60), where
/// apps are asked to close first; Later closes this one.
pub struct LoginShellDialog {
    pub mail: Mail,
    pub theme: Theme,
    pub shell: String,
}

#[derive(Debug, Clone)]
pub enum LoginShellMsg {
    LogOut,
    Later,
}

impl Program for LoginShellDialog {
    type Message = LoginShellMsg;
    fn title(&self) -> String {
        "Login shell changed".into()
    }
    fn app_id(&self) -> String {
        "vergence-settings".into()
    }
    fn theme(&self) -> Theme {
        self.theme.clone()
    }
    fn view(&self, _: &Theme) -> Element<LoginShellMsg> {
        panel(
            column(vec![
                label(format!("Your login shell is now {}", self.shell)).size(15.0).weight(600),
                label("It starts the next time you log in. Terminals open now keep the shell they have.")
                    .dim()
                    .wrap()
                    .width(Length::FILL),
                row(vec![
                    space().width(Length::FILL),
                    // The safe answer is the accented one, and Enter's; going
                    // ahead takes a press of its own.
                    button(label("Log Out\u{2026}").size(12.0))
                        .padding(Padding::hv(4.0, 12.0))
                        .on_press(LoginShellMsg::LogOut)
                        .name("Log Out"),
                    button(label("Later").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(LoginShellMsg::Later)
                        .name("Later")
                        .takes_enter(),
                ])
                .spacing(8.0)
                .width(Length::FILL),
            ])
            .spacing(10.0)
            .width(Length::FILL),
        )
        .padding(20.0)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }
    fn update(&mut self, m: LoginShellMsg, window: &mut Window) {
        if matches!(m, LoginShellMsg::LogOut) {
            let mail = self.mail.clone();
            let _ = std::thread::Builder::new().name("log-out".into()).spawn(move || {
                let why = match vergence_protocol::Client::connect("vergence-settings") {
                    Ok(mut c) if c.speaks(60) => match c.request(|serial| ClientMsg::LogOutDialog { serial }) {
                        Ok(vergence_protocol::bus::ServerMsg::Done { .. }) => return,
                        Ok(vergence_protocol::bus::ServerMsg::Error { message, .. }) => message,
                        Ok(_) => "the desktop answered out of turn".into(),
                        Err(e) => e.to_string(),
                    },
                    Ok(_) => "this desktop is older than Settings".into(),
                    Err(e) => e.to_string(),
                };
                mail.send(Message::Shell(ShellMsg::LogOutFailed(why)));
            });
        }
        window.close();
    }
    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: true,
            min: (380.0, 150.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            ..Default::default()
        }
    }
    fn scale(&mut self, _: f32) -> bool {
        false
    }
}

/// A terminal color's name for people, 0 to 15.
fn color_word(i: u8) -> String {
    let base = shellconf::COLOR_NAMES[(i % 8) as usize];
    if i < 8 { base.to_string() } else { format!("bright {base}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_shell_is_passwd_s() {
        let p = "root:x:0:0::/root:/bin/bash\nalice:x:1000:1000:Alice:/home/alice:/bin/zsh\nshort:x:5\n";
        assert_eq!(passwd_shell(p, 1000).as_deref(), Some("/bin/zsh"));
        assert_eq!(passwd_shell(p, 0).as_deref(), Some("/bin/bash"));
        assert_eq!(passwd_shell(p, 5), None);
        assert_eq!(color_word(2), "green");
        assert_eq!(color_word(13), "bright magenta");
    }
}
