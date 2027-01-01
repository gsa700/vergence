// The Welcome window (`vergence-settings --welcome`), which the live image opens
// with its session: the time zone, the keyboard and Wi-Fi, each a row that opens
// the page Settings has for it, without the sidebar. A program of its own beside
// Settings, neither handing over to the other (single.rs) nor keeping its place.

use super::*;
use vergence_types::zone;

/// The installer's window, where it has something to do: in a session from the
/// live image. An installed system has the program too, and no use for it.
pub(crate) fn installer() -> Option<std::path::PathBuf> {
    let p = std::env::current_exe().ok()?.with_file_name("vergence-installer");
    (vergence_dm::sys::live_session() && p.is_file()).then_some(p)
}

impl App {
    /// Opens it by the server, which knows then that the person asked for the
    /// window and gives it the keyboard; started from here it would open behind
    /// this one's keys, and Return pressed again would open another.
    pub(crate) fn open_installer(&mut self) {
        let Some(program) = &self.installer else { return };
        if let Ok(mut bus) = vergence_protocol::Client::connect("vergence-settings-welcome")
            && let Ok(ServerMsg::Done { .. }) = bus.request(|serial| ClientMsg::Open {
                serial,
                items: vec![],
                app: "vergence-installer.desktop".into(),
            })
        {
            return;
        }
        if let Err(e) = std::process::Command::new(program).spawn() {
            self.status = vergence_widgets::words::not_started("The installer", &e);
        }
    }

    /// The page a finished choice goes back to: Welcome in its window, else `p`.
    pub(crate) fn back_page(&self, p: Page) -> Page {
        if self.welcome && matches!(p, Page::DateTime | Page::Keyboard) { Page::Welcome } else { p }
    }

    /// The way back at a sub-page's top: to Welcome in its window, else to `name`.
    pub(crate) fn back_row(&self, name: &str, p: Page) -> Element<Message> {
        let (name, p) = if self.welcome { ("Welcome", Page::Welcome) } else { (name, p) };
        row(vec![
            button(label(format!("\u{2039} {name}")).size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(Message::Go(p))
                .name(&format!("Back to {name}")),
            space().width(Length::FILL),
        ])
        .width(Length::FILL)
    }

    pub(crate) fn welcome_page(&self) -> Element<Message> {
        let change = |p: Page, what: &str| button(label("Change\u{2026}")).on_press(Message::Go(p)).name(what);
        let city = zone::current().map_or("not known".to_string(), |n| zone::city(&n));
        let mut rows = vec![
            setting(
                &format!("Time zone: {city}"),
                "Set this first. With the wrong one the clock and the times of your files are off, and some websites fail: a YouTube video can stop partway.",
                change(Page::TimeZones, "Change the time zone"),
            ),
            setting(
                &format!("Keyboard: {}", keyboard::layout_name()),
                "With the wrong layout some keys type something else than what is printed on them. You would not see it in a password, which would only be refused. Try the letters and signs you use.",
                column(vec![
                    change(Page::KeyboardLayouts, "Change the keyboard layout"),
                    field(&self.key_test, Message::KeyTest)
                        .placeholder("Try it here")
                        .width(Length::Fixed(150.0))
                        .name("Try the keyboard"),
                ])
                .spacing(6.0)
                .align(Align::End),
            ),
        ];
        if self.has_wifi() {
            let button = match self.wifi_connected() {
                Some(_) => change(Page::WiFi, "Change the Wi-Fi network"),
                None => {
                    button(label("Choose\u{2026}")).on_press(Message::Go(Page::WiFi)).name("Choose a Wi-Fi network")
                }
            };
            rows.push(setting(
                &format!("Wi-Fi: {}", self.wifi_words()),
                "Without a network, by Wi-Fi or a cable, Navigate opens no websites, and a computer whose clock is off is not set right.",
                button,
            ));
        }
        let installs = self.installer.is_some();
        let mut last =
            vec![label("You can change all of this later in Settings.").size(11.0).dim().wrap().width(Length::FILL)];
        if installs {
            last.push(
                button(label("Install Vergence\u{2026}"))
                    .padding(Padding::hv(6.0, 18.0))
                    .on_press(Message::InstallVergence)
                    .name("Install Vergence"),
            );
        }
        last.push(
            button(label("Try Vergence"))
                .look(ButtonLook::Accent)
                .padding(Padding::hv(6.0, 18.0))
                .on_press(Message::TryVergence)
                .name("Try Vergence"),
        );
        let head = row(vec![
            about::logo_mark(52.0),
            column(vec![
                label("Welcome to Vergence").size(24.0).weight(600),
                label("A minute here, and the rest works as it should.").dim(),
            ])
            .spacing(2.0)
            .width(Length::FILL),
        ])
        .spacing(16.0)
        .align(Align::Center)
        .width(Length::FILL);
        self.page_layout_headed(
            "Welcome to Vergence",
            Some(head),
            if installs {
                "Vergence is running from the USB stick, so look around as you like. Nothing you do here is kept after a restart, and the disks in this computer are left alone unless you open them yourself or install Vergence on one."
            } else {
                "Vergence is running from the USB stick, so look around as you like. Nothing you do here is kept after a restart, and the disks in this computer are left alone unless you open them yourself."
            },
            vec![
                self.group(None, rows),
                self.status_line(),
                row(last).spacing(12.0).align(Align::Center).width(Length::FILL),
            ],
        )
    }
}
