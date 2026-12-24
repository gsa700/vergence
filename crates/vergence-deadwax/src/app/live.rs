//! The window's side of a real rip. A worker reads the disc, asks MusicBrainz
//! and AccurateRip, and files the album. This file is not in the tests or
//! the picture build, and it does not run unless the session may touch the drive.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vergence_deadwax::drive::OffsetSearch;
use vergence_deadwax::filing::{Filing, FolderStyle};
use vergence_deadwax::json::JsonRead;
use vergence_deadwax::names;
use vergence_deadwax::release;
use vergence_widgets::Window;
use vergence_widgets::ask::{Ask, Said};

use super::device::{self, Seen, Shelf};
use super::disc::{self, Msg};
use super::inbox::Inbox;
use super::run::{self, Album, Outcome};
use super::{APP_ID, Deadwax, bar, intake, lyrics, rip};

enum Mail {
    Look(Seen),
    /// A different disc is in, during an offset measurement that needs another.
    Swapped {
        generation: u64,
        seen: Seen,
    },
    /// The last disc has left the drive and another is in.
    Arrived {
        generation: u64,
    },
    Measured(Result<OffsetSearch, String>),
    Ejected(Result<(), String>),
    /// The codes and gaps of the disc with this id have been read.
    Codes(String),
    /// Spellings for one library. Applied only while that scan is the one in flight.
    Artists {
        library: PathBuf,
        artists: BTreeMap<String, String>,
    },
    /// The folder a rip log names for this disc. Applied only while that scan is in flight.
    DiscFound {
        library: PathBuf,
        disc_id: String,
        found: Option<PathBuf>,
    },
    /// The release a pasted link named, for the disc with this id.
    Linked {
        disc_id: String,
        result: Result<Box<device::OptionDisc>, String>,
    },
    /// Whether the album folder we would write is already there.
    Path {
        path: PathBuf,
        exists: bool,
    },
    /// The front cover of one release, or that none came.
    Cover {
        release: String,
        cover: Option<Arc<run::SavedCover>>,
    },
    Removed(Result<bool, String>),
    Filed(FiledNews),
    LogOpened(bool),
}

struct FiledNews {
    directory: PathBuf,
    files: Vec<String>,
    summary: String,
    log_file: Option<PathBuf>,
    counts: intake::Counts,
}

pub(crate) struct Seat {
    seen: bool,
    started: bool,
    busy: bool,
    mail: Inbox<Mail>,
    shelf: Option<Shelf>,
    handle: Option<run::Handle>,
    made: Option<PathBuf>,
    folder: Option<PathBuf>,
    library: PathBuf,
    log_file: Option<PathBuf>,
    asking: bool,
    remove: bool,
    said: Rc<Cell<Option<Said>>>,
    /// Close the window once the read in flight has ended.
    close_when_done: bool,
    filing: Filing,
    wants_back: bool,
    described: bool,
    artists: Option<(PathBuf, BTreeMap<String, String>)>,
    /// Disc id, and the album folder whose log records it.
    disc_hit: Option<(String, Option<PathBuf>)>,
    /// The library an artist scan is reading. A second scan waits.
    artists_pending: Option<PathBuf>,
    /// The library and disc id a log scan is reading.
    disc_pending: Option<(PathBuf, String)>,
    album_path: Option<PathBuf>,
    path_wanted: Option<PathBuf>,
    path_pending: Option<PathBuf>,
    path_hit: Option<(PathBuf, bool)>,
    offset_so_far: Option<OffsetSearch>,
    offset_cds: i32,
    offset_lines: Vec<String>,
    awaiting_next: bool,
    watch_gen: u64,
    watch_stop: Option<Arc<AtomicBool>>,
    checking: bool,
    /// The release last asked about, and the cover that came for it.
    cover: Option<(String, Option<Arc<run::SavedCover>>)>,
    /// The release a cover is being fetched for. An answer for another is dropped.
    cover_pending: Option<String>,
    /// A pasted link is being looked up. A second press waits for it.
    linking: bool,
}

impl Seat {
    pub(crate) fn new() -> Seat {
        Seat {
            // The server treats a new window as already seen and sends Seen
            // only when that changes (minimized, or the session locks).
            // Starting false waits for an event that never arrives, so the
            // drive is never read.
            seen: true,
            started: false,
            busy: false,
            mail: Inbox::new(),
            shelf: None,
            handle: None,
            made: None,
            folder: None,
            library: run::choices_from(&vergence_widgets::desktop_text()).library,
            log_file: None,
            asking: false,
            remove: false,
            said: Rc::new(Cell::new(None)),
            close_when_done: false,
            filing: Filing::default(),
            wants_back: false,
            described: false,
            artists: None,
            disc_hit: None,
            artists_pending: None,
            disc_pending: None,
            album_path: None,
            path_wanted: None,
            path_pending: None,
            path_hit: None,
            offset_so_far: None,
            offset_cds: 0,
            offset_lines: Vec::new(),
            awaiting_next: false,
            watch_gen: 0,
            watch_stop: None,
            checking: false,
            cover: None,
            cover_pending: None,
            linking: false,
        }
    }
}

pub(crate) fn on_seen(app: &mut Deadwax, seen: bool) {
    app.seat.seen = seen;
    if seen {
        kick(app);
    }
}

pub(crate) fn on_waker(app: &mut Deadwax) {
    kick(app);
}

fn kick(app: &mut Deadwax) {
    if !app.seat.seen || app.seat.started || app.waker.is_none() || !run::may_touch_drive() {
        return;
    }
    app.seat.started = true;
    lyrics::start();
    app.disc.page = disc::Page::Reading;
    spawn_look(app);
}

pub(crate) fn on_message(app: &mut Deadwax, message: Msg, window: &mut Window) {
    match message {
        Msg::ToggleLog => {
            if let Some(page) = &mut app.rip {
                page.toggle_log();
            }
        }
        Msg::AskStop => ask_stop(app, window),
        Msg::RemovePartial => ask_remove(app, window),
        Msg::Rip => start_rip(app),
        Msg::Measure => start_measure(app),
        Msg::Eject | Msg::NextDisc => start_eject(app),
        Msg::Again => {
            if !app.seat.busy && run::may_touch_drive() {
                look_again(app);
            }
        }
        Msg::ViewLog => view_log(app),
        Msg::OpenFolder => open_folder(app),
        Msg::Choose(index) => {
            choose(app, index);
            place(app);
        }
        Msg::UseLink => use_link(app),
        Msg::Year(_) | Msg::Set(_) | Msg::Artist(_) | Msg::YearText(_) | Msg::Album(_) | Msg::Track(_, _) => {
            disc::update(&mut app.disc, message);
            place(app);
        }
        other => disc::update(&mut app.disc, other),
    }
}

