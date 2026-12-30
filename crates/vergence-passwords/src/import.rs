//! Passwords from another program: the CSV file it writes, read and sorted.
//!
//! In this process and not the service's, so that a slip in here happens where
//! no key is. The file is another program's word: every row either fits the
//! store's limits whole, or is left out and named.

use std::collections::HashMap;
use std::ffi::c_int;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use vergence_dm::keys::window::{Edit, Entry, IMPORT_MOST, NAME_MOST, NOTE_MOST, PASSWORD_MOST, PLACE_MOST, Put};
use vergence_dm::keys::window::{USER_MOST, kind};
use vergence_dm::secret::Wiping;

const FILE_MOST: u64 = 32 << 20;
const NONBLOCK: c_int = if cfg!(target_os = "linux") { 0o4000 } else { 4 };

/// The file that was read, to be known again when it is to be deleted.
#[derive(Clone, PartialEq, Debug)]
pub struct Source {
    pub path: PathBuf,
    id: [i64; 5],
}

fn id(m: &Metadata) -> [i64; 5] {
    [m.dev() as i64, m.ino() as i64, m.size() as i64, m.mtime(), m.mtime_nsec()]
}

impl Source {
    pub fn of(path: &Path, m: &Metadata) -> Source {
        Source { path: path.to_path_buf(), id: id(m) }
    }

    pub fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// For good, and only the very file that was read, as it was then.
    pub fn delete(&self) -> Result<(), String> {
        let now = fs::symlink_metadata(&self.path).map_err(|e| format!("The file could not be deleted: {e}."))?;
        if id(&now) != self.id {
            return Err("The file was not deleted: it is not the one that was read any more.".into());
        }
        fs::remove_file(&self.path).map_err(|e| format!("The file could not be deleted: {e}."))
    }
}

/// What is not brought in, or not all of it.
#[derive(Debug, PartialEq)]
pub struct Left {
    /// "2 entries are too long", without the names.
    pub words: String,
    pub detail: String,
    /// The file is the only place it is in.
    pub only_there: bool,
}

/// What a file holds. No Debug beyond what [Wiping] tells.
#[derive(Default, Debug)]
pub struct Found {
    /// What wrote it, where the columns tell.
    pub program: Option<&'static str>,
    pub entries: Vec<Put>,
    pub left: Vec<Left>,
}

pub fn read(path: &Path) -> Result<(Source, Found), String> {
    let (source, bytes) = open(path).map_err(|e| format!("The file could not be read: {e}."))?;
    Ok((source, parse(&bytes)?))
}

fn open(path: &Path) -> std::io::Result<(Source, Wiping)> {
    // Through a link: the file itself is what is to be deleted later.
    let path = &fs::canonicalize(path)?;
    let file: File = OpenOptions::new().read(true).custom_flags(NONBLOCK).open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("it is not a file"));
    }
    if meta.len() > FILE_MOST {
        return Err(std::io::Error::other("it is too big to be one of saved passwords"));
    }
    // Room for all of it at once: a buffer that grows leaves copies behind.
    let mut bytes = Wiping(Vec::with_capacity(meta.len() as usize + 1));
    file.take(meta.len()).read_to_end(&mut bytes.0)?;
    Ok((Source::of(path, &meta), bytes))
}

const NOT_ONE: &str =
    "This is not a file of passwords from another program. Export them there as CSV, and choose that file.";

/// The columns with a meaning here; the others go to the note.
#[derive(Clone, Copy, PartialEq)]
enum Column {
    Name,
    Place,
    User,
    Password,
    Note,
    Code,
    Kind,
    /// Nothing a person would miss.
    Ignored,
    Other,
}

