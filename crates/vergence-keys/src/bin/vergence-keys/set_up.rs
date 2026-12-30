//! A store made, and one opened with the new login password after that was
//! changed: both in vdm's prompt, over a line of their own between the check's
//! process and this. The window, and vdm itself, see nothing of it.
//!
//! The recovery key is made here and typed back before anything is written:
//! until then there is no store.

use crate::clients::{What, refusal};
use crate::{Error, Service, now};
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use vergence_dm::keys::{Channel, Message, Purpose, Refusal, Shown, Yes};
use vergence_keys::{Key, Paper, RecoveryKey, Store, Unlock};

pub struct SetUp {
    pub number: u64,
    purpose: Purpose,
    line: Channel,
    step: Step,
}

enum Step {
    /// The login password is still to come.
    Start,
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
}

pub enum Got {
    Store(Store),
    /// The old password was right: a new recovery key is to be written down.
    Opened(Yes, Box<Store>),
    NotRight(Yes),
}

impl Job {
    pub fn began(&self) -> u64 {
        let (Job::Open(y) | Job::Old(y, _) | Job::Make(y, _) | Job::Change(y, ..)) = self;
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

/// Each hidden answer in turn: which one was the password is not known.
fn try_open(folder: &Path, yes: &Yes) -> Result<Store, Error> {
    let account = account(yes)?;
    let mut result = Err(Error::WrongPassword);
    for password in yes.answers() {
        result = Store::open(folder, Unlock::Password { password, account: &account });
        if !matches!(result, Err(Error::WrongPassword)) {
            break;
        }
    }
    result
}

impl Service {
    /// The person said yes to making the store, or to the new password.
    pub fn begin_set_up(&mut self, number: u64, line: Channel) {
        let Some(What::SetUp(purpose)) = self.requests.waiting(number) else { return };
        let purpose = *purpose;
        // Looked at again: the prompt was there for a while.
        match self.may_set_up(purpose) {
            Ok(()) => self.set_up = Some(SetUp { number, purpose, line, step: Step::Start }),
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
            let next = match (std::mem::replace(&mut s.step, Step::Works(0)), m) {
                (Step::Start, Message::Yes(yes)) => {
                    if s.purpose == Purpose::Make {
                        self.show_paper(yes, None)
                    } else {
                        self.set_up_say(&Message::Old).map(|()| Step::Old(yes))
                    }
                }
                (Step::Old(yes), Message::Typed(typed)) => {
                    let began = yes.began();
                    self.start(Job::Old(yes, typed));
                    Ok(Step::Works(began))
                }
                (Step::Paper(yes, paper, store), Message::Typed(typed)) => {
                    if RecoveryKey::parse(typed.0.as_bytes()).is_ok_and(|k| k.same(&paper)) {
                        let began = yes.began();
                        self.start(match store {
                            Some(store) => Job::Change(yes, paper, store),
                            None => Job::Make(yes, paper),
                        });
                        Ok(Step::Works(began))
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
            Some(Ok(Got::Store(store))) => {
                self.failed = None;
                if self.rules.yes(began) && self.rules.tried(began, true, now()) {
                    self.store = Some(store);
                }
                let _ = self.set_up_say(&Message::Made);
                self.set_up = None;
                return;
            }
            Some(Ok(Got::Opened(yes, store))) => self.show_paper(yes, Some(store)),
            Some(Ok(Got::NotRight(yes))) => self.set_up_say(&Message::Again).map(|()| Step::Old(yes)),
            Some(Err(e)) => Err(refusal(&e)),
            None => Err(Refusal::Trouble),
        };
        self.set_up_step(next);
    }
}
