//! A JPEG turned by quarter turns without touching its picture data: only
//! its orientation tag changes (EXIF's Orientation, 0x0112), which every
//! reader that shows photographs upright already follows, this crate's
//! decoder among them. Nothing is decoded and encoded again, so nothing is
//! lost, and the file keeps its size.
//!
//! Three cases. The file has the tag: its two bytes are set. The file has no
//! EXIF data at all: a small EXIF segment holding only the tag is put in
//! after the start of the file (after a JFIF segment, which must come
//! first). The file has EXIF data without the tag: refused, since adding an
//! entry moves everything after it and the offsets other entries hold (a
//! camera's own notes among them) would have to be found and changed; the
//! caller saves a copy instead.
//!
//! Run only in the confined helper: the bytes are a file's, not ours.

/// The tag's number.
const ORIENTATION: u16 = 0x0112;

/// The orientation after `quarter_turns` more to the right (clockwise), from
/// `now` (1 to 8 as EXIF counts; anything else is taken as 1, upright).
///
/// Each of the eight is a mirror left to right (or none), then a number of
/// quarter turns to the right: 1 none; 2 mirrored; 3 two turns; 4 mirrored,
/// two turns; 5 mirrored, three; 6 one turn; 7 mirrored, one; 8 three turns.
/// A further turn adds to the turns and leaves the mirror as it was.
pub fn after_turns(now: u8, quarter_turns: u8) -> u8 {
    const PARTS: [(bool, u8); 8] =
        [(false, 0), (true, 0), (false, 2), (true, 2), (true, 3), (false, 1), (true, 1), (false, 3)];
    let (mirrored, turns) = PARTS[if (1..=8).contains(&now) { now as usize - 1 } else { 0 }];
    let turns = (turns + quarter_turns % 4) % 4;
    PARTS.iter().position(|p| *p == (mirrored, turns)).map_or(1, |i| i as u8 + 1)
}

/// A place in the file where the tag's value is: its offset and whether the
/// EXIF data counts its numbers from the small end.
struct Tag {
    at: usize,
    little: bool,
}

enum Found {
    /// The tag is there.
    Tag(Tag),
    /// There is EXIF data, without the tag.
    ExifWithout,
    /// No EXIF data: a segment of our own may go in at this offset.
    None(usize),
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

/// Walks the segments before the picture's data, looking for EXIF's.
fn find(jpeg: &[u8]) -> Result<Found, String> {
    if jpeg.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err("not a JPEG".into());
    }
    let mut at = 2;
    // Where a segment of ours would go: after the file's start, or after
    // the JFIF segment when that is first.
    let mut insert = 2;
    let mut first = true;
    // A file has a few dozen segments before its data; a few thousand is a
    // file made to keep us walking.
    for _ in 0..4096 {
        if jpeg.get(at) != Some(&0xFF) {
            return Err("a damaged JPEG (a segment does not start where the last ended)".into());
        }
        // Fill bytes before a marker are allowed.
        while jpeg.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        let Some(&marker) = jpeg.get(at + 1) else { return Err("a JPEG cut short".into()) };
        // The picture's data, or the end: no EXIF before it.
        if marker == 0xDA || marker == 0xD9 {
            return Ok(Found::None(insert));
        }
        // Markers that stand alone.
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += 2;
            first = false;
            continue;
        }
        let len = be16(jpeg, at + 2).ok_or("a JPEG cut short")? as usize;
        let (body, end) = (at + 4, at + 2 + len);
        if len < 2 || end > jpeg.len() {
            return Err("a damaged JPEG (a segment runs past the end)".into());
        }
        if marker == 0xE0 && first && jpeg.get(body..body + 5) == Some(b"JFIF\0") {
            insert = end;
        }
        if marker == 0xE1 && jpeg.get(body..body + 6) == Some(b"Exif\0\0") {
            return Ok(tag_in(jpeg, body + 6, end).map_or(Found::ExifWithout, Found::Tag));
        }
        first = false;
        at = end;
    }
    Err("a JPEG with too many segments".into())
}

