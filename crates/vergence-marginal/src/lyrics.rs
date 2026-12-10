//! One track's lyrics as Pending changes (spec §3.2; the Avalonia Marginal's
//! Pending.SetLyrics): the file's lyrics tag, and for synced lyrics a .lrc
//! beside the track, each where asked. Nothing here touches the disk: the
//! .lrc's text comes in from [`crate::library::lrc_text`].

use std::path::{Path, PathBuf};

use crate::album::TrackFile;
use crate::change::{Change, Op};
use crate::fields::LYRICS;
use crate::lrc;
use crate::read::Lyrics;

/// Where each kind of lyrics goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Where {
    /// The file's lyrics tag (LYRICS, USLT, ©lyr).
    pub tag: bool,
    /// A .lrc beside the track, for synced lyrics.
    pub lrc: bool,
    /// The tag keeps the times too (some players then show them as text).
    pub times_in_tag: bool,
}

impl Default for Where {
    fn default() -> Where {
        Where { tag: true, lrc: true, times_in_tag: false }
    }
}

/// The .lrc beside a track: its name with the extension changed.
pub fn lrc_path(track: &Path) -> PathBuf {
    track.with_extension("lrc")
}

/// The track's lyrics as they are: the .lrc beside it when there is one
/// (where times are kept), else the tag.
pub fn current(track: &TrackFile, lrc_text: Option<&str>) -> String {
    match lrc_text.filter(|t| !t.trim().is_empty()) {
        Some(t) => lrc::tidy(t),
        None => lrc::tidy(track.get(LYRICS).unwrap_or("")),
    }
}

/// The changes that give `track` the lyrics `text`. Empty text removes the
/// lyrics from the tag; a .lrc already there is then left alone (it may be
/// another program's). `lrc_now` is the .lrc's text as it is, if any.
pub fn set(track: &TrackFile, lrc_now: Option<&str>, text: &str, to: Where) -> Vec<Change> {
    let mut out = Vec::new();
    let Some(tags) = track.tags() else { return out };
    let synced = lrc::kind_of(text) == Lyrics::Synced;
    if to.tag && tags.read_only.is_none() {
        let value = lrc::tidy(&if synced && !to.times_in_tag { lrc::plain(text) } else { text.to_string() });
        let now = track.get(LYRICS);
        if lrc::tidy(now.unwrap_or("")) != value {
            let to = (!value.is_empty()).then_some(value);
            out.push(Change::set_field(&track.path, LYRICS, now.map(str::to_string), to));
        }
    }
    if to.lrc && synced {
        let body = lrc::tidy(text) + "\n";
        if lrc_now.map(lrc::tidy) != Some(lrc::tidy(&body)) {
            let from = lrc::summary(lrc_now);
            let words = lrc::summary(Some(&body)).unwrap_or_default();
            out.push(Change::write_file(lrc_path(&track.path), body.into_bytes(), from, words));
        }
    }
    out
}

/// Whether lyrics for `track` already wait in Pending.
pub fn pending_for(pending: &[Change], track: &Path) -> bool {
    let lrc = lrc_path(track);
    pending.iter().any(|c| (c.path == track && c.field == Some(LYRICS)) || (c.path == lrc && c.op == Op::WriteFile))
}

/// The lyrics `track` will have once Pending is written, if Pending changes
/// them: the .lrc's when one waits, else the tag's ("" when removed).
pub fn pending_text(pending: &[Change], track: &Path) -> Option<String> {
    let lrc = lrc_path(track);
    if let Some(c) = pending.iter().find(|c| c.path == lrc && c.op == Op::WriteFile) {
        return c.data.as_deref().map(|d| lrc::tidy(&String::from_utf8_lossy(d)));
    }
    pending.iter().find(|c| c.path == track && c.field == Some(LYRICS)).map(|c| c.to.clone().unwrap_or_default())
}

/// Puts `changes` in Pending in place of any for the same file, step and key
/// (a track's lyrics used again replace the first ones), and takes away the
/// lyrics changes for `track` that the new ones no longer make.
pub fn replace(pending: &mut Vec<Change>, track: &Path, changes: Vec<Change>) {
    let lrc = lrc_path(track);
    pending.retain(|p| !((p.path == track && p.field == Some(LYRICS)) || (p.path == lrc && p.op == Op::WriteFile)));
    pending.extend(changes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::Kind;
    use crate::read::Track;

    fn track(lyrics: Option<&str>) -> TrackFile {
        let mut t = Track::default();
        if let Some(l) = lyrics {
            t.set_for_test(LYRICS, l);
        }
        TrackFile { path: "/m/a/01 Song.flac".into(), seconds: 200.0, kbps: 0, read: Ok(t), lrc: false }
    }

    const SYNCED: &str = "[00:01.00] one\n[00:02.00] two";

    #[test]
    fn synced_lyrics_go_to_the_tag_as_words_and_to_a_lrc_with_times() {
        let c = set(&track(None), None, SYNCED, Where::default());
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].key, "LYRICS");
        assert_eq!(c[0].to.as_deref(), Some("one\ntwo"));
        assert_eq!(c[0].kind(), Kind::Add);
        assert_eq!(c[1].path, PathBuf::from("/m/a/01 Song.lrc"));
        assert_eq!(c[1].data.as_deref(), Some(format!("{SYNCED}\n").as_bytes()));
        assert_eq!(c[1].to.as_deref(), Some("synced · 2 lines"));
        let times = Where { times_in_tag: true, ..Where::default() };
        assert_eq!(set(&track(None), None, SYNCED, times)[0].to.as_deref(), Some(SYNCED));
    }

    #[test]
    fn plain_lyrics_make_no_lrc_and_nothing_unchanged_is_pending() {
        let c = set(&track(None), None, "words\n", Where::default());
        assert_eq!(c.len(), 1);
        assert!(set(&track(Some("words")), None, "words  \r\n", Where::default()).is_empty());
        let c = set(&track(Some("one\ntwo")), Some(SYNCED), SYNCED, Where::default());
        assert!(c.is_empty(), "the tag and the .lrc already hold it");
    }

    #[test]
    fn empty_text_removes_the_tag_and_leaves_a_lrc() {
        let c = set(&track(Some("words")), Some(SYNCED), "", Where::default());
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind(), Kind::Remove);
    }

    #[test]
    fn used_again_replaces_and_reads_back() {
        let t = track(None);
        let mut p = Vec::new();
        replace(&mut p, &t.path, set(&t, None, SYNCED, Where::default()));
        assert!(pending_for(&p, &t.path));
        assert_eq!(pending_text(&p, &t.path).as_deref(), Some(SYNCED));
        replace(&mut p, &t.path, set(&t, None, "plain now", Where::default()));
        assert_eq!(p.len(), 1, "the .lrc of the first is gone");
        assert_eq!(pending_text(&p, &t.path).as_deref(), Some("plain now"));
        assert_eq!(current(&t, Some(" [00:01.00] x \n")), "[00:01.00] x");
    }
}
