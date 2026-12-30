//! What is set up in vdm's prompt, over a line of its own between the check's
//! process and this: a store made, one opened with the new login password after
//! that was changed, one from another machine, an older version put back, a
//! backup restored or added from, and another recovery key. The window, and vdm itself, see nothing of it.
//!
//! A new recovery key is made here and typed back before anything is written:
//! until then the store is as it was. The thread only opens and hardens; where
//! a store takes the place of one that may be open meanwhile, it is written
//! here, between two requests.

use crate::clients::{What, refusal};
use crate::{Error, Service, now};
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use std::sync::Arc;
use vergence_dm::keys::{Channel, Message, Purpose, Refusal, Shown, State, Yes};
use vergence_keys::{Blank, Dir, Fresh, Key, Older, RecoveryKey, Save, Store, Unlock};

pub struct SetUp {
    pub number: u64,
    purpose: Purpose,
    from: Option<Source>,
    line: Channel,
    step: Step,
}

enum Step {
    /// The login password is still to come.
    Start,
    /// No answer opened that file: which of them is the login password
    /// is asked for, to make it this person's.
    Name,
    /// What was asked for: the old password or the recovery key.
    Old(Yes),
    /// Shown, and to be typed back; with the store the old password opened.
    Paper(Yes, RecoveryKey, Option<Box<Store>>),
    /// On the other thread, for the yes that began then.
    Works(u64),
}

/// The file that is to be the store, or to add to it.
#[derive(Clone)]
pub enum Source {
    Older(Older),
    Backup(Arc<Vec<u8>>),
}

impl Source {
    fn open(&self, dir: &Dir, unlock: Unlock) -> Result<Store, Error> {
        match self {
            Source::Older(which) => Store::open_older(dir, which, unlock),
            Source::Backup(file) => Store::open_backup(dir, file, unlock),
        }
    }

    /// With the open store's own key, where that opens it.
    fn open_own(&self, store: &Store) -> Result<Option<Store>, Error> {
        match self {
            Source::Older(which) => store.go_back(which),
            Source::Backup(file) => store.open_own_backup(file),
        }
    }
}

impl SetUp {
    pub fn fd(&self) -> RawFd {
        self.line.as_raw_fd()
    }
}

/// What the thread does. Each has the login password PAM said yes to.
pub enum Job {
    Open(Yes),
    /// With what was typed for the old password or the recovery key.
    Old(Yes, Shown),
    /// True: what is there is put away.
    Make(Yes, RecoveryKey, bool),
    Change(Yes, RecoveryKey, Box<Store>),
    /// That file, with all that was typed.
    Other(Yes, Place, Source),
    /// With the recovery key: that file, or the store as it is. True: made this
    /// person's here.
    Recover(Yes, Shown, Place, Option<Source>, bool),
    Fill(Yes, RecoveryKey, Blank),
}

/// The store's folder: the open store's, which holds the lock on it, or none is open.
pub struct Place(Option<Dir>);

impl Place {
    fn dir(self, folder: &Path) -> Result<Dir, Error> {
        self.0.map_or_else(|| patient(|| Dir::open(folder)), Ok)
    }
}

pub enum Got {
    Store(Store),
    /// The old password was right: a new recovery key is to be written down.
    Opened(Yes, Box<Store>),
    NotRight(Yes),
    /// None of the answers opened that file.
    NoAnswer(Yes),
    /// To take the store's place at a save, or to add from.
    Other(Store),
    Fresh(Fresh),
    /// The new keys of this store, and nothing written yet.
    Changed(Box<Store>, Fresh),
    /// A store's first keys, for that folder.
    New(Dir, Fresh),
}

impl Job {
    pub fn began(&self) -> u64 {
        use Job::*;
        let (Open(y) | Old(y, _) | Make(y, ..) | Change(y, ..) | Other(y, ..) | Recover(y, ..) | Fill(y, ..)) = self;
        y.began()
    }

