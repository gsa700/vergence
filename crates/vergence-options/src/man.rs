//! Options from a command's man page: finding the page, and reading its
//! option items in either of the two languages man pages are written in.
//!
//! - **mdoc** (BSD's, and newer pages elsewhere): items say what they are,
//!   `.It Fl C , Fl -config Ar dir`, so they read reliably.
//! - **man(7)** (most pages on Linux, help2man's among them): no markup says
//!   "option", so an item counts as one when its head starts with a dash:
//!   `.TP` followed by its head line, or `.IP "head"`. fish reads man pages
//!   the same way and finds most options.
//!
//! A subcommand is an item whose head is one plain word under a heading that
//! says commands (`sv`'s `.TP` `.B up`, an mdoc `.It Cm pkg`).

use std::path::{Path, PathBuf};

use crate::roff::{clean, macro_line};
use crate::{Opt, Options, Source, first_sentence, parse_head};

/// The longest description kept for an option.
const ABOUT_MAX: usize = 100;

/// The folders man pages are under: `MANPATH`, else man.conf's (mandoc's
/// `manpath` lines), else the usual two.
pub fn manpath() -> Vec<PathBuf> {
    if let Some(v) = std::env::var_os("MANPATH").filter(|v| !v.is_empty()) {
        let v = v.to_string_lossy().into_owned();
        let dirs: Vec<PathBuf> = v.split(':').filter(|d| !d.is_empty()).map(PathBuf::from).collect();
        if !dirs.is_empty() {
            return dirs;
        }
    }
    let conf = std::fs::read_to_string("/etc/man.conf").unwrap_or_default();
    let dirs: Vec<PathBuf> = conf
        .lines()
        .filter_map(|l| l.trim().strip_prefix("manpath"))
        .map(|d| PathBuf::from(d.trim()))
        .filter(|d| d.is_absolute())
        .collect();
    if dirs.is_empty() { vec!["/usr/local/share/man".into(), "/usr/share/man".into()] } else { dirs }
}

/// A command's page: section 1, then 8, then 6, in each manpath folder.
pub fn find(name: &str) -> Option<PathBuf> {
    find_in(name, &manpath())
}