/// The tag in EXIF data that starts at `tiff` and ends before `end`: in its
/// first directory, as one short number.
fn tag_in(jpeg: &[u8], tiff: usize, end: usize) -> Option<Tag> {
    let little = match jpeg.get(tiff..tiff + 2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| -> Option<u16> {
        let b: [u8; 2] = jpeg.get(at..at + 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let u32_at = |at: usize| -> Option<u32> {
        let b: [u8; 4] = jpeg.get(at..at + 4)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    if u16_at(tiff + 2)? != 42 {
        return None;
    }
    let dir = tiff.checked_add(u32_at(tiff + 4)? as usize)?;
    let count = u16_at(dir)? as usize;
    for i in 0..count {
        let entry = dir + 2 + i * 12;
        if entry + 12 > end {
            return None;
        }
        // One SHORT: its value is in the entry itself.
        if u16_at(entry)? == ORIENTATION && u16_at(entry + 2)? == 3 && u32_at(entry + 4)? == 1 {
            return Some(Tag { at: entry + 8, little });
        }
    }
    None
}

/// An EXIF segment holding only the orientation.
fn segment(orientation: u8) -> Vec<u8> {
    let mut s = vec![0xFF, 0xE1, 0x00, 34];
    s.extend(b"Exif\0\0");
    // Numbers from the big end; the first directory 8 bytes in.
    s.extend(b"MM\0\x2A\0\0\0\x08");
    // One entry: the tag, a SHORT, one of them, its value, padding.
    s.extend([0, 1]);
    s.extend(ORIENTATION.to_be_bytes());
    s.extend([0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    // No further directory.
    s.extend([0, 0, 0, 0]);
    s
}

/// The file's orientation as its tag says it (1 where it says nothing).
pub fn orientation(jpeg: &[u8]) -> Result<u8, String> {
    Ok(match find(jpeg)? {
        Found::Tag(t) => {
            let b = [jpeg[t.at], jpeg[t.at + 1]];
            let v = if t.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
            if (1..=8).contains(&v) { v as u8 } else { 1 }
        }
        _ => 1,
    })
}

/// The file turned `quarter_turns` to the right by its orientation tag
/// alone. An error says why not; "no orientation to change" is the case a
/// caller answers by saving a copy.
pub fn turned(jpeg: &[u8], quarter_turns: u8) -> Result<Vec<u8>, String> {
    let to = after_turns(orientation(jpeg)?, quarter_turns);
    match find(jpeg)? {
        Found::Tag(t) => {
            let mut out = jpeg.to_vec();
            let b = if t.little { (to as u16).to_le_bytes() } else { (to as u16).to_be_bytes() };
            out[t.at..t.at + 2].copy_from_slice(&b);
            Ok(out)
        }
        Found::ExifWithout => Err("its EXIF data has no orientation to change".into()),
        Found::None(at) => {
            let mut out = Vec::with_capacity(jpeg.len() + 36);
            out.extend(&jpeg[..at]);
            out.extend(segment(to));
            out.extend(&jpeg[at..]);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_turns_come_back_and_a_mirror_stays_a_mirror() {
        for now in 1..=8u8 {
            assert_eq!(after_turns(now, 0), now);
            assert_eq!(after_turns(now, 4), now);
            let mut o = now;
            for _ in 0..4 {
                o = after_turns(o, 1);
            }
            assert_eq!(o, now, "four quarter turns from {now}");
            // Mirrored ones (2, 4, 5, 7) stay among themselves.
            let mirrored = |o: u8| matches!(o, 2 | 4 | 5 | 7);
            assert_eq!(mirrored(after_turns(now, 1)), mirrored(now));
        }
        // Upright turned right once is 6, twice 3, three times 8 (EXIF's own table).
        assert_eq!((after_turns(1, 1), after_turns(1, 2), after_turns(1, 3)), (6, 3, 8));
        // A number that is no orientation is upright.
        assert_eq!(after_turns(0, 1), 6);
        assert_eq!(after_turns(9, 1), 6);
    }

    /// A JPEG's start, a JFIF segment, then `extra`, then the start of the
    /// picture's data.
    fn file(extra: &[u8]) -> Vec<u8> {
        let mut f = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        f.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        f.extend(extra);
        f.extend([0xFF, 0xDA, 0x00, 0x02, 0xAB, 0xCD, 0xFF, 0xD9]);
        f
    }

    #[test]
    fn a_file_with_no_exif_gets_a_segment_after_jfif() {
        let plain = file(&[]);
        assert_eq!(orientation(&plain).unwrap(), 1);
        let t = turned(&plain, 1).unwrap();
        assert_eq!(t.len(), plain.len() + 36);
        // The JFIF segment is still first, ours right after it.
        assert_eq!(&t[..20], &plain[..20]);
        assert_eq!(&t[20..24], &[0xFF, 0xE1, 0x00, 34]);
        assert_eq!(&t[56..], &plain[20..]);
        assert_eq!(orientation(&t).unwrap(), 6);
        // Turned again, the same segment is changed, not another added.
        let again = turned(&t, 1).unwrap();
        assert_eq!(again.len(), t.len());
        assert_eq!(orientation(&again).unwrap(), 3);
    }

    #[test]
    fn a_tag_counted_from_either_end_is_set_in_place() {
        for little in [true, false] {
            let n16 = |v: u16| if little { v.to_le_bytes() } else { v.to_be_bytes() };
            let n32 = |v: u32| if little { v.to_le_bytes() } else { v.to_be_bytes() };
            let mut tiff = Vec::new();
            tiff.extend(if little { b"II" } else { b"MM" });
            tiff.extend(n16(42));
            tiff.extend(n32(8));
            tiff.extend(n16(2));
            // Another tag first (a width), then the orientation, 8: three turns.
            for (tag, value) in [(0x0100u16, 640u16), (ORIENTATION, 8)] {
                tiff.extend(n16(tag));
                tiff.extend(n16(3));
                tiff.extend(n32(1));
                tiff.extend(n16(value));
                tiff.extend([0, 0]);
            }
            tiff.extend(n32(0));
            let mut seg = vec![0xFF, 0xE1];
            seg.extend(((2 + 6 + tiff.len()) as u16).to_be_bytes());
            seg.extend(b"Exif\0\0");
            seg.extend(&tiff);
            let f = file(&seg);
            assert_eq!(orientation(&f).unwrap(), 8);
            let t = turned(&f, 1).unwrap();
            assert_eq!(t.len(), f.len(), "set in place");
            assert_eq!(orientation(&t).unwrap(), 1, "three turns and one more is upright");
            assert_eq!(t.iter().zip(&f).filter(|(a, b)| a != b).count(), 1, "one byte differs");
        }
    }

    #[test]
    fn exif_without_the_tag_and_broken_files_are_refused() {
        let mut seg = vec![0xFF, 0xE1, 0x00, 22];
        seg.extend(b"Exif\0\0MM\0\x2A\0\0\0\x08\0\0\0\0\0\0");
        let f = file(&seg);
        assert_eq!(orientation(&f).unwrap(), 1);
        assert!(turned(&f, 1).unwrap_err().contains("no orientation"));
        assert!(turned(b"not a picture", 1).is_err());
        assert!(turned(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF, 0x00], 1).is_err(), "a segment past the end");
        assert!(turned(&[0xFF, 0xD8], 1).is_err(), "cut short");
        // An EXIF directory that points outside the file is no tag, not a fault.
        let mut seg = vec![0xFF, 0xE1, 0x00, 16];
        seg.extend(b"Exif\0\0MM\0\x2A\xFF\xFF\xFF\xF0");
        assert!(turned(&file(&seg), 1).is_err());
    }
}
