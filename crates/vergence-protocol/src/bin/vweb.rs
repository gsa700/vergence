// vweb: a web view from a script (web milestone 2), for trying vergence-web
// and for the checks: the program side of the web protocol, no window of
// its own. It fills another program's region with a page.
//
//   vweb open <token> [url] [--no-scripts]
//
// The token is a region's (`vnative --region X,Y,W,H --embed-run
// 'vweb open {token} https://example.org'`). vweb connects to the session's
// web service, starting it if none runs, opens a view in the region and
// loads the address. Each line read is a request:
//
//   load <url> | html <markup> | back | forward | reload | stop
//   zoom <level> | close
//
// What the service says is printed, one line each: "opened", "refused
// <why>", "title <t>", "address <uri>", "progress <0-1> loading|done",
// "history back|- forward|-", "hover <uri>", "crashed", "closed". vweb ends
// when the view closes (its region gone, or "close"), or at the end of its
// input.

use std::io::{BufRead, Write};

use vergence_protocol::{
    sock::poll_readable,
    web::{Connection, Policy, WebEvent, WebRequest},
};

const VIEW: u32 = 1;

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("open") || args.len() < 2 {
        eprintln!("usage: vweb open <token> [url] [--no-scripts]");
        std::process::exit(2);
    }
    let token = args[1].clone();
    let scripts = !args.iter().any(|a| a == "--no-scripts");
    let url = args.iter().skip(2).find(|a| !a.starts_with("--")).cloned();

    let mut c = match Connection::open("vweb") {
        Ok(c) => c,
        Err(e) => {
            eprintln!("vweb: {e}");
            std::process::exit(1);
        }
    };
    say(&format!("version {}", c.version));
    let send = |c: &mut Connection, r: WebRequest| {
        if let Err(e) = c.send(&r) {
            eprintln!("vweb: {e}");
            std::process::exit(1);
        }
    };
    send(&mut c, WebRequest::Open { view: VIEW, token, policy: Policy { scripts } });
    if let Some(uri) = url {
        send(&mut c, WebRequest::Load { view: VIEW, uri });
    }

    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        let fds = [Some(c.raw_fd()), Some(0)];
        let Ok(ready) = poll_readable(&fds, None) else { continue };
        if ready[0] {
            match c.read_ready() {
                Ok(true) => {}
                _ => {
                    say("service gone");
                    return;
                }
            }
            while let Ok(Some(e)) = c.try_event() {
                let line = match e {
                    WebEvent::Welcome { version } => format!("version {version}"),
                    WebEvent::Opened { .. } => "opened".into(),
                    WebEvent::Refused { reason, .. } => format!("refused {reason}"),
                    WebEvent::Title { title, .. } => format!("title {title}"),
                    WebEvent::Address { uri, .. } => format!("address {uri}"),
                    WebEvent::Progress { fraction, loading, .. } => {
                        format!("progress {fraction:.2} {}", if loading { "loading" } else { "done" })
                    }
                    WebEvent::History { back, forward, .. } => {
                        format!("history {} {}", if back { "back" } else { "-" }, if forward { "forward" } else { "-" })
                    }
                    WebEvent::HoveredLink { uri, .. } => format!("hover {uri}"),
                    WebEvent::Crashed { .. } => "crashed".into(),
                    WebEvent::Closed { .. } => {
                        say("closed");
                        return;
                    }
                };
                say(&line);
            }
        }
        if ready[1] {
            let Some(Ok(line)) = lines.next() else {
                // The end of the input: the view goes with the connection.
                return;
            };
            let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
            let r = match word {
                "load" => WebRequest::Load { view: VIEW, uri: rest.into() },
                "html" => WebRequest::LoadHtml { view: VIEW, html: rest.into(), base: "about:blank".into() },
                "back" => WebRequest::Back { view: VIEW },
                "forward" => WebRequest::Forward { view: VIEW },
                "reload" => WebRequest::Reload { view: VIEW },
                "stop" => WebRequest::Stop { view: VIEW },
                "zoom" => match rest.parse() {
                    Ok(level) => WebRequest::Zoom { view: VIEW, level },
                    Err(_) => {
                        say("zoom needs a number");
                        continue;
                    }
                },
                "close" => WebRequest::Close { view: VIEW },
                "" => continue,
                other => {
                    say(&format!("unknown request {other}"));
                    continue;
                }
            };
            send(&mut c, r);
        }
    }
}