/// The window was asked to close. A rip in flight asks the Stop question
/// and closes only after that read has ended. Keep ripping leaves it open.
pub(crate) fn close_asked(app: &mut Deadwax, window: &mut Window) -> bool {
    if app.seat.handle.is_none() {
        return true;
    }
    app.seat.close_when_done = true;
    let stopping = app.seat.handle.as_ref().is_some_and(|handle| handle.snapshot().stopping);
    if !app.seat.asking && !stopping {
        ask_stop(app, window);
    }
    false
}

pub(crate) fn on_woken(app: &mut Deadwax, window: &mut Window) -> bool {
    let mut changed = false;
    if let Some(said) = app.seat.said.take() {
        changed = true;
        app.seat.asking = false;
        if said == Said::Go && app.seat.remove {
            remove_now(app);
        } else if said == Said::Go
            && let Some(handle) = &app.seat.handle
        {
            handle.stop();
        } else if said == Said::Stay {
            app.seat.close_when_done = false;
        }
        app.seat.remove = false;
    }
    let mut close_now = false;
    if let Some(handle) = &app.seat.handle {
        let state = handle.snapshot();
        if let Some(page) = &mut app.rip {
            page.show(&state);
            changed = true;
        }
        if state.outcome.is_some() {
            let outcome = state.outcome.clone();
            let done = state.done.clone();
            app.seat.handle = None;
            app.seat.busy = false;
            close_now = app.seat.close_when_done;
            app.seat.close_when_done = false;
            if let Some(outcome) = outcome {
                finish(app, outcome, &done, run::back_note(&state.log));
            }
            changed = true;
        }
    }
    for mail in app.seat.mail.drain() {
        // A swapped letter from a watch that was already stopped must not
        // clear busy: Measure could start a second time beside the one in hand.
        let in_hand = match &mail {
            Mail::Look(_) | Mail::Measured(_) | Mail::Ejected(_) => true,
            Mail::Swapped { generation, .. } => *generation == app.seat.watch_gen && app.seat.awaiting_next,
            _ => false,
        };
        if in_hand {
            app.seat.busy = false;
        }
        apply(app, mail);
        changed = true;
    }
    if close_now {
        window.close();
    }
    changed
}

fn look_again(app: &mut Deadwax) {
    stop_watch(app);
    if let Some(shelf) = &app.seat.shelf {
        shelf.codes.stop();
    }
    app.disc.page = disc::Page::Reading;
    app.rip = None;
    app.intake = None;
    app.step = bar::DISC;
    spawn_look(app);
}

fn spawn_look(app: &mut Deadwax) {
    let Some(waker) = app.waker.clone() else { return };
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-look".into()).spawn(move || {
        let seen = device::look();
        mail.post(Mail::Look(seen));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
    if spawned.is_err() {
        app.seat.started = false;
        app.disc.page = disc::Page::Empty;
    }
}

fn stop_watch(app: &mut Deadwax) {
    if let Some(stop) = app.seat.watch_stop.take() {
        stop.store(true, Ordering::Relaxed);
    }
    app.seat.watch_gen = app.seat.watch_gen.wrapping_add(1);
}

fn start_measure(app: &mut Deadwax) {
    if app.seat.busy || !run::may_touch_drive() {
        return;
    }
    let Some(shelf) = app.seat.shelf.clone() else { return };
    let Some(waker) = app.waker.clone() else { return };
    stop_watch(app);
    app.disc.page = disc::Page::Reading;
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-measure".into()).spawn(move || {
        let result = device::measure(&shelf);
        mail.post(Mail::Measured(result));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
    if spawned.is_err()
        && let Some(shelf) = app.seat.shelf.clone()
    {
        show_shelf(app, shelf);
    }
}

/// After several offsets, watch for the next disc and measure it.
fn start_watch(app: &mut Deadwax) {
    if !app.seat.awaiting_next || !run::may_touch_drive() {
        return;
    }
    let Some(waker) = app.waker.clone() else { return };
    let (device, previous) = {
        let Some(shelf) = app.seat.shelf.as_ref() else { return };
        (shelf.device.clone(), shelf.disc_id.clone())
    };
    stop_watch(app);
    let generation = app.seat.watch_gen;
    let stop = Arc::new(AtomicBool::new(false));
    app.seat.watch_stop = Some(Arc::clone(&stop));
    let mail = app.seat.mail.clone();
    let _ = std::thread::Builder::new().name("deadwax-watch".into()).spawn(move || {
        device::wait_for_change(&device, Some(&previous), &stop);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let seen = device::look();
        if stop.load(Ordering::Relaxed) {
            return;
        }
        mail.post(Mail::Swapped { generation, seen });
        waker.wake();
    });
}

/// Watches for the next disc to read. A disc still in the drive does not
/// count until it has been out, so a filed album's page stays up, and a disc
/// that could not be read is not read over and over.
fn watch_for_disc(app: &mut Deadwax) {
    if !run::may_touch_drive() {
        return;
    }
    let Some(waker) = app.waker.clone() else { return };
    let device = app.seat.shelf.as_ref().map(|shelf| shelf.device.clone());
    let Some(device) = device.or_else(vergence_deadwax::drive::found_device) else { return };
    stop_watch(app);
    let generation = app.seat.watch_gen;
    let stop = Arc::new(AtomicBool::new(false));
    app.seat.watch_stop = Some(Arc::clone(&stop));
    let mail = app.seat.mail.clone();
    let _ = std::thread::Builder::new().name("deadwax-watch".into()).spawn(move || {
        device::wait_for_change(&device, None, &stop);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        mail.post(Mail::Arrived { generation });
        waker.wake();
    });
}