    pub fn work(self, folder: &Path) -> Result<Got, Error> {
        match self {
            Job::Open(yes) => try_open(folder, &yes).map(Got::Store),
            Job::Make(yes, paper, again) => {
                let (dir, blank) = patient(|| Store::begin(folder, Default::default(), again))?;
                Ok(Got::New(dir, blank.fill(password(&yes)?, &account(&yes)?, &paper)?))
            }
            Job::Change(yes, paper, store) => {
                let fresh = store.blank().fill(password(&yes)?, &account(&yes)?, &paper)?;
                Ok(Got::Changed(store, fresh))
            }
            Job::Fill(yes, paper, blank) => blank.fill(password(&yes)?, &account(&yes)?, &paper).map(Got::Fresh),
            Job::Other(yes, place, source) => {
                let dir = place.dir(folder)?;
                match with_each(&yes, |unlock| source.open(&dir, unlock)) {
                    Err(Error::WrongPassword | Error::OtherMachine) => Ok(Got::NoAnswer(yes)),
                    opened => opened.map(Got::Other),
                }
            }
            Job::Recover(yes, typed, place, source, adopt) => {
                let Ok(key) = RecoveryKey::parse(typed.0.as_bytes()) else { return Ok(Got::NotRight(yes)) };
                let opened = match source {
                    Some(source) => source.open(&place.dir(folder)?, Unlock::Recovery(&key)),
                    None => open_when_free(folder, Unlock::Recovery(&key)),
                };
                let mut store = match opened {
                    Err(Error::WrongRecoveryKey) => return Ok(Got::NotRight(yes)),
                    opened => opened?,
                };
                // One that can only be read is, and stays as it is.
                if adopt && !store.read_only() {
                    store.adopt(password(&yes)?, &account(&yes)?, &key, Default::default())?;
                }
                Ok(Got::Other(store))
            }
            Job::Old(yes, typed) => {
                let (typed, account) = (typed.0.as_bytes(), account(&yes)?);
                let paper = RecoveryKey::parse(typed).ok();
                let unlock = match &paper {
                    Some(key) => Unlock::Recovery(key),
                    None => Unlock::Password { password: typed, account: &account },
                };
                match (open_when_free(folder, unlock), &paper) {
                    (Err(Error::WrongPassword | Error::WrongRecoveryKey), _) => Ok(Got::NotRight(yes)),
                    // It opened with it, so it is this store's.
                    (Ok(store), Some(key)) => {
                        let fresh = store.blank().fill(password(&yes)?, &account, key)?;
                        Ok(Got::Changed(Box::new(store), fresh))
                    }
                    (Ok(store), None) => Ok(Got::Opened(yes, Box::new(store))),
                    (Err(e), _) => Err(e),
                }
            }
        }
    }
}

/// The last store of ours may still be written to a disk that is slow to answer.
fn patient<T>(open: impl Fn() -> Result<T, Error>) -> Result<T, Error> {
    let until = now() + 10_000_000_000;
    loop {
        match open() {
            Err(Error::Busy) if now() < until => std::thread::sleep(std::time::Duration::from_millis(20)),
            r => return r,
        }
    }
}

fn open_when_free(folder: &Path, unlock: Unlock) -> Result<Store, Error> {
    let dir = patient(|| Dir::open(folder))?;
    Store::open_in(dir, unlock)
}

fn account(yes: &Yes) -> Result<Key<32>, Error> {
    Key::from_slice(yes.account())?.ok_or(Error::OtherMachine)
}

/// vdm sends the login password alone, once it knows which answer that was.
fn password(yes: &Yes) -> Result<&[u8], Error> {
    yes.answers().next().ok_or(Error::WrongPassword)
}

fn try_open(folder: &Path, yes: &Yes) -> Result<Store, Error> {
    with_each(yes, |unlock| open_when_free(folder, unlock))
}

/// Each hidden answer in turn: which one was the password is not known.
fn with_each(yes: &Yes, open: impl Fn(Unlock) -> Result<Store, Error>) -> Result<Store, Error> {
    let account = account(yes)?;
    let mut result = Err(Error::WrongPassword);
    for password in yes.answers() {
        result = open(Unlock::Password { password, account: &account });
        if !matches!(result, Err(Error::WrongPassword)) {
            break;
        }
    }
    result
}

fn said_left(all_gone: bool) {
    if !all_gone {
        eprintln!("vergence-keys: older versions are left; the next opening removes them");
    }
}

impl Service {
    /// The person said yes to one of these.
    pub fn begin_set_up(&mut self, number: u64, line: Channel) {
        self.added = None;
        let (purpose, from) = match self.requests.waiting(number) {
            Some(What::SetUp(purpose)) => (*purpose, None),
            Some(What::From(purpose, source)) => (*purpose, Some(source.clone())),
            _ => return,
        };
        // Looked at again: the prompt was there for a while.
        match self.may_set_up(purpose) {
            Ok(()) => self.set_up = Some(SetUp { number, purpose, from, line, step: Step::Start }),
            Err(why) => {
                self.refused = Some((number, why));
                let _ = line.send(&Message::Failed(why));
            }
        }
    }

