//! Keeps the screens on (or the machine awake) over D-Bus as other desktops'
//! programs do, for the screen hold checks: `hold screensaver|portal-idle|
//! portal-suspend <seconds> [release]`. Prints `held <cookie or handle>`,
//! holds for the seconds, then lets go (`release`: UnInhibit or the
//! Request's Close, printing `released`) or just exits, its connection
//! closing (the desktop must end the hold itself).

use std::time::Duration;

use vergence_dbus::{Value, client::Client, message::Message};

fn entry(k: &str, v: Value) -> Value {
    Value::Entry(Box::new(Value::Str(k.into())), Box::new(Value::Variant(Box::new(v))))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let how = args.get(1).map(String::as_str).unwrap_or("screensaver");
    let secs: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(5);
    let release = args.iter().any(|a| a == "release");
    let mut c = Client::session().expect("session bus");
    let wait = Duration::from_secs(10);
    let held = match how {
        "screensaver" => {
            let m = Message::method_call(
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
                "org.freedesktop.ScreenSaver",
                "Inhibit",
                &[Value::Str("hold-check".into()), Value::Str("playing a test video".into())],
            );
            let r = c.call(m, wait).expect("Inhibit");
            r.args().ok().and_then(|a| a.first().and_then(Value::as_u32)).expect("a cookie").to_string()
        }
        "portal-idle" | "portal-suspend" => {
            let flags = if how == "portal-idle" { 8 } else { 4 };
            let m = Message::method_call(
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Inhibit",
                "Inhibit",
                &[
                    Value::Str(String::new()),
                    Value::U32(flags),
                    Value::Array(
                        "{sv}".into(),
                        vec![
                            entry("handle_token", Value::Str("h1".into())),
                            entry("reason", Value::Str("playing test sound".into())),
                        ],
                    ),
                ],
            );
            let r = c.call(m, wait).expect("Inhibit");
            r.args().ok().and_then(|a| a.first().and_then(|v| v.as_str().map(str::to_string))).expect("a handle")
        }
        other => {
            eprintln!("hold: screensaver, portal-idle or portal-suspend, not {other}");
            std::process::exit(2);
        }
    };
    println!("held {held}");
    std::thread::sleep(Duration::from_secs(secs));
    if release {
        let m = if how == "screensaver" {
            Message::method_call(
                "org.freedesktop.ScreenSaver",
                "/org/freedesktop/ScreenSaver",
                "org.freedesktop.ScreenSaver",
                "UnInhibit",
                &[Value::U32(held.parse().unwrap_or(0))],
            )
        } else {
            Message::method_call(
                "org.freedesktop.portal.Desktop",
                &held,
                "org.freedesktop.portal.Request",
                "Close",
                &[],
            )
        };
        c.call(m, wait).expect("release");
        println!("released");
        std::thread::sleep(Duration::from_secs(secs));
    }
}
