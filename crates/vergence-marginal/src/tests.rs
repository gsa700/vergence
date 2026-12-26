//! The engine from end to end, on FLAC files made here: parsed and put back
//! exactly, each kind of change made and checked, a tampered copy caught, and
//! Write then Undo on disk in a folder of its own. Real albums are tried on
//! scratch copies only (`MARGINAL_SCRATCH`, see `scratch_copies_write_and_undo`).

use std::fs;
use std::path::{Path, PathBuf};

use crate::change::{Change, apply};
use crate::fields::{self, ALBUM, ALBUM_ARTIST, DISC, GENRE, LYRICS, TITLE, TRACK};
use crate::flac::{self, Block, Comments, Entry, Flac, Picture};
use crate::verify::verify;
use crate::write::{self, latest, undo};

fn jpeg(seed: u8, len: usize) -> Vec<u8> {
    // SOI, a SOF0 of 600 x 500 with three components, then filler.
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 8, 0x01, 0xF4, 0x02, 0x58, 3];
    b.extend((0..len).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)));
    b
}

/// A FLAC file: STREAMINFO, a SEEKTABLE, the comments, a back cover and a
/// front cover, padding, then "audio" (any bytes: frames are not parsed).
fn sample(comments: &[(&str, &str)]) -> Vec<u8> {
    let mut streaminfo = vec![0u8; 34];
    streaminfo[18..34].copy_from_slice(b"0123456789abcdef");
    let c = Comments {
        vendor: b"reference libFLAC 1.4.3 20230623".to_vec(),
        entries: comments.iter().map(|(k, v)| Entry::new(k, v)).collect(),
        trailing: Vec::new(),
    };
    let picture = |kind, seed| Picture {
        kind,
        mime: "image/jpeg".into(),
        description: Vec::new(),
        width: 600,
        height: 500,
        depth: 24,
        colors: 0,
        data: jpeg(seed, 5000),
    };
    let f = Flac {
        prefix: Vec::new(),
        blocks: vec![
            Block { kind: flac::STREAMINFO, data: streaminfo },
            Block { kind: 3, data: vec![1; 18] },
            Block { kind: flac::VORBIS_COMMENT, data: c.to_bytes() },
            Block { kind: flac::PICTURE, data: picture(4, 1).to_bytes() },
            Block { kind: flac::PICTURE, data: picture(flac::FRONT, 2).to_bytes() },
            Block { kind: flac::PADDING, data: vec![0; 8192] },
        ],
        rest: (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect(),
        audio_len: 100_000,
    };
    f.to_bytes().unwrap()
}

const TAGS: &[(&str, &str)] = &[
    ("TITLE", "Madhouse"),
    ("ARTIST", "Anthrax"),
    ("ALBUM", "Spreading The Disease"),
    ("TRACKNUMBER", "3"),
    ("TOTALTRACKS", "9"),
    ("DATE", "1985"),
    ("genre", "Metal"),
    ("COMMENT", "one"),
    ("COMMENT", "two"),
    ("REPLAYGAIN_TRACK_GAIN", "-9.10 dB"),
];

const P: &str = "/music/a/03.flac";

#[test]
fn the_tag_area_alone_reads_as_the_whole_file() {
    let t = crate::read::agrees_with_whole(crate::format::Format::Flac, &sample(TAGS));
    assert_eq!(t.get(TRACK), Some("3/9"));
    assert_eq!(t.tags, "Vorbis");
    assert_eq!(t.cover().map(|p| p.kind), Some("front"));
    assert!(!t.has_id3v1);
    // With an ID3v1 tag after the audio, as old rippers left.
    let mut d = sample(TAGS);
    d.extend(b"TAG");
    d.extend([0u8; 125]);
    let t = crate::read::agrees_with_whole(crate::format::Format::Flac, &d);
    assert!(t.has_id3v1);
    assert_eq!(t.tags, "Vorbis + v1");
}

#[test]
fn a_file_is_put_back_exactly_as_it_was_parsed() {
    let b = sample(TAGS);
    assert_eq!(Flac::parse(&b).unwrap().to_bytes().unwrap(), b);
    // With an ID3v2 tag in front and an ID3v1 tag at the end, neither allowed, both found.
    let mut odd = b"ID3\x03\x00\x00\x00\x00\x00\x05hello".to_vec();
    odd.extend_from_slice(&b);
    odd.extend_from_slice(b"TAG");
    odd.extend_from_slice(&[0; 125]);
    let f = Flac::parse(&odd).unwrap();
    assert!(f.has_id3v1());
    assert_eq!(f.prefix.len(), 15);
    assert_eq!(f.to_bytes().unwrap(), odd);
    assert_eq!(f.audio_range().len(), 100_000);
}

#[test]
fn what_is_not_flac_or_is_damaged_is_refused() {
    assert!(Flac::parse(b"RIFF....").is_err());
    let b = sample(TAGS);
    assert!(Flac::parse(&b[..60]).is_err(), "cut inside the metadata");
    let mut no_audio = Flac::parse(&b).unwrap();
    no_audio.rest.clear();
    no_audio.audio_len = 0;
    assert!(Flac::parse(&no_audio.to_bytes().unwrap()).is_err());
    // A comment count far past the block.
    let mut f = Flac::parse(&b).unwrap();
    let c = f.blocks.iter_mut().find(|b| b.kind == flac::VORBIS_COMMENT).unwrap();
    let at = 4 + u32::from_le_bytes(c.data[..4].try_into().unwrap()) as usize;
    c.data[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Flac::parse(&f.to_bytes().unwrap()).is_err());
}

#[test]
fn fields_read_as_the_avalonia_marginal_reads_them() {
    let f = Flac::parse(&sample(TAGS)).unwrap();
    assert_eq!(f.get(TRACK).as_deref(), Some("3/9"), "the old TOTALTRACKS still counts");
    assert_eq!(f.get(GENRE).as_deref(), Some("Metal"), "keys in any case");
    assert_eq!(f.get(ALBUM_ARTIST), None);
    let raw = f.raw();
    assert_eq!(raw.iter().filter(|(k, _)| k == "COMMENT").count(), 2, "duplicates shown");
}

#[test]
fn a_field_is_changed_and_nothing_else() {
    let b = sample(TAGS);
    let changes = [
        Change::set_field(P, ALBUM_ARTIST, None, Some("Anthrax".into())),
        Change::set_field(P, GENRE, Some("Metal".into()), Some("Thrash Metal".into())),
        Change::set_field(P, TRACK, Some("3/9".into()), Some("3/9".into())),
    ];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let f = Flac::parse(&new).unwrap();
    assert_eq!(f.get(ALBUM_ARTIST).as_deref(), Some("Anthrax"));
    assert_eq!(f.get(GENRE).as_deref(), Some("Thrash Metal"));
    assert_eq!(f.find("TRACKTOTAL").as_deref(), Some("9"));
    assert_eq!(f.find("TOTALTRACKS"), None, "the old key goes");
    // GENRE kept its place among the entries.
    let keys: Vec<String> = f.raw().into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys.iter().position(|k| k == "GENRE"), Some(5));
    // The padding took the growth: the audio starts where it did.
    assert_eq!(f.audio_range(), Flac::parse(&b).unwrap().audio_range());
    assert_eq!(new.len(), b.len());
}

