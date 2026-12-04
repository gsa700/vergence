// The realtime portal (org.freedesktop.portal.Realtime) on the session bus's
// edge (dbus.rs).
//
// A program asks here for real-time or higher priority for one of its
// threads: PipeWire and WirePlumber ask the portal before RealtimeKit on the
// system bus, and because the edge answers for org.freedesktop.portal.Desktop
// they never go to RealtimeKit themselves. So the edge passes each request on
// to RealtimeKit, as the desktop portals of other desktops do. RealtimeKit
// keeps its own limits (how high, how much processor time a real-time thread
// may use before it is taken back) and asks polkit
// (tools/linux/50-vergence-realtime.rules where there is no logind).
//
// Only for the asking program's own process: a program may raise its own
// threads, never another's. The system bus is called off the main thread (a
// call may wait), and the answer comes back to the main loop to be sent.

use std::time::Duration;

use vergence_dbus::{Message, Value, client::Client, message::NO_REPLY_EXPECTED};

use crate::Server;

pub const REALTIME: &str = "org.freedesktop.portal.Realtime";
const RTKIT_NAME: &str = "org.freedesktop.RealtimeKit1";
const RTKIT_PATH: &str = "/org/freedesktop/RealtimeKit1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
/// The portal interface's version (xdg-desktop-portal's is 1).
const VERSION: u32 = 1;
/// The properties RealtimeKit answers, which the portal passes on.
const RTKIT_PROPERTIES: [&str; 3] = ["MaxRealtimePriority", "MinNiceLevel", "RTTimeUSecMax"];
const E_INVALID_ARGS: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const E_NOT_ALLOWED: &str = "org.freedesktop.portal.Error.NotAllowed";
const E_FAILED: &str = "org.freedesktop.portal.Error.Failed";
/// How long RealtimeKit may take to answer.
const TIMEOUT: Duration = Duration::from_secs(2);