pub fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
    }
    for section in ["1", "8", "6"] {
        for dir in dirs {
            let sub = dir.join(format!("man{section}"));
            let plain = sub.join(format!("{name}.{section}"));
            if plain.is_file() {
                return Some(plain);
            }
            // A section with a suffix (ls.1p, openssl.1ssl), and pages kept
            // compressed (ls.1.gz, ls.1.bz2): plain ones first, then by name.
            let prefix = format!("{name}.{section}");
            if let Ok(entries) = std::fs::read_dir(&sub) {
                let mut found: Vec<(bool, PathBuf)> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter_map(|p| {
                        let f = p.file_name()?.to_str()?;
                        let (page, how) = compressed(f);
                        let page_ok =
                            page.starts_with(&prefix) && page[prefix.len()..].bytes().all(|b| b.is_ascii_alphabetic());
                        page_ok.then(|| (how.is_some(), p.clone()))
                    })
                    .collect();
                found.sort();
                if let Some((_, p)) = found.into_iter().next() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// The largest page read, after decompressing: the biggest man pages are a
/// few hundred kilobytes.
const PAGE_MAX: u64 = 8 << 20;

/// A file name without its compression suffix, and the program that
/// decompresses it. Systems compress their man pages (Debian and Fedora with
/// gzip, Gentoo with bzip2 by default, some with xz or zstd); the program is
/// there wherever pages were compressed with it, as man itself counts on.
fn compressed(file: &str) -> (&str, Option<&'static str>) {
    for (ext, program) in [(".gz", "gzip"), (".bz2", "bzip2"), (".xz", "xz"), (".lzma", "xz"), (".zst", "zstd")] {
        if let Some(page) = file.strip_suffix(ext) {
            return (page, Some(program));
        }
    }
    (file, None)
}

/// A page's text, decompressed when its name says it is compressed.
fn load(page: &Path) -> Option<String> {
    use std::io::Read;
    let how = page.file_name().and_then(|f| f.to_str()).and_then(|f| compressed(f).1);
    let mut bytes = Vec::new();
    match how {
        None => {
            std::fs::File::open(page).ok()?.take(PAGE_MAX).read_to_end(&mut bytes).ok()?;
        }
        Some(program) => {
            let mut child = std::process::Command::new(program)
                .arg("-dc")
                .arg(page)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            let read = child.stdout.take()?.take(PAGE_MAX).read_to_end(&mut bytes);
            let full = bytes.len() as u64 >= PAGE_MAX;
            if full {
                // Past the limit the program is still writing: end it rather
                // than wait for the rest.
                let _ = child.kill();
            }
            let status = child.wait().ok()?;
            read.ok()?;
            if !status.success() && !full {
                return None;
            }
        }
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// A `.so` target as written, or kept compressed beside where it was named.
fn so_target(path: PathBuf) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path);
    }
    let name = path.file_name()?.to_str()?.to_string();
    [".gz", ".bz2", ".xz", ".lzma", ".zst"]
        .iter()
        .map(|ext| path.with_file_name(format!("{name}{ext}")))
        .find(|p| p.is_file())
}

/// A page read and parsed; a page that is only `.so other/page.1` is
/// followed (once): from its manpath folder, or its own folder when the
/// name has no folder in it (`.so cryptsetup-open.8`).
pub fn read(page: &Path) -> Option<Options> {
    let text = load(page)?;
    if let Some(target) = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(".\\\""))
        .and_then(|l| l.strip_prefix(".so "))
    {
        let target = target.trim();
        let own = page.parent()?;
        let other = [own.parent().map(|root| root.join(target)), Some(own.join(target))]
            .into_iter()
            .flatten()
            .filter_map(so_target)
            .find(|p| p.as_path() != page)?;
        return Some(parse(&load(&other)?));
    }
    Some(parse(&text))
}

/// A page's options and subcommands.
pub fn parse(src: &str) -> Options {
    let mdoc = src.lines().any(|l| l.starts_with(".Dd") || l.starts_with(".Sh "));
    let mut out = if mdoc { parse_mdoc(src) } else { parse_man(src) };
    out.source = if out.opts.is_empty() && out.subcommands.is_empty() { Source::Nothing } else { Source::ManPage };
    out
}

/// Whether a heading names a list of commands.
fn commands_heading(h: &str) -> bool {
    let h = h.to_ascii_uppercase();
    // Not "INTERACTIVE COMMANDS" or key lists: keys pressed inside a program.
    ["COMMAND", "ACTION", "SUBCOMMAND", "TARGET"].iter().any(|w| h.contains(w))
        && !["OPTION", "INTERACTIVE", "KEY"].iter().any(|w| h.contains(w))
}

/// A subcommand's name: one word of letters, digits and dashes.
fn command_word(head: &str) -> Option<String> {
    let w = head.trim();
    let ok = !w.is_empty()
        && w.len() <= 32
        && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| w.to_string())
}

/// Collects items and keeps the first of each option.
#[derive(Default)]
struct Items {
    out: Options,
    head: Option<String>,
    section: String,
    body: Vec<String>,
    /// The description ended (a new paragraph): later text isn't the first sentence.
    body_done: bool,
}

impl Items {
    fn start(&mut self, head: String) {
        self.finish();
        self.head = Some(head);
    }

    fn text(&mut self, t: String) {
        if self.head.is_some() && !self.body_done && !t.trim().is_empty() {
            self.body.push(t);
        }
    }

    fn paragraph(&mut self) {
        if !self.body.is_empty() {
            self.body_done = true;
        }
    }

    fn finish(&mut self) {
        let body = std::mem::take(&mut self.body).join(" ");
        self.body_done = false;
        let Some(head) = self.head.take() else { return };
        let about = first_sentence(&body, ABOUT_MAX);
        if let Some((names, arg)) = parse_head(&head) {
            if let Some(o) = self.out.opts.iter_mut().find(|o| o.names.iter().any(|n| names.contains(n))) {
                // A second item for the same option (.TQ, or listed twice): its names joined in.
                for n in names {
                    if !o.names.contains(&n) {
                        o.names.push(n);
                    }
                }
                return;
            }
            self.out.opts.push(Opt { names, arg, about });
        } else if commands_heading(&self.section)
            && let Some(word) = command_word(&head)
            && !self.out.subcommands.iter().any(|(w, _)| *w == word)
        {
            self.out.subcommands.push((word, about));
        }
    }
}