fn column(name: &str) -> Column {
    match name.trim().to_ascii_lowercase().as_str() {
        "name" | "title" => Column::Name,
        "url" | "login_uri" | "website" => Column::Place,
        "username" | "login_username" => Column::User,
        "password" | "login_password" => Column::Password,
        "note" | "notes" => Column::Note,
        "totp" | "otpauth" | "login_totp" => Column::Code,
        "type" => Column::Kind,
        "guid"
        | "formactionorigin"
        | "timecreated"
        | "timelastused"
        | "timepasswordchanged"
        | "favorite"
        | "reprompt"
        | "archived"
        | "icon"
        | "last modified"
        | "created"
        | "" => Column::Ignored,
        _ => Column::Other,
    }
}

fn program(names: &[String]) -> Option<&'static str> {
    let has = |n: &str| names.iter().any(|x| x == n);
    Some(match () {
        _ if has("httprealm") => "Firefox",
        _ if has("login_uri") => "Bitwarden",
        _ if has("otpauth") && has("archived") => "1Password",
        _ if has("otpauth") => "Safari",
        _ if has("group") && has("title") => "KeePassXC",
        _ if has("name") && has("url") && has("username") => "Chrome, or a browser made from it",
        _ => return None,
    })
}

/// As text: UTF-8, or UTF-16 with its mark.
fn text(bytes: &[u8]) -> Option<Wiping> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units = bytes[2..].as_chunks().0.iter().map(|c| of(*c));
        // Three bytes at most come of two.
        let mut out = Wiping(Vec::with_capacity(bytes.len() * 3 / 2 + 4));
        for c in char::decode_utf16(units) {
            out.0.extend_from_slice(c.ok()?.encode_utf8(&mut [0; 4]).as_bytes());
        }
        Some(out)
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
            std::str::from_utf8(bytes).is_ok_and(|t| !t.contains('\0')).then(|| Wiping(bytes.to_vec()))
        }
    }
}

/// The next row of a file, and the line it began in. None at the end.
struct Rows<'a> {
    rest: &'a [u8],
    line: usize,
}

