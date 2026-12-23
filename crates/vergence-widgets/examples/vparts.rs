//! The toolkit's parts for the uniformity pass, one window to look at them
//! in light and dark: chips, key caps, monospace labels, the Selected row
//! beside Chosen and Plain, the divider both ways, and the ask dialog.
//! `cargo run --release -p vergence-widgets --example vparts`.
//!
//! `--bar-row [tabs|title]`: the window's bar as one row (title bar
//! milestone 1), back and forward before three tabs (or the title), a
//! text button and an icon after; what was last pressed in it is written
//! in the window ("Pressed: …"), for the display suite to read.
//! `--bar-named [views|steps]`: the program's name in the bar, three views
//! to choose beside it, or the second of three steps, and a note at the far
//! end (bus v72).
//! `--bar-hidden`: the window draws under its bar and asks for the row
//! hidden (bus v66), as a player whose controls have faded; "Whole screen"
//! takes it to the whole screen, its bar kept over the picture's top.
//! `--bar-tools`: a viewer's tools in the row beside the title (bus v67):
//! Previous, Next | Zoom out, Zoom in, Fit, Actual size | Turn left, Turn
//! right, Crop | Open, the toolbar's icons; Fit and Crop are toggles, Next
//! cannot be used.
//! `--bar-centered`: the same tools centered on the window as one group,
//! no title, Open after them, the row 44 points tall (bus v68); with
//! `--bar-hidden` too, drawn under its row as a viewer.
//! `--bar-hidden-whole`: as `--bar-hidden`, but the row asked hidden only
//! in the whole screen (in a window its bar shows): a viewer's way.
//! `--gestures`: what the window was last told of a trackpad's pinch
//! (bus v69) is written in it ("Pinch: …"), for the display suite to read.
//! `--strip`: a strip of 30 thumbnails along the window's foot that scrolls
//! sideways (Close-Up's, for several pictures), the one shown marked and
//! kept in sight; "Last picture" marks the last.

use vergence_ui::{BarButton, BarIcon, BarTab, GesturePhase, Input, TabEvent};
use vergence_widgets::toolbar::Icon;
use vergence_widgets::{
    Align, Axis, BarRow, ButtonLook, Chip, Divide, Element, Length, Padding, Program, Pull, Pulled, Theme, Window, ask,
    button, chip, column, divider, key_cap, label, panel, row, run, scroll, space, window,
};

#[derive(Debug, Clone)]
enum Msg {
    Pick(usize),
    Side(Divide),
    Stack(Divide),
    Ask,
    /// Into the whole screen or back (`--bar-hidden`).
    Whole,
    /// The strip's picture shown (`--strip`).
    Show(usize),
}

/// The timer that asks the row hidden, in the whole screen (`--bar-hidden-whole`).
const HIDE_TIMER: u64 = 1;

/// How many thumbnails the strip holds (`--strip`).
const STRIP: usize = 30;

struct Parts {
    /// The program's name in the bar, with views or steps (`--bar-named`).
    named: Option<bool>,
    /// The bar as a row, with tabs or the title (`--bar-row`).
    row: Option<bool>,
    /// The row asked hidden, the window drawn under it (`--bar-hidden`).
    hidden: bool,
    /// Drawn under it, asked hidden only in the whole screen (`--bar-hidden-whole`),
    /// a moment after it is there (`hide_now`): the order a viewer's asking
    /// may come in, after the server has stopped drawing its bar.
    hidden_whole: bool,
    hide_now: bool,
    /// In the whole screen (`--bar-hidden`'s "Whole screen").
    whole: bool,
    /// The row holds a viewer's tools (`--bar-tools`), Fit and Crop on or off.
    tools: bool,
    /// Those tools centered, the row taller (`--bar-centered`).
    centered: bool,
    fit: bool,
    crop: bool,
    /// What the last pinch told, with `--gestures`: its phase, its scale,
    /// its center, and how many steps it had.
    pinch: Option<String>,
    pinch_steps: u32,
    /// The strip's picture shown, with a strip (`--strip`).
    strip: Option<usize>,
    /// The row's tab in front, and what was last pressed in it.
    front: u32,
    pressed: String,
    picked: usize,
    side: f32,
    side_pull: Pull,
    top: f32,
    top_pull: Pull,
}

