//! The MusicBrainz lookup for one album (spec §3.3; the Avalonia Marginal's
//! LookupWindow): search, pick a release, see each file beside its track,
//! choose what to take. Ticked changes go to the album's Pending; nothing is
//! written here. MusicBrainz is asked only when the window opens, on Search,
//! and when a release is picked, one request a second (online.rs).
//!
//! A pasted release link or ID goes straight to that release. The release
//! the files are already tagged with is fetched and listed first even when
//! the search does not bring it. A release that fits under 90% starts with
//! nothing ticked; ticks carry over a change of year, never to another
//! release.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use vergence_marginal::album::{Album, Tone};
use vergence_marginal::change::Change;
use vergence_marginal::fields;
use vergence_marginal::lookup::{self, Candidate, GOOD_FIT, MbRelease, Pair, TakeItem};
use vergence_marginal::online::Web;
use vergence_widgets::{
    Align, ButtonLook, Element, Input, Length, Padding, Program, Theme, Waker, Window, button, checkbox, column, field,
    label, panel, radio, row, rule, scroll, space,
};

const RELEASES: f32 = 330.0;

#[derive(Debug, Clone)]
pub enum Msg {
    Query(String),
    Search,
    Pick(usize),
    FirstRelease(bool),
    Tick(usize),
    Add,
    Cancel,
}

enum Job {
    Search { query: String, tagged: Option<String> },
    Release(String),
}

enum Mail {
    Searched { generation: u64, result: Result<Vec<Candidate>, String> },
    Release { generation: u64, id: String, result: Result<Option<Box<MbRelease>>, String> },
}

pub struct Lookup {
    theme: Theme,
    app_id: String,
    album: Arc<Album>,
    album_line: String,
    query: String,
    candidates: Vec<Candidate>,
    fits: HashMap<String, u32>,
    selected: Option<usize>,
    releases: HashMap<String, MbRelease>,
    release: Option<MbRelease>,
    pairs: Vec<Pair>,
    first_release: bool,
    items: Vec<TakeItem>,
    ticks: Vec<bool>,
    /// Whose ticks are shown: kept over a year change, never to another release.
    ticks_for: Option<String>,
    busy: Option<String>,
    status: (String, Tone),
    generation: u64,
    jobs: Option<Sender<(u64, Job)>>,
    mail: Option<Receiver<Mail>>,
    answer: Rc<RefCell<Option<Vec<Change>>>>,
    waker: Option<Waker>,
}

impl Lookup {
    pub fn new(album: &Album, theme: Theme, app_id: &str, answer: Rc<RefCell<Option<Vec<Change>>>>) -> Lookup {
        let line = format!(
            "{} — {} · {} files · {}",
            album.artist(),
            album.title(),
            album.tracks.len(),
            super::clock(album.seconds())
        );
        Lookup {
            theme,
            app_id: app_id.into(),
            query: lookup::query(album),
            album: Arc::new(album.clone()),
            album_line: line,
            candidates: Vec::new(),
            fits: HashMap::new(),
            selected: None,
            releases: HashMap::new(),
            release: None,
            pairs: Vec::new(),
            first_release: true,
            items: Vec::new(),
            ticks: Vec::new(),
            ticks_for: None,
            busy: None,
            status: (String::new(), Tone::Note),
            generation: 0,
            jobs: None,
            mail: None,
            answer,
            waker: None,
        }
    }

    fn send(&mut self, job: Job) {
        self.generation += 1;
        if let Some(j) = &self.jobs {
            let _ = j.send((self.generation, job));
        }
    }

    fn search(&mut self, tagged: Option<String>) {
        let id = lookup::release_id_from(&self.query);
        self.busy =
            Some(if id.is_some() { "Reading that release from MusicBrainz…" } else { "Searching MusicBrainz…" }.into());
        self.status = ("searching MusicBrainz…".into(), Tone::Note);
        let query = self.query.clone();
        self.send(Job::Search { query, tagged });
    }

    fn pick(&mut self, i: usize) {
        let Some(c) = self.candidates.get(i) else { return };
        self.selected = Some(i);
        let id = c.id.clone();
        if let Some(r) = self.releases.get(&id).cloned() {
            self.show(r);
        } else {
            self.status = ("reading the release…".into(), Tone::Note);
            self.send(Job::Release(id));
        }
    }

