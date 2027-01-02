//! The Erase window: which drive and what is lost, a name and a format; then waiting, and how it
//! went. It is shown over Disks. The erase is vdm's (the library's `erase`).

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use vergence_disks::erase::{self, Format, Outcome};
use vergence_disks::{Disk, size_text};
use vergence_ui::sym;
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Program, ScrollSpan, Theme, Waker, Window, button, choice, column,
    field, label, panel, row, scroll, space,
};

use crate::writing::UnderWay;

const FORMATS: [(Format, &str, &str); 2] = [
    (Format::ExFat, "exFAT", "Every current computer reads and writes it."),
    (Format::Fat32, "FAT32", "For older cameras, car stereos and printers. A file can be 4 GB at most."),
];

/// Around the words; and the least the window is.
pub const PAD: f32 = 20.0;
pub const MIN: (f64, f64) = (460.0, 120.0);
/// The height for a few words; one that needs more grows (scroll_span).
pub const SHORT: u32 = 148;

/// What the window and the thread that waits for the erase share.
#[derive(Default)]
struct Shared {
    outcome: Option<Outcome>,
    /// The window was closed while it waited.
    away: bool,
}

/// Where Disks hears of an erase whose window is closed already.
#[derive(Clone, Default)]
pub struct News(pub Arc<Mutex<Option<String>>>);

enum State {
    Asking,
    Waiting,
    Over(Outcome),
}

#[derive(Clone)]
pub enum Msg {
    Name(String),
    Format(usize),
    Erase,
    Close,
}

pub struct Sheet {
    app_id: &'static str,
    disk: Disk,
    name: String,
    /// In FORMATS.
    format: usize,
    state: State,
    shared: Arc<Mutex<Shared>>,
    waker: Option<Waker>,
    /// A height to ask for: the words need more than there is.
    height: Option<u32>,
    /// Disks' own: to wake it, to have it read the disks again, and to tell it.
    disks: Option<Waker>,
    again: Option<Sender<()>>,
    news: News,
    /// Asked for by another program: there is no window of Disks under it.
    pub alone: bool,
}

impl Sheet {
    pub fn new(app_id: &'static str, disk: Disk, disks: Option<Waker>, again: Option<Sender<()>>, news: News) -> Sheet {
        // Its name now, if it has one that will do.
        let name = disk.parts.iter().chain(disk.whole.iter()).map(|p| p.label.clone()).find(|l| !l.is_empty());
        let name = name.filter(|n| erase::plan(&disk, Format::ExFat, n).is_ok()).unwrap_or_default();
        Sheet {
            app_id,
            disk,
            name,
            format: 0,
            state: State::Asking,
            shared: Default::default(),
            waker: None,
            height: None,
            disks,
            again,
            news,
            alone: false,
        }
    }

    fn drive(&self) -> String {
        if self.disk.model.is_empty() { self.disk.name.clone() } else { self.disk.model.clone() }
    }

    fn plan(&self) -> Result<erase::Erase, String> {
        erase::plan(&self.disk, FORMATS[self.format].0, &self.name)
    }

    fn begin(&mut self) {
        let Ok(ask) = self.plan() else { return };
        self.state = State::Waiting;
        let (disk, shared, waker) = (self.disk.clone(), self.shared.clone(), self.waker.clone());
        let app_id = self.app_id;
        let (disks, again, news, drive) = (self.disks.clone(), self.again.clone(), self.news.clone(), self.drive());
        let under_way = UnderWay::new();
        std::thread::spawn(move || {
            let _under_way = under_way;
            let outcome = erase::run(&disk, &ask);
            if let Some(again) = again {
                let _ = again.send(());
            }
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            if !s.away {
                s.outcome = Some(outcome);
                if let Some(w) = waker {
                    w.wake();
                }
                return;
            }
            let (head, said) = match outcome {
                Outcome::Done(said) => ("is erased", said),
                Outcome::Failed(said) => ("was not erased", said),
                Outcome::Declined => return,
            };
            // No window of Disks to say it in.
            if disks.is_none() {
                vergence_widgets::words::card(app_id, &format!("“{drive}” {head}"), &said);
                return;
            }
            let said = format!("{drive}: {said}");
            *news.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(said);
            if let Some(w) = disks {
                w.wake();
            }
        });
    }