const ALBUMS: [(&str, &str); 4] = [
    ("Frank", "Amy Winehouse · 2003"),
    ("Back to Black", "Amy Winehouse · 2006"),
    ("Jar of Flies", "Alice in Chains · 1994"),
    ("Facelift", "Alice in Chains · 1990"),
];

impl Parts {
    /// Thumbnails side by side, scrolled sideways: each a tint of its own
    /// with its number, the one shown marked and kept in sight.
    fn film(&self, t: &Theme, shown: usize) -> Element<Msg> {
        let thumbs = (0..STRIP)
            .map(|i| {
                let hue = i as f32 / STRIP as f32;
                let c = |at: f32| (140.0 + 90.0 * (std::f32::consts::TAU * (hue + at)).cos()) as u8;
                let tint = vergence_scene::Color::rgb(c(0.0), c(0.33), c(0.67));
                let look = if i == shown {
                    ButtonLook::Custom { fill: Some(tint), edge: Some((t.accent, 3.0)), radius: 4.0 }
                } else {
                    ButtonLook::Custom { fill: Some(tint), edge: None, radius: 4.0 }
                };
                let b = button(label(format!("{}", i + 1)))
                    .look(look)
                    .on_press(Msg::Show(i))
                    .name(format!("Picture {}", i + 1))
                    .key(i as u64)
                    .width(Length::Fixed(96.0))
                    .height(Length::Fixed(64.0));
                if i == shown { b.keep_in_view() } else { b }
            })
            .collect();
        column(vec![
            row(vec![
                label(format!("Shown: picture {}", shown + 1)).dim(),
                button(label("Last picture")).on_press(Msg::Show(STRIP - 1)),
            ])
            .spacing(12.0)
            .padding(Padding::all(8.0)),
            scroll(row(thumbs).spacing(6.0).padding(Padding::all(6.0))).across().name("Strip"),
        ])
        .width(Length::FILL)
    }

