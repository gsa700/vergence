//! The drive and the lookups. A worker calls these. The window's own thread
//! does not, and this file is not in the tests or the picture build.
//!
//! Each function returns without opening a device or a socket when this
//! session may not touch the drive. A lookup sends the program's name, its
//! version, and the public project address, and nothing else.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use vergence_deadwax::accuraterip::{self, Block};
use vergence_deadwax::back_cover;
use vergence_deadwax::disc_id;
use vergence_deadwax::drive::{self, DiscCodes, Drive, DriveIdentity, ReadHooks};
use vergence_deadwax::json::{self, Json, JsonRead};
use vergence_deadwax::release::{self, ReleaseCandidate};
use vergence_deadwax::session::{Pass, SessionError, TrackSource};
use vergence_deadwax::toc::Toc;
use vergence_http::Options;
use vergence_scene::Image;
use vergence_widgets::Waker;

use super::lyrics;
use super::run::{self, Album, Choices, Handle, Outcome};
use super::settings;

const PACE: Duration = Duration::from_millis(1100);
/// One drive was still at speed after 15 idle seconds, and not after 30.
const READY_EVERY: Duration = Duration::from_secs(10);
const READY_FOR: Duration = Duration::from_secs(180);

/// One release from a disc-id lookup, with the medium this disc is.
#[derive(Clone)]
pub(crate) struct OptionDisc {
    pub candidate: ReleaseCandidate,
    pub release: Json,
    pub medium: Json,
}

/// What a look found. The drive is closed again before this is returned.
#[derive(Clone)]
pub(crate) struct Shelf {
    pub toc: Toc,
    /// Each track's CONTROL nibble, from the same table.
    pub control: BTreeMap<i32, u8>,
    pub disc_id: String,
    pub offset: Option<i32>,
    pub blocks: Vec<Block>,
    pub absent: bool,
    pub notice: Vec<String>,
    pub drive: String,
    pub device: std::path::PathBuf,
    pub identity: DriveIdentity,
    pub options: Vec<OptionDisc>,
    pub codes: Arc<Codes>,
}

/// The disc's codes and gaps, read while the person looks at the releases.
/// The rip waits for them, and reads them itself if nobody began.
#[derive(Default)]
pub(crate) struct Codes {
    begun: AtomicBool,
    stop: AtomicBool,
    /// A rip has the drive now.
    taken: AtomicBool,
    /// None until the read has ended. Some(None) is a read that gave nothing.
    read: Mutex<Option<Option<DiscCodes>>>,
    ended: Condvar,
}

/// Reads of codes in flight, so the program does not end inside a command.
static READING: AtomicUsize = AtomicUsize::new(0);
static LEAVING: AtomicBool = AtomicBool::new(false);

impl Codes {
    /// True once, for whoever is to read them.
    pub(crate) fn begin(&self) -> bool {
        !self.begun.swap(true, Ordering::Relaxed)
    }

    /// What was read, once the read has ended.
    pub(crate) fn found(&self) -> Option<Option<DiscCodes>> {
        self.read.lock().unwrap_or_else(|err| err.into_inner()).clone()
    }

    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Reads them from `shelf`'s disc. The device is closed again before
    /// anyone waiting is told.
    pub(crate) fn read(&self, device: &Path, toc: &Toc) {
        READING.fetch_add(1, Ordering::SeqCst);
        let mut stop = || self.stop.load(Ordering::Relaxed) || LEAVING.load(Ordering::Relaxed);
        let found = Drive::open(device).and_then(|drive| drive.read_codes(toc, &mut stop)).ok();
        *self.read.lock().unwrap_or_else(|err| err.into_inner()) = Some(found);
        self.ended.notify_all();
        READING.fetch_sub(1, Ordering::SeqCst);
    }

