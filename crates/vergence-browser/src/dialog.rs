//! A page's own dialogs (JavaScript's alert, confirm and prompt, and leaving
//! a page that asks first), as dialogs of Navigate's window: modal over it,
//! with the site that asks named at the top so a page cannot pass itself off
//! as Navigate or the desktop. Closing one is Cancel (for an alert, seen).
//! A page that shows them one after another is offered to be stopped: they
//! are modal over the window, and a loop of them would hold every tab.

use vergence_protocol::web::DialogKind;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Program, Theme, WebView, Window, button, column, field, label, panel,
    row, space,
};

#[derive(Debug, Clone)]
pub enum Msg {
    Text(String),
    Ok,
    Cancel,
    /// No more dialogs from this page: this one cancelled.
    Stop,
}

pub struct PageDialog {
    web: WebView,
    ask: u32,
    kind: DialogKind,
    message: String,
    text: String,
    /// The site asking ("example.org"), from the page's address.
    site: String,
    theme: Theme,
    answered: bool,
    /// Its page showed another dialog a moment ago: the person may stop them
    /// (set, the page's next dialogs are answered no unseen).
    stop: Option<std::rc::Rc<std::cell::Cell<bool>>>,
}

impl PageDialog {
    pub fn new(
        web: WebView,
        ask: u32,
        kind: DialogKind,
        message: String,
        text: String,
        stop: Option<std::rc::Rc<std::cell::Cell<bool>>>,
        theme: Theme,
    ) -> PageDialog {
        let site = site_of(&web.facts().uri);
        PageDialog { web, ask, kind, message, text, site, theme, answered: false, stop }
    }

    fn answer(&mut self, yes: bool, window: &mut Window) {
        if !self.answered {
            self.answered = true;
            self.web.answer(self.ask, yes, &self.text);
        }
        window.close();
    }
}

/// The host of an address, as a dialog names who asks ("a page" when it has
/// none: a file, markup loaded by the program).
pub fn site_of(uri: &str) -> String {
    match uri.split_once("://") {
        Some((_, rest)) => {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            if host.is_empty() { "A page".into() } else { host.to_ascii_lowercase() }
        }
        None => "A page".into(),
    }
}

impl Program for PageDialog {
    type Message = Msg;

    fn title(&self) -> String {
        self.site.clone()
    }

    fn app_id(&self) -> String {
        "vergence-browser".into()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn view(&self, _: &Theme) -> Element<Msg> {
        let says = match self.kind {
            DialogKind::BeforeUnload => format!("{} asks whether to leave", self.site),
            _ => format!("{} says", self.site),
        };
        let mut items = vec![label(says).weight(600)];
        let message = if self.kind == DialogKind::BeforeUnload && self.message.is_empty() {
            "Changes you made may not be kept.".to_string()
        } else {
            self.message.clone()
        };
        if !message.is_empty() {
            items.push(label(message).wrap().width(Length::FILL));
        }
        if self.kind == DialogKind::Prompt {
            items.push(field(self.text.clone(), Msg::Text).on_submit(Msg::Ok).autofocus().name("Answer"));
        }
        let ok = match self.kind {
            DialogKind::BeforeUnload => "Leave",
            _ => "OK",
        };
        let mut buttons = Vec::new();
        if self.stop.is_some() {
            buttons.push(
                button(label("Stop Dialogs from This Page")).on_press(Msg::Stop).name("Stop dialogs from this page"),
            );
        }
        buttons.push(space().width(Length::FILL));
        if self.kind != DialogKind::Alert {
            buttons.push(button(label("Cancel")).on_press(Msg::Cancel).name("Cancel"));
        }
        buttons.push(button(label(ok)).look(ButtonLook::Accent).on_press(Msg::Ok).name(ok));
        items.push(row(buttons).spacing(8.0).align(Align::Center).width(Length::FILL));
        panel(column(items).spacing(12.0).width(Length::FILL))
            .padding(Padding::all(20.0))
            .radius(0.0)
            .width(Length::FILL)
    }

    fn update(&mut self, message: Msg, window: &mut Window) {
        match message {
            Msg::Text(t) => self.text = t,
            Msg::Ok => self.answer(true, window),
            Msg::Cancel => self.answer(false, window),
            Msg::Stop => {
                if let Some(s) = &self.stop {
                    s.set(true);
                }
                self.answer(false, window);
            }
        }
    }

    fn close_asked(&mut self, window: &mut Window) -> bool {
        // Closed by its bar: Cancel (an alert's only answer is that it was seen).
        let yes = self.kind == DialogKind::Alert;
        if !self.answered {
            self.answered = true;
            self.web.answer(self.ask, yes, "");
        }
        let _ = window;
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: true,
            min: (380.0, 150.0),
            ..Default::default()
        }
    }

    fn fit_content(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::site_of;

    #[test]
    fn who_asks() {
        assert_eq!(site_of("https://Example.org/a?b"), "example.org");
        assert_eq!(site_of("https://user:pw@shop.example:8443/"), "shop.example:8443");
        assert_eq!(site_of("file:///home/u/a.html"), "A page");
        assert_eq!(site_of("about:blank"), "A page");
    }
}