/// man(7): `.TP` + head line, `.IP "head"`, `.TQ` for a second head.
fn parse_man(src: &str) -> Options {
    let mut items = Items::default();
    let mut lines = src.lines().peekable();
    // A bulleted item started: its first line may be "-c, --stdout: what it does".
    let mut bullet = false;
    while let Some(line) = lines.next() {
        let Some((name, args)) = macro_line(line) else {
            let text = clean(line);
            if std::mem::take(&mut bullet) && text.trim_start().starts_with('-') {
                let t = text.trim();
                let (head, about) = t.split_once(": ").or_else(|| t.split_once("  ")).unwrap_or((t, ""));
                items.start(head.trim().to_string());
                items.text(about.to_string());
                continue;
            }
            // Asciidoctor's items (util-linux, cargo): head lines that start
            // with a dash, then the description indented in .RS ... .RE.
            if text.trim_start().starts_with('-') {
                let mut heads = vec![text.trim().to_string()];
                while heads.last().is_some_and(|h| h.ends_with(','))
                    && let Some(next) = lines.peek().filter(|n| !n.starts_with('.'))
                {
                    heads.push(clean(next).trim().to_string());
                    lines.next();
                }
                if lines.peek().is_some_and(|n| n.starts_with(".RS")) {
                    lines.next();
                    items.start(heads.join(" "));
                    continue;
                }
                for h in heads {
                    items.text(h);
                }
                continue;
            }
            items.text(text);
            continue;
        };
        match name {
            "SH" | "SS" => {
                items.finish();
                if name == "SH" {
                    items.section = args.iter().map(|a| clean(a)).collect::<Vec<_>>().join(" ");
                }
            }
            "TP" | "TQ" => {
                // The head is the next line that isn't a spacing or comment macro.
                let mut head = None;
                while let Some(next) = lines.peek() {
                    if next.starts_with(".\\\"")
                        || next.starts_with(".PD")
                        || next.starts_with(".ns")
                        || next.trim().is_empty()
                    {
                        lines.next();
                        continue;
                    }
                    let first = lines.next().unwrap_or_default();
                    let bare = matches!(macro_line(first), Some(("B" | "I", a)) if a.is_empty());
                    let next = if bare { lines.next() } else { None };
                    head = Some(head_text(first, next));
                    break;
                }
                let head = head.unwrap_or_default();
                if name == "TQ" && items.head.is_some() {
                    // Same item, another spelling: "-a" .TQ "--all".
                    let joined = format!("{}, {}", items.head.take().unwrap_or_default(), head);
                    items.head = Some(joined);
                } else {
                    items.start(head);
                }
            }
            "IP" => match args.first().map(|h| clean(h)) {
                Some(h) if matches!(h.trim(), "*" | "-" | "o" | "•" | "") => {
                    items.finish();
                    bullet = !h.trim().is_empty();
                    if !bullet {
                        items.paragraph();
                    }
                }
                Some(h) => items.start(h),
                // An indented paragraph inside the item: still its description.
                _ => items.paragraph(),
            },
            "PP" | "LP" | "P" | "HP" => {
                items.finish();
            }
            "sp" => items.paragraph(),
            // The end of an indented description: the item's end too.
            "RE" => items.finish(),
            "B" | "I" | "SM" | "SB" => items.text(clean(&args.join(" "))),
            "BI" | "BR" | "IB" | "IR" | "RB" | "RI" => items.text(clean(&args.concat())),
            _ => {}
        }
    }
    items.finish();
    items.out
}

/// A `.TP` item's head line: plain text, or a font macro's words (`.B \-a`,
/// `.BI \-f " file"` written alternating, so joined without spaces).
fn head_text(line: &str, next: Option<&str>) -> String {
    match macro_line(line) {
        // `.B` alone: the words are on the next line.
        Some(("B" | "I", args)) if args.is_empty() => next.map(head_text_plain).unwrap_or_default(),
        Some(("B" | "I" | "SM" | "SB", args)) => clean(&args.join(" ")),
        Some(("BI" | "BR" | "IB" | "IR" | "RB" | "RI", args)) => clean(&args.concat()),
        Some(_) => String::new(),
        None => clean(line),
    }
}

