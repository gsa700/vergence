//! Suggestions as you type: a command's options (and subcommands) in a
//! popup by the cursor, read from its man page or `--help`
//! (vergence-options).
//!
//! The popup sits on top of the shell and never edits its line. Tab, Enter
//! and the arrows stay the shell's; a suggestion is taken with Alt+Enter (or
//! a click), Alt+Up and Alt+Down move between them, and taking one sends
//! the rest of its word to the shell as typed keys, so history, undo and the
//! shell's own completion all keep working. It only ever looks at a prompt
//! (OSC 133;B to C): the line comes from the shell's report, or from the
//! screen where there is none (grid.rs, `typed_line`).
//!
//! This file is what the popup shows and why: the command and the word being
//! typed, read from the line, and the items for them. Drawing and keys are
//! the window's (draw.rs, input.rs).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use vergence_options::Options;

/// The most rows the popup shows at once.
pub const ROWS: usize = 8;

/// What's being typed: the command and the word at the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The command's name as typed (`ls`, `/usr/bin/ls`).
    pub command: String,
    /// The word the cursor is at the end of; empty after a space.
    pub word: String,
    /// Its place among the command's words: 1 for the first argument.
    pub position: usize,
    /// The word before it, if any (an option that may want an argument).
    pub previous: Option<String>,
    /// The first argument, when it may be a subcommand (`git commit -`): a
    /// plain word with more typed after it.
    pub subcommand: Option<String>,
}

impl Context {
    /// What its options are looked up by: `git commit` where a subcommand
    /// may have options of its own (git-commit(1)), else the command.
    pub fn key(&self) -> String {
        match &self.subcommand {
            Some(sub) => format!("{} {sub}", self.command),
            None => self.command.clone(),
        }
    }
}

/// Commands that run the command after them: their own words are skipped.
const WRAPPERS: &[&str] = &["sudo", "doas", "env", "nice", "nohup", "time", "exec", "command", "builtin", "noglob"];

/// The command and word at the cursor in a command line, or None where
/// there's nothing to suggest (inside quotes, no command yet).
pub fn context(line: &str, cursor: usize) -> Option<Context> {
    let before: String = line.chars().take(cursor).collect();
    // The command being typed starts after the last separator.
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = before.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(n) = chars.next() {
                    word.push(n);
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    word.push(n);
                }
                in_word = true;
            }
            (None, ';' | '|' | '&' | '(' | ')' | '\n' | '`') => {
                words.clear();
                word.clear();
                in_word = false;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            (None, c) => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return None;
    }
    let current = if in_word { word } else { String::new() };
    // Variables set for the command, and the commands that run another.
    let mut start = 0;
    while let Some(w) = words.get(start) {
        let assignment = w
            .split_once('=')
            .is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if assignment || WRAPPERS.contains(&w.as_str()) {
            start += 1;
            // A wrapper's own options: `sudo -u root`, `nice -n 5` (a value
            // after an option that is a number or a name is skipped too).
            while words.get(start).is_some_and(|w| w.starts_with('-')) {
                start += 1;
                if words.get(start).is_some_and(|w| w.parse::<i64>().is_ok() || matches!(w.as_str(), "root")) {
                    start += 1;
                }
            }
            continue;
        }
        break;
    }
    let words = &words[start..];
    let command = words.first()?.clone();
    if command.is_empty() || command.starts_with('-') {
        return None;
    }
    let subcommand = words.get(1).filter(|w| {
        words.len() >= 2
            && w.len() <= 32
            && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    });
    Some(Context {
        position: words.len(),
        previous: (words.len() >= 2).then(|| words[words.len() - 1].clone()),
        subcommand: subcommand.cloned(),
        command,
        word: current,
    })
}

/// One row of the popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The whole word it makes (`--color`).
    pub word: String,
    /// What the row says: the option's spellings (`-a, --all`), or a subcommand.
    pub label: String,
    /// The argument it takes (`WHEN`), dim after the label.
    pub arg: String,
    pub about: String,
    /// A folder: the path goes on, so no space after it.
    pub more: bool,
}

