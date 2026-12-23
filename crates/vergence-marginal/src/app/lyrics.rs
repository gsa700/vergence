//! The Lyrics tab (spec §3.2; the Avalonia Marginal's LyricsPanel): one
//! album's tracks with what lyrics each has, an editor for one track's,
//! the track played to time them by hand, and LRCLIB asked for them.
//! Whatever is used goes to the album's Pending; nothing is written here.
//!
//! - **Plain and Synced** views of the same text: Plain shows the words
//!   alone, and is read-only when the lyrics have times (edit in Synced to
//!   keep them).
//! - **Tap to time**: the track plays, the editor holds still, and each
//!   Space puts the playing position on the next line with words (from the
//!   first line without a time). Backspace takes the last stamp back and
//!   plays from 3 s before it. −0.1 s and +0.1 s move the caret's line (or
//!   the one just stamped); Shift moves every timed line.
//! - **LRCLIB**: "Search this track" lists what it has, best first, to
//!   preview or use; "Find lyrics for the album" asks for every track
//!   without synced lyrics (and none waiting in Pending), and uses a match
//!   without asking only when it fits (length within 2 s, same artist and
//!   title) and is better than what the track has: lyrics where there were
//!   none, times where there were only words. Three tracks in a row it does
//!   not answer for and it is taken to be down for now.
//!
//! Playing is AlbumWall's engine (Hymie's decoders in their confined
//! helper), one track at a time, at the album's ReplayGain.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use vergence_albumwall::player::{self, Command, Loudness, Player};
use vergence_marginal::album::{Album, Tone, TrackFile};
use vergence_marginal::fields;
use vergence_marginal::lrc;
use vergence_marginal::lyrics::{self as lyr, Where};
use vergence_marginal::online::{LyricsFit, Web};
use vergence_marginal::read::Lyrics;
use vergence_widgets::edit::Pos;
use vergence_widgets::{
    Align, AreaOptions, ButtonLook, Chip, Element, Length, Padding, TextDoc, Theme, Waker, Window, button, checkbox,
    column, field, key_cap, label, panel, row, rule, scroll, slider, space, text_area,
};

use super::{Marginal, Msg};

pub(super) const TRACKS: f32 = 270.0;
pub(super) const SIDE: f32 = 340.0;
/// Tracks in a row LRCLIB may fail before an album's search stops.
const MAX_FAILURES_IN_A_ROW: usize = 3;

#[derive(Debug, Clone)]
pub enum L {
    Track(PathBuf),
    Synced(bool),
    Edited,
    Use,
    Revert,
    Remove,
    ToTag(bool),
    ToLrc(bool),
    TimesInTag(bool),
    Play,
    Seek(f32),
    Volume(f32),
    Tap,
    BackLine,
    Nudge(i64),
    ShiftBy(String),
    /// Shift all…: its row shown or put away.
    Shifting(bool),
    Shift,
    FindOne,
    FindAll,
    Stop,
    Preview(usize),
    UseResult(usize),
}

/// What the network thread sends back.
enum Mail {
    Busy(u64, String),
    Found { generation: u64, path: PathBuf, result: Result<Vec<LyricsFit>, String>, album: bool },
    Done { generation: u64, stopped: bool },
}

/// A track to ask LRCLIB about.
struct Ask {
    path: PathBuf,
    artist: String,
    title: String,
    album: String,
    seconds: f64,
}

/// Counts for the album's search, said when it ends.
#[derive(Default)]
struct Tally {
    tracks: usize,
    asked: usize,
    queued: usize,
    failed: usize,
    already: usize,
    error: Option<String>,
}

pub struct LyricsTab {
    /// The tab is shown in place of Tags & art.
    pub on: bool,
    folder: Option<PathBuf>,
    pub(super) track: Option<PathBuf>,
    doc: TextDoc,
    /// The text the editor was loaded with (or last used): what "changed" is
    /// measured from.
    loaded: String,
    /// What the track has, or will have once Pending is written: Use is
    /// offered while the editor holds anything else.
    base: String,
    /// The .lrc beside the shown track, as read.
    lrc_now: Option<String>,
    synced: bool,
    note: String,
    pub(super) to: Where,
    results: HashMap<PathBuf, Vec<LyricsFit>>,
    found: HashMap<PathBuf, (String, Tone)>,
    found_note: String,
    busy: Option<String>,
    generation: Arc<AtomicU64>,
    tally: Option<Tally>,
    mail: Option<(Sender<Mail>, Receiver<Mail>)>,
    player: Option<Player>,
    playing: Option<PathBuf>,
    pub(super) volume: f32,
    /// Shift all…'s row is open.
    shifting: bool,
    /// Tap to time: the line Space stamps next.
    tap: Option<usize>,
    tapping: bool,
    /// Lines stamped since Tap to time began, newest last, with the time each
    /// had before, so Back a line undoes them in turn.
    tapped: Vec<(usize, Option<u64>)>,
    shift_by: String,
}

impl LyricsTab {
    /// The tab with the choices kept from the last run.
    pub(super) fn kept(to: Where, volume: f32) -> LyricsTab {
        LyricsTab { to, volume, ..LyricsTab::default() }
    }
}

impl Default for LyricsTab {
    fn default() -> LyricsTab {
        LyricsTab {
            on: false,
            folder: None,
            track: None,
            doc: TextDoc::with_options("", options(true)),
            loaded: String::new(),
            base: String::new(),
            lrc_now: None,
            synced: true,
            note: String::new(),
            to: Where::default(),
            results: HashMap::new(),
            found: HashMap::new(),
            found_note: String::new(),
            busy: None,
            generation: Arc::default(),
            tally: None,
            mail: None,
            player: None,
            playing: None,
            volume: 0.8,
            shifting: false,
            tap: None,
            tapping: false,
            tapped: Vec::new(),
            shift_by: "0.5".into(),
        }
    }
}

fn options(editable: bool) -> AreaOptions {
    AreaOptions { wrap: true, current_line: true, editable, size: Some(13.0), ..AreaOptions::default() }
}