fn head_text_plain(line: &str) -> String {
    head_text(line, None)
}

/// mdoc's words that are macros (called inside a line as well as at its start).
const MDOC_MACROS: &[&str] = &[
    "Ad", "An", "Ao", "Ac", "Ap", "Aq", "Ar", "At", "Bc", "Bo", "Bq", "Brc", "Bro", "Brq", "Bsx", "Bx", "Cm", "Dc",
    "Do", "Dq", "Dv", "Dx", "Ec", "Em", "Eo", "Er", "Ev", "Fa", "Fl", "Fn", "Ft", "Fx", "Ic", "Li", "Ms", "Nm", "No",
    "Ns", "Nx", "Oc", "Oo", "Op", "Ox", "Pa", "Pc", "Pf", "Po", "Pq", "Qc", "Ql", "Qo", "Qq", "Sc", "Sm", "So", "Sq",
    "Sx", "Sy", "Tn", "Ux", "Va", "Vt", "Xc", "Xo", "Xr",
];

/// An mdoc line's words as text: `Fl C , Fl -config Ar dir` -> `-C, --config dir`.
fn mdoc_text(args: &[String], nm: &str) -> String {
    let mut out = String::new();
    let mut no_space = false;
    let mut closes: Vec<&str> = Vec::new();
    let mut i = 0;
    let push = |out: &mut String, word: &str, no_space: &mut bool| {
        let attach = word.len() == 1 && ",.;:)]?!".contains(word);
        if !out.is_empty() && !attach && !*no_space && !out.ends_with(['[', '(']) {
            out.push(' ');
        }
        out.push_str(word);
        *no_space = false;
    };
    while i < args.len() {
        let w = args[i].as_str();
        if !MDOC_MACROS.contains(&w) {
            push(&mut out, &clean(w), &mut no_space);
            i += 1;
            continue;
        }
        match w {
            "Fl" => {
                // Each word after it, up to the next macro or punctuation, gets a dash.
                let mut any = false;
                while let Some(next) = args.get(i + 1) {
                    if MDOC_MACROS.contains(&next.as_str()) || (next.len() == 1 && ",.;:)]|".contains(next.as_str())) {
                        break;
                    }
                    push(&mut out, &format!("-{}", clean(next)), &mut no_space);
                    any = true;
                    i += 1;
                }
                if !any {
                    push(&mut out, "-", &mut no_space);
                }
            }
            "Ar" => {
                let takes = args.get(i + 1).is_some_and(|n| !MDOC_MACROS.contains(&n.as_str()));
                if !takes {
                    push(&mut out, "file ...", &mut no_space);
                }
            }
            "Op" => {
                push(&mut out, "[", &mut no_space);
                no_space = true;
                closes.push("]");
            }
            "Oo" | "Bo" => {
                push(&mut out, "[", &mut no_space);
                no_space = true;
            }
            "Oc" | "Bc" => push(&mut out, "]", &mut true),
            "Ns" | "Pf" => no_space = true,
            "Nm" => {
                if args.get(i + 1).is_none_or(|n| MDOC_MACROS.contains(&n.as_str())) {
                    push(&mut out, nm, &mut no_space);
                }
            }
            "Xr" => {
                if let (Some(name), Some(sec)) = (args.get(i + 1), args.get(i + 2)) {
                    push(&mut out, &format!("{}({})", clean(name), clean(sec)), &mut no_space);
                    i += 2;
                }
            }
            "Ux" => push(&mut out, "UNIX", &mut no_space),
            "Dq" | "Qq" | "Sq" | "Do" | "Qo" | "So" => {
                push(&mut out, "\"", &mut no_space);
                no_space = true;
                if matches!(w, "Dq" | "Qq" | "Sq") {
                    closes.push("\"");
                }
            }
            "Dc" | "Qc" | "Sc" => push(&mut out, "\"", &mut true),
            "Pq" | "Po" => {
                push(&mut out, "(", &mut no_space);
                no_space = true;
                if w == "Pq" {
                    closes.push(")");
                }
            }
            "Pc" => push(&mut out, ")", &mut true),
            _ => {}
        }
        i += 1;
    }
    for c in closes.into_iter().rev() {
        out.push_str(c);
    }
    out
}

