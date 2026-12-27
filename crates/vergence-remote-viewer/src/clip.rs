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

use vergence_remote::clip::{Msg, Traffic, What, Why, kinds_of};

/// For the window to do ([`vergence_ui::Window::offer`], `paste_as`).
#[derive(Debug, PartialEq)]
pub enum Act {
    Offer(Vec<String>),
    Paste(String),
}

pub struct Clip {
    traffic: Traffic,
    /// The host shares its clipboard (an older one never says so).
    ready: bool,
    /// The person wants it shared.
    on: bool,
    /// The window has the keyboard.
    focused: bool,
    /// A kind of this window's own among those it offers, to know them by.
    mark: String,
    /// The kinds on the clipboard here, if copied here.
    here: Vec<String>,
    /// That is newer than what the far side was told.
    news: bool,
    /// Our last offer to it.
    ours: u32,
    /// Its offer that is on the clipboard here.
    theirs: Option<u32>,
    /// Pastes there waiting for this desktop to hand over what was copied.
    asked: Vec<(u32, What, String)>,
    /// Something to tell the person.
    word: Arc<Mutex<Option<&'static str>>>,
}

const THERE: &str = "What was copied here is too large to paste there";
const HERE: &str = "What was copied there is too large to paste here";

impl Clip {
    pub fn new(on: bool, send: impl Fn(Msg) + Send + Sync + 'static) -> Clip {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Clip {
            traffic: Traffic::new(send),
            ready: false,
            on,
            focused: false,
            mark: format!("x-vergence-remote/{}-{n}", std::process::id()),
            here: Vec::new(),
            news: false,
            ours: 0,
            theirs: None,
            asked: Vec::new(),
            word: Arc::default(),
        }
    }

    /// Whether it is shared now, or None where it cannot be.
    pub fn shared(&self) -> Option<bool> {
        self.ready.then_some(self.on)
    }

    pub fn word(&self) -> Option<&'static str> {
        self.word.lock().ok()?.take()
    }

    /// What was copied here named to the far side, if that is news to it.
    fn tell(&mut self) {
        if self.ready && self.on && self.focused && self.news {
            self.news = false;
            self.ours = self.ours.wrapping_add(1);
            let has = |w: What| w.best(&self.here).is_some();
            self.traffic.say(Msg::Offer { offer: self.ours, text: has(What::Text), picture: has(What::Picture) });
        }
    }

    pub fn focus(&mut self, on: bool) {
        self.focused = on;
        self.tell();
    }

    /// The clipboard here changed.
    pub fn changed(&mut self, kinds: &[String]) {
        if kinds.contains(&self.mark) {
            return;
        }
        self.theirs = None;
        self.here = kinds.to_vec();
        self.news = true;
        self.tell();
    }

    /// The far side said something.
    pub fn hear(&mut self, m: Msg) -> Option<Act> {
        match m {
            Msg::Share { on } => {
                self.ready = on;
                if on && self.on {
                    self.traffic.say(Msg::Share { on: true });
                    self.tell();
                }
            }
            Msg::Offer { offer, text, picture } if self.on && self.focused => {
                if !text && !picture {
                    return self.let_go();
                }
                self.theirs = Some(offer);
                self.here.clear();
                self.news = false;
                return Some(Act::Offer(kinds_of(text, picture).into_iter().chain([self.mark.clone()]).collect()));
            }
            Msg::Offer { .. } => {}
            Msg::Ask { id, offer, what } => {
                let current = self.on && self.focused && self.theirs.is_none() && offer == self.ours;
                match what.best(&self.here).filter(|_| current && self.asked.len() < 8) {
                    Some(kind) => {
                        self.asked.push((id, what, kind.to_string()));
                        return Some(Act::Paste(kind.to_string()));
                    }
                    None => self.traffic.say(Msg::End { id, why: Why::Gone }),
                }
            }
            m => {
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
        let Some(pipe) = pipe.filter(|_| self.on) else {
            return self.traffic.say(Msg::End { id, why: Why::Gone });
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
        if let (Some(offer), Some(what)) = (self.theirs, What::of(kind)) {
            self.traffic.take(offer, what, pipe);
        }
    }

    /// What was copied there is on the clipboard here no more: it is not
    /// there now, sharing was turned off, or the connection is over.
    pub fn let_go(&mut self) -> Option<Act> {
        self.theirs.take().map(|_| Act::Offer(Vec::new()))
    }

    pub fn share(&mut self, on: bool) -> Option<Act> {
        self.on = on;
        self.traffic.say(Msg::Share { on });
        if on {
            self.news = !self.here.is_empty();
            self.tell();
            return None;
        }
        self.traffic.stop();
        self.let_go()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    const TEXT: Msg = Msg::Offer { offer: 7, text: true, picture: false };

    fn clip(on: bool) -> (Clip, Receiver<Msg>) {
        let (tx, rx) = channel();
        (Clip::new(on, move |m| drop(tx.send(m))), rx)
    }

    fn kinds(k: &[&str]) -> Vec<String> {
        k.iter().map(|k| k.to_string()).collect()
    }

    /// Shared, with the keyboard, and what that said taken.
    fn live() -> (Clip, Receiver<Msg>) {
        let (mut c, rx) = clip(true);
        c.focus(true);
        c.hear(Msg::Share { on: true });
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [Msg::Share { on: true }]);
        (c, rx)
    }

    #[test]
    fn a_copy_here_is_told_once_and_only_from_the_window() {
        let (mut c, rx) = live();
        c.focus(false);
        c.changed(&kinds(&["text/plain", "text/html"]));
        assert!(rx.try_recv().is_err(), "the person is elsewhere");
        c.focus(true);
        assert_eq!(rx.try_recv(), Ok(Msg::Offer { offer: 1, text: true, picture: false }));
        c.focus(false);
        c.focus(true);
        assert!(rx.try_recv().is_err(), "no news");
        c.changed(&kinds(&["image/png"]));
        assert_eq!(rx.try_recv(), Ok(Msg::Offer { offer: 2, text: false, picture: true }));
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
        c.changed(&kinds(&["text/plain", "x-vergence-remote/1-9"]));
        assert!(matches!(rx.try_recv(), Ok(Msg::Offer { text: true, .. })));
        assert_eq!(c.let_go(), None, "and is not ours to take away");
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
        c.hear(Msg::Share { on: true });
        c.changed(&kinds(&["text/plain"]));
        assert_eq!(c.hear(TEXT), None);
        assert!(rx.try_recv().is_err());
        assert_eq!(c.shared(), Some(false));
        // Turned on: what is here is named; off again: what was theirs goes.
        assert_eq!(c.share(true), None);
        assert_eq!(rx.try_iter().count(), 2);
        assert!(c.hear(TEXT).is_some());
        assert_eq!(c.share(false), Some(Act::Offer(Vec::new())));
        assert_eq!(rx.try_recv(), Ok(Msg::Share { on: false }));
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