    pub fn set_up_said(&mut self) {
        while let Some(s) = &mut self.set_up {
            let m = match s.line.receive() {
                Ok(Some(m)) => m,
                Ok(None) => return,
                Err(_) => {
                    self.set_up = None;
                    return;
                }
            };
            let (purpose, from) = (s.purpose, s.from.clone());
            let next = match (std::mem::replace(&mut s.step, Step::Works(0)), m) {
                (Step::Start, Message::Yes(yes)) => match (purpose, from) {
                    (Purpose::Make | Purpose::StartAgain | Purpose::NewKey, _) => self.show_paper(yes, None),
                    (_, Some(source)) => match self.store.as_ref().map(|s| source.open_own(s)) {
                        Some(Ok(Some(store))) => return self.other_opened(purpose, yes.began(), store),
                        Some(Err(e)) => Err(refusal(&e)),
                        Some(Ok(None)) | None => Ok(self.works(Job::Other(yes, self.place(), source))),
                    },
                    _ => self.set_up_say(&Message::Old).map(|()| Step::Old(yes)),
                },
                (Step::Name, Message::Yes(yes)) => self.set_up_say(&Message::Old).map(|()| Step::Old(yes)),
                (Step::Old(yes), Message::Typed(typed)) => Ok(self.works(match purpose {
                    Purpose::Change => Job::Old(yes, typed),
                    _ => Job::Recover(yes, typed, self.place(), from, purpose != Purpose::AddMissing),
                })),
                (Step::Paper(yes, paper, store), Message::Typed(typed)) => {
                    if RecoveryKey::parse(typed.0.as_bytes()).is_ok_and(|k| k.same(&paper)) {
                        match (store, &self.store, purpose) {
                            (Some(store), ..) => Ok(self.works(Job::Change(yes, paper, store))),
                            (None, Some(open), Purpose::NewKey) => {
                                let blank = open.blank();
                                Ok(self.works(Job::Fill(yes, paper, blank)))
                            }
                            (None, None, Purpose::NewKey) => Err(Refusal::Closed),
                            _ => Ok(self.works(Job::Make(yes, paper, purpose == Purpose::StartAgain))),
                        }
                    } else {
                        self.set_up_say(&Message::Again).map(|()| Step::Paper(yes, paper, store))
                    }
                }
                // The person gave up, or typed no password there is.
                (_, Message::Failed(why)) => Err(why),
                _ => Err(Refusal::Trouble),
            };
            self.set_up_step(next);
        }
    }

    fn place(&self) -> Place {
        // For the other thread, which does its own waiting.
        let dir = self.store.as_ref().map(|s| s.dir().clone());
        Place(dir.map(|mut d| {
            d.set_waits(None);
            d
        }))
    }

    fn works(&mut self, job: Job) -> Step {
        let began = job.began();
        // Before it starts: one that cannot is ended by this.
        if let Some(s) = &mut self.set_up {
            s.step = Step::Works(began);
        }
        self.start(job);
        Step::Works(began)
    }

    fn other_opened(&mut self, purpose: Purpose, began: u64, store: Store) {
        if purpose != Purpose::AddMissing {
            return self.take_the_place(began, store);
        }
        let added = match &mut self.store {
            Some(open) => open.add_and_save(&store).map_err(|e| refusal(&e)),
            None => Err(Refusal::Closed),
        };
        match added {
            Ok(added) => {
                self.added = Some(added);
                self.set_up_done();
            }
            Err(why) => self.set_up_step(Err(why)),
        }
    }

    /// Puts this store where the one of now is, which is kept as an older
    /// version. Nothing was written before this.
    fn take_the_place(&mut self, began: u64, mut store: Store) {
        store.set_waits(self.waits.clone());
        // What is open and only read is a newer version's; what did not open
        // with its own key is damaged.
        if self.store.as_ref().is_some_and(Store::read_only) {
            store.replaces_newer();
        } else if self.store.is_none() && self.failed == Some(State::Damaged) {
            store.replaces_damaged();
        }
        let in_place = self.set_up.as_ref().is_some_and(|s| s.purpose == Purpose::Recover);
        let older = in_place && self.is_older(&store);
        // What is open is what is kept, whatever became of its file.
        match self.store.as_mut().map_or(Ok(false), Store::keep_whole) {
            Ok(true) => store.replaces_whole(),
            Ok(false) => {}
            Err(e) => return self.set_up_step(Err(refusal(&e))),
        }
        let saved = match store.read_only() {
            // It is the file that is there: to be read, that is better than none.
            true if in_place && self.store.is_none() => Ok(()),
            // Nothing could be written, and at the next lock it would be gone.
            true => Err(Refusal::TooNew),
            false => store.with(Save::Change, |_| Ok(())).map_err(|e| refusal(&e)),
        };
        match saved {
            Ok(()) => self.set_up_made(began, store, older),
            Err(why) => self.set_up_step(Err(why)),
        }
    }