/// The artist, title and album LRCLIB is asked with.
fn track_words(t: &TrackFile, album: &Album) -> (String, String, String) {
    let artist = t.get(fields::ARTIST).map_or_else(|| album.artist().to_string(), str::to_string);
    let title = t.get(fields::TITLE).map_or_else(
        || t.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        str::to_string,
    );
    let a = t.get(fields::ALBUM).map_or_else(|| album.title().to_string(), str::to_string);
    (artist, title, a)
}

fn kind_words(k: Lyrics) -> &'static str {
    match k {
        Lyrics::None => "none",
        Lyrics::Plain => "plain",
        Lyrics::Synced => "synced",
    }
}

/// What a search found for a track, in a word or two.
fn found_mark(fits: &[LyricsFit]) -> (String, Tone) {
    match fits.first() {
        None => ("none found".into(), Tone::Note),
        Some(f) if f.automatic && f.result.synced.is_some() => ("synced found".into(), Tone::Clean),
        Some(f) if f.automatic => ("plain found".into(), Tone::Clean),
        Some(f) => {
            (format!("check: {}", f.words().split(" · ").next().unwrap_or("").replace("length ", "")), Tone::Fixable)
        }
    }
}

/// What Find lyrics for the album says when it is done.
fn find_all_note(t: &Tally, stopped: bool) -> String {
    if t.tracks == 0 {
        return if t.already == 0 {
            "Every track already has synced lyrics.".into()
        } else {
            "Every track has synced lyrics or lyrics waiting in Pending.".into()
        };
    }
    let mut found = format!("{} of {} tracks found and added to Pending", t.queued, t.tracks);
    if t.already > 0 {
        found += &format!(" ({} already in Pending, not asked again)", t.already);
    }
    if t.failed == 0 && !stopped {
        return format!("{found}; the rest are marked to look at.");
    }
    let why = t.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default();
    if stopped {
        let not_asked = t.tracks - t.asked;
        format!(
            "{found}. LRCLIB stopped answering{why}: {} not asked. Press Find lyrics for the album again later for those.",
            t.failed + not_asked
        )
    } else {
        format!("{found}. {} couldn't be asked{why}: press Find lyrics for the album again for those.", t.failed)
    }
}

/// Asks LRCLIB about each track in turn, until the window's search changes.
fn ask_lrclib(asks: Vec<Ask>, album: bool, generation: Arc<AtomicU64>, mine: u64, out: Sender<Mail>, waker: Waker) {
    let send = |m: Mail| {
        let _ = out.send(m);
        waker.wake();
    };
    let current = || generation.load(Ordering::Relaxed) == mine;
    if std::env::var_os("VERGENCE_MARGINAL_NO_NETWORK").is_some() {
        for a in asks {
            let result = Err("not asked (VERGENCE_MARGINAL_NO_NETWORK is set)".to_string());
            send(Mail::Found { generation: mine, path: a.path, result, album });
        }
        send(Mail::Done { generation: mine, stopped: false });
        return;
    }
    let Some(web) = Web::new() else {
        for a in asks {
            let result = Err("Vergence's TLS helper is not installed".to_string());
            send(Mail::Found { generation: mine, path: a.path, result, album });
        }
        send(Mail::Done { generation: mine, stopped: false });
        return;
    };
    let total = asks.len();
    let mut in_a_row = 0;
    for (i, a) in asks.into_iter().enumerate() {
        if !current() {
            return;
        }
        let words = if album {
            format!("Asking LRCLIB: {} of {total} tracks…", i + 1)
        } else {
            format!("Asking LRCLIB about \u{201c}{}\u{201d}…", a.title)
        };
        send(Mail::Busy(mine, words));
        let result = web.lyrics_for(&a.artist, &a.title, &a.album, a.seconds);
        in_a_row = if result.is_err() { in_a_row + 1 } else { 0 };
        if !current() {
            return;
        }
        send(Mail::Found { generation: mine, path: a.path, result, album });
        if in_a_row >= MAX_FAILURES_IN_A_ROW {
            send(Mail::Done { generation: mine, stopped: true });
            return;
        }
    }
    send(Mail::Done { generation: mine, stopped: false });
}

impl Marginal {
    fn lyr_track(&self) -> Option<&TrackFile> {
        let p = self.lyrics.track.as_ref()?;
        self.current()?.tracks.iter().find(|t| &t.path == p)
    }

    /// The tab follows the album shown: its first track, searches kept only
    /// for the same album.
    pub(super) fn lyrics_follow(&mut self) {
        let folder = self.current().map(|a| a.folder.clone());
        if folder != self.lyrics.folder {
            self.lyrics.folder = folder;
            self.lyrics.results.clear();
            self.lyrics.found.clear();
            self.lyrics.found_note.clear();
            self.lyrics.generation.fetch_add(1, Ordering::Relaxed);
            self.lyrics.busy = None;
            self.lyrics.tally = None;
            let first = self.current().and_then(|a| a.tracks.first()).map(|t| t.path.clone());
            self.lyrics_show(first);
        } else if self.lyr_track().is_none() {
            let first = self.current().and_then(|a| a.tracks.first()).map(|t| t.path.clone());
            self.lyrics_show(first);
        }
    }

    /// One track in the editor: what Pending will give it, else what it has.
    pub(super) fn lyrics_show(&mut self, track: Option<PathBuf>) {
        if track != self.lyrics.playing {
            self.lyrics_stop();
        }
        self.lyrics.track = track.clone();
        self.lyrics.lrc_now = track.as_deref().and_then(vergence_marginal::library::lrc_text);
        let text = match (&track, self.lyr_track()) {
            (Some(p), Some(t)) => {
                lyr::pending_text(&self.pending, p).unwrap_or_else(|| lyr::current(t, self.lyrics.lrc_now.as_deref()))
            }
            _ => String::new(),
        };
        self.lyrics.base = text.clone();
        self.lyrics.loaded = text;
        self.lyrics_view();
    }