/// What to ask RealtimeKit for a portal call: its interface, member and
/// arguments, or the error to answer at once.
#[derive(Debug, PartialEq)]
pub enum Ask {
    Rtkit { interface: &'static str, member: String, args: Vec<Value> },
    Answer(Vec<Value>),
    Refuse(&'static str, String),
}

/// The thread `thread` belongs to the process `process` (Linux's /proc;
/// elsewhere RealtimeKit does not run and refuses anyway).
fn thread_of(process: u64, thread: u64) -> bool {
    if cfg!(target_os = "linux") {
        std::path::Path::new(&format!("/proc/{process}/task/{thread}")).exists()
    } else {
        true
    }
}

/// Decides a call to the realtime portal from `caller` (the connection's
/// process, from its socket's credentials).
pub fn ask(member: &str, args: &[Value], caller: Option<u32>, owns: impl Fn(u64, u64) -> bool) -> Ask {
    match member {
        "MakeThreadRealtimeWithPID" | "MakeThreadHighPriorityWithPID" => {
            let (Some(Value::U64(process)), Some(Value::U64(thread)), Some(priority)) =
                (args.first(), args.get(1), args.get(2))
            else {
                return Ask::Refuse(
                    E_INVALID_ARGS,
                    format!("{member}(tt{})", if member.contains("Realtime") { "u" } else { "i" }),
                );
            };
            let priority_ok = matches!(
                (member, priority),
                ("MakeThreadRealtimeWithPID", Value::U32(_)) | ("MakeThreadHighPriorityWithPID", Value::I32(_))
            );
            if !priority_ok {
                return Ask::Refuse(E_INVALID_ARGS, format!("{member}: the priority's type"));
            }
            if caller.map(u64::from) != Some(*process) {
                return Ask::Refuse(E_NOT_ALLOWED, "a program may raise only its own threads".into());
            }
            if !owns(*process, *thread) {
                return Ask::Refuse(E_NOT_ALLOWED, format!("thread {thread} is not one of process {process}'s"));
            }
            Ask::Rtkit { interface: RTKIT_NAME, member: member.into(), args: args[..3].to_vec() }
        }
        "Get" => match (args.first().and_then(Value::as_str), args.get(1).and_then(Value::as_str)) {
            (Some(REALTIME), Some("version")) => Ask::Answer(vec![Value::Variant(Box::new(Value::U32(VERSION)))]),
            (Some(REALTIME), Some(name)) if RTKIT_PROPERTIES.contains(&name) => Ask::Rtkit {
                interface: PROPERTIES,
                member: "Get".into(),
                args: vec![Value::Str(RTKIT_NAME.into()), Value::Str(name.into())],
            },
            _ => Ask::Refuse(E_INVALID_ARGS, "no such interface or property".into()),
        },
        "GetAll" => {
            Ask::Rtkit { interface: PROPERTIES, member: "GetAll".into(), args: vec![Value::Str(RTKIT_NAME.into())] }
        }
        _ => Ask::Refuse("org.freedesktop.DBus.Error.UnknownMethod", format!("{REALTIME}.{member} is not provided")),
    }
}

/// RealtimeKit's answer to GetAll, as the portal's: only the properties the
/// portal has, and its version.
fn portal_properties(reply: &[Value]) -> Vec<Value> {
    let mut entries: Vec<Value> = match reply.first() {
        Some(Value::Array(_, items)) => items
            .iter()
            .filter(|e| matches!(e, Value::Entry(k, _) if k.as_str().is_some_and(|k| RTKIT_PROPERTIES.contains(&k))))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    entries.push(Value::Entry(
        Box::new(Value::Str("version".into())),
        Box::new(Value::Variant(Box::new(Value::U32(VERSION)))),
    ));
    vec![Value::Array("{sv}".into(), entries)]
}

impl Server {
    /// A call to the realtime portal (the edge's object): answered at once,
    /// or passed to RealtimeKit and answered when it replies.
    pub(crate) fn portal_realtime(&mut self, id: u32, m: &Message) {
        let args = m.args().unwrap_or_default();
        let member = m.member.as_deref().unwrap_or("");
        let wants_reply = m.flags & NO_REPLY_EXPECTED == 0;
        let caller = self.dbus_peer_pid(id);
        let ask = ask(member, &args, caller, thread_of);
        let edge = crate::dbus::EDGE_UNIQUE;
        let (interface, rtkit_member, rtkit_args) = match ask {
            Ask::Answer(vals) => {
                if wants_reply {
                    self.dbus_send_reply(id, Message::method_return(m, edge, &vals));
                }
                return;
            }
            Ask::Refuse(name, text) => {
                tracing::info!("dbus: realtime {member} refused: {text}");
                if wants_reply {
                    self.dbus_send_reply(id, Message::error(m, edge, name, &text));
                }
                return;
            }
            Ask::Rtkit { interface, member, args } => (interface, member, args),
        };
        let Some(tx) = self.dbus_realtime_sender() else { return };
        let call = m.clone();
        let program = self.dbus_who(id);
        std::thread::spawn(move || {
            let result = Client::system().and_then(|mut c| {
                c.call(Message::method_call(RTKIT_NAME, RTKIT_PATH, interface, &rtkit_member, &rtkit_args), TIMEOUT)
            });
            let reply = match result {
                Ok(r) => {
                    let vals = r.args().unwrap_or_default();
                    let vals = if rtkit_member == "GetAll" { portal_properties(&vals) } else { vals };
                    if rtkit_member.starts_with("Make") {
                        tracing::info!("dbus: realtime {rtkit_member} for {program}: given");
                    }
                    Message::method_return(&call, edge, &vals)
                }
                Err(e) => {
                    tracing::info!("dbus: realtime {rtkit_member} for {program}: RealtimeKit said {e}");
                    Message::error(&call, edge, E_FAILED, &format!("RealtimeKit: {e}"))
                }
            };
            if wants_reply {
                let _ = tx.send((id, reply));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(_: u64, _: u64) -> bool {
        true
    }

    #[test]
    fn a_program_raises_its_own_thread() {
        let args = [Value::U64(42), Value::U64(43), Value::U32(20)];
        match ask("MakeThreadRealtimeWithPID", &args, Some(42), own) {
            Ask::Rtkit { interface, member, args: a } => {
                assert_eq!(interface, RTKIT_NAME);
                assert_eq!(member, "MakeThreadRealtimeWithPID");
                assert_eq!(a, args.to_vec());
            }
            other => panic!("{other:?}"),
        }
        let args = [Value::U64(42), Value::U64(43), Value::I32(-11)];
        assert!(matches!(ask("MakeThreadHighPriorityWithPID", &args, Some(42), own), Ask::Rtkit { .. }));
    }

    #[test]
    fn never_another_programs() {
        let args = [Value::U64(7), Value::U64(7), Value::U32(20)];
        assert!(matches!(ask("MakeThreadRealtimeWithPID", &args, Some(42), own), Ask::Refuse(E_NOT_ALLOWED, _)));
        // A caller whose process is not known is refused too.
        assert!(matches!(ask("MakeThreadRealtimeWithPID", &args, None, own), Ask::Refuse(E_NOT_ALLOWED, _)));
        // Its own process, but a thread that isn't one of its own.
        let args = [Value::U64(42), Value::U64(7), Value::U32(20)];
        assert!(matches!(
            ask("MakeThreadRealtimeWithPID", &args, Some(42), |_, t| t != 7),
            Ask::Refuse(E_NOT_ALLOWED, _)
        ));
    }

    #[test]
    fn wrong_arguments_are_refused() {
        let wrong_type = [Value::U64(42), Value::U64(43), Value::I32(20)];
        assert!(matches!(ask("MakeThreadRealtimeWithPID", &wrong_type, Some(42), own), Ask::Refuse(E_INVALID_ARGS, _)));
        assert!(matches!(ask("MakeThreadRealtimeWithPID", &[], Some(42), own), Ask::Refuse(E_INVALID_ARGS, _)));
    }

    #[test]
    fn properties() {
        let v = |name: &str| ask("Get", &[Value::Str(REALTIME.into()), Value::Str(name.into())], None, own);
        assert_eq!(v("version"), Ask::Answer(vec![Value::Variant(Box::new(Value::U32(1)))]));
        assert!(matches!(v("MaxRealtimePriority"), Ask::Rtkit { interface: PROPERTIES, .. }));
        assert!(matches!(v("Anything"), Ask::Refuse(E_INVALID_ARGS, _)));
        // GetAll keeps only the portal's properties, and adds its version.
        let entry =
            |k: &str, v: Value| Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))));
        let rtkit = [Value::Array(
            "{sv}".into(),
            vec![entry("MaxRealtimePriority", Value::I32(20)), entry("ActualRTTimeUSecMax", Value::I64(1))],
        )];
        let Value::Array(_, items) = &portal_properties(&rtkit)[0] else { panic!() };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], entry("MaxRealtimePriority", Value::I32(20)));
        assert_eq!(items[1], entry("version", Value::U32(1)));
    }
}