#[test]
fn a_field_is_removed_and_lyrics_with_their_old_key() {
    let b = sample(&[("TITLE", "x"), ("UNSYNCEDLYRICS", "old words"), ("DATE", "1985")]);
    let changes = [
        Change::set_field(P, LYRICS, Some("old words".into()), None),
        Change::set_field(P, fields::DATE, Some("1985".into()), None),
    ];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let f = Flac::parse(&new).unwrap();
    assert_eq!(f.get(LYRICS), None);
    assert_eq!(f.get(fields::DATE), None);
    assert_eq!(f.raw(), vec![("TITLE".to_string(), "x".to_string())]);
}

#[test]
fn lyrics_are_written_and_read_back_tidied() {
    let b = sample(TAGS);
    let changes = [Change::set_field(P, LYRICS, None, Some("line one  \r\nline two\r\n".into()))];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
}

#[test]
fn one_raw_line_is_removed_with_its_equal_duplicates() {
    let b = sample(TAGS);
    let changes = [Change::remove_frame(P, "COMMENT", "one")];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let comments: Vec<String> =
        Flac::parse(&new).unwrap().raw().into_iter().filter(|(k, _)| k == "COMMENT").map(|(_, v)| v).collect();
    assert_eq!(comments, vec!["two"]);
}

#[test]
fn a_new_front_cover_takes_the_old_ones_place() {
    let b = sample(TAGS);
    let cover = jpeg(9, 7000);
    let changes = [Change::embed_front(P, cover.clone())];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let pics = Flac::parse(&new).unwrap().pictures();
    assert_eq!(pics.len(), 2);
    assert_eq!(pics[0].kind, 4, "the back cover stays first, as it was");
    assert_eq!(pics[1].data, cover);
    assert_eq!((pics[1].width, pics[1].height, pics[1].depth), (600, 500, 24));
    assert!(apply(&b, &[Change::embed_front(P, b"not an image".to_vec())]).is_err());
}

#[test]
fn a_file_with_no_comments_gets_them() {
    let mut f = Flac::parse(&sample(&[])).unwrap();
    f.blocks.retain(|b| b.kind != flac::VORBIS_COMMENT);
    let b = f.to_bytes().unwrap();
    let changes = [Change::set_field(P, TITLE, None, Some("Madhouse".into()))];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let after = Flac::parse(&new).unwrap();
    assert_eq!(after.blocks[2].kind, flac::VORBIS_COMMENT, "after STREAMINFO and the SEEKTABLE");
    assert_eq!(after.get(TITLE).as_deref(), Some("Madhouse"));
}