fn start_eject(app: &mut Deadwax) {
    if app.seat.busy || !run::may_touch_drive() {
        return;
    }
    let Some(device) = app.seat.shelf.as_ref().map(|shelf| shelf.device.clone()) else {
        // No disc was read. Still open the tray of the drive sysfs named.
        let Some(device) = vergence_deadwax::drive::found_device() else { return };
        return eject_device(app, device);
    };
    eject_device(app, device);
}

fn eject_device(app: &mut Deadwax, device: PathBuf) {
    stop_watch(app);
    let Some(waker) = app.waker.clone() else { return };
    let mail = app.seat.mail.clone();
    let codes = app.seat.shelf.as_ref().map(|shelf| Arc::clone(&shelf.codes));
    let spawned = std::thread::Builder::new().name("deadwax-eject".into()).spawn(move || {
        let result = device::eject(&device, codes.as_deref());
        mail.post(Mail::Ejected(result));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
}

fn start_rip(app: &mut Deadwax) {
    if app.seat.busy || app.seat.checking || !run::may_touch_drive() {
        return;
    }
    let Some(prepared) = prepare(app) else { return };
    let Some(waker) = app.waker.clone() else { return };
    let handle = run::Handle::new();
    if let Some(cover) = picked_cover(app) {
        handle.set_cover(cover);
    }
    app.rip = Some(rip::Rip::begin(
        prepared.title.clone(),
        // The page shows the year too. The line alone names the folder.
        if prepared.album.year.is_empty() {
            prepared.line.clone()
        } else {
            format!("{} · {}", prepared.line, prepared.album.year)
        },
        prepared.rows.clone(),
        &prepared.album.toc,
    ));
    // The list starts over, whatever a hand did to the last disc's.
    app.tracks_index = None;
    app.placed = None;
    app.hand_at = None;
    app.intake = None;
    app.step = bar::RIP;
    app.seat.handle = Some(handle.share());
    app.seat.library = prepared.choices.library.clone();
    app.seat.filing = prepared.choices.filing;
    app.seat.wants_back = prepared.choices.wants_back();
    app.seat.described = prepared.described;
    stop_watch(app);
    let spawned = std::thread::Builder::new().name("deadwax-rip".into()).spawn(move || {
        device::run_rip(
            &prepared.album,
            &prepared.choices,
            (&prepared.device, &prepared.codes),
            prepared.keep_own,
            prepared.search_for.as_ref().map(|(artist, title)| (artist.as_str(), title.as_str())),
            &handle,
            &waker,
        );
    });
    app.seat.busy = spawned.is_ok();
    if spawned.is_err() {
        app.seat.handle = None;
        app.rip = None;
        app.step = bar::DISC;
    }
}

struct Prepared {
    album: Album,
    choices: run::Choices,
    device: PathBuf,
    codes: Arc<device::Codes>,
    keep_own: bool,
    search_for: Option<(String, String)>,
    title: String,
    line: String,
    rows: Vec<(u32, String, String)>,
    described: bool,
}

fn prepare(app: &Deadwax) -> Option<Prepared> {
    let shelf = app.seat.shelf.as_ref()?;
    let offset = shelf.offset?;
    let choices = run::choices_from(&vergence_widgets::desktop_text());
    let built = build_album(app, shelf, &choices, offset)?;
    let disc::Page::Known(known) = &app.disc.page else { return None };
    if !disc::can_rip(known) {
        return None;
    }
    Some(built)
}

fn build_album(app: &Deadwax, shelf: &Shelf, choices: &run::Choices, offset: i32) -> Option<Prepared> {
    let (release, medium, artist, year, session_title, own_title, set) = if let Some(index) =
        disc::chosen_index(&app.disc.page)
    {
        let option = shelf.options.get(index)?;
        let artist = credit(&option.release);
        let session_title = release::disc_title(&option.release, &option.medium, false).ok()?;
        let original = run::year_of(&option.release, "");
        let edition = option.candidate.date.as_deref().and_then(verge_year).unwrap_or_else(|| original.clone());
        let year = if disc::use_original_year(&app.disc.page) { original } else { edition };
        let own = option
            .candidate
            .medium_title
            .clone()
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| option.candidate.title.clone());
        let set = option.candidate.media_count > 1;
        (option.release.clone(), option.medium.clone(), artist, year, session_title, own, set)
    } else {
        let hand = disc::hand(&app.disc.page)?;
        let tracks: Vec<(i32, &str)> = hand.tracks.iter().map(|(number, title)| (*number, title.as_str())).collect();
        let release = run::described_release(&hand.artist, &hand.year, &hand.album, &tracks).ok()?;
        let medium = release.get("media").and_then(JsonRead::as_array)?.first()?.clone();
        (release, medium, hand.artist.clone(), hand.year.clone(), hand.album.clone(), hand.album.clone(), false)
    };
    let described = disc::chosen_index(&app.disc.page).is_none();
    let folder_artist = spelling_for(app, &release, choices);
    let album = Album {
        cue: Album::cue_from_toc(&shelf.toc, &shelf.control),
        copy_permitted: run::copy_permitted(&shelf.control),
        toc: shelf.toc.clone(),
        release,
        medium,
        year: year.clone(),
        blocks: shelf.blocks.clone(),
        absent: shelf.absent,
        offset: Some(offset),
        drive: shelf.drive.clone(),
        is_cdr: None,
        speed_limit: run::speed_of(app.disc.speed),
        gaps_read: false,
        folder_artist,
        keep_disambiguation: false,
    };
    let rows = track_rows(&album);
    let keep_own = set && disc::keep_own(&app.disc.page);
    let search_for = (choices.post_rip && keep_own).then(|| (artist.clone(), own_title.clone()));
    Some(Prepared {
        title: session_title,
        line: artist,
        choices: choices.clone(),
        device: shelf.device.clone(),
        codes: Arc::clone(&shelf.codes),
        album,
        keep_own,
        search_for,
        rows,
        described,
    })
}

fn apply(app: &mut Deadwax, mail: Mail) {
    match mail {
        Mail::Look(Seen::NoDrive) => {
            app.disc.page = disc::Page::Empty;
            app.note.clear();
            watch_for_disc(app);
        }
        Mail::Look(Seen::Empty { model }) => {
            app.disc.page = disc::Page::Empty;
            app.note = model;
            watch_for_disc(app);
        }
        Mail::Look(Seen::Failed(message)) => {
            app.disc.page = disc::Page::Empty;
            app.disc.notice = Some(message);
            watch_for_disc(app);
        }
        Mail::Look(Seen::Disc(shelf)) => {
            if app.seat.awaiting_next {
                app.seat.shelf = Some(*shelf);
                start_measure(app);
            } else {
                show_shelf(app, *shelf);
            }
        }
        Mail::Swapped { generation, seen } => {
            if generation != app.seat.watch_gen || !app.seat.awaiting_next {
                return;
            }
            match seen {
                Seen::Disc(shelf) => {
                    app.seat.shelf = Some(*shelf);
                    start_measure(app);
                }
                Seen::Failed(message) => {
                    app.disc.notice = Some(message);
                    start_watch(app);
                }
                Seen::Empty { .. } | Seen::NoDrive => start_watch(app),
            }
        }
        Mail::Arrived { generation } => {
            if generation == app.seat.watch_gen && !app.seat.busy && !app.seat.checking && app.seat.handle.is_none() {
                app.disc.notice = None;
                look_again(app);
            }
        }
        Mail::Measured(Ok(search)) => apply_measure(app, search),
        Mail::Measured(Err(message)) => {
            app.disc.page = disc::Page::Measure;
            app.disc.notice = Some(message);
            if let Some(model) = app.seat.shelf.as_ref().map(|shelf| bar::model_words(&shelf.identity.model)) {
                app.note = bar::drive_unmeasured(&model);
            }
            if app.seat.awaiting_next {
                start_watch(app);
            }
        }
        Mail::Ejected(Ok(())) => {
            app.rip = None;
            app.intake = None;
            app.step = bar::DISC;
            app.disc.partial = None;
            app.seat.made = None;
            if app.seat.awaiting_next {
                app.disc.page = disc::Page::Measure;
                start_watch(app);
            } else {
                app.disc.page = disc::Page::Empty;
                watch_for_disc(app);
            }
        }
        Mail::Ejected(Err(message)) => {
            if app.seat.awaiting_next {
                start_watch(app);
            } else if app.intake.is_some() || matches!(app.disc.page, disc::Page::Empty) {
                watch_for_disc(app);
            }
            match &mut app.intake {
                Some(page) => intake::note_trouble(page, message),
                None => app.disc.notice = Some(message),
            }
        }
        Mail::Artists { library, artists } => {
            if app.seat.artists_pending.as_ref() == Some(&library) {
                app.seat.artists_pending = None;
                app.seat.artists = Some((library, artists));
                place(app);
            }
        }
        Mail::DiscFound { library, disc_id, found } => {
            if app.seat.disc_pending.as_ref() == Some(&(library, disc_id.clone())) {
                app.seat.disc_pending = None;
                let kept = found.is_none()
                    && app.seat.disc_hit.as_ref().is_some_and(|(id, place)| id == &disc_id && place.is_some());
                if !kept {
                    app.seat.disc_hit = Some((disc_id, found));
                }
                place(app);
            }
        }
        Mail::Path { path, exists } => {
            if app.seat.path_pending.as_ref() == Some(&path) {
                app.seat.path_pending = None;
            }
            app.seat.path_hit = Some((path.clone(), exists));
            if let Some(wanted) = app.seat.path_wanted.clone()
                && app.seat.path_pending.is_none()
                && wanted != path
            {
                spawn_path(app, wanted);
            }
            if let Some(album) = app.seat.album_path.clone() {
                let already = already_now(app, &album);
                disc::set_already(&mut app.disc.page, already);
            }
        }
        Mail::Linked { disc_id, result } => {
            app.seat.linking = false;
            if app.seat.shelf.as_ref().is_some_and(|shelf| shelf.disc_id == disc_id) {
                add_linked(app, result);
            }
        }
        Mail::Codes(disc_id) => {
            if let Some(shelf) = app.seat.shelf.as_ref().filter(|shelf| shelf.disc_id == disc_id) {
                let (said, matches) = codes_words(shelf);
                disc::tell_codes(&mut app.disc.page, said, &matches);
            }
        }
        Mail::Cover { release, cover } => {
            if app.seat.cover_pending.as_ref() == Some(&release) {
                app.seat.cover_pending = None;
                app.seat.cover = Some((release, cover));
                want_cover(app);
            }
        }
        Mail::Removed(Ok(true)) => {
            app.disc.partial = None;
            app.seat.made = None;
        }
        Mail::Removed(Ok(false)) => {}
        Mail::Removed(Err(message)) => app.disc.notice = Some(message),
        Mail::Filed(news) => {
            app.seat.checking = false;
            app.seat.log_file = news.log_file;
            app.seat.folder = Some(news.directory.clone());
            if let Some(id) = app.seat.shelf.as_ref().map(|shelf| shelf.disc_id.clone()) {
                app.seat.disc_hit = Some((id.clone(), Some(news.directory.clone())));
                if app.seat.disc_pending.as_ref().is_some_and(|(_, pending)| pending == &id) {
                    app.seat.disc_pending = None;
                }
            }
            let folder = format!("{}/", news.directory.display());
            let cover = app.rip.as_ref().and_then(rip::Rip::cover_image);
            app.intake = Some(intake::filed(folder, news.files, news.summary, news.counts, cover));
            app.rip = None;
            app.step = bar::INTAKE;
            app.seat.made = None;
            watch_for_disc(app);
        }
        Mail::LogOpened(true) => {}
        Mail::LogOpened(false) => {
            if let Some(page) = &mut app.intake {
                intake::note_trouble(page, "The log could not be opened.");
            }
        }
    }
}

fn apply_measure(app: &mut Deadwax, search: OffsetSearch) {
    app.seat.offset_cds += 1;
    let step = disc::combine_offsets(app.seat.offset_so_far.as_ref(), &search, app.seat.offset_cds);
    match step {
        disc::OffsetStep::NoMatch { summary, guidance } => {
            note_offset(app, &summary, &guidance);
            app.seat.awaiting_next = true;
            start_watch(app);
        }
        disc::OffsetStep::Settled { offset, .. } => match app.seat.shelf.clone() {
            Some(shelf) => match save_offset(&shelf, offset) {
                Ok(()) => {
                    app.seat.offset_so_far = None;
                    app.seat.offset_cds = 0;
                    app.seat.offset_lines.clear();
                    app.seat.awaiting_next = false;
                    app.disc.measure_note = None;
                    if let Some(held) = &mut app.seat.shelf {
                        held.offset = Some(offset);
                        held.notice.retain(|line| !line.contains("offset"));
                    }
                    if let Some(held) = app.seat.shelf.clone() {
                        show_shelf(app, held);
                    }
                }
                Err(message) => {
                    app.disc.page = disc::Page::Measure;
                    app.disc.notice = Some(message);
                }
            },
            None => app.disc.notice = Some("The offset could not be saved.".into()),
        },
        disc::OffsetStep::Narrow { kept, summary, guidance, .. } => {
            app.seat.offset_so_far = Some(kept);
            note_offset(app, &summary, &guidance);
            app.seat.awaiting_next = true;
            start_watch(app);
        }
    }
}

fn note_offset(app: &mut Deadwax, summary: &str, guidance: &str) {
    app.seat.offset_lines.push(summary.to_string());
    app.disc.page = disc::Page::Measure;
    app.disc.notice = None;
    app.step = bar::DISC;
    app.disc.measure_note = Some(format!("{}\n\n{guidance}", app.seat.offset_lines.join("\n")));
}

fn save_offset(shelf: &Shelf, offset: i32) -> Result<(), String> {
    let path = super::settings::offsets_path().ok_or_else(|| "The offset could not be saved.".to_string())?;
    vergence_deadwax::drive::write_offset(
        &shelf.identity.vendor,
        &shelf.identity.model,
        &shelf.identity.revision,
        offset,
        &path,
    )
}

fn show_shelf(app: &mut Deadwax, shelf: Shelf) {
    app.disc.measure_note = None;
    let model = bar::model_words(&shelf.identity.model);
    app.note = match shelf.offset {
        Some(offset) => bar::drive_note(&model, offset),
        None => bar::drive_unmeasured(&model),
    };
    app.disc.notice = shelf.notice.first().cloned();
    app.seat.shelf = Some(shelf);
    if app.seat.shelf.as_ref().is_some_and(|shelf| shelf.offset.is_none()) {
        app.disc.page = disc::Page::Measure;
        app.step = bar::DISC;
        return;
    }
    app.disc.page = page_for(app);
    place(app);
    app.step = bar::DISC;
    start_codes(app);
}

/// Reads the codes and gaps while the page is up. It also gets the drive to
/// speed: some read slowly for their first seconds whatever they are asked.
fn start_codes(app: &mut Deadwax) {
    if !run::may_touch_drive() {
        return;
    }
    let Some(waker) = app.waker.clone() else { return };
    let Some(shelf) = &app.seat.shelf else { return };
    if !shelf.codes.begin() {
        return;
    }
    let (codes, device, toc, disc_id) =
        (Arc::clone(&shelf.codes), shelf.device.clone(), shelf.toc.clone(), shelf.disc_id.clone());
    let mail = app.seat.mail.clone();
    let read = move || {
        codes.read(&device, &toc);
        mail.post(Mail::Codes(disc_id));
        waker.wake();
        codes.keep_ready(&device, &toc);
    };
    // A thread that cannot start leaves them unread, and the rip goes on.
    if std::thread::Builder::new().name("deadwax-codes".into()).spawn(read).is_err()
        && let Some(shelf) = &mut app.seat.shelf
    {
        shelf.codes = Arc::default();
    }
}

/// The Disc page's words for the codes as they stand, and whether each
/// release's barcode is the disc's catalog number.
fn codes_words(shelf: &Shelf) -> (disc::ShownCodes, Vec<bool>) {
    let mut cue = Album::cue_from_toc(&shelf.toc, &shelf.control);
    let found = shelf.codes.found();
    if let Some(Some(codes)) = &found {
        run::add_codes(&mut cue, codes);
    }
    let catalog = cue.catalog.as_deref();
    let matches = shelf.options.iter().map(|option| option.candidate.barcode_matches(catalog)).collect();
    let start = shelf.toc.tracks()[0].start_lsn;
    let said = disc::ShownCodes {
        disc_type: run::disc_words(&cue),
        before: if start > 0 { format!("{start} sectors of gap") } else { "None".into() },
        catalog: match &found {
            None => "Reading…".into(),
            Some(Some(codes)) if !codes.catalog_unread => catalog.unwrap_or("None").into(),
            Some(_) => "Not read".into(),
        },
    };
    (said, matches)
}

fn choose(app: &mut Deadwax, index: usize) {
    let years = app.seat.shelf.as_ref().and_then(|shelf| shelf.options.get(index)).and_then(shown_years);
    disc::choose(&mut app.disc.page, index, years);
}

/// Looks up the release a pasted link names. One already in the list is picked.
fn use_link(app: &mut Deadwax) {
    if app.seat.linking || app.seat.busy {
        return;
    }
    let text = disc::link_text(&app.disc.page);
    if text.trim().is_empty() {
        return;
    }
    let Some(id) = release::release_id_from(text) else {
        disc::note_link(
            &mut app.disc.page,
            "That isn't a MusicBrainz release link. Open the edition itself (musicbrainz.org/release/…), not the \
             release group.",
        );
        return;
    };
    let Some(shelf) = &app.seat.shelf else { return };
    if let Some(index) = shelf.options.iter().position(|option| option.candidate.id == id) {
        choose(app, index);
        disc::note_link(&mut app.disc.page, "That release is in the list above, and is now picked.");
        place(app);
        return;
    }
    let (Some(waker), toc, disc_id) = (app.waker.clone(), shelf.toc.clone(), shelf.disc_id.clone()) else { return };
    disc::note_link(&mut app.disc.page, "Looking up that release…");
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-link".into()).spawn(move || {
        let result = device::linked_release(&id, &toc).map(Box::new);
        mail.post(Mail::Linked { disc_id, result });
        waker.wake();
    });
    app.seat.linking = spawned.is_ok();
}

