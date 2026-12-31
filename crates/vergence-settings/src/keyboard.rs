//! The Keyboard page (Page::Keyboard): key repeat, the special keys and
//! spelling (desktop.toml [keyboard], [text]).
//! The app's skeleton (the Program impl, the page list and routing, shared
//! state and helpers) is in main.rs.

use super::*;
use vergence_dm::keyboard::{Choice, LAYOUTS};

/// Key repeat as GNOME's defaults have it (the server's too): after 500 ms, 30 a second.
pub(crate) const REPEAT_DELAY: i64 = 500;
pub(crate) const REPEAT_RATE: i64 = 30;

/// What Caps Lock does, as the page names it and desktop.toml keeps it (the
/// server turns it into an xkb option, settings.rs).
const CAPS_LOCK: [(&str, &str); 6] = [
    ("Caps Lock", "caps"),
    ("Off", "off"),
    ("Ctrl", "ctrl"),
    ("Escape", "escape"),
    ("Backspace", "backspace"),
    ("Hand (hold)", "hand"),
];
/// The Compose key: pressed, then two keys, types a letter the keyboard has
/// no key for (e then ' for é).
const COMPOSE: [(&str, &str); 4] =
    [("None", "none"), ("Right Alt", "right-alt"), ("Menu", "menu"), ("Right Ctrl", "right-ctrl")];