    fn asking(&self) -> Vec<Element<Msg>> {
        let d = &self.disk;
        let place = if d.bus == "USB" { "connected by USB" } else { "a memory card" };
        let lost = match erase::holds(d).as_slice() {
            [] => "Nothing that Vergence knows was found on it. Anything on it will be lost.".to_string(),
            h => format!("Everything on it will be lost: {}.", h.join(", ")),
        };
        let formats: Vec<String> =
            FORMATS.iter().filter(|(f, ..)| erase::fits(d, *f)).map(|(_, n, _)| n.to_string()).collect();
        let line = |name: &str, control: Element<Msg>| {
            row(vec![label(name).width(Length::Fixed(70.0)), control])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL)
        };
        let plan = self.plan();
        // Its line is there also when nothing is wrong, so that the window keeps its height.
        let (help, wrong) = match &plan {
            Ok(_) => (FORMATS[self.format].2.to_string(), false),
            Err(e) => (e.clone(), true),
        };
        let help = label(help).size(12.0).wrap().width(Length::FILL);
        let mut go = button(label("Erase")).name("Erase");
        if plan.is_ok() {
            go = go.on_press(Msg::Erase);
        }
        vec![
            heading(format!("Erase “{}”?", self.drive())),
            label(format!("{}, {place} ({}). {lost}", size_text(d.size), d.name)).wrap().width(Length::FILL),
            space().height(Length::Fixed(4.0)),
            line("Name", field(self.name.clone(), Msg::Name).placeholder("No name").name("Name").width(Length::FILL)),
            line("Format", choice(formats, Some(self.format), Msg::Format).width(Length::Fixed(140.0)).name("Format")),
            row(vec![space().width(Length::Fixed(80.0)), if wrong { help } else { help.dim() }]).width(Length::FILL),
            space().height(Length::Fixed(4.0)),
            label("The drive will look empty, but special tools may still recover old files. It is not a secure wipe.")
                .size(12.0)
                .dim()
                .wrap()
                .width(Length::FILL),
            space().height(Length::Fixed(6.0)),
            buttons(vec![go, button(label("Cancel")).look(ButtonLook::Accent).on_press(Msg::Close).name("Cancel")]),
        ]
    }

    fn waiting(&self) -> Vec<Element<Msg>> {
        vec![
            heading(format!("Erasing “{}”", self.drive())),
            label("Your password is asked for first. Then it takes a few seconds, longer on a slow drive.")
                .wrap()
                .width(Length::FILL),
            label("Leave the drive plugged in until this window says it is done.").wrap().width(Length::FILL),
        ]
    }

    fn over(&self, o: &Outcome) -> Vec<Element<Msg>> {
        let (head, said, word) = match o {
            Outcome::Done(said) => ("The drive is erased".to_string(), said.as_str(), "Done"),
            Outcome::Failed(said) => (format!("Erasing “{}” did not work", self.drive()), said.as_str(), "Close"),
            Outcome::Declined => (String::new(), "", "Close"),
        };
        let volume = match (self.name.as_str(), FORMATS[self.format].1) {
            ("", f) => format!("It has one empty {f} volume."),
            (n, f) => format!("It has one empty {f} volume, “{n}”."),
        };
        let mut v = vec![heading(head)];
        if matches!(o, Outcome::Done(_)) {
            v.push(label(volume).wrap().width(Length::FILL));
        }
        // vdm says more when there is more to do: plug it in again.
        if said != erase::DONE {
            v.push(label(said).wrap().width(Length::FILL));
        }
        v.push(space().height(Length::Fixed(6.0)));
        v.push(buttons(vec![button(label(word)).look(ButtonLook::Accent).on_press(Msg::Close).name(word)]));
        v
    }
}

pub fn heading<M: 'static>(words: String) -> Element<M> {
    label(words).size(15.0).weight(600).wrap().width(Length::FILL)
}

pub fn buttons<M: 'static>(them: Vec<Element<M>>) -> Element<M> {
    let mut all = vec![space().width(Length::FILL)];
    all.extend(them);
    row(all).spacing(8.0).align(Align::Center).width(Length::FILL)
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).away = true;
    }
}

impl Program for Sheet {
    type Message = Msg;

    fn title(&self) -> String {
        "Erase".into()
    }

    fn app_id(&self) -> String {
        self.app_id.into()
    }

    /// Its place and size are its own, not those Disks' window had.
    fn role(&self) -> String {
        "erase".into()
    }

    fn view(&self, _: &Theme) -> Element<Msg> {
        let all = match &self.state {
            State::Asking => self.asking(),
            State::Waiting => self.waiting(),
            State::Over(o) => self.over(o),
        };
        panel(
            scroll(column(all).spacing(8.0).width(Length::FILL)).name("Erase").width(Length::FILL).height(Length::FILL),
        )
        .padding(PAD)
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Name(n) => self.name = self.spelled(n),
            Msg::Format(i) => {
                self.format = i;
                self.name = self.spelled(self.name.clone());
            }
            Msg::Erase => {
                self.begin();
                if matches!(self.state, State::Waiting) {
                    window.request_size(MIN.0 as u32, SHORT);
                }
            }
            Msg::Close => window.close(),
        }
        window.redraw();
    }

    /// Return takes the accented answer, which never erases.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym: sym::RETURN | sym::KP_ENTER, pressed: true, .. } = input else { return false };
        if !matches!(self.state, State::Waiting) {
            window.close();
        }
        true
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    fn scroll_span(&mut self, _: &str, span: ScrollSpan) {
        if span.content > span.view + 1.0 {
            self.height = Some((span.content + 2.0 * PAD).ceil() as u32);
            if let Some(w) = &self.waker {
                w.wake();
            }
        }
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        if let Some(h) = self.height.take() {
            window.request_size(MIN.0 as u32, h);
        }
        let Some(o) = self.shared.lock().unwrap_or_else(|e| e.into_inner()).outcome.take() else { return false };
        self.state = if o == Outcome::Declined { State::Asking } else { State::Over(o) };
        true
    }

    fn fit_content(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { kind: vergence_ui::WinKind::Dialog, modal: !self.alone, min: MIN, ..Default::default() }
    }
}

impl Sheet {
    /// A FAT32 volume's name has capital letters only: typed small, they are made so.
    fn spelled(&self, n: String) -> String {
        if FORMATS[self.format].0 == Format::Fat32 { n.to_ascii_uppercase() } else { n }
    }
}