fn add_linked(app: &mut Deadwax, result: Result<Box<device::OptionDisc>, String>) {
    // A rip already begun keeps the release it began with.
    if app.seat.handle.is_some() {
        return;
    }
    let option = match result {
        Ok(option) => *option,
        Err(why) => return disc::note_link(&mut app.disc.page, why),
    };
    let Some(shelf) = &mut app.seat.shelf else { return };
    shelf.options.push(option);
    let barcode = codes_words(shelf).1.last().copied().unwrap_or(false);
    let shown = shelf.options.last().map(|option| shown_release(option, barcode));
    if let Some(index) = shown.and_then(|shown| disc::add_release(&mut app.disc.page, shown)) {
        choose(app, index);
        place(app);
    }
}

fn shown_release(option: &device::OptionDisc, barcode: bool) -> disc::ShownRelease {
    disc::ShownRelease {
        title: option.candidate.title.clone(),
        note: note_of(&option.candidate.country, &option.candidate.date),
        detail: detail_of(&option.candidate.label, &option.candidate.catalog_number),
        barcode,
        is_set: option.candidate.media_count > 1,
    }
}

/// None when the release names no year. Two empty strings would read as the
/// years agreeing.
fn shown_years(option: &device::OptionDisc) -> Option<(String, String)> {
    Some(years_of(option)).filter(|(original, edition)| !original.is_empty() || !edition.is_empty())
}

