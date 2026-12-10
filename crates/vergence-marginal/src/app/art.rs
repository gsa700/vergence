//! The art picker (marginal milestone 1, step 5): a window over Marginal's
//! own, the Avalonia Marginal's "Find art". On the left, the pictures to
//! choose from: what the album already has (cover.jpg and back.jpg in the
//! folder, the cover inside the files) and any file chosen. On the right, the
//! chosen one as it will be saved: its shape (as printed, cropped or padded
//! to a square), its longest side, its JPEG quality, its camera metadata;
//! saved as cover.jpg or back.jpg, embedded in each file, or both.
//!
//! Nothing is written here: "Add to Pending" hands the changes to the main
//! window, and Write makes them, with their backup and Undo. The picture is
//! made in the confined decode helper (vergence-decode's art module), and
//! every preview is decoded there too, on this window's own thread.
//!
//! The Cover Art Archive's pictures come next (step 5, part 1b).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use vergence_decode::art::{Job, Made, Shape};
use vergence_marginal::album::{Album, SMALL_ART, nearly_square};
use vergence_marginal::change::Change;
use vergence_marginal::library;
use vergence_marginal::pending::describe_picture;
use vergence_scene::Image;
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Waker, Window, button, checkbox, choice,
    column, label, panel, picture, radio, row, rule, scroll, space,
};

/// Which picture of the album is being chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Front,
    Back,
}

impl Slot {
    fn file(self) -> &'static str {
        match self {
            Slot::Front => "cover.jpg",
            Slot::Back => "back.jpg",
        }
    }
}

const SIDES: [Option<u32>; 4] = [None, Some(1500), Some(1200), Some(1000)];
const QUALITIES: [Option<u8>; 3] = [None, Some(92), Some(85)];
const THUMB: f32 = 120.0;
const PREVIEW: f32 = 280.0;

/// Where a picture to choose from comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum From {
    /// cover.jpg or back.jpg beside the tracks.
    Folder(PathBuf),
    /// The cover inside a music file.
    Embedded(PathBuf),
    /// A file the person chose.
    Chosen(PathBuf),
}

struct Candidate {
    /// "in the folder", "in the files", "chosen".
    place: &'static str,
    name: String,
    from: From,
    bytes: Option<Arc<Vec<u8>>>,
    thumb: Option<Arc<Image>>,
    /// Why it could not be read or shown.
    problem: Option<String>,
}

enum Task {
    Load(usize, From),
    Make(u64, Arc<Vec<u8>>, Job),
}

enum Mail {
    Loaded { index: usize, bytes: Option<Arc<Vec<u8>>>, thumb: Option<Arc<Image>>, problem: Option<String> },
    Made { generation: u64, made: Result<(Made, Option<Arc<Image>>), String> },
}

#[derive(Debug, Clone)]
pub enum Msg {
    Slot(Slot),
    Pick(usize),
    FromFile,
    Shape(Shape),
    Side(usize),
    Quality(usize),
    Strip(bool),
    Save(bool),
    Embed(bool),
    Add,
    Cancel,
}

pub struct ArtPicker {
    theme: Theme,
    app_id: String,
    album_line: String,
    folder: PathBuf,
    /// The files a front cover is embedded in: those read and not read only.
    tracks: Vec<PathBuf>,
    /// The pictures now beside the tracks, to tell whether saving changes
    /// anything, and to say what is replaced.
    now: [Option<Vec<u8>>; 2],
    slot: Slot,
    candidates: Vec<Candidate>,
    selected: Option<usize>,
    shape: Shape,
    side: usize,
    quality: usize,
    strip: bool,
    save: bool,
    embed: bool,
    made: Option<(Made, Option<Arc<Image>>)>,
    making: bool,
    problem: Option<String>,
    generation: u64,
    /// The changes, for the main window to take into Pending.
    answer: Rc<RefCell<Option<Vec<Change>>>>,
    chosen: Arc<Mutex<Option<PathBuf>>>,
    waker: Option<Waker>,
    tasks: Option<Sender<Task>>,
    mail: Option<Receiver<Mail>>,
}