    /// Reads a little now and then, so a drive that slows down when left alone
    /// is still at speed when the rip starts. For a few minutes at most, and
    /// not once a rip, a tray or another look wants the drive. The device is
    /// open only for each read.
    pub(crate) fn keep_ready(&self, device: &Path, toc: &Toc) {
        let done = || {
            self.stop.load(Ordering::Relaxed) || self.taken.load(Ordering::Relaxed) || LEAVING.load(Ordering::Relaxed)
        };
        let starts: Vec<i32> =
            toc.tracks().iter().filter(|track| track.is_audio).map(|track| track.start_lsn).collect();
        let until = Instant::now() + READY_FOR;
        // Another track each time: the last one may still be in the drive's memory.
        for lsn in starts.into_iter().cycle() {
            let next = Instant::now() + READY_EVERY;
            while Instant::now() < next {
                if done() || Instant::now() >= until {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            READING.fetch_add(1, Ordering::SeqCst);
            let read = Drive::open(device).and_then(|drive| drive.read_audio(lsn, 1, false));
            READING.fetch_sub(1, Ordering::SeqCst);
            if read.is_err() {
                return;
            }
        }
    }

    /// Waits for a read that has begun to end. `give_up` is looked at a few
    /// times a second, and stops the read.
    fn wait(&self, give_up: &dyn Fn() -> bool) -> Option<DiscCodes> {
        let mut read = self.read.lock().unwrap_or_else(|err| err.into_inner());
        while read.is_none() {
            if give_up() {
                self.stop();
            }
            read = self.ended.wait_timeout(read, Duration::from_millis(200)).unwrap_or_else(|err| err.into_inner()).0;
        }
        read.clone().flatten()
    }
}

/// Called as the program ends: ending inside a command resets the drive's
/// USB link. A command is a few seconds at most.
pub(crate) fn leave() {
    LEAVING.store(true, Ordering::Relaxed);
    let until = Instant::now() + Duration::from_secs(10);
    while READING.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) enum Seen {
    NoDrive,
    Empty { model: String },
    Disc(Box<Shelf>),
    Failed(String),
}

/// Names the drive, reads the TOC, then asks AccurateRip and MusicBrainz.
/// The device is closed before either lookup.
pub(crate) fn look() -> Seen {
    if !run::may_touch_drive() {
        return Seen::Failed("This session does not open the drive.".into());
    }
    let Some(device) = drive::found_device() else {
        return Seen::NoDrive;
    };
    let Some(identity) = drive::identity(&device) else {
        return Seen::NoDrive;
    };
    let model = super::bar::model_words(&identity.model);
    let (toc, control) = match Drive::open(&device) {
        Ok(opened) => match opened.read_toc() {
            Ok(read) => read,
            Err(err) => {
                let message = err.to_string();
                if message.contains("No disc") {
                    return Seen::Empty { model };
                }
                return Seen::Failed(message);
            }
        },
        Err(err) => return Seen::Failed(err.to_string()),
    };
    let mut notice = Vec::new();
    let (blocks, absent) = match fetch_accuraterip(&toc) {
        Ok(Some(blocks)) => (blocks, false),
        Ok(None) => (Vec::new(), true),
        Err(()) => {
            notice.push("AccurateRip could not be reached, so a track is not called accurate.".into());
            (Vec::new(), false)
        }
    };
    let options = match fetch_releases(&toc) {
        Ok(options) => options,
        Err(()) => {
            notice.push("MusicBrainz could not be reached.".into());
            Vec::new()
        }
    };
    let offset = settings::offsets_path()
        .and_then(|path| drive::read_offset(&identity.vendor, &identity.model, &identity.revision, &path));
    Seen::Disc(Box::new(Shelf {
        disc_id: disc_id::musicbrainz(&toc),
        toc,
        control,
        offset,
        blocks,
        absent,
        notice,
        drive: format!("{} {}", identity.vendor.trim(), model),
        device,
        identity,
        options,
        codes: Arc::default(),
    }))
}

/// Reads the offset window and returns every offset AccurateRip agreed with.
/// Nothing is saved here: several matches are kept, and only the window
/// saves an offset once exactly one remains. An empty list is a disc this
/// measurement cannot use, not a failure of the drive.
pub(crate) fn measure(shelf: &Shelf) -> Result<drive::OffsetSearch, String> {
    if !run::may_touch_drive() {
        return Err("This session does not open the drive.".into());
    }
    if shelf.blocks.is_empty() {
        return Ok(drive::OffsetSearch {
            disc_id: shelf.disc_id.clone(),
            track: 0,
            pressings: 0,
            candidates: Vec::new(),
        });
    }
    let drive = Drive::open(&shelf.device).map_err(|err| err.to_string())?;
    let mut stop = || false;
    let mut hooks = ReadHooks { stop: Some(&mut stop), ..ReadHooks::default() };
    let (read, audio, _) = drive.read_offset_window(&shelf.toc, &mut hooks).map_err(|err| err.to_string())?;
    drive::measure_offset(&read, &audio, &shelf.blocks, &mut drive::MeasureHooks::default())
        .map_err(|err| err.to_string())
}

/// Waits until `device` holds a disc other than `previous`, or the tray has
/// been empty and a disc is back. With no `previous`, only the second. Returns as soon as `stop` is set. The lookup is the
/// caller's: this only watches the table of contents.
pub(crate) fn wait_for_change(device: &Path, previous: Option<&str>, stop: &AtomicBool) {
    if !run::may_touch_drive() {
        return;
    }
    let mut away = false;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_secs(1));
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let id = match Drive::open(device) {
            Ok(drive) => match drive.read_toc() {
                Ok((toc, _)) => Some(disc_id::musicbrainz(&toc)),
                Err(err) if err.to_string().contains("No disc") => None,
                Err(_) => None,
            },
            Err(_) => None,
        };
        match id {
            None => away = true,
            Some(id) if away || previous.is_some_and(|previous| id != previous) => return,
            Some(_) => {}
        }
    }
}