fn page_for(app: &Deadwax) -> disc::Page {
    let Some(shelf) = &app.seat.shelf else { return disc::Page::Empty };
    let (codes, matches) = codes_words(shelf);
    let releases = shelf.options.iter().zip(matches).map(|(option, barcode)| shown_release(option, barcode)).collect();
    let tracks = shelf
        .toc
        .tracks()
        .iter()
        .filter(|track| track.is_audio)
        .map(|track| {
            let length = clock(shelf.toc.end_lsn(track.number).unwrap_or(track.start_lsn) - track.start_lsn);
            let title = shelf.options.first().and_then(|option| track_title(&option.medium, track.number));
            (format!("{:02}", track.number), length, title.unwrap_or_default())
        })
        .collect();
    let years = shelf.options.first().and_then(shown_years);
    disc::known_disc(disc::ShownDisc {
        summary: summary(&shelf.toc),
        codes,
        disc_id: shelf.disc_id.clone(),
        accuraterip: if shelf.absent {
            "This disc is not in AccurateRip.".into()
        } else if shelf.blocks.is_empty() {
            "AccurateRip was not reached.".into()
        } else {
            format!("{} pressings", shelf.blocks.len())
        },
        releases,
        tracks,
        years,
        together: String::new(),
        original_folder: String::new(),
        edition_folder: String::new(),
        already: None,
    })
}

