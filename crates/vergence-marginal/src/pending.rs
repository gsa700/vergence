//! The Pending list: edits made in the window, not yet written (spec §2:
//! nothing is written until Write). An edit becomes one [`Change`] per
//! file; editing the same field of the same file again replaces its change,
//! and setting it back to what the file holds takes the change away.

use crate::album::TrackFile;
use crate::change::{Change, Kind, Op};
use crate::fields::Field;

/// Sets `field` to `to` (None: removes it) on each of `tracks` that can be
/// written. Returns how many files will change.
pub fn edit_field(pending: &mut Vec<Change>, tracks: &[&TrackFile], field: Field, to: Option<String>) -> usize {
    let to = to.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let mut changed = 0;
    for t in tracks {
        let Some(tags) = t.tags() else { continue };
        if tags.read_only.is_some() {
            continue;
        }
        pending.retain(|c| !(c.path == t.path && c.op == Op::SetField && c.field == Some(field)));
        let from = t.get(field).map(str::to_string);
        if from != to {
            pending.push(Change::set_field(&t.path, field, from, to.clone()));
            changed += 1;
        }
    }
    changed
}

/// What a pending change will make `field` of the file at `path`: Some(new
/// value, None for removed), or None when nothing is pending for it.
pub fn pending_value<'a>(pending: &'a [Change], path: &std::path::Path, field: Field) -> Option<Option<&'a str>> {
    pending.iter().find(|c| c.path == path && c.op == Op::SetField && c.field == Some(field)).map(|c| c.to.as_deref())
}

/// A picture in words for Pending and the art picker: "1200×1200 JPEG ·
/// 312 KB".
pub fn describe_picture(b: &[u8]) -> String {
    let kind = if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "JPEG"
    } else if b.starts_with(b"\x89PNG") {
        "PNG"
    } else {
        "picture"
    };
    let size = crate::change::image_size(b).map(|(w, h, _)| format!("{w}×{h} ")).unwrap_or_default();
    let kb = b.len().div_ceil(1024);
    let amount = if kb >= 1024 { format!("{:.1} MB", kb as f64 / 1024.0) } else { format!("{kb} KB") };
    format!("{size}{kind} · {amount}")
}

/// What an ID3v1 removal says when it only goes along with a file's other
/// changes: told apart from one asked for (Clean up), which stays.
pub const ID3V1_ALONG: &str = "present · goes with this file's other changes";

/// Marginal writes no ID3v1 (nothing has read it since ID3v2 came out in
/// 1998): an MP3 with one that is changed loses it, said in Pending as its
/// own line. Run over Pending after every change to it, so the line comes
/// and goes with the file's other changes. `has_v1` says which files are
/// MP3s with an ID3v1 tag.
pub fn drop_id3v1(list: &mut Vec<Change>, has_v1: impl Fn(&std::path::Path) -> bool) {
    let is_v1 = |c: &Change| c.op == Op::RemoveTag && c.key == "ID3v1";
    let touched: Vec<std::path::PathBuf> = {
        let mut t: Vec<_> = list
            .iter()
            .filter(|c| !is_v1(c) && c.op != Op::WriteFile && has_v1(&c.path))
            .map(|c| c.path.clone())
            .collect();
        t.sort();
        t.dedup();
        t
    };
    list.retain(|c| !(is_v1(c) && c.from.as_deref() == Some(ID3V1_ALONG) && touched.binary_search(&c.path).is_err()));
    for path in touched {
        if !list.iter().any(|c| is_v1(c) && c.path == path) {
            let mut c = Change::remove_tag(&path, "ID3v1");
            c.from = Some(ID3V1_ALONG.into());
            list.push(c);
        }
    }
}

/// Changes shown together: one field set to one value across files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub what: String,
    pub to: Option<String>,
    /// The values the files hold now, most common first.
    pub from: Vec<String>,
    /// Indices into the pending list.
    pub changes: Vec<usize>,
}

impl Group {
    /// "+ add", "~ change", "− remove": in words as well as the mark.
    pub fn mark(&self) -> &'static str {
        match self.kind {
            Kind::Add => "+ add",
            Kind::Change => "~ change",
            Kind::Remove => "− remove",
        }
    }
}

