// Holds asked for over D-Bus (screen hold milestone 1; energy.rs's Holds).
//
// Programs not built on Vergence's toolkit keep the screens on as they do
// on other desktops: org.freedesktop.ScreenSaver's Inhibit (Firefox,
// Chromium, mpv and VLC call it while a video plays) and the portal's
// Inhibit (flags: 8 idle, the screens; 4 suspend, the machine only; logout
// and user switch mean nothing here). Each is a hold of the calling
// connection, ended by UnInhibit, the portal Request's Close, or the
// connection closing: a program that quits or crashes leaves none behind.

use vergence_dbus::{Message, Value};

use crate::Server;
use crate::energy::{Hold, Holder};

pub const SCREENSAVER_NAME: &str = "org.freedesktop.ScreenSaver";
/// Both paths programs use for it.
pub const SCREENSAVER_PATHS: [&str; 2] = ["/org/freedesktop/ScreenSaver", "/ScreenSaver"];
pub const PORTAL_INHIBIT: &str = "org.freedesktop.portal.Inhibit";

/// The portal's Inhibit flags.
const SUSPEND: u32 = 4;
const IDLE: u32 = 8;
/// The most holds one connection may have at once.
const MOST_PER_CONNECTION: usize = 64;

const E_INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const E_UNKNOWN_METHOD: &str = "org.freedesktop.DBus.Error.UnknownMethod";
const E_LIMITS: &str = "org.freedesktop.DBus.Error.LimitsExceeded";

pub const SCREENSAVER_INTROSPECTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="org.freedesktop.ScreenSaver">
    <method name="Inhibit"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="u" direction="out"/></method>
    <method name="UnInhibit"><arg type="u" direction="in"/></method>
    <method name="GetActive"><arg type="b" direction="out"/></method>
    <method name="SimulateUserActivity"/>
  </interface>
</node>
"#;

impl Server {
    /// org.freedesktop.ScreenSaver, on either of its paths: the reply.
    pub fn dbus_screensaver(&mut self, unique: &str, program: &str, m: &Message) -> Message {
        let args = m.args().unwrap_or_default();
        let ok = |vals: &[Value]| Message::method_return(m, crate::dbus::EDGE_UNIQUE, vals);
        let err = |name: &str, text: &str| Message::error(m, crate::dbus::EDGE_UNIQUE, name, text);
        let iface = m.interface.as_deref().unwrap_or("");
        match (iface, m.member.as_deref().unwrap_or("")) {
            ("org.freedesktop.DBus.Peer", "Ping") => ok(&[]),
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                ok(&[Value::Str(SCREENSAVER_INTROSPECTION.into())])
            }
            (SCREENSAVER_NAME | "", "Inhibit") => {
                let s = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("").to_string();
                match self.inhibit_add(unique, &s(0), program, true, &s(1)) {
                    Some(cookie) => ok(&[Value::U32(cookie)]),
                    None => err(E_LIMITS, "too many holds"),
                }
            }
            (SCREENSAVER_NAME | "", "UnInhibit") => match args.first().and_then(Value::as_u32) {
                Some(cookie) => {
                    self.energy.holds.set(Holder::Dbus { connection: unique.to_string(), cookie }, None);
                    self.holds_changed();
                    ok(&[])
                }
                None => err(E_INVALID_ARGS, "UnInhibit(u)"),
            },
            // The screen saver is the screens going off; while it is, any
            // input wakes them, so it is never "active" to a program.
            (SCREENSAVER_NAME | "", "GetActive") => ok(&[Value::Bool(self.energy.screens_off)]),
            // Counted as input while the screens are on (an old way of keeping
            // them on); it never wakes them.
            (SCREENSAVER_NAME | "", "SimulateUserActivity") => {
                if !self.energy.screens_off {
                    self.energy.last_input = std::time::Instant::now();
                }
                ok(&[])
            }
            (iface, member) => err(E_UNKNOWN_METHOD, &format!("{iface}.{member} is not provided by Vergence")),
        }
    }

    /// The portal's Inhibit(window, flags, options): the Request's path,
    /// which the program closes to let go.
    pub fn portal_inhibit(&mut self, unique: &str, program: &str, args: &[Value]) -> Result<String, String> {
        let flags = args.get(1).and_then(Value::as_u32).ok_or("Inhibit(sua{sv})")?;
        let empty = Value::Array("{sv}".into(), Vec::new());
        let options = args.get(2).unwrap_or(&empty);
        let reason = crate::portal::opt_str(options, "reason").unwrap_or_default();
        let token = crate::portal::opt_str(options, "handle_token").unwrap_or_else(|| {
            self.energy.holds.dbus_next += 1;
            format!("vergence{}", self.energy.holds.dbus_next)
        });
        let handle = crate::portal::request_path(unique, &token);
        if flags & (IDLE | SUSPEND) != 0 {
            let cookie = self.inhibit_add(unique, "", program, flags & IDLE != 0, &reason).ok_or("too many holds")?;
            self.energy.holds.handles.insert(handle.clone(), Holder::Dbus { connection: unique.to_string(), cookie });
        }
        Ok(handle)
    }

    /// A portal Request closed: true if it was a hold's.
    pub fn inhibit_close(&mut self, handle: &str) -> bool {
        match self.energy.holds.handles.remove(handle) {
            Some(who) => {
                self.energy.holds.set(who, None);
                self.holds_changed();
                true
            }
            None => false,
        }
    }

    /// A connection left: its holds end.
    pub fn inhibit_forget(&mut self, unique: &str) {
        self.energy.holds.handles.retain(|_, h| !matches!(h, Holder::Dbus { connection, .. } if connection == unique));
        self.energy.holds.retain(|h| !matches!(h, Holder::Dbus { connection, .. } if connection == unique));
        self.holds_changed();
    }

    fn inhibit_add(&mut self, unique: &str, app: &str, program: &str, screens: bool, why: &str) -> Option<u32> {
        let mine = self
            .energy
            .holds
            .now
            .keys()
            .filter(|h| matches!(h, Holder::Dbus { connection, .. } if connection == unique))
            .count();
        if mine >= MOST_PER_CONNECTION {
            return None;
        }
        self.energy.holds.dbus_next += 1;
        let cookie = self.energy.holds.dbus_next;
        let name = if app.trim().is_empty() { program } else { app };
        let why: String = if why.trim().is_empty() { "playing".into() } else { why.chars().take(200).collect() };
        let hold = Hold { screens, app: self.app_shown_name(name), why };
        self.energy.holds.set(Holder::Dbus { connection: unique.to_string(), cookie }, Some(hold));
        self.holds_changed();
        Some(cookie)
    }
}