impl Item {
    /// What's sent to the shell when it's taken: the rest of its word, with
    /// the shell's special characters escaped, and a space.
    pub fn rest(&self, typed: &str) -> String {
        let rest = self.word.strip_prefix(typed).unwrap_or("");
        let mut out = String::with_capacity(rest.len() + 1);
        for c in rest.chars() {
            if c.is_whitespace() || "\\'\"`$&|;<>()[]{}*?!#~".contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        if !self.more {
            out.push(' ');
        }
        out
    }
}

/// The option an argument is for: the word before (`-f file`), or the word
/// itself before its `=` (`--file=x`). With what's typed of the value.
fn wanting<'a>(ctx: &'a Context, opts: &'a Options) -> Option<(&'a vergence_options::Arg, String, &'a str)> {
    if let Some((name, value)) = ctx.word.split_once('=')
        && name.starts_with("--")
    {
        let arg = opts.named(name)?.arg.as_ref()?;
        return Some((arg, format!("{name}="), value));
    }
    if ctx.word.starts_with('-') {
        return None;
    }
    let prev = ctx.previous.as_deref()?;
    let arg = opts.named(prev)?.arg.as_ref().filter(|a| !a.optional)?;
    Some((arg, String::new(), &ctx.word))
}

/// The rows for what's typed, from the command's options. `folder` is the
/// shell's, for file names.
pub fn items(ctx: &Context, opts: &Options, folder: Option<&std::path::Path>) -> Vec<Item> {
    let mut rows = all_items(ctx, opts, folder);
    // Taken, a row's word goes to the shell as typed keys, and a control
    // character in it (a file's name may hold any) would be one: Ctrl+U and
    // Ctrl+O in a name clear the line and run another.
    rows.retain(|i| !i.word.contains(char::is_control));
    rows
}

fn all_items(ctx: &Context, opts: &Options, folder: Option<&std::path::Path>) -> Vec<Item> {
    // An option's argument: values of its kind.
    if let Some((arg, prefix, typed)) = wanting(ctx, opts) {
        let rows: Vec<Item> = vergence_options::values::values(arg.kind, typed, folder)
            .into_iter()
            .map(|v| {
                // A path shows its last part; the word is the whole of it.
                let shown = v.text.trim_end_matches('/').rsplit('/').next().unwrap_or(&v.text).to_string();
                let label = if v.more { format!("{shown}/") } else { shown };
                Item { word: format!("{prefix}{}", v.text), label, arg: String::new(), about: v.about, more: v.more }
            })
            .collect();
        return if rows.len() == 1 && rows[0].word == ctx.word { Vec::new() } else { rows };
    }
    let rows: Vec<Item> = if ctx.word.starts_with('-') {
        opts.opts
            .iter()
            .filter_map(|o| {
                let word = o.names.iter().find(|n| n.starts_with(&ctx.word))?.clone();
                let arg = o.arg.as_ref().map(|a| if a.optional { format!("[{}]", a.name) } else { a.name.clone() });
                Some(Item {
                    word,
                    label: o.names.join(", "),
                    arg: arg.unwrap_or_default(),
                    about: o.about.clone(),
                    more: false,
                })
            })
            .collect()
    } else if ctx.position == 1 {
        // Subcommands, as the first argument.
        opts.subcommands
            .iter()
            .filter(|(w, _)| w.starts_with(&ctx.word))
            .map(|(w, about)| Item {
                word: w.clone(),
                label: w.clone(),
                arg: String::new(),
                about: about.clone(),
                more: false,
            })
            .collect()
    } else {
        Vec::new()
    };
    // A word typed in full, with nothing longer to choose: no list for it.
    if rows.len() == 1 && rows[0].word == ctx.word { Vec::new() } else { rows }
}