    fn list(&self, t: &Theme) -> Element<Msg> {
        let rows: Vec<Element<Msg>> = ALBUMS
            .iter()
            .enumerate()
            .map(|(i, (title, by))| {
                let state = match i {
                    2 => chip(t, "art not square", Chip::Warn),
                    3 => chip(t, "notes", Chip::Note),
                    _ => chip(t, "clean", Chip::Good),
                };
                button(
                    row(vec![
                        column(vec![label(*title).weight(600), label(*by).dim().size(12.0)])
                            .spacing(2.0)
                            .width(Length::FILL),
                        column(vec![chip(t, "FLAC", Chip::Kind), state]).spacing(4.0).align(Align::End),
                    ])
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .look(if i == self.picked { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(8.0, 12.0))
                .on_press(Msg::Pick(i))
                .width(Length::FILL)
                .name(*title)
            })
            .collect();
        column(rows).spacing(2.0).width(Length::FILL)
    }

    fn details(&self, t: &Theme) -> Element<Msg> {
        column(vec![
            label("Library").weight(600).dim().size(12.0),
            row(vec![label("410 albums").mono().dim(), chip(t, "2 missing", Chip::Bad)]).spacing(8.0),
            row(vec![label("/home/derickson/Music/Amy Winehouse/2003 - Frank").mono().size(12.0)]),
            row(vec![
                button(row(vec![label("Tap to time"), key_cap(t, "Space")]).spacing(6.0).align(Align::Center)),
                button(row(vec![label("Back a line"), key_cap(t, "⌫")]).spacing(6.0).align(Align::Center)),
            ])
            .spacing(8.0),
            row(vec![
                button(label("Chosen")).look(ButtonLook::Chosen),
                button(label("Plain")).look(ButtonLook::Plain).on_press(Msg::Pick(0)),
                button(label("Close with 3 edits…")).on_press(Msg::Ask).name("Ask"),
            ])
            .spacing(8.0),
            // A hidden bar in the whole screen: kept over the picture.
            if self.hidden || self.hidden_whole {
                button(label(if self.whole { "Leave whole screen" } else { "Whole screen" }))
                    .on_press(Msg::Whole)
                    .name("Whole")
            } else {
                space()
            },
        ])
        .spacing(12.0)
        .width(Length::FILL)
    }
}

impl Parts {
    /// Whether the row is asked hidden now: always, or in the whole screen only.
    fn asks_hidden(&self) -> bool {
        self.hidden || (self.hidden_whole && self.whole && self.hide_now)
    }
}

impl Program for Parts {
    type Message = Msg;

    fn title(&self) -> String {
        "Toolkit parts".into()
    }

    fn app_id(&self) -> String {
        "vparts".into()
    }

    fn under_bar(&self) -> bool {
        self.hidden || self.hidden_whole
    }

    fn bar_row(&self) -> Option<BarRow> {
        if let Some(views) = self.named {
            let row = BarRow::named("Toolkit").note("BD-RW BDR-209D \u{b7} offset +667");
            return Some(match views {
                true => row.views(&[(1, "Library"), (2, "Tags & art"), (3, "Lyrics")], self.front),
                false => row.steps(&[(1, "Disc"), (2, "Rip"), (3, "Intake")], 2),
            });
        }
        if self.centered {
            let tools = vec![
                BarRow::tool(21, Icon::Previous, "Previous"),
                BarButton { enabled: false, ..BarRow::tool(22, Icon::Next, "Next") },
                BarButton { gap: true, ..BarRow::tool(23, Icon::ZoomOut, "Zoom out") },
                BarRow::tool(24, Icon::ZoomIn, "Zoom in"),
                BarRow::toggle(25, Icon::Fit, "Fit", self.fit),
                BarRow::tool(26, Icon::Actual, "Actual size"),
                BarButton { gap: true, ..BarRow::tool(27, Icon::TurnLeft, "Turn left") },
                BarRow::tool(28, Icon::TurnRight, "Turn right"),
                BarRow::toggle(29, Icon::Crop, "Crop", self.crop),
            ];
            return Some(
                BarRow::centered(tools)
                    .trail(BarRow::tool(30, Icon::Open, "Open"))
                    .height(44)
                    .hidden(self.asks_hidden()),
            );
        }
        if self.tools {
            return Some(
                BarRow::title()
                    .lead(BarRow::tool(21, Icon::Previous, "Previous"))
                    .lead(BarButton { enabled: false, ..BarRow::tool(22, Icon::Next, "Next") })
                    .lead_group(BarRow::tool(23, Icon::ZoomOut, "Zoom out"))
                    .lead(BarRow::tool(24, Icon::ZoomIn, "Zoom in"))
                    .lead(BarRow::toggle(25, Icon::Fit, "Fit", self.fit))
                    .lead(BarRow::tool(26, Icon::Actual, "Actual size"))
                    .lead_group(BarRow::tool(27, Icon::TurnLeft, "Turn left"))
                    .lead(BarRow::tool(28, Icon::TurnRight, "Turn right"))
                    .lead(BarRow::toggle(29, Icon::Crop, "Crop", self.crop))
                    .trail(BarRow::tool(30, Icon::Open, "Open")),
            );
        }
        let tab = |id, title: &str| BarTab {
            id,
            title: title.into(),
            closable: false,
            alert: false,
            edited: false,
            sound: None,
            attention: false,
        };
        let middle = match self.row? {
            true => BarRow::tabs(vec![tab(1, "Library"), tab(2, "Tags & art"), tab(3, "Lyrics")], self.front).no_plus(),
            false => BarRow::title(),
        };
        Some(
            middle
                .lead(BarRow::icon(11, BarIcon::Back, "Back"))
                .lead(BarRow::icon(12, BarIcon::Forward, "Forward"))
                .trail(BarRow::label(13, "Share"))
                .trail(BarRow::icon(14, BarIcon::Forward, "Next album"))
                .hidden(self.asks_hidden()),
        )
    }

    fn bar_button(&mut self, id: u32, _window: &mut Window) {
        self.pressed = format!("button {id}");
        match id {
            25 => self.fit = !self.fit,
            29 => self.crop = !self.crop,
            _ => {}
        }
    }

    fn timer(&mut self, id: u64, _window: &mut Window) -> bool {
        if id == HIDE_TIMER && self.whole {
            self.hide_now = true;
        }
        true
    }

    // Left by the bar's Leave whole screen (bus v68): the button here follows.
    fn fullscreen(&mut self, on: bool, _window: &mut Window) {
        self.whole = on;
        self.hide_now = false;
        self.pressed = format!("whole screen {}", if on { "on" } else { "off" });
    }

    fn input(&mut self, input: &Input, _window: &mut Window) -> bool {
        let Input::Pinch { x, y, scale, phase, .. } = input else { return false };
        if self.pinch.is_none() {
            return false;
        }
        let phase = match phase {
            GesturePhase::Begin => {
                self.pinch_steps = 0;
                "begin"
            }
            GesturePhase::Update => {
                self.pinch_steps += 1;
                "update"
            }
            GesturePhase::End => "end",
            GesturePhase::Cancel => "cancel",
        };
        self.pinch = Some(format!("{phase}, scale {scale:.2}, at {x:.0},{y:.0}, {} steps", self.pinch_steps));
        true
    }

    fn tab(&mut self, event: TabEvent, _window: &mut Window) {
        if let TabEvent::Chosen(id) = event {
            self.front = id;
            self.pressed = format!("tab {id}");
        }
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let left =
            panel(self.list(t)).color(t.sidebar).padding(6.0).width(Length::Fixed(self.side)).height(Length::FILL);
        let right = column(vec![
            panel(self.details(t)).padding(16.0).width(Length::FILL).height(Length::Fixed(self.top)),
            divider(Axis::Stack, "Height of the details", Msg::Stack),
            panel(
                column(vec![
                    label(format!("Pressed: {}", self.pressed)).dim(),
                    match &self.pinch {
                        Some(p) => label(format!("Pinch: {p}")).dim(),
                        None => space(),
                    },
                ])
                .spacing(8.0),
            )
            .padding(16.0)
            .width(Length::FILL)
            .height(Length::FILL),
        ])
        .width(Length::FILL)
        .height(Length::FILL);
        let parts =
            row(vec![left, divider(Axis::Side, "Sidebar width", Msg::Side), right, space().width(Length::Fixed(0.0))])
                .width(Length::FILL)
                .height(Length::FILL);
        match self.strip {
            Some(shown) => column(vec![parts, self.film(t, shown)]).width(Length::FILL).height(Length::FILL),
            None => parts,
        }
    }

    fn update(&mut self, m: Msg, w: &mut Window) {
        match m {
            Msg::Pick(i) => self.picked = i,
            Msg::Side(e) => match self.side_pull.apply(e, self.side, 200.0, 420.0) {
                Pulled::To(v) | Pulled::Done(v) => self.side = v,
                Pulled::Reset => self.side = 300.0,
                Pulled::Nothing => {}
            },
            Msg::Stack(e) => match self.top_pull.apply(e, self.top, 120.0, 420.0) {
                Pulled::To(v) | Pulled::Done(v) => self.top = v,
                Pulled::Reset => self.top = 260.0,
                Pulled::Nothing => {}
            },
            Msg::Ask => w.open_window(window(ask::discard("vparts", 3, "edit"))),
            Msg::Whole => {
                self.whole = !self.whole;
                self.hide_now = false;
                w.set_fullscreen(self.whole);
                if self.whole && self.hidden_whole {
                    w.wake_after(HIDE_TIMER, std::time::Duration::from_millis(400));
                }
            }
            Msg::Show(i) => self.strip = Some(i),
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let row = args.iter().position(|a| a == "--bar-row").map(|i| args.get(i + 1).map(String::as_str) != Some("title"));
    let named =
        args.iter().position(|a| a == "--bar-named").map(|i| args.get(i + 1).map(String::as_str) != Some("steps"));
    let hidden = args.iter().any(|a| a == "--bar-hidden");
    let hidden_whole = args.iter().any(|a| a == "--bar-hidden-whole");
    let strip = args.iter().any(|a| a == "--strip").then_some(0);
    let tools = args.iter().any(|a| a == "--bar-tools");
    let centered = args.iter().any(|a| a == "--bar-centered");
    let pinch = args.iter().any(|a| a == "--gestures").then(|| "none yet".to_string());
    let parts = Parts {
        row,
        named,
        hidden,
        hidden_whole,
        hide_now: false,
        whole: false,
        strip,
        tools,
        centered,
        pinch,
        pinch_steps: 0,
        fit: false,
        crop: false,
        front: 1,
        pressed: "nothing".into(),
        picked: 0,
        side: 300.0,
        side_pull: Pull::default(),
        top: 260.0,
        top_pull: Pull::default(),
    };
    if let Err(e) = run(parts, (900, 560)) {
        eprintln!("vparts: {e}");
    }
}