/// Opens the tray. A command already sent is left to finish, and a read of
/// the disc's codes ends first: the door stays locked while it is open.
pub(crate) fn eject(device: &Path, codes: Option<&Codes>) -> Result<(), String> {
    if !run::may_touch_drive() {
        return Err("This session does not open the drive.".into());
    }
    if let Some(codes) = codes
        && codes.begun.load(Ordering::Relaxed)
    {
        codes.wait(&|| true);
    }
    Drive::open(device).map_err(|err| err.to_string())?.eject().map_err(|err| err.to_string())
}

/// Files the album from the open drive. `search_for` is the artist and the
/// original album title when Finish the new album applies. The tray opens
/// only when the rip says to.
pub(crate) fn run_rip(
    album: &Album,
    choices: &Choices,
    (device, codes): (&Path, &Codes),
    keep_as_own: bool,
    search_for: Option<(&str, &str)>,
    handle: &Handle,
    waker: &Waker,
) -> Outcome {
    if !run::may_touch_drive() {
        return fail(handle, waker, "This session does not open the drive.");
    }
    let mut album = album.clone();
    let tls = vergence_tls::Tls::system().map(|tls| Arc::new(tls) as Arc<dyn vergence_http::Connector>);
    // The disc lookup is the short one. The release the person picked is
    // fetched again, with performers and works, and kept only when this disc
    // is on it. The cover is asked for once, then the rip starts.
    adopt_release(&mut album, tls.as_ref(), handle, waker);
    // The Disc page has usually fetched the cover already.
    if handle.snapshot().cover.is_none() {
        fetch_front(&album, tls.as_ref(), handle, waker);
    }
    let Some(offset) = album.offset else {
        return run::execute(&album, choices, &mut Idle, handle, keep_as_own, None, Some(waker));
    };
    let band = run::album_artist_id(&album.release);
    let ask = || search_for.and_then(|(artist, title)| fetch_search(artist, band.as_deref(), title));
    let search = ask();
    let again = || {
        search_for?;
        handle.say("MusicBrainz did not answer before the rip. Asking it again.");
        waker.wake();
        ask()
    };
    let drive = match Drive::open(device) {
        Ok(drive) => drive,
        Err(err) => return fail(handle, waker, &err.to_string()),
    };
    if album.speed_limit.is_some() {
        let _ = drive.set_speed(album.speed_limit);
    }
    codes.taken.store(true, Ordering::Relaxed);
    let asked_to_stop = handle.stop_flag();
    if codes.found().is_none() {
        handle.say("Reading the disc's codes and gaps.");
        waker.wake();
    }
    if codes.begin() {
        codes.read(device, &album.toc);
    }
    // Without them the rip is still whole, so a failure only leaves them out.
    let stopping = || asked_to_stop.load(Ordering::Relaxed);
    let found = codes.wait(&stopping).or_else(|| {
        // A tray that would not open stopped the read, and the disc is still in.
        let again = Codes::default();
        (!stopping()).then(|| again.read(device, &album.toc));
        again.found().flatten()
    });
    match found {
        Some(found) => {
            album.gaps_read = found.gaps_unread.is_empty();
            run::add_codes(&mut album.cue, &found);
            handle.say(&run::codes_line(&found, album.cue.tracks.len()));
        }
        None if stopping() => {}
        None => handle.say("The disc's codes and gaps could not be read, so they are left out."),
    }
    waker.wake();
    let mut source = DriveSource { drive: &drive, toc: &album.toc, offset, handle, waker };
    let group_front = |group: &str| {
        handle.say("Fetching the album's own front cover.");
        waker.wake();
        let jpeg = group_front_bytes(group, tls.as_ref()?)?;
        let image = decode_cover(&jpeg);
        Some(Arc::new(run::SavedCover { jpeg, image }))
    };
    let original = run::Original { search: search.as_ref(), again: &again, front: &group_front };
    let outcome = run::file_album(&album, choices, &mut source, handle, keep_as_own, &original, Some(waker));
    if let Outcome::Filed { directory, all_ok: true, .. } = &outcome
        && choices.wants_back()
    {
        fetch_back(directory, tls.as_ref(), handle, waker);
    }
    // Last, when the album is as it stays. The next disc need not wait for them.
    if let Outcome::Filed { directory, all_ok: true, .. } = &outcome
        && choices.filing.lyrics
        && let Some(list) = lyrics::list_path()
    {
        lyrics::add_album(&list, directory);
        lyrics::wake();
    }
    handle.set_outcome(outcome.clone());
    waker.wake();
    if let Outcome::Filed { eject: true, .. } = &outcome
        && let Err(err) = drive.eject()
    {
        eprintln!("vergence-deadwax: {err}");
    }
    outcome
}

