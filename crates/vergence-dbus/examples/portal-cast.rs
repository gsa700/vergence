//! Asks the session's desktop portal to share a screen, as a program in a
//! call would, for the screen sharing checks: `portal-cast [seconds]
//! [hidden]`. CreateSession, SelectSources (a screen; the pointer left out
//! with `hidden`), Start (answered once the person allows it), then
//! OpenPipeWireRemote. Prints each answer: `session <path>`, `streams
//! <node> <width> <height>` or `start <code>`, `remote fds <n>`; then waits
//! the seconds for the session to be closed by the desktop (`closed`), else
//! closes it itself (`closed by us`).

use std::time::{Duration, Instant};

use vergence_dbus::{Value, client::Client, message::Message};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: &str = "org.freedesktop.portal.ScreenCast";

fn entry(k: &str, v: Value) -> Value {
    Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))))
}

fn unwrap(v: &Value) -> &Value {
    match v {
        Value::Variant(inner) => unwrap(inner),
        other => other,
    }
}

fn lookup<'a>(dict: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Array(_, items) = dict else { return None };
    items.iter().find_map(|e| match e {
        Value::Entry(k, v) if k.as_str() == Some(key) => Some(unwrap(v)),
        _ => None,
    })
}

/// The Response to the Request at `handle`: its code and results.
fn response(c: &mut Client, wait: Duration) -> Option<(u32, Value)> {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        match c.next_signal(until - Instant::now()) {
            Ok(Some(sig)) if sig.member.as_deref() == Some("Response") => {
                let a = sig.args().ok()?;
                return Some((a.first()?.as_u32()?, a.get(1)?.clone()));
            }
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(5);
    let hidden = std::env::args().any(|a| a == "hidden");
    let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    let Some(path) = addr.split(',').find_map(|p| p.strip_prefix("unix:path=")) else {
        eprintln!("portal-cast: no unix:path= session bus ({addr:?})");
        std::process::exit(2);
    };
    let mut c = Client::connect_fds(std::path::Path::new(path)).expect("session bus");
    c.add_match("type='signal',interface='org.freedesktop.portal.Request',member='Response'").expect("match");
    c.add_match("type='signal',interface='org.freedesktop.portal.Session',member='Closed'").expect("match");
    let call = |c: &mut Client, member: &str, args: Vec<Value>| {
        c.call(Message::method_call(DEST, PATH, CAST, member, &args), Duration::from_secs(10))
    };
    let opts = |v: Vec<Value>| Value::Array("{sv}".into(), v);

    let _ = call(
        &mut c,
        "CreateSession",
        vec![opts(vec![
            entry("handle_token", Value::Str("c1".into())),
            entry("session_handle_token", Value::Str("s1".into())),
        ])],
    )
    .expect("CreateSession");
    let Some((0, results)) = response(&mut c, Duration::from_secs(10)) else {
        println!("session refused");
        return;
    };
    let session = lookup(&results, "session_handle").and_then(Value::as_str).unwrap_or_default().to_string();
    println!("session {session}");

    let cursor = if hidden { 1 } else { 2 };
    let _ = call(
        &mut c,
        "SelectSources",
        vec![
            Value::Path(session.clone()),
            opts(vec![
                entry("handle_token", Value::Str("c2".into())),
                entry("types", Value::U32(1)),
                entry("cursor_mode", Value::U32(cursor)),
            ]),
        ],
    )
    .expect("SelectSources");
    match response(&mut c, Duration::from_secs(10)) {
        Some((0, _)) => {}
        other => {
            println!("select {:?}", other.map(|o| o.0));
            return;
        }
    }

    let _ = call(
        &mut c,
        "Start",
        vec![
            Value::Path(session.clone()),
            Value::Str(String::new()),
            opts(vec![entry("handle_token", Value::Str("c3".into()))]),
        ],
    )
    .expect("Start");
    let Some((code, results)) = response(&mut c, Duration::from_secs(60)) else {
        println!("start: no answer");
        return;
    };
    if code != 0 {
        println!("start {code}");
        return;
    }
    let streams = lookup(&results, "streams");
    let first = match streams {
        Some(Value::Array(_, s)) => s.first().cloned(),
        _ => None,
    };
    let Some(Value::Struct(f)) = first else {
        println!("start 0 with no stream");
        return;
    };
    let node = f.first().and_then(Value::as_u32).unwrap_or(0);
    let size = f.get(1).and_then(|p| lookup(p, "size")).cloned();
    let (w, h) = match size {
        Some(Value::Struct(s)) => (
            s.first().and_then(|v| if let Value::I32(i) = v { Some(*i) } else { None }).unwrap_or(0),
            s.get(1).and_then(|v| if let Value::I32(i) = v { Some(*i) } else { None }).unwrap_or(0),
        ),
        _ => (0, 0),
    };
    println!("streams {node} {w} {h}");

    match call(&mut c, "OpenPipeWireRemote", vec![Value::Path(session.clone()), opts(vec![])]) {
        Ok(r) if r.member.is_none() && r.error_name.is_none() => println!("remote fds {}", r.unix_fds),
        Ok(r) => println!("remote error {:?}", r.error_name),
        Err(e) => println!("remote error {e}"),
    }

    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        match c.next_signal(until - Instant::now()) {
            Ok(Some(sig)) if sig.member.as_deref() == Some("Closed") => {
                println!("closed");
                return;
            }
            Ok(Some(_)) => {}
            _ => break,
        }
    }
    let _ = c.call(
        Message::method_call(DEST, &session, "org.freedesktop.portal.Session", "Close", &[]),
        Duration::from_secs(5),
    );
    println!("closed by us");
}