#[test]
fn a_copy_that_is_not_what_was_asked_is_caught() {
    let b = sample(TAGS);
    let changes = [Change::set_field(P, GENRE, Some("Metal".into()), Some("Thrash Metal".into()))];
    let good = apply(&b, &changes).unwrap();
    verify(&b, &good, &changes).unwrap();
    let audio = Flac::parse(&good).unwrap().audio_range();

    let mut bad = good.clone();
    bad[audio.start + 500] ^= 1;
    assert_eq!(verify(&b, &bad, &changes).unwrap_err(), "the audio changed");

    let mut f = Flac::parse(&good).unwrap();
    f.blocks[0].data[20] ^= 1;
    assert!(verify(&b, &f.to_bytes().unwrap(), &changes).unwrap_err().contains("STREAMINFO"));

    // Another entry changed along with it.
    let also = apply(&good, &[Change::set_field(P, ALBUM, None, Some("Other".into()))]).unwrap();
    assert!(verify(&b, &also, &changes).unwrap_err().contains("another entry changed"));

    // The asked-for value did not go in.
    assert!(verify(&b, &b, &changes).unwrap_err().contains("reads back as"));

    // A picture changed though no cover was asked for.
    let pic = apply(&b, &[Change::embed_front(P, jpeg(5, 6000))]).unwrap();
    let both = apply(&pic, &changes).unwrap();
    assert_eq!(verify(&b, &both, &changes).unwrap_err(), "the embedded pictures changed");
}

// ---- on disk ----------------------------------------------------------------------

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("marginal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("album")).unwrap();
        Scratch(dir)
    }
    fn root(&self) -> PathBuf {
        self.0.join("backups")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(write::TEMP_PREFIX))
        .collect()
}

#[test]
fn write_then_undo_gives_back_every_byte() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("undo");
    let (a, b) = (s.0.join("album/01.flac"), s.0.join("album/02.flac"));
    let (orig_a, orig_b) = (sample(TAGS), sample(&[("TITLE", "Lone Justice")]));
    fs::write(&a, &orig_a).unwrap();
    fs::write(&b, &orig_b).unwrap();
    fs::set_permissions(&a, fs::Permissions::from_mode(0o640)).unwrap();

    let changes = vec![
        Change::set_field(&a, ALBUM_ARTIST, None, Some("Anthrax".into())),
        Change::embed_front(&a, jpeg(9, 7000)),
        Change::set_field(&b, DISC, None, Some("1/1".into())),
    ];
    let w = write::write(&changes, &s.root());
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    let batch = w.batch.unwrap();
    assert_eq!(batch.files.len(), 2);
    assert_ne!(fs::read(&a).unwrap(), orig_a);
    assert_eq!(Flac::parse(&fs::read(&b).unwrap()).unwrap().get(DISC).as_deref(), Some("1/1"));
    assert_eq!(fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o640, "the file keeps its mode");
    assert!(leftovers(&s.0.join("album")).is_empty());
    // The pictures still in the file are left out of the backup: it is small.
    let backup_size: u64 = fs::read_dir(&batch.folder).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum();
    assert!(backup_size < 30_000, "backup is {backup_size} bytes");
    assert_eq!(fs::metadata(&batch.folder).unwrap().permissions().mode() & 0o777, 0o700);

    let found = latest(&s.root()).unwrap();
    assert_eq!(found, batch);
    assert!(undo(&found).is_empty());
    assert_eq!(fs::read(&a).unwrap(), orig_a);
    assert_eq!(fs::read(&b).unwrap(), orig_b);
    assert_eq!(latest(&s.root()), None, "undone, so nothing more to undo");
}

#[test]
fn a_cover_saved_beside_the_tracks_and_undone() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("side");
    let dir = s.0.join("album");
    let (track, cover, back) = (dir.join("01.flac"), dir.join("cover.jpg"), dir.join("back.jpg"));
    fs::write(&track, sample(TAGS)).unwrap();
    let old_cover = jpeg(3, 900);
    fs::write(&cover, &old_cover).unwrap();
    fs::set_permissions(&cover, fs::Permissions::from_mode(0o640)).unwrap();
    let (new_cover, new_back) = (jpeg(5, 1200), jpeg(6, 800));
    let changes = vec![
        Change::write_file(&cover, new_cover.clone(), Some("old".into()), "new".into()),
        Change::write_file(&back, new_back.clone(), None, "new".into()),
        Change::embed_front(&track, new_cover.clone()),
    ];
    assert_eq!(changes[0].kind(), crate::change::Kind::Change);
    assert_eq!(changes[1].kind(), crate::change::Kind::Add);
    let w = write::write(&changes, &s.root());
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    let batch = w.batch.unwrap();
    assert_eq!((batch.files.len(), batch.sides.len()), (1, 2));
    assert_eq!(fs::read(&cover).unwrap(), new_cover);
    assert_eq!(fs::read(&back).unwrap(), new_back);
    assert_eq!(fs::metadata(&cover).unwrap().permissions().mode() & 0o777, 0o640, "keeps its mode");
    assert!(leftovers(&dir).is_empty());

    let found = latest(&s.root()).unwrap();
    assert_eq!(found, batch, "the manifest reads back, sides and all");
    assert!(undo(&found).is_empty());
    assert_eq!(fs::read(&cover).unwrap(), old_cover, "the old cover is back");
    assert!(!back.exists(), "a new back.jpg is removed");
    assert_eq!(latest(&s.root()), None);
}

