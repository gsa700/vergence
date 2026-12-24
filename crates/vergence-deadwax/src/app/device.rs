//! The drive and the lookups. A worker calls these. The window's own thread
//! does not, and this file is not in the tests or the picture build.
//!
//! Each function returns without opening a device or a socket when this
//! session may not touch the drive. A lookup sends the program's name, its
//! version, and the public project address, and nothing else.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use vergence_deadwax::accuraterip::{self, Block};
use vergence_deadwax::disc_id;
use vergence_deadwax::drive::{self, Drive, DriveIdentity, ReadHooks};
use vergence_deadwax::json::{self, Json, JsonRead};
use vergence_deadwax::release::{self, ReleaseCandidate};
use vergence_deadwax::session::{Pass, SessionError, TrackSource};
use vergence_deadwax::toc::Toc;
use vergence_http::Options;
use vergence_widgets::Waker;

use super::run::{self, Album, Choices, Handle, Outcome};
use super::settings;

const PACE: Duration = Duration::from_millis(1100);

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
    pub disc_id: String,
    pub offset: Option<i32>,
    pub blocks: Vec<Block>,
    pub absent: bool,
    pub notice: Vec<String>,
    pub drive: String,
    pub device: std::path::PathBuf,
    pub identity: DriveIdentity,
    pub options: Vec<OptionDisc>,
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
    let toc = match Drive::open(&device) {
        Ok(opened) => match opened.read_toc() {
            Ok((toc, _)) => toc,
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
        offset,
        blocks,
        absent,
        notice,
        drive: format!("{} {}", identity.vendor.trim(), model),
        device,
        identity,
        options,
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

/// Waits until `device` holds a different disc, or the tray has been empty
/// and a disc is back. Returns as soon as `stop` is set. The lookup is the
/// caller's: this only watches the table of contents.
pub(crate) fn wait_for_change(device: &Path, previous: &str, stop: &AtomicBool) {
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
            Some(id) if away || id != previous => return,
            Some(_) => {}
        }
    }
}

/// Opens the tray. A command already sent is left to finish.
pub(crate) fn eject(device: &Path) -> Result<(), String> {
    if !run::may_touch_drive() {
        return Err("This session does not open the drive.".into());
    }
    Drive::open(device).map_err(|err| err.to_string())?.eject().map_err(|err| err.to_string())
}

/// Files the album from the open drive. `search_for` is the artist and the
/// original album title when Finish the new album applies. The tray opens
/// only when the rip says to.
pub(crate) fn run_rip(
    album: &Album,
    choices: &Choices,
    device: &Path,
    keep_as_own: bool,
    search_for: Option<(&str, &str)>,
    handle: &Handle,
    waker: &Waker,
) -> Outcome {
    if !run::may_touch_drive() {
        return fail(handle, waker, "This session does not open the drive.");
    }
    let Some(offset) = album.offset else {
        return run::execute(album, choices, &mut Idle, handle, keep_as_own, None, Some(waker));
    };
    let search = search_for.and_then(|(artist, title)| fetch_search(artist, title));
    let drive = match Drive::open(device) {
        Ok(drive) => drive,
        Err(err) => return fail(handle, waker, &err.to_string()),
    };
    if album.speed_limit.is_some() {
        let _ = drive.set_speed(album.speed_limit);
    }
    let mut source = DriveSource { drive: &drive, toc: &album.toc, offset, handle, waker };
    let outcome = run::execute(album, choices, &mut source, handle, keep_as_own, search.as_ref(), Some(waker));
    if let Outcome::Filed { eject: true, .. } = &outcome {
        let _ = drive.eject();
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
        let mut damaged = move |_sector: i32, _state: drive::SectorState| {
            if damage_handle.note_damaged() {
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
    let url = accuraterip::AccurateRipId::of(toc).url();
    let (status, body) = http_get(&url, None, accuraterip::MAX_BYTES as u64).map_err(|_| ())?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(());
    }
    accuraterip::parse(&body).map(Some).map_err(|_| ())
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

fn fetch_search(artist: &str, title: &str) -> Option<Json> {
    let tls = vergence_tls::Tls::system()?;
    let mut mb = Mb { tls: Arc::new(tls), last: None };
    let (status, body) = mb.get(&run::search_url(artist, title)).ok()?;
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
    for attempt in 0..2 {
        match vergence_http::get(&url, &opts) {
            Ok(response) => {
                let status = response.status();
                if status == 503 && attempt == 0 {
                    std::thread::sleep(PACE);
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
            }
        }
    }
    Err(why)
}