impl Rows<'_> {
    fn next(&mut self) -> Result<Option<(usize, Vec<Wiping>)>, String> {
        while let Some(rest) = self.rest.strip_prefix(b"\r\n").or(self.rest.strip_prefix(b"\n")) {
            self.rest = rest;
            self.line += 1;
        }
        if self.rest.is_empty() {
            return Ok(None);
        }
        let began = self.line;
        let mut fields = Vec::new();
        loop {
            fields.push(self.field(began)?);
            match self.rest {
                [b',', rest @ ..] => self.rest = rest,
                [b'\r', b'\n', rest @ ..] | [b'\n', rest @ ..] => {
                    self.rest = rest;
                    self.line += 1;
                    return Ok(Some((began, fields)));
                }
                _ => return Ok(Some((began, fields))),
            }
        }
    }

    /// Up to what ends it, which stays.
    fn field(&mut self, began: usize) -> Result<Wiping, String> {
        let Some(quoted) = self.rest.strip_prefix(b"\"") else {
            let end = self.rest.iter().position(|b| matches!(b, b',' | b'\n')).unwrap_or(self.rest.len());
            let (mut field, _) = self.rest.split_at(end);
            if self.rest.get(end) == Some(&b'\n') {
                field = field.strip_suffix(b"\r").unwrap_or(field);
            }
            self.rest = &self.rest[field.len()..];
            return Ok(Wiping(field.to_vec()));
        };
        // Where it ends first, so that there is room for all of it at once.
        let broken = || format!("The file is damaged: the quotes in line {began} do not end. Export it again.");
        let mut end = 0;
        loop {
            match (quoted.get(end), quoted.get(end + 1)) {
                (Some(b'"'), Some(b'"')) => end += 2,
                (Some(b'"'), None | Some(b',' | b'\n' | b'\r')) => break,
                (Some(b'"') | None, _) => return Err(broken()),
                _ => end += 1,
            }
        }
        let mut out = Wiping(Vec::with_capacity(end));
        let mut at = 0;
        while at < end {
            out.0.push(quoted[at]);
            at += if quoted[at] == b'"' { 2 } else { 1 };
        }
        self.line += quoted[..end].iter().filter(|b| **b == b'\n').count();
        self.rest = &quoted[end + 1..];
        Ok(out)
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// The first few of them.
fn some_of(names: &[String]) -> String {
    let mut words = names.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > 8 {
        words += &format!(" and {} more", names.len() - 8);
    }
    words
}

pub fn parse(bytes: &[u8]) -> Result<Found, String> {
    let bytes = text(bytes).ok_or(NOT_ONE)?;
    let mut rows = Rows { rest: &bytes, line: 1 };
    let (_, head) = rows.next()?.ok_or(NOT_ONE)?;
    let head: Vec<String> = head.iter().map(|h| String::from_utf8_lossy(h).trim().to_string()).collect();
    let columns: Vec<Column> = head.iter().map(|h| column(h)).collect();
    if !columns.contains(&Column::Password) || !(columns.contains(&Column::Place) || columns.contains(&Column::Name)) {
        return Err(NOT_ONE.into());
    }
    let lower: Vec<String> = head.iter().map(|h| h.to_ascii_lowercase()).collect();
    let mut found = Found { program: program(&lower), ..Found::default() };
    let (mut long, mut cards, mut broken, mut codes, mut twice) = (vec![], vec![], vec![], vec![], vec![]);
    let (mut empty, mut own) = (0, 0);
    // Where each is that has this site and this user name.
    let mut same: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let mut named: HashMap<(String, String, String), usize> = HashMap::new();
    let mut bare: Vec<String> = Vec::new();
    while let Some((line, fields)) = rows.next()? {
        if fields.len() != columns.len() {
            broken.push(format!("line {line}"));
            continue;
        }
        let row = Row { head: &head, columns: &columns, fields: &fields };
        let place = row.text(Column::Place);
        // The browser's own sign-in: a key of its sync, and no password.
        if place.starts_with("chrome://") {
            own += 1;
            continue;
        }
        let name = row.name(&place);
        if !matches!(row.text(Column::Kind).to_ascii_lowercase().as_str(), "" | "login" | "note") {
            cards.push(name);
            continue;
        }
        if row.is_empty() {
            if row.text(Column::Name).is_empty() && place.is_empty() {
                empty += 1;
            } else {
                bare.push(name);
            }
            continue;
        }
        let Some(p) = row.put(name.clone(), place) else {
            long.push(name);
            continue;
        };
        if row.all(Column::Code).any(|(_, t)| !t.trim().is_empty()) {
            codes.push(name.clone());
        }
        let at = same.entry((site(&p.place, &p.name), p.user.clone())).or_default();
        let whole = |i: &&usize| {
            let o: &Put = &found.entries[**i];
            o.password == p.password
                && o.note == p.note
                && o.name == p.name
                && bare_link(&o.place) == bare_link(&p.place)
        };
        if let Some(i) = at.iter().find(whole) {
            // The better address of the two.
            if p.place.starts_with("https:") && found.entries[*i].place.starts_with("http:") {
                found.entries[*i].place = p.place;
            }
            twice.push(name);
            continue;
        }
        if found.entries.len() == IMPORT_MOST {
            return Err(format!(
                "There are more than {IMPORT_MOST} passwords in this file, which is all that can be kept."
            ));
        }
        at.push(found.entries.len());
        // The prompt has to tell one from the other.
        let so_named = named.entry((site(&p.place, &p.name), p.user.clone(), p.name.to_lowercase())).or_insert(0);
        *so_named += 1;
        let name = if *so_named > 1 { with_end(&p.name, &format!(" ({so_named})")) } else { p.name.clone() };
        found.entries.push(Put { name, ..p });
    }
    let mut left = |names: &[String], one: &str, many: &str, why: &str, only_there: bool| {
        if !names.is_empty() {
            let detail = if why.is_empty() { some_of(names) } else { format!("{}. {why}", some_of(names)) };
            found.left.push(Left { words: plural(names.len(), one, many), detail, only_there });
        }
    };
    left(&cards, "is not a password", "are not passwords", "Cards and the like are not kept yet", true);
    left(
        &codes,
        "one-time code",
        "one-time codes",
        "Codes are not kept yet; the passwords beside them are brought in",
        true,
    );
    left(&bare, "has no password", "have no password", "Only a name or an address, and nothing to keep", true);
    left(&long, "does not fit", "do not fit", "Too long, or not text of one line", true);
    left(&broken, "row is damaged", "rows are damaged", "Not as many columns as the first line has", true);
    left(
        &twice,
        "is in the file twice",
        "are in the file twice",
        "The same password both times: one is brought in",
        false,
    );
    if empty > 0 {
        let words = plural(empty, "row holds nothing", "rows hold nothing");
        found.left.push(Left { words, detail: "Not even a name".into(), only_there: false });
    }
    if own > 0 {
        let words = plural(own, "is the browser's own", "are the browser's own");
        found.left.push(Left {
            words,
            detail: "What its sync signs in with, and no password".into(),
            only_there: false,
        });
    }
    Ok(found)
}

struct Row<'a> {
    head: &'a [String],
    columns: &'a [Column],
    fields: &'a [Wiping],
}

