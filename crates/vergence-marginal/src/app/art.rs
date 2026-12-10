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
//! The Cover Art Archive's pictures come in as it answers, asked only now
//! that the person opened the picker (APP-21), on a thread of this window's:
//! the release the files are tagged with, else MusicBrainz's clear match for
//! the album; then other editions of it (online.rs). A thumbnail first; the
//! picture itself is downloaded when it is picked.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use vergence_decode::art::{Job, Made, Shape};
use vergence_marginal::album::{Album, SMALL_ART, nearly_square};
use vergence_marginal::change::Change;
use vergence_marginal::library;
use vergence_marginal::online::{self, Web};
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
    /// The Cover Art Archive: the picture's address.
    Archive(String),
}

struct Candidate {
    /// "in the folder", "in the files", "chosen", "this pressing", "best
    /// match", "other edition".
    place: &'static str,
    /// Which picture it is, for the archive's (None: shown for either).
    slot: Option<Slot>,
    /// Its picture has been asked for (the archive's, when first picked).
    asked: bool,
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

/// One of the archive's pictures, as the network thread finds it.
struct Found {
    slot: Slot,
    edition: String,
    place: &'static str,
    thumbnail: String,
    image: String,
}

/// What the network thread is asked: the album as the tags say.
struct Ask {
    release: Option<String>,
    group: Option<String>,
    artist: String,
    title: String,
    tracks: usize,
}

enum Mail {
    /// What the network is doing, or what came of it.
    Status(String),
    Found(Vec<Found>),
    /// The release a search found (the tags named none): its ids and words.
    Searched {
        release: String,
        group: Option<String>,
        words: String,
    },
    /// A thumbnail, by its picture's address.
    Thumb(String, Option<Arc<Image>>),
    Loaded {
        index: usize,
        bytes: Option<Arc<Vec<u8>>>,
        thumb: Option<Arc<Image>>,
        problem: Option<String>,
    },
    Made {
        generation: u64,
        made: Result<(Made, Option<Arc<Image>>), String>,
    },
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
    OtherEditions(bool),
    TakeIds(bool),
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
    /// The album, for the network thread when the window is shown.
    ask: Option<Ask>,
    /// What the archive search is doing.
    status: String,
    other_editions: bool,
    mail_sender: Option<Sender<Mail>>,
    /// The writable files' MusicBrainz release and group ids now, for the
    /// ids a search found to be taken with the art.
    ids_now: Vec<(PathBuf, Option<String>, Option<String>)>,
    /// The release a search found: taken with the art while `take_ids` is on
    /// (the Avalonia Marginal's "Also take its MusicBrainz IDs").
    searched: Option<(String, Option<String>, String)>,
    take_ids: bool,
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
                slot: None,
                asked: false,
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
                slot: None,
                asked: false,
                bytes: None,
                thumb: None,
                problem: None,
            });
        }
        use vergence_marginal::fields::{MUSICBRAINZ_RELEASE, MUSICBRAINZ_RELEASE_GROUP};
        let writable: Vec<_> =
            album.tracks.iter().filter(|t| t.read.as_ref().is_ok_and(|g| g.read_only.is_none())).collect();
        let tracks = writable.iter().map(|t| t.path.clone()).collect();
        let ids_now = writable
            .iter()
            .map(|t| {
                let id = |f| t.get(f).map(str::to_string);
                (t.path.clone(), id(MUSICBRAINZ_RELEASE), id(MUSICBRAINZ_RELEASE_GROUP))
            })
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
            ask: Some(Ask {
                release: album.field(vergence_marginal::fields::MUSICBRAINZ_RELEASE).map(str::to_string),
                group: album.field(vergence_marginal::fields::MUSICBRAINZ_RELEASE_GROUP).map(str::to_string),
                artist: album.artist().to_string(),
                title: album.title(),
                tracks: album.tracks.len(),
            }),
            status: String::new(),
            other_editions: true,
            mail_sender: None,
            ids_now,
            searched: None,
            take_ids: true,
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

    /// The candidates shown: the album's own always, the archive's for the
    /// slot being chosen (and other editions' when asked for).
    fn visible(&self) -> Vec<usize> {
        (0..self.candidates.len())
            .filter(|&i| {
                let c = &self.candidates[i];
                c.slot.is_none_or(|s| s == self.slot) && (self.other_editions || c.place != "other edition")
            })
            .collect()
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

    /// An archive picture's bytes, asked for the first time it is picked.
    fn fetch(&mut self, i: usize) {
        if let Some(c) = self.candidates.get_mut(i)
            && matches!(c.from, From::Archive(_))
            && c.bytes.is_none()
            && !c.asked
        {
            c.asked = true;
            self.load(i);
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
        // The ids of the release a search found, with the art (never alone).
        if !out.is_empty()
            && self.take_ids
            && let Some((release, group, _)) = &self.searched
        {
            use vergence_marginal::fields::{MUSICBRAINZ_RELEASE, MUSICBRAINZ_RELEASE_GROUP};
            for (path, r, g) in &self.ids_now {
                for (field, now, to) in
                    [(MUSICBRAINZ_RELEASE, r, Some(release)), (MUSICBRAINZ_RELEASE_GROUP, g, group.as_ref())]
                {
                    if let Some(to) = to
                        && now.as_ref() != Some(to)
                    {
                        out.push(Change::set_field(path, field, now.clone(), Some(to.clone())));
                    }
                }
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
        for chunk in self.visible().chunks(3) {
            rows.push(row(chunk.iter().map(|&i| self.tile(i, &self.candidates[i])).collect()).spacing(6.0));
        }
        if self.visible().is_empty() {
            rows.push(label("No pictures yet for this. Choose one from a file.").dim().wrap().width(Length::FILL));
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
            label("What the album has, any file you choose, then the Cover Art Archive's.")
                .size(11.0)
                .dim()
                .wrap()
                .width(Length::FILL),
            row(vec![
                label(self.status.clone())
                    .size(11.0)
                    .wrap()
                    .width(Length::FILL)
                    .name(format!("Archive: {}", self.status)),
                checkbox(self.other_editions, "Other editions too")
                    .on_press(Msg::OtherEditions(!self.other_editions))
                    .name("Other editions too"),
            ])
            .spacing(8.0)
            .align(Align::Center)
            .width(Length::FILL),
            match &self.searched {
                Some((_, _, words)) => row(vec![
                    checkbox(self.take_ids, format!("Also take its MusicBrainz IDs ({words})"))
                        .on_press(Msg::TakeIds(!self.take_ids))
                        .name(format!("Also take its MusicBrainz IDs ({words})")),
                ])
                .width(Length::FILL),
                None => row(Vec::new()),
            },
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
    let ids = changes.iter().filter(|c| c.field == Some(vergence_marginal::fields::MUSICBRAINZ_RELEASE)).count();
    if ids > 0 {
        lines.push(format!("~ MusicBrainz IDs in {ids} file{}", if ids == 1 { "" } else { "s" }));
    }
    lines.join("\n")
}

fn worker(tasks: Receiver<Task>, out: Sender<Mail>, waker: Waker) {
    let thumb = |b: &[u8]| -> Option<Arc<Image>> {
        let p = vergence_decode::decode_data(b, Some((2 * THUMB as u32, 2 * THUMB as u32))).ok()?;
        let f = p.frames.into_iter().next()?;
        Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
    };
    let mut web: Option<Web> = None;
    while let Ok(task) = tasks.recv() {
        let mail = match task {
            Task::Load(index, From::Archive(url)) => {
                let w = web.get_or_insert_with(|| Web::new().expect("asked only after the network thread made one"));
                match w.image(&url) {
                    Ok(Some(b)) => {
                        let t = thumb(&b);
                        let problem = t.is_none().then(|| "not a picture that can be shown".to_string());
                        Mail::Loaded { index, bytes: Some(Arc::new(b)), thumb: t, problem }
                    }
                    Ok(None) => Mail::Loaded {
                        index,
                        bytes: None,
                        thumb: None,
                        problem: Some("the archive no longer has it".into()),
                    },
                    Err(e) => {
                        Mail::Loaded { index, bytes: None, thumb: None, problem: Some(format!("the archive: {e}")) }
                    }
                }
            }
            Task::Load(index, from) => {
                let bytes = match &from {
                    From::Folder(p) | From::Chosen(p) => library::picture_file(p),
                    From::Embedded(p) => library::front_cover(p),
                    From::Archive(_) => None,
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

/// The archive's pictures for the album: its release's, then other
/// editions', four at a time. Each list goes to the window as it comes, then
/// its thumbnails one by one. Ends when the window has gone.
fn archive(ask: Ask, out: Sender<Mail>, waker: Waker) {
    let send = |m: Mail| {
        let ok = out.send(m).is_ok();
        waker.wake();
        ok
    };
    // The display suite's offline scenarios: no request leaves the machine.
    if std::env::var_os("VERGENCE_MARGINAL_NO_NETWORK").is_some() {
        send(Mail::Status("Not asking the Cover Art Archive (VERGENCE_MARGINAL_NO_NETWORK is set).".into()));
        return;
    }
    let Some(web) = Web::new() else {
        send(Mail::Status("The archive cannot be asked: Vergence's TLS helper is not installed.".into()));
        return;
    };
    let mut place = "this pressing";
    let mut release = ask.release.clone().filter(|r| online::is_mbid(r));
    let mut group = ask.group.clone().filter(|g| online::is_mbid(g));
    let mut edition = "your release".to_string();
    if release.is_none() {
        if !send(Mail::Status(format!(
            "No MusicBrainz release in the tags: searching for {} — {}…",
            ask.artist, ask.title
        ))) {
            return;
        }
        match web.search_release(&ask.artist, &ask.title, ask.tracks) {
            Ok(Some(r)) => {
                place = "best match";
                edition = r.edition.clone();
                // Its group too, for the ids taken with the art (asked when the answer lacked it).
                let found = r.group.clone().or_else(|| web.release_group(&r.id).ok().flatten());
                group = group.or(found.clone());
                let words = format!("{}, {}", ask.title, r.edition);
                if !send(Mail::Searched { release: r.id.clone(), group: found, words }) {
                    return;
                }
                release = Some(r.id);
            }
            Ok(None) => {
                send(Mail::Status(
                    "These files carry no MusicBrainz release, and MusicBrainz has none that clearly fits (title, artist and track count).".into(),
                ));
                return;
            }
            Err(e) => {
                send(Mail::Status(format!("MusicBrainz could not be asked: {e}")));
                return;
            }
        }
    }
    let Some(release) = release else { return };
    if !send(Mail::Status("Asking the Cover Art Archive…".into())) {
        return;
    }
    let mut problem: Option<String> = None;
    let mut found = 0usize;
    // One release's pictures: listed, then their thumbnails.
    let one = |id: &str, edition: &str, place: &'static str| -> Result<usize, String> {
        let images = web.index(id)?.unwrap_or_default();
        let list: Vec<Found> = images
            .iter()
            .map(|i| Found {
                slot: if i.slot == online::Slot::Front { Slot::Front } else { Slot::Back },
                edition: edition.to_string(),
                place,
                thumbnail: i.thumbnail.clone(),
                image: i.image.clone(),
            })
            .collect();
        let n = list.len();
        if n == 0 {
            return Ok(0);
        }
        let thumbs: Vec<(String, String)> = list.iter().map(|f| (f.image.clone(), f.thumbnail.clone())).collect();
        if !send(Mail::Found(list)) {
            return Err("closed".into());
        }
        for (image, thumbnail) in thumbs {
            let shown = web.image(&thumbnail).ok().flatten().and_then(|b| {
                let p = vergence_decode::decode_data(&b, Some((2 * THUMB as u32, 2 * THUMB as u32))).ok()?;
                let f = p.frames.into_iter().next()?;
                Some(Arc::new(Image { width: p.width, height: p.height, rgba: f.rgba }))
            });
            if !send(Mail::Thumb(image, shown)) {
                return Err("closed".into());
            }
        }
        Ok(n)
    };
    match one(&release, &edition, place) {
        Ok(n) => found += n,
        Err(e) if e == "closed" => return,
        Err(e) => problem = Some(format!("the Cover Art Archive: {e}")),
    }
    // Other editions: the release group, from the tags, the search, or MusicBrainz.
    let group = match group {
        Some(g) => Some(g),
        None => web.release_group(&release).unwrap_or_else(|e| {
            problem.get_or_insert(format!("MusicBrainz: {e}"));
            None
        }),
    };
    if let Some(g) = group {
        if !send(Mail::Status(format!("{found} from {edition}; asking about other editions…"))) {
            return;
        }
        match web.editions(&g, Some(&release)) {
            Ok(editions) => {
                let failures = std::sync::atomic::AtomicUsize::new(0);
                let total = std::sync::atomic::AtomicUsize::new(found);
                for four in editions.chunks(4) {
                    std::thread::scope(|scope| {
                        for (id, label) in four {
                            let (failures, total, one) = (&failures, &total, &one);
                            scope.spawn(move || {
                                // The archive not answering: stop asking.
                                if failures.load(std::sync::atomic::Ordering::Relaxed) >= 3 {
                                    return;
                                }
                                match one(id, label, "other edition") {
                                    Ok(n) => {
                                        total.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                                    }
                                    Err(_) => {
                                        failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    }
                                }
                            });
                        }
                    });
                }
                found = total.into_inner();
                if failures.into_inner() > 0 {
                    problem.get_or_insert("the Cover Art Archive did not answer for every edition".into());
                }
            }
            Err(e) => {
                problem.get_or_insert(format!("MusicBrainz: {e}"));
            }
        }
    }
    let words = match (found, problem) {
        (0, None) => format!("The Cover Art Archive has no art for {edition} or its other editions."),
        (n, None) => {
            format!("{n} picture{} from the Cover Art Archive ({edition} first).", if n == 1 { "" } else { "s" })
        }
        (n, Some(p)) => format!("{n} from the Cover Art Archive; {p}."),
    };
    send(Mail::Status(words));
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
        self.mail_sender = Some(out.clone());
        let w = waker.clone();
        std::thread::spawn(move || worker(tasks_in, out, w));
        self.tasks = Some(tasks);
        self.mail = Some(mail);
        self.waker = Some(waker.clone());
        for i in 0..self.candidates.len() {
            self.load(i);
        }
        self.remake();
        if let Some(ask) = self.ask.take() {
            let (out, w) = (self.mail_sender.clone(), waker.clone());
            if let Some(out) = out {
                self.status = "Asking MusicBrainz and the Cover Art Archive…".into();
                std::thread::spawn(move || archive(ask, out, w));
            }
        }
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
                slot: None,
                asked: false,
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
                Mail::Status(words) => self.status = words,
                Mail::Searched { release, group, words } => self.searched = Some((release, group, words)),
                Mail::Found(list) => {
                    for f in list {
                        self.candidates.push(Candidate {
                            place: f.place,
                            slot: Some(f.slot),
                            asked: false,
                            name: f.edition,
                            from: From::Archive(f.image),
                            bytes: None,
                            thumb: None,
                            problem: None,
                        });
                    }
                    // Nothing of the album's own for this slot: the archive's first is chosen.
                    if self.selected.is_none_or(|i| !self.visible().contains(&i))
                        && let Some(&i) = self.visible().iter().find(|&&i| self.candidates[i].slot.is_some())
                    {
                        self.selected = Some(i);
                        self.fetch(i);
                        self.remake();
                    }
                }
                Mail::Thumb(url, image) => {
                    if let Some(c) = self.candidates.iter_mut().find(|c| c.from == From::Archive(url.clone()))
                        && c.thumb.is_none()
                    {
                        c.problem = image.is_none().then(|| "no thumbnail".to_string());
                        c.thumb = image;
                    }
                }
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
                    let archive = || self.visible().into_iter().find(|&i| self.candidates[i].slot.is_some());
                    self.selected = self.default_pick().or_else(archive);
                    if let Some(i) = self.selected {
                        self.fetch(i);
                    }
                    self.remake();
                }
            }
            Msg::Pick(i) => {
                if self.selected != Some(i) {
                    self.selected = Some(i);
                    self.fetch(i);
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
            Msg::OtherEditions(on) => self.other_editions = on,
            Msg::TakeIds(on) => self.take_ids = on,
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
