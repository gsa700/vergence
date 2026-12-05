//! A command's options: what each one is called, what it takes, and what it
//! does, read from the command's man page or, where that's safe, its
//! `--help` (completion milestone 1, step 1).
//!
//! Terminal's suggestion popup reads these as a person types a command;
//! agents and the shared action menus read the same thing. No dependencies.
//!
//! - **Man pages first** ([`man`]): reading one runs nothing. mdoc pages say
//!   what an option is (`.It Fl a Ar file`); man(7) pages are read by the
//!   patterns nearly all of them follow: a `.TP` or `.IP` item whose head
//!   starts with a dash.
//! - **`--help` where it's safe** ([`help`]): only a program in a system
//!   folder that a package installed, run with no terminal, empty input, a
//!   clean environment, in an empty folder, and stopped after two seconds.
//!   A script in someone's own folder may do its job instead of printing
//!   help, so it's never run.
//! - **Kept** ([`cache`]): by the program's path, size and modification
//!   time, so a program is read once and again only after it changes.
//! - **Argument kinds** ([`Kind`]): an option's argument named `FILE`, `PID`,
//!   `HOST` and so on gets a kind, so a reader can offer values of that kind
//!   (files, running processes, hosts). The same kinds name the things the
//!   shared action menus act on. [`values`] lists the values of each kind.
//!
//! Start reading: [`for_program`], then [`man::parse`] and [`help::parse`].

pub mod cache;
pub mod help;
pub mod man;
mod roff;
pub mod values;

use std::path::{Path, PathBuf};

/// One option of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opt {
    /// Its spellings, as written in its documentation: `-a`, `--all`.
    pub names: Vec<String>,
    /// What it takes, if anything.
    pub arg: Option<Arg>,
    /// What it does: the first sentence of its description, one line.
    pub about: String,
}

/// An option's argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    /// Its name as the documentation writes it: `FILE`, `dir`, `WHEN`.
    pub name: String,
    pub kind: Kind,
    /// Written `--color[=WHEN]`: the option works without it.
    pub optional: bool,
}

/// What kind of thing an argument is, where its name says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    File,
    Dir,
    Pid,
    User,
    Host,
    Signal,
    Package,
    Number,
    /// Anything else: offered nothing, the shell's own completion still works.
    Other,
}

impl Kind {
    /// The kind an argument's name says: `FILE`, `<path>`, `dir`, `PID`...
    pub fn of_name(name: &str) -> Kind {
        let n: String = name
            .trim_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-' || *c == '@' || *c == '.')
            .collect();
        let n = n.trim_end_matches("...").trim_end_matches('s');
        match n {
            "file" | "filename" | "path" | "pathname" | "fil" | "fname" | "infile" | "outfile" | "logfile"
            | "config" | "conf" | "configfile" | "output" | "input" | "archive" | "script" | "source" => Kind::File,
            "dir" | "directory" | "directorie" | "folder" | "cachedir" | "rootdir" | "workdir" | "destdir"
            | "prefix" => Kind::Dir,
            "pid" | "process" | "processid" | "proce" => Kind::Pid,
            "user" | "username" | "login" | "owner" | "uid" => Kind::User,
            "host" | "hostname" | "destination" | "server" | "remote" | "user@host" | "user@hostname" => Kind::Host,
            "signal" | "sig" | "signame" | "signum" => Kind::Signal,
            "pkg" | "package" | "pkgname" | "pkgpattern" => Kind::Package,
            "n" | "num" | "number" | "count" | "size" | "second" | "sec" | "byte" | "level" | "time" | "timeout"
            | "millisecond" | "width" | "line" | "depth" | "port" | "limit" | "max" | "min" | "column" | "col"
            | "int" | "integer" => Kind::Number,
            _ => Kind::Other,
        }
    }
}

/// Everything known about a command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub opts: Vec<Opt>,
    /// Its subcommands (`sv up`, `xbps-src pkg`), each with what it does.
    pub subcommands: Vec<(String, String)>,
    pub source: Source,
}

/// Where a command's options were read from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Nothing,
    ManPage,
    Help,
}

