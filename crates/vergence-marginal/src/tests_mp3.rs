//! MP3s (ID3v2.3 and 2.4) from end to end, on files made here: put back
//! exactly, each kind of change made and checked in both versions, what
//! cannot be written safely refused, and Write then Undo on disk.

use std::fs;

use crate::change::{Change, apply};
use crate::fields::{ALBUM_ARTIST, BARCODE, DATE, DISC, GENRE, LYRICS, ORIGINAL_DATE, TITLE, TRACK};
use crate::id3::{Frame, Mp3, Tag};
use crate::verify::verify;
use crate::write::{self, latest, undo};

const P: &str = "/music/a/01.mp3";

fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u8).collect()
}

fn utf16(s: &str) -> Vec<u8> {
    let mut b = vec![0xFF, 0xFE];
    for u in s.encode_utf16() {
        b.extend_from_slice(&u.to_le_bytes());
    }
    b
}

fn frame(version: u8, id: &[u8; 4], data: Vec<u8>) -> Frame {
    Frame { version, id: *id, flags: 0, data }
}

/// A text frame in the version's usual encoding: 2.3 UTF-16 (to try the
/// wide path), 2.4 UTF-8.
fn text(version: u8, id: &[u8; 4], value: &str) -> Frame {
    let data =
        if version == 3 { [vec![1], utf16(value)].concat() } else { [vec![3], value.as_bytes().to_vec()].concat() };
    frame(version, id, data)
}

fn txxx(version: u8, desc: &str, value: &str) -> Frame {
    frame(version, b"TXXX", [vec![0], latin1(desc), vec![0], latin1(value)].concat())
}

fn jpeg(seed: u8, len: usize) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0];
    b.extend((0..len).map(|i| (i as u8).wrapping_mul(13).wrapping_add(seed)));
    b
}

fn apic(version: u8, kind: u8, image: &[u8]) -> Frame {
    frame(version, b"APIC", [vec![0], b"image/jpeg\0".to_vec(), vec![kind, 0], image.to_vec()].concat())
}

/// "Audio": MPEG-1 Layer III frames (128 kbps, 44.1 kHz, 417 bytes each),
/// real headers with filler, so Hymie takes the file for an MP3.
fn audio() -> Vec<u8> {
    let mut b = Vec::with_capacity(144 * 417);
    for f in 0..144u32 {
        b.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        b.extend((0..413u32).map(|i| ((f * 31 + i * 7) % 200) as u8));
    }
    b
}

const AUDIO_LEN: usize = 144 * 417;

fn sample(version: u8) -> Vec<u8> {
    let v = version;
    let frames = vec![
        text(v, b"TIT2", "Slide It In"),
        text(v, b"TPE1", "Whitesnake"),
        text(v, b"TALB", "Slide It In"),
        text(v, b"TRCK", "1/10"),
        text(v, if v == 3 { b"TYER" } else { b"TDRC" }, "1984"),
        text(v, b"TCON", "Hard Rock"),
        txxx(v, "REPLAYGAIN_TRACK_GAIN", "-7.12 dB"),
        frame(v, b"COMM", [vec![0], b"eng".to_vec(), b"\0".to_vec(), latin1("ripped by Deadwax")].concat()),
        frame(v, b"PRIV", [b"WM/MediaClassPrimaryID\0".to_vec(), vec![1, 2, 3, 4]].concat()),
        apic(v, 4, &jpeg(1, 3000)),
        apic(v, 3, &jpeg(2, 5000)),
    ];
    Mp3 {
        tag: Some(Tag { version, revision: 0, flags: 0, frames, padding: vec![0; 4096] }),
        rest: audio(),
        audio: 0..AUDIO_LEN,
    }
    .to_bytes()
    .unwrap()
}

#[test]
fn both_versions_are_put_back_exactly() {
    for v in [3, 4] {
        let b = sample(v);
        assert_eq!(Mp3::parse(&b).unwrap().to_bytes().unwrap(), b, "2.{v}");
    }
    // With ID3v1 and an APE tag (footer only) at the end: kept, and not counted as audio.
    let mut b = sample(4);
    let mut ape = b"APETAGEX".to_vec();
    ape.extend_from_slice(&2000u32.to_le_bytes());
    ape.extend_from_slice(&(32u32 + 10).to_le_bytes());
    ape.extend_from_slice(&0u32.to_le_bytes());
    ape.extend_from_slice(&0u32.to_le_bytes());
    ape.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[7; 10]);
    b.extend_from_slice(&ape);
    b.extend_from_slice(b"TAG");
    b.extend_from_slice(&[0; 125]);
    let m = Mp3::parse(&b).unwrap();
    assert_eq!(m.to_bytes().unwrap(), b);
    assert!(m.has_id3v1());
    assert_eq!(m.audio_range().len(), AUDIO_LEN);
}

