//! The Write window: an image, the drive it goes to and what is lost; then how far it is, and how
//! it went. Over Disks, or alone when FileView asks for it. The writing is vdm's (the library's
//! `image`).

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vergence_disks::erase::{self, Outcome};
use vergence_disks::image::{self, Image, Step};
use vergence_disks::{Disk, size_text};
use vergence_ui::sym;
use vergence_widgets::words::{card, left, part};
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Program, ScrollSpan, Theme, Waker, Window, button, choice, column,
    label, panel, progress, row, scroll, space,
};

use crate::sheet::{MIN, News, PAD, SHORT, Sheet, buttons, heading};

/// Drives being written or erased: the program stays for them when its windows are closed.
static UNDER_WAY: AtomicUsize = AtomicUsize::new(0);

/// One of them, until it is dropped.
pub struct UnderWay;

impl UnderWay {
    pub fn new() -> UnderWay {
        UNDER_WAY.fetch_add(1, Ordering::AcqRel);
        UnderWay
    }
}

impl Drop for UnderWay {
    fn drop(&mut self) {
        UNDER_WAY.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Returns when none is under way any more.
pub fn wait() {
    while UNDER_WAY.load(Ordering::Acquire) > 0 {
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// What the window and its threads share.
#[derive(Default)]
struct Shared {
    /// The drives, read again.
    drives: Option<Vec<Disk>>,
    outcome: Option<Outcome>,
    /// The window is closed.
    away: bool,
}

enum State {
    Asking,
    Working,
    Over(Outcome),
}

#[derive(Clone)]
pub enum Msg {
    Drive(usize),
    Write,
    /// The writing itself.
    Cancel,
    Erase,
    Close,
}

pub struct Writing {
    app_id: &'static str,
    name: String,
    image: Option<Arc<Image>>,
    drives: Vec<Disk>,
    /// The chosen drive, by the kernel's number for it.
    chosen: Option<u64>,
    state: State,
    shared: Arc<Mutex<Shared>>,
    working: image::Shared,
    waker: Option<Waker>,
    height: Option<u32>,
    pub alone: bool,
}

impl Writing {
    /// `chosen`: the drive whose page it was asked for on.
    pub fn new(app_id: &'static str, path: &Path, drives: Vec<Disk>, chosen: Option<u64>) -> Writing {
        let (image, state) = match Image::open(path) {
            Ok(i) => (Some(Arc::new(i)), State::Asking),
            Err(e) => (None, State::Over(Outcome::Failed(e))),
        };
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut w = Writing {
            app_id,
            name: image.as_ref().map_or(file, |i| i.name.clone()),
            image,
            drives: Vec::new(),
            chosen,
            state,
            shared: Default::default(),
            working: Default::default(),
            waker: None,
            height: None,
            alone: false,
        };
        w.take(drives);
        w
    }

    /// The only drive there is chosen by itself. Of several the person chooses, and
    /// also when the chosen one is gone: another in its place could go unseen.
    fn take(&mut self, drives: Vec<Disk>) {
        self.drives = image::drives(drives);
        if let ([one], None) = (self.drives.as_slice(), self.chosen) {
            self.chosen = one.seq;
        }
    }

    fn drive(&self) -> Option<&Disk> {
        self.drives.iter().find(|d| d.seq == self.chosen)
    }

    fn begin(&mut self) {
        let (Some(drive), Some(image)) = (self.drive().cloned(), self.image.clone()) else { return };
        let Ok(ask) = image::plan(&drive, &image) else { return };
        self.state = State::Working;
        self.working = Default::default();
        let (shared, working, waker) = (self.shared.clone(), self.working.clone(), self.waker.clone());
        let (app_id, name) = (self.app_id, self.name.clone());
        let under_way = UnderWay::new();
        std::thread::spawn(move || {
            let _under_way = under_way;
            let wake = || {
                if let Some(w) = &waker {
                    w.wake();
                }
            };
            let outcome = image::run(&drive, &image, &ask, &working, wake);
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            if s.away {
                match &outcome {
                    Outcome::Done(said) => card(app_id, &format!("“{name}” is written"), said),
                    Outcome::Failed(said) => card(app_id, &format!("“{name}” was not written"), said),
                    Outcome::Declined => {}
                }
            } else {
                s.outcome = Some(outcome);
                wake();
            }
        });
    }

    fn asking(&self) -> Vec<Element<Msg>> {
        let words = |t: String| label(t).wrap().width(Length::FILL);
        let Some(image) = &self.image else { return Vec::new() };
        let mut v = vec![heading(format!("Write “{}” to a drive?", self.name))];
        let size = size_text(image.bytes);
        v.push(words(match image.warning {
            Some(w) => format!("{size}. {w}"),
            None => format!("{size}. It is read back and compared afterward."),
        }));
        v.push(space().height(Length::Fixed(4.0)));
        let plan = self.drive().map(|d| image::plan(d, image));
        if self.drives.is_empty() {
            v.push(words("Plug in a USB drive or a memory card.".into()));
        } else {
            let names = self.drives.iter().map(|d| format!("{}, {} ({})", called(d), size_text(d.size), d.name));
            let at = self.drives.iter().position(|d| d.seq == self.chosen);
            v.push(
                row(vec![
                    label("Drive").width(Length::Fixed(70.0)),
                    choice(names.collect(), at, Msg::Drive).width(Length::FILL).name("Drive"),
                ])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
            v.push(words(match (&plan, self.drive().map(erase::holds).unwrap_or_default().as_slice()) {
                (None, _) => "Choose the drive. Everything on it will be lost.".into(),
                (Some(Err(e)), _) => e.clone(),
                (_, []) => "Nothing that Vergence knows was found on it. Anything on it will be lost.".into(),
                (_, h) => format!("Everything on it will be lost: {}.", h.join(", ")),
            }));
        }
        v.push(space().height(Length::Fixed(4.0)));
        v.push(words("To use the drive for files again later, erase it.".into()).size(12.0).dim());
        v.push(space().height(Length::Fixed(6.0)));
        let mut go = button(label("Write")).name("Write");
        if matches!(plan, Some(Ok(_))) {
            go = go.on_press(Msg::Write);
        }
        v.push(buttons(vec![go, button(label("Cancel")).look(ButtonLook::Accent).on_press(Msg::Close).name("Cancel")]));
        v
    }

    fn working(&self) -> Vec<Element<Msg>> {
        let all = self.image.as_ref().map_or(0, |i| i.bytes);
        let w = self.working.lock().unwrap_or_else(|e| e.into_inner());
        let words = |t: &str| label(t).wrap().width(Length::FILL);
        let mut v = vec![heading(format!("Writing “{}”", self.name))];
        let Some((step, _, done)) = w.far else {
            v.push(words("Your password is asked for first."));
            v.push(words("Leave the drive plugged in until this window says it is done."));
            return v;
        };
        let still = w.left(all).map(|s| format!(" · {}", left(s))).unwrap_or_default();
        let (full, stands, then) = match step {
            Step::Writing => {
                (done, format!("Writing: {}{still}", part(done, all)), "Then it is read back and compared.")
            }
            Step::Checking => (done, format!("Checking: {}{still}", part(done, all)), "All of it is written."),
            Step::Finishing => (all, "Finishing…".into(), "All of it is written."),
        };
        v.push(progress(full as f32 / all.max(1) as f32, false).name("Progress"));
        v.push(words(&stands));
        v.push(words(then).dim());
        v.push(space().height(Length::Fixed(6.0)));
        let mut stop = button(label("Cancel")).name("Cancel");
        if w.cancels() {
            stop = stop.on_press(Msg::Cancel);
        }
        v.push(row(vec![words("Leave the drive plugged in.").dim(), stop]).align(Align::Center).width(Length::FILL));
        v
    }

    fn over(&self, o: &Outcome) -> Vec<Element<Msg>> {
        let (head, said, word) = match o {
            Outcome::Done(_) => {
                let d = self.drive().map(called).unwrap_or_default();
                (
                    format!("“{}” is on “{d}”", self.name),
                    "It was read back and compared. The drive is safe to remove.",
                    "Done",
                )
            }
            Outcome::Failed(said) => match said.strip_prefix("Writing was canceled. ") {
                Some(rest) => ("Writing was canceled".into(), rest, "Close"),
                None => (format!("“{}” was not written", self.name), said.as_str(), "Close"),
            },
            Outcome::Declined => (String::new(), "", "Close"),
        };
        let mut does = Vec::new();
        if said.contains("erase") && self.drive().is_some() {
            does.push(button(label("Erase…")).on_press(Msg::Erase).name("Erase…"));
        }
        does.push(button(label(word)).look(ButtonLook::Accent).on_press(Msg::Close).name(word));
        vec![
            heading(head),
            label(said.replace("What was on it", "What was on the drive")).wrap().width(Length::FILL),
            space().height(Length::Fixed(6.0)),
            buttons(does),
        ]
    }
}

fn called(d: &Disk) -> String {
    if d.model.is_empty() { d.name.clone() } else { d.model.clone() }
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).away = true;
    }
}

impl Program for Writing {
    type Message = Msg;

    fn title(&self) -> String {
        "Write Image".into()
    }

    fn app_id(&self) -> String {
        self.app_id.into()
    }

    /// Its place and size are its own, not those Disks' window had.
    fn role(&self) -> String {
        "write".into()
    }

    fn view(&self, _: &Theme) -> Element<Msg> {
        let all = match &self.state {
            State::Asking => self.asking(),
            State::Working => self.working(),
            State::Over(o) => self.over(o),
        };
        let all = scroll(column(all).spacing(8.0).width(Length::FILL)).name("Write");
        panel(all.width(Length::FILL).height(Length::FILL))
            .padding(PAD)
            .radius(0.0)
            .width(Length::FILL)
            .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Drive(i) => self.chosen = self.drives.get(i).and_then(|d| d.seq),
            Msg::Write => {
                self.begin();
                window.request_size(MIN.0 as u32, SHORT);
            }
            Msg::Cancel => self.working.lock().unwrap_or_else(|e| e.into_inner()).cancel(),
            Msg::Erase => {
                // As it is now: what was mounted is not any more.
                if let Some(d) = image::drives(vergence_disks::disks()).into_iter().find(|d| d.seq == self.chosen) {
                    let sheet = Sheet::new(self.app_id, d, None, None, News::default());
                    window.open_window(vergence_widgets::window(sheet));
                }
            }
            Msg::Close => window.close(),
        }
        window.redraw();
    }

    /// Return takes the accented answer, which never writes.
    fn input(&mut self, input: &Input, window: &mut Window) -> bool {
        let Input::Key { sym: sym::RETURN | sym::KP_ENTER, pressed: true, .. } = input else { return false };
        if !matches!(self.state, State::Working) {
            window.close();
        }
        true
    }

    fn waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        // A drive plugged in now is offered, until the window is closed.
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            loop {
                let drives = vergence_disks::disks();
                {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    if s.away {
                        return;
                    }
                    s.drives = Some(drives);
                }
                waker.wake();
                std::thread::sleep(Duration::from_secs(2));
            }
        });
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
        let (drives, outcome) = {
            let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            (s.drives.take(), s.outcome.take())
        };
        let mut changed = matches!(self.state, State::Working);
        if let Some(o) = outcome {
            self.state = if o == Outcome::Declined { State::Asking } else { State::Over(o) };
            // Small again; more words make it grow (scroll_span).
            window.request_size(MIN.0 as u32, SHORT);
            changed = true;
        }
        // While it is written, and after, the drive is the one it was.
        if let Some(d) = drives
            && matches!(self.state, State::Asking)
        {
            self.take(d);
            changed = true;
        }
        changed
    }

    fn fit_content(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { kind: vergence_ui::WinKind::Dialog, modal: !self.alone, min: MIN, ..Default::default() }
    }
}
