//! The clipboard shared with remote viewers (remote clipboard milestone 1;
//! the messages and the pastes themselves are vergence-remote's clip.rs).
//!
//! What a viewer's person copied is held here for its connection
//! (`ClipOwner::Remote`), as a native client's copy is held for that client,
//! and asked for over the connection when a program pastes. What is copied
//! here is named to every viewer that shares, and given to it when asked for.
//! Behind a lock nothing is given: a viewer sees no more of the session then
//! than its password field. The primary selection stays on its own computer.
//!
//! Copied files go on a connection of their own (vergence-remote's files.rs):
//! what was agreed on here is kept as a [`Line`], and whoever comes with its
//! ticket is handed the pipe to the program here (remote.rs `remote_files`).
//! Once that has begun, a lock does not end it, as it would not end a copy
//! between two folders.

use std::os::fd::OwnedFd;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::wayland::selection::SelectionTarget;
use vergence_protocol::window::COPY_FILES;
use vergence_remote::clip::{self, Files, Msg, Queue, Traffic, What, Why};
use vergence_remote::proto::ToViewer;

use crate::Server;
use crate::native::ClipOwner;
use crate::wake::InsertMarked;

/// The most copies of files for one viewer, agreed on or under way.
const MOST_LINES: usize = 4;
/// How long one agreed on waits for its connection, which the viewer opens at
/// once. Never begun, it would leave the program here waiting, and what was
/// copied to be had long after.
const LINE_WAIT: Duration = Duration::from_secs(120);
/// How long one begun or given up still counts, so that a viewer cannot ask
/// again and again of a program that does not answer.
const LINE_RESTS: Duration = Duration::from_secs(3);

/// A paste of files agreed on, until the connection for it comes.
struct Line {
    id: u32,
    ticket: u64,
    /// They come from the viewer, for a program here.
    comes: bool,
    /// None once it was handed over or given up.
    pipe: Option<OwnedFd>,
    until: Instant,
}

impl Line {
    fn new(id: u32, ticket: u64, comes: bool, pipe: OwnedFd) -> Line {
        Line { id, ticket, comes, pipe: Some(pipe), until: Instant::now() + LINE_WAIT }
    }

    fn end(&mut self) -> Option<OwnedFd> {
        let pipe = self.pipe.take()?;
        self.until = Instant::now() + LINE_RESTS;
        Some(pipe)
    }
}

/// One connection's part in it.
pub struct Clip {
    /// Its viewer said that it shares.
    on: bool,
    /// It knows of files.
    files: bool,
    lines: Vec<Line>,
    traffic: Traffic,
    /// The viewer's offer that is here, the last heard from it, and ours to it.
    theirs: u32,
    seen: u32,
    ours: u32,
}

impl Clip {
    /// `queue`: told by the connection's writer of each it has written.
    pub fn new(writer: mpsc::Sender<Vec<u8>>, queue: Queue) -> Clip {
        let send = move |m| {
            let mut b = Vec::new();
            if ToViewer::Clip(m).write(&mut b).is_ok() {
                let _ = writer.send(b);
            }
        };
        Clip {
            on: false,
            files: false,
            lines: Vec::new(),
            traffic: Traffic::new(queue, send),
            theirs: 0,
            seen: 0,
            ours: 0,
        }
    }
}

impl Clip {
    /// The session here begins for it: it hears that this host shares.
    pub fn greet(&self) {
        self.traffic.say(Msg::Share { on: true, files: true });
    }

    /// The pipe of the paste that `ticket` was given for, once.
    pub fn line(&mut self, ticket: u64, comes: bool) -> Option<OwnedFd> {
        self.lines_late(Instant::now());
        self.lines.iter_mut().find(|l| l.pipe.is_some() && l.ticket == ticket && l.comes == comes)?.end()
    }

    /// Those whose time is over go.
    fn lines_late(&mut self, now: Instant) {
        self.lines.retain(|l| now < l.until);
    }

    /// Whether another may be agreed on, with `carried` under way.
    fn line_free(&mut self, carried: usize) -> bool {
        self.lines_late(Instant::now());
        let waiting = self.lines.iter().filter(|l| l.pipe.is_some()).count();
        waiting + carried < MOST_LINES && self.lines.len() < 2 * MOST_LINES
    }
}

