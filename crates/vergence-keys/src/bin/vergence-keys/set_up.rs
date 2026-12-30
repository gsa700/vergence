//! What is set up in vdm's prompt, over a line of its own between the check's
//! process and this: a store made, one opened with the new login password after
//! that was changed, one from another machine, an older version put back, and
//! another recovery key. The window, and vdm itself, see nothing of it.
//!
//! A new recovery key is made here and typed back before anything is written:
//! until then the store is as it was. The thread only opens and hardens; where
//! a store takes the place of one that may be open meanwhile, it is written
//! here, between two requests.

use crate::clients::{What, refusal};
use crate::{Error, Service, now};
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use vergence_dm::keys::{Channel, Message, Purpose, Refusal, Shown, State, Yes};
use vergence_keys::{Blank, Dir, Fresh, Key, Older, Paper, RecoveryKey, Save, Store, Unlock};

pub struct SetUp {
    pub number: u64,
    purpose: Purpose,
    /// For [Purpose::Back]: to which version.
    older: Option<Older>,
    line: Channel,
    step: Step,
}

enum Step {
    /// The login password is still to come.
    Start,
    /// No answer opened the older version: which of them is the login password
    /// is asked for, to make it this person's.
    Name,
    /// What was asked for: the old password or the recovery key.
    Old(Yes),
    /// Shown, and to be typed back; with the store the old password opened.
    Paper(Yes, RecoveryKey, Option<Box<Store>>),
    /// On the other thread, for the yes that began then.
    Works(u64),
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
    Make(Yes, RecoveryKey),
    Change(Yes, RecoveryKey, Box<Store>),
    /// The older version, with all that was typed.
    Back(Yes, Place, Older),
    /// With the recovery key: the older version, or the store as it is.
    Recover(Yes, Shown, Place, Option<Older>),
    Fill(Yes, RecoveryKey, Blank),
}

/// The store's folder: the open store's, which holds the lock on it, or none is open.
pub struct Place(Option<Dir>);

impl Place {
    fn dir(self, folder: &Path) -> Result<Dir, Error> {
        self.0.map_or_else(|| Dir::open(folder), Ok)
    }
}

pub enum Got {
    Store(Store),
    /// The old password was right: a new recovery key is to be written down.
    Opened(Yes, Box<Store>),
    NotRight(Yes),
    /// None of the answers opened the older version.
    NoAnswer,
    /// To take the store's place, at a save.
    Instead(Store),
    Fresh(Fresh),
}

impl Job {
    pub fn began(&self) -> u64 {
        use Job::*;
        let (Open(y) | Old(y, _) | Make(y, _) | Change(y, ..) | Back(y, ..) | Recover(y, ..) | Fill(y, ..)) = self;
        y.began()
    }

    pub fn work(self, folder: &Path) -> Result<Got, Error> {
        match self {
            Job::Open(yes) => try_open(folder, &yes).map(Got::Store),
            Job::Make(yes, paper) => {
                let store = Store::create(folder, password(&yes)?, &account(&yes)?, &paper, Default::default())?;
                Ok(Got::Store(store))
            }
            Job::Change(yes, paper, mut store) => {
                store.change_keys(password(&yes)?, &account(&yes)?, Paper::New(&paper))?;
                Ok(Got::Store(*store))
            }
            Job::Fill(yes, paper, blank) => blank.fill(password(&yes)?, &account(&yes)?, &paper).map(Got::Fresh),
            Job::Back(yes, place, which) => {
                let dir = place.dir(folder)?;
                match with_each(&yes, |unlock| Store::open_older(&dir, &which, unlock)) {
                    Err(Error::WrongPassword | Error::OtherMachine) => Ok(Got::NoAnswer),
                    opened => opened.map(Got::Instead),
                }
            }
            Job::Recover(yes, typed, place, which) => {
                let Ok(key) = RecoveryKey::parse(typed.0.as_bytes()) else { return Ok(Got::NotRight(yes)) };
                let opened = match which {
                    Some(which) => Store::open_older(&place.dir(folder)?, &which, Unlock::Recovery(&key)),
                    None => Store::open(folder, Unlock::Recovery(&key)),
                };
                let mut store = match opened {
                    Err(Error::WrongRecoveryKey) => return Ok(Got::NotRight(yes)),
                    opened => opened?,
                };
                // One that can only be read is, and stays as it is.
                if !store.read_only() {
                    store.adopt(password(&yes)?, &account(&yes)?, &key, Default::default())?;
                }
                Ok(Got::Instead(store))
            }
            Job::Old(yes, typed) => {
                let (typed, account) = (typed.0.as_bytes(), account(&yes)?);
                let paper = RecoveryKey::parse(typed).ok();
                let unlock = match &paper {
                    Some(key) => Unlock::Recovery(key),
                    None => Unlock::Password { password: typed, account: &account },
                };
                match (Store::open(folder, unlock), &paper) {
                    (Err(Error::WrongPassword | Error::WrongRecoveryKey), _) => Ok(Got::NotRight(yes)),
                    (Ok(mut store), Some(key)) => {
                        store.change_keys(password(&yes)?, &account, Paper::Same(key))?;
                        Ok(Got::Store(store))
                    }
                    (Ok(store), None) => Ok(Got::Opened(yes, Box::new(store))),
                    (Err(e), _) => Err(e),
                }
            }
        }
    }
}