/// The pending list grouped for showing, in the order first made.
pub fn groups(pending: &[Change]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for (i, c) in pending.iter().enumerate() {
        let what = match c.op {
            Op::EmbedFront => "Front cover in the files".to_string(),
            Op::RemoveTag => format!("{} tag", c.key),
            Op::WriteFile if c.key.to_ascii_lowercase().ends_with(".lrc") => "Synced lyrics (.lrc)".to_string(),
            _ => c.field.map_or_else(|| c.key.clone(), |f| f.name.to_string()),
        };
        let kind = c.kind();
        // Lyrics are shown by their kind and length, not their words.
        let (to, from) = if c.field == Some(crate::fields::LYRICS) {
            (crate::lrc::summary(c.to.as_deref()), crate::lrc::summary(c.from.as_deref()))
        } else {
            (c.to.clone(), c.from.clone())
        };
        match out.iter_mut().find(|g| g.what == what && g.to == to && g.kind == kind) {
            Some(g) => {
                g.changes.push(i);
                if let Some(f) = &from
                    && !g.from.contains(f)
                {
                    g.from.push(f.clone());
                }
            }
            None => out.push(Group { kind, what, to, from: from.into_iter().collect(), changes: vec![i] }),
        }
    }
    out
}

/// Takes the changes of one group away.
pub fn discard(pending: &mut Vec<Change>, group: &Group) {
    let mut i = 0;
    pending.retain(|_| {
        let keep = !group.changes.contains(&i);
        i += 1;
        keep
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::{ALBUM_ARTIST, GENRE};
    use crate::read::Track;

    fn track(path: &str, artist: Option<&str>) -> TrackFile {
        let mut t = Track::default();
        if let Some(a) = artist {
            t.set_for_test(ALBUM_ARTIST, a);
        }
        TrackFile { path: path.into(), seconds: 0.0, kbps: 0, read: Ok(t), lrc: false }
    }

    #[test]
    fn an_edit_is_one_change_per_file_that_differs() {
        let a = track("/m/a/01.flac", Some("Ratt"));
        let b = track("/m/a/02.flac", None);
        let mut p = Vec::new();
        assert_eq!(edit_field(&mut p, &[&a, &b], ALBUM_ARTIST, Some("Ratt ".into())), 1);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].kind(), Kind::Add);
        assert_eq!(pending_value(&p, &b.path, ALBUM_ARTIST), Some(Some("Ratt")));
        assert_eq!(pending_value(&p, &a.path, ALBUM_ARTIST), None);
        // Edited again: replaced, not added.
        edit_field(&mut p, &[&a, &b], ALBUM_ARTIST, Some("RATT".into()));
        assert_eq!(p.len(), 2);
        let g = groups(&p);
        assert_eq!(g.len(), 2, "a change and an add are shown apart");
        // Back to what the files hold: nothing pending.
        edit_field(&mut p, &[&a], ALBUM_ARTIST, Some("Ratt".into()));
        edit_field(&mut p, &[&b], ALBUM_ARTIST, None);
        assert!(p.is_empty());
    }

    #[test]
    fn a_group_is_discarded_whole() {
        let a = track("/m/a/01.flac", Some("X"));
        let b = track("/m/a/02.flac", Some("Y"));
        let mut p = Vec::new();
        edit_field(&mut p, &[&a, &b], ALBUM_ARTIST, Some("Z".into()));
        edit_field(&mut p, &[&a], GENRE, Some("Rock".into()));
        let g = groups(&p);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].from, vec!["X".to_string(), "Y".to_string()]);
        assert_eq!(g[0].mark(), "~ change");
        discard(&mut p, &g[0]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].field, Some(GENRE));
    }

    #[test]
    fn an_id3v1_tag_goes_with_a_changed_mp3() {
        let has = |p: &std::path::Path| p.extension().is_some_and(|e| e == "mp3");
        let a = track("/m/a/01.mp3", Some("X"));
        let b = track("/m/a/02.flac", Some("X"));
        let mut p = Vec::new();
        edit_field(&mut p, &[&a, &b], ALBUM_ARTIST, Some("Y".into()));
        drop_id3v1(&mut p, has);
        assert_eq!(p.len(), 3, "{p:?}");
        assert_eq!(p[2].key, "ID3v1");
        assert_eq!(groups(&p)[1].from, vec![ID3V1_ALONG.to_string()]);
        drop_id3v1(&mut p, has);
        assert_eq!(p.len(), 3, "added once");
        // The file's change taken back: its ID3v1 line goes too.
        edit_field(&mut p, &[&a], ALBUM_ARTIST, Some("X".into()));
        drop_id3v1(&mut p, has);
        assert_eq!(p.len(), 1);
        // One asked for (Clean up) stays on its own.
        p.push(Change::remove_tag("/m/a/01.mp3", "ID3v1"));
        drop_id3v1(&mut p, has);
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn a_read_only_file_gets_no_change() {
        let mut t = track("/m/a/01.mp3", None);
        if let Ok(g) = &mut t.read {
            g.read_only = Some("ID3v2.2".into());
        }
        let mut p = Vec::new();
        assert_eq!(edit_field(&mut p, &[&t], ALBUM_ARTIST, Some("A".into())), 0);
        assert!(p.is_empty());
    }
}