impl Server {
    /// A clipboard message from connection number `c` of the list.
    pub fn remote_clip(&mut self, c: usize, m: Msg) {
        let shut = self.session_locked() || self.elevating();
        let current = clip::copy_mark(self.clipboard_kinds());
        let owner = self.selection_owner(SelectionTarget::Clipboard);
        let conn = &mut self.remote.conns[c];
        if conn.view.is_none() {
            return;
        }
        let id = conn.id;
        let its_own = owner == Some(ClipOwner::Remote(id));
        let carried = self.remote.conns.iter().filter(|o| o.carries == Some(id)).count();
        let conn = &mut self.remote.conns[c];
        if let Msg::Offer { offer, .. } = m {
            conn.clip.seen = offer;
        }
        match m {
            Msg::Share { on, files } => {
                tracing::info!(
                    "remote: connection {id} {} its clipboard",
                    if on { "shares" } else { "no longer shares" }
                );
                conn.clip.on = on;
                conn.clip.files = files;
                if !on {
                    conn.clip.traffic.stop();
                    conn.clip.lines.clear();
                    self.remote_clip_let_go(id);
                    self.remote_files_end(id, "the clipboard is no longer shared");
                }
            }
            _ if !conn.clip.on => {}
            // Nothing there: what this viewer had here goes; another's stays.
            // Both copied at once: ours stands, and is on its way there.
            Msg::Offer { seen, .. } if seen != conn.clip.ours => {}
            Msg::Offer { offer, text: false, picture: false, files: Files::None, .. } => {
                conn.clip.theirs = offer;
                self.remote_clip_let_go(id);
            }
            // What is here already, come back round (two computers that view
            // each other, or one that views itself).
            Msg::Offer { copy, .. } if current == Some(copy) && !its_own => {}
            Msg::Offer { offer, text, picture, files, copy, .. } => {
                conn.clip.theirs = offer;
                self.remote.clip_from = Some(id);
                self.server_holds(clip::kinds_of(text, picture, files, copy), ClipOwner::Remote(id));
                self.remote.clip_from = None;
            }
            Msg::Ask { id: ask, offer, what } => {
                // (Not a copy of its own, which would be asked of it again; and
                // no program is asked for what cannot be given.)
                let current = offer == conn.clip.ours && !shut && !its_own && conn.clip.traffic.may_give();
                let kind = what.best(self.clipboard_kinds()).filter(|_| current);
                let from = kind.and_then(|k| self.remote_clip_read(k));
                let t = &mut self.remote.conns[c].clip.traffic;
                match from {
                    Some(pipe) => t.give(ask, what, pipe, |_| {}),
                    None => {
                        t.say(Msg::End { id: ask, why: Why::Gone });
                    }
                }
            }
            Msg::AskFiles { id: ask, offer, ticket } => {
                let current = offer == conn.clip.ours && !shut && !its_own && conn.clip.line_free(carried);
                let has = current && Files::of(self.clipboard_kinds()) != Files::None;
                let from = has.then(|| self.remote_clip_read(COPY_FILES)).flatten();
                let clip = &mut self.remote.conns[c].clip;
                let answer = match from {
                    Some(pipe) => {
                        clip.lines.push(Line::new(ask, ticket, false, pipe));
                        self.remote_lines_end_in_time();
                        Msg::Ready { id: ask }
                    }
                    None => Msg::End { id: ask, why: Why::Gone },
                };
                self.remote.conns[c].clip.traffic.say(answer);
            }
            // (Of a paste of files, if it is one: no connection is to come.)
            m => {
                let over = match m {
                    Msg::End { id, .. } => Some((id, true)),
                    Msg::Stop { id } => Some((id, false)),
                    _ => None,
                };
                for l in conn.clip.lines.iter_mut().filter(|l| Some((l.id, l.comes)) == over) {
                    l.end();
                }
                conn.clip.traffic.hear(m);
            }
        }
    }

    /// Pastes of files whose connection never comes end by themselves.
    fn remote_lines_end_in_time(&mut self) {
        let _ = self.loop_handle.insert_marked(Timer::from_duration(LINE_WAIT), |_, _, st| {
            for c in &mut st.remote.conns {
                c.clip.lines_late(Instant::now());
            }
            TimeoutAction::Drop
        });
    }

