//! M4As from end to end, on files made here: the three layouts (moov first
//! with free space after it, moov first with none, moov last), each kind of
//! change made and checked, the chunk offsets following the audio, and
//! Write then Undo on disk.

use std::fs;

use crate::change::{Change, apply};
use crate::fields::{ALBUM, ALBUM_ARTIST, COMPILATION, DISC, GENRE, LABEL, LYRICS, TITLE, TRACK};
use crate::mp4::{self, M4a};
use crate::verify::verify;
use crate::write::{self, latest, undo};

const P: &str = "/music/s/01.m4a";

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut b = ((8 + body.len()) as u32).to_be_bytes().to_vec();
    b.extend_from_slice(kind);
    b.extend_from_slice(body);
    b
}

fn data(code: u32, value: &[u8]) -> Vec<u8> {
    bx(b"data", &[&code.to_be_bytes()[..], &[0; 4], value].concat())
}

fn text_item(kind: &[u8; 4], v: &str) -> Vec<u8> {
    bx(kind, &data(1, v.as_bytes()))
}

fn freeform(name: &str, v: &str) -> Vec<u8> {
    let full = |k: &[u8; 4], t: &str| bx(k, &[&[0u8; 4][..], t.as_bytes()].concat());
    bx(b"----", &[full(b"mean", "com.apple.iTunes"), full(b"name", name), data(1, v.as_bytes())].concat())
}

fn jpeg(seed: u8, len: usize) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0];
    b.extend((0..len).map(|i| (i as u8).wrapping_mul(17).wrapping_add(seed)));
    b
}

fn ilst() -> Vec<u8> {
    let items = [
        text_item(b"\xa9nam", "Eye of the Tiger"),
        text_item(b"\xa9ART", "Survivor"),
        text_item(b"\xa9alb", "Ultimate Survivor"),
        bx(b"trkn", &data(0, &[0, 0, 0, 1, 0, 18, 0, 0])),
        text_item(b"\xa9gen", "Rock"),
        bx(b"cpil", &data(21, &[0])),
        freeform("iTunSMPB", " 00000000 00000840 000001C4"),
        bx(b"cnID", &data(21, &[0, 0, 0x30, 0x39])),
        bx(b"covr", &data(13, &jpeg(1, 6000))),
    ];
    bx(b"ilst", &items.concat())
}

