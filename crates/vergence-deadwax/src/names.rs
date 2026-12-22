//! File and folder names for a rip.
//!
//! The default is `Artist/YEAR - Album/Artist - NN - Title.flac`. A name that
//! came from outside is never a path: `/`, `""`, `.` and `..` cannot point
//! outside the library, and a control character cannot split a playlist line.
//! Windows forbids more than that. The extra rules are a flag, so the same
//! source decides the same way on every machine.

use std::path::{Path, PathBuf};

use crate::filing::{FolderStyle, TrackStyle};

/// The most a whole file name may be, in UTF-8 bytes. 255 is what the file
/// systems this writes to allow, and four bytes are kept for a `.log` beside
/// a sidecar's base name.
pub const NAME_BYTES: usize = 240;

/// The most one part of a name may be, before it is joined to a prefix.
pub const PART_BYTES: usize = 200;

/// A track file name, using this machine's separator rules.
pub fn track(style: TrackStyle, album_artist: &str, number: i32, title: &str) -> String {
    track_on(style, album_artist, number, title, cfg!(windows))
}

/// [`track`] with the Windows rules chosen by the caller. Tests pass the flag
/// so a Linux run still checks a Windows name.
pub fn track_on(style: TrackStyle, album_artist: &str, number: i32, title: &str, windows: bool) -> String {
    let number = format!("{number:02}");
    match style {
        TrackStyle::NumberDashTitle => join(&format!("{number} - "), title, ".flac", windows),
        TrackStyle::NumberTitle => join(&format!("{number} "), title, ".flac", windows),
        TrackStyle::ArtistNumberTitle => {
            join(&format!("{} - {number} - ", part(album_artist, windows)), title, ".flac", windows)
        }
    }
}

/// The base name of the album's `.toc`, `.cue`, `.m3u` and `.log`.
pub fn sidecar(album_artist: &str, album: &str) -> String {
    sidecar_on(album_artist, album, cfg!(windows))
}

pub fn sidecar_on(album_artist: &str, album: &str, windows: bool) -> String {
    join(&format!("{} - ", part(album_artist, windows)), album, "", windows)
}

/// At most `max_bytes` of UTF-8, cut between characters. A combining mark stays
/// with the character it follows. A cut result does not end in a space or a
/// dot; an empty cut becomes `_`. A string that already fits is returned as
/// it is, trailing space and dot included.
pub fn shorten(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut out = String::new();
    let mut bytes = 0usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let mut element = String::new();
        element.push(c);
        while let Some(&next) = chars.peek() {
            if is_combining(next) {
                element.push(next);
                chars.next();
            } else {
                break;
            }
        }
        if bytes + element.len() > max_bytes {
            break;
        }
        bytes += element.len();
        out.push_str(&element);
    }
    let cut = out.trim_end_matches([' ', '.']);
    if cut.is_empty() { "_".to_string() } else { cut.to_string() }
}

/// The album's own folder name, without the artist folder above it.
pub fn album_leaf(style: FolderStyle, album_artist: &str, year: &str, album: &str, windows: bool) -> String {
    match style {
        FolderStyle::ArtistAlbumYear => format!("{} ({})", part(album, windows), safe(year, windows)),
        FolderStyle::ArtistAlbum => safe(album, windows),
        FolderStyle::ArtistDashAlbum => format!("{} - {}", part(album_artist, windows), safe(album, windows)),
        FolderStyle::ArtistYearAlbum => format!("{} - {}", part(year, windows), safe(album, windows)),
    }
}

/// Where an album goes. `library` is joined as a path; the leaf has already
/// had its separators replaced, so the join cannot add a level.
pub fn album_path(style: FolderStyle, library: &Path, album_artist: &str, year: &str, album: &str) -> PathBuf {
    album_path_on(style, library, album_artist, year, album, cfg!(windows))
}

pub fn album_path_on(
    style: FolderStyle,
    library: &Path,
    album_artist: &str,
    year: &str,
    album: &str,
    windows: bool,
) -> PathBuf {
    let leaf = album_leaf(style, album_artist, year, album, windows);
    if style == FolderStyle::ArtistDashAlbum {
        library.join(leaf)
    } else {
        library.join(artist_folder(album_artist, windows)).join(leaf)
    }
}

/// The artist folder above an album. `..` and a trailing dot are decided here,
/// once, rather than by the file system.
pub fn artist_folder(album_artist: &str, windows: bool) -> String {
    safe(album_artist, windows)
}

/// The library an album folder is in: one level up for `Artist - Album`, two
/// for the styles that have an artist folder.
pub fn library_root(album_dir: &Path, style: FolderStyle) -> PathBuf {
    let parent = album_dir.parent().unwrap_or(Path::new(""));
    if style == FolderStyle::ArtistDashAlbum {
        parent.to_path_buf()
    } else {
        parent.parent().unwrap_or(Path::new("")).to_path_buf()
    }
}

/// A name that is allowed to be a whole file or folder. See [`part`] for a
/// piece that something else follows.
pub fn safe(text: &str, windows: bool) -> String {
    sanitize(text, windows, true)
}

