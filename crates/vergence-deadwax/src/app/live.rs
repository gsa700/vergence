//! The window's side of a real rip. A worker reads the disc, asks MusicBrainz
//! and AccurateRip, and files the album. This file is not in the tests or
//! the picture build, and it does not run unless the session may touch the drive.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use vergence_deadwax::json::JsonRead;
use vergence_deadwax::names;
use vergence_deadwax::release;
use vergence_widgets::Window;
use vergence_widgets::ask::{Ask, Said};

use super::device::{self, Seen, Shelf};
use super::disc::{self, Msg};
use super::run::{self, Album, Outcome};
use super::{APP_ID, Deadwax, bar, intake, rip};

enum Mail {
    Look(Seen),
    Measured(Result<i32, String>),
    Ejected(Result<(), String>),
}

pub(crate) struct Seat {
    seen: bool,
    started: bool,
    busy: bool,
    mail: Arc<Mutex<Option<Mail>>>,
    shelf: Option<Shelf>,
    handle: Option<run::Handle>,
    made: Option<PathBuf>,
    folder: Option<PathBuf>,
    library: PathBuf,
    log_file: Option<PathBuf>,
    asking: bool,
    remove: bool,
    said: Rc<Cell<Option<Said>>>,
}

impl Seat {
    pub(crate) fn new() -> Seat {
        Seat {
            seen: false,
            started: false,
            busy: false,
            mail: Arc::new(Mutex::new(None)),
            shelf: None,
            handle: None,
            made: None,
            folder: None,
            library: run::choices_from(&vergence_widgets::desktop_text()).library,
            log_file: None,
            asking: false,
            remove: false,
            said: Rc::new(Cell::new(None)),
        }
    }
}

pub(crate) fn on_seen(app: &mut Deadwax) {
    app.seat.seen = true;
    kick(app);
}

pub(crate) fn on_waker(app: &mut Deadwax) {
    kick(app);
}

fn kick(app: &mut Deadwax) {
    if !app.seat.seen || app.seat.started || app.waker.is_none() || !run::may_touch_drive() {
        return;
    }
    app.seat.started = true;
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
                app.disc.page = disc::Page::Reading;
                app.rip = None;
                app.intake = None;
                app.step = bar::DISC;
                spawn_look(app);
            }
        }
        Msg::ViewLog => view_log(app),
        Msg::OpenFolder => open_folder(app),
        Msg::Choose(_)
        | Msg::Year(_)
        | Msg::Set(_)
        | Msg::Artist(_)
        | Msg::YearText(_)
        | Msg::Album(_)
        | Msg::Track(_, _) => {
            disc::update(&mut app.disc, message);
            place(app);
        }
        other => disc::update(&mut app.disc, other),
    }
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
        }
        app.seat.remove = false;
        let _ = window;
    }
    if let Some(handle) = &app.seat.handle {
        let state = handle.snapshot();
        if let Some(page) = &mut app.rip {
            page.show(&state);
            changed = true;
        }
        if state.outcome.is_some() {
            let outcome = state.outcome.clone();
            app.seat.handle = None;
            app.seat.busy = false;
            if let Some(outcome) = outcome {
                finish(app, outcome);
            }
            changed = true;
        }
    }
    let mail = app.seat.mail.lock().unwrap_or_else(|err| err.into_inner()).take();
    if let Some(mail) = mail {
        app.seat.busy = false;
        apply(app, mail);
        changed = true;
    }
    changed
}