impl Row<'_> {
    fn all(&self, c: Column) -> impl Iterator<Item = (&String, &str)> {
        let of = self.columns.iter().zip(self.head).zip(self.fields);
        of.filter(move |((x, _), _)| **x == c).map(|((_, h), f)| (h, std::str::from_utf8(f).unwrap_or_default()))
    }

    /// The first of these columns that has something.
    fn text(&self, c: Column) -> String {
        self.all(c).map(|(_, t)| t.trim()).find(|t| !t.is_empty()).unwrap_or_default().to_string()
    }

    fn is_empty(&self) -> bool {
        let kept = [Column::User, Column::Password, Column::Note, Column::Other, Column::Code];
        kept.iter().all(|c| self.all(*c).all(|(_, t)| t.trim().is_empty()))
    }

    fn name(&self, place: &str) -> String {
        let own = self.text(Column::Name);
        let host = host(place);
        let name = match (own.is_empty(), host) {
            (false, _) => own,
            (true, Some(h)) => h,
            (true, None) if !place.is_empty() => place.to_string(),
            _ => "Without a name".into(),
        };
        let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        with_end(&name, "")
    }

    /// None: something in it does not fit.
    fn put(&self, name: String, mut place: String) -> Option<Put> {
        let mut note = Wiping(Vec::with_capacity(NOTE_MOST + 1));
        let mut more = |t: &[&str]| {
            let len: usize = t.iter().map(|t| t.len()).sum();
            let fits = note.len() + len < NOTE_MOST;
            if fits {
                if !note.is_empty() {
                    note.0.push(b'\n');
                }
                t.iter().for_each(|t| note.0.extend_from_slice(t.as_bytes()));
            }
            fits
        };
        let mut fits = self.all(Column::Note).filter(|(_, t)| !t.trim().is_empty()).all(|(_, t)| more(&[t]));
        // Bitwarden's several addresses of one entry.
        if let Some(i) = place.find(",http") {
            fits &= more(&["Also: ", &place[i + 1..]]);
            place.truncate(i);
        }
        // A second column of the same meaning, and a name that is cut or changed.
        for c in [Column::Name, Column::Place, Column::User, Column::Password] {
            let mut all = self.all(c).filter(|(_, t)| !t.trim().is_empty());
            let first = all.next().map_or("", |(_, t)| t.trim());
            fits &= all.filter(|(_, t)| t.trim() != first).all(|(h, t)| more(&[h, ": ", t]));
            if c == Column::Name && !first.is_empty() && first != name {
                fits &= more(&["Name: ", first]);
            }
        }
        fits &= self.all(Column::Other).filter(|(_, t)| !t.trim().is_empty()).all(|(h, t)| more(&[h, ": ", t]));
        // As it is: a space at its end may be meant.
        let password = self.all(Column::Password).map(|(_, t)| t).find(|t| !t.is_empty()).unwrap_or_default();
        let user = self.text(Column::User);
        let one_line = |t: &str, most| t.len() <= most && !t.chars().any(char::is_control);
        if !fits || password.len() > PASSWORD_MOST || !one_line(&user, USER_MOST) || !one_line(&place, PLACE_MOST) {
            return None;
        }
        let set = |b: Wiping| if b.is_empty() { Edit::Keep } else { Edit::Set(b) };
        // Not the whole of the room that was made for it.
        let note = Wiping(note.to_vec());
        Some(Put {
            kind: kind_of(&place),
            name,
            place,
            user,
            password: set(Wiping(password.as_bytes().to_vec())),
            note: set(note),
            ..Put::default()
        })
    }
}