impl ArtPicker {
    pub fn new(
        album: &Album,
        slot: Slot,
        theme: Theme,
        app_id: &str,
        answer: Rc<RefCell<Option<Vec<Change>>>>,
    ) -> ArtPicker {
        let folder = album.folder.clone();
        let mut candidates = Vec::new();
        for img in [&album.cover, &album.back].into_iter().flatten() {
            candidates.push(Candidate {
                place: "in the folder",
                name: img.name.clone(),
                from: From::Folder(folder.join(&img.name)),
                bytes: None,
                thumb: None,
                problem: None,
            });
        }
        if let Some(t) = album.tracks.iter().find(|t| t.tags().and_then(|g| g.cover()).is_some()) {
            candidates.push(Candidate {
                place: "in the files",
                name: t.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                from: From::Embedded(t.path.clone()),
                bytes: None,
                thumb: None,
                problem: None,
            });
        }
        let tracks = album
            .tracks
            .iter()
            .filter(|t| t.read.as_ref().is_ok_and(|g| g.read_only.is_none()))
            .map(|t| t.path.clone())
            .collect();
        let now = [library::picture_file(&folder.join("cover.jpg")), library::picture_file(&folder.join("back.jpg"))];
        let mut p = ArtPicker {
            theme,
            app_id: app_id.into(),
            album_line: format!("{} — {}", album.title(), album.artist()),
            folder,
            tracks,
            now,
            slot,
            candidates,
            selected: None,
            shape: Shape::AsPrinted,
            side: 0,
            quality: 0,
            strip: true,
            save: true,
            embed: false,
            made: None,
            making: false,
            problem: None,
            generation: 0,
            answer,
            chosen: Default::default(),
            waker: None,
            tasks: None,
            mail: None,
        };
        p.selected = p.default_pick();
        p
    }

    /// What is already there for the slot: its own file, else (a front) the
    /// cover in the files.
    fn default_pick(&self) -> Option<usize> {
        let own = self.candidates.iter().position(|c| c.place == "in the folder" && c.name == self.slot.file());
        own.or_else(|| {
            (self.slot == Slot::Front).then(|| self.candidates.iter().position(|c| c.place == "in the files")).flatten()
        })
    }

    fn job(&self) -> Job {
        Job { shape: self.shape, max_side: SIDES[self.side], quality: QUALITIES[self.quality], strip: self.strip }
    }

    /// Makes the chosen picture as the options say, on the thread.
    fn remake(&mut self) {
        self.generation += 1;
        self.made = None;
        self.problem = None;
        let Some(c) = self.selected.and_then(|i| self.candidates.get(i)) else {
            self.making = false;
            return;
        };
        match (&c.bytes, &self.tasks) {
            (Some(b), Some(t)) => {
                self.making = true;
                let _ = t.send(Task::Make(self.generation, b.clone(), self.job()));
            }
            _ => self.making = c.problem.is_none(),
        }
    }

    fn load(&mut self, i: usize) {
        if let (Some(t), Some(c)) = (&self.tasks, self.candidates.get(i)) {
            let _ = t.send(Task::Load(i, c.from.clone()));
        }
    }

    /// The changes "Add to Pending" would make.
    fn changes(&self) -> Vec<Change> {
        let Some((made, _)) = &self.made else { return Vec::new() };
        let mut out = Vec::new();
        let now = &self.now[if self.slot == Slot::Front { 0 } else { 1 }];
        let words = describe_picture(&made.jpeg);
        if self.save && now.as_deref() != Some(made.jpeg.as_slice()) {
            out.push(Change::write_file(
                self.folder.join(self.slot.file()),
                made.jpeg.clone(),
                now.as_deref().map(describe_picture),
                words.clone(),
            ));
        }
        if self.slot == Slot::Front && self.embed {
            for t in &self.tracks {
                let mut c = Change::embed_front(t, made.jpeg.clone());
                c.to = Some(words.clone());
                out.push(c);
            }
        }
        out
    }

