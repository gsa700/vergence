//! The clean-ups (the Avalonia Marginal's Clean up menu and Pending.cs): what
//! a library ripped or bought over twenty years carries, each fixed for one
//! album or for every album, always by way of Pending. A survey of Dave's
//! lossy library (1,101 albums) found dates in two forms on one album (iTunes
//! Match's timestamps beside plain years, 71 albums), genres as old ID3v1
//! numbers (1,230 tracks), and best-ofs whose tracks keep each song's year.
//!
//! Music metadata is never junk: only store and player leftovers
//! ([`crate::read::is_junk`]), an MP3's ID3v1 and APE tags, and the buyer's
//! Apple ID and name in an iTunes Store purchase.

use crate::album::{Album, TrackFile, album_date, genre_name};
use crate::change::Change;
use crate::fields::{self, Field};
use crate::format::Format;
use crate::read::is_purchase_info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleanup {
    Junk,
    Dates,
    Genres,
    Purchase,
    Compilation,
}

impl Cleanup {
    pub const ALL: [Cleanup; 5] =
        [Cleanup::Junk, Cleanup::Dates, Cleanup::Genres, Cleanup::Purchase, Cleanup::Compilation];
    /// The ones offered for the whole library (a compilation is one album's call).
    pub const LIBRARY: [Cleanup; 4] = [Cleanup::Junk, Cleanup::Dates, Cleanup::Genres, Cleanup::Purchase];

    pub fn words(self) -> &'static str {
        match self {
            Cleanup::Junk => "Junk tags: ID3v1, APE, store leftovers",
            Cleanup::Dates => "Dates written in different forms",
            Cleanup::Genres => "Genres that are numbers (17 is Rock)",
            Cleanup::Purchase => "Purchase info: your Apple ID and name",
            Cleanup::Compilation => "Mark as a compilation",
        }
    }

    /// What "none found" calls it.
    pub fn plural(self) -> &'static str {
        match self {
            Cleanup::Junk => "junk tags",
            Cleanup::Dates => "dates written in different forms",
            Cleanup::Genres => "genres that are numbers",
            Cleanup::Purchase => "purchase info",
            Cleanup::Compilation => "albums to mark",
        }
    }

    /// The changes it would make to `album`.
    pub fn changes(self, album: &Album) -> Vec<Change> {
        match self {
            Cleanup::Junk => junk(album),
            Cleanup::Dates => dates(album),
            Cleanup::Genres => genres(album),
            Cleanup::Purchase => purchase(album),
            Cleanup::Compilation => compilation(album),
        }
    }
}

/// The tracks a change may be made to: read, and writable.
fn writable(album: &Album) -> impl Iterator<Item = &TrackFile> {
    album.tracks.iter().filter(|t| t.tags().is_some_and(|g| g.read_only.is_none()))
}

/// `field` set on each writable track to what `value` says (None: left).
fn set(album: &Album, field: Field, value: impl Fn(&TrackFile) -> Option<String>) -> Vec<Change> {
    writable(album)
        .filter_map(|t| {
            let to = value(t)?;
            let now = t.get(field);
            (now != Some(to.as_str())).then(|| Change::set_field(&t.path, field, now.map(str::to_string), Some(to)))
        })
        .collect()
}

/// Leftover tags (an MP3's), and the frames and atoms marked junk. A freeform
/// atom removed takes its whole box: one change per key in an M4A.
fn junk(album: &Album) -> Vec<Change> {
    let mut out = Vec::new();
    for t in writable(album) {
        let g = t.tags().expect("writable tracks are read");
        // An M4A with a tail after its boxes does not read for writing at all.
        if Format::of(&t.path) != Some(Format::M4a) {
            if g.has_id3v1 {
                out.push(Change::remove_tag(&t.path, "ID3v1"));
            }
            if g.has_ape {
                out.push(Change::remove_tag(&t.path, "APE"));
            }
        }
        let mut keys: Vec<&str> = Vec::new();
        for r in g.raw.iter().filter(|r| r.junk) {
            if Format::of(&t.path) == Some(Format::M4a) {
                if keys.contains(&r.key.as_str()) {
                    continue;
                }
                keys.push(&r.key);
            }
            out.push(Change::remove_frame(&t.path, &r.key, &r.value));
        }
    }
    out
}

