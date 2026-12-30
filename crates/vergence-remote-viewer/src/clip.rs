//! The clipboard shared with the far computer (remote clipboard milestone 1):
//! what is copied there is on the clipboard here while its window has the
//! keyboard, and the other way around. What is on either goes over only when
//! someone pastes it (vergence-remote's clip.rs).
//!
//! This is the window's part: which copy is the newer one, and what the
//! window is to ask of the desktop ([`Act`]). It touches the clipboard here
//! only with the keyboard, as any program (the server sees to that too): a
//! copy made there while the person is elsewhere is not taken.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};

use vergence_remote::clip::{FILES_KIND, Files, Msg, Queue, Traffic, What, Why, copy_mark, kinds_of, new_mark, secret};
use vergence_remote::files::Carry;

use crate::carrying::{Carrying, Listed};

/// For the window to do ([`vergence_ui::Window::offer`], `paste_as`).
#[derive(Debug, PartialEq)]
pub enum Act {
    Offer(Vec<String>),
    Paste(String),
}

/// What the far side asked for: contents, or files, with their ticket.
#[derive(Clone, Copy)]
enum Asked {
    What(What),
    Files(u64),
}

/// The most copies of files at a time, asked for and under way.
const MOST_CARRIED: usize = 4;

pub struct Clip {
    traffic: Traffic,
    /// The host shares its clipboard (an older one never says so).
    ready: bool,
    /// The person wants it shared.
    on: bool,
    /// The window has the keyboard.
    focused: bool,
    /// The mark of the copy on the clipboard here.
    mark: Option<u64>,
    /// The kinds on the clipboard here, if copied here.
    here: Vec<String>,
    /// That is newer than what the far side was told.
    news: bool,
    /// Our last offer to it.
    ours: u32,
    /// The last offer heard from it.
    seen: u32,
    /// Its offer that is on the clipboard here.
    theirs: Option<u32>,
    /// Those put there and not heard of from this desktop yet (which refuses
    /// one if the keyboard went elsewhere meanwhile), and their marks.
    putting: Vec<(u32, u64)>,
    /// Pastes there waiting for this desktop to hand over what was copied.
    asked: Vec<(u32, Asked, String)>,
    /// The host knows of files, and the command for a connection to carry
    /// them on (None: they are not shared).
    files: bool,
    through: Option<Vec<String>>,
    /// Files to be pasted here, until the host has them ready: as what, the
    /// ticket, and where they go.
    fetching: Vec<(u32, u64, OwnedFd)>,
    /// The person stopped files going there: that copy is not given again,
    /// however often it is asked for, until something is copied anew.
    refused: bool,
    /// The copies under way. They go on when the keyboard is elsewhere.
    pub carried: Carrying,
    /// What the last list of files taken said, and the last given.
    listed: Arc<Mutex<[Option<Listed>; 2]>>,
    /// Something to tell the person.
    word: Arc<Mutex<Option<&'static str>>>,
}

const THERE: &str = "What was copied here is too large to paste there";
const HERE: &str = "What was copied there is too large to paste here";

impl Clip {
    pub fn new(on: bool, queue: Queue, send: impl Fn(Msg) + Send + Sync + 'static) -> Clip {
        let listed: Arc<Mutex<[Option<Listed>; 2]>> = Arc::default();
        let last = listed.clone();
        let mut traffic = Traffic::new(queue, send);
        traffic.on_list(move |given, list| {
            last.lock().unwrap_or_else(|e| e.into_inner())[given as usize] = Listed::read(list);
        });
        Clip {
            traffic,
            ready: false,
            on,
            focused: false,
            mark: None,
            here: Vec::new(),
            news: false,
            ours: 0,
            seen: 0,
            theirs: None,
            putting: Vec::new(),
            asked: Vec::new(),
            files: false,
            through: None,
            fetching: Vec::new(),
            refused: false,
            carried: Carrying::default(),
            listed,
            word: Arc::default(),
        }
    }

    /// Copied files are shared too, each copy on a connection by `command`.
    pub fn files_through(&mut self, command: Option<Vec<String>>) {
        self.through = command;
    }

    fn share_word(&self) -> Msg {
        Msg::Share { on: self.on, files: self.on && self.through.is_some() }
    }