fn place(app: &mut Deadwax) {
    want_cover(app);
    let choices = run::choices_from(&vergence_widgets::desktop_text());
    if app.seat.library != choices.library {
        app.seat.artists = None;
        app.seat.disc_hit = None;
        app.seat.artists_pending = None;
        app.seat.disc_pending = None;
    }
    app.seat.library = choices.library.clone();
    app.seat.filing = choices.filing;
    let Some(shelf) = app.seat.shelf.clone() else { return };
    let Some(offset) = shelf.offset else { return };
    let Some(prepared) = build_album(app, &shelf, &choices, offset) else { return };
    let Ok(session) = run::album_dir(&prepared.album, &choices) else { return };
    let show = if prepared.keep_own {
        prepared.search_for.as_ref().map(|(_, title)| title.clone()).unwrap_or_else(|| prepared.title.clone())
    } else {
        session.display().to_string()
    };
    let show = if prepared.keep_own {
        names::album_path(choices.filing.folder, &choices.library, &prepared.line, &prepared.album.year, &show)
            .display()
            .to_string()
    } else {
        show
    };
    app.seat.album_path = Some(session.clone());
    let already = already_now(app, &session);
    disc::retarget(&mut app.disc.page, session.display().to_string(), show.clone(), show.clone(), show, already);
    ensure_scan(app, choices.library, shelf.disc_id, choices.filing.folder);
    check_path(app, session);
}

/// The id of the release picked on the Disc page.
fn picked_release(app: &Deadwax) -> Option<String> {
    let index = disc::chosen_index(&app.disc.page)?;
    Some(app.seat.shelf.as_ref()?.options.get(index)?.candidate.id.clone())
}

/// The cover already fetched for the picked release.
fn picked_cover(app: &Deadwax) -> Option<Arc<run::SavedCover>> {
    let picked = picked_release(app)?;
    let (release, cover) = app.seat.cover.as_ref()?;
    if *release == picked { cover.clone() } else { None }
}

/// Shows the picked release's cover, and fetches it when it is not here yet.
fn want_cover(app: &mut Deadwax) {
    app.disc.cover = None;
    let Some(release) = picked_release(app) else {
        app.seat.cover_pending = None;
        let several = app.seat.shelf.as_ref().is_some_and(|shelf| shelf.options.len() > 1);
        app.disc.cover_note = several.then_some(disc::PICK_FOR_COVER);
        return;
    };
    if app.seat.cover.as_ref().is_some_and(|(had, _)| *had == release) {
        app.disc.cover = picked_cover(app).and_then(|cover| cover.image.clone());
        app.disc.cover_note = Some(disc::NO_COVER_CAME);
        return;
    }
    app.disc.cover_note = Some(disc::FETCHING_COVER);
    if app.seat.cover_pending.as_ref() != Some(&release) {
        spawn_cover(app, release);
    }
}

fn spawn_cover(app: &mut Deadwax, release: String) {
    let Some(waker) = app.waker.clone() else { return };
    let Some(document) = disc::chosen_index(&app.disc.page)
        .and_then(|index| app.seat.shelf.as_ref()?.options.get(index))
        .map(|option| option.release.clone())
    else {
        return;
    };
    app.seat.cover_pending = Some(release.clone());
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-cover".into()).spawn(move || {
        let cover = device::front_cover(&document);
        mail.post(Mail::Cover { release, cover });
        waker.wake();
    });
    if spawned.is_err() {
        app.seat.cover_pending = None;
        app.disc.cover_note = Some(disc::NO_COVER_CAME);
    }
}

fn already_now(app: &Deadwax, session: &Path) -> Option<String> {
    let disc_id = app.seat.shelf.as_ref().map(|shelf| shelf.disc_id.as_str());
    if let Some((id, found)) = &app.seat.disc_hit
        && disc_id == Some(id.as_str())
        && let Some(found) = found
    {
        return Some(found.display().to_string());
    }
    app.seat
        .path_hit
        .as_ref()
        .and_then(|(path, exists)| (*exists && path == session).then(|| path.display().to_string()))
}