/// Dates in two forms with one year, made one; nothing where years differ.
fn dates(album: &Album) -> Vec<Change> {
    let all: Vec<Option<&str>> = album.tracks.iter().filter(|t| t.read.is_ok()).map(|t| t.get(fields::DATE)).collect();
    let Some(date) = album_date(&all) else { return Vec::new() };
    set(album, fields::DATE, |t| t.get(fields::DATE).map(|_| date.clone()))
}

/// Old numeric genres given their names ("17" is Rock).
fn genres(album: &Album) -> Vec<Change> {
    set(album, fields::GENRE, |t| genre_name(t.get(fields::GENRE)))
}

/// The iTunes Store buyer's Apple ID and name; the rest of the purchase data stays.
fn purchase(album: &Album) -> Vec<Change> {
    let mut out = Vec::new();
    for t in writable(album) {
        let mut keys: Vec<&str> = Vec::new();
        for r in t.tags().map(|g| g.raw.as_slice()).unwrap_or_default() {
            if is_purchase_info(&r.key) && !keys.contains(&r.key.as_str()) {
                keys.push(&r.key);
                out.push(Change::remove_frame(&t.path, &r.key, &r.value));
            }
        }
    }
    out
}

/// Every track says it is part of a compilation (COMPILATION, TCMP, cpil):
/// its tracks' own years and genres stop counting as faults.
fn compilation(album: &Album) -> Vec<Change> {
    set(album, fields::COMPILATION, |_| Some("1".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::{Raw, Track};

    fn track(path: &str, set: &[(Field, &str)], raw: &[(&str, &str, bool)]) -> TrackFile {
        let mut t = Track::default();
        for (f, v) in set {
            t.set_for_test(*f, v);
        }
        t.raw = raw.iter().map(|(k, v, j)| Raw { key: k.to_string(), value: v.to_string(), junk: *j }).collect();
        TrackFile { path: path.into(), seconds: 0.0, kbps: 0, read: Ok(t), lrc: false }
    }

    #[test]
    fn each_cleanup_changes_only_what_it_names() {
        let mut a =
            track("/m/a/01.mp3", &[(fields::DATE, "2005"), (fields::GENRE, "17")], &[("PRIV", "AmazonID", true)]);
        if let Ok(g) = &mut a.read {
            g.has_id3v1 = true;
        }
        let b = track(
            "/m/a/02.m4a",
            &[(fields::DATE, "2005-08-23T07:00:00Z"), (fields::GENRE, "Rock")],
            &[("apID", "me@example.com", false), ("apID", "me@example.com", false), ("ownr", "Me", false)],
        );
        let album = Album::new("/m/a".into(), vec![a, b], None, None);
        let junk = Cleanup::Junk.changes(&album);
        assert_eq!(junk.len(), 2, "{junk:?}");
        assert_eq!(junk[0].key, "ID3v1");
        assert_eq!(junk[1].key, "PRIV");
        let dates = Cleanup::Dates.changes(&album);
        assert_eq!(dates.len(), 1);
        assert_eq!(dates[0].to.as_deref(), Some("2005"));
        let genres = Cleanup::Genres.changes(&album);
        assert_eq!((genres.len(), genres[0].to.as_deref()), (1, Some("Rock")));
        let purchase = Cleanup::Purchase.changes(&album);
        assert_eq!(purchase.len(), 2, "one change per key");
        assert_eq!(Cleanup::Compilation.changes(&album).len(), 2);
    }

    #[test]
    fn years_that_differ_are_left_and_read_only_files_skipped() {
        let a = track("/m/a/01.flac", &[(fields::DATE, "1990")], &[]);
        let b = track("/m/a/02.flac", &[(fields::DATE, "1991-02-02")], &[]);
        assert!(Cleanup::Dates.changes(&Album::new("/m/a".into(), vec![a, b], None, None)).is_empty());
        let mut c = track("/m/a/03.mp3", &[(fields::GENRE, "(13)")], &[]);
        if let Ok(g) = &mut c.read {
            g.read_only = Some("ID3v2.2".into());
        }
        assert!(Cleanup::Genres.changes(&Album::new("/m/a".into(), vec![c], None, None)).is_empty());
    }
}
