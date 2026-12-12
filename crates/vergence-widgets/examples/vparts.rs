//! The toolkit's parts for the uniformity pass, one window to look at them
//! in light and dark: chips, key caps, monospace labels, the Selected row
//! beside Chosen and Plain, the divider both ways, and the ask dialog.
//! `cargo run --release -p vergence-widgets --example vparts`.
//!
//! `--bar-row [tabs|title]`: the window's bar as one row (title bar
//! milestone 1), back and forward before three tabs (or the title), a
//! text button and an icon after; what was last pressed in it is written
//! in the window ("Pressed: …"), for the display suite to read.
//! `--bar-hidden`: the window draws under its bar and asks for the row
//! hidden (bus v66), as a player whose controls have faded.

use vergence_ui::{BarIcon, BarTab, TabEvent};
use vergence_widgets::{
    Align, Axis, BarRow, ButtonLook, Chip, Divide, Element, Length, Padding, Program, Pull, Pulled, Theme, Window, ask,
    button, chip, column, divider, key_cap, label, panel, row, run, space, window,
};

#[derive(Debug, Clone)]
enum Msg {
    Pick(usize),
    Side(Divide),
    Stack(Divide),
    Ask,
}

struct Parts {
    /// The bar as a row, with tabs or the title (`--bar-row`).
    row: Option<bool>,
    /// The row asked hidden, the window drawn under it (`--bar-hidden`).
    hidden: bool,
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
        ])
        .spacing(12.0)
        .width(Length::FILL)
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
        self.hidden
    }

    fn bar_row(&self) -> Option<BarRow> {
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
                .hidden(self.hidden),
        )
    }

    fn bar_button(&mut self, id: u32, _window: &mut Window) {
        self.pressed = format!("button {id}");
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
            panel(label(format!("Pressed: {}", self.pressed)).dim())
                .padding(16.0)
                .width(Length::FILL)
                .height(Length::FILL),
        ])
        .width(Length::FILL)
        .height(Length::FILL);
        row(vec![left, divider(Axis::Side, "Sidebar width", Msg::Side), right, space().width(Length::Fixed(0.0))])
            .width(Length::FILL)
            .height(Length::FILL)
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
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let row = args.iter().position(|a| a == "--bar-row").map(|i| args.get(i + 1).map(String::as_str) != Some("title"));
    let hidden = args.iter().any(|a| a == "--bar-hidden");
    let parts = Parts {
        row,
        hidden,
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