#[test]
fn lyrics_written_to_the_tag_and_a_lrc_and_undone() {
    let s = Scratch::new("lyrics");
    let dir = s.0.join("album");
    let track = dir.join("01 Song.flac");
    let before = sample(TAGS);
    fs::write(&track, &before).unwrap();
    let t = crate::library::read_track(&track, &mut crate::library::NoLengths);
    let synced = "[00:01.00] one\n[00:02.50] two";
    let changes = crate::lyrics::set(&t, None, synced, crate::lyrics::Where::default());
    assert_eq!(changes.len(), 2);
    let w = write::write(&changes, &s.root());
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    let lrc = dir.join("01 Song.lrc");
    assert_eq!(fs::read_to_string(&lrc).unwrap(), format!("{synced}\n"));
    assert_eq!(crate::library::lrc_text(&track).as_deref(), Some(&*format!("{synced}\n")));
    let after = crate::library::read_track(&track, &mut crate::library::NoLengths);
    assert_eq!(after.get(LYRICS), Some("one\ntwo"), "the tag has the words alone");
    assert!(after.lrc);
    assert!(undo(&latest(&s.root()).unwrap()).is_empty());
    assert_eq!(fs::read(&track).unwrap(), before);
    assert!(!lrc.exists());
    // Not text: refused.
    let w = write::write(&[Change::write_file(&lrc, vec![0, 1, 2], None, "x".into())], &s.root());
    assert_eq!(w.problems.len(), 1, "{:?}", w.problems);
}

#[test]
fn a_new_side_file_changed_since_is_left_on_undo() {
    let s = Scratch::new("side-changed");
    let back = s.0.join("album/back.jpg");
    let w = write::write(&[Change::write_file(&back, jpeg(2, 500), None, "new".into())], &s.root());
    let batch = w.batch.unwrap();
    fs::write(&back, jpeg(4, 600)).unwrap();
    let problems = undo(&batch);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].1.contains("changed since"));
    assert!(back.exists(), "someone else's picture is not removed");
    assert!(latest(&s.root()).is_some(), "kept for a later Undo");
}

#[test]
fn a_replaced_side_file_changed_since_is_left_on_undo() {
    let s = Scratch::new("side-replaced-changed");
    let dir = s.0.join("album");
    let (cover, lrc) = (dir.join("cover.jpg"), dir.join("01 Song.lrc"));
    let (old_cover, new_cover) = (jpeg(1, 400), jpeg(2, 500));
    fs::write(&cover, &old_cover).unwrap();
    fs::write(&lrc, "[00:01.00] old\n").unwrap();
    let changes = [
        Change::write_file(&cover, new_cover, None, "new".into()),
        Change::write_file(&lrc, b"[00:01.00] new\n".to_vec(), None, "new".into()),
    ];
    let w = write::write(&changes, &s.root());
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    // The lyrics corrected by hand since.
    fs::write(&lrc, "[00:01.00] by hand\n").unwrap();
    let problems = undo(&latest(&s.root()).unwrap());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].0 == "01 Song.lrc" && problems[0].1.contains("changed since"), "{problems:?}");
    assert_eq!(fs::read_to_string(&lrc).unwrap(), "[00:01.00] by hand\n");
    assert_eq!(fs::read(&cover).unwrap(), old_cover, "the one not changed since is put back");
    // Gone since: the old one still comes back; and an Undo cut short before
    // it was marked can be made again.
    let batch = latest(&s.root()).unwrap();
    fs::remove_file(&lrc).unwrap();
    assert!(undo(&batch).is_empty());
    assert_eq!(fs::read_to_string(&lrc).unwrap(), "[00:01.00] old\n");
    fs::rename(batch.folder.join("manifest.undone.tsv"), batch.folder.join("manifest.tsv")).unwrap();
    assert!(undo(&latest(&s.root()).unwrap()).is_empty());
    assert_eq!(latest(&s.root()), None);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[test]