    /// The files copied with `ticket` begin to go from `pipe` (`gives`) or to
    /// it. The host is told if they did not all arrive: it may still wait for
    /// a connection that never came.
    fn carry(&mut self, id: u32, ticket: u64, pipe: OwnedFd, gives: bool) {
        let say = self.traffic.speaker();
        let failed = if gives { Msg::End { id, why: Why::Gone } } else { Msg::Stop { id } };
        let Some(command) = self.through.as_ref().filter(|_| self.carried.going() < MOST_CARRIED) else {
            return say(failed);
        };
        let listed = self.listed.lock().unwrap_or_else(|e| e.into_inner())[gives as usize];
        let carry = Carry::start(command, ticket, pipe, gives, move |r| {
            if let Err(why) = r {
                eprintln!("vergence-remote-viewer: files not all copied: {why:?}");
                say(failed);
            }
        });
        self.carried.add(carry, listed);
    }

    /// Stop was pressed on copy `id`'s line.
    pub fn stop_copy(&mut self, id: u64) {
        self.refused |= self.carried.stop(id);
    }

    /// What is under way ends, and files with it.
    fn stop(&mut self) {
        self.traffic.stop();
        self.fetching.clear();
        self.carried.stop_all();
    }

    /// Whether it is shared now, or None where it cannot be.
    pub fn shared(&self) -> Option<bool> {
        self.ready.then_some(self.on)
    }