impl Options {
    /// The options whose spellings start with `typed` (`--co` -> `--color`,
    /// `--context`), each once, in the documentation's order.
    pub fn matching<'a>(&'a self, typed: &'a str) -> impl Iterator<Item = &'a Opt> + 'a {
        self.opts.iter().filter(move |o| o.names.iter().any(|n| n.starts_with(typed)))
    }

    /// The option spelled exactly `name`.
    pub fn named(&self, name: &str) -> Option<&Opt> {
        self.opts.iter().find(|o| o.names.iter().any(|n| n == name))
    }
}

/// A program's options: kept ones if the program hasn't changed since, else
/// its man page, else its `--help` where that may be run; kept for next time.
/// `name` is the command as typed (`ls`), `path` the program it runs.
pub fn for_program(name: &str, path: &Path) -> Options {
    if let Some(kept) = cache::get(path) {
        return kept;
    }
    let mut found = man::find(name).and_then(|page| man::read(&page)).unwrap_or_default();
    // Two options at least: one dash line could be anything a program printed.
    if found.opts.is_empty()
        && help::may_run(path)
        && let Some(text) = help::run(path)
    {
        let opts = help::parse(&text);
        if opts.len() >= 2 {
            found.opts = opts;
            found.source = Source::Help;
        }
    }
    cache::put(path, &found);
    found
}

/// The program a command name runs, from `PATH` (a name with a slash is
/// itself a path).
pub fn which(name: &str, path_var: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    path_var.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(name)).find(|p| is_program(p))
}

fn is_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// An option head as documentation writes it, cleaned of markup:
/// `-a, --all`, `--block-size=SIZE`, `--color[=WHEN]`, `-f file`,
/// `--alt-svc <filename>`, `-C, --config dir`. Its spellings and argument.
pub(crate) fn parse_head(head: &str) -> Option<(Vec<String>, Option<Arg>)> {
    let head = head.trim();
    if !head.starts_with('-') || head.starts_with("---") || head == "-" || head == "--" {
        return None;
    }
    let mut names = Vec::new();
    let mut arg: Option<Arg> = None;
    // Spellings are separated by commas or " | "; one written as "-a --all" too.
    for part in head.split([',', '|']).map(str::trim).filter(|p| !p.is_empty()) {
        let mut rest = part;
        while let Some(stripped) = rest.strip_prefix('-').map(|_| rest) {
            let end = stripped
                .char_indices()
                .skip_while(|(_, c)| *c == '-')
                .find(|(_, c)| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '?' | '#' | '@')))
                .map(|(i, _)| i)
                .unwrap_or(stripped.len());
            let name = stripped[..end].trim_end_matches(['.', '-']);
            if name.trim_start_matches('-').is_empty() {
                break;
            }
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
            rest = stripped[name.len()..].trim_start_matches(['.']);
            // Another spelling after a space ("-a --all"), else the argument.
            let after = rest.trim_start();
            if after.starts_with('-') && !after.starts_with("-=") {
                rest = after;
                continue;
            }
            if arg.is_none() {
                arg = parse_arg(rest);
            }
            break;
        }
        if names.is_empty() {
            return None;
        }
    }
    (!names.is_empty()).then_some((names, arg))
}

/// What follows an option's spelling: `=SIZE`, `[=WHEN]`, ` file`,
/// ` <filename>`, ` [n]`, `<arg>` written right after it.
fn parse_arg(rest: &str) -> Option<Arg> {
    let mut s = rest.trim();
    if s.is_empty() {
        return None;
    }
    let mut optional = false;
    if let Some(inner) = s.strip_prefix('[') {
        optional = true;
        s = inner.split(']').next().unwrap_or(inner);
    }
    let s = s.trim_start_matches('=').trim();
    // The first word only: "file ..." or "<path>" or "PROP[,...]".
    let word: String = s
        .trim_start_matches(['<', '{', '('])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '@' | '.' | ':' | '/'))
        .collect();
    let word = word.trim_end_matches(['.', ':', '-']).to_string();
    if word.is_empty() || word.len() > 40 {
        return None;
    }
    Some(Arg { kind: Kind::of_name(&word), name: word, optional })
}

