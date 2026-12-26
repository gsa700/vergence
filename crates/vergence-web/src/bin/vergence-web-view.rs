//! vergence-web-view: one web page in a plain Vergence window (web milestone
//! 1, step 5), for trying vergence-web's platform and for the checks.
//!
//!     vergence-web-view [--size WxH] [--embed TOKEN] [URL]
//!
//! `--embed TOKEN` fills another program's region (bus v49, web milestone
//! 2: `vnative --region ... --embed-run`) instead of opening a window.
//!
//! A native window (as vnative's) whose picture is WebKit's frame: each frame
//! WebKit finishes is attached with the rectangles that changed, a GPU
//! buffer as it is, or copied into shared memory when WebKit draws on the
//! processor (no GPU, or VERGENCE_WEB_CPU=1); the server's frame callback tells WebKit it may
//! draw the next. Pointer, wheel (a notch is one step) and keys go to the
//! page; the page's title becomes the window's.
//!
//! Start reading: `main`, then vergence_web::host (what WebKit draws into).

use std::cell::RefCell;
use std::rc::Rc;

use vergence_protocol::{
    Client,
    bus::{ClientMsg, ServerMsg},
    window::{Place, WinRequest},
};
use vergence_web::{
    Platform,
    host::{ServerHost, handle_event},
};

const WINDOW: u32 = 1;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut size = (1024.0, 768.0);
    let mut url = "about:blank".to_string();
    let mut embed: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--embed" {
            embed = args.get(i + 1).cloned();
            i += 2;
            continue;
        }
        if args[i] == "--size" {
            if let Some((w, h)) = args.get(i + 1).and_then(|s| s.split_once('x')) {
                size = (w.parse().unwrap_or(size.0), h.parse().unwrap_or(size.1));
            }
            i += 2;
            continue;
        }
        url = args[i].clone();
        i += 1;
    }
    // A local path opens as a file.
    if !url.contains(':')
        && let Ok(p) = std::fs::canonicalize(&url)
    {
        url = vergence_protocol::web::file_address(&p);
    }

    let client = match Client::connect("vergence-web-view") {
        Ok(c) => Rc::new(RefCell::new(c)),
        Err(e) => {
            eprintln!("vergence-web-view: no Vergence session: {e:?}");
            std::process::exit(1);
        }
    };
    let host = ServerHost::new(client.clone(), WINDOW);
    let platform = match Platform::new() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("vergence-web-view: {e}");
            std::process::exit(1);
        }
    };
    let created = client.borrow_mut().request(|serial| match &embed {
        Some(token) => ClientMsg::Window(WinRequest::EmbedJoin { serial, window: WINDOW, token: token.clone() }),
        None => ClientMsg::Window(WinRequest::Create {
            serial,
            window: WINDOW,
            role: "main".into(),
            token: String::new(),
            title: "Navigate".into(),
            width: size.0,
            height: size.1,
            parent: 0,
            place: Place::Anywhere,
        }),
    });
    if let Err(e) = created {
        eprintln!("vergence-web-view: the server refused the window: {e:?}");
        std::process::exit(1);
    }
    let view = Rc::new(RefCell::new(platform.web_view(Box::new(host), None)));
    eprintln!(
        "vergence-web-view: drawing on the {}",
        if vergence_web::on_gpu() { "GPU (dmabuf)" } else { "processor (shared memory)" }
    );
    view.borrow_mut().load(&url);

    let fd = client.borrow().raw_fd();
    let title = RefCell::new(String::new());
    vergence_web::run(
        fd,
        Box::new(move |readable| {
            if readable {
                match client.borrow_mut().read_ready() {
                    Ok(true) => {}
                    Ok(false) => return false,
                    Err(e) => {
                        eprintln!("vergence-web-view: lost the server: {e:?}");
                        return false;
                    }
                }
            }
            loop {
                let ev = match client.borrow_mut().try_event() {
                    Ok(Some(ServerMsg::Window(ev))) => ev,
                    Ok(Some(_)) => continue,
                    Ok(None) => break,
                    Err(e) => {
                        eprintln!("vergence-web-view: lost the server: {e:?}");
                        return false;
                    }
                };
                if !handle_event(&client, WINDOW, &mut view.borrow_mut(), ev) {
                    return false;
                }
            }
            // The page's title as the window's, when it changes.
            if let Some(t) = view.borrow().title().filter(|t| !t.is_empty())
                && *title.borrow() != t
            {
                let _ = client
                    .borrow_mut()
                    .send(&ClientMsg::Window(WinRequest::Title { window: WINDOW, title: t.clone() }));
                *title.borrow_mut() = t;
            }
            true
        }),
    );
    let _ = std::mem::ManuallyDrop::new(platform);
}