    /// The clipboard as `kind`, to be read.
    fn remote_clip_read(&mut self, kind: &str) -> Option<OwnedFd> {
        if self.clipboard_secret() {
            return None;
        }
        let (read, write) = vergence_protocol::sock::pipe().ok()?;
        self.selection_into(SelectionTarget::Clipboard, kind.to_string(), write).ok()?;
        Some(read)
    }

    /// Someone here pastes what connection `conn`'s viewer holds.
    pub fn remote_clip_paste(&mut self, conn: u32, kind: &str, to: OwnedFd) {
        let carried = self.remote.conns.iter().filter(|o| o.carries == Some(conn)).count();
        let Some(c) = self.remote.conns.iter_mut().find(|c| c.id == conn) else { return };
        if kind == COPY_FILES {
            if c.clip.files && c.clip.line_free(carried) {
                let (id, ticket) = c.clip.traffic.ask_files(c.clip.theirs);
                c.clip.lines.push(Line::new(id, ticket, true, to));
                self.remote_lines_end_in_time();
            }
        } else if let Some(what) = What::of(kind) {
            c.clip.traffic.take(c.clip.theirs, what, to);
        }
    }

    /// The clipboard changed: each viewer that shares hears what is on it,
    /// but the one it is from.
    pub fn remote_clip_changed(&mut self) {
        // A secret is not named: a viewer hears that there is nothing.
        let kinds = if self.clipboard_secret() { &[] } else { self.clipboard_kinds() };
        let (text, picture) = (What::Text.best(kinds).is_some(), What::Picture.best(kinds).is_some());
        let (files, copy) = (Files::of(kinds), clip::copy_mark(kinds).unwrap_or_default());
        let from = self.remote.clip_from;
        for c in self.remote.conns.iter_mut().filter(|c| c.clip.on && Some(c.id) != from) {
            // (Not counted when it could not be sent: the viewer would never
            // have seen it, and its own offers would be passed over.)
            let offer = c.clip.ours.wrapping_add(1);
            let files = if c.clip.files { files } else { Files::None };
            if c.clip.traffic.say(Msg::Offer { offer, text, picture, files, copy, seen: c.clip.seen }) {
                c.clip.ours = offer;
            }
        }
    }

    /// The session locks: what is on its way to a viewer stops, and files not
    /// begun do not begin. (Those that did go on.)
    pub fn remote_clip_lock(&mut self) {
        for c in &mut self.remote.conns {
            c.clip.traffic.stop();
            c.clip.lines.retain(|l| l.comes);
        }
    }

    /// What connection `conn`'s viewer had on the clipboard here goes: it
    /// left, stopped sharing, or has nothing there any more.
    pub fn remote_clip_let_go(&mut self, conn: u32) {
        if self.selection_owner(SelectionTarget::Clipboard) == Some(ClipOwner::Remote(conn)) {
            self.remote.clip_from = Some(conn);
            self.server_lets_go();
            self.remote.clip_from = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_is_good_once_and_not_for_long_and_only_so_many_are_given() {
        let mut c = Clip::new(mpsc::channel().0, Queue::default());
        let pipe = || vergence_protocol::sock::pipe().unwrap().0;
        for t in 0..MOST_LINES as u64 {
            assert!(c.line_free(0));
            c.lines.push(Line::new(1, t, false, pipe()));
        }
        assert!(!c.line_free(0));
        assert!(c.line(0, true).is_none() && c.line(9, false).is_none());
        assert!(c.line(0, false).is_some() && c.line(0, false).is_none(), "once");
        assert!(c.line_free(0) && !c.line_free(1), "the one under way counts");
        // Given up at once each time, they still count for a while.
        for t in 10..10 + MOST_LINES as u64 {
            c.lines.push(Line::new(1, t, false, pipe()));
            c.line(t, false).unwrap();
        }
        assert!(!c.line_free(0));
        c.lines_late(Instant::now() + LINE_RESTS);
        assert!(c.line_free(0));
        c.lines_late(Instant::now() + LINE_WAIT);
        assert!(c.lines.is_empty() && c.line(1, false).is_none(), "too late");
    }
}