fn spawn_look(app: &mut Deadwax) {
    let Some(waker) = app.waker.clone() else { return };
    let mail = Arc::clone(&app.seat.mail);
    let spawned = std::thread::Builder::new().name("deadwax-look".into()).spawn(move || {
        let seen = device::look();
        *mail.lock().unwrap_or_else(|err| err.into_inner()) = Some(Mail::Look(seen));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
    if spawned.is_err() {
        app.seat.started = false;
        app.disc.page = disc::Page::Empty;
    }
}

fn start_measure(app: &mut Deadwax) {
    if app.seat.busy || !run::may_touch_drive() {
        return;
    }
    let Some(shelf) = app.seat.shelf.clone() else { return };
    let Some(waker) = app.waker.clone() else { return };
    app.disc.page = disc::Page::Reading;
    let mail = Arc::clone(&app.seat.mail);
    let spawned = std::thread::Builder::new().name("deadwax-measure".into()).spawn(move || {
        let result = device::measure(&shelf);
        *mail.lock().unwrap_or_else(|err| err.into_inner()) = Some(Mail::Measured(result));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
    if spawned.is_err()
        && let Some(shelf) = app.seat.shelf.clone()
    {
        show_shelf(app, shelf);
    }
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
    let Some(waker) = app.waker.clone() else { return };
    let mail = Arc::clone(&app.seat.mail);
    let spawned = std::thread::Builder::new().name("deadwax-eject".into()).spawn(move || {
        let result = device::eject(&device);
        *mail.lock().unwrap_or_else(|err| err.into_inner()) = Some(Mail::Ejected(result));
        waker.wake();
    });
    app.seat.busy = spawned.is_ok();
}

fn start_rip(app: &mut Deadwax) {
    if app.seat.busy || !run::may_touch_drive() {
        return;
    }
    let Some(prepared) = prepare(app) else { return };
    let Some(waker) = app.waker.clone() else { return };
    let handle = run::Handle::new();
    app.rip = Some(rip::Rip::begin(prepared.title.clone(), prepared.line.clone(), prepared.rows.clone()));
    app.intake = None;
    app.step = bar::RIP;
    app.seat.handle = Some(handle.share());
    app.seat.library = prepared.choices.library.clone();
    let spawned = std::thread::Builder::new().name("deadwax-rip".into()).spawn(move || {
        device::run_rip(
            &prepared.album,
            &prepared.choices,
            &prepared.device,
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
    keep_own: bool,
    search_for: Option<(String, String)>,
    title: String,
    line: String,
    rows: Vec<(u32, String, String)>,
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
    let album = Album {
        cue: Album::cue_from_toc(&shelf.toc),
        toc: shelf.toc.clone(),
        release,
        medium,
        year: year.clone(),
        blocks: shelf.blocks.clone(),
        absent: shelf.absent,
        offset: Some(offset),
        drive: shelf.drive.clone(),
        is_cdr: false,
        speed_limit: run::speed_of(app.disc.speed),
        folder_artist: None,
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
        album,
        keep_own,
        search_for,
        rows,
    })
}

fn apply(app: &mut Deadwax, mail: Mail) {
    match mail {
        Mail::Look(Seen::NoDrive) => {
            app.disc.page = disc::Page::Empty;
            app.note.clear();
        }
        Mail::Look(Seen::Empty { model }) => {
            app.disc.page = disc::Page::Empty;
            app.note = model;
        }
        Mail::Look(Seen::Failed(message)) => {
            app.disc.page = disc::Page::Empty;
            app.disc.notice = Some(message);
        }
        Mail::Look(Seen::Disc(shelf)) => show_shelf(app, *shelf),
        Mail::Measured(Ok(offset)) => {
            if let Some(shelf) = &mut app.seat.shelf {
                shelf.offset = Some(offset);
                shelf.notice.retain(|line| !line.contains("offset"));
            }
            if let Some(shelf) = app.seat.shelf.clone() {
                show_shelf(app, shelf);
            }
        }
        Mail::Measured(Err(message)) => {
            app.disc.page = disc::Page::Measure;
            app.disc.notice = Some(message);
            if let Some(model) = app.seat.shelf.as_ref().map(|shelf| bar::model_words(&shelf.identity.model)) {
                app.note = bar::drive_unmeasured(&model);
            }
        }
        Mail::Ejected(Ok(())) => {
            app.disc.page = disc::Page::Empty;
            app.rip = None;
            app.intake = None;
            app.step = bar::DISC;
            app.disc.partial = None;
            app.seat.made = None;
        }
        Mail::Ejected(Err(message)) => app.disc.notice = Some(message),
    }
}

fn show_shelf(app: &mut Deadwax, shelf: Shelf) {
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
}

fn page_for(app: &Deadwax) -> disc::Page {
    let Some(shelf) = &app.seat.shelf else { return disc::Page::Empty };
    let releases = shelf
        .options
        .iter()
        .map(|option| disc::ShownRelease {
            title: option.candidate.title.clone(),
            note: note_of(&option.candidate.country, &option.candidate.date),
            detail: detail_of(&option.candidate.label, &option.candidate.catalog_number),
            barcode: option.candidate.barcode.is_some(),
            is_set: option.candidate.media_count > 1,
        })
        .collect();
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
    let (original, edition) = shelf.options.first().map(years_of).unwrap_or_default();
    disc::known_disc(disc::ShownDisc {
        summary: summary(&shelf.toc),
        disc_type: "Pressed CD".into(),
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
        years: Some((original, edition)),
        together: String::new(),
        original_folder: String::new(),
        edition_folder: String::new(),
        already: None,
    })
}

fn place(app: &mut Deadwax) {
    let choices = run::choices_from(&vergence_widgets::desktop_text());
    app.seat.library = choices.library.clone();
    let Some(shelf) = app.seat.shelf.clone() else { return };
    let Some(offset) = shelf.offset else { return };
    let Some(prepared) = build_album(app, &shelf, &choices, offset) else { return };
    let Ok(session) = run::album_dir(&prepared.album, &choices) else { return };
    let already = (session.is_dir() || run::is_reference(&session)).then(|| session.display().to_string());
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
    disc::retarget(&mut app.disc.page, session.display().to_string(), show.clone(), show.clone(), show, already);
}

fn finish(app: &mut Deadwax, outcome: Outcome) {
    match outcome {
        Outcome::Filed { directory, all_ok, .. } => {
            let files = std::fs::read_dir(&directory)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| {
                    name.ends_with(".flac")
                        || name.ends_with(".log")
                        || name.ends_with(".cue")
                        || name.ends_with(".m3u")
                })
                .collect::<Vec<_>>();
            app.seat.log_file = files.iter().find(|name| name.ends_with(".log")).map(|name| directory.join(name));
            app.seat.folder = Some(directory.clone());
            let accurate = app.rip.as_ref().map(|page| page.confirmed()).unwrap_or(0);
            let tracks = app.rip.as_ref().map(|page| page.tracks.len()).unwrap_or(0);
            app.intake = Some(intake::filed(directory.display().to_string(), files, accurate, tracks, all_ok));
            app.rip = None;
            app.step = bar::INTAKE;
            app.seat.made = None;
        }
        Outcome::Stopped { folder } => {
            app.rip = None;
            app.intake = None;
            app.step = bar::DISC;
            app.disc.notice = Some(disc::STOPPED.into());
            if let Some(folder) = folder {
                app.disc.partial = Some(folder.display().to_string());
                app.seat.made = Some(folder);
            }
            if let Some(shelf) = app.seat.shelf.clone() {
                show_shelf(app, shelf);
                app.disc.notice = Some(disc::STOPPED.into());
            }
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
        Outcome::Failed(message) => {
            app.rip = None;
            app.step = bar::DISC;
            app.disc.notice = Some(message);
        }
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
    let Some(made) = app.seat.made.clone() else {
        disc::update(&mut app.disc, Msg::RemovePartial);
        return;
    };
    if app.seat.asking {
        return;
    }
    if !made.is_dir() {
        app.disc.partial = None;
        app.seat.made = None;
        return;
    }
    app.seat.asking = true;
    app.seat.remove = true;
    ask(app, window, "Remove the partial album?", "Only the folder this rip made is removed.", "Remove", "Leave it");
}

fn remove_now(app: &mut Deadwax) {
    let Some(made) = app.seat.made.clone() else { return };
    match run::removal(true, &made, &made, &app.seat.library) {
        Ok(true) => {
            app.disc.partial = None;
            app.seat.made = None;
        }
        Ok(false) => {}
        Err(message) => app.disc.notice = Some(message),
    }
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
    if std::fs::read(&path).is_err() {
        if let Some(page) = &mut app.intake {
            intake::note_trouble(page, "The log could not be opened.");
        }
        return;
    }
    spawn_files(&path);
}

fn open_folder(app: &Deadwax) {
    let Some(path) = app.seat.folder.clone() else { return };
    if path.is_dir() {
        spawn_files(&path);
    }
}

fn spawn_files(path: &std::path::Path) {
    if !run::may_touch_drive() {
        return;
    }
    let _ = std::process::Command::new("vergence-files").arg(path).stdin(std::process::Stdio::null()).spawn();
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