fn fail(handle: &Handle, waker: &Waker, message: &str) -> Outcome {
    let outcome = Outcome::Failed { message: message.to_string(), folder: None };
    handle.set_outcome(outcome.clone());
    waker.wake();
    outcome
}

struct Idle;

impl TrackSource for Idle {
    fn read_track(&mut self, _number: i32, _window: &drive::ReadWindow) -> Result<Pass, SessionError> {
        Err(closed())
    }

    fn read_part(
        &mut self,
        _number: i32,
        _window: &drive::ReadWindow,
        _from: usize,
        _to: usize,
    ) -> Result<Pass, SessionError> {
        Err(closed())
    }
}

fn closed() -> SessionError {
    SessionError::from("The drive was not opened.".to_string())
}

struct DriveSource<'a> {
    drive: &'a Drive,
    toc: &'a Toc,
    offset: i32,
    handle: &'a Handle,
    waker: &'a Waker,
}

impl DriveSource<'_> {
    /// Progress, damage and a re-read come from the drive. The window is
    /// woken from those hooks, not on every sector: the handle says when.
    fn with_hooks<T>(
        &self,
        read: impl FnOnce(&mut ReadHooks<'_>) -> Result<T, drive::DriveError>,
    ) -> Result<T, SessionError> {
        let progress_handle = self.handle.share();
        let retry_handle = self.handle.share();
        let damage_handle = self.handle.share();
        let waker = self.waker;
        let stop = self.handle.stop_flag();
        let mut stop_fn = move || stop.load(Ordering::Relaxed);
        let mut progress = move |done: i32, total: i32| {
            if progress_handle.note_progress(done, total) {
                waker.wake();
            }
        };
        let mut retrying = move |status: drive::RetryStatus| {
            if retry_handle.note_retry(status) {
                waker.wake();
            }
        };
        let mut damaged = move |sector: i32, state: drive::SectorState| {
            if damage_handle.note_damaged(sector, state) {
                waker.wake();
            }
        };
        let mut hooks = ReadHooks {
            progress: Some(&mut progress),
            damaged: Some(&mut damaged),
            retrying: Some(&mut retrying),
            stop: Some(&mut stop_fn),
        };
        read(&mut hooks).map_err(|err| {
            if self.handle.stop_flag().load(Ordering::Relaxed) {
                SessionError::stopped()
            } else {
                SessionError::new(err.to_string())
            }
        })
    }
}

impl TrackSource for DriveSource<'_> {
    fn read_track(&mut self, number: i32, _window: &drive::ReadWindow) -> Result<Pass, SessionError> {
        let drive = self.drive;
        let toc = self.toc;
        let offset = self.offset;
        self.with_hooks(|hooks| drive.read_track(toc, number, offset, hooks))
            .map(|(audio, report)| Pass { audio, report })
    }

    fn read_part(
        &mut self,
        number: i32,
        _window: &drive::ReadWindow,
        from: usize,
        to: usize,
    ) -> Result<Pass, SessionError> {
        let from = i32::try_from(from).map_err(|_| SessionError::from("The edge does not fit.".to_string()))?;
        let to = i32::try_from(to).map_err(|_| SessionError::from("The edge does not fit.".to_string()))?;
        let drive = self.drive;
        let toc = self.toc;
        let offset = self.offset;
        self.with_hooks(|hooks| drive.read_part(toc, number, offset, from, to, hooks))
            .map(|(audio, report)| Pass { audio, report })
    }
}

