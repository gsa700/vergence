//! When the open store may be used. No sockets, no clocks and no secrets here:
//! what happened comes in, what to do comes out, so every order of events can
//! be tried in a test.
//!
//! Two things must hold: the store's key is in memory, and at least one desk is
//! there with every desk unlocked. Whatever closes the store also draws a
//! line: a password check that began before it opens nothing after it.

/// Nanoseconds on the clock that runs through sleep.
pub type Time = u64;

const SECOND: u64 = 1_000_000_000;
/// How long an open store waits for a desk to be unlocked. After an unlock the
/// server says so at once.
pub const WAIT_UNLOCK: u64 = 30 * SECOND;
/// At login the server is still to start.
pub const WAIT_LOGIN: u64 = 120 * SECOND;

/// One desk: a display server vdm has registered.
struct Desk {
    process: u32,
    /// vdm has named it. A connection may come first; it counts from then on.
    named: bool,
    /// None until it speaks, which counts as locked.
    unlocked: Option<bool>,
}

#[derive(Default)]
pub struct Rules {
    desks: Vec<Desk>,
    /// A check that began at or before this opens nothing.
    line: Time,
    /// The newest yes, being tried.
    trying: Option<Time>,
    /// The store is open, and until when it waits for an unlocked desk.
    open: Option<Time>,
    /// A desk has been there since the start.
    had_desk: bool,
}

impl Rules {
    /// The store may be used now.
    pub fn usable(&self) -> bool {
        self.open.is_some() && self.desk_unlocked()
    }

    pub fn open(&self) -> bool {
        self.open.is_some()
    }

    /// Every desk there is, and there is one, is unlocked.
    pub fn desk_unlocked(&self) -> bool {
        let mut named = self.desks.iter().filter(|d| d.named).peekable();
        named.peek().is_some() && named.all(|d| d.unlocked == Some(true))
    }

    /// PAM said yes to a check that began then. Whether to try what was typed.
    pub fn yes(&mut self, began: Time) -> bool {
        if began <= self.line || self.trying.is_some_and(|t| began < t) {
            return false;
        }
        self.trying = Some(began);
        true
    }

    /// Trying the yes from then ended. True: the key is to be kept; false: wiped.
    pub fn tried(&mut self, began: Time, opened: bool, now: Time) -> bool {
        // Closed meanwhile, or a newer one is being tried.
        if self.trying != Some(began) {
            return false;
        }
        self.trying = None;
        if opened {
            self.open = Some(now + if self.had_desk { WAIT_UNLOCK } else { WAIT_LOGIN });
        }
        opened
    }

    /// Closes: whoever calls this wipes the key.
    pub fn close(&mut self, now: Time) {
        self.line = self.line.max(now);
        self.open = None;
        self.trying = None;
    }

    /// vdm registered a server.
    pub fn desk_named(&mut self, process: u32) {
        self.had_desk = true;
        self.desk(process).named = true;
    }

    /// A server spoke. True: close now.
    #[must_use]
    pub fn desk_said(&mut self, process: u32, unlocked: bool) -> bool {
        let d = self.desk(process);
        d.unlocked = Some(unlocked);
        d.named && !unlocked
    }

    /// vdm let a server go. What it said is kept while it is connected: it may
    /// register again, and says nothing twice. True: close now.
    #[must_use]
    pub fn desk_gone(&mut self, process: u32) -> bool {
        let Some(d) = self.desks.iter_mut().find(|d| d.process == process) else { return false };
        let named = std::mem::take(&mut d.named);
        self.desks.retain(|d| d.named || d.unlocked.is_some());
        named
    }

    /// The connection alone ended; vdm still has the server registered, so it
    /// counts as one that has not spoken. True: close now.
    #[must_use]
    pub fn desk_silent(&mut self, process: u32) -> bool {
        self.desks.retain(|d| d.process != process || d.named);
        let Some(d) = self.desks.iter_mut().find(|d| d.process == process) else { return false };
        d.unlocked.take().is_some()
    }

    /// Time passed. True: close now, since nobody unlocked a desk.
    #[must_use]
    pub fn late(&mut self, now: Time) -> bool {
        self.open.is_some_and(|until| now >= until) && !self.desk_unlocked()
    }

    /// When [Rules::late] is worth asking next.
    pub fn next(&self) -> Option<Time> {
        self.open.filter(|_| !self.desk_unlocked())
    }