/// A command's options, by its key (`ls`, or `git commit`): a subcommand's
/// own man page (`git-commit`) where there is one, else the command's.
fn read_options(key: &str) -> Options {
    let (command, sub) = key.split_once(' ').unwrap_or((key, ""));
    let name = command.rsplit('/').next().unwrap_or(command);
    if !sub.is_empty()
        && let Some(o) = vergence_options::man::find(&format!("{name}-{sub}"))
            .and_then(|p| vergence_options::man::read(&p))
            .filter(|o| !o.opts.is_empty())
    {
        return o;
    }
    let path_var = std::env::var("PATH").unwrap_or_default();
    let path_var = format!("{path_var}:/usr/local/bin:/usr/bin:/bin:/usr/local/sbin:/usr/sbin:/sbin");
    match vergence_options::which(command, &path_var) {
        Some(path) => vergence_options::for_program(name, &path),
        // Not a program here (a shell function, a typo): its man page alone, if any.
        None => vergence_options::man::find(name).and_then(|p| vergence_options::man::read(&p)).unwrap_or_default(),
    }
}

/// A command's options as a reading thread sends them, and where they arrive.
type Results = (mpsc::Sender<(String, Options)>, Mutex<mpsc::Receiver<(String, Options)>>);

/// The popup's state in a window: what's known of each command, the rows
/// shown and which is chosen.
#[derive(Default)]
pub struct Suggest {
    /// Each command's options once read (a thread reads them: a man page is
    /// quick, a `--help` may take up to two seconds).
    known: HashMap<String, Arc<Options>>,
    asked: HashSet<String>,
    results: Option<Results>,
    /// Set when a command's options arrive, for the window to draw again.
    fresh: Arc<AtomicBool>,
    /// The line and cursor the rows were made for.
    for_line: Option<(String, usize)>,
    pub context: Option<Context>,
    pub items: Vec<Item>,
    pub chosen: usize,
    /// The first row shown (the list scrolls with the chosen one).
    pub first: usize,
    /// Esc: hidden until the word changes (the line up to the word's start).
    hidden_for: Option<String>,
    /// Tab went to the shell: its own list is up, ours stays hidden until another key.
    pub after_tab: bool,
    /// Where the rows were drawn: (top-left, row height, width), for clicks.
    pub drawn: Option<(f32, f32, f32, f32)>,
}

impl Suggest {
    /// The rows for a line, asking for a command's options the first time
    /// it's seen (`wake` is called when they arrive). Returns whether what's
    /// shown changed.
    pub fn follow(
        &mut self,
        typed: Option<(String, usize)>,
        folder: Option<&std::path::Path>,
        wake: impl Fn() + Send + 'static,
    ) -> bool {
        self.take_results();
        if typed == self.for_line && !self.items.is_empty() {
            return false;
        }
        let before = (self.items.len(), self.context.clone());
        self.for_line = typed.clone();
        self.context = typed.as_ref().and_then(|(l, c)| context(l, *c));
        self.items.clear();
        self.chosen = 0;
        self.first = 0;
        let Some(ctx) = self.context.clone() else { return before.0 != 0 };
        // Hidden with Esc until the word changes.
        let key = self.word_key();
        if self.hidden_for.is_some() && self.hidden_for != key {
            self.hidden_for = None;
        }
        if self.hidden_for.is_some() {
            return before.0 != 0;
        }
        match self.known.get(&ctx.key()) {
            Some(opts) => self.items = items(&ctx, opts, folder),
            None => self.ask(&ctx.key(), wake),
        }
        before.0 != self.items.len() || before.1 != self.context
    }

    /// The line up to the start of the word being typed.
    fn word_key(&self) -> Option<String> {
        let (line, cursor) = self.for_line.as_ref()?;
        let ctx = self.context.as_ref()?;
        let n = cursor.saturating_sub(ctx.word.chars().count());
        Some(line.chars().take(n).collect())
    }

    /// Hide the rows until the word changes (Esc).
    pub fn hide(&mut self) {
        self.hidden_for = self.word_key();
        self.items.clear();
    }

    pub fn visible(&self) -> bool {
        !self.items.is_empty() && !self.after_tab
    }

    /// Alt+Up and Alt+Down.
    pub fn step(&mut self, down: bool) {
        if self.items.is_empty() {
            return;
        }
        let n = self.items.len();
        self.chosen = if down { (self.chosen + 1) % n } else { (self.chosen + n - 1) % n };
        if self.chosen < self.first {
            self.first = self.chosen;
        } else if self.chosen >= self.first + ROWS {
            self.first = self.chosen + 1 - ROWS;
        }
    }

