//! What the window knows, and what becomes of it: no window in here, and no
//! waiting. What is to be done outside comes out as [Effect]s.

use crate::import::{self, Found, Source};
use crate::link::News;
use crate::made::{self, Recipe};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vergence_dm::keys::window::{self, Edit, Entry, FromService, Id, Older, Part, Put, ToService, kind};
use vergence_dm::keys::{Purpose, Refusal, State};
use vergence_dm::secret::Wiping;
use vergence_protocol::sock;
use vergence_widgets::{AreaOptions, TextDoc};

/// How long a secret stays in the window.
pub const SHOWN: Duration = Duration::from_secs(30);

pub enum Effect {
    Copy(Wiping),
    /// Asks vdm to open the store: it waits for the person, so not here.
    Unlock,
    /// A backup, to be written there.
    Write(u32, PathBuf, Vec<u8>),
    /// A new file, to export to.
    MakeFile(PathBuf),
    /// It is written: so many entries, and so many not whole.
    LookAt(PathBuf, Arc<File>, u32, u32),
    /// It came to nothing.
    Discard(PathBuf, Arc<File>),
}

/// A backup on its way to the service.
struct Sending {
    file: Vec<u8>,
    sent: usize,
}

/// What the whole window is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Nothing is known yet.
    Waiting,
    NoService,
    /// The service, or vdm, is from before an update.
    Old,
    NotHere,
    /// The store, where it is not open.
    Store(State),
    List,
}

enum Asked {
    /// The list from there on.
    List,
    Put,
    Remove,
    SetUp(Purpose),
    /// Which older copies there are.
    Older,
    Back(OldCopy),
    /// The store's file, for a backup.
    Sealed,
    BackedUp,
    /// A part of a backup; true: the last one, which asks the person.
    Restore(bool),
    Import,
    Export,
    /// Nothing more of what was asked before.
    Cancel,
    Secret(Id, Purpose),
}

/// An older copy of the store.
#[derive(Clone, Copy)]
pub struct OldCopy {
    which: Older,
    pub at: u64,
    /// It is from before the keys were changed.
    pub other_key: bool,
}

/// The page to go back from.
pub struct Back {
    pub chosen: usize,
}

/// Another program's file, looked at before it is brought in and after.
pub struct Import {
    pub source: Source,
    pub found: Found,
    /// Which of its entries are here already.
    pub here: Vec<bool>,
    /// Those are to be added too.
    pub also: bool,
    /// Every one is shown, and not the first few.
    pub all: bool,
    /// What is on its way, and how many of them went.
    sending: Option<(Vec<Put>, usize)>,
    /// How many were added, once they are.
    pub done: Option<usize>,
    /// Left without adding any: what is still to be said is that the file is there.
    pub left: bool,
}

impl Import {
    /// What would be added now.
    pub fn fresh(&self) -> impl Iterator<Item = &Put> {
        self.found.entries.iter().zip(&self.here).filter(|(_, h)| !**h).map(|(p, _)| p)
    }

    pub fn here(&self) -> impl Iterator<Item = &Put> {
        self.found.entries.iter().zip(&self.here).filter(|(_, h)| **h).map(|(p, _)| p)
    }

    pub fn count(&self) -> usize {
        if self.also { self.found.entries.len() } else { self.fresh().count() }
    }

    pub fn sending(&self) -> bool {
        self.sending.is_some()
    }

    /// Only the names of what stayed behind are needed from here on.
    fn no_secrets(&mut self) {
        for p in &mut self.found.entries {
            (p.password, p.note) = (Edit::Keep, Edit::Keep);
        }
    }
}

struct Exporting {
    path: PathBuf,
    /// None: it is being made.
    file: Option<Arc<File>>,
    /// The service is done with it.
    written: bool,
}

/// Every password is in a file now, for anyone to read.
pub struct Exported {
    pub path: PathBuf,
    /// None: it is not where it was made.
    pub source: Option<Source>,
    pub entries: u32,
    pub partly: u32,
}

/// An entry's secrets, for a while.
pub struct Shown {
    pub password: Option<String>,
    pub note: Option<String>,
    pub until: Instant,
}

fn wipe(t: &mut String) {
    drop(Wiping(std::mem::take(t).into_bytes()));
}

impl Drop for Shown {
    fn drop(&mut self) {
        [&mut self.password, &mut self.note].into_iter().flatten().for_each(wipe);
    }
}

/// An entry being written, a new one or one that is there.
pub struct Form {
    pub id: Option<Id>,
    /// When the entry was changed last, as the list had it.
    changed: u64,
    pub kind: u16,
    pub name: String,
    pub place: String,
    pub user: String,
    /// None: as it was, which the window does not know.
    pub password: Option<String>,
    pub note: Option<TextDoc>,
    had: (bool, bool),
    /// The password and the note were shown when this was begun, and were not
    /// touched since: they go when what is shown would have gone.
    shown: (bool, bool),
    until: Option<Instant>,
    pub recipe: Recipe,
    /// The password is one made here, and made again as the recipe changes.
    pub made: bool,
    pub saving: bool,
    /// Something was typed.
    pub touched: bool,
    pub error: String,
}

impl Drop for Form {
    fn drop(&mut self) {
        self.password.iter_mut().for_each(wipe);
        if let Some(note) = &self.note {
            note.borrow_mut().set_text("");
        }
    }
}

/// No Debug: a password is in it.
#[derive(Clone)]
pub enum Typed {
    Kind(u16),
    Name(String),
    Place(String),
    User(String),
    Password(String),
    Note,
    /// The password is to be another, and one is made.
    Make,
    ReplaceNote,
    Length(u8),
    Letters,
    Digits,
    Symbols,
}