    fn show(&mut self, r: MbRelease) {
        self.pairs = lookup::pair(&self.album, &r);
        self.fits.insert(r.id.clone(), lookup::fit_percent(&self.pairs));
        self.release = Some(r);
        self.retake();
    }

    /// The list of what to take, keeping ticks over a change of year.
    fn retake(&mut self) {
        let Some(r) = &self.release else { return };
        let keep = self.ticks_for.as_deref() == Some(r.id.as_str());
        let before = std::mem::take(&mut self.ticks);
        self.items = lookup::take(&self.album, r, &self.pairs, self.first_release);
        let trusted = lookup::fit_percent(&self.pairs) >= GOOD_FIT;
        self.ticks = self
            .items
            .iter()
            .enumerate()
            .map(
                |(i, it)| {
                    if keep && i < before.len() { before[i] && !it.changes.is_empty() } else { it.on && trusted }
                },
            )
            .collect();
        self.ticks_for = Some(r.id.clone());
        self.count();
    }

    fn chosen(&self) -> Vec<Change> {
        self.items.iter().zip(&self.ticks).filter(|(_, on)| **on).flat_map(|(it, _)| it.changes.clone()).collect()
    }

    fn count(&mut self) {
        let Some(r) = &self.release else { return };
        let chosen = self.chosen().len();
        let paired = self.pairs.iter().filter(|p| p.file.is_some() && p.track.is_some()).count();
        let fit = lookup::fit_percent(&self.pairs);
        self.status = if fit < GOOD_FIT && chosen == 0 {
            (format!("{} fits {fit}%: nothing ticked; tick by hand only if you are sure", r.title), Tone::Fixable)
        } else {
            (
                format!(
                    "{} selected · {paired} of {} files paired · {chosen} change{} chosen",
                    r.title,
                    self.album.tracks.len(),
                    if chosen == 1 { "" } else { "s" }
                ),
                if fit < GOOD_FIT { Tone::Fixable } else { Tone::Clean },
            )
        };
    }