#[test]
fn what_cannot_be_written_safely_is_refused() {
    let b = sample(4);
    let with = |at: usize, byte: u8| {
        let mut x = b.clone();
        x[at] = byte;
        x
    };
    assert!(Mp3::parse(&with(3, 2)).unwrap_err().contains("2.2"));
    assert!(Mp3::parse(&with(5, 0x80)).unwrap_err().contains("unsynchronised"));
    assert!(Mp3::parse(&with(5, 0x40)).unwrap_err().contains("extended header"));
    // A second tag after the first.
    let mut two = b.clone();
    let at = Mp3::parse(&b).unwrap().tag_len();
    two.splice(at..at, b[..at].iter().copied());
    assert!(Mp3::parse(&two).unwrap_err().contains("second"));
}

#[test]
fn the_tag_area_alone_reads_as_the_whole_file() {
    for v in [3, 4] {
        let t = crate::read::agrees_with_whole(crate::format::Format::Mp3, &sample(v));
        assert_eq!(t.tags, format!("v2.{v}"));
        assert!(t.raw.iter().any(|r| r.key == "PRIV" && r.junk), "PRIV is junk");
    }
}

#[test]
fn fields_read_as_the_avalonia_marginal_reads_them() {
    for v in [3, 4] {
        let m = Mp3::parse(&sample(v)).unwrap();
        assert_eq!(m.get(TITLE).as_deref(), Some("Slide It In"), "2.{v}");
        assert_eq!(m.get(TRACK).as_deref(), Some("1/10"));
        assert_eq!(m.get(DATE).as_deref(), Some("1984"), "TDRC, or 2.3's TYER");
        let raw = m.raw();
        assert!(raw.contains(&("TXXX:REPLAYGAIN_TRACK_GAIN".into(), "-7.12 dB".into())));
        assert!(raw.contains(&("COMM".into(), "ripped by Deadwax".into())));
        assert!(raw.iter().any(|(k, v)| k == "PRIV" && v.starts_with("WM/MediaClassPrimaryID")));
        assert_eq!(m.pictures().len(), 2);
    }
}

#[test]
fn each_kind_of_change_in_both_versions() {
    for v in [3, 4] {
        let b = sample(v);
        let changes = [
            Change::set_field(P, ALBUM_ARTIST, None, Some("Whitesnake".into())),
            Change::set_field(P, GENRE, Some("Hard Rock".into()), Some("Hard Rock · Ünïcode".into())),
            Change::set_field(P, TRACK, Some("1/10".into()), Some("1/10".into())),
            Change::set_field(P, DISC, None, Some("1/1".into())),
            Change::set_field(P, BARCODE, None, Some("0077779004120".into())),
            Change::set_field(P, LYRICS, None, Some("Line one\nLine two".into())),
            Change::set_field(P, DATE, Some("1984".into()), Some("1984-01-30".into())),
            Change::set_field(P, ORIGINAL_DATE, None, Some("1984".into())),
            Change::remove_frame(P, "PRIV", &Mp3::parse(&b).unwrap().find("PRIV").unwrap()),
            Change::embed_front(P, jpeg(9, 7000)),
        ];
        let new = apply(&b, &changes).unwrap_or_else(|e| panic!("2.{v}: {e}"));
        verify(&b, &new, &changes).unwrap_or_else(|e| panic!("2.{v}: {e}"));
        let m = Mp3::parse(&new).unwrap();
        assert_eq!(m.version(), v, "the version is kept");
        assert_eq!(m.get(GENRE).as_deref(), Some("Hard Rock · Ünïcode"));
        assert_eq!(m.get(BARCODE).as_deref(), Some("0077779004120"));
        assert_eq!(m.find("PRIV"), None);
        assert_eq!(m.pictures().len(), 2, "the back cover kept beside the new front");
        if v == 3 {
            assert_eq!(m.find("TYER").as_deref(), Some("1984"));
            assert_eq!(m.find("TDAT").as_deref(), Some("3001"));
            assert_eq!(m.get(DATE).as_deref(), Some("1984-01-30"));
            assert_eq!(m.find("TDRC"), None, "no 2.4 frame in a 2.3 tag");
        } else {
            assert_eq!(m.find("TDRC").as_deref(), Some("1984-01-30"));
        }
        // The padding took the growth: the audio did not move.
        assert_eq!(new.len(), b.len(), "2.{v}");
    }
}