fn what_undo_leaves_can_be_skipped_for_the_write_before() {
    let s = Scratch::new("skipped");
    let dir = s.0.join("album");
    let (cover, lrc) = (dir.join("cover.jpg"), dir.join("01 Song.lrc"));
    let side = |p: &PathBuf, b: Vec<u8>| Change::write_file(p, b, None, "x".into());
    let first = write::write(&[side(&cover, jpeg(1, 400))], &s.root()).batch.unwrap();
    let w = write::write(&[side(&cover, jpeg(2, 500)), side(&lrc, b"[00:01.00] a\n".to_vec())], &s.root());
    let second = w.batch.unwrap();
    assert!(write::older(&s.root(), &second.folder) && !write::older(&s.root(), &first.folder));
    fs::write(&lrc, "[00:01.00] by hand\n").unwrap();
    let (problems, changed, gone) = write::undo_and_changed(&latest(&s.root()).unwrap());
    assert_eq!((problems.len(), &changed, gone.len()), (1, &vec![lrc.clone()], 0));
    let files = || (fs::read(&cover).unwrap(), fs::read(&lrc).unwrap());
    let before = files();
    assert_eq!(before.0, jpeg(1, 400), "the other file of that write is undone");
    write::skip(&second.folder, &changed).unwrap();
    assert_eq!(files(), before, "skipping changes no file");
    assert_eq!(latest(&s.root()).unwrap().folder, first.folder, "the write before is next");
    assert!(undo(&first).is_empty());
    assert!(!cover.exists() && lrc.exists());
    // One of two skipped: the other is still there to undo.
    let w = write::write(&[side(&cover, jpeg(3, 400)), side(&dir.join("back.jpg"), jpeg(4, 400))], &s.root());
    let b = w.batch.unwrap();
    write::skip(&b.folder, std::slice::from_ref(&cover)).unwrap();
    assert_eq!(latest(&s.root()).unwrap().sides, b.sides[1..]);
}

#[test]
fn a_file_gone_since_the_write_can_be_skipped_too() {
    let s = Scratch::new("gone");
    let (a, dir) = (s.0.join("album/01.flac"), s.0.join("moved"));
    fs::write(&a, sample(TAGS)).unwrap();
    fs::create_dir_all(&dir).unwrap();
    let cover = dir.join("cover.jpg");
    fs::write(&cover, jpeg(1, 400)).unwrap();
    let genre = |v: &str| Change::set_field(&a, GENRE, None, Some(v.into()));
    let first = write::write(&[genre("Polka")], &s.root()).batch.unwrap();
    let w = write::write(&[genre("Funk"), Change::write_file(&cover, jpeg(2, 500), None, "x".into())], &s.root());
    let second = w.batch.unwrap();
    // The one deleted, the other's whole folder moved.
    let aside = s.0.join("aside.flac");
    fs::rename(&a, &aside).unwrap();
    fs::rename(&dir, s.0.join("elsewhere")).unwrap();
    let (problems, changed, gone) = write::undo_and_changed(&latest(&s.root()).unwrap());
    assert_eq!((problems.len(), changed.len(), &gone), (2, 0, &vec![a.clone(), cover.clone()]));
    assert!(!a.exists() && !dir.exists(), "nothing is made in their place");
    // Back again (its drive was out): the same Undo still takes it back.
    fs::rename(&aside, &a).unwrap();
    let (problems, changed, gone) = write::undo_and_changed(&latest(&s.root()).unwrap());
    assert_eq!((problems.len(), changed.len(), &gone), (1, 0, &vec![cover]));
    write::skip(&second.folder, &gone).unwrap();
    assert_eq!(latest(&s.root()).unwrap().folder, first.folder, "the write before is next");
    assert!(undo(&first).is_empty());
    assert_eq!(fs::read(&a).unwrap(), sample(TAGS));
}