    pub fn word(&self) -> Option<&'static str> {
        self.word.lock().ok()?.take()
    }

    /// Whether anything of either clipboard may pass now.
    fn live(&self) -> bool {
        self.ready && self.on && self.focused
    }

    /// What was copied here named to the far side, if that is news to it.
    fn tell(&mut self) {
        if self.live() && self.news {
            self.news = false;
            self.ours = self.ours.wrapping_add(1);
            self.listed.lock().unwrap_or_else(|e| e.into_inner())[1] = None;
            let has = |w: What| w.best(&self.here).is_some();
            self.traffic.say(Msg::Offer {
                offer: self.ours,
                text: has(What::Text),
                picture: has(What::Picture),
                files: if self.files { Files::of(&self.here) } else { Files::None },
                // (A desktop from before the marks names none.)
                copy: self.mark.unwrap_or_else(new_mark),
                seen: self.seen,
            });
        }
    }

    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        self.tell();
    }

    /// The clipboard here changed.
    pub fn changed(&mut self, kinds: &[String]) {
        let mark = copy_mark(kinds);
        // A secret stays on this computer: the far side hears that there is nothing.
        let kinds = if secret(kinds) { &[] } else { kinds };
        if mark.is_some() && mark == self.mark {
            return;
        }
        self.mark = mark;
        if let Some(i) = self.putting.iter().position(|p| Some(p.1) == mark) {
            self.theirs = self.putting.drain(..=i).next_back().map(|p| p.0);
            self.here.clear();
            self.news = false;
            return;
        }
        self.theirs = None;
        self.refused = false;
        self.news = !kinds.is_empty() || !self.here.is_empty();
        self.here = kinds.to_vec();
        self.tell();
    }

    /// The far side said something.
    pub fn hear(&mut self, m: Msg) -> Option<Act> {
        match m {
            Msg::Share { on, files } => {
                self.ready = on;
                self.files = files && self.through.is_some();
                if !on {
                    self.stop();
                    return self.let_go();
                }
                if self.on {
                    self.traffic.say(self.share_word());
                    self.tell();
                }
            }
            Msg::Offer { offer, text, picture, files, copy, seen } => {
                self.seen = offer;
                self.listed.lock().unwrap_or_else(|e| e.into_inner())[0] = None;
                // Ours crossed it, and was passed over there: said again if
                // this one does not take its place.
                let again = seen != self.ours && !self.here.is_empty() && self.theirs.is_none();
                if !self.live() {
                    self.news |= again;
                    return None;
                }
                if !text && !picture && files == Files::None {
                    self.news |= again;
                    self.tell();
                    return self.let_go();
                }
                // What is here already, come back round.
                if self.mark == Some(copy) && self.theirs.is_none() {
                    return None;
                }
                if self.mark == Some(copy) {
                    self.theirs = Some(offer);
                    return None;
                }
                if self.putting.len() == 32 {
                    self.putting.remove(0);
                }
                self.putting.push((offer, copy));
                return Some(Act::Offer(kinds_of(text, picture, files, copy)));
            }
            Msg::Ask { id, offer, what } => {
                let current = self.live() && self.theirs.is_none() && offer == self.ours;
                let room = self.asked.len() < 4 && self.traffic.may_give();
                match what.best(&self.here).filter(|_| current && room) {
                    Some(kind) => {
                        self.asked.push((id, Asked::What(what), kind.to_string()));
                        return Some(Act::Paste(kind.to_string()));
                    }
                    None => {
                        self.traffic.say(Msg::End { id, why: Why::Gone });
                    }
                }
            }
            Msg::AskFiles { id, offer, ticket } => {
                let current = self.live() && self.theirs.is_none() && offer == self.ours && self.files && !self.refused;
                let room = self.asked.len() < 4 && self.carried.going() < MOST_CARRIED;
                if current && room && Files::of(&self.here) != Files::None {
                    self.asked.push((id, Asked::Files(ticket), FILES_KIND.into()));
                    return Some(Act::Paste(FILES_KIND.into()));
                }
                self.traffic.say(Msg::End { id, why: Why::Gone });
            }
            Msg::Ready { id } => {
                if let Some(i) = self.fetching.iter().position(|f| f.0 == id) {
                    let (id, ticket, pipe) = self.fetching.remove(i);
                    self.carry(id, ticket, pipe, false);
                }
            }
            m => {
                if let Msg::End { id, .. } = m {
                    self.fetching.retain(|f| f.0 != id);
                }
                if self.traffic.hear(m) == Some(Why::TooLarge)
                    && let Ok(mut w) = self.word.lock()
                {
                    *w = Some(HERE);
                }
            }
        }
        None
    }

    /// What was asked of this desktop for a paste there. `wake`: there may be
    /// something to tell the person.
    pub fn data(&mut self, kind: &str, pipe: Option<OwnedFd>, wake: impl FnOnce() + Send + 'static) {
        let Some(i) = self.asked.iter().position(|a| a.2 == kind) else { return };
        let (id, what, _) = self.asked.remove(i);
        let Some(pipe) = pipe.filter(|_| self.ready && self.on) else {
            self.traffic.say(Msg::End { id, why: Why::Gone });
            return;
        };
        let what = match what {
            Asked::What(what) => what,
            // (Stopped since: those asked for before are not given either.)
            Asked::Files(_) if self.refused => {
                self.traffic.say(Msg::End { id, why: Why::Gone });
                return;
            }
            Asked::Files(ticket) => return self.carry(id, ticket, pipe, true),
        };
        let word = self.word.clone();
        self.traffic.give(id, what, pipe, move |why| {
            if why == Why::TooLarge
                && let Ok(mut w) = word.lock()
            {
                *w = Some(THERE);
                wake();
            }
        });
    }

    /// Someone here pastes what was copied there.
    pub fn wanted(&mut self, kind: &str, pipe: OwnedFd) {
        if let (Some(offer), FILES_KIND) = (self.theirs, kind) {
            if self.files && self.fetching.len() < MOST_CARRIED {
                let (id, ticket) = self.traffic.ask_files(offer);
                self.fetching.push((id, ticket, pipe));
            }
        } else if let (Some(offer), Some(what)) = (self.theirs, What::of(kind)) {
            self.traffic.take(offer, what, pipe);
        }
    }

    /// What was copied there is on the clipboard here no more: it is not
    /// there now, sharing was turned off, or the connection is over.
    pub fn let_go(&mut self) -> Option<Act> {
        let (had, putting) = (self.theirs.take().is_some(), !std::mem::take(&mut self.putting).is_empty());
        (had || putting).then(|| Act::Offer(Vec::new()))
    }

    pub fn share(&mut self, on: bool) -> Option<Act> {
        self.on = on;
        self.traffic.say(self.share_word());
        if on {
            self.refused = false;
            self.news = !self.here.is_empty();
            self.tell();
            return None;
        }
        self.stop();
        self.let_go()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    const TEXT: Msg = Msg::Offer { offer: 7, text: true, picture: false, files: Files::None, copy: 70, seen: 0 };

    fn clip(on: bool) -> (Clip, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Clip::new(on, Queue::default(), move |m| drop(tx.send(m))), rx)
    }

    fn kinds(k: &[&str]) -> Vec<String> {
        k.iter().map(|k| k.to_string()).collect()
    }

    /// Shared, with the keyboard, and what that said taken.
    fn live() -> (Clip, Receiver<Msg>) {
        let (mut c, rx) = clip(true);
        c.focus(true);
        c.hear(Msg::Share { on: true, files: false });
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Msg::Share { on: true, files: false }]);
        (c, rx)
    }

    #[test]
    fn a_copy_here_is_told_once_and_only_from_the_window() {
        let (mut c, rx) = live();
        c.focus(false);
        c.changed(&kinds(&["text/plain", "text/html", "x-vergence-copy/a"]));
        assert!(rx.try_recv().is_err(), "the person is elsewhere");
        c.focus(true);
        assert_eq!(
            rx.try_recv(),
            Ok(Msg::Offer { offer: 1, text: true, picture: false, files: Files::None, copy: 10, seen: 0 })
        );
        c.focus(false);
        c.focus(true);
        c.changed(&kinds(&["text/plain", "text/html", "x-vergence-copy/a"]));
        assert!(rx.try_recv().is_err(), "no news");
        c.changed(&kinds(&["image/png", "x-vergence-copy/b"]));
        assert_eq!(
            rx.try_recv(),
            Ok(Msg::Offer { offer: 2, text: false, picture: true, files: Files::None, copy: 11, seen: 0 })
        );
    }

    #[test]
    fn a_secret_here_is_told_as_nothing() {
        let (mut c, rx) = live();
        c.changed(&kinds(&["text/plain", "x-vergence-copy/a"]));
        assert!(matches!(rx.try_recv(), Ok(Msg::Offer { text: true, .. })));
        c.changed(&kinds(&["text/plain", vergence_remote::clip::SECRET, "x-vergence-copy/b"]));
        assert!(matches!(rx.try_recv(), Ok(Msg::Offer { text: false, picture: false, files: Files::None, .. })));
    }

    #[test]
    fn a_copy_there_is_offered_here_and_not_said_back() {
        let (mut c, rx) = live();
        let Some(Act::Offer(k)) = c.hear(TEXT) else { panic!("not offered") };
        assert!(k.contains(&"text/plain".to_string()));
        c.changed(&k);
        c.focus(false);
        c.focus(true);
        assert!(rx.try_recv().is_err(), "an echo");
        // Another window's offer is not ours, though marked as one of these.
        c.changed(&kinds(&["text/plain", "x-vergence-copy/99"]));
        assert!(matches!(rx.try_recv(), Ok(Msg::Offer { text: true, .. })));
        assert_eq!(c.let_go(), None, "and is not ours to take away");
    }

    #[test]
    fn a_copy_that_comes_back_round_is_not_taken() {
        let (mut c, rx) = live();
        c.changed(&kinds(&["text/plain", "x-vergence-copy/46"]));
        rx.try_recv().unwrap();
        assert_eq!(c.hear(TEXT), None, "the same copy (70 is 0x46)");
        assert_eq!(c.hear(Msg::Ask { id: 1, offer: 1, what: What::Text }), Some(Act::Paste("text/plain".into())));
    }

    #[test]
    fn an_offer_this_desktop_refused_is_not_pasted_from() {
        let (mut c, rx) = live();
        c.changed(&kinds(&["text/plain", "x-vergence-copy/1"]));
        assert!(c.hear(TEXT).is_some());
        // Another program's copy came first; ours may still be taken.
        c.changed(&kinds(&["text/plain", "x-vergence-copy/2"]));
        rx.try_iter().count();
        let (r, w) = std::io::pipe().unwrap();
        c.wanted("text/plain", w.into());
        assert!(rx.try_recv().is_err(), "nothing of theirs is here");
        drop(r);
        c.changed(&kinds(&["text/plain", "x-vergence-copy/46"]));
        assert!(rx.try_recv().is_err(), "taken after all, and no news to them");
        assert_eq!(c.let_go(), Some(Act::Offer(Vec::new())));
    }

    #[test]
    fn two_copies_there_at_once_are_both_theirs() {
        let (mut c, rx) = live();
        assert!(c.hear(TEXT).is_some());
        assert!(
            c.hear(Msg::Offer { offer: 8, text: true, picture: false, files: Files::None, copy: 0x80, seen: 0 })
                .is_some()
        );
        c.changed(&kinds(&["text/plain", "x-vergence-copy/46"]));
        c.changed(&kinds(&["text/plain", "x-vergence-copy/80"]));
        assert!(rx.try_recv().is_err(), "neither is said back");
        c.wanted("text/plain", std::io::pipe().unwrap().1.into());
        assert!(matches!(rx.try_recv(), Ok(Msg::Ask { offer: 8, .. })), "the last is pasted");
    }

    #[test]
    fn a_copy_that_crossed_an_empty_one_is_said_again() {
        let (mut c, rx) = live();
        c.changed(&kinds(&["text/plain", "x-vergence-copy/1"]));
        rx.try_recv().unwrap();
        let empty = |seen| Msg::Offer { offer: 4, text: false, picture: false, files: Files::None, copy: 0, seen };
        assert_eq!(c.hear(empty(1)), None);
        assert!(rx.try_recv().is_err(), "ours was heard before that");
        assert_eq!(c.hear(empty(0)), None);
        assert_eq!(
            rx.try_recv(),
            Ok(Msg::Offer { offer: 2, text: true, picture: false, files: Files::None, copy: 1, seen: 4 })
        );
    }

    #[test]
    fn a_host_that_does_not_share_gets_nothing() {
        let (mut c, rx) = clip(true);
        c.focus(true);
        c.changed(&kinds(&["text/plain"]));
        let ask = |id| Msg::Ask { id, offer: 0, what: What::Text };
        assert_eq!((c.hear(ask(1)), c.hear(TEXT)), (None, None), "it never said so");
        c.hear(Msg::Share { on: true, files: false });
        assert!(c.hear(TEXT).is_some());
        assert_eq!(
            c.hear(Msg::Share { on: false, files: false }),
            Some(Act::Offer(Vec::new())),
            "what was theirs goes"
        );
        rx.try_iter().count();
        assert_eq!((c.hear(Msg::Ask { id: 2, offer: 1, what: What::Text }), c.hear(TEXT)), (None, None));
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Msg::End { id: 2, why: Why::Gone }]);
    }

    #[test]
    fn a_copy_there_while_the_person_is_elsewhere_is_not_taken() {
        let (mut c, rx) = live();
        c.focus(false);
        assert_eq!(c.hear(TEXT), None);
        assert_eq!(c.hear(Msg::Ask { id: 1, offer: 0, what: What::Text }), None);
        assert_eq!(rx.try_recv(), Ok(Msg::End { id: 1, why: Why::Gone }), "nor is ours given");
    }

    #[test]
    fn only_what_is_there_now_is_given() {
        let (mut c, rx) = live();
        c.changed(&kinds(&["text/plain", "UTF8_STRING"]));
        rx.try_recv().unwrap();
        assert_eq!(c.hear(Msg::Ask { id: 1, offer: 1, what: What::Text }), Some(Act::Paste("UTF8_STRING".into())));
        assert_eq!(c.hear(Msg::Ask { id: 2, offer: 1, what: What::Picture }), None);
        assert_eq!(c.hear(Msg::Ask { id: 3, offer: 9, what: What::Text }), None);
        c.data("UTF8_STRING", None, || {});
        let gone: Vec<_> = rx.try_iter().collect();
        assert_eq!(gone, [2, 3, 1].map(|id| Msg::End { id, why: Why::Gone }));
    }

    #[test]
    fn not_shared_nothing_goes_either_way() {
        let (mut c, rx) = clip(false);
        c.focus(true);
        c.hear(Msg::Share { on: true, files: false });
        c.changed(&kinds(&["text/plain"]));
        assert_eq!(c.hear(TEXT), None);
        assert!(rx.try_recv().is_err());
        assert_eq!(c.shared(), Some(false));
        // Turned on: what is here is named; off again: what was theirs goes.
        assert_eq!(c.share(true), None);
        assert_eq!(rx.try_iter().count(), 2);
        assert!(c.hear(TEXT).is_some());
        assert_eq!(c.share(false), Some(Act::Offer(Vec::new())));
        assert_eq!(rx.try_recv(), Ok(Msg::Share { on: false, files: false }));
    }

    const FILES: [&str; 4] = ["text/plain", "x-vergence-files/1", "x-vergence-files/list", "x-vergence-files/cut"];

    #[test]
    fn files_are_named_only_to_a_host_that_knows_of_them() {
        for knows in [false, true] {
            let (mut c, rx) = clip(true);
            c.files_through(Some(vec!["false".into()]));
            c.focus(true);
            c.hear(Msg::Share { on: true, files: knows });
            assert_eq!(rx.try_recv(), Ok(Msg::Share { on: true, files: true }));
            c.changed(&kinds(&FILES));
            let Ok(Msg::Offer { files, .. }) = rx.try_recv() else { panic!("not offered") };
            assert_eq!(files, if knows { Files::Cut } else { Files::None });
            let asked = c.hear(Msg::AskFiles { id: 1, offer: 1, ticket: 5 });
            assert_eq!(asked.is_some(), knows);
            c.focus(false);
            assert_eq!(c.hear(Msg::AskFiles { id: 2, offer: 1, ticket: 6 }), None, "the person is elsewhere");
        }
    }

    #[test]
    fn files_stopped_are_not_given_again_until_something_is_copied() {
        let (mut c, rx) = clip(true);
        c.files_through(Some(vec!["sleep".into(), "20".into()]));
        c.focus(true);
        c.hear(Msg::Share { on: true, files: true });
        let copied = |n: u8| kinds(&[&FILES[..], &[["x-vergence-copy/1", "x-vergence-copy/2"][n as usize]]].concat());
        c.changed(&copied(0));
        let ask = |id, offer| Msg::AskFiles { id, offer, ticket: 5 };
        // One under way, and one this desktop has not handed over yet.
        assert!(c.hear(ask(1, 1)).is_some() && c.hear(ask(2, 1)).is_some());
        let (r, _w) = std::io::pipe().unwrap();
        c.data(FILES_KIND, Some(r.into()), || {});
        assert_eq!(c.carried.going(), 1);
        let crate::carrying::Hit::Stop(id) = c.carried.lines("desk")[0].1[0].0 else { panic!("no Stop") };
        c.stop_copy(id);
        let (r, _w2) = std::io::pipe().unwrap();
        c.data(FILES_KIND, Some(r.into()), || {});
        assert_eq!(c.carried.going(), 0, "nor the one asked for before");
        assert_eq!(c.hear(ask(3, 1)), None);
        // Named to it again, as a crossing offer has it: still that copy.
        c.hear(Msg::Offer { offer: 9, text: false, picture: false, files: Files::None, copy: 0, seen: 77 });
        let last =
            rx.try_iter().filter_map(|m| if let Msg::Offer { offer, .. } = m { Some(offer) } else { None }).last();
        assert_eq!(c.hear(ask(4, last.unwrap())), None);
        c.changed(&copied(1));
        let last =
            rx.try_iter().filter_map(|m| if let Msg::Offer { offer, .. } = m { Some(offer) } else { None }).last();
        assert!(c.hear(ask(5, last.unwrap())).is_some());
    }

    #[test]
    fn files_there_are_fetched_once_they_are_ready() {
        let (mut c, rx) = clip(true);
        // A connection that comes to nothing: the host is told.
        c.files_through(Some(vec!["false".into()]));
        c.focus(true);
        c.hear(Msg::Share { on: true, files: true });
        let offer = Msg::Offer { offer: 7, text: true, picture: false, files: Files::Copied, copy: 70, seen: 0 };
        let Some(Act::Offer(k)) = c.hear(offer) else { panic!("not offered") };
        assert!(k.contains(&FILES_KIND.to_string()));
        c.changed(&k);
        rx.try_iter().count();
        let (mut r, w) = std::io::pipe().unwrap();
        c.wanted(FILES_KIND, w.into());
        let Ok(Msg::AskFiles { id, offer: 7, .. }) = rx.try_recv() else { panic!("not asked for") };
        c.hear(Msg::Ready { id: id + 1 });
        assert!(!c.carried.follow(), "another's");
        c.hear(Msg::Ready { id });
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut r, &mut out).unwrap();
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(Msg::Stop { id }));
        // Not to be had after all: the paste ends with nothing.
        let (mut r, w) = std::io::pipe().unwrap();
        c.wanted(FILES_KIND, w.into());
        let Ok(Msg::AskFiles { id, .. }) = rx.try_recv() else { panic!("not asked for") };
        c.hear(Msg::End { id, why: Why::Gone });
        std::io::Read::read_to_end(&mut r, &mut out).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn an_older_host_is_told_nothing() {
        let (mut c, rx) = clip(true);
        c.focus(true);
        c.changed(&kinds(&["text/plain"]));
        assert_eq!(c.shared(), None);
        assert!(rx.try_recv().is_err());
    }
}