#[test]
fn a_date_in_other_digits_or_damaged_is_no_panic() {
    // 2.3 keeps the year alone, four characters of it: each of these is three bytes.
    for (asked, year) in
        [("１９９９", "１９９９"), ("１９９９-０８-２３", "１９９９"), ("１９", "１９"), ("1999-éé-éé", "1999")]
    {
        let b = sample(3);
        let changes = [
            Change::set_field(P, DATE, Some("1984".into()), Some(asked.into())),
            Change::set_field(P, ORIGINAL_DATE, None, Some(asked.into())),
        ];
        let new = apply(&b, &changes).unwrap_or_else(|e| panic!("{asked}: {e}"));
        verify(&b, &new, &changes).unwrap_or_else(|e| panic!("{asked}: {e}"));
        assert_eq!(Mp3::parse(&new).unwrap().get(DATE).as_deref(), Some(year));
    }
    // A day and month no tagger should have written: the year alone is read.
    for day in ["1é1", "é12"] {
        let mut m = Mp3::parse(&sample(3)).unwrap();
        assert_eq!(day.len(), 4);
        m.tag.as_mut().unwrap().frames.push(text(3, b"TDAT", day));
        assert_eq!(m.get(DATE).as_deref(), Some("1984"));
    }
}

#[test]
fn a_field_removed_goes_and_nothing_else_does() {
    let b = sample(4);
    let changes = [Change::set_field(P, GENRE, Some("Hard Rock".into()), None)];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let m = Mp3::parse(&new).unwrap();
    assert_eq!(m.get(GENRE), None);
    assert_eq!(m.frames().len(), Mp3::parse(&b).unwrap().frames().len() - 1);
}

#[test]
fn a_file_with_no_tag_gets_one_and_one_too_full_grows() {
    let bare = Mp3 { tag: None, rest: audio(), audio: 0..AUDIO_LEN }.to_bytes().unwrap();
    let changes = [Change::set_field(P, TITLE, None, Some("Gambler".into()))];
    let new = apply(&bare, &changes).unwrap();
    verify(&bare, &new, &changes).unwrap();
    assert_eq!(Mp3::parse(&new).unwrap().version(), 4);

    let full = Mp3 {
        tag: Some(Tag { version: 3, revision: 0, flags: 0, frames: vec![], padding: vec![] }),
        ..Mp3::parse(&sample(3)).unwrap()
    };
    let full = full.to_bytes().unwrap();
    let changes = [Change::set_field(P, LYRICS, None, Some("words ".repeat(500)))];
    let new = apply(&full, &changes).unwrap();
    verify(&full, &new, &changes).unwrap();
    assert!(new.len() > full.len());
}

#[test]
fn a_copy_that_is_not_what_was_asked_is_caught() {
    let b = sample(3);
    let changes = [Change::set_field(P, GENRE, Some("Hard Rock".into()), Some("AOR".into()))];
    let good = apply(&b, &changes).unwrap();
    verify(&b, &good, &changes).unwrap();

    let mut bad = good.clone();
    let at = Mp3::parse(&good).unwrap().audio_range().start + 100;
    bad[at] ^= 1;
    assert_eq!(verify(&b, &bad, &changes).unwrap_err(), "the audio changed");

    let also = apply(&good, &[Change::set_field(P, TITLE, None, Some("Other".into()))]).unwrap();
    assert!(verify(&b, &also, &changes).unwrap_err().contains("another frame changed"));

    // Nothing written at all: the asked-for value is not there.
    assert!(verify(&b, &b, &changes).unwrap_err().contains("reads back as"));

    let pic = apply(&b, &[Change::embed_front(P, jpeg(5, 6000))]).unwrap();
    let both = apply(&pic, &changes).unwrap();
    assert!(verify(&b, &both, &changes).is_err());
}