fn account(yes: &Yes) -> Result<Key<32>, Error> {
    Key::from_slice(yes.account())?.ok_or(Error::OtherMachine)
}

/// vdm sends the login password alone, once it knows which answer that was.
fn password(yes: &Yes) -> Result<&[u8], Error> {
    yes.answers().next().ok_or(Error::WrongPassword)
}

fn try_open(folder: &Path, yes: &Yes) -> Result<Store, Error> {
    with_each(yes, |unlock| Store::open(folder, unlock))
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

impl Service {
    /// The person said yes to one of these.
    pub fn begin_set_up(&mut self, number: u64, line: Channel) {
        let (purpose, older) = match self.requests.waiting(number) {
            Some(What::SetUp(purpose)) => (*purpose, None),
            Some(What::Back(older)) => (Purpose::Back, Some(*older)),
            _ => return,
        };
        // Looked at again: the prompt was there for a while.
        match self.may_set_up(purpose) {
            Ok(()) => self.set_up = Some(SetUp { number, purpose, older, line, step: Step::Start }),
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
            let (purpose, older) = (s.purpose, s.older);
            let next = match (std::mem::replace(&mut s.step, Step::Works(0)), m) {
                (Step::Start, Message::Yes(yes)) => match (purpose, older) {
                    (Purpose::Make | Purpose::NewKey, _) => self.show_paper(yes, None),
                    (Purpose::Back, Some(older)) => match self.store.as_ref().map(|s| s.go_back(&older)) {
                        // The open store's own key opens it.
                        Some(Ok(Some(store))) => return self.take_the_place(yes.began(), store),
                        Some(Err(e)) => Err(refusal(&e)),
                        Some(Ok(None)) | None => Ok(self.works(Job::Back(yes, self.place(), older))),
                    },
                    _ => self.set_up_say(&Message::Old).map(|()| Step::Old(yes)),
                },
                (Step::Name, Message::Yes(yes)) => self.set_up_say(&Message::Old).map(|()| Step::Old(yes)),
                (Step::Old(yes), Message::Typed(typed)) => Ok(self.works(match purpose {
                    Purpose::Change => Job::Old(yes, typed),
                    _ => Job::Recover(yes, typed, self.place(), older),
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
                            _ => Ok(self.works(Job::Make(yes, paper))),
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
        Place(self.store.as_ref().map(|s| s.dir().clone()))
    }

    fn works(&mut self, job: Job) -> Step {
        let began = job.began();
        self.start(job);
        Step::Works(began)
    }

    /// Puts this store where the one of now is, which is kept as an older
    /// version. Nothing was written before this.
    fn take_the_place(&mut self, began: u64, mut store: Store) {
        let counter = store.counter();
        let saved = match store.read_only() {
            // It cannot be written; to be read, it is better than none.
            true if self.store.is_none() => Ok(()),
            true => Err(Refusal::ReadOnly),
            false => match store.save(Save::Change) {
                // Written; only the last flush failed.
                Err(e) if store.counter() != counter => {
                    eprintln!("vergence-keys: written, but perhaps not to the disk yet: {e}");
                    Ok(())
                }
                saved => saved.map_err(|e| refusal(&e)),
            },
        };
        match saved {
            Ok(()) => self.set_up_made(began, store),
            Err(why) => self.set_up_step(Err(why)),
        }
    }

    fn set_up_made(&mut self, began: u64, store: Store) {
        self.failed = None;
        if self.rules.yes(began) && self.rules.tried(began, true, now()) {
            self.store = Some(store);
        }
        let _ = self.set_up_say(&Message::Made);
        self.set_up = None;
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
        // Closed meanwhile: what the thread opened is wiped as it is dropped. A
        // store whose recovery key had been typed back stays, closed.
        if !self.set_up.as_ref().is_some_and(|s| matches!(s.step, Step::Works(b) if b == began)) {
            return;
        }
        let next = match result {
            Some(Ok(Got::Store(store))) => return self.set_up_made(began, store),
            Some(Ok(Got::Instead(store))) => return self.take_the_place(began, store),
            Some(Ok(Got::Fresh(fresh))) => match self.store.as_mut().map(|s| s.take(fresh)) {
                Some(Ok(all_gone)) => {
                    if !all_gone {
                        eprintln!("vergence-keys: older versions are left; the next opening removes them");
                    }
                    let _ = self.set_up_say(&Message::Made);
                    self.set_up = None;
                    return;
                }
                Some(Err(e)) => Err(refusal(&e)),
                None => Err(Refusal::Closed),
            },
            Some(Ok(Got::Opened(yes, store))) => self.show_paper(yes, Some(store)),
            Some(Ok(Got::NoAnswer)) => self.set_up_say(&Message::Name).map(|()| Step::Name),
            Some(Ok(Got::NotRight(yes))) => self.set_up_say(&Message::Again).map(|()| Step::Old(yes)),
            Some(Err(e)) => {
                // Only a key that fits shows it. The window has other ways then.
                if matches!(e, Error::Damaged(_)) && self.store.is_none() {
                    self.failed = Some(State::Damaged);
                }
                Err(refusal(&e))
            }
            None => Err(Refusal::Trouble),
        };
        self.set_up_step(next);
    }
}