fn ensure_scan(app: &mut Deadwax, library: PathBuf, disc_id: String, style: FolderStyle) {
    let stale = app.seat.artists.as_ref().is_some_and(|(path, _)| path != &library)
        || app.seat.artists_pending.as_ref().is_some_and(|path| path != &library)
        || app.seat.disc_pending.as_ref().is_some_and(|(path, _)| path != &library);
    if stale {
        app.seat.artists = None;
        app.seat.disc_hit = None;
        app.seat.artists_pending = None;
        app.seat.disc_pending = None;
    }
    if style == FolderStyle::ArtistDashAlbum {
        if app.seat.artists.is_none() {
            app.seat.artists = Some((library.clone(), BTreeMap::new()));
        }
    } else if app.seat.artists.as_ref().is_none_or(|(path, _)| path != &library)
        && app.seat.artists_pending.as_ref() != Some(&library)
    {
        spawn_artists(app, library.clone());
    }
    let disc_ready = app.seat.disc_hit.as_ref().is_some_and(|(id, _)| id == &disc_id);
    let disc_waiting = app.seat.disc_pending.as_ref().is_some_and(|(path, id)| path == &library && id == &disc_id);
    if !disc_ready && !disc_waiting {
        spawn_disc(app, library, disc_id);
    }
}

fn spawn_artists(app: &mut Deadwax, library: PathBuf) {
    let Some(waker) = app.waker.clone() else { return };
    app.seat.artists_pending = Some(library.clone());
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-artists".into()).spawn(move || {
        let artists = vergence_deadwax::library::artist_spellings(&library);
        mail.post(Mail::Artists { library, artists });
        waker.wake();
    });
    if spawned.is_err() {
        app.seat.artists_pending = None;
    }
}

fn spawn_disc(app: &mut Deadwax, library: PathBuf, disc_id: String) {
    let Some(waker) = app.waker.clone() else { return };
    app.seat.disc_pending = Some((library.clone(), disc_id.clone()));
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-library".into()).spawn(move || {
        let found = vergence_deadwax::library::find_disc(&library, &disc_id);
        mail.post(Mail::DiscFound { library, disc_id, found });
        waker.wake();
    });
    if spawned.is_err() {
        app.seat.disc_pending = None;
    }
}

fn check_path(app: &mut Deadwax, path: PathBuf) {
    app.seat.path_wanted = Some(path.clone());
    if app.seat.path_pending.is_some() {
        return;
    }
    spawn_path(app, path);
}

fn spawn_path(app: &mut Deadwax, path: PathBuf) {
    let Some(waker) = app.waker.clone() else { return };
    app.seat.path_pending = Some(path.clone());
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-path".into()).spawn(move || {
        let exists = path.is_dir();
        mail.post(Mail::Path { path, exists });
        waker.wake();
    });
    if spawned.is_err() {
        app.seat.path_pending = None;
    }
}

fn finish(app: &mut Deadwax, outcome: Outcome, done: &[run::DoneTrack], back_note: Option<String>) {
    match outcome {
        Outcome::Filed { directory, all_ok, .. } => {
            let conf: Vec<i32> = done.iter().filter(|track| track.accurate).map(|track| track.confidence).collect();
            let counts = intake::Counts {
                all_ok,
                tracks: done.len(),
                copy_ok: done.iter().filter(|track| track.copy_ok).count(),
                accurate: done.iter().filter(|track| track.accurate).count(),
                once: done.iter().filter(|track| track.passes == 1).count(),
                min_conf: conf.iter().copied().min().unwrap_or(0),
                max_conf: conf.iter().copied().max().unwrap_or(0),
                issues: Vec::new(),
                back_asked: all_ok && app.seat.wants_back,
                back_note,
                lyrics_asked: all_ok && app.seat.filing.lyrics,
            };
            app.seat.folder = Some(directory.clone());
            app.seat.checking = true;
            spawn_filed(app, directory, counts);
        }
        Outcome::Stopped { folder } => {
            app.rip = None;
            app.intake = None;
            app.step = bar::DISC;
            offer_partial(app, folder);
            if let Some(shelf) = app.seat.shelf.clone() {
                show_shelf(app, shelf);
            }
            app.disc.notice = Some(disc::STOPPED.into());
        }
        Outcome::Held(run::Held::Already { place }) => {
            app.rip = None;
            app.step = bar::DISC;
            disc::retarget(&mut app.disc.page, place.clone(), place.clone(), place.clone(), place.clone(), Some(place));
        }
        Outcome::Held(run::Held::NoOffset) => {
            app.rip = None;
            app.step = bar::DISC;
            app.disc.page = disc::Page::Measure;
            app.disc.notice = Some("This drive's offset is not known yet, so a track is not called accurate.".into());
        }
        Outcome::Failed { message, folder } => {
            app.rip = None;
            app.intake = None;
            app.step = bar::DISC;
            offer_partial(app, folder);
            if let Some(shelf) = app.seat.shelf.clone() {
                show_shelf(app, shelf);
            }
            app.disc.notice = Some(message);
        }
    }
}

fn offer_partial(app: &mut Deadwax, folder: Option<PathBuf>) {
    if let Some(folder) = folder {
        app.disc.partial = Some(folder.display().to_string());
        app.seat.made = Some(folder);
    }
}