    fn choose_file(&mut self, window: &mut Window) {
        let chosen = self.chosen.clone();
        let waker = self.waker.clone();
        let d = vergence_widgets::filedialog::FileDialog::open(
            &self.app_id,
            "Choose a picture",
            self.theme.clone(),
            move |paths| {
                if let Some(p) = paths.into_iter().next() {
                    *chosen.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
                    if let Some(w) = &waker {
                        w.wake();
                    }
                }
            },
        )
        .filters(vec![vergence_widgets::filedialog::Filter::new(
            "Pictures",
            &["*.jpg", "*.jpeg", "*.png", "*.webp", "*.gif", "*.bmp"],
        )])
        .folder(&self.folder);
        window.open_window(vergence_widgets::window(d));
    }

    // ---- the window ------------------------------------------------------------

    fn tile(&self, i: usize, c: &Candidate) -> Element<Msg> {
        let t = &self.theme;
        let on = self.selected == Some(i);
        let pic: Element<Msg> = match (&c.thumb, &c.problem) {
            (Some(img), _) => {
                let s = (THUMB / img.width.max(img.height).max(1) as f32).min(1.0);
                picture(img.clone())
                    .width(Length::Fixed(img.width as f32 * s))
                    .height(Length::Fixed(img.height as f32 * s))
            }
            (None, Some(_)) => label("cannot be shown").size(11.0).dim(),
            (None, None) => label("…").dim(),
        };
        let size = c.bytes.as_deref().map(|b| describe_picture(b)).unwrap_or_default();
        let words =
            format!("{}, {}{}", c.name, c.place, if size.is_empty() { String::new() } else { format!(", {size}") });
        button(
            column(vec![
                panel(pic)
                    .color(t.card)
                    .width(Length::Fixed(THUMB + 8.0))
                    .height(Length::Fixed(THUMB + 8.0))
                    .padding(4.0),
                label(c.name.clone()).size(11.0).elide().width(Length::Fixed(THUMB + 8.0)),
                label(c.place).size(10.0).dim(),
            ])
            .spacing(2.0)
            .align(Align::Center),
        )
        .look(if on { ButtonLook::Chosen } else { ButtonLook::Plain })
        .padding(6.0)
        .on_press(Msg::Pick(i))
        .name(words)
    }

    fn left(&self) -> Element<Msg> {
        let mut rows: Vec<Element<Msg>> = Vec::new();
        for chunk in (0..self.candidates.len()).collect::<Vec<_>>().chunks(3) {
            rows.push(row(chunk.iter().map(|&i| self.tile(i, &self.candidates[i])).collect()).spacing(6.0));
        }
        if self.candidates.is_empty() {
            rows.push(
                label("This album has no art yet. Choose a picture from a file.").dim().wrap().width(Length::FILL),
            );
        }
        column(vec![
            row(vec![
                label("Pictures").weight(600).width(Length::FILL),
                button(label("From a file…").size(12.0))
                    .padding(Padding::hv(3.0, 10.0))
                    .on_press(Msg::FromFile)
                    .name("Choose a picture from a file"),
            ])
            .align(Align::Center)
            .width(Length::FILL),
            label("What the album has, then any file you choose. The Cover Art Archive comes in a later build.")
                .size(11.0)
                .dim()
                .wrap()
                .width(Length::FILL),
            scroll(column(rows).spacing(6.0).width(Length::FILL)).height(Length::FILL).name("Pictures to choose from"),
        ])
        .spacing(8.0)
        .width(Length::Fixed(3.0 * (THUMB + 26.0) + 12.0))
        .height(Length::FILL)
    }