#[test]
fn a_write_skipped_is_not_lost_to_the_undo_of_an_older_one() {
    let s = Scratch::new("skipped-kept");
    let (drive, out) = (s.0.join("album"), s.0.join("out"));
    let (a, b) = (drive.join("01.flac"), drive.join("02.flac"));
    let genre = |p: &PathBuf, v: &str| Change::set_field(p, GENRE, None, Some(v.into()));
    // The second write is made through a link to the folder.
    let link = s.0.join("link");
    std::os::unix::fs::symlink(&drive, &link).unwrap();
    let (la, lb) = (link.join("01.flac"), link.join("02.flac"));
    fs::write(&a, sample(TAGS)).unwrap();
    fs::write(&b, sample(TAGS)).unwrap();
    let first = write::write(&[genre(&a, "one"), genre(&b, "one")], &s.root()).batch.unwrap();
    let after_one = fs::read(&a).unwrap();
    let second = write::write(&[genre(&la, "two"), genre(&lb, "two")], &s.root()).batch.unwrap();
    let after_two = fs::read(&a).unwrap();
    // The drive goes out: the one skipped, then the other, on its own each time.
    fs::rename(&drive, &out).unwrap();
    assert_eq!(write::undo_and_changed(&second).2.len(), 2);
    write::skip(&second.folder, &[la]).unwrap();
    write::skip(&second.folder, &[lb]).unwrap();
    // Back again, with what was skipped still in the files: the older Undo asks.
    fs::rename(&out, &drive).unwrap();
    let (problems, changed, gone) = write::undo_and_changed(&latest(&s.root()).unwrap());
    assert_eq!((problems.len(), &changed, gone.len()), (2, &vec![a.clone(), b.clone()], 0));
    assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), (after_two.clone(), after_two));
    // A file put back by other means to what it was before that write: nothing of it to lose.
    fs::write(&a, after_one).unwrap();
    let (_, changed, _) = write::undo_and_changed(&latest(&s.root()).unwrap());
    assert_eq!((changed, fs::read(&a).unwrap()), (vec![b.clone()], sample(TAGS)));
    write::skip(&first.folder, &[b]).unwrap();
    assert_eq!(latest(&s.root()), None);
}

#[test]
fn a_new_picture_s_undo_waits_for_its_drive() {
    let s = Scratch::new("drive-out");
    let (drive, out, album) = (s.0.join("drive"), s.0.join("out"), s.0.join("linked"));
    fs::create_dir_all(&drive).unwrap();
    std::os::unix::fs::symlink(&drive, &album).unwrap();
    let cover = album.join("cover.jpg");
    write::write(&[Change::write_file(&cover, jpeg(1, 400), None, "x".into())], &s.root()).batch.unwrap();
    fs::rename(&drive, &out).unwrap();
    let waits = || {
        let (problems, changed, gone) = write::undo_and_changed(&latest(&s.root()).expect("not marked done"));
        assert_eq!((problems.len(), changed.len(), &gone), (1, 0, &vec![cover.clone()]));
    };
    waits();
    // The folder it is mounted on, empty.
    fs::create_dir(&drive).unwrap();
    waits();
    fs::remove_dir(&drive).unwrap();
    fs::rename(&out, &drive).unwrap();
    assert!(undo(&latest(&s.root()).unwrap()).is_empty());
    assert!(!cover.exists() && latest(&s.root()).is_none());
}

#[test]
fn only_pictures_by_their_names_are_saved_beside_the_tracks() {
    let s = Scratch::new("side-refused");
    let dir = s.0.join("album");
    let w = write::write(
        &[
            Change::write_file(dir.join("notes.txt"), jpeg(1, 100), None, "x".into()),
            Change::write_file(dir.join("cover.jpg"), b"not a picture".to_vec(), None, "x".into()),
        ],
        &s.root(),
    );
    assert!(w.batch.is_none());
    assert_eq!(w.problems.len(), 2, "{:?}", w.problems);
    std::os::unix::fs::symlink("/etc/hostname", dir.join("back.jpg")).unwrap();
    let w = write::write(&[Change::write_file(dir.join("back.jpg"), jpeg(1, 100), None, "x".into())], &s.root());
    assert!(w.problems[0].1.contains("link"), "{:?}", w.problems);
}

#[test]
fn undo_refuses_a_file_whose_audio_changed_and_keeps_it_for_later() {
    let s = Scratch::new("reripped");
    let a = s.0.join("album/01.flac");
    fs::write(&a, sample(TAGS)).unwrap();
    let w = write::write(&[Change::set_field(&a, GENRE, None, Some("Speed Metal".into()))], &s.root());
    let batch = w.batch.unwrap();
    // A re-rip: the same tags, other audio.
    let mut f = Flac::parse(&fs::read(&a).unwrap()).unwrap();
    f.rest[10] ^= 0xFF;
    fs::write(&a, f.to_bytes().unwrap()).unwrap();
    let problems = undo(&batch);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].1.contains("audio has changed"));
    assert!(latest(&s.root()).is_some(), "still there to try again");
}

#[test]
fn links_and_damaged_manifests_are_refused() {
    let s = Scratch::new("refused");
    let a = s.0.join("album/01.flac");
    fs::write(&a, sample(TAGS)).unwrap();
    let link = s.0.join("album/link.flac");
    std::os::unix::fs::symlink(&a, &link).unwrap();
    let w = write::write(&[Change::set_field(&link, GENRE, None, Some("x".into()))], &s.root());
    assert!(w.batch.is_none());
    assert!(w.problems[0].1.contains("link"));

    let w = write::write(&[Change::set_field(&a, GENRE, None, Some("x".into()))], &s.root());
    let batch = w.batch.unwrap();
    let manifest = batch.folder.join("manifest.tsv");
    let good = fs::read_to_string(&manifest).unwrap();
    // A line naming a file outside the batch, or a path with "..": not used at all.
    fs::write(&manifest, good.replace("\t0001 01.flac.head", "\t../../etc/passwd")).unwrap();
    assert_eq!(latest(&s.root()), None);
    fs::write(&manifest, good.replace("/album/", "/album/../album/")).unwrap();
    assert_eq!(latest(&s.root()), None);
    // A last line cut short by a crash is left out; the rest is used.
    fs::write(&manifest, good.trim_end_matches('\n')).unwrap();
    assert_eq!(latest(&s.root()), None, "its only line was cut, so nothing to undo");
    fs::write(&manifest, &good).unwrap();
    assert!(latest(&s.root()).is_some());
}

