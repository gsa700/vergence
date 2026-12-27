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
use vergence_remote::clip::{self, Msg, Traffic, What, Why};
use vergence_remote::proto::ToViewer;

use crate::Server;
use crate::native::ClipOwner;

/// One connection's part in it.
pub struct Clip {
    /// Its viewer said that it shares.
    on: bool,
    traffic: Traffic,
    /// The viewer's last offer, and ours to it.
    theirs: u32,
    ours: u32,
}

impl Clip {
    pub fn new(writer: mpsc::Sender<Vec<u8>>) -> Clip {
        let send = move |m| {
            let mut b = Vec::new();
            if ToViewer::Clip(m).write(&mut b).is_ok() {
                let _ = writer.send(b);
            }
        };
        Clip { on: false, traffic: Traffic::new(send), theirs: 0, ours: 0 }
    }
}

impl Server {
    /// A clipboard message from connection number `c` of the list.
    pub fn remote_clip(&mut self, c: usize, m: Msg) {
        let shut = (self.lock.on && !self.lock.curtain) || self.elevating();
        let conn = &mut self.remote.conns[c];
        if conn.view.is_none() {
            return;
        }
        let id = conn.id;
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
            Msg::Offer { offer, text: false, picture: false } => {
                conn.clip.theirs = offer;
                self.remote_clip_let_go(id);
            }
            Msg::Offer { offer, text, picture } => {
                conn.clip.theirs = offer;
                self.remote.clip_from = Some(id);
                self.server_holds(clip::kinds_of(text, picture), ClipOwner::Remote(id));
                self.remote.clip_from = None;
            }
            Msg::Ask { id: ask, offer, what } => {
                let current = offer == conn.clip.ours && !shut;
                let kind = what.best(self.clipboard_kinds()).filter(|_| current);
                let from = kind.and_then(|k| self.remote_clip_read(k));
                let t = &mut self.remote.conns[c].clip.traffic;
                match from {
                    Some(pipe) => t.give(ask, what, pipe, |_| {}),
                    None => t.say(Msg::End { id: ask, why: Why::Gone }),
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
        let from = self.remote.clip_from;
        for c in self.remote.conns.iter_mut().filter(|c| c.clip.on && Some(c.id) != from) {
            c.clip.ours = c.clip.ours.wrapping_add(1);
            c.clip.traffic.say(Msg::Offer { offer: c.clip.ours, text, picture });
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