    fn set_up_made(&mut self, began: u64, mut store: Store, older: bool) {
        store.set_waits(self.waits.clone());
        self.failed = None;
        if self.rules.yes(began) && self.rules.tried(began, true, now()) {
            self.store = Some(store);
            self.older = older;
        }
        self.set_up_done();
    }

    /// It is done, whatever comes before vdm's word that it may be.
    fn set_up_done(&mut self) {
        let _ = self.set_up_say(&Message::Made);
        self.done = self.set_up.take().map(|s| s.number);
    }

    fn set_up_say(&self, m: &Message) -> Result<(), Refusal> {
        let line = &self.set_up.as_ref().ok_or(Refusal::Trouble)?.line;
        line.send(m).map_err(|_| Refusal::Trouble)
    }

    /// The next step, or the end of it and why.
    fn set_up_step(&mut self, next: Result<Step, Refusal>) {
        let Some(s) = &mut self.set_up else { return };
        match next {
            // A job that could not start has ended it already.
            Ok(step) => s.step = step,
            Err(why) => {
                self.refused = Some((s.number, why));
                let _ = s.line.send(&Message::Failed(why));
                self.set_up = None;
            }
        }
    }

    fn show_paper(&self, yes: Yes, store: Option<Box<Store>>) -> Result<Step, Refusal> {
        let paper = RecoveryKey::random().map_err(|e| refusal(&e))?;
        let text = paper.to_text().map_err(|e| refusal(&e))?;
        self.set_up_say(&Message::Paper(Shown::new(&text).ok_or(Refusal::Trouble)?))?;
        Ok(Step::Paper(yes, paper, store))
    }

    pub fn set_up_tried(&mut self, began: u64, result: Option<Result<Got, Error>>) {
        // Closed meanwhile: what the thread opened is wiped as it is dropped, and
        // nothing was written.
        if !self.set_up.as_ref().is_some_and(|s| matches!(s.step, Step::Works(b) if b == began)) {
            return;
        }
        let purpose = self.set_up.as_ref().map_or(Purpose::Make, |s| s.purpose);
        let next = match result {
            Some(Ok(Got::Store(store))) => return self.set_up_made(began, store, false),
            Some(Ok(Got::Other(store))) => return self.other_opened(purpose, began, store),
            Some(Ok(Got::New(mut dir, fresh))) => {
                dir.set_waits(Some(self.waits.clone()));
                match Store::first(dir, fresh) {
                    Ok(store) => return self.set_up_made(began, store, false),
                    Err(e) => Err(refusal(&e)),
                }
            }
            Some(Ok(Got::Changed(mut store, fresh))) => {
                store.set_waits(self.waits.clone());
                // As it was found: a save counts on.
                let older = self.is_older(&store);
                match store.take(fresh) {
                    Ok(all_gone) => {
                        said_left(all_gone);
                        return self.set_up_made(began, *store, older);
                    }
                    Err(e) => Err(refusal(&e)),
                }
            }
            Some(Ok(Got::Fresh(fresh))) => match self.store.as_mut().map(|s| s.take(fresh)) {
                Some(Ok(all_gone)) => {
                    said_left(all_gone);
                    return self.set_up_done();
                }
                Some(Err(e)) => Err(refusal(&e)),
                None => Err(Refusal::Closed),
            },
            Some(Ok(Got::Opened(yes, store))) => self.show_paper(yes, Some(store)),
            // The login password is for making it this person's here.
            Some(Ok(Got::NoAnswer(yes))) if purpose == Purpose::AddMissing => {
                self.set_up_say(&Message::Old).map(|()| Step::Old(yes))
            }
            Some(Ok(Got::NoAnswer(_))) => self.set_up_say(&Message::Name).map(|()| Step::Name),
            Some(Ok(Got::NotRight(yes))) => self.set_up_say(&Message::Again).map(|()| Step::Old(yes)),
            Some(Err(e)) => {
                // Only a key that fits shows it. The window has other ways then.
                let own = matches!(purpose, Purpose::Change | Purpose::Recover);
                if own && matches!(e, Error::Damaged(_)) {
                    self.failed = Some(State::Damaged);
                }
                Err(refusal(&e))
            }
            None => Err(Refusal::Trouble),
        };
        self.set_up_step(next);
    }
}