    /// The editor as the view asks: the text with times, or the words alone.
    fn lyrics_view(&mut self) {
        let l = &mut self.lyrics;
        let has_times = lrc::kind_of(&l.loaded) == Lyrics::Synced;
        let shown = if l.synced { l.loaded.clone() } else { lrc::plain(&l.loaded) };
        let editable = l.track.is_some() && (l.synced || !has_times) && !l.tapping;
        {
            let mut d = l.doc.borrow_mut();
            d.set_options(options(editable));
            d.set_text(&shown);
        }
        l.note = if l.track.is_none() {
            String::new()
        } else if !l.synced && has_times {
            "The words alone; edit in Synced to keep the times.".into()
        } else if l.synced && !has_times && !l.loaded.is_empty() {
            "No times yet: lines without [mm:ss.xx] are plain lyrics.".into()
        } else {
            // The usual case: the hint under the editor says it.
            String::new()
        };
    }

    fn lyrics_text(&self) -> String {
        self.lyrics.doc.borrow().text()
    }

    /// The lyrics being worked on, times and all: the editor's, or in Plain
    /// of timed lyrics (read-only there) the text behind it.
    fn lyrics_working(&self) -> String {
        let l = &self.lyrics;
        if l.synced || lrc::kind_of(&l.loaded) != Lyrics::Synced { self.lyrics_text() } else { l.loaded.clone() }
    }

    /// The editor holds something not yet used.
    fn lyrics_unused(&self) -> bool {
        self.lyrics.track.is_some() && lrc::tidy(&self.lyrics_working()) != lrc::tidy(&self.lyrics.base)
    }

    /// Text from a timing step into the editor, changed in place line by
    /// line (the view stays where it is), the caret put on `line`.
    fn lyrics_set_edited(&mut self, text: &str, line: usize) {
        let mut d = self.lyrics.doc.borrow_mut();
        let old = lrc::lines(&d.text());
        let new = lrc::lines(text);
        let editable = d.options().editable;
        if !editable {
            d.set_options(options(true));
        }
        if old.len() == new.len() {
            for (i, (a, b)) in old.iter().zip(&new).enumerate() {
                if a != b {
                    d.set_selection(Pos::new(i, 0), Pos::new(i, a.len()));
                    d.insert(b);
                }
            }
        } else {
            d.set_text(text);
        }
        if !editable {
            d.set_options(options(false));
        }
        d.set_selection(Pos::new(line, 0), Pos::new(line, 0));
    }

    /// Puts `text` in Pending for the track, as the Write-to ticks say.
    fn lyrics_use(&mut self, path: &Path, text: &str) -> bool {
        let Some(t) = self.current().and_then(|a| a.tracks.iter().find(|t| t.path == path)) else { return false };
        let lrc_now = if Some(path) == self.lyrics.track.as_deref() {
            self.lyrics.lrc_now.clone()
        } else {
            vergence_marginal::library::lrc_text(path)
        };
        let changes = lyr::set(t, lrc_now.as_deref(), text, self.lyrics.to);
        let any = !changes.is_empty();
        lyr::replace(&mut self.pending, path, changes);
        any
    }

    fn lyrics_stop(&mut self) {
        if let Some(p) = &self.lyrics.player {
            p.send(Command::Stop);
        }
        self.lyrics.playing = None;
        self.lyrics_tap(false);
    }

    fn lyrics_play(&mut self) {
        let Some(path) = self.lyrics.track.clone() else { return };
        if self.lyrics.player.is_none() {
            let Some(w) = self.waker.clone() else { return };
            let (track, _) = player::system();
            let output: Arc<player::OpenOutput> =
                Arc::new(|rate, ch| vergence_sound::named_stream(rate, ch, "Marginal"));
            let p = Player::new(track, output, move || w.wake());
            p.send(Command::Volume(self.lyrics.volume));
            self.lyrics.player = Some(p);
        }
        let Some(p) = &self.lyrics.player else { return };
        if self.lyrics.playing.as_ref() != Some(&path) {
            self.lyrics.playing = Some(path.clone());
            p.send(Command::Play { tracks: vec![path], from: 0, tag: 0, loudness: Loudness::Album });
        } else {
            let paused = p.state().now.is_some_and(|n| n.paused);
            p.send(Command::Pause(!paused));
        }
    }

    /// Where the track is, in seconds, and how long it is.
    fn lyrics_position(&self) -> Option<(f64, f64, bool)> {
        self.lyrics.playing.as_ref()?;
        let now = self.lyrics.player.as_ref()?.state().now?;
        Some((now.seconds, now.length, now.paused))
    }

    fn lyrics_tap(&mut self, on: bool) {
        self.lyrics.tapped.clear();
        if on == self.lyrics.tapping {
            return;
        }
        self.lyrics.tapping = on;
        if on {
            if !self.lyrics.synced {
                self.lyrics.loaded = self.lyrics_working();
                self.lyrics.synced = true;
                self.lyrics_view();
            }
            // From the first line with no time yet (or the first when all
            // have one), not from the caret: after a paste the caret is at
            // the end, and only the last line would be stamped.
            let text = self.lyrics_text();
            let ls = lrc::lines(&text);
            let first = lrc::next_timeable(&text, None);
            let mut untimed = first;
            while let Some(i) = untimed
                && lrc::time_of(&ls[i]).is_some()
            {
                untimed = lrc::next_timeable(&text, Some(i));
            }
            self.lyrics.tap = untimed.or(first);
            if let Some(i) = self.lyrics.tap {
                self.lyrics_set_edited(&text, i);
            }
            if self.lyrics.playing.is_none() {
                self.lyrics_play();
            }
            self.lyrics.doc.borrow_mut().set_options(options(false));
            self.lyrics.note =
                "Tap to time: Space as each line begins · Backspace steps back a line · Tap to time again to stop."
                    .into();
            self.focus_wanted = Some(Some("Lyrics editor".into()));
        } else {
            self.lyrics.tap = None;
            if self.lyrics.track.is_some() {
                self.lyrics.doc.borrow_mut().set_options(options(true));
                self.lyrics.note.clear();
            }
        }
    }

    /// Escape while tapping: stops it.
    pub(super) fn lyrics_tapping_stop(&mut self) -> bool {
        let on = self.lyrics.tapping;
        self.lyrics_tap(false);
        on
    }