    fn release_row(&self, i: usize, c: &Candidate, t: &Theme) -> Element<Msg> {
        let files = self.album.tracks.len();
        let here = self.selected == Some(i);
        let tracks = format!("{files} of {} tracks", c.tracks);
        let fit = self.fits.get(&c.id).map(|f| format!("{f}%")).unwrap_or_default();
        let mut tags: Vec<Element<Msg>> = vec![{
            let l = label(tracks.clone()).size(11.0);
            if c.tracks == files || here { l } else { l.color(t.accent) }
        }];
        if c.tagged {
            tags.push(label("your files' release").size(11.0).weight(600));
        }
        tags.push(space().width(Length::FILL));
        tags.push(label(fit.clone()).size(11.0).weight(700));
        let spoken = [
            c.title.clone(),
            c.line(),
            c.codes(),
            tracks,
            if c.tagged { "your files' release".into() } else { String::new() },
            if fit.is_empty() { String::new() } else { format!("fit {fit}") },
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        let soft = |l: Element<Msg>| if here { l } else { l.dim() };
        button(
            column(vec![
                label(c.title.clone()).size(13.0).weight(600).elide().width(Length::FILL),
                soft(label(c.line()).size(11.0).elide().width(Length::FILL)),
                soft(label(c.codes()).size(11.0).elide().width(Length::FILL)),
                row(tags).spacing(8.0).align(Align::Center).width(Length::FILL),
            ])
            .spacing(2.0)
            .width(Length::FILL),
        )
        .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
        .padding(Padding::hv(6.0, 10.0))
        .width(Length::FILL)
        .on_press(Msg::Pick(i))
        .name(format!("Release: {spoken}"))
    }

    fn left(&self, t: &Theme) -> Element<Msg> {
        let mut items: Vec<Element<Msg>> = vec![
            row(vec![
                label(format!("Releases · {}", self.candidates.len())).size(11.0).dim().weight(600),
                space().width(Length::FILL),
                label("best fit first").size(11.0).dim(),
            ])
            .width(Length::FILL),
        ];
        if let Some(b) = &self.busy {
            items.push(
                panel(label(b.clone()).size(12.0).name(format!("Busy: {b}")))
                    .color(t.card)
                    .radius(6.0)
                    .padding(Padding::hv(6.0, 10.0))
                    .width(Length::FILL),
            );
        }
        let rows: Vec<Element<Msg>> =
            self.candidates.iter().enumerate().map(|(i, c)| self.release_row(i, c, t)).collect();
        items.push(scroll(column(rows).spacing(2.0).width(Length::FILL)).width(Length::FILL).height(Length::FILL));
        column(items).spacing(8.0).width(Length::Fixed(RELEASES)).height(Length::FILL)
    }

    fn right(&self, t: &Theme) -> Element<Msg> {
        let Some(r) = &self.release else {
            return panel(label("Pick a release on the left.").dim()).padding(Padding::all(18.0)).width(Length::FILL);
        };
        let year4 = r.date.get(..4).unwrap_or("");
        let title = [r.title.as_str(), r.formats.as_str(), year4]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let n = format!("{} tracks", r.tracks.len());
        let codes = [r.label.as_str(), r.catalog.as_str(), r.barcode.as_str(), r.country.as_str(), n.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let art = match (r.art_front, r.art_back) {
            (true, true) => "art: front + back",
            (true, false) => "art: front only",
            _ => "art: none",
        };
        let head = |w: &str, width: Length| label(w).size(11.0).dim().weight(600).width(width);
        let mut pair_rows: Vec<Element<Msg>> = vec![
            row(vec![
                head("Your file", Length::FILL),
                head("MusicBrainz track", Length::FILL),
                head("Yours", Length::Fixed(44.0)),
                head("Theirs", Length::Fixed(44.0)),
                head("Fit", Length::Fixed(110.0)),
            ])
            .spacing(8.0)
            .width(Length::FILL),
        ];
        for p in &self.pairs {
            let file = p.file.map(|i| &self.album.tracks[i]);
            let track = p.track.map(|i| &r.tracks[i]);
            let name = file.map_or("—".into(), |f| f.name());
            let theirs = track.map_or("—".into(), |t| {
                if t.discs > 1 { format!("{}.{} {}", t.disc, t.number, t.title) } else { t.title.clone() }
            });
            let yours = file.map(|f| super::clock(f.seconds)).unwrap_or_default();
            let their_len =
                track.and_then(|t| t.length_ms).map(|ms| super::clock(ms as f64 / 1000.0)).unwrap_or_default();
            let fit = label(p.fit.clone()).size(11.0).width(Length::Fixed(110.0));
            let fit = if matches!(p.tone, Tone::Clean | Tone::Note) { fit.dim() } else { fit.color(t.accent) };
            pair_rows.push(
                row(vec![
                    label(name.clone()).size(12.0).elide().width(Length::FILL),
                    label(theirs.clone()).size(12.0).elide().width(Length::FILL),
                    label(yours.clone()).size(11.0).dim().width(Length::Fixed(44.0)),
                    label(their_len.clone()).size(11.0).dim().width(Length::Fixed(44.0)),
                    fit,
                ])
                .spacing(8.0)
                .width(Length::FILL)
                .name(format!("Pair: {name} with {theirs}, yours {yours}, theirs {their_len}, {}", p.fit)),
            );
        }
        let first = if r.first_release_date.is_empty() { &r.date } else { &r.first_release_date };
        let or_unknown = |s: &str| if s.is_empty() { "unknown".to_string() } else { s.to_string() };
        let mut take_rows: Vec<Element<Msg>> = Vec::new();
        for (i, it) in self.items.iter().enumerate() {
            let on = self.ticks.get(i).copied().unwrap_or(false);
            let has = !it.changes.is_empty();
            let mark = label(it.mark()).size(11.0).width(Length::Fixed(64.0));
            take_rows.push(
                row(vec![
                    // Kept to the left, the label beside its box (the space takes the rest).
                    row(vec![
                        checkbox(on, it.label.clone())
                            .on_press_if(has, Msg::Tick(i))
                            .name(format!("Take {}: {} → {}", it.label, it.now, it.theirs)),
                        space().width(Length::FILL),
                    ])
                    .width(Length::Fixed(220.0)),
                    label(it.now.clone()).size(12.0).dim().elide().width(Length::FILL),
                    label(it.theirs.clone()).size(12.0).elide().width(Length::FILL),
                    if has { mark.color(t.accent) } else { mark.dim() },
                ])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
        }
        let chosen = self.chosen();
        let adds = chosen.iter().filter(|c| c.kind() == vergence_marginal::change::Kind::Add).count();
        let same = self.items.iter().filter(|i| i.changes.is_empty()).count();
        column(vec![
            label(title).size(16.0).weight(700).elide().width(Length::FILL),
            label(codes).size(11.0).dim().elide().width(Length::FILL),
            label(art).size(11.0).dim(),
            panel(scroll(column(pair_rows).spacing(4.0).width(Length::FILL)).width(Length::FILL).height(Length::FILL))
                .color(t.card)
                .radius(6.0)
                .padding(Padding::all(8.0))
                .width(Length::FILL)
                .height(Length::Fixed(190.0)),
            row(vec![
                label("What to take from this release").size(13.0).weight(700).width(Length::FILL),
                label(format!("+{adds} add  ~{} change  {same} same", chosen.len() - adds)).size(11.0).dim(),
            ])
            .align(Align::Center)
            .width(Length::FILL),
            row(vec![
                label("Year").size(11.0).dim(),
                radio(self.first_release, format!("The album's first release: {}", or_unknown(first)))
                    .on_press(Msg::FirstRelease(true))
                    .name("Year of the first release"),
                radio(!self.first_release, format!("This pressing: {}", or_unknown(&r.date)))
                    .on_press(Msg::FirstRelease(false))
                    .name("Year of this pressing"),
            ])
            .spacing(12.0)
            .align(Align::Center),
            scroll(column(take_rows).spacing(4.0).width(Length::FILL)).width(Length::FILL).height(Length::FILL),
        ])
        .spacing(8.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }
}

/// The network side: one Web, MusicBrainz's pace kept across requests.
fn worker(album: Arc<Album>, jobs: Receiver<(u64, Job)>, out: Sender<Mail>, waker: Waker) {
    let offline = std::env::var_os("VERGENCE_MARGINAL_NO_NETWORK").is_some();
    let web = if offline { None } else { Web::new() };
    let why = if offline {
        "not asked (VERGENCE_MARGINAL_NO_NETWORK is set)"
    } else {
        "Vergence's TLS helper is not installed"
    };
    let mut cache: HashMap<String, MbRelease> = HashMap::new();
    let mut fetch = |web: &Web, id: &str| -> Result<Option<MbRelease>, String> {
        if let Some(r) = cache.get(id) {
            return Ok(Some(r.clone()));
        }
        let r = web.release(id)?.map(|v| lookup::release(&v));
        if let Some(r) = &r {
            cache.insert(id.to_string(), r.clone());
        }
        Ok(r)
    };
    while let Ok((generation, job)) = jobs.recv() {
        // Only the newest question is answered: older ones are dropped.
        let (mut generation, mut job) = (generation, job);
        while let Ok((g, j)) = jobs.try_recv() {
            (generation, job) = (g, j);
        }
        let mail = match (job, &web) {
            (Job::Search { .. }, None) => Mail::Searched { generation, result: Err(why.into()) },
            (Job::Release(id), None) => Mail::Release { generation, id, result: Err(why.into()) },
            (Job::Search { query, tagged }, Some(web)) => {
                let result = (|| {
                    if let Some(id) = lookup::release_id_from(&query) {
                        let tagged =
                            album.field(fields::MUSICBRAINZ_RELEASE).is_some_and(|t| t.eq_ignore_ascii_case(&id));
                        return Ok(fetch(web, &id)?.map(|r| vec![r.candidate(tagged)]).unwrap_or_default());
                    }
                    let mut list =
                        web.search_releases(&query)?.map(|v| lookup::candidates(&v, &album)).unwrap_or_default();
                    if let Some(t) = tagged.filter(|t| list.iter().all(|c| !c.id.eq_ignore_ascii_case(t)))
                        && let Some(r) = fetch(web, &t)?
                    {
                        list.insert(0, r.candidate(true));
                    }
                    Ok(list)
                })();
                Mail::Searched { generation, result }
            }
            (Job::Release(id), Some(web)) => {
                let result = fetch(web, &id).map(|r| r.map(Box::new));
                Mail::Release { generation, id, result }
            }
        };
        if out.send(mail).is_err() {
            return;
        }
        waker.wake();
    }
}

impl Program for Lookup {
    type Message = Msg;

    fn title(&self) -> String {
        format!("Look up — {}", self.album.title())
    }

    fn app_id(&self) -> String {
        self.app_id.clone()
    }

    fn theme(&self) -> Theme {
        self.theme.clone()
    }

    fn waker(&mut self, waker: Waker) {
        let (jobs, jobs_in) = channel();
        let (out, mail) = channel();
        let (album, w) = (self.album.clone(), waker.clone());
        std::thread::spawn(move || worker(album, jobs_in, out, w));
        self.jobs = Some(jobs);
        self.mail = Some(mail);
        self.waker = Some(waker);
        // The release the files carry is the first thing to look at.
        let tagged = self.album.field(fields::MUSICBRAINZ_RELEASE).map(str::to_string);
        self.search(tagged);
    }

    fn woken(&mut self, _window: &mut Window) -> bool {
        let mail: Vec<Mail> = self.mail.as_ref().map(|m| m.try_iter().collect()).unwrap_or_default();
        let any = !mail.is_empty();
        for m in mail {
            match m {
                Mail::Searched { generation, result } if generation == self.generation => {
                    self.busy = None;
                    match result {
                        Ok(list) => {
                            let n = list.len();
                            self.candidates = list;
                            self.selected = None;
                            self.release = None;
                            self.status = if n == 0 {
                                ("nothing found: try fewer words, or paste a release link".into(), Tone::Fixable)
                            } else {
                                (format!("found {n} release{}", if n == 1 { "" } else { "s" }), Tone::Clean)
                            };
                            if n > 0 {
                                self.pick(0);
                            }
                        }
                        Err(e) => self.status = (format!("MusicBrainz: {e}"), Tone::Missing),
                    }
                }
                Mail::Release { generation, id, result } if generation == self.generation => match result {
                    Ok(Some(r)) => {
                        self.releases.insert(id, (*r).clone());
                        self.show(*r);
                    }
                    Ok(None) => self.status = ("MusicBrainz no longer has that release".into(), Tone::Fixable),
                    Err(e) => self.status = (format!("MusicBrainz: {e}"), Tone::Missing),
                },
                _ => {}
            }
        }
        any
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let chosen = self.chosen().len();
        let add = match chosen {
            0 => "Add to Pending".to_string(),
            1 => "Add 1 change to Pending".to_string(),
            n => format!("Add {n} changes to Pending"),
        };
        let (status, tone) = &self.status;
        let status = label(status.clone()).size(11.0).elide().width(Length::FILL).name(format!("Status: {status}"));
        let status = if matches!(tone, Tone::Clean | Tone::Note) { status.dim() } else { status.color(t.accent) };
        panel(
            column(vec![
                row(vec![
                    label("Look up on MusicBrainz").size(18.0).weight(700),
                    label(self.album_line.clone()).dim().elide().width(Length::FILL),
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
                row(vec![
                    field(self.query.clone(), Msg::Query).search().on_submit(Msg::Search).name("Search MusicBrainz"),
                    button(label("Search").size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(5.0, 14.0))
                        .on_press_if(self.busy.is_none() && !self.query.trim().is_empty(), Msg::Search)
                        .name("Search"),
                ])
                .spacing(8.0)
                .align(Align::Center)
                .width(Length::FILL),
                label("From the tags: artist and album · or paste a MusicBrainz release link to go straight to it")
                    .size(11.0)
                    .dim(),
                rule(),
                row(vec![self.left(t), self.right(t)]).spacing(18.0).height(Length::FILL),
                rule(),
                row(vec![
                    status,
                    label("Adds to Pending · nothing is written until Write").size(11.0).dim(),
                    button(label("Cancel").size(12.0))
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press(Msg::Cancel)
                        .name("Cancel"),
                    button(label(add.clone()).size(12.0))
                        .look(ButtonLook::Accent)
                        .padding(Padding::hv(4.0, 14.0))
                        .on_press_if(chosen > 0, Msg::Add)
                        .name(add),
                ])
                .spacing(10.0)
                .align(Align::Center)
                .width(Length::FILL),
            ])
            .spacing(10.0)
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .color(t.page)
        .padding(Padding { top: 14.0 + t.top, bottom: 10.0, left: 18.0, right: 18.0 })
        .radius(0.0)
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, message: Msg, window: &mut Window) {
        match message {
            Msg::Query(q) => self.query = q,
            Msg::Search => {
                if !self.query.trim().is_empty() {
                    self.search(None);
                }
            }
            Msg::Pick(i) => {
                if self.selected != Some(i) {
                    self.pick(i);
                }
            }
            Msg::FirstRelease(on) => {
                self.first_release = on;
                self.retake();
            }
            Msg::Tick(i) => {
                if let Some(t) = self.ticks.get_mut(i) {
                    *t = !*t;
                }
                self.count();
            }
            Msg::Add => {
                let changes = self.chosen();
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
            min: (1000.0, 720.0),
            max: (0.0, 0.0),
            alone: false,
            frosted: false,
            glass: 0.0,
        }
    }
}
