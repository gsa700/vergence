// The Date & Time page: what the clock tile's click opens. How the dock's
// clock shows the time: desktop.toml [clock] 24-hour (default off) and date
// (default on); the server's clock tile reads the same keys. And the
// computer's time zone, chosen from the system's list on a sub-page: set by
// vdm after its prompt (time-zone.set), for it is the same for everyone here.

use super::*;
use vergence_types::zone;

fn table(d: &toml::Table) -> Option<&toml::Table> {
    d.get("clock").and_then(|n| n.as_table())
}

/// `[clock]` 24-hour and date, with their defaults (12-hour, the date on).
pub fn clock_look(d: &toml::Table) -> (bool, bool) {
    let t = table(d);
    let get = |k: &str, or: bool| t.and_then(|t| t.get(k)).and_then(|v| v.as_bool()).unwrap_or(or);
    (get("24-hour", false), get("date", true))
}

#[derive(Clone, Debug)]
pub enum ClockMsg {
    TwentyFour(bool),
    Date(bool),
    ZoneSearch(String),
    /// A zone chosen, by its name.
    Zone(String),
    ZoneSet(Result<String, String>),
}

impl App {
    pub fn clock_message(&mut self, m: ClockMsg) {
        let (key, on) = match m {
            ClockMsg::TwentyFour(on) => ("24-hour", on),
            ClockMsg::Date(on) => ("date", on),
            ClockMsg::ZoneSearch(q) => {
                self.zone_search = q;
                return;
            }
            ClockMsg::Zone(name) => return self.choose_zone(name),
            ClockMsg::ZoneSet(r) => {
                match r {
                    Ok(_) => {
                        // Back to the page that shows it.
                        self.zone_search.clear();
                        if self.page == Page::TimeZones {
                            self.open(Page::DateTime);
                        }
                        self.status = "Done. Programs that are not Vergence's own, and pages open in Navigate, \
                                       follow when they are started again."
                            .into();
                    }
                    Err(why) => self.status = format!("Not changed: {why}."),
                }
                return;
            }
        };
        self.save_table("clock", |t| {
            t.insert(key.into(), on.into());
        });
    }

    fn choose_zone(&mut self, name: String) {
        if zone::current().as_deref() == Some(name.as_str()) {
            return self.open(Page::DateTime);
        }
        self.status = "Waiting for your answer at the prompt\u{2026}".into();
        let mail = self.mail.clone();
        let _ = std::thread::Builder::new().name("elevate".into()).spawn(move || {
            let r = vergence_dm::elevate::request(&["time-zone.set", &name]);
            mail.send(Message::Clock(ClockMsg::ZoneSet(r)));
        });
    }

    pub fn datetime_page(&self) -> Element<Message> {
        let (h24, date) = clock_look(&self.desktop);
        let (city, name) = match zone::current() {
            Some(name) => (zone::city(&name), format!("{name}. The same for everyone who uses this computer.")),
            None => ("Not known".into(), "The system does not say which it keeps.".to_string()),
        };
        self.page_layout(
            "Date & Time",
            "The clock on the dock, and the time zone this computer keeps.",
            vec![
                self.group(
                    Some("The dock's clock"),
                    vec![
                        setting(
                            "24-hour clock",
                            if h24 { "18:42" } else { "6:42, with AM or PM in its card" },
                            switch(h24, |on| Message::Clock(ClockMsg::TwentyFour(on))).name("24-hour clock"),
                        ),
                        setting(
                            "Show the date",
                            "The day under the time, as \"Mon 16\".",
                            switch(date, |on| Message::Clock(ClockMsg::Date(on))).name("Show the date"),
                        ),
                    ],
                ),
                self.group(
                    Some("Time zone"),
                    vec![setting(
                        &city,
                        &name,
                        button(label("Change\u{2026}"))
                            .on_press(Message::Go(Page::TimeZones))
                            .name("Change the time zone"),
                    )],
                ),
                self.status_line(),
            ],
        )
    }

    /// The time zones, by city: a search, and a click chooses.
    pub fn zones_page(&self) -> Element<Message> {
        let back = row(vec![
            button(label("\u{2039} Date & Time").size(12.0))
                .padding(Padding::hv(4.0, 12.0))
                .on_press(Message::Go(Page::DateTime))
                .name("Back to Date & Time"),
            space().width(Length::FILL),
        ])
        .width(Length::FILL);
        let current = zone::current();
        let all = self.zones.clone().unwrap_or_default();
        let found: Vec<zone::Zone> = all.iter().filter(|z| z.matches(&self.zone_search)).cloned().collect();
        let mut items = vec![
            back,
            field(&self.zone_search, |q| Message::Clock(ClockMsg::ZoneSearch(q)))
                .placeholder("Search: a city or a country")
                .search()
                .width(Length::FILL)
                .name("Search time zones"),
        ];
        // Above the list: below it, it would be out of sight.
        if !self.status.is_empty() {
            items.push(self.status_line());
        }
        if all.is_empty() {
            items.push(label("This system has no list of time zones.").dim());
        } else if found.is_empty() {
            items.push(label("No city matches. Try a larger one in the same time zone, or the country.").wrap().dim());
        } else {
            items.push(zone_rows(found, current.clone()));
        }
        let now = match &current {
            Some(name) => format!("Set to {} now. ", zone::city(name)),
            None => String::new(),
        };
        self.page_layout("Time zone", &format!("{now}Choose the city nearest you that keeps the same time."), items)
    }
}

/// One row a zone; only those in view are built.
fn zone_rows(list: Vec<zone::Zone>, current: Option<String>) -> Element<Message> {
    const ROW: f32 = 44.0;
    vergence_widgets::grid(
        list.len(),
        |w| (1, w, ROW),
        0.0,
        4.0,
        move |i, width| {
            let z = &list[i];
            let chosen = current.as_deref() == Some(z.name.as_str());
            let mut line = vec![
                column(vec![label(z.city.clone()), label(z.place.clone()).size(11.0).dim()])
                    .spacing(2.0)
                    .width(Length::FILL),
            ];
            if chosen {
                line.push(label("Now").dim());
            }
            button(row(line).align(Align::Center).width(Length::FILL))
                .on_press(Message::Clock(ClockMsg::Zone(z.name.clone())))
                .name(format!("{}, {}{}", z.city, z.place, if chosen { ", chosen now" } else { "" }))
                .width(Length::Fixed(width))
                .height(Length::Fixed(ROW))
        },
    )
}