/// A description's first sentence, on one line, at most `max` characters.
pub(crate) fn first_sentence(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut end = flat.len();
    let b = flat.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        // A period then a space and a capital, a digit or a parenthesis, or the end: "e.g." stays.
        // A dot after a space is a dot itself ("entries starting with .").
        let ends_word = i > 0 && !matches!(b[i - 1], b' ' | b'.');
        if c == b'.'
            && ends_word
            && (i + 1 == b.len()
                || (b[i + 1] == b' '
                    && b.get(i + 2).is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'(')))
        {
            end = i;
            break;
        }
    }
    let s = flat[..end].trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    let cut = cut.rsplit_once(' ').map(|(a, _)| a).unwrap_or(&cut);
    format!("{}…", cut.trim_end_matches([',', ';', ':']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(s: &str) -> (Vec<String>, Option<(String, Kind, bool)>) {
        let (n, a) = parse_head(s).unwrap_or_else(|| panic!("no head in {s:?}"));
        (n, a.map(|a| (a.name, a.kind, a.optional)))
    }

    #[test]
    fn heads_in_the_ways_documentation_writes_them() {
        assert_eq!(head("-a, --all"), (vec!["-a".into(), "--all".into()], None));
        assert_eq!(
            head("--block-size=SIZE"),
            (vec!["--block-size".into()], Some(("SIZE".into(), Kind::Number, false)))
        );
        assert_eq!(head("--color[=WHEN]"), (vec!["--color".into()], Some(("WHEN".into(), Kind::Other, true))));
        assert_eq!(
            head("-C, --config dir"),
            (vec!["-C".into(), "--config".into()], Some(("dir".into(), Kind::Dir, false)))
        );
        assert_eq!(
            head("--alt-svc <filename>"),
            (vec!["--alt-svc".into()], Some(("filename".into(), Kind::File, false)))
        );
        assert_eq!(head("-p, --property PROP[,...]").1.unwrap().0, "PROP");
        assert_eq!(head("-s signal").1.unwrap().1, Kind::Signal);
        assert_eq!(head("-a --all"), (vec!["-a".into(), "--all".into()], None));
        assert_eq!(head("-4"), (vec!["-4".into()], None));
        assert_eq!(head("-?"), (vec!["-?".into()], None));
        assert!(parse_head("status").is_none());
        assert!(parse_head("--").is_none());
        assert!(parse_head("------").is_none());
    }

    #[test]
    fn kinds_from_argument_names() {
        assert_eq!(Kind::of_name("FILE"), Kind::File);
        assert_eq!(Kind::of_name("<path>"), Kind::File);
        assert_eq!(Kind::of_name("FILES..."), Kind::File);
        assert_eq!(Kind::of_name("directory"), Kind::Dir);
        assert_eq!(Kind::of_name("PID"), Kind::Pid);
        assert_eq!(Kind::of_name("hostname"), Kind::Host);
        assert_eq!(Kind::of_name("SIGNAL"), Kind::Signal);
        assert_eq!(Kind::of_name("NUM"), Kind::Number);
        assert_eq!(Kind::of_name("WHEN"), Kind::Other);
    }

    #[test]
    fn first_sentences() {
        assert_eq!(
            first_sentence("do not ignore entries starting with .", 80),
            "do not ignore entries starting with ."
        );
        assert_eq!(first_sentence("Forces ssh to use IPv4.  Also more.", 80), "Forces ssh to use IPv4");
        assert_eq!(first_sentence("scale sizes, e.g. 'M'; see below", 80), "scale sizes, e.g. 'M'; see below");
        assert_eq!(first_sentence("one two three four five", 12), "one two…");
    }

    #[test]
    fn matching_by_what_was_typed() {
        let o = |n: &[&str]| Opt { names: n.iter().map(|s| s.to_string()).collect(), arg: None, about: String::new() };
        let opts =
            Options { opts: vec![o(&["-a", "--all"]), o(&["--color"]), o(&["-Z", "--context"])], ..Default::default() };
        let names: Vec<_> = opts.matching("--co").map(|o| o.names.last().unwrap().clone()).collect();
        assert_eq!(names, ["--color", "--context"]);
        assert!(opts.named("-Z").is_some());
    }
}