    fn right(&self) -> Element<Msg> {
        let t = &self.theme;
        let mut col: Vec<Element<Msg>> = Vec::new();
        // The picture as it will be saved.
        let preview: Element<Msg> = match &self.made {
            Some((_, Some(img))) => {
                let s = (PREVIEW / img.width.max(img.height).max(1) as f32).min(1.0);
                picture(img.clone())
                    .width(Length::Fixed(img.width as f32 * s))
                    .height(Length::Fixed(img.height as f32 * s))
                    .name("The picture as it will be saved")
            }
            _ => label(match (&self.problem, self.making, self.selected) {
                (Some(p), _, _) => p.clone(),
                (None, true, _) => "making it…".into(),
                (None, false, None) => "Choose a picture on the left.".into(),
                (None, false, Some(_)) => String::new(),
            })
            .dim()
            .wrap()
            .width(Length::Fixed(PREVIEW - 20.0)),
        };
        col.push(
            panel(column(vec![preview]).align(Align::Center).width(Length::FILL))
                .color(t.card)
                .padding(10.0)
                .width(Length::Fixed(PREVIEW + 20.0))
                .height(Length::Fixed(PREVIEW + 20.0)),
        );
        if let Some((m, _)) = &self.made {
            let square = nearly_square(m.width, m.height);
            let shape = if square {
                "square".to_string()
            } else {
                format!(
                    "{:.2} : 1{}",
                    m.width as f32 / m.height.max(1) as f32,
                    if self.slot == Slot::Back { " (a CD inlay)" } else { "" }
                )
            };
            let small = self.slot == Slot::Front && m.width.max(m.height) < SMALL_ART;
            let mut l = label(format!(
                "{} · {shape}{}{}",
                describe_picture(&m.jpeg),
                if m.reencoded { " · encoded again" } else { " · its own bytes" },
                if small { " · small for a cover" } else { "" }
            ))
            .size(11.0);
            if (!square && self.slot == Slot::Front) || small {
                l = l.color(t.accent);
            } else {
                l = l.dim();
            }
            col.push(l.wrap().width(Length::FILL).name("The picture as it will be saved: size"));
        }
        col.push(label("Shape").size(12.0).weight(600));
        for (shape, words) in [
            (Shape::AsPrinted, "Keep as printed"),
            (Shape::CropSquare, "Crop to square (a back loses its spines)"),
            (Shape::PadSquare, "Pad to square (on white)"),
        ] {
            col.push(radio(self.shape == shape, words).on_press(Msg::Shape(shape)).name(words));
        }
        col.push(
            row(vec![
                column(vec![
                    label("Longest side").size(11.0).dim(),
                    choice(
                        SIDES.iter().map(|s| s.map_or("as it is".to_string(), |n| n.to_string())).collect(),
                        Some(self.side),
                        Msg::Side,
                    )
                    .name("Longest side"),
                ])
                .spacing(3.0),
                column(vec![
                    label("JPEG quality").size(11.0).dim(),
                    choice(
                        QUALITIES.iter().map(|q| q.map_or("keep original".to_string(), |n| n.to_string())).collect(),
                        Some(self.quality),
                        Msg::Quality,
                    )
                    .name("JPEG quality"),
                ])
                .spacing(3.0),
            ])
            .spacing(14.0),
        );
        col.push(
            checkbox(self.strip, "Strip camera and editor metadata")
                .on_press(Msg::Strip(!self.strip))
                .name("Strip camera and editor metadata"),
        );
        col.push(label("Save as").size(12.0).weight(600));
        let save_words = format!("{} in the album folder", self.slot.file());
        col.push(checkbox(self.save, save_words.clone()).on_press(Msg::Save(!self.save)).name(save_words));
        if self.slot == Slot::Front {
            let words = format!(
                "Embed in each file as the front cover ({} file{})",
                self.tracks.len(),
                if self.tracks.len() == 1 { "" } else { "s" }
            );
            col.push(checkbox(self.embed, words.clone()).on_press(Msg::Embed(!self.embed)).name(words));
        }
        let changes = self.changes();
        let summary = summary(&changes);
        if !summary.is_empty() {
            col.push(
                panel(label(summary).size(11.0).wrap().width(Length::FILL))
                    .color(t.card)
                    .padding(Padding::hv(6.0, 10.0))
                    .width(Length::FILL)
                    .name("What will be added to Pending"),
            );
        }
        scroll(column(col).spacing(8.0).width(Length::FILL)).width(Length::Fixed(PREVIEW + 40.0)).height(Length::FILL)
    }
}

