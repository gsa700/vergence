// The Welcome window (`vergence-settings --welcome`), which the live image opens
// with its session: the time zone, the keyboard and Wi-Fi, each a row that opens
// the page Settings has for it, without the sidebar. A program of its own beside
// Settings, neither handing over to the other (single.rs) nor keeping its place.

use super::*;
use vergence_types::zone;

impl App {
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
        let city = zone::current().map_or("Not known".to_string(), |n| zone::city(&n));
        let mut rows = vec![
            setting(&city, "Time zone", change(Page::TimeZones, "Change the time zone")),
            setting(
                &keyboard::layout_name(),
                "Keyboard layout",
                row(vec![
                    field(&self.key_test, Message::KeyTest)
                        .placeholder("Try it here")
                        .width(Length::Fixed(150.0))
                        .name("Try the keyboard"),
                    change(Page::KeyboardLayouts, "Change the keyboard layout"),
                ])
                .spacing(8.0)
                .align(Align::Center),
            ),
        ];
        if self.has_wifi() {
            let button = match self.wifi_connected() {
                Some(_) => change(Page::WiFi, "Change the Wi-Fi network"),
                None => {
                    button(label("Choose\u{2026}")).on_press(Message::Go(Page::WiFi)).name("Choose a Wi-Fi network")
                }
            };
            rows.push(setting(&self.wifi_words(), "Wi-Fi", button));
        }
        self.page_layout(
            "Welcome to Vergence",
            "Vergence is running from the USB stick. Nothing here is kept after a restart, and the disks in this computer are left alone unless you open them yourself.",
            vec![
                self.group(None, rows),
                self.status_line(),
                row(vec![
                    label("All of this is in Settings too.").size(11.0).dim().width(Length::FILL),
                    button(label("Try Vergence"))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(6.0, 18.0))
                        .on_press(Message::TryVergence)
                        .name("Try Vergence"),
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
            ],
        )
    }
}