fn fetch_accuraterip(toc: &Toc) -> Result<Option<Vec<Block>>, ()> {
    let tls = vergence_tls::Tls::system().map(|tls| Arc::new(tls) as Arc<dyn vergence_http::Connector>).ok_or(())?;
    let id = accuraterip::AccurateRipId::of(toc);
    let (status, body) = http_get(&id.url(), Some(tls), accuraterip::MAX_BYTES as u64).map_err(|_| ())?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(());
    }
    let own = id.own(accuraterip::parse(&body).map_err(|_| ())?);
    Ok((!own.is_empty()).then_some(own))
}

fn fetch_releases(toc: &Toc) -> Result<Vec<OptionDisc>, ()> {
    let Some(tls) = vergence_tls::Tls::system() else {
        return Err(());
    };
    let mut mb = Mb { tls: Arc::new(tls), last: None };
    let id = disc_id::musicbrainz(toc);
    let (status, body) = mb.get(&run::disc_url(&id))?;
    if status == 404 {
        return Ok(Vec::new());
    }
    if !(200..300).contains(&status) {
        return Err(());
    }
    let text = String::from_utf8(body).map_err(|_| ())?;
    let disc = json::parse(&text).map_err(|_| ())?;
    let candidates = release::from_disc_lookup(&disc, &id).map_err(|_| ())?;
    let releases = disc.get("releases").and_then(JsonRead::as_array);
    let mut options = Vec::new();
    for candidate in candidates {
        let Some(release) = releases.and_then(|list| {
            list.iter()
                .find(|release| release.get("id").and_then(JsonRead::as_str) == Some(candidate.id.as_str()))
                .cloned()
        }) else {
            continue;
        };
        let medium = match release::find_medium(&release, Some(&id)) {
            Ok(Some(medium)) => medium.clone(),
            _ => match release::medium_by_tracks(&release, toc) {
                Ok(medium) => medium.clone(),
                Err(_) => continue,
            },
        };
        options.push(OptionDisc { candidate, release, medium });
    }
    Ok(options)
}

/// The release a pasted link names, when this disc is on it: by the disc's id,
/// or by its track count and lengths. The error is said under the link.
pub(crate) fn linked_release(id: &str, toc: &Toc) -> Result<OptionDisc, String> {
    const UNREACHED: &str = "MusicBrainz could not be reached. Try again in a moment.";
    const UNREAD: &str = "MusicBrainz's answer could not be read.";
    let tls = vergence_tls::Tls::system().ok_or(UNREACHED)?;
    let mut mb = Mb { tls: Arc::new(tls), last: None };
    let (status, body) = mb.get(&run::release_url(id)).map_err(|()| UNREACHED)?;
    if status == 404 {
        return Err("MusicBrainz has no release with that id.".into());
    }
    if !(200..300).contains(&status) {
        return Err(UNREACHED.into());
    }
    let release = read_json(&body).ok_or(UNREAD)?;
    let medium = match release::find_medium(&release, Some(&disc_id::musicbrainz(toc)))? {
        Some(medium) => medium.clone(),
        None => release::medium_by_tracks(&release, toc)?.clone(),
    };
    let candidate = release::from_release(&release, &medium)?;
    Ok(OptionDisc { candidate, release, medium })
}

fn fetch_search(artist: &str, artist_id: Option<&str>, title: &str) -> Option<Json> {
    let tls = vergence_tls::Tls::system()?;
    let mut mb = Mb { tls: Arc::new(tls), last: None };
    let (status, body) = mb.get(&run::search_url(artist, artist_id, title)).ok()?;
    if !(200..300).contains(&status) {
        return None;
    }
    json::parse(std::str::from_utf8(&body).ok()?).ok()
}

struct Mb {
    tls: Arc<dyn vergence_http::Connector>,
    last: Option<Instant>,
}

impl Mb {
    fn get(&mut self, url: &str) -> Result<(u16, Vec<u8>), ()> {
        if let Some(then) = self.last {
            std::thread::sleep(PACE.saturating_sub(then.elapsed()));
        }
        self.last = Some(Instant::now());
        http_get(url, Some(Arc::clone(&self.tls)), json::MAX_BYTES as u64).map_err(|_| ())
    }
}