    /// Space while tapping: the playing position on the next line.
    pub(super) fn lyrics_stamp(&mut self) -> bool {
        if !self.lyrics.tapping {
            return false;
        }
        let (Some(i), Some((seconds, _, _))) = (self.lyrics.tap, self.lyrics_position()) else { return true };
        let text = self.lyrics_text();
        let before = lrc::lines(&text).get(i).and_then(|l| lrc::time_of(l));
        self.lyrics.tapped.push((i, before));
        // Written as the file will be read: an [offset:] is taken off every
        // time when played, so it is added here.
        let at = (seconds * 1000.0).round() as i64 + lrc::offset(&text);
        let text = lrc::set_time(&text, i, at);
        self.lyrics.tap = lrc::next_timeable(&text, Some(i));
        self.lyrics_set_edited(&text, self.lyrics.tap.unwrap_or(i));
        if self.lyrics.tap.is_none() {
            self.lyrics_tap(false);
        }
        true
    }

    /// Undoes the last stamp: the line gets back what it had, Space stamps
    /// it next, and playing goes 3 s before where it was stamped.
    pub(super) fn lyrics_back_line(&mut self) -> bool {
        if !self.lyrics.tapping {
            return false;
        }
        let Some((line, before)) = self.lyrics.tapped.pop() else { return true };
        let text = self.lyrics_text();
        let stamped = lrc::lines(&text).get(line).and_then(|l| lrc::time_of(l));
        let text = match before {
            Some(b) => lrc::set_time(&text, line, b as i64),
            None => lrc::clear_time(&text, line),
        };
        self.lyrics.tap = Some(line);
        self.lyrics_set_edited(&text, line);
        if let (Some(t), Some(p)) = (stamped, &self.lyrics.player) {
            let heard = (t as f64 - lrc::offset(&text) as f64) / 1000.0;
            p.send(Command::Seek((heard - 3.0).max(0.0)));
        }
        true
    }

    fn lyrics_find(&mut self, album: bool) {
        let Some(a) = self.current() else { return };
        let mut tally = Tally::default();
        let tracks: Vec<&TrackFile> = if album {
            let wanted: Vec<&TrackFile> =
                a.tracks.iter().filter(|t| t.read.is_ok() && t.lyrics() != Lyrics::Synced).collect();
            let asked: Vec<&TrackFile> =
                wanted.iter().copied().filter(|t| !lyr::pending_for(&self.pending, &t.path)).collect();
            tally.already = wanted.len() - asked.len();
            asked
        } else {
            self.lyr_track().into_iter().collect()
        };
        let asks: Vec<Ask> = tracks
            .iter()
            .map(|t| {
                let (artist, title, album) = track_words(t, a);
                Ask { path: t.path.clone(), artist, title, album, seconds: t.seconds }
            })
            .collect();
        tally.tracks = asks.len();
        let mine = self.lyrics.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if asks.is_empty() {
            if album {
                self.lyrics.found_note = find_all_note(&tally, false);
            }
            self.lyrics.busy = None;
            return;
        }
        self.lyrics.tally = album.then_some(tally);
        self.lyrics.busy = Some("Asking LRCLIB…".into());
        let (out, _) = self.lyrics.mail.get_or_insert_with(channel);
        let (out, generation) = (out.clone(), self.lyrics.generation.clone());
        let Some(waker) = self.waker.clone() else { return };
        std::thread::spawn(move || ask_lrclib(asks, album, generation, mine, out, waker));
    }

    /// LRCLIB's answers, and the player's news; true when anything is to show.
    pub(super) fn lyrics_mail(&mut self) -> bool {
        let mut any = self.lyrics.playing.is_some();
        let Some((_, rx)) = &self.lyrics.mail else { return any };
        let mail: Vec<Mail> = rx.try_iter().collect();
        let now = self.lyrics.generation.load(Ordering::Relaxed);
        for m in mail {
            any = true;
            match m {
                Mail::Busy(g, words) if g == now => self.lyrics.busy = Some(words),
                Mail::Found { generation, path, result, album } if generation == now => {
                    if let Some(t) = self.lyrics.tally.as_mut().filter(|_| album) {
                        t.asked += 1;
                    }
                    match result {
                        Ok(fits) => {
                            self.lyrics.found.insert(path.clone(), found_mark(&fits));
                            // Used unasked only when it fits and is better:
                            // lyrics where there were none, times where there
                            // were only words.
                            if album
                                && let Some(best) = fits.first().filter(|f| f.automatic)
                                && let Some(kind) = self
                                    .current()
                                    .and_then(|a| a.tracks.iter().find(|t| t.path == path).map(TrackFile::lyrics))
                            {
                                let better = match kind {
                                    Lyrics::None => best.result.synced.is_some() || best.result.plain.is_some(),
                                    _ => best.result.synced.is_some(),
                                };
                                let text = best.result.text().to_string();
                                if better && self.lyrics_use(&path, &text) {
                                    if let Some(t) = &mut self.lyrics.tally {
                                        t.queued += 1;
                                    }
                                    if self.lyrics.track.as_ref() == Some(&path) {
                                        self.lyrics.loaded = lrc::tidy(&text);
                                        self.lyrics.base = self.lyrics.loaded.clone();
                                        self.lyrics_view();
                                    }
                                }
                            }
                            if !album {
                                self.lyrics.found_note = if fits.is_empty() {
                                    "LRCLIB has nothing for this track.".into()
                                } else {
                                    String::new()
                                };
                            }
                            self.lyrics.results.insert(path, fits);
                        }
                        Err(e) => {
                            self.lyrics.results.remove(&path);
                            self.lyrics.found.insert(path, ("LRCLIB didn't answer".into(), Tone::Missing));
                            if let Some(t) = self.lyrics.tally.as_mut().filter(|_| album) {
                                t.failed += 1;
                                t.error = Some(e.clone());
                            }
                            if !album {
                                self.lyrics.found_note = format!("{e}. Try again later.");
                            }
                        }
                    }
                }
                Mail::Done { generation, stopped } if generation == now => {
                    self.lyrics.busy = None;
                    if let Some(t) = self.lyrics.tally.take() {
                        self.lyrics.found_note = find_all_note(&t, stopped);
                    }
                }
                _ => {}
            }
        }
        any
    }