impl Form {
    fn new() -> Form {
        let mut f = Form {
            id: None,
            changed: 0,
            kind: kind::WEB,
            name: String::new(),
            place: String::new(),
            user: String::new(),
            password: None,
            note: Some(note("")),
            had: (false, false),
            shown: (false, false),
            until: None,
            recipe: Recipe::default(),
            made: false,
            saving: false,
            touched: false,
            error: String::new(),
        };
        f.make();
        f
    }

    /// What was only shown goes back to being as it was.
    fn hide(&mut self) {
        self.until = None;
        if std::mem::take(&mut self.shown.0) {
            self.password.iter_mut().for_each(wipe);
            self.password = None;
        }
        if std::mem::take(&mut self.shown.1)
            && let Some(note) = self.note.take()
        {
            note.borrow_mut().set_text("");
        }
    }

    fn make(&mut self) {
        match made::password(&self.recipe) {
            Some(p) => {
                self.shown.0 = false;
                self.password.iter_mut().for_each(wipe);
                self.password = Some(p);
                self.made = true;
            }
            None => self.error = "No password could be made. Type one.".into(),
        }
    }

    fn typed(&mut self, t: Typed) {
        self.error.clear();
        self.touched = true;
        let mut recipe = self.recipe;
        match t {
            Typed::Kind(k) => self.kind = k,
            Typed::Name(t) => self.name = t,
            Typed::Place(t) => self.place = t,
            Typed::User(t) => self.user = t,
            Typed::Password(t) => {
                self.password.iter_mut().for_each(wipe);
                self.password = Some(t);
                self.made = false;
                self.shown.0 = false;
            }
            Typed::Note => self.shown.1 = false,
            Typed::Make => self.make(),
            Typed::ReplaceNote => self.note = Some(note("")),
            Typed::Length(n) => recipe.length = n,
            Typed::Letters => recipe.letters ^= true,
            Typed::Digits => recipe.digits ^= true,
            Typed::Symbols => recipe.symbols ^= true,
        }
        // The last kind stays: there would be nothing to make one of.
        if recipe != self.recipe && !recipe.is_empty() {
            self.recipe = recipe;
            if self.made {
                self.make();
            }
        }
    }

    /// What is sent, or what is wrong with it.
    fn put(&self) -> Result<Put, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give it a name first.".into());
        }
        let edit = |t: Option<Wiping>, had: bool| match t {
            None => Edit::Keep,
            Some(t) if t.is_empty() => {
                if had {
                    Edit::Clear
                } else {
                    Edit::Keep
                }
            }
            Some(t) => Edit::Set(t),
        };
        let p = Put {
            id: self.id,
            changed: self.changed,
            kind: self.kind,
            name: name.into(),
            place: self.place.trim().into(),
            user: self.user.trim().into(),
            password: edit(self.password.as_ref().map(|p| Wiping(p.clone().into_bytes())), self.had.0),
            note: edit(self.note.as_ref().map(|n| Wiping(n.borrow().text().into_bytes())), self.had.1),
        };
        let long = |e: &Edit, most| matches!(e, Edit::Set(b) if b.len() > most);
        let what = [
            (p.name.len() > window::NAME_MOST, "name"),
            (p.place.len() > window::PLACE_MOST, "address"),
            (p.user.len() > window::USER_MOST, "user name"),
            (long(&p.password, window::PASSWORD_MOST), "password"),
            (long(&p.note, window::NOTE_MOST), "note"),
        ];
        match what.iter().find(|(over, _)| *over) {
            Some((_, what)) => Err(format!("The {what} is too long to keep.")),
            None => Ok(p),
        }
    }
}

/// A note to write in, told to nobody.
fn note(text: &str) -> TextDoc {
    TextDoc::with_options(
        text,
        AreaOptions {
            font: "sans-serif".into(),
            line_numbers: false,
            current_line: false,
            complete: false,
            spell: false,
            untold: true,
            ..Default::default()
        },
    )
}

/// A website's address as one to open: of the web, and nothing else a program
/// would be started for.
pub fn web_link(place: &str) -> Option<String> {
    let place = place.trim();
    let lower = place.to_ascii_lowercase();
    let web = lower.starts_with("https://") || lower.starts_with("http://");
    // A name alone, as people write it.
    let bare = !place.contains(':') && place.contains('.') && !place.starts_with(['-', '/', '.']);
    let clean = !place.contains(char::is_whitespace);
    if web && clean { Some(place.into()) } else { (bare && clean).then(|| format!("https://{place}")) }
}

/// This window's secret copy, as the server tells of it.
#[derive(Clone, Copy, PartialEq)]
enum Copied {
    No,
    Sent,
    There,
}

#[derive(Default)]
struct Coming {
    number: u32,
    counter: u64,
    entries: Vec<Entry>,
}

