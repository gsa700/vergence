//! Edit's window drawn: the strips above the text (notices, read-only,
//! changed on disk, Go to line, the find bar), the text, the status line.
//! The window itself is in main.rs.

use vergence_widgets::edit::Ending;
use vergence_widgets::{
    Align, ButtonLook, Element, Length, Padding, Theme, button, choice, column, field, label, panel, row, rule, space,
    text_area,
};

use crate::{EditWindow, Msg};

impl EditWindow {
    pub(crate) fn on_view(&self, t: &Theme) -> Element<Msg> {
        // The page as drawn now (tinted with the wallpaper, if it is), for the tab in front.
        self.page_drawn.set(Some((t.page.r as u32) << 16 | (t.page.g as u32) << 8 | t.page.b as u32));
        let Some(tab) = self.front_tab() else { return space() };
        // Strips above the text (notices, the find bar), on a shade over the
        // window's ground so its opacity shows through as everywhere else.
        let shade = vergence_scene::Color { a: if t.dark { 20 } else { 14 }, ..t.text };
        let mut parts: Vec<Element<Msg>> = Vec::new();
        let strip = |text: String, dismiss: Option<Msg>| -> Element<Msg> {
            let mut items: Vec<Element<Msg>> = vec![label(text).size(12.0).wrap().width(Length::FILL)];
            if let Some(m) = dismiss {
                items.push(button(label("OK").size(12.0)).padding(Padding::hv(2.0, 10.0)).on_press(m).name("OK"));
            }
            panel(row(items).spacing(8.0).align(Align::Center).width(Length::FILL))
                .padding(Padding::hv(6.0, 12.0))
                .width(Length::FILL)
        };
        if let Some(n) = &self.notice {
            parts.push(strip(n.clone(), Some(Msg::DismissNotice)));
        }
        if let Some(words) = &self.unread {
            parts.push(strip(words.clone(), Some(Msg::DismissUnread)));
        }
        if let Some(words) = self.not_kept_words() {
            parts.push(strip(words, None));
        }
        if let Some(r) = &tab.read_only {
            parts.push(strip(r.clone(), None));
        }
        let ask = |words: String, buttons: Vec<(&str, Msg, bool)>| -> Element<Msg> {
            let mut items: Vec<Element<Msg>> = vec![label(words).size(12.0).wrap().width(Length::FILL)];
            for (text, m, accent) in buttons {
                items.push(
                    button(label(text).size(12.0))
                        .look(if accent { ButtonLook::Accent } else { ButtonLook::Plain })
                        .padding(Padding::hv(2.0, 10.0))
                        .on_press(m)
                        .name(text),
                );
            }
            panel(row(items).spacing(8.0).align(Align::Center).width(Length::FILL))
                .padding(Padding::hv(6.0, 12.0))
                .width(Length::FILL)
        };
        // A save stopped: the file's encoding cannot hold some of the text.
        if let Some((id, c)) = &self.cannot_hold
            && let Some(t) = self.tabs.iter().find(|t| t.id == *id)
        {
            let n = if c.count == 1 { "1 character".to_string() } else { format!("{} characters", grouped(c.count)) };
            parts.push(ask(
                format!(
                    "“{}” is not saved: its encoding, {}, cannot hold {n} (the first on line {}). Save it as UTF-8 instead?",
                    t.name(),
                    t.encoding.name(),
                    grouped(c.first_line)
                ),
                vec![("Cancel", Msg::CannotHoldCancel, false), ("Save as UTF-8", Msg::SaveAsUtf8, true)],
            ));
        }
        // An encoding chosen in the status line: read again in it, or write in it.
        if let Some((id, e)) = &self.choosing_encoding
            && let Some(t) = self.tabs.iter().find(|t| t.id == *id)
        {
            let mut buttons = vec![("Cancel", Msg::EncodingCancel, false)];
            let words = if t.path.is_some() {
                buttons.push(("Reopen", Msg::EncodingReopen, false));
                let lost = if t.modified() { " (its changes here are lost)" } else { "" };
                format!("{}: reopen “{}” as it{lost}, or save it in it from now on?", e.name(), t.name())
            } else {
                format!("Save “{}” in {} when it is saved?", t.name(), e.name())
            };
            buttons.push(("Save in it", Msg::EncodingConvert, true));
            parts.push(ask(words, buttons));
        }
        // A link in the preview to an address outside: opened only on a yes.
        if let Some(u) = &self.asking_link {
            parts.push(ask(
                format!("Open “{u}” in the app for it?"),
                vec![("Cancel", Msg::CancelLink, false), ("Open", Msg::OpenLink, true)],
            ));
        }
        // Changed on disk while it has changes here: which to keep.
        if tab.changed_on_disk {
            parts.push(
                panel(
                    row(vec![
                        label(format!("“{}” changed on disk.", tab.name())).size(12.0).wrap().width(Length::FILL),
                        button(label("Keep mine").size(12.0))
                            .padding(Padding::hv(2.0, 10.0))
                            .on_press(Msg::KeepMine)
                            .name("Keep mine"),
                        button(label("Reload").size(12.0))
                            .look(ButtonLook::Accent)
                            .padding(Padding::hv(2.0, 10.0))
                            .on_press(Msg::Reload)
                            .name("Reload from disk"),
                    ])
                    .spacing(8.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .padding(Padding::hv(6.0, 12.0))
                .width(Length::FILL),
            );
        }
        if let Some(g) = &self.goto {
            parts.push(
                panel(
                    row(vec![
                        label("Go to line").size(12.0),
                        field(g.clone(), Msg::GotoTyped)
                            .placeholder("Line, or line:column")
                            .on_submit(Msg::GotoGo)
                            .key(self.focus_turn)
                            .autofocus()
                            .width(Length::Fixed(200.0))
                            .name("Line"),
                        label(format!("of {}", grouped(tab.doc.borrow().buffer().line_count()))).size(12.0).dim(),
                        space().width(Length::FILL),
                        button(label("×").size(12.0))
                            .look(ButtonLook::Plain)
                            .padding(Padding::hv(2.0, 8.0))
                            .on_press(Msg::GotoClose)
                            .name("Close"),
                    ])
                    .spacing(8.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .padding(Padding::hv(6.0, 12.0))
                .width(Length::FILL),
            );
        }
        if let Some(f) = &self.find {
            parts.push(self.find_bar(f, t));
        }
        // With strips, they go under the server's bar (padding is a panel's,
        // not a column's) and the text below them; without, the text itself
        // starts under the bar and scrolls up beneath it, frosted, as the
        // terminal's does (the text area keeps its first line below the bar).
        let mut all: Vec<Element<Msg>> = Vec::new();
        // Room under the server's bar for a preview when nothing above pushes it down.
        let under = if parts.is_empty() { t.top } else { 0.0 };
        if !parts.is_empty() {
            all.push(
                panel(column(std::mem::take(&mut parts)).spacing(1.0).width(Length::FILL))
                    .color(shade)
                    .padding(Padding { top: t.top, ..Padding::default() })
                    .radius(0.0)
                    .width(Length::FILL),
            );
        }
        // The area's id changes with focus_turn, so it takes the keyboard back
        // when the find bar closes (its state is the document's, not the id's).
        let area =
            text_area(&tab.doc).key((self.focus_turn << 32) | tab.id as u64).on_change(Msg::Changed).name(tab.name());
        let area = if self.find.is_none() && self.goto.is_none() { area.autofocus() } else { area };
        all.push(if self.preview_shown() { self.with_preview(area, tab, under) } else { area });
        // The status line: where the caret is, how Tab indents, the line endings.
        let d = tab.doc.borrow();
        let (l, c) = d.line_column();
        let (a, b) = d.selection();
        // The address of the preview's link under the pointer, where it goes.
        let first = match (&self.hovered_link, self.preview_shown()) {
            (Some(a), true) => label(a.clone()).size(12.0).dim().elide().width(Length::FILL).name("Link address"),
            _ => space().width(Length::FILL),
        };
        let mut status: Vec<Element<Msg>> = vec![first];
        // Words: a word count in the status line (see editor milestone 1).
        let words = grouped(d.word_count());
        status.push(
            label(if a != b {
                format!("{} of {words} words", grouped(d.selected_words()))
            } else {
                format!("{words} words")
            })
            .size(12.0)
            .dim(),
        );
        if a != b {
            let n = d.selected_text().chars().count();
            status.push(label(format!("{} characters selected", grouped(n))).size(12.0).dim());
        }
        status.push(label(format!("Line {l}, Column {c}")).size(12.0).dim());
        let o = d.options();
        let indent = if o.spaces { format!("Spaces: {}", o.tab_width) } else { format!("Tab width: {}", o.tab_width) };
        let ending = if d.buffer().ending() == Ending::CrLf { "CRLF" } else { "LF" };
        let small = |text: String, m: Msg, name: &str| -> Element<Msg> {
            button(label(text).size(12.0).dim())
                .look(ButtonLook::Plain)
                .padding(Padding::hv(1.0, 6.0))
                .on_press(m)
                .name(name)
        };
        // Indentation: what Tab inserts, the tab width, converting the file's.
        let choices: Vec<String> = INDENT_CHOICES.iter().map(|s| s.to_string()).collect();
        status.push(choice(choices, None, Msg::Indent).placeholder(&indent).name("Indentation"));
        status.push(small(ending.into(), Msg::ToggleEnding, "Line endings"));
        // Markdown: its preview on or off (as View > Markdown preview).
        if crate::preview::is_markdown(tab) {
            let words = if tab.preview { "Hide preview" } else { "Preview" };
            status.push(small(words.into(), Msg::PreviewToggle, "Markdown preview"));
        }
        // The language: a list to choose another (as View > Language).
        let mut names = vec!["Plain Text".to_string()];
        names.extend(vergence_syntax::languages().iter().map(|l| l.name.clone()));
        let at = tab.lang.map_or(0, |l| l.0 as usize + 1);
        status.push(choice(names, Some(at), Msg::Language).name("Language"));
        // The encoding: a list to reopen or save in another.
        let names: Vec<String> = crate::encoding::ALL.iter().map(|e| e.short().to_string()).collect();
        let at = crate::encoding::ALL.iter().position(|e| *e == tab.encoding);
        status.push(choice(names, at, Msg::Encoding).name("Encoding"));
        all.push(rule());
        all.push(
            panel(row(status).spacing(14.0).align(Align::Center).width(Length::FILL))
                .radius(0.0)
                .padding(Padding { top: 3.0, bottom: 3.0, left: 12.0, right: 12.0 })
                .width(Length::FILL),
        );
        column(all).width(Length::FILL).height(Length::FILL)
    }
}

/// The status line's indentation menu, in order (Msg::Indent's numbers).
pub(crate) const INDENT_CHOICES: [&str; 7] = [
    "Indent with spaces",
    "Indent with tabs",
    "Tab width 2",
    "Tab width 4",
    "Tab width 8",
    "Convert to spaces",
    "Convert to tabs",
];

/// 1234567 as "1,234,567".
pub(crate) fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}