/// Real albums, on SCRATCH COPIES only: set MARGINAL_SCRATCH to a folder of
/// copied music files (never the library itself). Each file gets a field set,
/// another added and a new front cover, is checked, has its audio decoded
/// whole and compared, and is undone to the same bytes.
#[test]
fn scratch_copies_write_and_undo() {
    use crate::format::{self, Format};
    let Some(dir) = std::env::var_os("MARGINAL_SCRATCH").map(PathBuf::from) else { return };
    let mut files: Vec<PathBuf> = walk(&dir).into_iter().filter(|p| Format::of(p).is_some()).collect();
    files.sort();
    assert!(!files.is_empty(), "no music files under {}", dir.display());
    let root = std::env::temp_dir().join(format!("marginal-scratch-backups-{}", std::process::id()));
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let kind = Format::of(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let round = match kind {
            Format::Flac => Flac::parse(&before).and_then(|f| f.to_bytes()),
            Format::Mp3 => crate::id3::Mp3::parse(&before).and_then(|f| f.to_bytes()),
            // An M4A is not rebuilt from parts unless it is edited: parsing must succeed.
            Format::M4a => crate::mp4::M4a::parse(&before).map(|_| before.clone()),
        };
        assert_eq!(round.unwrap_or_else(|e| panic!("{name}: {e}")), before, "{name} does not round-trip");
        let get = |f| format::get(kind, &before, f).unwrap();
        let changes = vec![
            Change::set_field(&path, GENRE, get(GENRE), Some("Marginal test".into())),
            Change::set_field(&path, ALBUM_ARTIST, get(ALBUM_ARTIST), Some("Marginal test artist".into())),
            Change::embed_front(&path, jpeg(3, 4000)),
        ];
        let w = write::write(&changes, &root);
        assert!(w.problems.is_empty(), "{name}: {:?}", w.problems);
        let written = fs::read(&path).unwrap();
        // The audio is the same audio: FLAC by the MD5 it keeps of its
        // samples, any format by decoding both whole and comparing.
        if kind == Format::Flac {
            let md5 = vergence_hymie::flac_check(&written).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_ne!(md5, Some(false), "{name} decodes to other audio");
        }
        let (a, b) = (decoded(&before), decoded(&written));
        assert!(a.0 > 0, "{name}: nothing decoded");
        assert_eq!(a, b, "{name} decodes differently after the write");
        let (was, now) = (format::audio_range(kind, &before).unwrap(), format::audio_range(kind, &written).unwrap());
        println!(
            "{name}: audio at {} (was {}), {:+} bytes, {} samples, same: yes",
            now.start,
            was.start,
            written.len() as i64 - before.len() as i64,
            a.0
        );
        assert!(undo(&w.batch.unwrap()).is_empty());
        assert_eq!(fs::read(&path).unwrap(), before, "{name} not undone exactly");

        // An M4A again, with more than its free space can take (half a MB of
        // lyrics): the audio moves, and every chunk offset must move with it.
        if kind == Format::M4a {
            let big = vec![Change::set_field(&path, LYRICS, get(LYRICS), Some("la ".repeat(180_000)))];
            let w = write::write(&big, &root);
            assert!(w.problems.is_empty(), "{name}: {:?}", w.problems);
            let written = fs::read(&path).unwrap();
            let now = format::audio_range(kind, &written).unwrap();
            assert!(now.start > was.start + 100_000, "{name}: the audio was meant to move");
            assert_eq!(decoded(&written), a, "{name} decodes differently once its audio moved");
            println!("{name}: moved {} bytes, same: yes", now.start - was.start);
            assert!(undo(&w.batch.unwrap()).is_empty());
            assert_eq!(fs::read(&path).unwrap(), before, "{name} not undone exactly after the move");
        }
    }
    let _ = fs::remove_dir_all(&root);
}

/// A stand-in for AAC, whose decoder (GPL) this crate never contains: each
/// frame's "samples" are its own bytes. Hymie's MP4 reader still finds every
/// frame by the sample tables, so if they lead to the same bytes after a
/// write as before, a real decoder would play the same sound.
struct FrameBytes;