/// mdoc: `.It` items in `.Bl` lists; `.Xo` heads continued up to `.Xc`.
fn parse_mdoc(src: &str) -> Options {
    let mut items = Items::default();
    let mut nm = String::new();
    let mut lines = src.lines();
    while let Some(line) = lines.next() {
        let Some((name, args)) = macro_line(line) else {
            items.text(clean(line));
            continue;
        };
        match name {
            "Sh" | "Ss" => {
                items.finish();
                if name == "Sh" {
                    items.section = args.join(" ");
                }
            }
            "Nm" if nm.is_empty() => {
                if let Some(n) = args.first() {
                    nm = clean(n);
                }
            }
            "It" => {
                let mut args = args;
                if args.last().is_some_and(|a| a == "Xo") {
                    args.pop();
                    for more in lines.by_ref() {
                        match macro_line(more) {
                            Some(("Xc", _)) => break,
                            Some((m, a)) => {
                                args.push(m.to_string());
                                args.extend(a);
                            }
                            None => args.extend(more.split_whitespace().map(str::to_string)),
                        }
                    }
                }
                // A subcommand's head: `.It Cm word` / `.It Ic word`.
                if matches!(args.first().map(String::as_str), Some("Cm" | "Ic")) && args.len() >= 2 {
                    items.start(clean(&args[1]));
                } else {
                    items.start(mdoc_text(&args, &nm));
                }
            }
            "El" => items.finish(),
            "Pp" | "Lp" => items.paragraph(),
            "Bl" | "Bd" | "Ed" | "Sm" | "Dd" | "Dt" | "Os" => {}
            _ => {
                let mut all = vec![name.to_string()];
                all.extend(args);
                let t = mdoc_text(&all, &nm);
                items.text(t);
            }
        }
    }
    items.finish();
    items.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn names(o: &Options) -> Vec<String> {
        o.opts.iter().map(|o| o.names.join(" ")).collect()
    }

    const GNU: &str = r#".TH LS "1" "April 2024" "GNU coreutils 9.5" "User Commands"
.SH NAME
ls \- list directory contents
.SH DESCRIPTION
.PP
List information about the FILEs (the current directory by default).
.TP
\fB\-a\fR, \fB\-\-all\fR
do not ignore entries starting with .
.TP
\fB\-\-block\-size\fR=\fI\,SIZE\/\fR
with \fB\-l\fR, scale sizes by SIZE when printing them;
e.g., '\-\-block\-size=M'; see SIZE format below
.TP
\fB\-\-color\fR[=\fI\,WHEN\/\fR]
color the output WHEN; more info below
.PP
The SIZE argument is an integer.
"#;

    #[test]
    fn a_help2man_page() {
        let o = parse(GNU);
        assert_eq!(o.source, Source::ManPage);
        assert_eq!(names(&o), ["-a --all", "--block-size", "--color"]);
        assert_eq!(o.opts[0].about, "do not ignore entries starting with .");
        assert_eq!(o.opts[1].arg.as_ref().unwrap().name, "SIZE");
        assert!(o.opts[1].about.starts_with("with -l, scale sizes by SIZE"));
        let color = o.opts[2].arg.as_ref().unwrap();
        assert!(color.optional);
        assert_eq!(o.opts[2].about, "color the output WHEN; more info below");
    }

    const RUNIT: &str = r#".TH sv 8
.SH NAME
sv \- control and manage services monitored by runsv(8)
.SH OPTIONS
.TP
.B \-v
If the
.I command
is up, wait up to 7 seconds.
.TP
.BI \-w " sec"
Override the default timeout of 7 seconds.
.SH COMMANDS
.TP
.B status
Report the current status of the service.
.TP
.B up
If the service is not running, start it.
If the service stops, restart it.
"#;

    #[test]
    fn options_and_commands_from_font_macros() {
        let o = parse(RUNIT);
        assert_eq!(names(&o), ["-v", "-w"]);
        assert_eq!(o.opts[0].about, "If the command is up, wait up to 7 seconds");
        let w = o.opts[1].arg.as_ref().unwrap();
        assert_eq!((w.name.as_str(), w.kind), ("sec", Kind::Number));
        assert_eq!(
            o.subcommands,
            [
                ("status".into(), "Report the current status of the service".into()),
                ("up".into(), "If the service is not running, start it".into())
            ]
        );
    }

    const CURL: &str = r#".TH curl 1
.SH OPTIONS
.IP "\-\-alt\-svc <filename>"
(HTTPS) Enable the alt\-svc parser.
.IP "\-a, \-\-append"
(FTP SFTP) When used in an upload, this option makes curl append.
.IP
Another paragraph of the same option.
"#;

    const ASCIIDOCTOR: &str = r#".TH CAL 1
.SH "OPTIONS"
.sp
\fB\-1\fP, \fB\-\-one\fP
.RS 4
Display single month output. (This is the default.)
.RE
.sp
\fB\-n , \-\-months\fP \fInumber\fP
.RS 4
Display \fInumber\fP of months.
.sp
More about it.
.RE
.sp
\fB\-p\fR \fIspec\fR\[u2026],
\fB\-\-package\fR \fIspec\fR\[u2026]
.RS 4
Package to build.
.RE
.sp
\-\-not an item, only text
"#;

    #[test]
    fn asciidoctor_items() {
        let o = parse(ASCIIDOCTOR);
        assert_eq!(names(&o), ["-1 --one", "-n --months", "-p --package"]);
        assert_eq!(o.opts[0].about, "Display single month output");
        assert_eq!(o.opts[1].about, "Display number of months");
        assert_eq!(o.opts[1].arg.as_ref().unwrap().kind, Kind::Number);
        assert_eq!(o.opts[2].arg.as_ref().unwrap().name, "spec");
    }

    const PANDOC: &str = r#".TH BROTLI 1
.SH OPTIONS
.IP \[bu] 2
\f[B]-#\f[R]: compression level (0-9); bigger values cause denser
.IP \[bu] 2
\f[B]-c\f[R], \f[B]--stdout\f[R]: write on standard output
.IP \[bu] 2
plain text in a list
.SH OTHER
.TP
.B
\fB-h\fP, \fB--help\fP
Print help and exit.
"#;

    #[test]
    fn bulleted_options_and_a_bare_font_macro() {
        let o = parse(PANDOC);
        assert_eq!(names(&o), ["-#", "-c --stdout", "-h --help"]);
        assert_eq!(o.opts[1].about, "write on standard output");
        assert_eq!(o.opts[2].about, "Print help and exit");
    }

    #[test]
    fn ip_items_with_quoted_heads() {
        let o = parse(CURL);
        assert_eq!(names(&o), ["--alt-svc", "-a --append"]);
        assert_eq!(o.opts[0].arg.as_ref().unwrap().kind, Kind::File);
        assert_eq!(o.opts[1].about, "(FTP SFTP) When used in an upload, this option makes curl append");
    }

    const MDOC: &str = r#".Dd February 2, 2024
.Dt XBPS-QUERY 1
.Os
.Sh NAME
.Nm xbps-query
.Nd XBPS utility to query for package and repository information
.Sh OPTIONS
.Bl -tag -width -x
.It Fl C, Fl -config Ar dir
Specifies a path to the XBPS configuration directory.
If the first character is not '/' then it's a relative path of
.Ar rootdir .
.It Fl d, Fl -debug
Enables extra debugging shown to stderr.
.It Fl p, Fl -property Ar PROP[,...]
Only match this package property.
.It Fl 4
Forces
.Nm
to use IPv4 addresses only.
.Pp
More about it.
.It Fl o Xo
.Ar option Ns = Ns Ar value
.Xc
Set an option.
.El
.Sh COMMANDS
.Bl -tag -width x
.It Cm pkg Ar name
Build a package.
.El
"#;

    #[test]
    fn an_mdoc_page() {
        let o = parse(MDOC);
        assert_eq!(names(&o), ["-C --config", "-d --debug", "-p --property", "-4", "-o"]);
        let c = o.opts[0].arg.as_ref().unwrap();
        assert_eq!((c.name.as_str(), c.kind), ("dir", Kind::Dir));
        assert_eq!(o.opts[0].about, "Specifies a path to the XBPS configuration directory");
        assert_eq!(o.opts[2].arg.as_ref().unwrap().name, "PROP");
        assert_eq!(o.opts[3].about, "Forces xbps-query to use IPv4 addresses only");
        assert_eq!(o.opts[4].arg.as_ref().unwrap().name, "option");
        assert_eq!(o.subcommands, [("pkg".into(), "Build a package".into())]);
    }

    #[test]
    fn mdoc_words_as_text() {
        let w = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        assert_eq!(mdoc_text(&w("Fl C , Fl -config Ar dir"), "x"), "-C, --config dir");
        assert_eq!(mdoc_text(&w("Fl W Ar host : Ns Ar port"), "x"), "-W host:port");
        assert_eq!(mdoc_text(&w("Op Fl v"), "x"), "[-v]");
        assert_eq!(mdoc_text(&w("Xr ssh-agent 1 ."), "x"), "ssh-agent(1).");
    }

    #[test]
    fn finding_a_page() {
        let root = std::env::temp_dir().join(format!("vergence-options-man-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("man1")).unwrap();
        std::fs::create_dir_all(root.join("man8")).unwrap();
        std::fs::write(root.join("man8/sv.8"), RUNIT).unwrap();
        std::fs::write(root.join("man1/openssl.1ssl"), GNU).unwrap();
        std::fs::write(root.join("man1/alias.1"), ".so man1/openssl.1ssl\n").unwrap();
        std::fs::write(root.join("man1/near.1"), ".so openssl.1ssl\n").unwrap();
        let dirs = vec![root.clone()];
        assert_eq!(find_in("sv", &dirs), Some(root.join("man8/sv.8")));
        assert_eq!(find_in("openssl", &dirs), Some(root.join("man1/openssl.1ssl")));
        assert_eq!(find_in("nothing", &dirs), None);
        assert_eq!(find_in("../man8/sv", &dirs), None);
        let followed = read(&root.join("man1/alias.1")).unwrap();
        assert_eq!(names(&followed), ["-a --all", "--block-size", "--color"]);
        assert_eq!(names(&read(&root.join("man1/near.1")).unwrap()), names(&followed));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Compresses `text` into `path` with `program`, or says it is not here.
    fn compress(program: &str, text: &str, path: &Path) -> bool {
        use std::io::Write;
        let Ok(mut child) = std::process::Command::new(program)
            .arg("-c")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            return false;
        };
        child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        std::fs::write(path, out.stdout).unwrap();
        out.status.success()
    }

    #[test]
    fn compressed_pages() {
        let root = std::env::temp_dir().join(format!("vergence-options-manz-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("man1")).unwrap();
        let dirs = vec![root.clone()];
        let want = ["-a --all", "--block-size", "--color"];
        for (program, ext) in [("gzip", "gz"), ("bzip2", "bz2")] {
            let page = root.join(format!("man1/ls.1.{ext}"));
            if !compress(program, GNU, &page) {
                eprintln!("no {program} here: skipped");
                continue;
            }
            assert_eq!(find_in("ls", &dirs), Some(page.clone()));
            assert_eq!(names(&read(&page).unwrap()), want);
            // A .so naming the plain page, which is kept compressed.
            let alias = root.join(format!("man1/dir.1.{ext}"));
            assert!(compress(program, ".so man1/ls.1\n", &alias));
            assert_eq!(names(&read(&alias).unwrap()), want);
            std::fs::remove_file(&page).unwrap();
            std::fs::remove_file(&alias).unwrap();
        }
        // A plain page beside a compressed one wins; the suffix rule holds.
        std::fs::write(root.join("man1/ls.1p"), GNU).unwrap();
        std::fs::write(root.join("man1/ls.1p.gz"), b"not gzip").unwrap();
        std::fs::write(root.join("man1/ls.1.2"), GNU).unwrap();
        assert_eq!(find_in("ls", &dirs), Some(root.join("man1/ls.1p")));
        // A page that does not decompress is no page (nor is one whose
        // program is missing).
        assert!(read(&root.join("man1/ls.1p.gz")).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