    pub(super) fn lyrics_update(&mut self, m: L, window: &mut Window) {
        match m {
            L::Track(p) => {
                if self.lyrics.track.as_ref() != Some(&p) {
                    self.lyrics_show(Some(p));
                }
            }
            L::Synced(on) => {
                if on != self.lyrics.synced {
                    // What was typed is kept: Plain shows it without times.
                    // (Plain of timed lyrics is read-only: nothing to keep.)
                    if self.lyrics.synced || lrc::kind_of(&self.lyrics.loaded) != Lyrics::Synced {
                        self.lyrics.loaded = self.lyrics_text();
                    }
                    self.lyrics.synced = on;
                    self.lyrics_view();
                }
            }
            L::Edited => {}
            L::Use => {
                if let Some(p) = self.lyrics.track.clone() {
                    let text = self.lyrics_working();
                    self.lyrics_use(&p, &text);
                    self.lyrics.base = text.clone();
                    self.lyrics.loaded = text;
                }
            }
            L::Revert => {
                if let Some(t) = self.lyr_track() {
                    self.lyrics.loaded = lyr::current(t, self.lyrics.lrc_now.as_deref());
                    self.lyrics_view();
                }
            }
            L::Remove => {
                if let Some(p) = self.lyrics.track.clone() {
                    self.lyrics_use(&p, "");
                    self.lyrics.loaded.clear();
                    self.lyrics.base.clear();
                    self.lyrics_view();
                }
            }
            L::ToTag(on) => self.lyrics.to.tag = on,
            L::ToLrc(on) => self.lyrics.to.lrc = on,
            L::TimesInTag(on) => self.lyrics.to.times_in_tag = on,
            L::Play => self.lyrics_play(),
            L::Seek(s) => {
                if let Some(p) = &self.lyrics.player
                    && self.lyrics.playing.is_some()
                {
                    p.send(Command::Seek(s as f64));
                }
            }
            L::Volume(v) => {
                self.lyrics.volume = v;
                if let Some(p) = &self.lyrics.player {
                    p.send(Command::Volume(v));
                }
            }
            L::Tap => {
                let on = !self.lyrics.tapping;
                self.lyrics_tap(on);
            }
            L::BackLine => {
                self.lyrics_back_line();
            }
            L::Nudge(ms) => {
                let line = match self.lyrics.tap {
                    Some(i) if self.lyrics.tapping && i > 0 => self.lyrics.tapped.last().map_or(i - 1, |&(l, _)| l),
                    _ => self.lyrics.doc.borrow().caret().line,
                };
                let text = lrc::nudge(&self.lyrics_text(), line, ms);
                self.lyrics_set_edited(&text, line);
            }
            L::ShiftBy(s) => self.lyrics.shift_by = s,
            L::Shifting(on) => self.lyrics.shifting = on,
            L::Shift => {
                let by = self.lyrics.shift_by.trim().replace('−', "-").parse::<f64>().unwrap_or(0.0);
                if by != 0.0 && by.is_finite() {
                    let line = self.lyrics.doc.borrow().caret().line;
                    let text = lrc::shift_all(&self.lyrics_text(), (by * 1000.0).round() as i64);
                    self.lyrics_set_edited(&text, line);
                    self.lyrics.shifting = false;
                }
            }
            L::FindOne => self.lyrics_find(false),
            L::FindAll => self.lyrics_find(true),
            L::Stop => {
                self.lyrics.generation.fetch_add(1, Ordering::Relaxed);
                self.lyrics.busy = None;
                if let Some(t) = self.lyrics.tally.take() {
                    self.lyrics.found_note = format!("Stopped: {}", find_all_note(&t, false));
                }
            }
            L::Preview(i) => {
                if let Some(f) = self.lyrics.track.as_ref().and_then(|p| self.lyrics.results.get(p)?.get(i)) {
                    let text = lrc::tidy(f.result.text());
                    self.lyrics.synced = true;
                    // Shown, not used: it differs from what the track has.
                    self.lyrics.loaded = text;
                    self.lyrics_view();
                    self.lyrics.note = "A preview: nothing is used until Use for this track.".into();
                }
            }
            L::UseResult(i) => {
                if let Some(p) = self.lyrics.track.clone()
                    && let Some(text) =
                        self.lyrics.results.get(&p).and_then(|r| r.get(i)).map(|f| f.result.text().to_string())
                {
                    self.lyrics.loaded = lrc::tidy(&text);
                    self.lyrics.base = self.lyrics.loaded.clone();
                    self.lyrics.synced = true;
                    self.lyrics_view();
                    self.lyrics_use(&p, &text);
                }
            }
        }
        window.redraw();
    }

    // ---- the view ---------------------------------------------------------------