/// An M4A of `chunks` chunks of "audio", laid out as asked. The offsets in
/// stco point at each chunk in mdat.
fn sample(moov_first: bool, free: usize) -> Vec<u8> {
    let chunk = 4000usize;
    let chunks = 12usize;
    let audio: Vec<u8> = (0..chunk * chunks).map(|i| (i * 7 % 251) as u8).collect();
    let ftyp = bx(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    let hdlr = bx(b"hdlr", &[&[0u8; 8][..], b"mdirappl", &[0; 9]].concat());
    let udta = bx(b"udta", &bx(b"meta", &[&[0u8; 4][..], &hdlr, &ilst(), &bx(b"free", &[0; 100])].concat()));
    let moov_with = |first_offset: usize| {
        let mut stco = vec![0u8; 4];
        stco.extend_from_slice(&(chunks as u32).to_be_bytes());
        for k in 0..chunks {
            stco.extend_from_slice(&((first_offset + k * chunk) as u32).to_be_bytes());
        }
        // Valid but empty sample description; one size for every chunk's one sample.
        let mut stsz = vec![0u8; 8];
        stsz.extend_from_slice(&(chunks as u32).to_be_bytes());
        for _ in 0..chunks {
            stsz.extend_from_slice(&(chunk as u32).to_be_bytes());
        }
        let stbl = bx(b"stbl", &[bx(b"stsd", &[0; 8]), bx(b"stsz", &stsz), bx(b"stco", &stco)].concat());
        let trak = bx(b"trak", &[bx(b"tkhd", &[3; 84]), bx(b"mdia", &bx(b"minf", &stbl))].concat());
        bx(b"moov", &[bx(b"mvhd", &[0; 100]), trak, udta.clone()].concat())
    };
    let mdat = bx(b"mdat", &audio);
    let free_box = if free > 0 { bx(b"free", &vec![0; free - 8]) } else { Vec::new() };
    if moov_first {
        let moov_len = moov_with(0).len();
        let first = ftyp.len() + moov_len + free_box.len() + 8;
        [ftyp, moov_with(first), free_box, mdat].concat()
    } else {
        let first = ftyp.len() + 8;
        [ftyp, mdat, moov_with(first)].concat()
    }
}

/// Every chunk's bytes, as the offsets point at them: the same before and
/// after, or a player would play other bytes.
fn chunks(d: &[u8]) -> Vec<Vec<u8>> {
    let m = M4a::parse(d).unwrap();
    mp4::offsets(d, m.moov).unwrap().into_iter().map(|o| d[o as usize..o as usize + 4000].to_vec()).collect()
}

fn every_kind(path: &str) -> Vec<Change> {
    vec![
        Change::set_field(path, ALBUM_ARTIST, None, Some("Survivor".into())),
        Change::set_field(path, GENRE, Some("Rock".into()), Some("Album Rock".into())),
        Change::set_field(path, TRACK, Some("1/18".into()), Some("1/18".into())),
        Change::set_field(path, DISC, None, Some("1/1".into())),
        Change::set_field(path, COMPILATION, Some("0".into()), Some("1".into())),
        Change::set_field(path, LABEL, None, Some("Volcano".into())),
        Change::set_field(path, LYRICS, None, Some("Risin' up\nback on the street".into())),
        Change::remove_frame(path, "cnID", "12345"),
        Change::embed_front(path, jpeg(9, 9000)),
    ]
}

#[test]
fn the_tag_area_alone_reads_as_the_whole_file() {
    for (first, free) in [(true, 4096), (true, 0), (false, 0)] {
        let t = crate::read::agrees_with_whole(crate::format::Format::M4a, &sample(first, free));
        assert_eq!(t.tags, "MP4");
        // MP4 has no picture types: its first picture is the front.
        assert_eq!(t.pictures.first().map(|p| p.kind), Some("front"));
    }
}

#[test]
fn fields_read_as_the_avalonia_marginal_reads_them() {
    let m = M4a::parse(&sample(true, 4096)).unwrap();
    assert_eq!(m.get(TITLE).as_deref(), Some("Eye of the Tiger"));
    assert_eq!(m.get(TRACK).as_deref(), Some("1/18"));
    assert_eq!(m.get(COMPILATION).as_deref(), Some("0"));
    assert_eq!(m.find("----:com.apple.iTunes:iTunSMPB").as_deref(), Some(" 00000000 00000840 000001C4"));
    assert_eq!(m.find("cnID").as_deref(), Some("12345"));
    assert_eq!(m.pictures().len(), 1);
}

#[test]
fn moov_first_with_free_space_takes_the_growth_and_the_audio_stays() {
    let b = sample(true, 30_000);
    let changes = every_kind(P);
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    assert_eq!(new.len(), b.len(), "the free box took it up");
    assert_eq!(M4a::parse(&new).unwrap().audio_range(), M4a::parse(&b).unwrap().audio_range());
    assert_eq!(chunks(&new), chunks(&b));
    let m = M4a::parse(&new).unwrap();
    assert_eq!(m.get(ALBUM_ARTIST).as_deref(), Some("Survivor"));
    assert_eq!(m.get(DISC).as_deref(), Some("1/1"));
    assert_eq!(m.get(COMPILATION).as_deref(), Some("1"));
    assert_eq!(m.get(LABEL).as_deref(), Some("Volcano"));
    assert_eq!(m.find("cnID"), None);
    assert_eq!(m.pictures()[0].data, jpeg(9, 9000));
    assert_eq!(m.pictures().len(), 1, "the old cover replaced");
    assert!(m.find("----:com.apple.iTunes:iTunSMPB").is_some(), "gapless info kept");
}

#[test]
fn moov_first_without_room_moves_the_audio_and_every_offset_with_it() {
    for free in [0, 2000] {
        let b = sample(true, free);
        let changes = every_kind(P);
        let new = apply(&b, &changes).unwrap();
        verify(&b, &new, &changes).unwrap();
        assert!(new.len() > b.len());
        assert_ne!(M4a::parse(&new).unwrap().audio_range().start, M4a::parse(&b).unwrap().audio_range().start);
        assert_eq!(chunks(&new), chunks(&b), "free {free}: the offsets follow the audio");
    }
}

#[test]
fn moov_last_changes_nothing_before_it() {
    let b = sample(false, 0);
    let changes = every_kind(P);
    let new = apply(&b, &changes).unwrap();
    verify(&b, &new, &changes).unwrap();
    assert_eq!(M4a::parse(&new).unwrap().audio_range(), M4a::parse(&b).unwrap().audio_range());
    assert_eq!(chunks(&new), chunks(&b));
}

#[test]
fn a_file_with_no_tags_gets_them() {
    let b = sample(true, 4096);
    let m = M4a::parse(&b).unwrap();
    // Take udta out: the moov shrinks, so the free box grows to keep the audio put.
    let mut moov = Vec::new();
    for x in mp4::boxes(&b, m.moov.body, m.moov.end).unwrap() {
        if &x.kind != b"udta" {
            moov.extend_from_slice(&b[x.start..x.end]);
        }
    }
    let gone = (m.udta.unwrap().end - m.udta.unwrap().start) as u32;
    let mut d = b[..m.moov.start].to_vec();
    d.extend_from_slice(&bx(b"moov", &moov));
    d.extend_from_slice(&bx(b"free", &vec![0; 4096 - 8 + gone as usize]));
    d.extend_from_slice(&b[m.mdat.start..]);
    assert_eq!(chunks(&d), chunks(&b));
    let changes = [Change::set_field(P, ALBUM, None, Some("Ultimate Survivor".into()))];
    let new = apply(&d, &changes).unwrap();
    verify(&d, &new, &changes).unwrap();
    assert_eq!(M4a::parse(&new).unwrap().get(ALBUM).as_deref(), Some("Ultimate Survivor"));
}

#[test]
fn a_copy_that_is_not_what_was_asked_is_caught() {
    let b = sample(true, 0);
    let changes = [Change::set_field(P, GENRE, Some("Rock".into()), Some("AOR".into()))];
    let good = apply(&b, &changes).unwrap();
    verify(&b, &good, &changes).unwrap();

    let mut bad = good.clone();
    let at = M4a::parse(&good).unwrap().audio_range().start + 9;
    bad[at] ^= 1;
    assert_eq!(verify(&b, &bad, &changes).unwrap_err(), "the audio changed");

    // An offset left behind when the audio moved.
    let mut stale = good.clone();
    let m = M4a::parse(&good).unwrap();
    let stco = mp4::offset_boxes(&good, m.moov).unwrap()[0];
    stale[stco.body + 8..stco.body + 12].copy_from_slice(&(b"x".len() as u32).to_be_bytes());
    assert!(verify(&b, &stale, &changes).unwrap_err().contains("offsets"));

    let also = apply(&good, &[Change::set_field(P, TITLE, None, Some("Other".into()))]).unwrap();
    assert!(verify(&b, &also, &changes).unwrap_err().contains("another tag item"));
    assert!(verify(&b, &b, &changes).unwrap_err().contains("reads back as"));
}

#[test]
fn what_cannot_be_written_safely_is_refused() {
    let b = sample(true, 0);
    let mut frag = b.clone();
    frag.extend_from_slice(&bx(b"moof", &[0; 8]));
    assert!(M4a::parse(&frag).unwrap_err().contains("fragmented"));
    let mut two = b.clone();
    two.extend_from_slice(&bx(b"mdat", &[0; 8]));
    assert!(M4a::parse(&two).unwrap_err().contains("more than one"));
    let mut cut = b.clone();
    cut.truncate(b.len() - 3);
    assert!(M4a::parse(&cut).is_err());
}

#[test]
fn write_then_undo_gives_back_every_byte() {
    let dir = std::env::temp_dir().join(format!("marginal-m4a-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (a, c) = (dir.join("01.m4a"), dir.join("02.m4a"));
    let (orig_a, orig_c) = (sample(true, 0), sample(true, 30_000));
    fs::write(&a, &orig_a).unwrap();
    fs::write(&c, &orig_c).unwrap();
    let mut changes = every_kind(a.to_str().unwrap());
    changes.extend(every_kind(c.to_str().unwrap()));
    let root = dir.join("backups");
    let w = write::write(&changes, &root);
    assert!(w.problems.is_empty(), "{:?}", w.problems);
    assert!(undo(&latest(&root).unwrap()).is_empty());
    assert_eq!(fs::read(&a).unwrap(), orig_a);
    assert_eq!(fs::read(&c).unwrap(), orig_c);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hymie_reads_the_sample() {
    let t = vergence_hymie::tags(&sample(true, 4096));
    assert_eq!(t.title.as_deref(), Some("Eye of the Tiger"), "{t:?}");
}
