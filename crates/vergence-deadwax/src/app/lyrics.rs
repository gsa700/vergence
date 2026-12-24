//! Lyrics for the albums a rip has filed, from LRCLIB, in the background.
//!
//! A track is asked about by its own tags and its exact length, and only a
//! match on artist, title and length is used: the rule is Marginal's, and so
//! is the client. Synced lyrics go in a `.lrc` beside the track, with their
//! words in the LYRICS tag. Plain ones go in the tag alone. Nothing already
//! there is written over, and the rip's log is not touched.
//!
//! LRCLIB not answering is not "no lyrics". Such a track waits in a small
//! file and is asked about again later, after a restart too. The file holds
//! paths, not titles: a track is read again when its turn comes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use vergence_deadwax::flac;
use vergence_deadwax::library::Tag;
use vergence_deadwax::session;
use vergence_marginal::lrc;
use vergence_marginal::online::LyricsFit;

/// LRCLIB refused after two tracks asked back to back. Nobody is waiting.
#[cfg(not(test))]
const PACE: Duration = Duration::from_secs(2);
/// How long the background thread sleeps when nothing wakes it.
#[cfg(not(test))]
const LOOK_AGAIN: Duration = Duration::from_secs(15 * 60);
/// Tracks in a row it may leave unanswered before the rest wait too.
const DOWN_AFTER: u32 = 3;
/// Seconds until a track is asked about again, by how often it went
/// unanswered. After the last it is given up.
const WAITS: [u64; 6] = [600, 3_600, 21_600, 86_400, 86_400, 86_400];

/// Held while the waiting list is read and written back.
static LIST: Mutex<()> = Mutex::new(());
/// Set when there is something new to ask about.
static NEWS: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// What a track is asked about by.
#[derive(Debug, Clone, PartialEq)]
struct Track {
    artist: String,
    title: String,
    album: String,
    seconds: f64,
    has_lyrics: bool,
}

/// One line of the waiting list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    path: PathBuf,
    /// How many times it went unanswered.
    tries: usize,
    /// Not before this second since 1970.
    after: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Written(&'static str),
    /// An answer, and not one to ask again.
    Nothing(String),
    Unanswered(String),
}

/// Adds an album's tracks to the list, and says how many.
pub(crate) fn add_album(list: &Path, album: &Path) -> usize {
    let mut tracks: Vec<PathBuf> = std::fs::read_dir(album)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    tracks.retain(|path| path.extension().is_some_and(|ext| ext == "flac") && read_track(path).is_some());
    tracks.sort();
    let _held = LIST.lock().unwrap_or_else(|err| err.into_inner());
    let mut waiting = load(list);
    for path in &tracks {
        if waiting.iter().all(|one| one.path != *path) {
            waiting.push(Waiting { path: path.clone(), tries: 0, after: 0 });
        }
    }
    save(list, &waiting);
    tracks.len()
}

/// Wakes the background thread.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn wake() {
    *NEWS.0.lock().unwrap_or_else(|err| err.into_inner()) = true;
    NEWS.1.notify_one();
}

/// Where the list is kept.
#[cfg(not(test))]
pub(crate) fn list_path() -> Option<PathBuf> {
    Some(vergence_widgets::session::state_dir()?.join("deadwax-lyrics"))
}

/// Starts the thread that asks, for as long as the program runs. It looks
/// when an album is added, and now and then for the tracks that wait. Ending
/// the program in the middle loses nothing: a file is replaced whole or not.
#[cfg(not(test))]
pub(crate) fn start() {
    let _ = std::thread::Builder::new().name("deadwax-lyrics".into()).spawn(|| {
        loop {
            let filing = super::settings::filing_from(&vergence_widgets::desktop_text());
            if filing.lyrics
                && let Some(list) = list_path()
                && list.exists()
                && let Some(web) = vergence_marginal::online::Web::named(super::run::AGENT)
            {
                let ask = |t: &Track| web.lyrics_for(&t.artist, &t.title, &t.album, t.seconds);
                run_due(&list, &ask, filing.plain_lyrics, now(), PACE, &|line| eprintln!("vergence-deadwax: {line}"));
            }
            let news = NEWS.0.lock().unwrap_or_else(|err| err.into_inner());
            let (mut news, _) =
                NEWS.1.wait_timeout_while(news, LOOK_AGAIN, |news| !*news).unwrap_or_else(|err| err.into_inner());
            *news = false;
        }
    });
}