/// The chosen release, asked for by its id with the long include list.
/// A failure, or a document this disc is not on, keeps the disc-lookup
/// release and the rip continues. A recording's ISRCs are not copied onto
/// the disc: the ISRC tag stays the disc's own code, which is read later.
fn adopt_release(album: &mut Album, tls: Option<&Arc<dyn vergence_http::Connector>>, handle: &Handle, waker: &Waker) {
    let Some(id) = mbid_of(&album.release) else { return };
    let Some(tls) = tls else {
        tell(handle, waker, "The release's performers and works could not be fetched. The disc's listing is used.");
        return;
    };
    let mut mb = Mb { tls: Arc::clone(tls), last: None };
    let (status, body) = match mb.get(&run::release_url(id)) {
        Ok(answer) => answer,
        Err(()) => {
            tell(handle, waker, "The release's performers and works could not be fetched. The disc's listing is used.");
            return;
        }
    };
    if !(200..300).contains(&status) {
        tell(handle, waker, "The release's performers and works could not be fetched. The disc's listing is used.");
        return;
    }
    let Ok(text) = String::from_utf8(body) else {
        tell(handle, waker, "The release's performers and works could not be read. The disc's listing is used.");
        return;
    };
    let Ok(doc) = json::parse(&text) else {
        tell(handle, waker, "The release's performers and works could not be read. The disc's listing is used.");
        return;
    };
    let disc = disc_id::musicbrainz(&album.toc);
    let medium = match release::find_medium(&doc, Some(&disc)) {
        Ok(Some(medium)) => Some(medium.clone()),
        _ => release::medium_by_tracks(&doc, &album.toc).ok().cloned(),
    };
    let Some(medium) = medium else {
        tell(handle, waker, "The release's performers and works could not be read. The disc's listing is used.");
        return;
    };
    album.release = doc;
    album.medium = medium;
}

/// The 500-pixel front, then the full front only when that one is missing,
/// then the release group's 500-pixel front. One try at each address.
/// The bytes are kept even when they cannot be decoded: the file is still
/// written, and the page keeps its placeholder.
fn fetch_front(album: &Album, tls: Option<&Arc<dyn vergence_http::Connector>>, handle: &Handle, waker: &Waker) {
    if mbid_of(&album.release).is_none() {
        tell(handle, waker, "No front cover: the disc is self-described.");
        return;
    }
    match tls.and_then(|tls| front_of(&album.release, tls)) {
        Some(cover) => {
            handle.set_cover(cover);
            waker.wake();
        }
        None => tell(handle, waker, "No front cover reachable; ripping without it."),
    }
}

/// The archive's image host drops connections for minutes at a time, so the
/// other editions are asked for this long at most, and three failures in a
/// row end it.
const BACK_BUDGET: Duration = Duration::from_secs(90);
const BACK_FAILURES: u32 = 3;
/// An album with no small copy of its back sends the full scan.
const BACK_CAP: u64 = 20 * 1024 * 1024;

/// Saves `back.jpg` in a filed album, looked up by the ids in its own tags.
/// An answer of none and no answer are told apart. Neither fails the rip.
fn fetch_back(album: &Path, tls: Option<&Arc<dyn vergence_http::Connector>>, handle: &Handle, waker: &Waker) {
    let place = album.join("back.jpg");
    if place.exists() {
        return;
    }
    let (release, group) = album_ids(album);
    if release.is_none() && group.is_none() {
        tell(handle, waker, "No back cover: the album has no MusicBrainz ids to look it up by.");
        return;
    }
    tell(handle, waker, "Looking for the back cover.");
    let found = match tls {
        Some(tls) => find_back(release.as_deref(), group.as_deref(), tls, handle),
        None => Err("HTTPS is not available".into()),
    };
    match found {
        Ok(Some((image, source))) => {
            let part = album.join("back.jpg.part");
            let saved = std::fs::write(&part, &image).and_then(|()| std::fs::rename(&part, &place));
            match saved {
                Ok(()) => tell(handle, waker, &format!("Back cover saved, from {source}.")),
                Err(err) => {
                    let _ = std::fs::remove_file(&part);
                    tell(handle, waker, &format!("The back cover could not be saved ({err})."));
                }
            }
        }
        Ok(None) => tell(handle, waker, "No back cover: the Cover Art Archive has none for this album."),
        Err(_) if handle.stop_flag().load(Ordering::Relaxed) => {
            tell(handle, waker, "Stopped looking for the back cover.");
        }
        Err(why) => tell(handle, waker, &format!("No back cover: the Cover Art Archive did not answer ({why}).")),
    }
}

/// The release and release group ids in the album's first track.
fn album_ids(album: &Path) -> (Option<String>, Option<String>) {
    let mut tracks: Vec<PathBuf> = std::fs::read_dir(album)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    tracks.retain(|path| path.extension().is_some_and(|ext| ext == "flac"));
    tracks.sort();
    let tags = tracks
        .first()
        .and_then(|path| std::fs::File::open(path).ok())
        .and_then(|file| vergence_deadwax::flac::read_tags_from(&mut std::io::BufReader::new(file)).ok())
        .unwrap_or_default();
    let id = |key: &str| {
        tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.clone()).filter(|id| disc_id::is_mbid(id))
    };
    (id("MUSICBRAINZ_ALBUMID"), id("MUSICBRAINZ_RELEASEGROUPID"))
}

