//! The clipboard shared with remote viewers (remote clipboard milestone 1;
//! the messages and the pastes themselves are vergence-remote's clip.rs).
//!
//! What a viewer's person copied is held here for its connection
//! (`ClipOwner::Remote`), as a native client's copy is held for that client,
//! and asked for over the connection when a program pastes. What is copied
//! here is named to every viewer that shares, and given to it when asked for.
//! Behind a lock nothing is given: a viewer sees no more of the session then
//! than its password field. The primary selection stays on its own computer.

use std::os::fd::OwnedFd;
use std::sync::mpsc;

use smithay::wayland::selection::SelectionTarget;
use vergence_remote::clip::{self, Msg, Queue, Traffic, What, Why};
use vergence_remote::proto::ToViewer;

use crate::Server;
use crate::native::ClipOwner;

/// One connection's part in it.
pub struct Clip {
    /// Its viewer said that it shares.
    on: bool,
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
        Clip { on: false, traffic: Traffic::new(queue, send), theirs: 0, seen: 0, ours: 0 }
    }
}

impl Clip {
    /// The session here begins for it: it hears that this host shares.
    pub fn greet(&self) {
        self.traffic.say(Msg::Share { on: true });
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
        if let Msg::Offer { offer, .. } = m {
            conn.clip.seen = offer;
        }
        match m {
            Msg::Share { on } => {
                tracing::info!(
                    "remote: connection {id} {} its clipboard",
                    if on { "shares" } else { "no longer shares" }
                );
                conn.clip.on = on;
                if !on {
                    conn.clip.traffic.stop();
                    self.remote_clip_let_go(id);
                }
            }
            _ if !conn.clip.on => {}
            // Nothing there: what this viewer had here goes; another's stays.
            // Both copied at once: ours stands, and is on its way there.
            Msg::Offer { seen, .. } if seen != conn.clip.ours => {}
            Msg::Offer { offer, text: false, picture: false, .. } => {
                conn.clip.theirs = offer;
                self.remote_clip_let_go(id);
            }
            // What is here already, come back round (two computers that view
            // each other, or one that views itself).
            Msg::Offer { copy, .. } if current == Some(copy) && !its_own => {}
            Msg::Offer { offer, text, picture, copy, .. } => {
                conn.clip.theirs = offer;
                self.remote.clip_from = Some(id);
                self.server_holds(clip::kinds_of(text, picture, copy), ClipOwner::Remote(id));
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
            m => {
                conn.clip.traffic.hear(m);
            }
        }
    }

    /// The clipboard as `kind`, to be read.
    fn remote_clip_read(&mut self, kind: &str) -> Option<OwnedFd> {
        let (read, write) = vergence_protocol::sock::pipe().ok()?;
        self.selection_into(SelectionTarget::Clipboard, kind.to_string(), write).ok()?;
        Some(read)
    }

    /// Someone here pastes what connection `conn`'s viewer holds.
    pub fn remote_clip_paste(&mut self, conn: u32, kind: &str, to: OwnedFd) {
        let c = self.remote.conns.iter_mut().find(|c| c.id == conn);
        if let (Some(c), Some(what)) = (c, What::of(kind)) {
            c.clip.traffic.take(c.clip.theirs, what, to);
        }
    }

    /// The clipboard changed: each viewer that shares hears what is on it,
    /// but the one it is from.
    pub fn remote_clip_changed(&mut self) {
        let kinds = self.clipboard_kinds();
        let (text, picture) = (What::Text.best(kinds).is_some(), What::Picture.best(kinds).is_some());
        let copy = clip::copy_mark(kinds).unwrap_or_default();
        let from = self.remote.clip_from;
        for c in self.remote.conns.iter_mut().filter(|c| c.clip.on && Some(c.id) != from) {
            // (Not counted when it could not be sent: the viewer would never
            // have seen it, and its own offers would be passed over.)
            let offer = c.clip.ours.wrapping_add(1);
            if c.clip.traffic.say(Msg::Offer { offer, text, picture, copy, seen: c.clip.seen }) {
                c.clip.ours = offer;
            }
        }
    }

    /// The session locks: what is on its way to a viewer stops.
    pub fn remote_clip_lock(&mut self) {
        for c in &mut self.remote.conns {
            c.clip.traffic.stop();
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