fn kind_of(place: &str) -> u16 {
    let lower = place.to_ascii_lowercase();
    let is = |all: &[&str]| all.iter().any(|s| lower.starts_with(s));
    match () {
        _ if is(&["http://", "https://"]) => kind::WEB,
        _ if is(&["ssh://", "sftp://", "ftp://", "ftps://", "smb://", "rdp://", "vnc://"]) => kind::MACHINE,
        _ if !lower.contains(':') && lower.contains('.') && !lower.contains(' ') => kind::WEB,
        _ => kind::NOTE,
    }
}

/// The name cut where it has to be, so that this end has room.
fn with_end(name: &str, end: &str) -> String {
    let mut most = (NAME_MOST - end.len()).min(name.len());
    while !name.is_char_boundary(most) {
        most -= 1;
    }
    format!("{}{end}", &name[..most])
}

/// The site an address is of.
fn host(place: &str) -> Option<String> {
    let lower = place.trim().to_lowercase();
    let rest = match lower.split_once("://") {
        Some((_, rest)) => rest,
        None if lower.contains('.') && !lower.contains([' ', ':']) => &lower,
        None => return None,
    };
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then(|| host.to_string())
}

/// An address without what makes no other place of it.
fn bare_link(place: &str) -> String {
    let rest = place.strip_prefix("https://").or_else(|| place.strip_prefix("http://"));
    let rest = rest.map_or(place, |r| r.strip_prefix("www.").unwrap_or(r));
    rest.trim_end_matches('/').to_string()
}

/// An address to be shown: the password that some have in them is not.
pub fn shown(place: &str) -> String {
    let Some((scheme, rest)) = place.split_once("://") else { return place.into() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rsplit_once('@').and_then(|(who, _)| Some((who, who.split_once(':')?.0))) {
        Some((who, user)) => format!("{scheme}://{user}:•••{}", &rest[who.len()..]),
        None => place.into(),
    }
}

/// What two entries of one place have the same: its site, or the name where
/// there is no place.
fn site(place: &str, name: &str) -> String {
    match host(place) {
        Some(h) => h,
        None if !place.trim().is_empty() => place.trim().to_lowercase(),
        None => format!("\n{}", name.trim().to_lowercase()),
    }
}

/// Which of them are here already: the same site, and the same user name. That
/// is all that is said; whether the password is the same is not known here.
pub fn here(entries: &[Put], list: &[Entry]) -> Vec<bool> {
    let have: std::collections::HashSet<(String, &str)> =
        list.iter().map(|e| (site(&e.place, &e.name), e.user.trim())).collect();
    entries.iter().map(|p| have.contains(&(site(&p.place, &p.name), p.user.as_str()))).collect()
}

/// One that is here already, brought in beside it.
pub fn beside(p: &Put) -> Put {
    Put { name: with_end(&p.name, " (imported)"), ..p.clone() }
}

#[cfg(test)]
mod tests;