    fn desk(&mut self, process: u32) -> &mut Desk {
        let i = self.desks.iter().position(|d| d.process == process).unwrap_or_else(|| {
            self.desks.push(Desk { process, named: false, unlocked: None });
            self.desks.len() - 1
        });
        &mut self.desks[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Event {
        Begin,
        Yes,
        Tried,
        Named(u32),
        Unlocked(u32),
        Locked(u32),
        Silent(u32),
        Gone(u32),
        Close,
        Wait,
    }

    const EVENTS: [Event; 15] = [
        Event::Begin,
        Event::Yes,
        Event::Tried,
        Event::Named(1),
        Event::Unlocked(1),
        Event::Locked(1),
        Event::Silent(1),
        Event::Gone(1),
        Event::Named(2),
        Event::Unlocked(2),
        Event::Locked(2),
        Event::Silent(2),
        Event::Gone(2),
        Event::Close,
        Event::Wait,
    ];

    /// What is true of the world, kept in the plainest way: the rules must
    /// never allow what this forbids.
    #[derive(Default)]
    struct World {
        now: Time,
        /// The check going on, one said yes to and being tried, one that opened.
        began: Option<Time>,
        trying: Option<Time>,
        opened: Option<Time>,
        closed_at: Time,
        named: [bool; 3],
        unlocked: [bool; 3],
    }

    fn play(rules: &mut Rules, w: &mut World, e: Event) {
        w.now += 1;
        let mut close = false;
        match e {
            Event::Begin => w.began = Some(w.now),
            Event::Yes => {
                if let Some(t) = w.began.take()
                    && rules.yes(t)
                {
                    w.trying = Some(t);
                }
            }
            Event::Tried => {
                if let Some(t) = w.trying.take()
                    && rules.tried(t, true, w.now)
                {
                    w.opened = Some(t);
                }
            }
            Event::Named(p) => {
                w.named[p as usize] = true;
                rules.desk_named(p);
            }
            Event::Unlocked(p) => {
                w.unlocked[p as usize] = true;
                close = rules.desk_said(p, true);
            }
            Event::Locked(p) => {
                w.unlocked[p as usize] = false;
                close = rules.desk_said(p, false);
                assert!(close || !w.named[p as usize], "a named desk's lock closes");
            }
            Event::Silent(p) => {
                let was = std::mem::take(&mut w.unlocked[p as usize]);
                close = rules.desk_silent(p);
                assert!(close || !was || !w.named[p as usize], "a desk that stops speaking closes");
            }
            Event::Gone(p) => {
                let named = std::mem::take(&mut w.named[p as usize]);
                close = rules.desk_gone(p);
                assert_eq!(close, named, "a desk that vdm lets go closes");
            }
            Event::Close => close = true,
            Event::Wait => {
                w.now += WAIT_LOGIN;
                close = rules.late(w.now);
            }
        }
        if close {
            rules.close(w.now);
            (w.closed_at, w.opened) = (w.now, None);
        }
    }

    fn check(rules: &Rules, w: &World, path: &[Event]) {
        if rules.usable() {
            let named = (1..3).filter(|i| w.named[*i]).count();
            assert!(named > 0, "no desk: {path:?}");
            assert!((1..3).all(|i| !w.named[i] || w.unlocked[i]), "a locked or silent desk: {path:?}");
            assert!(w.opened.is_some_and(|t| t > w.closed_at), "a check from before the last closing: {path:?}");
        }
        assert_eq!(rules.open(), w.opened.is_some(), "{path:?}");
    }

    /// Every order of up to five events after a login that worked, and of six
    /// from nothing.
    #[test]
    fn no_order_of_events_opens_it_wrongly() {
        fn all(path: &mut Vec<Event>, start: usize, depth: usize, usable: &mut usize) {
            let (mut rules, mut w) = (Rules::default(), World::default());
            for e in &path[..] {
                play(&mut rules, &mut w, *e);
            }
            check(&rules, &w, path);
            *usable += usize::from(rules.usable());
            if path.len() - start < depth {
                for e in EVENTS {
                    path.push(e);
                    all(path, start, depth, usable);
                    path.pop();
                }
            }
        }
        let login = [Event::Begin, Event::Yes, Event::Tried, Event::Named(1), Event::Unlocked(1)];
        let mut usable = 0;
        all(&mut login.to_vec(), login.len(), 5, &mut usable);
        assert!(usable > 1000, "{usable}: the test reaches the open store");
        all(&mut Vec::new(), 0, 6, &mut usable);
    }

    /// The ordinary day.
    #[test]
    fn login_lock_unlock() {
        let mut r = Rules::default();
        assert!(r.yes(10) && r.tried(10, true, 20) && !r.usable());
        r.desk_named(1);
        assert!(!r.usable(), "it has not spoken");
        assert!(!r.desk_said(1, true) && r.usable());
        assert!(r.desk_said(1, false));
        r.close(30);
        assert!(!r.usable());
        assert!(r.yes(40) && r.tried(40, true, 50) && !r.usable(), "the desk is still locked");
        assert_eq!(r.next(), Some(50 + WAIT_UNLOCK));
        assert!(!r.desk_said(1, true) && r.usable() && r.next().is_none() && !r.late(u64::MAX));
    }

    #[test]
    fn a_wrong_password_then_a_right_one() {
        let mut r = Rules::default();
        assert!(r.yes(10) && !r.tried(10, false, 11) && !r.open());
        assert!(r.yes(12) && r.tried(12, true, 13) && r.open());
    }

    #[test]
    fn a_desk_registered_again_need_not_repeat_itself() {
        let mut r = Rules::default();
        r.desk_named(1);
        assert!(!r.desk_said(1, true) && r.desk_gone(1));
        r.close(5);
        r.desk_named(1);
        assert!(r.yes(10) && r.tried(10, true, 20) && r.usable());
    }

    #[test]
    fn a_connection_before_vdm_names_it_counts_after() {
        let mut r = Rules::default();
        assert!(!r.desk_said(1, true));
        assert!(r.yes(10) && r.tried(10, true, 20) && !r.usable());
        r.desk_named(1);
        assert!(r.usable());
    }
}