    /// What to send to the shell for the chosen row (or the row given), and
    /// the rows let go.
    pub fn take(&mut self, row: Option<usize>) -> Option<String> {
        let item = self.items.get(row.unwrap_or(self.chosen))?;
        let typed = self.context.as_ref().map(|c| c.word.as_str()).unwrap_or("");
        let text = item.rest(typed);
        self.items.clear();
        Some(text)
    }

    fn ask(&mut self, command: &str, wake: impl Fn() + Send + 'static) {
        if !self.asked.insert(command.to_string()) {
            return;
        }
        let tx = self
            .results
            .get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel();
                (tx, Mutex::new(rx))
            })
            .0
            .clone();
        let fresh = self.fresh.clone();
        let command = command.to_string();
        let _ = std::thread::Builder::new().name("suggest".into()).spawn(move || {
            let found = read_options(&command);
            let _ = tx.send((command, found));
            fresh.store(true, Ordering::SeqCst);
            wake();
        });
    }

    /// Whether a command's options arrived since the last look.
    pub fn fresh(&self) -> bool {
        self.fresh.swap(false, Ordering::SeqCst)
    }

    fn take_results(&mut self) {
        let Some((_, rx)) = &self.results else { return };
        let mut got = false;
        let Ok(rx) = rx.lock() else { return };
        while let Ok((command, opts)) = rx.try_recv() {
            self.known.insert(command, Arc::new(opts));
            got = true;
        }
        if got {
            // Made again for the same line, now that its command is known.
            self.for_line = None;
        }
    }

    /// For tests: follow a line with no folder and nothing to wake.
    #[cfg(test)]
    fn follow_line(&mut self, typed: Option<(String, usize)>, wake: impl Fn() + Send + 'static) -> bool {
        self.follow(typed, None, wake)
    }

    /// For tests: a command's options as if read.
    #[cfg(test)]
    pub fn know(&mut self, command: &str, opts: Options) {
        self.known.insert(command.into(), Arc::new(opts));
        self.asked.insert(command.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vergence_options::{Arg, Kind, Opt};

    fn ctx(line: &str) -> Option<Context> {
        context(line, line.chars().count())
    }

    #[test]
    fn the_command_and_the_word() {
        let c = ctx("ls --co").unwrap();
        assert_eq!((c.command.as_str(), c.word.as_str(), c.position), ("ls", "--co", 1));
        let c = ctx("ls -l ").unwrap();
        assert_eq!((c.word.as_str(), c.position, c.previous.as_deref()), ("", 2, Some("-l")));
        let c = ctx("cd /tmp && grep -").unwrap();
        assert_eq!((c.command.as_str(), c.word.as_str()), ("grep", "-"));
        let c = ctx("LANG=C sudo -u root nice -n 5 tar -").unwrap();
        assert_eq!(c.command, "tar");
        let c = ctx("cat 'a b' | sort -").unwrap();
        assert_eq!(c.command, "sort");
        assert_eq!(ctx("echo 'still -inside"), None, "inside quotes: nothing");
        assert_eq!(ctx(""), None);
        assert_eq!(ctx("ls; "), None, "no command yet");
        // The cursor inside the line: only what's before it counts.
        let c = context("ls --co | wc", 7).unwrap();
        assert_eq!((c.command.as_str(), c.word.as_str()), ("ls", "--co"));
        // A subcommand's options are its own.
        assert_eq!(ctx("git commit --am").unwrap().key(), "git commit");
        assert_eq!(ctx("git --ver").unwrap().key(), "git");
        assert_eq!(ctx("ls /tmp -").unwrap().key(), "ls", "a path is no subcommand");
    }

    fn opts() -> Options {
        let o = |names: &[&str], arg: Option<&str>, about: &str| Opt {
            names: names.iter().map(|s| s.to_string()).collect(),
            arg: arg.map(|a| Arg { name: a.into(), kind: Kind::of_name(a), optional: a == "WHEN" }),
            about: about.into(),
        };
        Options {
            opts: vec![
                o(&["-a", "--all"], None, "do not ignore entries starting with ."),
                o(&["--color"], Some("WHEN"), "color the output WHEN"),
                o(&["-Z", "--context"], None, "print any security context"),
            ],
            subcommands: vec![("up".into(), "start it".into()), ("status".into(), "report".into())],
            ..Default::default()
        }
    }

    #[test]
    fn rows_for_what_is_typed() {
        let words =
            |line: &str| items(&ctx(line).unwrap(), &opts(), None).into_iter().map(|i| i.word).collect::<Vec<_>>();
        assert_eq!(words("ls -"), ["-a", "--color", "-Z"]);
        assert_eq!(words("ls --"), ["--all", "--color", "--context"]);
        assert_eq!(words("ls --co"), ["--color", "--context"]);
        assert!(words("ls --color").is_empty(), "typed in full: nothing more to show");
        assert_eq!(words("sv "), ["up", "status"]);
        assert_eq!(words("sv s"), ["status"]);
        assert!(words("sv up ").is_empty(), "subcommands only first");
        let i = &items(&ctx("ls --co").unwrap(), &opts(), None)[0];
        assert_eq!((i.label.as_str(), i.arg.as_str()), ("--color", "[WHEN]"));
        assert_eq!(i.rest("--co"), "lor ");
    }

    #[test]
    fn values_for_an_options_argument() {
        let mut o = opts();
        o.opts.push(Opt {
            names: vec!["-s".into(), "--signal".into()],
            arg: Some(Arg { name: "signal".into(), kind: Kind::Signal, optional: false }),
            about: String::new(),
        });
        let words = |line: &str| items(&ctx(line).unwrap(), &o, None).into_iter().map(|i| i.word).collect::<Vec<_>>();
        assert_eq!(words("kill -s T"), ["TERM", "TSTP"]);
        assert_eq!(words("kill --signal=K"), ["--signal=KILL"]);
        assert!(words("ls --color ").is_empty(), "an optional argument: nothing offered after a space");
        let dir =
            Item { word: "my dir/".into(), label: String::new(), arg: String::new(), about: String::new(), more: true };
        assert_eq!(dir.rest("my"), "\\ dir/", "escaped, and no space after a folder");
    }

    /// A file's name may hold control characters, which a shell's line editor
    /// takes as keys: such a file is not offered.
    #[test]
    fn names_with_control_characters_are_not_offered() {
        let dir = std::env::temp_dir().join(format!("vergence-term-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a\u{15}reboot\u{f}", "a\nb", "a\u{7f}", "a\u{9b}A", "a b", "aé"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let mut o = opts();
        o.opts.push(Opt {
            names: vec!["-f".into()],
            arg: Some(Arg { name: "FILE".into(), kind: Kind::File, optional: false }),
            about: String::new(),
        });
        let words: Vec<String> = items(&ctx("cat -f a").unwrap(), &o, Some(&dir)).into_iter().map(|i| i.word).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(words, ["a b", "aé"]);
    }

    #[test]
    fn choosing_taking_and_hiding() {
        let mut s = Suggest::default();
        s.know("ls", opts());
        assert!(s.follow_line(Some(("ls --".into(), 5)), || {}));
        assert_eq!(s.items.len(), 3);
        s.step(true);
        s.step(true);
        assert_eq!(s.chosen, 2);
        s.step(true);
        assert_eq!(s.chosen, 0, "round to the top");
        s.step(false);
        assert_eq!(s.take(None).as_deref(), Some("context "));
        // Esc hides it for this word; a new word brings it back.
        s.follow_line(Some(("ls -".into(), 4)), || {});
        assert!(s.visible());
        s.hide();
        s.follow_line(Some(("ls --".into(), 5)), || {});
        assert!(!s.visible(), "still the same word");
        s.follow_line(Some(("ls --all -".into(), 10)), || {});
        assert!(s.visible(), "a new word");
        // Tab: the shell's list is up, ours waits.
        s.after_tab = true;
        assert!(!s.visible());
    }
}