pub struct Model {
    out: Option<UnixStream>,
    numbers: u32,
    asked: HashMap<u32, Asked>,
    effects: Vec<Effect>,
    /// The service has said that this is the window.
    greeted: bool,
    page: Page,
    pub read_only: bool,
    /// By name, whatever the order in the store.
    pub list: Vec<Entry>,
    coming: Coming,
    /// The list has come once since the store opened.
    pub listed: bool,
    pub chosen: Option<Id>,
    pub search: String,
    pub shown: Option<Shown>,
    pub form: Option<Form>,
    /// The older copies, the newest first, once they are known.
    pub older: Option<Vec<OldCopy>>,
    pub back: Option<Back>,
    pub import: Option<Import>,
    pub exported: Option<Exported>,
    /// Where an export goes, and the open file once it is made.
    exporting: Option<Exporting>,
    /// When the last backup was made (0: never), and the changes since.
    pub backed_up: (u64, u32),
    /// The backup being made: its number, where to, and what has come of the file.
    making: Option<(u32, PathBuf, Vec<u8>)>,
    /// So that one still being written at a lock is not taken for a later one.
    backups: u32,
    sending: Option<Sending>,
    /// The last thing that happened, in a line.
    pub note: String,
    /// The same, for the list that comes once the store is said to be open.
    note_open: String,
    /// What became of the paper or the file, not cleared by the closing that
    /// comes right after, and said again once it is open.
    note_after: String,
    /// A new recovery key may be the one that counts now.
    key_not_known: bool,
    copied: Copied,
    /// vdm is asked to open the store.
    unlocking: bool,
}

impl Model {
    pub fn new() -> Model {
        Model {
            out: None,
            numbers: 0,
            asked: HashMap::new(),
            effects: Vec::new(),
            greeted: false,
            page: Page::Waiting,
            read_only: false,
            list: Vec::new(),
            coming: Coming::default(),
            listed: false,
            chosen: None,
            search: String::new(),
            shown: None,
            form: None,
            older: None,
            back: None,
            import: None,
            exported: None,
            exporting: None,
            backed_up: (0, 0),
            making: None,
            backups: 0,
            sending: None,
            note: String::new(),
            note_open: String::new(),
            note_after: String::new(),
            key_not_known: false,
            copied: Copied::No,
            unlocking: false,
        }
    }

    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn page(&self) -> Page {
        self.page
    }

    pub fn entry(&self) -> Option<&Entry> {
        let id = self.chosen?;
        self.list.iter().find(|e| e.id == id)
    }

    /// The person is asked something at the prompt.
    pub fn asking(&self) -> bool {
        self.unlocking
            || self
                .asked
                .values()
                .any(|a| matches!(a, Asked::Secret(..) | Asked::SetUp(_) | Asked::Back(_) | Asked::Restore(true)))
    }

    /// A file is being read or written: one at a time.
    fn busy(&self) -> bool {
        self.asking()
            || self.making.is_some()
            || self.sending.is_some()
            || self.exporting.is_some()
            || self.import.as_ref().is_some_and(Import::sending)
    }

    /// The list, or the page there is without one, and nothing over it.
    fn plain(&self) -> bool {
        self.form.is_none() && self.back.is_none() && self.import.is_none() && !self.exports()
    }

    /// One is on its way, or there is something to say of its file.
    fn exports(&self) -> bool {
        self.exporting.is_some() || self.exported.is_some()
    }

    pub fn exporting(&self) -> bool {
        self.exporting.is_some()
    }

    /// The list is what is seen.
    pub fn on_list(&self) -> bool {
        self.page == Page::List && self.back.is_none() && self.import.is_none() && !self.exports()
    }