#[cfg(not(test))]
fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|time| time.as_secs()).unwrap_or(0)
}

/// Asks about every track that is due, one at a time. Returns how many got lyrics.
fn run_due(
    list: &Path,
    ask: &dyn Fn(&Track) -> Result<Vec<LyricsFit>, String>,
    plain_too: bool,
    now: u64,
    pace: Duration,
    say: &dyn Fn(&str),
) -> usize {
    let due: Vec<Waiting> = {
        let _held = LIST.lock().unwrap_or_else(|err| err.into_inner());
        load(list).into_iter().filter(|one| one.after <= now).collect()
    };
    let (mut written, mut in_a_row) = (0, 0);
    for (index, one) in due.into_iter().enumerate() {
        if index > 0 {
            std::thread::sleep(pace);
        }
        let answer = one_track(&one.path, ask, plain_too);
        let name = one.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut again = None;
        match &answer {
            Answer::Written(how) => {
                written += 1;
                in_a_row = 0;
                say(&format!("lyrics: {name}: {how}"));
            }
            Answer::Nothing(why) => {
                in_a_row = 0;
                say(&format!("lyrics: {name}: {why}"));
            }
            Answer::Unanswered(why) => {
                in_a_row += 1;
                again = WAITS.get(one.tries).map(|wait| Waiting {
                    path: one.path.clone(),
                    tries: one.tries + 1,
                    after: now + wait,
                });
                let next = if again.is_some() { "asked again later" } else { "given up" };
                say(&format!("lyrics: {name}: {why}; {next}"));
            }
        }
        {
            let _held = LIST.lock().unwrap_or_else(|err| err.into_inner());
            let mut waiting = load(list);
            waiting.retain(|had| had.path != one.path);
            waiting.extend(again);
            save(list, &waiting);
        }
        if in_a_row >= DOWN_AFTER {
            say("lyrics: LRCLIB is not answering; the rest wait");
            break;
        }
    }
    written
}

fn one_track(path: &Path, ask: &dyn Fn(&Track) -> Result<Vec<LyricsFit>, String>, plain_too: bool) -> Answer {
    let Some(track) = read_track(path) else { return Answer::Nothing("the file is gone, or has no title".into()) };
    if track.has_lyrics {
        return Answer::Nothing("it has lyrics already".into());
    }
    let best = match ask(&track) {
        Ok(ranked) => ranked.into_iter().next(),
        Err(why) => return Answer::Unanswered(why),
    };
    let Some(best) = best else { return Answer::Nothing("LRCLIB has none".into()) };
    if !best.automatic {
        return Answer::Nothing(format!("only a near miss ({}); Marginal can show it", best.words()));
    }
    if best.result.instrumental {
        return Answer::Nothing("an instrumental".into());
    }
    let (words, synced) = match (&best.result.synced, &best.result.plain) {
        (Some(synced), _) => (lrc::plain(synced), Some(synced)),
        (None, Some(plain)) if plain_too => (lrc::tidy(plain), None),
        _ => return Answer::Nothing("only lyrics without times, which are not wanted".into()),
    };
    // The .lrc goes in last: its being there is what says the track is done.
    let kept = session::add_tags(path, vec![Tag::new("LYRICS", words)])
        .map_err(|err| err.to_string())
        .and_then(|()| synced.map_or(Ok(()), |synced| write_lrc(path, synced).map_err(|err| err.to_string())));
    match kept {
        Ok(()) if synced.is_some() => Answer::Written("synced lyrics, beside it and in its tags"),
        Ok(()) => Answer::Written("lyrics without times, in its tags"),
        Err(why) => Answer::Nothing(format!("the lyrics could not be saved ({why})")),
    }
}

fn write_lrc(track: &Path, synced: &str) -> std::io::Result<()> {
    let place = track.with_extension("lrc");
    let part = track.with_extension("lrc.part");
    std::fs::write(&part, lrc::tidy(synced) + "\n")?;
    // One may have been put there since the track was read.
    let moved = if place.exists() { Ok(()) } else { std::fs::rename(&part, &place) };
    let _ = std::fs::remove_file(&part);
    moved
}