/// The changes in words, as Pending will show them.
fn summary(changes: &[Change]) -> String {
    let mut lines = Vec::new();
    if let Some(c) = changes.iter().find(|c| c.op == vergence_marginal::change::Op::WriteFile) {
        let mark = if c.from.is_some() { "~ change" } else { "+ add" };
        lines.push(format!("{mark} {} · {}", c.key, c.to.as_deref().unwrap_or_default()));
    }
    let embeds = changes.iter().filter(|c| c.op == vergence_marginal::change::Op::EmbedFront).count();
    if embeds > 0 {
        lines.push(format!("~ embed in {embeds} file{}", if embeds == 1 { "" } else { "s" }));
    }
    lines.join("\n")
}

fn worker(tasks: Receiver<Task>, out: Sender<Mail>, waker: Waker) {
    let thumb = |b: &[u8]| -> Option<Arc<Image>> {
        let p = vergence_decode::decode_data(b, Some((2 * THUMB as u32, 2 * THUMB as u32))).ok()?;
        let f = p.frames.into_iter().next()?;
        Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
    };
    while let Ok(task) = tasks.recv() {
        let mail = match task {
            Task::Load(index, from) => {
                let bytes = match &from {
                    From::Folder(p) | From::Chosen(p) => library::picture_file(p),
                    From::Embedded(p) => library::front_cover(p),
                };
                match bytes {
                    Some(b) => {
                        let t = thumb(&b);
                        let problem = t.is_none().then(|| "not a picture that can be shown".to_string());
                        Mail::Loaded { index, bytes: Some(Arc::new(b)), thumb: t, problem }
                    }
                    None => Mail::Loaded { index, bytes: None, thumb: None, problem: Some("cannot be read".into()) },
                }
            }
            Task::Make(generation, bytes, job) => {
                let made = vergence_decode::make_art(vergence_decode::ArtFrom::Bytes(&bytes), &job)
                    .map_err(|e| e.to_string())
                    .map(|m| {
                        let shown =
                            vergence_decode::decode_data(&m.jpeg, Some((2 * PREVIEW as u32, 2 * PREVIEW as u32)))
                                .ok()
                                .and_then(|p| {
                                    let f = p.frames.into_iter().next()?;
                                    Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
                                });
                        (m, shown)
                    });
                Mail::Made { generation, made }
            }
        };
        let _ = out.send(mail);
        waker.wake();
    }
}

impl Program for ArtPicker {
    type Message = Msg;

