//! Options kept between runs, one small file per program, so a program's
//! man page or help is read once and again only after the program changes
//! (its size or modification time; a package update changes both).
//!
//! The file: a first line naming the program and what it was then, then a
//! line per option (`o`, its names, its argument, whether that's optional,
//! what it does) and per subcommand (`s`), fields split by tabs. Argument
//! kinds aren't kept: they're worked out again from the names on reading, so
//! a better table of kinds reaches kept options too.

use std::path::{Path, PathBuf};

use crate::{Arg, Kind, Opt, Options, Source};

const MAGIC: &str = "vergence-options 1";

/// `$XDG_CACHE_HOME/vergence/options`, else `~/.cache/vergence/options`.
pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("vergence/options"))
}

pub fn get(program: &Path) -> Option<Options> {
    get_in(&dir()?, program)
}

pub fn put(program: &Path, found: &Options) {
    if let Some(d) = dir() {
        put_in(&d, program, found);
    }
}

/// What the program is now: its size and modification time.
fn stamp(program: &Path) -> Option<(u64, i128)> {
    let m = std::fs::metadata(program).ok()?;
    let t = m.modified().ok()?;
    let ns = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    Some((m.len(), ns))
}

/// The file a program's options are kept in: named by a hash of its path.
fn file_for(dir: &Path, program: &Path) -> PathBuf {
    // FNV-1a: stable across runs and builds (std's hasher is not).
    let mut h: u64 = 0xcbf29ce484222325;
    for b in program.as_os_str().as_encoded_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    dir.join(format!("{h:016x}"))
}

pub fn get_in(dir: &Path, program: &Path) -> Option<Options> {
    let (size, time) = stamp(program)?;
    let text = std::fs::read_to_string(file_for(dir, program)).ok()?;
    let mut lines = text.lines();
    let first: Vec<&str> = lines.next()?.split('\t').collect();
    let [magic, path, s, t, source] = first[..] else { return None };
    if magic != MAGIC || path != program.to_string_lossy() || s != size.to_string() || t != time.to_string() {
        return None;
    }
    let mut out = Options {
        source: match source {
            "man" => Source::ManPage,
            "help" => Source::Help,
            _ => Source::Nothing,
        },
        ..Default::default()
    };
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        match f[..] {
            ["o", names, arg, optional, about] => out.opts.push(Opt {
                names: names.split(' ').filter(|n| !n.is_empty()).map(str::to_string).collect(),
                arg: (!arg.is_empty()).then(|| Arg {
                    name: arg.to_string(),
                    kind: Kind::of_name(arg),
                    optional: optional == "1",
                }),
                about: about.to_string(),
            }),
            ["s", word, about] => out.subcommands.push((word.to_string(), about.to_string())),
            _ => return None,
        }
    }
    Some(out)
}

/// A field with no tabs or line breaks in it.
fn field(s: &str) -> String {
    s.replace(['\t', '\n', '\r'], " ")
}

pub fn put_in(dir: &Path, program: &Path, found: &Options) {
    let Some((size, time)) = stamp(program) else { return };
    let source = match found.source {
        Source::ManPage => "man",
        Source::Help => "help",
        Source::Nothing => "none",
    };
    let mut text = format!("{MAGIC}\t{}\t{size}\t{time}\t{source}\n", field(&program.to_string_lossy()));
    for o in &found.opts {
        let (arg, optional) = o.arg.as_ref().map(|a| (field(&a.name), a.optional)).unwrap_or_default();
        text.push_str(&format!("o\t{}\t{arg}\t{}\t{}\n", field(&o.names.join(" ")), optional as u8, field(&o.about)));
    }
    for (w, about) in &found.subcommands {
        text.push_str(&format!("s\t{}\t{}\n", field(w), field(about)));
    }
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Written whole, then renamed: a reader never sees half a file.
    let file = file_for(dir, program);
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_until_the_program_changes() {
        let root = std::env::temp_dir().join(format!("vergence-options-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("prog");
        std::fs::write(&program, "one").unwrap();
        let found = Options {
            opts: vec![Opt {
                names: vec!["-f".into(), "--file".into()],
                arg: Some(Arg { name: "FILE".into(), kind: Kind::File, optional: false }),
                about: "read\tthis".into(),
            }],
            subcommands: vec![("up".into(), "start it".into())],
            source: Source::ManPage,
        };
        let dir = root.join("cache");
        assert!(get_in(&dir, &program).is_none());
        put_in(&dir, &program, &found);
        let back = get_in(&dir, &program).unwrap();
        assert_eq!(back.opts[0].names, found.opts[0].names);
        assert_eq!(back.opts[0].arg, found.opts[0].arg);
        assert_eq!(back.opts[0].about, "read this");
        assert_eq!(back.subcommands, found.subcommands);
        assert_eq!(back.source, Source::ManPage);
        // A new version of the program: read again.
        std::fs::write(&program, "two, longer").unwrap();
        assert!(get_in(&dir, &program).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }
}