/// None for a file that is gone, is not a FLAC, or has nothing to ask by.
fn read_track(path: &Path) -> Option<Track> {
    let mut file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut head = [0u8; 42];
    file.read_exact(&mut head).ok()?;
    let seconds = seconds(&head)?;
    let tags = flac::read_tags_from(&mut head.as_slice().chain(file)).ok()?;
    let tag = |key: &str| {
        tags.iter().find(|tag| tag.key == key).map(|tag| tag.value.trim().to_string()).filter(|value| !value.is_empty())
    };
    Some(Track {
        artist: tag("ARTIST").or_else(|| tag("ALBUMARTIST"))?,
        title: tag("TITLE")?,
        album: tag("ALBUM").unwrap_or_default(),
        seconds,
        has_lyrics: tag("LYRICS").is_some() || path.with_extension("lrc").exists(),
    })
}

/// The length from STREAMINFO, which is the first block: the rate is 20 bits
/// from its byte 10, and the sample count 36 bits from the middle of byte 13.
fn seconds(head: &[u8; 42]) -> Option<f64> {
    if !head.starts_with(b"fLaC") {
        return None;
    }
    let info = &head[8..];
    let rate = (u32::from(info[10]) << 12) | (u32::from(info[11]) << 4) | (u32::from(info[12]) >> 4);
    let samples = info[14..18].iter().fold(u64::from(info[13] & 0x0F), |sum, byte| (sum << 8) | u64::from(*byte));
    (rate > 0).then(|| samples as f64 / f64::from(rate))
}

/// One line each: the tries, the time, the path. A list that cannot be read
/// is lyrics not asked for, and never stops a rip.
fn load(list: &Path) -> Vec<Waiting> {
    let text = std::fs::read_to_string(list).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let tries = parts.next()?.parse().ok()?;
            let after = parts.next()?.parse().ok()?;
            Some(Waiting { path: PathBuf::from(parts.next().filter(|path| !path.is_empty())?), tries, after })
        })
        .collect()
}