    fn title(&self) -> String {
        format!("Find art — {}", self.album_line)
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn waker(&mut self, waker: Waker) {
        let (tasks, tasks_in) = channel();
        let (out, mail) = channel();
        let w = waker.clone();
        std::thread::spawn(move || worker(tasks_in, out, w));
        self.tasks = Some(tasks);
        self.mail = Some(mail);
        self.waker = Some(waker);
        for i in 0..self.candidates.len() {
            self.load(i);
        }
        self.remake();
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        let mut changed = false;
        let chosen = self.chosen.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(p) = chosen {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.candidates.push(Candidate {
                place: "chosen",
                name,
                from: From::Chosen(p),
                bytes: None,
                thumb: None,
                problem: None,
            });
            let i = self.candidates.len() - 1;
            self.selected = Some(i);
            self.load(i);
            self.remake();
            changed = true;
        }
        let mail: Vec<Mail> = self.mail.as_ref().map(|m| m.try_iter().collect()).unwrap_or_default();
        for m in mail {
            changed = true;
            match m {
                Mail::Loaded { index, bytes, thumb, problem } => {
                    if let Some(c) = self.candidates.get_mut(index) {
                        c.bytes = bytes;
                        c.thumb = thumb;
                        c.problem = problem.clone();
                    }
                    if self.selected == Some(index) {
                        match problem {
                            Some(p) => {
                                self.problem = Some(p);
                                self.making = false;
                            }
                            None => self.remake(),
                        }
                    }
                }
                Mail::Made { generation, made } if generation == self.generation => {
                    self.making = false;
                    match made {
                        Ok(m) => self.made = Some(m),
                        Err(e) => self.problem = Some(format!("It could not be made: {e}")),
                    }
                }
                Mail::Made { .. } => {}
            }
        }
        changed
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let changes = self.changes();
        let add_words = match changes.len() {
            0 => "Add to Pending".to_string(),
            1 => "Add 1 change to Pending".to_string(),
            n => format!("Add {n} changes to Pending"),
        };
        panel(
            column(vec![
                row(vec![
                    label("Find art").size(18.0).weight(700),
                    label(self.album_line.clone()).dim().elide().width(Length::FILL),
                    radio(self.slot == Slot::Front, "Front (cover.jpg)")
                        .on_press(Msg::Slot(Slot::Front))
                        .name("Front cover"),
                    radio(self.slot == Slot::Back, "Back (back.jpg)")
                        .on_press(Msg::Slot(Slot::Back))
                        .name("Back cover"),
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
                rule(),
                row(vec![self.left(), self.right()]).spacing(18.0).height(Length::FILL),
                rule(),
                row(vec![
                    label("Nothing is written until Write; the old picture is kept in the backup.")
                        .size(11.0)
                        .dim()
                        .wrap()
                        .width(Length::FILL),
                    button(label("Cancel").size(12.0))
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(Msg::Cancel)
                        .name("Cancel"),
                    button(label(add_words.clone()).size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press_if(!changes.is_empty(), Msg::Add)
                        .name(add_words),
                ])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
                space().height(Length::Fixed(0.0)),
            ])
            .spacing(10.0)
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .color(t.page)
        .padding(Padding { top: 14.0 + t.top, bottom: 8.0, left: 18.0, right: 18.0 })
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, window: &mut Window) {
        match message {
            Msg::Slot(s) => {
                if self.slot != s {
                    self.slot = s;
                    if let Some(i) = self.default_pick() {
                        self.selected = Some(i);
                    }
                    self.remake();
                }
            }
            Msg::Pick(i) => {
                if self.selected != Some(i) {
                    self.selected = Some(i);
                    self.remake();
                }
            }
            Msg::FromFile => self.choose_file(window),
            Msg::Shape(s) => {
                self.shape = s;
                self.remake();
            }
            Msg::Side(i) => {
                self.side = i.min(SIDES.len() - 1);
                self.remake();
            }
            Msg::Quality(i) => {
                self.quality = i.min(QUALITIES.len() - 1);
                self.remake();
            }
            Msg::Strip(on) => {
                self.strip = on;
                self.remake();
            }
            Msg::Save(on) => self.save = on,
            Msg::Embed(on) => self.embed = on,
            Msg::Add => {
                let changes = self.changes();
                if !changes.is_empty() {
                    *self.answer.borrow_mut() = Some(changes);
                    if let Some(w) = &self.waker {
                        w.wake();
                    }
                    window.close();
                }
            }
            Msg::Cancel => window.close(),
        }
    }

    fn key_first(&mut self, input: &Input, window: &mut Window) -> Option<bool> {
        let Input::Key { sym, pressed: true, composing: false, modifiers: m, .. } = *input else { return None };
        if sym == vergence_ui::sym::ESCAPE && !m.ctrl && !m.alt {
            window.close();
            return Some(true);
        }
        None
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style {
            kind: vergence_ui::WinKind::Dialog,
            modal: false,
            min: (880.0, 720.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            glass: 0.0,
        }
    }
}
