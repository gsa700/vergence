//! A web view beside a few widgets (web milestone 2, step 4): the toolkit's
//! `web_view` element in a window with Back, Forward, Reload, an address
//! field and a line of status.
//!
//!     cargo run --release --example vwebview [url]
//!
//! What the page tells the program is printed, one line each, for the
//! display suite: "title <t>", "address <uri>", "newview <uri>", "dialog
//! <kind> <message>" (answered OK at once), "permission <kind>" (denied),
//! "download <name>" (canceled), "found <n>", "failed <why>". The page's
//! right-click menu and select lists are the toolkit's, drawn by the server.

use std::io::Write;

use vergence_protocol::web::{Policy, WebEvent};
use vergence_widgets::{
    Element, Length, Program, Theme, WebView, Window, button, column, field, label, row, run, web_view,
};

#[derive(Debug, Clone)]
enum Msg {
    Back,
    Forward,
    Reload,
    Address(String),
    Go,
}

struct Browser {
    web: WebView,
    address: String,
    /// The address field is being typed into (the page's address waits).
    typing: bool,
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

impl Program for Browser {
    type Message = Msg;

    fn title(&self) -> String {
        let t = self.web.facts().title;
        if t.is_empty() { "Web View".into() } else { t }
    }

    fn app_id(&self) -> String {
        "vwebview".into()
    }

    fn view(&self, _theme: &Theme) -> Element<Msg> {
        let f = self.web.facts();
        let status = if !f.hovered.is_empty() {
            f.hovered.clone()
        } else if f.progress.1 {
            format!("Loading {:.0}%", f.progress.0 * 100.0)
        } else {
            f.title.clone()
        };
        column(vec![
            row(vec![
                button(label("Back")).on_press_if(f.back, Msg::Back),
                button(label("Forward")).on_press_if(f.forward, Msg::Forward),
                button(label("Reload")).on_press(Msg::Reload),
                field(self.address.clone(), Msg::Address).on_submit(Msg::Go),
            ])
            .spacing(8.0)
            .width(Length::FILL),
            web_view(&self.web),
            row(vec![label(status)]).height(Length::Shrink),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, _window: &mut Window) {
        match message {
            Msg::Back => self.web.back(),
            Msg::Forward => self.web.forward(),
            Msg::Reload => self.web.reload(),
            Msg::Address(a) => {
                self.address = a;
                self.typing = true;
            }
            Msg::Go => {
                let a = self.address.trim();
                let uri = if a.contains("://") || a.starts_with("about:") || a.starts_with("data:") {
                    a.to_string()
                } else {
                    format!("https://{a}")
                };
                self.web.load(&uri);
                self.typing = false;
            }
        }
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        for e in self.web.take_events() {
            match e {
                WebEvent::Title { title, .. } => say(&format!("title {title}")),
                WebEvent::Address { uri, .. } => {
                    say(&format!("address {uri}"));
                    if !self.typing {
                        self.address = uri;
                    }
                }
                WebEvent::NewViewRequested { uri, .. } => say(&format!("newview {uri}")),
                WebEvent::ScriptDialog { ask, kind, message, .. } => {
                    say(&format!("dialog {kind:?} {message}"));
                    self.web.answer(ask, true, "");
                }
                WebEvent::PermissionRequested { ask, kind, .. } => {
                    say(&format!("permission {kind}"));
                    self.web.answer(ask, false, "");
                }
                WebEvent::Download { download, name, .. } => {
                    say(&format!("download {name}"));
                    self.web.save_download(download, "");
                }
                WebEvent::Found { matches, .. } => say(&format!("found {matches}")),
                WebEvent::LoadFailed { message, .. } => say(&format!("failed {message}")),
                _ => {}
            }
        }
        if let Some(why) = self.web.failed() {
            say(&format!("unavailable {why}"));
        }
        true
    }
}

fn main() -> std::io::Result<()> {
    let web = WebView::new(Policy::default());
    let url = std::env::args().nth(1).unwrap_or_else(|| "about:blank".into());
    let url = if !url.contains(':')
        && let Ok(p) = std::fs::canonicalize(&url)
    {
        format!("file://{}", p.display())
    } else {
        url
    };
    web.load(&url);
    run(Browser { web, address: url, typing: false }, (900, 700))
}