    pub(super) fn lyrics_page(&self, t: &Theme) -> Element<Msg> {
        let Some(a) = self.current() else {
            return panel(label("Choose an album.").dim()).padding(Padding::all(22.0)).width(Length::FILL);
        };
        column(vec![
            row(vec![
                self.lyrics_tracks(t, a),
                vergence_widgets::divider(vergence_widgets::Axis::Side, "Tracks width", |e| {
                    Msg::Divide(super::Pane::Tracks, e)
                }),
                self.lyrics_editor(t),
                vergence_widgets::divider(vergence_widgets::Axis::Side, "Lyrics side width", |e| {
                    Msg::Divide(super::Pane::LyricsSide, e)
                }),
                self.lyrics_side(t),
            ])
            .width(Length::FILL)
            .height(Length::FILL),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn lyrics_tracks(&self, t: &Theme, a: &Album) -> Element<Msg> {
        let count = |k: Lyrics| a.tracks.iter().filter(|tr| tr.lyrics() == k).count();
        let counts =
            format!("{} synced · {} plain · {} none", count(Lyrics::Synced), count(Lyrics::Plain), count(Lyrics::None));
        let rows: Vec<Element<Msg>> = a
            .tracks
            .iter()
            .map(|tr| {
                let here = self.lyrics.track.as_ref() == Some(&tr.path);
                let n = tr.get(fields::TRACK).map(|n| n.split('/').next().unwrap_or(n).to_string()).unwrap_or_default();
                let title = tr.get(fields::TITLE).map_or_else(|| tr.name(), str::to_string);
                let now = kind_words(tr.lyrics());
                let waiting = lyr::pending_for(&self.pending, &tr.path);
                let mark = if tr.lyrics() == Lyrics::Synced { Chip::Good } else { Chip::Note };
                let mut second = vec![vergence_widgets::chip(t, now, mark)];
                if waiting {
                    second.push(label("→ pending").size(11.0).color(t.accent));
                }
                if let Some((words, tone)) = self.lyrics.found.get(&tr.path) {
                    let l = label(words.clone()).size(11.0).elide();
                    second.push(if matches!(tone, Tone::Clean | Tone::Note) { l.dim() } else { l.color(t.accent) });
                }
                let spoken = format!(
                    "Track {n}: {title}, lyrics {now}{}{}",
                    if waiting { ", pending" } else { "" },
                    self.lyrics.found.get(&tr.path).map(|(w, _)| format!(", {w}")).unwrap_or_default()
                );
                button(
                    row(vec![
                        label(n).size(12.0).dim().width(Length::Fixed(22.0)),
                        column(vec![label(title).size(13.0).elide().width(Length::FILL), row(second).spacing(8.0)])
                            .spacing(2.0)
                            .width(Length::FILL),
                    ])
                    .spacing(6.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(4.0, 8.0))
                .width(Length::FILL)
                .on_press(Msg::Lyr(L::Track(tr.path.clone())))
                .name(spoken)
            })
            .collect();
        column(vec![
            panel(
                column(vec![
                    label("Tracks").size(11.0).dim().weight(600),
                    label(counts).size(11.0).dim().name(format!("Lyrics: {}", count(Lyrics::Synced))),
                ])
                .spacing(2.0),
            )
            .padding(Padding { top: 10.0, bottom: 6.0, left: 12.0, right: 12.0 })
            .width(Length::FILL),
            scroll(column(rows).spacing(1.0).padding(Padding::hv(0.0, 6.0)).width(Length::FILL))
                .width(Length::FILL)
                .height(Length::FILL),
        ])
        .width(Length::Fixed(self.shown_tracks()))
        .height(Length::FILL)
    }

    fn lyrics_editor(&self, t: &Theme) -> Element<Msg> {
        let l = &self.lyrics;
        let Some(tr) = self.lyr_track() else {
            return panel(label("No track.").dim()).padding(Padding::all(22.0)).width(Length::FILL);
        };
        let title = tr.get(fields::TITLE).map_or_else(|| tr.name(), str::to_string);
        let n = tr.get(fields::TRACK).map(|n| n.split('/').next().unwrap_or(n).to_string()).unwrap_or_default();
        let kind = match tr.lyrics() {
            Lyrics::Synced if tr.lrc => "synced lyrics (.lrc beside it)",
            Lyrics::Synced => "synced lyrics in the tag",
            Lyrics::Plain => "plain lyrics, no times",
            Lyrics::None => "no lyrics",
        };
        let line: Vec<String> =
            [n, super::clock(tr.seconds), kind.to_string()].into_iter().filter(|s| !s.is_empty()).collect();
        let position = self.lyrics_position();
        let (at, length, _) = position.unwrap_or((0.0, tr.seconds, true));
        let playing = position.is_some_and(|p| !p.2);
        let small = |words: &str, m: L| {
            button(label(words).size(12.0)).padding(Padding::hv(3.0, 9.0)).on_press(Msg::Lyr(m)).name(words.to_string())
        };
        let problem = l.player.as_ref().and_then(|p| p.state().problem);
        let narrow = self.editor_width() < 480.0;
        let mut player_row = vec![
            button(label(if playing { "⏸" } else { "▶" }).size(13.0))
                .padding(Padding::hv(3.0, 10.0))
                .on_press(Msg::Lyr(L::Play))
                .name(if playing { "Pause" } else { "Play" }),
            label(lrc::clock(at)).size(12.0).width(Length::Fixed(52.0)).name(format!("Position {}", lrc::clock(at))),
            slider(0.0, length.max(1.0) as f32, at as f32, |v| Msg::Lyr(L::Seek(v))).width(Length::FILL).name("Seek"),
            label(lrc::clock(length)).size(12.0).dim().width(Length::Fixed(52.0)),
        ];
        if !narrow {
            player_row.push(label("Volume").size(11.0).dim());
        }
        player_row.push(
            slider(0.0, 1.0, l.volume, |v| Msg::Lyr(L::Volume(v)))
                .width(Length::Fixed(80.0))
                .name("Volume, for Marginal only; album ReplayGain is applied first"),
        );
        let player_row = row(player_row).spacing(8.0).align(Align::Center).width(Length::FILL);
        let timing_row = row(vec![
            button(row(vec![label("Tap to time").size(12.0), key_cap(t, "Space")]).spacing(6.0).align(Align::Center))
                .look(if l.tapping { ButtonLook::Chosen } else { ButtonLook::Normal })
                .padding(Padding::hv(3.0, 9.0))
                .on_press_if(l.synced || !l.tapping, Msg::Lyr(L::Tap))
                .name("Tap to time"),
            button(row(vec![label("Back a line").size(12.0), key_cap(t, "⌫")]).spacing(6.0).align(Align::Center))
                .padding(Padding::hv(3.0, 9.0))
                .on_press_if(l.tapping && !l.tapped.is_empty(), Msg::Lyr(L::BackLine))
                .name("Back a line"),
            small("−0.1 s", L::Nudge(-100)),
            small("+0.1 s", L::Nudge(100)),
            button(label("Shift all…").size(12.0))
                .look(if l.shifting { ButtonLook::Chosen } else { ButtonLook::Normal })
                .padding(Padding::hv(3.0, 9.0))
                .on_press(Msg::Lyr(L::Shifting(!l.shifting)))
                .name("Shift all"),
        ])
        .spacing(6.0)
        .wrap()
        .align(Align::Center)
        .width(Length::FILL);
        let shift_row = row(vec![
            label("Move every time by").size(12.0),
            field(l.shift_by.clone(), |s| Msg::Lyr(L::ShiftBy(s))).width(Length::Fixed(60.0)).name("Shift by seconds"),
            label("seconds (− earlier, + later)").size(11.0).dim().width(Length::FILL),
            small("Shift", L::Shift),
            small("Cancel", L::Shifting(false)),
        ])
        .spacing(6.0)
        .align(Align::Center)
        .width(Length::FILL);
        // The line being sung, from the editor as it is now.
        let now_line = if l.tapping {
            match l.tap {
                Some(i) => {
                    format!("Space stamps: {}", lrc::lines(&self.lyrics_text()).get(i).map_or("", |s| lrc::words(s)))
                }
                None => "every line is timed".into(),
            }
        } else if let Some((s, _, _)) = position.filter(|_| l.synced) {
            let tl = lrc::Timeline::of(&self.lyrics_text());
            tl.line_at((s * 1000.0) as u64).map(|i| format!("now: {}", lrc::words(&tl.lines[i]))).unwrap_or_default()
        } else {
            problem.unwrap_or_default()
        };
        // The player, the timing tools and the line being sung, one card.
        let mut card = vec![player_row, timing_row];
        if l.shifting {
            card.push(shift_row);
        }
        card.push(
            label(now_line.clone())
                .size(12.0)
                .color(t.accent)
                .elide()
                .width(Length::FILL)
                .name(format!("Now: {now_line}")),
        );
        let player_card = panel(column(card).spacing(8.0).width(Length::FILL))
            .edge(t.line, 1.0)
            .radius(8.0)
            .padding(Padding::hv(8.0, 12.0))
            .width(Length::FILL);
        let unused = self.lyrics_unused();
        let views = vergence_widgets::toolbar::tabs(
            vec![("Plain", Msg::Lyr(L::Synced(false))), ("Synced", Msg::Lyr(L::Synced(true)))],
            usize::from(l.synced),
            t,
        );
        // Nothing is written from this tab: what is used waits in Pending, to
        // be looked at with the album on Tags & art and written there (or not).
        let counted = pending_counts(&self.pending);
        let write_row = row(if counted.0 == 0 {
            vec![label("Nothing pending: Use puts lyrics in Pending; nothing is written until Write on Tags & art.")
                .size(11.0)
                .dim()
                .wrap()
                .width(Length::FILL)]
        } else {
            vec![
                label(format!(
                    "Pending: {} change{} in {} file{}, not written yet. Look at them on Tags & art, then Write, or don't.",
                    counted.0,
                    if counted.0 == 1 { "" } else { "s" },
                    counted.1,
                    if counted.1 == 1 { "" } else { "s" }
                ))
                .size(12.0)
                .weight(600)
                .wrap()
                .width(Length::FILL),
                button(label("Review on Tags & art").size(12.0))
                    .look(ButtonLook::Accent)
                    .padding(Padding::hv(3.0, 12.0))
                    .on_press(Msg::Tab(false))
                    .name("Review the pending changes on Tags & art"),
            ]
        })
        .spacing(8.0)
        .align(Align::Center)
        .width(Length::FILL);
        // Pending shows as a bar in the accent, so it is not taken for written.
        // What the editor holds (or was last told), beside its buttons; over
        // them where there is no room.
        let note = label(match (l.note.as_str(), l.synced) {
            ("", true) => "LRC: a time per line",
            ("", false) => "The words alone",
            (note, _) => note,
        })
        .size(11.0)
        .dim()
        .wrap()
        .width(Length::FILL);
        let mut buttons = vec![
            small("Revert", L::Revert),
            small("Remove lyrics", L::Remove),
            button(label("Use for this track").size(12.0))
                .look(ButtonLook::Accent)
                .padding(Padding::hv(3.0, 12.0))
                .on_press_if(unused && !l.tapping, Msg::Lyr(L::Use))
                .name("Use for this track"),
        ];
        let footer = if narrow {
            buttons.insert(0, space().width(Length::FILL));
            column(vec![note, row(buttons).spacing(10.0).align(Align::Center).width(Length::FILL)])
                .spacing(6.0)
                .width(Length::FILL)
        } else {
            buttons.insert(0, note);
            row(buttons).spacing(10.0).align(Align::Center).width(Length::FILL)
        };
        let write_row: Element<Msg> = if counted.0 > 0 {
            panel(write_row).edge(t.accent, 1.0).padding(Padding::hv(6.0, 10.0)).width(Length::FILL)
        } else {
            write_row
        };
        panel(
            column(vec![
                row(vec![
                    column(vec![
                        label(title).size(17.0).weight(700).elide().width(Length::FILL),
                        label(line.join(" · ")).size(11.0).dim().elide().width(Length::FILL),
                    ])
                    .spacing(2.0)
                    .width(Length::FILL),
                    views,
                ])
                .spacing(12.0)
                .align(Align::Center)
                .width(Length::FILL),
                player_card,
                panel(text_area(&l.doc).on_change(Msg::Lyr(L::Edited)).name("Lyrics editor"))
                    .edge(t.line, 1.0)
                    .radius(6.0)
                    .padding(Padding::all(4.0))
                    .width(Length::FILL)
                    .height(Length::FILL),
                footer,
                rule().color(t.line),
                write_row,
            ])
            .spacing(8.0)
            .width(Length::FILL)
            .height(Length::FILL),
        )
        .padding(Padding { top: 18.0, bottom: 14.0, left: 20.0, right: 20.0 })
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn lyrics_side(&self, t: &Theme) -> Element<Msg> {
        let l = &self.lyrics;
        let busy = l.busy.is_some();
        let mut items: Vec<Element<Msg>> = vec![
            button(label("Find lyrics for the album").size(14.0).weight(600))
                .look(ButtonLook::Accent)
                .padding(Padding::hv(9.0, 12.0))
                .width(Length::FILL)
                .on_press_if(!busy && self.read_only.is_none(), Msg::Lyr(L::FindAll))
                .name("Find lyrics for the album"),
        ];
        if let Some(words) = &l.busy {
            items.push(
                row(vec![
                    label(words.clone()).size(11.0).wrap().width(Length::FILL).name(format!("Busy: {words}")),
                    button(label("Stop").size(11.0))
                        .padding(Padding::hv(2.0, 8.0))
                        .on_press(Msg::Lyr(L::Stop))
                        .name("Stop"),
                ])
                .spacing(6.0)
                .align(Align::Center)
                .width(Length::FILL),
            );
        }
        items.push(
            label("From LRCLIB (lrclib.net, free, community-run) · used without asking only when the length agrees within 2 s")
                .size(10.0)
                .dim()
                .wrap()
                .width(Length::FILL),
        );
        items.push(rule().color(t.line));
        items.push(
            row(vec![
                label("Found for this track").size(11.0).dim().weight(600).width(Length::FILL),
                button(label("Search this track").size(12.0))
                    .padding(Padding::hv(3.0, 10.0))
                    .on_press_if(!busy && l.track.is_some(), Msg::Lyr(L::FindOne))
                    .name("Search this track"),
            ])
            .align(Align::Center)
            .width(Length::FILL),
        );
        let results = l.track.as_ref().and_then(|p| l.results.get(p));
        let note = match results {
            _ if !l.found_note.is_empty() => l.found_note.clone(),
            None => "Not asked yet.".into(),
            Some(r) if r.is_empty() => "LRCLIB has nothing for this track.".into(),
            Some(_) => String::new(),
        };
        if !note.is_empty() {
            items.push(label(note.clone()).size(11.0).wrap().width(Length::FILL).name(format!("Found: {note}")));
        }
        let mut cards: Vec<Element<Msg>> = Vec::new();
        for (i, f) in results.map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
            let r = &f.result;
            let kind = if r.synced.is_some() {
                "Synced"
            } else if r.instrumental {
                "Instrumental"
            } else {
                "Plain"
            };
            let title = format!("{kind} · {}", super::clock(r.duration));
            let tag = if f.automatic {
                "fits"
            } else if f.names && f.seconds.abs() <= 5 {
                "close"
            } else {
                "check"
            };
            let album = if r.album.is_empty() { "unknown".to_string() } else { r.album.clone() };
            let detail = format!("{}\n{} — {}\nalbum {album}", f.words(), r.artist, r.track);
            let tag_label = label(tag).size(11.0).weight(700);
            cards.push(
                panel(
                    column(vec![
                        row(vec![
                            label(title.clone()).size(12.0).weight(600).width(Length::FILL),
                            if f.automatic { tag_label.color(t.accent) } else { tag_label.dim() },
                        ])
                        .spacing(6.0)
                        .width(Length::FILL),
                        label(detail).size(11.0).dim().wrap().width(Length::FILL),
                        row(vec![
                            button(label("Preview").size(11.0))
                                .padding(Padding::hv(2.0, 8.0))
                                .on_press(Msg::Lyr(L::Preview(i)))
                                .name(format!("Preview: {title}, {tag}")),
                            button(label("Use this").size(11.0))
                                .look(if f.automatic { ButtonLook::Accent } else { ButtonLook::Normal })
                                .padding(Padding::hv(2.0, 8.0))
                                .on_press(Msg::Lyr(L::UseResult(i)))
                                .name(format!("Use this: {title}, {tag}")),
                        ])
                        .spacing(6.0),
                    ])
                    .spacing(4.0)
                    .width(Length::FILL),
                )
                .color(t.card)
                .edge(if f.automatic { t.accent } else { t.line }, 1.0)
                .radius(6.0)
                .padding(Padding::all(8.0))
                .width(Length::FILL),
            );
        }
        items.push(column(cards).spacing(6.0).width(Length::FILL));
        items.push(rule().color(t.line));
        items.push(label("Write lyrics to").size(11.0).dim().weight(600));
        // Each choice with a line under it saying what it means.
        let choice = |on: bool, words: &str, under: &str, name: &str, m: L| -> Element<Msg> {
            column(vec![
                checkbox(on, words).on_press(Msg::Lyr(m)).name(name.to_string()),
                row(vec![space().width(Length::Fixed(26.0)), label(under).size(10.5).dim().wrap().width(Length::FILL)])
                    .width(Length::FILL),
            ])
            .spacing(1.0)
            .width(Length::FILL)
        };
        items.push(choice(
            l.to.tag,
            "The file's lyrics tag",
            "LYRICS (FLAC) · USLT (MP3) · ©lyr (M4A)",
            "Write to the tag",
            L::ToTag(!l.to.tag),
        ));
        items.push(choice(
            l.to.lrc,
            "A synced .lrc beside the track",
            "only for lyrics with times",
            "Write a .lrc",
            L::ToLrc(!l.to.lrc),
        ));
        items.push(choice(
            l.to.times_in_tag,
            "Keep the time codes inside the tag",
            "Some players follow them; others show the [01:12.40] codes as text.",
            "Times in the tag",
            L::TimesInTag(!l.to.times_in_tag),
        ));
        panel(scroll(column(items).spacing(10.0).width(Length::FILL)).name("Lyrics found"))
            .padding(Padding { top: 18.0, bottom: 14.0, left: 18.0, right: 18.0 })
            .width(Length::Fixed(self.shown_side()))
            .height(Length::FILL)
    }
}

/// Changes and files in Pending.
fn pending_counts(p: &[vergence_marginal::change::Change]) -> (usize, usize) {
    let mut files: Vec<&Path> = p.iter().map(|c| c.path.as_path()).collect();
    files.sort();
    files.dedup();
    (p.len(), files.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_album_search_says_what_it_did() {
        let t = Tally { tracks: 0, ..Tally::default() };
        assert_eq!(find_all_note(&t, false), "Every track already has synced lyrics.");
        let t = Tally { tracks: 0, already: 2, ..Tally::default() };
        assert!(find_all_note(&t, false).contains("waiting in Pending"));
        let t = Tally { tracks: 10, asked: 10, queued: 7, ..Tally::default() };
        assert_eq!(
            find_all_note(&t, false),
            "7 of 10 tracks found and added to Pending; the rest are marked to look at."
        );
        let t = Tally {
            tracks: 10,
            asked: 5,
            queued: 2,
            failed: 3,
            error: Some("LRCLIB answered 503".into()),
            ..Tally::default()
        };
        let words = find_all_note(&t, true);
        assert!(words.contains("stopped answering (LRCLIB answered 503): 8 not asked"), "{words}");
    }
}