/// [`safe`] for a piece with more of the name after it. Windows forbids a dot
/// or a space only at the end of a whole name, so `99 Miles From L.A.` keeps
/// its dot and the file is `... L.A..flac`.
pub fn part(text: &str, windows: bool) -> String {
    sanitize(text, windows, false)
}

/// True when `path` is strictly inside `library`. `.` and `..` are resolved
/// in the text. The file system is not asked, so a library that does not
/// exist yet is still a valid root, and a symlink is not followed.
pub fn is_inside(library: &str, path: &str) -> bool {
    is_inside_on(library, path, cfg!(windows))
}

pub fn is_inside_on(library: &str, path: &str, windows: bool) -> bool {
    let root = normalize(library, windows);
    let full = normalize(path, windows);
    let mut prefix = root;
    prefix.push('/');
    if windows {
        full.len() >= prefix.len() && full.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    } else {
        full.starts_with(&prefix)
    }
}

fn join(prefix: &str, part_text: &str, suffix: &str, windows: bool) -> String {
    // Four bytes stay free so a sidecar's base name can grow a `.log`.
    let room = i64::try_from(NAME_BYTES).unwrap_or(240) - prefix.len() as i64 - suffix.len() as i64 - 4;
    let room = usize::try_from(room.max(16)).unwrap_or(16);
    let body = shorten(&part(part_text, windows), room);
    let mut out = String::with_capacity(prefix.len() + body.len() + suffix.len());
    out.push_str(prefix);
    out.push_str(&body);
    out.push_str(suffix);
    out
}

fn sanitize(text: &str, windows: bool, ends_name: bool) -> String {
    let mut name = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '/' => name.push('_'),
            '"' => name.push('\''),
            // A NUL is removed, not turned into a space: it would otherwise end
            // the name early on the way to a C API.
            '\0' => {}
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => name.push(' '),
            c => name.push(c),
        }
    }
    if windows {
        let replaced: String =
            name.chars().map(|c| if matches!(c, '\\' | ':' | '*' | '?' | '<' | '>' | '|') { '_' } else { c }).collect();
        name = replaced;
        if ends_name {
            name = trim_dot_space(&name).to_string();
        }
        let stem = name.split('.').next().unwrap_or("");
        if is_windows_device(stem) {
            name.insert(0, '_');
        }
    }
    name = shorten(&name, PART_BYTES);
    if windows && ends_name {
        name = trim_dot_space(&name).to_string();
    }
    if name.is_empty() || name == "." || name == ".." { "_".to_string() } else { name }
}

fn trim_dot_space(text: &str) -> &str {
    text.trim_end_matches(['.', ' '])
}

fn is_windows_device(stem: &str) -> bool {
    let bytes = stem.as_bytes();
    let eq = |literal: &str| bytes.eq_ignore_ascii_case(literal.as_bytes());
    if eq("CON") || eq("PRN") || eq("AUX") || eq("NUL") {
        return true;
    }
    let numbered = |prefix: &str| {
        bytes.len() == 4 && bytes[..3].eq_ignore_ascii_case(prefix.as_bytes()) && (b'1'..=b'9').contains(&bytes[3])
    };
    numbered("COM") || numbered("LPT")
}

/// Marks that attach to the character before them. A cut keeps the mark with
/// that character, or drops both when the pair does not fit.
fn is_combining(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

fn normalize(path: &str, windows: bool) -> String {
    let owned;
    let path = if is_absolute(path, windows) {
        path
    } else {
        owned = match std::env::current_dir() {
            Ok(cwd) => format!("{}/{path}", cwd.display()),
            Err(_) => format!("/{path}"),
        };
        &owned
    };
    let (root, rest) = split_root(path, windows);
    let mut parts: Vec<&str> = Vec::new();
    for comp in split_components(rest, windows) {
        if comp.is_empty() || comp == "." {
            continue;
        }
        if comp == ".." {
            parts.pop();
        } else {
            parts.push(comp);
        }
    }
    let mut out = String::from(root);
    for comp in parts {
        if !out.ends_with('/') {
            out.push('/');
        }
        out.push_str(comp);
    }
    if out.is_empty() {
        out.push('/');
    }
    if windows { out.to_ascii_lowercase() } else { out }
}

fn is_absolute(path: &str, windows: bool) -> bool {
    let bytes = path.as_bytes();
    if bytes.first() == Some(&b'/') || (windows && bytes.first() == Some(&b'\\')) {
        return true;
    }
    windows
        && bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn split_root(path: &str, windows: bool) -> (&str, &str) {
    let bytes = path.as_bytes();
    if windows && bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return (&path[..2], &path[2..]);
    }
    if bytes.first() == Some(&b'/') || (windows && bytes.first() == Some(&b'\\')) {
        return ("/", &path[1..]);
    }
    ("/", path)
}

fn split_components(rest: &str, windows: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &byte) in rest.as_bytes().iter().enumerate() {
        if byte == b'/' || (windows && byte == b'\\') {
            out.push(&rest[start..i]);
            start = i + 1;
        }
    }
    out.push(&rest[start..]);
    out
}