    /// A form's answer is on its way.
    pub fn saving(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.saving)
    }

    fn send(&mut self, m: &ToService, asked: Asked) -> u32 {
        self.hand(m, asked, None)
    }

    /// With an open file beside it.
    fn hand(&mut self, m: &ToService, asked: Asked, file: Option<&File>) -> u32 {
        // What comes of this is the news then.
        if matches!(asked, Asked::Put | Asked::Import | Asked::SetUp(_) | Asked::Back(_) | Asked::Restore(_)) {
            self.note_after.clear();
        }
        // 0 is for what nobody asked for.
        self.numbers = self.numbers.checked_add(1).unwrap_or(1);
        // An error shows as the end of the connection, on the thread that reads.
        if let Some(out) = &mut self.out
            && match file {
                Some(f) => sock::send_all(out, &m.to_bytes(self.numbers), &[f.as_raw_fd()]),
                None => out.write_all(&m.to_bytes(self.numbers)),
            }
            .is_ok()
        {
            self.asked.insert(self.numbers, asked);
        } else if let Some(out) = self.out.take() {
            let _ = out.shutdown(std::net::Shutdown::Both);
        }
        self.numbers
    }

    /// Whatever came out of the store goes, and what was being typed.
    fn forget(&mut self) {
        if self.form.take().is_some_and(|f| f.touched) {
            self.note = "The store closed, and what you were typing was not saved.".into();
        }
        // What is still to be said of a file that was brought in stays: it holds
        // the passwords for anyone to read.
        if let Some(i) = self.import.take_if(|i| i.done.is_none() && !i.left) {
            self.note = if i.sending.is_some_and(|(all, sent)| sent == all.len()) {
                "The store closed as they were being imported: look whether they are here.".into()
            } else {
                "The store closed, and nothing was imported.".into()
            };
        }
        self.shown = None;
        self.list.clear();
        self.listed = false;
        self.coming = Coming::default();
        self.older = None;
        self.back = None;
        self.making = None;
        if self.discard() {
            self.note = "The store closed, and nothing was exported.".into();
        }
        self.asked.retain(|_, a| matches!(a, Asked::SetUp(_) | Asked::Back(_) | Asked::Restore(_)));
        self.search.clear();
    }

    pub fn news(&mut self, n: News) {
        match n {
            News::Up(out) => {
                self.out = Some(out);
                self.sending = None;
                self.greeted = false;
                self.asked.clear();
                self.discard();
            }
            News::Written(number, path, done) => self.written(number, &path, done),
            News::Read(file) => match file {
                Ok(file) if !self.busy() && self.out.is_some() => {
                    self.sending = Some(Sending { file, sent: 0 });
                    self.send_part();
                }
                Ok(_) => {}
                Err(e) => self.note = format!("The backup could not be read: {e}."),
            },
            News::Down => {
                self.out = None;
                self.sending = None;
                self.asked.clear();
                self.forget();
                if !matches!(self.page, Page::Old | Page::NotHere) {
                    self.page = Page::NoService;
                }
            }
            News::ToImport(found) => match found {
                Ok((source, found)) if self.can_import() => {
                    self.note.clear();
                    self.shown = None;
                    let here = import::here(&found.entries, &self.list);
                    self.import = Some(Import {
                        source,
                        found,
                        here,
                        also: false,
                        all: false,
                        sending: None,
                        done: None,
                        left: false,
                    });
                }
                Ok(_) => {}
                Err(e) => self.note = e,
            },
            News::FileMade(path, made) => {
                let here = self.page == Page::List
                    && self.exporting.as_ref().is_some_and(|e| e.path == path && e.file.is_none());
                match made {
                    Ok(file) if here => {
                        let file = Arc::new(file);
                        self.exporting = Some(Exporting { path, file: Some(file.clone()), written: false });
                        self.hand(&ToService::Export, Asked::Export, Some(&file));
                    }
                    Ok(file) => self.effects.push(Effect::Discard(path, Arc::new(file))),
                    Err(why) if here => {
                        self.exporting = None;
                        self.note = why;
                    }
                    Err(_) => {}
                }
            }
            News::Exported(path, source, entries, partly) => {
                self.exporting = None;
                self.shown = None;
                self.note.clear();
                self.exported = Some(Exported { path, source, entries, partly });
            }
            News::Deleted(source, done) => {
                let exported = self.exported.as_ref().is_some_and(|e| e.source.as_ref() == Some(&source));
                let imported = self.import.as_ref().is_some_and(|i| (i.done.is_some() || i.left) && i.source == source);
                match done {
                    // Another file's page by now.
                    _ if !exported && !imported => {}
                    Ok(()) => {
                        if exported {
                            self.exported = None;
                        } else {
                            self.import = None;
                        }
                        self.note = format!("“{}” is deleted.", source.name());
                    }
                    Err(why) => self.note = why,
                }
            }
            News::Discarded => {}
            News::Unlocked(error) => {
                self.unlocking = false;
                self.note = match error {
                    Some(e) if e != vergence_dm::elevate::DECLINED => format!("They could not be opened: {e}"),
                    _ => String::new(),
                };
            }
            News::Old => self.page = Page::Old,
            News::Said(number, m) => self.said(number, m),
        }
    }

    /// Some time after connecting: a service of this version has said hello.
    pub fn silent(&mut self) {
        if self.out.is_some() && !self.greeted {
            self.page = Page::Old;
        }
    }

    fn said(&mut self, number: u32, m: FromService) {
        let asked = self.asked.remove(&number);
        match (m, asked) {
            (FromService::Hello(window::VERSION), _) => self.greeted = true,
            (FromService::Hello(_), _) => self.page = Page::Old,
            (FromService::Refused { why: Refusal::NotHere, .. }, None) if number == 0 => self.page = Page::NotHere,
            (FromService::State { state, read_only, older }, _) => {
                self.read_only = read_only;
                let open = state == State::Open;
                if !open || self.page != Page::List {
                    self.note.clear();
                    self.forget();
                    // It knows more than what the closing says by itself.
                    if !self.note_after.is_empty() {
                        self.note = self.note_after.clone();
                    }
                }
                self.page = if open { Page::List } else { Page::Store(state) };
                let mut kept = std::mem::take(&mut self.note_open);
                if older && kept.is_empty() {
                    kept = PUT_BACK.into();
                    // Both, where there are both.
                    if open && !self.note_after.is_empty() {
                        kept = format!("{} {kept}", self.note_after);
                    }
                }
                // Known only by now, where the answer came first.
                if read_only && kept == RECOVERED {
                    kept = ONLY_READ.into();
                }
                match state {
                    State::Open => {
                        self.note_after.clear();
                        self.key_not_known = false;
                        if !kept.is_empty() {
                            self.note = kept;
                        }
                        self.fetch();
                    }
                    State::None | State::Closed => {}
                    // Each may be damage that looks like something else, so
                    // each has this way out.
                    _ => self.ask_older(),
                }
            }
            (FromService::Page { counter, from, of, backed_up, entries }, Some(Asked::List))
                if number == self.coming.number =>
            {
                let c = &mut self.coming;
                if from == 0 {
                    c.counter = counter;
                    c.entries.clear();
                }
                // Changed between two pages: from the start again.
                if counter != c.counter || from as usize != c.entries.len() || (entries.is_empty() && from < of) {
                    return self.fetch();
                }
                c.entries.extend(entries);
                let have = c.entries.len() as u32;
                if have < of {
                    self.coming.number = self.send(&ToService::List(have), Asked::List);
                } else {
                    self.list = std::mem::take(&mut c.entries);
                    self.list.sort_by_cached_key(|e| (e.name.to_lowercase(), e.id));
                    self.listed = true;
                    self.backed_up = backed_up;
                    // It may have changed since the file was looked at.
                    if let Some(i) = self.import.as_mut().filter(|i| i.done.is_none() && !i.left && !i.sending()) {
                        i.here = import::here(&i.found.entries, &self.list);
                    }
                    if self.entry().is_none() {
                        self.shown = None;
                        let first = self.sorted().next().and_then(|(_, l)| l.first().map(|e| e.id));
                        self.chosen = first;
                    }
                }
            }
            (FromService::Done(id), Some(Asked::Put)) => {
                self.form = None;
                self.chosen = id;
                self.shown = None;
                self.note = "Saved.".into();
                self.fetch();
            }
            (FromService::Done(_), Some(Asked::Import)) => self.import_next(),
            (FromService::Sealed { of, bytes }, Some(Asked::Sealed)) => {
                let Some((_, _, file)) = &mut self.making else { return };
                file.extend_from_slice(&bytes);
                let have = file.len() as u32;
                if have < of && !bytes.is_empty() {
                    self.send(&ToService::Sealed(have), Asked::Sealed);
                } else if let Some((number, path, file)) = &mut self.making {
                    // Its place stays taken until it is written.
                    self.effects.push(Effect::Write(*number, path.clone(), std::mem::take(file)));
                }
            }
            (FromService::Done(_), Some(Asked::BackedUp)) => self.fetch(),
            (FromService::Done(_), Some(Asked::Restore(false))) => self.send_part(),
            (FromService::Done(_), Some(Asked::Restore(true))) => {
                self.sending = None;
                self.say_open(
                    "These are your passwords as they were in the backup. The recovery key you had then is the one to \
                     keep."
                        .into(),
                );
                if self.page == Page::List {
                    self.fetch();
                }
            }
            (FromService::Added { added, here, left }, Some(Asked::Restore(_))) => {
                self.sending = None;
                self.note = added_words(added, here, left);
                self.fetch();
            }
            (FromService::Exported { entries, partly }, Some(Asked::Export)) => {
                if let Some(Exporting { path, file: Some(file), written }) = &mut self.exporting {
                    *written = true;
                    self.effects.push(Effect::LookAt(path.clone(), file.clone(), entries, partly));
                }
            }
            (FromService::Older { now, all }, Some(Asked::Older)) => {
                let copy = |which: Older| OldCopy {
                    which,
                    at: which.saved_at,
                    other_key: now != [0; 16] && which.key_id != now,
                };
                self.older = Some(all.into_iter().map(copy).collect());
            }
            (FromService::Done(_), Some(Asked::Back(copy))) => {
                self.back = None;
                self.shown = None;
                let mut words = format!("These are your passwords as they were: {}.", when(copy.at));
                if copy.other_key {
                    words += " The recovery key you had then is the one to keep.";
                }
                self.say_open(words);
                if self.page == Page::List {
                    self.fetch();
                }
            }
            (FromService::Done(_), Some(Asked::SetUp(Purpose::Recover))) => {
                self.say_open(if self.read_only { ONLY_READ } else { RECOVERED }.into());
            }
            (FromService::Done(_), Some(Asked::SetUp(Purpose::NewKey))) => {
                self.note =
                    "Your new recovery key opens them from now on. A backup made before still opens with the old one."
                        .into();
            }
            (FromService::Done(_), Some(Asked::Remove)) => {
                self.shown = None;
                self.fetch();
            }
            (FromService::Secret { password, note }, Some(Asked::Secret(id, purpose))) => {
                self.note.clear();
                match purpose {
                    Purpose::Copy => {
                        self.effects.push(Effect::Copy(password));
                        self.note =
                            "Copied. It leaves the clipboard after a minute, at a lock, or when this window closes."
                                .into();
                        self.copied = Copied::Sent;
                    }
                    // Another was chosen meanwhile, or this one is being changed.
                    _ if self.chosen != Some(id) || self.form.is_some() => {}
                    _ => {
                        let text = |b: &Wiping| (!b.is_empty()).then(|| String::from_utf8_lossy(b).into_owned());
                        self.shown =
                            Some(Shown { password: text(&password), note: text(&note), until: Instant::now() + SHOWN });
                    }
                }
                // The time it was last used has changed.
                self.fetch();
            }
            (FromService::Refused { why, wait }, Some(asked)) => self.refused(why, wait, &asked),
            _ => {}
        }
    }

    fn refused(&mut self, why: Refusal, wait: u16, asked: &Asked) {
        let mut words = refusal(why, wait);
        // One was shown, perhaps, and written down.
        let keys = [Purpose::Make, Purpose::NewKey, Purpose::Change, Purpose::StartAgain];
        if why != Refusal::NotKnown && matches!(asked, Asked::SetUp(p) if keys.contains(p)) {
            if why == Refusal::Closed {
                words += " If a new recovery key was shown, it is not used.";
            }
            if self.key_not_known {
                words +=
                    " The recovery key from the try before may be the one that counts: keep it, and the old one too.";
            }
            if why == Refusal::Closed || self.key_not_known {
                self.note_after = words.clone();
            }
        }
        let put_back =
            " It was put back, or it was not. Keep both recovery keys, the one you have now and the one from then.";
        if why == Refusal::NotKnown {
            words += match asked {
                Asked::SetUp(p) if keys.contains(p) => {
                    self.key_not_known = true;
                    " It was changed, or it was not. If a new recovery key was shown, keep it, and the old one too."
                }
                Asked::Back(OldCopy { other_key: true, .. }) => put_back,
                // Where there are some already, it only adds to them.
                Asked::Restore(_) if self.page != Page::List => put_back,
                _ => " It was saved, or it was not: look once your passwords are open.",
            };
            // A backup is made all the same, but for its date in here.
            if !matches!(asked, Asked::BackedUp) {
                self.note_after = words.clone();
            }
        }
        match asked {
            Asked::Sealed => {
                self.making = None;
                self.note = match why {
                    Refusal::Damaged => {
                        "No backup was made: the file on the disk is damaged. Your passwords are open and whole; any \
                         change to one writes the file anew. Then back up again."
                            .into()
                    }
                    _ => format!("No backup was made. {words}"),
                };
            }
            Asked::Import => {
                if let Some(i) = &mut self.import {
                    i.sending = None;
                }
                self.note = if why == Refusal::NotKnown { words } else { format!("Nothing was imported. {words}") };
            }
            Asked::Export => {
                self.discard();
                let words = match why {
                    Refusal::Gone => "Your passwords were changed meanwhile. Export them again.".into(),
                    Refusal::NotSaved => "It could not be written to the disk.".into(),
                    Refusal::Damaged => "The password or note of an entry is damaged.".into(),
                    Refusal::Busy => {
                        "Another question waits for its answer, or the drive of an earlier export does not answer."
                            .into()
                    }
                    _ => words,
                };
                self.note = format!("Nothing was exported. {words}");
            }
            // It is made; only the date here stays the old one.
            Asked::BackedUp => {}
            Asked::Restore(_) => {
                self.sending = None;
                self.note = match why {
                    Refusal::Damaged => "That is not a backup of saved passwords, or it is damaged.".into(),
                    _ => words,
                };
            }
            Asked::Put => {
                if let Some(f) = &mut self.form {
                    f.saving = false;
                    f.error = if why == Refusal::Gone {
                        "This entry was changed or removed meanwhile. Cancel, and edit it as it is now.".into()
                    } else {
                        words
                    };
                }
            }
            // It closed meanwhile, which is said on its own.
            Asked::List | Asked::Older => {}
            // They have moved on since the list was made.
            Asked::Back(_) if why == Refusal::Gone => {
                self.note = "That copy is not there any more.".into();
                self.ask_older();
            }
            _ => self.note = words,
        }
        if why == Refusal::Gone && self.page == Page::List {
            self.fetch();
        }
    }

    /// What is said on the list. The answer and the store's new state come in
    /// either order, and a new state clears what was said before it.
    fn say_open(&mut self, words: String) {
        if self.page == Page::List {
            self.note = words;
        } else {
            self.note_open = words;
        }
    }

    fn ask_older(&mut self) {
        self.send(&ToService::Older, Asked::Older);
    }

    /// Whether there may be a copy to go back to, for the menu.
    pub fn can_go_back(&self) -> bool {
        let there = match self.page {
            Page::List => true,
            Page::Store(_) => self.older.as_ref().is_some_and(|o| !o.is_empty()),
            _ => false,
        };
        there && self.plain() && !self.busy()
    }

    /// Where nothing opens the file, or the person has nothing that does.
    pub fn can_start_over(&self) -> bool {
        matches!(self.page, Page::Store(State::Damaged | State::OtherPassword | State::OtherMachine))
            && self.plain()
            && !self.busy()
    }

    pub fn start_over(&mut self) {
        if self.can_start_over() {
            self.set_up(Purpose::StartAgain);
        }
    }

    pub fn open_back(&mut self) {
        if self.can_go_back() {
            self.note.clear();
            self.shown = None;
            self.back = Some(Back { chosen: 0 });
            self.ask_older();
        }
    }

    pub fn choose_copy(&mut self, i: usize) {
        if let Some(b) = self.back.as_mut() {
            b.chosen = i;
        }
    }

    pub fn leave_back(&mut self) {
        self.back = None;
        self.note.clear();
    }

    pub fn go_back(&mut self) {
        let chosen = self.back.as_ref().and_then(|b| self.older.as_ref()?.get(b.chosen)).copied();
        if let Some(copy) = chosen.filter(|_| !self.asking()) {
            self.note.clear();
            self.send(&ToService::Back(copy.which), Asked::Back(copy));
        }
    }

    pub fn can_back_up(&self) -> bool {
        self.page == Page::List && self.listed && self.plain() && !self.busy()
    }

    /// The person has said where to.
    pub fn back_up(&mut self, to: PathBuf) {
        if self.can_back_up() {
            self.note = "Backing up…".into();
            self.backups += 1;
            self.making = Some((self.backups, to, Vec::new()));
            self.send(&ToService::Sealed(0), Asked::Sealed);
        }
    }

    fn written(&mut self, number: u32, path: &Path, done: Result<(), String>) {
        // Not one from before a lock.
        if self.making.take_if(|(n, ..)| *n == number).is_none() {
            return;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.note = match done {
            Ok(()) => {
                self.send(&ToService::BackedUp, Asked::BackedUp);
                format!(
                    "Backed up as “{name}”. Your recovery key opens it, on any computer; your login password alone does \
                     not."
                )
            }
            Err(why) => why,
        };
    }

    /// Whether a backup could be put in place, or added from.
    pub fn can_restore(&self) -> bool {
        let here = match self.page {
            Page::List => !self.read_only,
            Page::Store(s) => !matches!(s, State::Closed | State::Open),
            _ => false,
        };
        here && self.plain() && !self.busy()
    }

    pub fn can_import(&self) -> bool {
        self.page == Page::List && self.listed && !self.read_only && self.plain() && !self.busy()
    }

    pub fn can_export(&self) -> bool {
        self.page == Page::List && self.listed && !self.list.is_empty() && self.plain() && !self.busy()
    }

    /// The person has said where to.
    pub fn export(&mut self, to: PathBuf) {
        if self.can_export() {
            self.note.clear();
            self.shown = None;
            self.exporting = Some(Exporting { path: to.clone(), file: None, written: false });
            self.effects.push(Effect::MakeFile(to));
        }
    }

    /// The file of an export that came to nothing goes. False: there is none.
    fn discard(&mut self) -> bool {
        let Some(e) = self.exporting.take_if(|e| !e.written) else { return false };
        if let Some(file) = e.file {
            self.effects.push(Effect::Discard(e.path, file));
        }
        true
    }

    /// False: there is nothing to give up, or it is done.
    pub fn cancel_export(&mut self) -> bool {
        let asked = self.asked.values().any(|a| matches!(a, Asked::Export));
        if !self.discard() {
            return false;
        }
        self.asked.retain(|_, a| !matches!(a, Asked::Export));
        if asked {
            self.send(&ToService::Cancel, Asked::Cancel);
        }
        self.note = "Nothing was exported.".into();
        true
    }

    pub fn leave_exported(&mut self) {
        self.exported = None;
        self.note.clear();
    }

    pub fn import_also(&mut self) {
        if let Some(i) = self.import.as_mut().filter(|i| !i.sending()) {
            i.also ^= true;
        }
    }

    pub fn import_all(&mut self) {
        if let Some(i) = &mut self.import {
            i.all = true;
        }
    }

    pub fn import_now(&mut self) {
        let Some(i) = self.import.as_mut().filter(|i| i.done.is_none() && !i.left && !i.sending() && i.count() > 0)
        else {
            return;
        };
        let mut all: Vec<Put> = i.fresh().cloned().collect();
        if i.also {
            all.extend(i.here().map(import::beside));
        }
        i.sending = Some((all, 0));
        self.note.clear();
        self.import_next();
    }

    /// The next of them; or, the last one answered, all are in.
    fn import_next(&mut self) {
        let Some(i) = &mut self.import else { return };
        let Some((all, sent)) = &mut i.sending else { return };
        let of = all.len();
        if *sent == of {
            i.done = Some(of);
            i.sending = None;
            i.no_secrets();
            return self.fetch();
        }
        let m = ToService::Import { n: *sent as u32, of: of as u32, put: std::mem::take(&mut all[*sent]) };
        *sent += 1;
        self.send(&m, Asked::Import);
    }

    /// Nothing is added; but first it is said that the file is still there.
    pub fn leave_import(&mut self) {
        let Some(i) = self.import.as_mut().filter(|i| !i.sending()) else { return };
        self.note.clear();
        if i.done.is_some() || i.left {
            self.import = None;
        } else {
            i.left = true;
            i.no_secrets();
        }
    }

    fn send_part(&mut self) {
        let Some(s) = &mut self.sending else { return };
        let (from, of) = (s.sent, s.file.len());
        let to = (from + window::PART_MOST).min(of);
        s.sent = to;
        let bytes = s.file[from..to].to_vec();
        self.send(&ToService::Restore { from: from as u32, of: of as u32, bytes }, Asked::Restore(to == of));
    }

    pub fn can_make_key(&self) -> bool {
        self.page == Page::List && !self.read_only && self.plain() && !self.busy()
    }

    pub fn new_key(&mut self) {
        if self.can_make_key() {
            self.set_up(Purpose::NewKey);
        }
    }

    fn set_up(&mut self, purpose: Purpose) {
        self.note.clear();
        self.send(&ToService::SetUp(purpose), Asked::SetUp(purpose));
    }

    fn fetch(&mut self) {
        self.coming = Coming::default();
        self.coming.number = self.send(&ToService::List(0), Asked::List);
    }

    /// The groups of the list, less those that hold nothing of what is searched.
    pub fn sorted(&self) -> impl Iterator<Item = (&'static str, Vec<&Entry>)> {
        let wanted = self.search.trim().to_lowercase();
        let has = |e: &&Entry| [&e.name, &e.place, &e.user].iter().any(|t| t.to_lowercase().contains(&wanted));
        let found: Vec<&Entry> = self.list.iter().filter(has).collect();
        [("Websites", 0), ("Computers", 1), ("Other", 2)].into_iter().filter_map(move |(name, group)| {
            let l: Vec<&Entry> = found.iter().copied().filter(|e| group_of(e.kind) == group).collect();
            (!l.is_empty()).then_some((name, l))
        })
    }

    pub fn pick(&mut self, id: Id) {
        if self.chosen != Some(id) {
            self.shown = None;
            self.note.clear();
        }
        self.chosen = Some(id);
    }

    pub fn hide(&mut self) {
        self.shown = None;
        if let Some(f) = &mut self.form {
            // What is being saved stays until the answer: a no brings the form back.
            if f.saving { f.until = f.until.map(|_| Instant::now()) } else { f.hide() }
        }
    }

    pub fn shown_until(&self) -> Option<Instant> {
        self.shown.as_ref().map(|s| s.until).or_else(|| self.form.as_ref().filter(|f| !f.saving)?.until)
    }

    pub fn tick(&mut self, now: Instant) {
        if self.shown_until().is_some_and(|until| now >= until) {
            self.hide();
        }
    }

    pub fn ask_secret(&mut self, purpose: Purpose) {
        let Some(e) = self.entry().filter(|_| !self.asking()) else { return };
        let part = match (purpose, e.has_password, e.has_note) {
            (Purpose::Copy, false, _) | (_, false, false) => return,
            (Purpose::Copy, ..) | (_, true, false) => Part::Password,
            (_, true, true) => Part::Both,
            (_, false, true) => Part::Note,
        };
        let id = e.id;
        self.note.clear();
        self.send(&ToService::Secret { id, part, purpose }, Asked::Secret(id, purpose));
    }

    pub fn remove(&mut self, id: Id) {
        self.note.clear();
        self.send(&ToService::Remove(id), Asked::Remove);
    }

    pub fn add(&mut self) {
        self.shown = None;
        self.note.clear();
        self.form = Some(Form::new());
    }

    pub fn edit(&mut self) {
        let Some(e) = self.entry() else { return };
        let mut f = Form {
            id: Some(e.id),
            changed: e.changed,
            kind: e.kind,
            name: e.name.clone(),
            place: e.place.clone(),
            user: e.user.clone(),
            // One that is not there has nothing to stay as it was.
            password: (!e.has_password).then(String::new),
            note: (!e.has_note).then(|| note("")),
            had: (e.has_password, e.has_note),
            shown: (false, false),
            until: None,
            recipe: Recipe::default(),
            made: false,
            saving: false,
            touched: false,
            error: String::new(),
        };
        // Shown already: it can be put right a letter at a time.
        if let Some(s) = self.shown.take() {
            f.shown = (s.password.is_some(), s.note.is_some());
            f.until = Some(s.until);
            if let Some(p) = &s.password {
                f.password = Some(p.clone());
            }
            if let Some(n) = &s.note {
                f.note = Some(note(n));
            }
        }
        self.note.clear();
        self.form = Some(f);
    }

    pub fn typed(&mut self, t: Typed) {
        if let Some(f) = self.form.as_mut().filter(|f| !f.saving) {
            f.typed(t);
        }
    }

    pub fn save(&mut self) {
        let Some(f) = self.form.as_mut().filter(|f| !f.saving) else { return };
        match f.put() {
            Ok(p) => {
                f.saving = true;
                self.send(&ToService::Put(p), Asked::Put);
            }
            Err(e) => f.error = e,
        }
    }

    /// The one thing a page without a list has to do.
    pub fn go(&mut self) {
        if self.busy() {
            return;
        }
        self.note.clear();
        match self.page {
            Page::Store(State::None) => self.set_up(Purpose::Make),
            Page::Store(State::OtherPassword) => self.set_up(Purpose::Change),
            Page::Store(State::OtherMachine) => self.set_up(Purpose::Recover),
            Page::Store(State::Damaged) => self.open_back(),
            Page::Store(State::Closed | State::Trouble) => {
                self.unlocking = true;
                self.effects.push(Effect::Unlock);
            }
            _ => {}
        }
    }

    /// What is on the clipboard now: a secret, or this window's own not taken.
    pub fn clipboard(&mut self, secret: bool, refused: bool) {
        match self.copied {
            Copied::Sent if refused => {
                self.note = "It was not copied: another window has the keyboard. Copy it again.".into();
                self.copied = Copied::No;
            }
            Copied::Sent if secret => self.copied = Copied::There,
            Copied::There if !secret => {
                self.note.clear();
                self.copied = Copied::No;
            }
            _ => {}
        }
    }
}