fn save(list: &Path, waiting: &[Waiting]) {
    if waiting.is_empty() {
        let _ = std::fs::remove_file(list);
        return;
    }
    let mut text = String::new();
    for one in waiting {
        // A path that is not text, or that would break the line, is left out.
        if let Some(path) = one.path.to_str().filter(|path| !path.contains(['\n', '\r'])) {
            text.push_str(&format!("{}\t{}\t{path}\n", one.tries, one.after));
        }
    }
    let part = list.with_extension("part");
    let saved = list
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&part, text))
        .and_then(|()| std::fs::rename(&part, list));
    if let Err(err) = saved {
        eprintln!("vergence-deadwax: the lyrics list could not be saved ({err})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use vergence_marginal::online::{LrcResult, rank};

    struct Dir(PathBuf);

    impl Dir {
        fn new(label: &str) -> Dir {
            let path = std::env::temp_dir().join(format!("deadwax-lyrics-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(path.join("album")).unwrap();
            Dir(path)
        }

        fn track(&self, name: &str, title: &str, extra: &[(&str, &str)]) -> PathBuf {
            let mut tags =
                vec![Tag::new("ARTIST", "Harbor"), Tag::new("TITLE", title), Tag::new("ALBUM", "North Wind")];
            tags.extend(extra.iter().map(|(key, value)| Tag::new(*key, *value)));
            let audio = vec![0u8; 44_100 * 4 * 2];
            let path = self.0.join("album").join(name);
            std::fs::write(&path, flac::write_tags(&flac::encode(&audio, "test").unwrap(), &tags).unwrap()).unwrap();
            path
        }

        fn list(&self) -> PathBuf {
            self.0.join("state/list")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn found(title: &str, duration: f64, synced: Option<&str>, plain: Option<&str>) -> LrcResult {
        LrcResult {
            id: 1,
            track: title.into(),
            artist: "Harbor".into(),
            album: String::new(),
            duration,
            instrumental: false,
            plain: plain.map(str::to_string),
            synced: synced.map(str::to_string),
        }
    }

    fn lyrics_tag(path: &Path) -> Option<String> {
        let tags = flac::read_tags(&std::fs::read(path).unwrap()).unwrap();
        tags.into_iter().find(|tag| tag.key == "LYRICS").map(|tag| tag.value)
    }

    #[test]
    fn synced_plain_near_and_present_lyrics_each_end_their_own_way() {
        let dir = Dir::new("kinds");
        let synced = dir.track("1.flac", "One", &[]);
        let plain = dir.track("2.flac", "Two", &[]);
        let near = dir.track("3.flac", "Three", &[]);
        let had = dir.track("4.flac", "Four", &[("LYRICS", "mine")]);
        std::fs::write(dir.0.join("album/cover.jpg"), b"x").unwrap();
        assert_eq!(add_album(&dir.list(), &dir.0.join("album")), 4);
        assert_eq!(add_album(&dir.list(), &dir.0.join("album")), 4);
        assert_eq!(load(&dir.list()).len(), 4, "a track waits once");

        let before = flac::decode_pcm(&std::fs::read(&synced).unwrap()).unwrap().0;
        let asked = Cell::new(0);
        let ask = |t: &Track| {
            asked.set(asked.get() + 1);
            assert_eq!(t.seconds, 2.0);
            let answer = match t.title.as_str() {
                "One" => found("One", 2.0, Some("[00:00.50]Hello\n[00:01.00]again"), None),
                "Two" => found("Two", 3.0, None, Some("Only words")),
                _ => found("Three", 60.0, Some("[00:01.00]live"), None),
            };
            Ok(rank(vec![answer], &t.artist, &t.title, t.seconds))
        };
        let said = RefCell::new(Vec::new());
        let say = |line: &str| said.borrow_mut().push(line.to_string());
        assert_eq!(run_due(&dir.list(), &ask, true, 100, Duration::ZERO, &say), 2);
        assert_eq!(asked.get(), 3, "a track with lyrics is not asked about");
        assert_eq!(lyrics_tag(&synced).as_deref(), Some("Hello\nagain"));
        assert!(std::fs::read_to_string(synced.with_extension("lrc")).unwrap().contains("[00:00.50]"));
        assert_eq!(flac::decode_pcm(&std::fs::read(&synced).unwrap()).unwrap().0, before);
        assert_eq!(lyrics_tag(&plain).as_deref(), Some("Only words"));
        assert!(!plain.with_extension("lrc").exists());
        assert_eq!(lyrics_tag(&near), None);
        assert_eq!(lyrics_tag(&had).as_deref(), Some("mine"));
        assert!(said.borrow().iter().any(|line| line.contains("near miss")));
        assert!(!dir.list().exists(), "nothing is left to ask");
        assert_eq!(std::fs::read_dir(dir.0.join("album")).unwrap().count(), 6);
    }

    #[test]
    fn no_answer_waits_longer_each_time_and_three_in_a_row_end_the_run() {
        let dir = Dir::new("down");
        for n in 1..=5 {
            dir.track(&format!("{n}.flac"), "Song", &[]);
        }
        add_album(&dir.list(), &dir.0.join("album"));
        let asked = Cell::new(0);
        let ask = |_: &Track| {
            asked.set(asked.get() + 1);
            Err("LRCLIB is not answering".to_string())
        };
        run_due(&dir.list(), &ask, true, 1_000, Duration::ZERO, &|_| {});
        assert_eq!(asked.get(), 3);
        let waiting = load(&dir.list());
        assert_eq!(waiting.len(), 5);
        assert_eq!(waiting.iter().filter(|one| one.after == 1_600 && one.tries == 1).count(), 3);

        save(&dir.list(), &[Waiting { path: dir.0.join("album/1.flac"), tries: WAITS.len(), after: 0 }]);
        run_due(&dir.list(), &ask, true, 1_000, Duration::ZERO, &|_| {});
        assert!(!dir.list().exists(), "given up after the last wait");
    }

    #[test]
    fn plain_lyrics_that_are_not_wanted_are_left_and_a_bad_list_is_empty() {
        let dir = Dir::new("plain");
        let track = dir.track("1.flac", "Two", &[]);
        let ask = |t: &Track| Ok(rank(vec![found("Two", 2.0, None, Some("words"))], &t.artist, &t.title, t.seconds));
        assert!(matches!(one_track(&track, &ask, false), Answer::Nothing(_)));
        assert_eq!(lyrics_tag(&track), None);
        assert!(matches!(one_track(&dir.0.join("gone.flac"), &ask, true), Answer::Nothing(_)));
        std::fs::create_dir_all(dir.0.join("state")).unwrap();
        std::fs::write(dir.list(), "nonsense\n1\tx\t/a\n2\t5\t\n0\t7\t/a\tb.flac\n").unwrap();
        assert_eq!(load(&dir.list()), [Waiting { path: "/a\tb.flac".into(), tries: 0, after: 7 }]);
    }
}