#[test]
fn write_then_undo_gives_back_every_byte() {
    let dir = std::env::temp_dir().join(format!("marginal-mp3-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("01.mp3"), dir.join("02.mp3"));
    let (orig_a, orig_b) = (sample(3), sample(4));
    fs::write(&a, &orig_a).unwrap();
    fs::write(&b, &orig_b).unwrap();
    let changes = vec![
        Change::set_field(&a, ALBUM_ARTIST, None, Some("Whitesnake".into())),
        Change::embed_front(&a, jpeg(9, 7000)),
        Change::set_field(&b, LYRICS, None, Some("words ".repeat(800))),
    ];
    let root = dir.join("backups");
    let w = write::write(&changes, &root);
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    assert!(fs::read(&b).unwrap().len() > orig_b.len(), "this one grew past its padding");
    assert!(undo(&latest(&root).unwrap()).is_empty());
    assert_eq!(fs::read(&a).unwrap(), orig_a);
    assert_eq!(fs::read(&b).unwrap(), orig_b);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_cover_whose_front_a_tagger_ate_is_found_and_replaced() {
    // As found in real files: no MIME type, no description field, so the
    // JPEG's first bytes read as the description and the data starts "\x10JFIF".
    let image = [vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10], b"JFIF\0".to_vec(), vec![7; 3000]].concat();
    let eaten = [vec![0], b"\0".to_vec(), vec![0], image].concat();
    let mut m = Mp3::parse(&sample(4)).unwrap();
    let tag = m.tag.as_mut().unwrap();
    tag.frames.retain(|f| &f.id != b"APIC");
    tag.frames.push(Frame { version: 4, id: *b"APIC", flags: 0, data: eaten });
    let b = m.to_bytes().unwrap();
    assert_eq!(m.pictures().len(), 1);
    assert!(m.pictures()[0].data.starts_with(b"\x10JFIF"), "stored eaten");
    assert!(m.pictures()[0].is_image(), "but taken for the cover once repaired");

    let changes = [Change::embed_front(P, jpeg(9, 4000))];
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    let pics = Mp3::parse(&new).unwrap().pictures();
    assert_eq!(pics.len(), 1, "replaced, not added beside it");
    assert_eq!(pics[0].data, jpeg(9, 4000));
}

/// An MP3 with an APE tag (footer only, 10 bytes of items) and ID3v1 at the end.
fn with_leftovers(mut b: Vec<u8>) -> Vec<u8> {
    let mut ape = b"APETAGEX".to_vec();
    ape.extend_from_slice(&2000u32.to_le_bytes());
    ape.extend_from_slice(&(32u32 + 10).to_le_bytes());
    ape.extend_from_slice(&0u32.to_le_bytes());
    ape.extend_from_slice(&0u32.to_le_bytes());
    ape.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[7; 10]);
    b.extend_from_slice(&ape);
    b.extend_from_slice(b"TAG");
    b.extend_from_slice(&[0; 125]);
    b
}

#[test]
fn leftover_tags_are_removed_whole_and_checked() {
    let path = "/m/a/01.mp3";
    let b = with_leftovers(sample(4));
    let v1 = [Change::remove_tag(path, "ID3v1")];
    let out = crate::id3::apply(&b, &v1).unwrap();
    verify(&b, &out, &v1).unwrap();
    assert_eq!(out.len(), b.len() - 128);
    assert!(!Mp3::parse(&out).unwrap().has_id3v1());
    let both = [Change::remove_tag(path, "ID3v1"), Change::remove_tag(path, "APE")];
    let out = crate::id3::apply(&b, &both).unwrap();
    verify(&b, &out, &both).unwrap();
    let m = Mp3::parse(&out).unwrap();
    assert_eq!(m.rest, audio(), "only the audio is left after the tag");
    // Anything else changed after the tag fails the check.
    let mut bad = out.clone();
    bad.extend_from_slice(b"junk");
    assert!(verify(&b, &bad, &both).is_err());
    // Asked of a file with none: nothing changes.
    let plain = sample(3);
    let out = crate::id3::apply(&plain, &v1).unwrap();
    assert_eq!(out, plain);
    // A file with no ID3v2 tag gets none.
    let bare = with_leftovers(audio());
    let out = crate::id3::apply(&bare, &v1).unwrap();
    assert_eq!(out, bare[..bare.len() - 128]);
    verify(&bare, &out, &v1).unwrap();
}