/// A copy's time, as the pages say it.
pub fn when(secs: u64) -> String {
    let at = std::time::SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs));
    at.map_or("an unknown time".into(), vergence_widgets::files::when_exactly)
}

/// Websites, computers, the rest.
fn group_of(k: u16) -> u8 {
    match k {
        kind::WEB => 0,
        kind::MACHINE => 1,
        _ => 2,
    }
}

const RECOVERED: &str = "They open with your login password here from now on. Your recovery key stays the same.";
const PUT_BACK: &str = "These are older than the ones that were open last: the file was exchanged for a copy. If you did \
                        not do that, look whether something is missing.";
const ONLY_READ: &str = "They can be read until the next lock. A newer version of Vergence saved them, and only that one \
                         can make them open with your login password here.";

fn added_words(added: u32, here: u32, left: u32) -> String {
    let mut words = match added {
        0 => "Nothing was missing here".to_string(),
        1 => "1 entry was added".into(),
        n => format!("{n} entries were added"),
    };
    if here > 0 {
        words += &format!("; {here} {} here already", if here == 1 { "was" } else { "were" });
    }
    if left > 0 {
        words +=
            &format!(". {left} from a newer version of Vergence {} left out", if left == 1 { "was" } else { "were" });
    }
    words + "."
}

fn refusal(why: Refusal, wait: u16) -> String {
    let words = match why {
        Refusal::Declined => "Not allowed.",
        Refusal::NoAnswer => "Nobody answered.",
        Refusal::Wait => "Not yet.",
        Refusal::Busy => "Another question is waiting for its answer.",
        Refusal::NotHere => "Only someone at this computer can do this.",
        Refusal::NoPassword => {
            "Your login asked for no password, and your passwords need one to be kept with. Log in with it once, then \
             start again."
        }
        Refusal::Closed => "Your passwords closed meanwhile.",
        Refusal::Exists => "There are passwords kept here already.",
        Refusal::NotSaved => "It could not be written to the disk. Nothing was changed.",
        Refusal::Gone => "This entry is not there any more, or was changed meanwhile.",
        Refusal::ReadOnly => "A newer version wrote this file: it can be read here, and not changed.",
        Refusal::TooBig => "There is no room for more in the file.",
        Refusal::TooLong => "This is too long to be shown in the question. Shorten it.",
        Refusal::NotKnown => "The disk did not answer in time.",
        Refusal::Damaged => "That file is damaged. It was left as it is.",
        Refusal::TooNew => "A newer version of Vergence wrote that file. This one cannot open it.",
        Refusal::Trouble => "It did not work. The system's log says why.",
    };
    if wait > 0 { format!("{words} Ask again in {wait} seconds.") } else { words.into() }
}

#[cfg(test)]
mod tests;