/// The image and where it came from. None is an answer: no edition has one.
fn find_back(
    release: Option<&str>,
    group: Option<&str>,
    tls: &Arc<dyn vergence_http::Connector>,
    handle: &Handle,
) -> Result<Option<(Vec<u8>, String)>, String> {
    if let Some(id) = release
        && let Some(image) = back_of(id, tls)?
    {
        return Ok(Some((image, "this release".into())));
    }
    let Some(group) = group else { return Ok(None) };
    let mut mb = Mb { tls: Arc::clone(tls), last: None };
    let (status, body) =
        mb.get(&back_cover::editions_url(group)).map_err(|()| "MusicBrainz could not be reached".to_string())?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(format!("MusicBrainz answered {status}"));
    }
    let browse = read_json(&body).ok_or("MusicBrainz's answer could not be read")?;
    let started = Instant::now();
    let mut failed = 0;
    let mut last = None;
    for edition in back_cover::ranked(&browse, release) {
        if handle.stop_flag().load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        if started.elapsed() > BACK_BUDGET {
            return Err(format!("gave up after {} seconds", BACK_BUDGET.as_secs()));
        }
        match back_of(&edition.id, tls) {
            Ok(Some(image)) => return Ok(Some((image, edition.source()))),
            Ok(None) => failed = 0,
            Err(why) => {
                failed += 1;
                if failed >= BACK_FAILURES {
                    return Err(why);
                }
                last = Some(why);
            }
        }
    }
    // An edition that never answered may have been the one with a back.
    last.map_or(Ok(None), Err)
}

/// One release's back. None when the archive has none for it.
fn back_of(id: &str, tls: &Arc<dyn vergence_http::Connector>) -> Result<Option<Vec<u8>>, String> {
    let Some(index) = archive_get(&back_cover::index_url(id), tls, json::MAX_BYTES as u64)? else { return Ok(None) };
    let index = read_json(&index).ok_or("its image list could not be read")?;
    let Some(url) = back_cover::pick(&index) else { return Ok(None) };
    if !back_cover::is_archive_url(&url) {
        return Err("the image is not on the archive".into());
    }
    Ok(archive_get(&url, tls, BACK_CAP)?.filter(|image| back_cover::is_image(image)))
}

/// The body, or None when the archive has no such thing: 404, or the 400 it
/// gives a question it cannot serve. No answer, or a 5xx, is asked once more.
fn archive_get(url: &str, tls: &Arc<dyn vergence_http::Connector>, max: u64) -> Result<Option<Vec<u8>>, String> {
    let mut why = String::new();
    for attempt in 0..2 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(3));
        }
        match cover_get(url, tls, max) {
            Ok((200..=299, body)) => return Ok(Some(body)),
            Ok((400 | 404, _)) => return Ok(None),
            Ok((status, _)) => {
                why = format!("it answered {status}");
                if status < 500 {
                    break;
                }
            }
            Err(err) => why = err,
        }
    }
    Err(why)
}

fn read_json(body: &[u8]) -> Option<Json> {
    json::parse(std::str::from_utf8(body).ok()?).ok()
}

/// The front cover for the Disc page, as soon as a release is picked.
pub(crate) fn front_cover(release: &Json) -> Option<Arc<run::SavedCover>> {
    let tls = Arc::new(vergence_tls::Tls::system()?) as Arc<dyn vergence_http::Connector>;
    front_of(release, &tls)
}

fn front_of(release: &Json, tls: &Arc<dyn vergence_http::Connector>) -> Option<Arc<run::SavedCover>> {
    let id = mbid_of(release)?;
    let group = release
        .get("release-group")
        .and_then(|group| group.get("id"))
        .and_then(JsonRead::as_str)
        .filter(|id| disc_id::is_mbid(id));
    let jpeg = cover_bytes(id, group, tls)?;
    let image = decode_cover(&jpeg);
    Some(Arc::new(run::SavedCover { jpeg, image }))
}

fn mbid_of(release: &Json) -> Option<&str> {
    release.get("id").and_then(JsonRead::as_str).filter(|id| disc_id::is_mbid(id))
}