fn keyboard_text(d: &toml::Table, k: &str) -> String {
    d.get("keyboard").and_then(|a| a.get(k)).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

fn keyboard_bool(d: &toml::Table, k: &str) -> bool {
    d.get("keyboard").and_then(|a| a.get(k)).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Which of `list` desktop.toml names (the first, the usual one, if none).
fn chosen(list: &[(&str, &str)], kept: &str) -> usize {
    list.iter().position(|(_, k)| *k == kept).unwrap_or(0)
}

/// The sequences as tiles: the character large, its keys under it; a click copies it.
fn chosen_layout() -> Option<&'static Choice> {
    let now = vergence_dm::keyboard::system().unwrap_or_default();
    // Where the system says nothing the keyboard is xkb's default.
    let layout = if now.layout.is_empty() { "us" } else { now.layout.as_str() };
    vergence_dm::keyboard::offered(layout, &now.variant)
}

/// The computer's layout in words; one set by hand that is not offered, as its files say it.
fn layout_name() -> String {
    match chosen_layout() {
        Some(c) => c.name.into(),
        None => {
            let l = vergence_dm::keyboard::system().unwrap_or_default();
            format!("{} {}", l.layout, l.variant).trim_end().to_string()
        }
    }
}

fn layout_rows(list: Vec<usize>) -> Element<Message> {
    const ROW: f32 = 36.0;
    let current = chosen_layout();
    vergence_widgets::grid(
        list.len(),
        |w| (1, w, ROW),
        0.0,
        4.0,
        move |n, width| {
            let c = &LAYOUTS[list[n]];
            let now = current == Some(c);
            let mut line = vec![label(c.name).width(Length::FILL)];
            if now {
                line.push(label("Now").dim());
            }
            button(row(line).align(Align::Center).width(Length::FILL))
                .on_press(Message::KeyboardLayout(list[n]))
                .name(format!("{}{}", c.name, if now { ", chosen now" } else { "" }))
                .width(Length::Fixed(width))
                .height(Length::Fixed(ROW))
        },
    )
}

fn compose_grid(list: Vec<compose::Sequence>, key: Option<String>) -> Element<Message> {
    const CELL: f32 = 92.0;
    const GAP: f32 = 6.0;
    let count = list.len();
    vergence_widgets::grid(
        count,
        |w| {
            let columns = (((w + GAP) / (CELL + GAP)).floor() as usize).max(1);
            (columns, (w - GAP * (columns as f32 - 1.0)) / columns as f32, 64.0)
        },
        GAP,
        GAP,
        move |i, width| {
            let s = &list[i];
            let keys = s.keys.join("  ");
            let said = match &key {
                Some(k) => format!("{}: {k}, then {}", s.text, s.keys.join(" ")),
                None => format!("{}: Compose, then {}", s.text, s.keys.join(" ")),
            };
            button(
                column(vec![label(s.text.clone()).size(22.0), label(keys).size(11.0).dim()])
                    .spacing(2.0)
                    .align(Align::Center)
                    .width(Length::FILL),
            )
            .on_press(Message::ComposeCopy(s.text.clone()))
            .name(&said)
            .width(Length::Fixed(width))
            .height(Length::Fixed(64.0))
        },
    )
}

pub(crate) fn keyboard_int(d: &toml::Table, k: &str, default: i64) -> i64 {
    d.get("keyboard").and_then(|a| a.get(k)).and_then(|v| v.as_integer()).unwrap_or(default)
}

impl App {
    fn save_keyboard(&mut self, f: impl FnOnce(&mut toml::Table)) {
        self.save_table("keyboard", f);
    }

    pub(crate) fn keyboard(&self) -> Element<Message> {
        let on = self.desktop.get("keyboard").and_then(|a| a.get("repeat")).and_then(|v| v.as_bool()).unwrap_or(true);
        let value = |s: String| label(s).width(Length::Fixed(72.0)).align(Align::End);
        let delay = row(vec![
            slider(150.0, 1000.0, self.repeat_delay, Message::RepeatDelay)
                .step(10.0)
                .on_release(Message::RepeatDone)
                .width(Length::Fixed(220.0))
                .name("Delay"),
            value(format!("{:.0} ms", self.repeat_delay)),
        ])
        .spacing(8.0)
        .align(Align::Center);
        let rate = row(vec![
            slider(5.0, 60.0, self.repeat_rate, Message::RepeatRate)
                .step(1.0)
                .on_release(Message::RepeatDone)
                .width(Length::Fixed(220.0))
                .name("Speed"),
            value(format!("{:.0} a second", self.repeat_rate)),
        ])
        .spacing(8.0)
        .align(Align::Center);
        let mut rows = vec![setting(
            "Key repeat",
            "Holding a key down types it again and again.",
            switch(on, Message::Repeat).name("Key repeat"),
        )];
        if on {
            rows.push(setting(
                "Delay",
                "How long a key is held before it repeats. Longer: fewer doubled letters.",
                delay,
            ));
            rows.push(setting("Speed", "How fast it repeats once it starts.", rate));
        }
        let names = |list: &[(&str, &str)]| list.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>();
        let d = &self.desktop;
        let special = vec![
            setting(
                "Caps Lock",
                "What the Caps Lock key does: its own job, nothing at all, or another key's. Hand: while it is held, a drag moves the page in Navigate and Reader.",
                choice(names(&CAPS_LOCK), Some(chosen(&CAPS_LOCK, &keyboard_text(d, "caps-lock"))), Message::CapsLock)
                    .width(Length::Fixed(180.0))
                    .name("Caps Lock"),
            ),
            setting(
                "Compose key",
                "Pressed, then two keys, it types a letter the keyboard has no key for: e then ' for é, - then - then - for —.",
                row(vec![
                    button(label("Show Sequences\u{2026}"))
                        .on_press(Message::Go(Page::ComposeSequences))
                        .name("Show Compose sequences"),
                    choice(names(&COMPOSE), Some(chosen(&COMPOSE, &keyboard_text(d, "compose"))), Message::Compose)
                        .width(Length::Fixed(180.0))
                        .name("Compose key"),
                ])
                .spacing(8.0)
                .align(Align::Center),
            ),
            setting(
                "Swap Ctrl and Alt",
                "The left Ctrl and Alt keys trade places.",
                switch(keyboard_bool(d, "swap-ctrl-alt"), Message::SwapCtrlAlt).name("Swap Ctrl and Alt"),
            ),
            setting(
                "Swap Alt and Super",
                "Alt and the Super (Windows or Command) key trade places, as on a Mac keyboard.",
                switch(keyboard_bool(d, "swap-alt-super"), Message::SwapAltSuper).name("Swap Alt and Super"),
            ),
            setting(
                "Num Lock on at the start",
                "Each session starts with Num Lock on, so the number keys type numbers.",
                switch(keyboard_bool(d, "num-lock"), Message::NumLock).name("Num Lock on at the start"),
            ),
        ];
        self.page_layout(
            "Keyboard",
            "Layout, key repeat, special keys and spelling for every app. Changes apply at once.",
            vec![
                self.group(Some("Layout"), vec![setting(
                    &layout_name(),
                    "What each key types: here, at the login screen and on text consoles. The same for everyone who uses this computer.",
                    button(label("Change\u{2026}"))
                        .on_press(Message::Go(Page::KeyboardLayouts))
                        .name("Change the keyboard layout"),
                )]),
                self.group(Some("Key repeat"), rows),
                self.group(Some("Special keys"), special),
                self.group(Some("Try it"), vec![setting("Test", "Hold a key down here.", field(&self.key_test, Message::KeyTest).placeholder("Type here").width(Length::Fixed(260.0)).name("Test"))]),
                self.group(Some("Spelling"), vec![setting(
                    "Check spelling",
                    "In every Vergence app: words spelled wrong are underlined in red, and a right click on one gives suggestions. Each app's settings can choose otherwise. American English.",
                    switch(self.desktop.get("text").and_then(|a| a.get("spellcheck")).and_then(|v| v.as_bool()).unwrap_or(true), Message::Spellcheck).name("Check spelling"),
                )]),
                self.advanced("keyboard", self.devices_of(InputKind::Keyboard)),
                self.status_line(),
            ],
        )
    }

    /// The keyboard layouts: a search, and a click chooses.
    pub(crate) fn layouts_page(&self) -> Element<Message> {
        let back = row(vec![
            button(label("\u{2039} Keyboard").size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(Message::Go(Page::Keyboard))
                .name("Back to Keyboard"),
            space().width(Length::FILL),
        ])
        .width(Length::FILL);
        let mut items = vec![
            back,
            field(&self.layout_search, Message::LayoutSearch)
                .placeholder("Search: a language or a country")
                .search()
                .width(Length::FILL)
                .name("Search keyboard layouts"),
        ];
        if !self.status.is_empty() {
            items.push(self.status_line());
        }
        let asked = self.layout_search.to_lowercase();
        let found: Vec<usize> = (0..LAYOUTS.len())
            .filter(|i| {
                let name = LAYOUTS[*i].name.to_lowercase();
                asked.split_whitespace().all(|a| {
                    name.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(a.trim_matches(['(', ')', ','])))
                })
            })
            .collect();
        if found.is_empty() {
            items.push(
                label("No layout matches. Those for other scripts, as Greek or Russian, are not offered yet.")
                    .wrap()
                    .dim(),
            );
        } else {
            items.push(layout_rows(found));
        }
        self.page_layout(
            "Keyboard layout",
            &format!("Set to {} now. Try a new one in the Test field on the Keyboard page.", layout_name()),
            items,
        )
    }

    fn choose_layout(&mut self, i: usize) {
        let Some(c) = LAYOUTS.get(i) else { return };
        if chosen_layout() == Some(c) {
            return self.open(Page::Keyboard);
        }
        self.status = "Waiting for your answer at the prompt\u{2026}".into();
        let mail = self.mail.clone();
        let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
            let mut words = vec!["keyboard-layout.set", c.layout];
            words.extend(Some(c.variant).filter(|v| !v.is_empty()));
            mail.send(Message::LayoutSet(vergence_dm::elevate::request(&words)));
        });
    }

    /// The Compose key's sequences (Keyboard > Show Sequences…): each as it
    /// is typed with the key chosen, by group, the common ones until a search
    /// reaches the rest; a click copies the character.
    pub(crate) fn compose_page(&self) -> Element<Message> {
        let key = COMPOSE
            .iter()
            .find(|(_, k)| *k == keyboard_text(&self.desktop, "compose"))
            .filter(|(_, k)| *k != "none")
            .map(|(n, _)| n.to_string());
        let back = row(vec![
            button(label("\u{2039} Keyboard").size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(Message::Go(Page::Keyboard))
                .name("Back to Keyboard"),
            space().width(Length::FILL),
        ])
        .width(Length::FILL);
        let how = match &key {
            Some(k) => format!("Press {k}, let go, then the keys shown: the character is typed. Click one to copy it."),
            None => "Choose a Compose key on the Keyboard page to type these. Click one to copy it.".to_string(),
        };
        let all = self.compose.clone().unwrap_or_default();
        let mut items = vec![
            back,
            label(how).wrap().width(Length::FILL),
            field(&self.compose_search, Message::ComposeSearch)
                .placeholder("Search: a name (euro, acute), the keys (o c), or the character")
                .search()
                .width(Length::FILL)
                .name("Search Compose sequences"),
        ];
        if let Some(t) = &self.compose_copied {
            items.push(label(format!("Copied {t} to the clipboard.")).dim());
        }
        if all.is_empty() {
            items.push(
                label("This computer has no compose table for its language, so the Compose key types nothing here.")
                    .wrap()
                    .dim(),
            );
        }
        let searching = !self.compose_search.trim().is_empty();
        let mut found = 0;
        for group in compose::Group::ALL {
            let list: Vec<compose::Sequence> = all
                .iter()
                .filter(|s| compose::group_of(&s.text) == group)
                .filter(|s| if searching { compose::matches(s, &self.compose_search) } else { compose::common(s) })
                .cloned()
                .collect();
            if list.is_empty() {
                continue;
            }
            found += list.len();
            items.push(self.group(Some(group.title()), vec![compose_grid(list, key.clone())]));
        }
        if searching && found == 0 && !all.is_empty() {
            items.push(label("No sequence matches.").dim());
        }
        self.page_layout(
            "Compose sequences",
            "Letters and signs the keyboard has no key for, from this computer's compose table.",
            items,
        )
    }

    /// This page's messages, as main.rs's handle routes them here.
    pub(crate) fn keyboard_message(&mut self, m: Message) {
        match m {
            Message::Spellcheck(on) => self.save_table("text", |t| {
                t.insert("spellcheck".into(), on.into());
            }),
            Message::Repeat(on) => self.save_keyboard(|t| {
                t.insert("repeat".into(), on.into());
            }),
            Message::RepeatDelay(v) => self.repeat_delay = v,
            Message::RepeatRate(v) => self.repeat_rate = v,
            Message::RepeatDone => {
                let (delay, rate) = (self.repeat_delay.round() as i64, self.repeat_rate.round() as i64);
                self.save_keyboard(|t| {
                    t.insert("repeat-delay".into(), delay.into());
                    t.insert("repeat-rate".into(), rate.into());
                });
            }
            Message::KeyTest(t) => self.key_test = t,
            Message::ComposeSearch(q) => {
                self.compose_search = q;
                self.compose_copied = None;
            }
            Message::LayoutSearch(q) => self.layout_search = q,
            Message::KeyboardLayout(i) => self.choose_layout(i),
            Message::LayoutSet(Ok(_)) => {
                self.layout_search.clear();
                if self.page == Page::KeyboardLayouts {
                    self.open(Page::Keyboard);
                }
                // Before a password is typed blind with it.
                self.status = "Done. Try the new layout in the Test field, your password's letters too.".into();
            }
            Message::LayoutSet(Err(why)) => self.status = format!("Not changed: {why}."),
            Message::ComposeCopy(text) => self.compose_copied = Some(text),
            Message::CapsLock(i) => {
                let kept = CAPS_LOCK.get(i).map_or("caps", |(_, k)| k);
                self.save_keyboard(|t| {
                    t.insert("caps-lock".into(), kept.into());
                });
            }
            Message::Compose(i) => {
                let kept = COMPOSE.get(i).map_or("none", |(_, k)| k);
                self.save_keyboard(|t| {
                    t.insert("compose".into(), kept.into());
                });
            }
            Message::SwapCtrlAlt(on) => self.save_keyboard(|t| {
                t.insert("swap-ctrl-alt".into(), on.into());
            }),
            Message::SwapAltSuper(on) => self.save_keyboard(|t| {
                t.insert("swap-alt-super".into(), on.into());
            }),
            Message::NumLock(on) => self.save_keyboard(|t| {
                t.insert("num-lock".into(), on.into());
            }),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CAPS_LOCK, COMPOSE, chosen};

    #[test]
    fn a_choice_is_found_by_what_is_kept() {
        assert_eq!(chosen(&CAPS_LOCK, "ctrl"), 2);
        assert_eq!(chosen(&CAPS_LOCK, ""), 0, "nothing kept: Caps Lock as it is");
        assert_eq!(chosen(&COMPOSE, "right-alt"), 1);
        assert_eq!(chosen(&COMPOSE, "something else"), 0);
        // The first of each is the keyboard as it comes.
        assert_eq!((CAPS_LOCK[0].1, COMPOSE[0].1), ("caps", "none"));
    }
}