impl vergence_hymie::FrameDecoder for FrameBytes {
    fn rate(&self) -> u32 {
        44_100
    }
    fn channels(&self) -> u16 {
        2
    }
    fn frame_length(&self) -> usize {
        1024
    }
    fn decode(&mut self, frame: &[u8], out: &mut [f32]) -> Result<usize, vergence_hymie::Error> {
        out.fill(0.0);
        for (o, b) in out.iter_mut().zip(frame) {
            *o = *b as f32 / 256.0;
        }
        out[out.len() - 1] = frame.len() as f32;
        Ok(1024)
    }
    fn reset(&mut self) {}
}

/// Every sample Hymie decodes from `data`: how many, and their hash.
fn decoded(data: &[u8]) -> (usize, String) {
    let mut t = vergence_hymie::open_with(data.to_vec(), &|_| Ok(Box::new(FrameBytes))).expect("Hymie plays it");
    let mut buf = vec![0f32; 4096 * t.channels() as usize];
    let mut bytes = Vec::new();
    let mut n = 0;
    loop {
        let got = t.read(&mut buf).expect("it decodes");
        if got == 0 {
            break;
        }
        n += got;
        for x in &buf[..got] {
            bytes.extend_from_slice(&x.to_bits().to_le_bytes());
        }
    }
    (n, crate::hex_sha256(&bytes))
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}

/// A real library read and judged, READ ONLY (nothing is opened for
/// writing): `MARGINAL_LIBRARY=<folder> cargo test -p vergence-marginal
/// real_library_reads -- --ignored --nocapture`. Prints each album's line,
/// the checks found, and the time taken; every file must read but those the
/// writer cannot change, which are listed.
#[test]
#[ignore]
fn real_library_reads() {
    use crate::library;
    let Some(root) = std::env::var_os("MARGINAL_LIBRARY") else { return };
    let started = std::time::Instant::now();
    let folders = library::album_folders(Path::new(&root), &|| false);
    let listed = started.elapsed();
    // A test binary sits in deps/, where the helper is not looked for.
    let installed = Path::new("/usr/libexec/vergence/vergence-hymie");
    let mut scanner = vergence_hymie::helper::Scanner::new()
        .ok()
        .or_else(|| installed.is_file().then(|| vergence_hymie::helper::Scanner::with_program(installed)));
    let mut none = library::NoLengths;
    let (mut files, mut unreadable, mut tally) = (0, Vec::new(), std::collections::BTreeMap::new());
    for f in &folders {
        let lengths: &mut dyn library::Lengths = match scanner.as_mut() {
            Some(s) => s,
            None => &mut none,
        };
        let a = library::read_album(f, lengths);
        files += a.tracks.len();
        let _ = (a.sort_key(), a.formats(), a.seconds());
        for t in &a.tracks {
            if let Err(e) = &t.read {
                unreadable.push(format!("{}: {e}", t.path.display()));
            }
            if let Some(why) = t.tags().and_then(|g| g.read_only.clone()) {
                unreadable.push(format!("{} (read only): {why}", t.path.display()));
            }
        }
        for c in &a.checks {
            *tally.entry(c.text.clone()).or_insert(0) += 1;
        }
        println!(
            "{:?} {} - {} ({}) {} {:.0} s: {}",
            a.status(),
            a.artist(),
            a.title(),
            a.year(),
            a.formats(),
            a.seconds(),
            a.summary()
        );
    }
    println!("{} albums, {files} files; listed in {listed:?}, read in {:?}", folders.len(), started.elapsed());
    println!("checks: {tally:?}");
    for u in &unreadable {
        println!("NOT READ: {u}");
    }
}

#[test]
fn a_flacs_leftover_tags_are_removed_whole() {
    let mut b = sample(&[("TITLE", "Old")]);
    let audio_end = b.len();
    let mut ape = b"APETAGEX".to_vec();
    ape.extend_from_slice(&2000u32.to_le_bytes());
    ape.extend_from_slice(&(32u32 + 10).to_le_bytes());
    ape.extend_from_slice(&[0; 4]);
    ape.extend_from_slice(&[0; 4]);
    ape.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[7; 10]);
    b.extend_from_slice(&ape);
    b.extend_from_slice(b"TAG");
    b.extend_from_slice(&[0; 125]);
    let f = Flac::parse(&b).unwrap();
    assert!(f.has_id3v1());
    let path = "/m/a/01.flac";
    let both = [Change::remove_tag(path, "ID3v1"), Change::remove_tag(path, "APE")];
    let out = apply(&b, &both).unwrap();
    verify(&b, &out, &both).unwrap();
    assert_eq!(out, b[..audio_end], "only the leftovers cut");
    // With a field change too.
    let mut with = both.to_vec();
    with.push(Change::set_field(path, TITLE, None, Some("New".into())));
    let out = apply(&b, &with).unwrap();
    verify(&b, &out, &with).unwrap();
    assert!(!Flac::parse(&out).unwrap().has_id3v1());
}