fn spawn_filed(app: &mut Deadwax, directory: PathBuf, mut counts: intake::Counts) {
    let Some(waker) = app.waker.clone() else {
        app.seat.checking = false;
        return;
    };
    let filing = app.seat.filing;
    let described = app.seat.described;
    let mail = app.seat.mail.clone();
    let spawned = std::thread::Builder::new().name("deadwax-filed".into()).spawn(move || {
        let mut names = Vec::new();
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.flatten() {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        let flacs = names.iter().filter(|name| name.ends_with(".flac")).count();
        let files: Vec<String> = names.into_iter().filter(|name| !name.ends_with(".flac")).collect();
        let log_file = files.iter().find(|name| name.ends_with(".log")).map(|name| directory.join(name));
        counts.issues = match vergence_deadwax::filed::check(&directory, &filing) {
            Ok(issues) => issues,
            Err(err) => vec![err],
        };
        let summary = intake::file_summary(flacs, described);
        mail.post(Mail::Filed(FiledNews { directory, files, summary, log_file, counts }));
        waker.wake();
    });
    if spawned.is_err() {
        app.seat.checking = false;
    }
}

fn ask_stop(app: &mut Deadwax, window: &mut Window) {
    if app.seat.asking || app.seat.handle.is_none() {
        return;
    }
    app.seat.asking = true;
    app.seat.remove = false;
    ask(
        app,
        window,
        "Stop this rip?",
        "The tracks read so far stay in your library until you remove them.",
        "Stop",
        "Keep ripping",
    );
}

fn ask_remove(app: &mut Deadwax, window: &mut Window) {
    if app.seat.made.is_none() {
        disc::update(&mut app.disc, Msg::RemovePartial);
        return;
    }
    if app.seat.asking {
        return;
    }
    app.seat.asking = true;
    app.seat.remove = true;
    ask(app, window, "Remove the partial album?", "Only the folder this rip made is removed.", "Remove", "Leave it");
}

fn remove_now(app: &mut Deadwax) {
    let Some(made) = app.seat.made.clone() else { return };
    let Some(waker) = app.waker.clone() else { return };
    let library = app.seat.library.clone();
    let mail = app.seat.mail.clone();
    let _ = std::thread::Builder::new().name("deadwax-remove".into()).spawn(move || {
        let result = run::removal(true, &made, &made, &library);
        mail.post(Mail::Removed(result));
        waker.wake();
    });
}

fn ask(app: &Deadwax, window: &mut Window, title: &str, body: &str, go: &str, safe: &str) {
    let said = Rc::clone(&app.seat.said);
    let waker = app.waker.clone();
    let ask = Ask::new(APP_ID, title, body, go, safe).answer(move |answer| {
        said.set(Some(answer));
        if let Some(waker) = &waker {
            waker.wake();
        }
    });
    window.open_window(vergence_widgets::window(ask));
}

fn view_log(app: &mut Deadwax) {
    let Some(path) = app.seat.log_file.clone() else { return };
    let Some(waker) = app.waker.clone() else { return };
    let mail = app.seat.mail.clone();
    let _ = std::thread::Builder::new().name("deadwax-log".into()).spawn(move || {
        let opened = std::fs::read(&path).is_ok();
        if opened {
            spawn_files(&path);
        }
        mail.post(Mail::LogOpened(opened));
        waker.wake();
    });
}

fn open_folder(app: &Deadwax) {
    let Some(path) = app.seat.folder.clone() else { return };
    let _ = std::thread::Builder::new().name("deadwax-open".into()).spawn(move || {
        if path.is_dir() {
            spawn_files(&path);
        }
    });
}

fn spawn_files(path: &std::path::Path) {
    if !run::may_touch_drive() {
        return;
    }
    let _ = std::process::Command::new("vergence-files").arg(path).stdin(std::process::Stdio::null()).spawn();
}

fn spelling_for(app: &Deadwax, release: &vergence_deadwax::json::Json, choices: &run::Choices) -> Option<String> {
    if choices.filing.folder == FolderStyle::ArtistDashAlbum {
        return None;
    }
    let id = run::album_artist_id(release)?;
    let (path, spellings) = app.seat.artists.as_ref()?;
    if path != &choices.library {
        return None;
    }
    spellings.get(&id).cloned()
}

fn credit(release: &vergence_deadwax::json::Json) -> String {
    release
        .get("artist-credit")
        .and_then(JsonRead::as_array)
        .and_then(|credits| credits.first())
        .and_then(|credit| credit.get("name"))
        .and_then(JsonRead::as_str)
        .unwrap_or("")
        .to_string()
}

fn verge_year(date: &str) -> Option<String> {
    vergence_deadwax::library::year(Some(date))
}

fn years_of(option: &device::OptionDisc) -> (String, String) {
    let original = run::year_of(&option.release, "");
    let edition = option.candidate.date.as_deref().and_then(verge_year).unwrap_or_else(|| original.clone());
    (original, edition)
}

fn note_of(country: &Option<String>, date: &Option<String>) -> String {
    match (country.as_deref(), date.as_deref()) {
        (Some(country), Some(date)) => format!("{country} · {date}"),
        (Some(country), None) => country.to_string(),
        (None, Some(date)) => date.to_string(),
        (None, None) => String::new(),
    }
}

fn detail_of(label: &Option<String>, catalog: &Option<String>) -> String {
    match (label.as_deref(), catalog.as_deref()) {
        (Some(label), Some(catalog)) => format!("{label} · {catalog}"),
        (Some(label), None) => label.to_string(),
        (None, Some(catalog)) => catalog.to_string(),
        (None, None) => String::new(),
    }
}

fn track_title(medium: &vergence_deadwax::json::Json, number: i32) -> Option<String> {
    medium.get("tracks").and_then(JsonRead::as_array).and_then(|tracks| {
        tracks
            .iter()
            .find(|track| track.get("position").and_then(JsonRead::as_i32) == Some(number))
            .and_then(|track| track.get("title").and_then(JsonRead::as_str).map(str::to_string))
    })
}

fn track_rows(album: &Album) -> Vec<(u32, String, String)> {
    album
        .toc
        .tracks()
        .iter()
        .filter(|track| track.is_audio)
        .map(|track| {
            let length = clock(album.toc.end_lsn(track.number).unwrap_or(track.start_lsn) - track.start_lsn);
            let title = track_title(&album.medium, track.number).unwrap_or_else(|| format!("Track {}", track.number));
            (track.number as u32, title, length)
        })
        .collect()
}

fn summary(toc: &vergence_deadwax::toc::Toc) -> String {
    let audio: Vec<_> = toc.tracks().iter().filter(|track| track.is_audio).collect();
    let sectors: i32 =
        audio.iter().map(|track| toc.end_lsn(track.number).unwrap_or(track.start_lsn) - track.start_lsn).sum();
    format!("{} · {}", audio.len(), clock(sectors))
}

fn clock(sectors: i32) -> String {
    let secs = sectors.max(0) / 75;
    format!("{}:{:02}", secs / 60, secs % 60)
}