fn tell(handle: &Handle, waker: &Waker, line: &str) {
    handle.say(line);
    waker.wake();
}

/// Four mebibytes. A 500-pixel front is far smaller. The full front is
/// capped here so a scan does not arrive whole.
const COVER_CAP: u64 = 4 * 1024 * 1024;

fn cover_bytes(id: &str, group: Option<&str>, tls: &Arc<dyn vergence_http::Connector>) -> Option<Vec<u8>> {
    let small = format!("https://coverartarchive.org/release/{id}/front-500");
    match cover_get(&small, tls, COVER_CAP) {
        Ok((status, body)) if (200..300).contains(&status) && !body.is_empty() => return Some(body),
        Ok((404, _)) => {
            let full = format!("https://coverartarchive.org/release/{id}/front");
            if let Ok((status, body)) = cover_get(&full, tls, COVER_CAP)
                && (200..300).contains(&status)
                && !body.is_empty()
            {
                return Some(body);
            }
        }
        _ => {}
    }
    group_front_bytes(group?, tls)
}

/// The front the archive shows for an album, whichever release it is from.
fn group_front_bytes(group: &str, tls: &Arc<dyn vergence_http::Connector>) -> Option<Vec<u8>> {
    let url = format!("https://coverartarchive.org/release-group/{group}/front-500");
    match cover_get(&url, tls, COVER_CAP) {
        Ok((status, body)) if (200..300).contains(&status) && !body.is_empty() => Some(body),
        _ => None,
    }
}

fn decode_cover(jpeg: &[u8]) -> Option<Arc<Image>> {
    let picture = vergence_decode::decode_data(jpeg, Some((500, 500))).ok()?;
    let frame = picture.frames.into_iter().next()?;
    if picture.width == 0 || picture.height == 0 || frame.rgba.is_empty() {
        return None;
    }
    Some(Arc::new(Image { width: picture.width, height: picture.height, rgba: frame.rgba }))
}

/// One attempt. The archive answers 307 and sends the picture on to
/// archive.org, so those hosts are followed. A 503 is not tried again.
fn cover_get(url: &str, tls: &Arc<dyn vergence_http::Connector>, max: u64) -> Result<(u16, Vec<u8>), String> {
    if !run::may_touch_drive() {
        return Err("This session does not use the network.".into());
    }
    let url = vergence_http::Url::parse(url).map_err(|_| "The cover address could not be read.".to_string())?;
    let opts = Options {
        agent: run::AGENT.into(),
        tls: Some(Arc::clone(tls)),
        connect: Duration::from_secs(10),
        answer: Duration::from_secs(30),
        max_body: max,
        public_only: true,
        redirect_hosts: vec!["archive.org".into(), "*.archive.org".into()],
        ..Options::default()
    };
    match vergence_http::get(&url, &opts) {
        Ok(response) => {
            let status = response.status();
            let body = response.bytes().map_err(|_| "The cover could not be read.".to_string())?;
            Ok((status, body))
        }
        Err(err) => Err(err.to_string()),
    }
}

/// How often a busy server is asked again, after 2, 4, 7 and 9 seconds.
const BUSY_TRIES: u32 = 4;

fn http_get(url: &str, tls: Option<Arc<dyn vergence_http::Connector>>, max: u64) -> Result<(u16, Vec<u8>), String> {
    if !run::may_touch_drive() {
        return Err("This session does not use the network.".into());
    }
    let url = vergence_http::Url::parse(url).map_err(|_| "The lookup address could not be read.".to_string())?;
    let opts = Options {
        agent: run::AGENT.into(),
        tls,
        connect: Duration::from_secs(10),
        answer: Duration::from_secs(30),
        max_body: max,
        public_only: true,
        ..Options::default()
    };
    let mut why = String::from("could not be reached");
    // MusicBrainz turns away a good part of what it is asked when it is busy,
    // whoever asks. It wants a longer pause each time, not a second try at once.
    let mut busy = 0;
    let mut attempt = 0;
    while attempt < 2 {
        match vergence_http::get(&url, &opts) {
            Ok(response) => {
                let status = response.status();
                if status == 503 && busy < BUSY_TRIES {
                    busy += 1;
                    std::thread::sleep(PACE * (2 * busy));
                    continue;
                }
                let body = response.bytes().map_err(|_| "The answer could not be read.".to_string())?;
                return Ok((status, body));
            }
            Err(err) => {
                why = err.to_string();
                if attempt == 0 {
                    std::thread::sleep(Duration::from_secs(2));
                }
                attempt += 1;
            }
        }
    }
    Err(why)
}
