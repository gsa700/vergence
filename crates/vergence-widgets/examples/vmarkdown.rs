//! A Markdown file drawn by the toolkit's document view (editor milestone 4,
//! step 2), scrolled, with a status line naming the link under the pointer.
//!
//!     cargo run --release --example vmarkdown <file.md>
//!
//! A link pressed is not followed: its address becomes the window's title
//! ("Followed <address>"), for the display suite to read.

use std::rc::Rc;

use vergence_widgets::markdown::{self, Handlers, Look};
use vergence_widgets::{Element, Length, Program, Theme, Window, column, label, run, scroll};

#[derive(Debug, Clone)]
enum Msg {
    Link(usize),
    Hover(Option<usize>),
}

struct Viewer {
    doc: vergence_markdown::Document,
    links: Vec<String>,
    hovered: Option<usize>,
    followed: Option<String>,
}

impl Program for Viewer {
    type Message = Msg;

    fn title(&self) -> String {
        match &self.followed {
            Some(a) => format!("Followed {a}"),
            None => "Markdown".into(),
        }
    }

    fn app_id(&self) -> String {
        "vmarkdown".into()
    }

    fn view(&self, _theme: &Theme) -> Element<Msg> {
        let handlers =
            Handlers { on_link: Rc::new(Msg::Link), on_hover: Some(Rc::new(Msg::Hover)), on_line: None, picture: None };
        let page = markdown::view(&self.doc, Look::default(), handlers).padding(24.0).max_width(760.0);
        let status = self.hovered.and_then(|k| self.links.get(k)).cloned().unwrap_or_default();
        column(vec![
            scroll(page).width(Length::FILL).height(Length::FILL).name("Preview"),
            label(status).dim().elide().width(Length::FILL).name("Status"),
        ])
        .padding(4.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, _window: &mut Window) {
        match message {
            Msg::Link(k) => self.followed = self.links.get(k).cloned(),
            Msg::Hover(k) => self.hovered = k,
        }
    }
}

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_default();
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| format!("# Cannot read {path}\n\n{e}\n"));
    let doc = vergence_markdown::parse(&text);
    let links = markdown::links(&doc);
    run(Viewer { doc, links, hovered: None, followed: None }, (820, 900))
}
