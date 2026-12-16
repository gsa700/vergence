//! A JPEG's own smaller pictures, for a quick picture while the whole one is
//! decoded: the EXIF thumbnail (its second directory's JPEG) and the
//! previews a camera adds after the picture (MPF, the multi-picture
//! format's index in an APP2 segment). Read in the helper only, like every
//! byte of a file; found here, decoded by the helper's own decoding (its
//! limits) and turned as the whole picture is (lib.rs `preview_bytes`).

/// The most pictures taken from one file: a camera adds one to three.
const MOST: usize = 8;

/// The JPEG streams embedded in `jpeg`, as they lie in it, the order found.
/// A damaged or made-up index gives fewer, never a read past its bounds.
pub fn embedded(jpeg: &[u8]) -> Vec<&[u8]> {
    let mut found = Vec::new();
    if jpeg.get(..2) != Some(&[0xFF, 0xD8]) {
        return found;
    }
    let mut at = 2;
    // A few dozen segments before the picture's data; a few thousand is a
    // file made to keep us walking (as jpegturn.rs).
    for _ in 0..4096 {
        if jpeg.get(at) != Some(&0xFF) {
            break;
        }
        while jpeg.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        let Some(&marker) = jpeg.get(at + 1) else { break };
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += 2;
            continue;
        }
        let Some(len) = be16(jpeg, at + 2).map(usize::from) else { break };
        let (body, end) = (at + 4, at + 2 + len);
        if len < 2 || end > jpeg.len() {
            break;
        }
        if marker == 0xE1 && jpeg.get(body..body + 6) == Some(b"Exif\0\0") {
            found.extend(exif_thumbnail(&jpeg[..end], body + 6));
        }
        if marker == 0xE2 && jpeg.get(body..body + 4) == Some(b"MPF\0") {
            // Its offsets count from its own TIFF header, the pictures lie
            // after the first one's end: anywhere in the file.
            found.extend(mpf_pictures(jpeg, body + 4, end));
        }
        if found.len() >= MOST {
            break;
        }
        at = end;
    }
    found.truncate(MOST);
    found.retain(|j| j.starts_with(&[0xFF, 0xD8]));
    found
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

/// A TIFF header's numbers, from either end.
struct Tiff<'a> {
    b: &'a [u8],
    at: usize,
    little: bool,
}

impl<'a> Tiff<'a> {
    fn at(b: &'a [u8], at: usize) -> Option<Tiff<'a>> {
        let little = match b.get(at..at.checked_add(2)?)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let t = Tiff { b, at, little };
        (t.u16(2)? == 42).then_some(t)
    }

    /// A number `off` bytes from the header.
    fn u16(&self, off: usize) -> Option<u16> {
        let i = self.at.checked_add(off)?;
        let b: [u8; 2] = self.b.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, off: usize) -> Option<u32> {
        let i = self.at.checked_add(off)?;
        let b: [u8; 4] = self.b.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    /// The directory at `dir` (from the header): each entry's tag and the
    /// offset of its value field (from the header), and the next
    /// directory's offset.
    fn entries(&self, dir: usize) -> Option<(Vec<(u16, usize)>, u32)> {
        let count = self.u16(dir)? as usize;
        // A real directory has a few dozen entries.
        if count > 512 {
            return None;
        }
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let e = dir.checked_add(2 + i * 12)?;
            out.push((self.u16(e)?, e + 8));
        }
        Some((out, self.u32(dir.checked_add(2 + count * 12)?)?))
    }

    /// `len` bytes at `off` from the header, if they lie in it.
    fn slice(&self, off: usize, len: usize) -> Option<&'a [u8]> {
        let start = self.at.checked_add(off)?;
        self.b.get(start..start.checked_add(len)?)
    }
}

/// The thumbnail in EXIF data whose TIFF header is at `tiff` (in `seg`, the
/// file up to the segment's end): the second directory's JPEG.
fn exif_thumbnail(seg: &[u8], tiff: usize) -> Option<&[u8]> {
    let t = Tiff::at(seg, tiff)?;
    let (_, next) = t.entries(t.u32(4)? as usize)?;
    if next == 0 {
        return None;
    }
    let (entries, _) = t.entries(next as usize)?;
    let value = |tag: u16| entries.iter().find(|e| e.0 == tag).and_then(|e| t.u32(e.1));
    // JPEGInterchangeFormat and its length.
    let (off, len) = (value(0x0201)? as usize, value(0x0202)? as usize);
    t.slice(off, len)
}

/// The pictures an MPF index names besides the first (the file itself),
/// its TIFF header at `tiff`, the segment ending at `end`.
fn mpf_pictures(jpeg: &[u8], tiff: usize, end: usize) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let Some(t) = Tiff::at(jpeg, tiff) else { return out };
    let Some((entries, _)) = t.u32(4).and_then(|d| t.entries(d as usize)) else { return out };
    // MPEntry: 16 bytes a picture, its count in bytes, kept in the segment.
    let Some(&(_, field)) = entries.iter().find(|e| e.0 == 0xB002) else { return out };
    let rel = field;
    let (Some(bytes), Some(off)) = (t.u32(rel - 4), t.u32(rel)) else { return out };
    let n = (bytes as usize / 16).min(MOST);
    for i in 0..n {
        let Some(e) = (off as usize).checked_add(i * 16) else { break };
        if tiff.checked_add(e + 16).is_none_or(|x| x > end) {
            break;
        }
        let (Some(size), Some(at)) = (t.u32(e + 4), t.u32(e + 8)) else { break };
        // Offset 0: the first picture, the file itself.
        if at != 0
            && let Some(p) = t.slice(at as usize, size as usize)
        {
            out.push(p);
        }
    }
    out
}

/// Test files: a JPEG with an EXIF thumbnail, and one with an MPF preview
/// after its end (the shapes a camera writes).
#[cfg(test)]
pub(crate) mod made {
    /// `main` with an EXIF segment holding `thumb` (big-endian numbers).
    pub fn with_thumbnail(main: &[u8], thumb: &[u8]) -> Vec<u8> {
        let mut tiff = b"MM\0\x2A\0\0\0\x08".to_vec();
        // IFD0: no entries, the next directory at 14.
        tiff.extend([0, 0, 0, 0, 0, 14]);
        // IFD1: two entries, then none after; the thumbnail at 44.
        tiff.extend([0, 2]);
        tiff.extend([0x02, 0x01, 0, 4, 0, 0, 0, 1, 0, 0, 0, 44]);
        tiff.extend([0x02, 0x02, 0, 4, 0, 0, 0, 1]);
        tiff.extend((thumb.len() as u32).to_be_bytes());
        tiff.extend([0, 0, 0, 0]);
        tiff.extend(thumb);
        let mut seg = b"Exif\0\0".to_vec();
        seg.extend(tiff);
        let mut out = main[..2].to_vec();
        out.extend([0xFF, 0xE1]);
        out.extend(((seg.len() + 2) as u16).to_be_bytes());
        out.extend(seg);
        out.extend(&main[2..]);
        out
    }

    /// `main` with an MPF index naming `preview`, put after the main's end.
    pub fn with_mpf(main: &[u8], preview: &[u8]) -> Vec<u8> {
        // The segment's size is known before the offsets: 4 + 8 + 2 + 12 + 4 + 32.
        let seg_len = 4 + 8 + 2 + 12 + 4 + 32;
        let tiff_at = 2 + 4 + 4; // SOI, the marker and length, "MPF\0"
        let mut tiff = b"MM\0\x2A\0\0\0\x08".to_vec();
        tiff.extend([0, 1]);
        tiff.extend([0xB0, 0x02, 0, 7, 0, 0, 0, 32, 0, 0, 0, 26]);
        tiff.extend([0, 0, 0, 0]);
        let total_main = main.len() + 4 + seg_len;
        let preview_off = (total_main - tiff_at) as u32;
        // The first: the file (offset 0); the second: the preview.
        tiff.extend([0; 4]);
        tiff.extend((total_main as u32).to_be_bytes());
        tiff.extend([0; 8]);
        tiff.extend([0; 4]);
        tiff.extend((preview.len() as u32).to_be_bytes());
        tiff.extend(preview_off.to_be_bytes());
        tiff.extend([0; 4]);
        let mut seg = b"MPF\0".to_vec();
        seg.extend(tiff);
        assert_eq!(seg.len(), seg_len);
        let mut out = main[..2].to_vec();
        out.extend([0xFF, 0xE2]);
        out.extend(((seg.len() + 2) as u16).to_be_bytes());
        out.extend(seg);
        out.extend(&main[2..]);
        out.extend(preview);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_jpeg(w: u32, h: u32) -> Vec<u8> {
        let rgba = (0..w * h).flat_map(|i| [(i * 9) as u8, (i * 31) as u8, 200, 255]).collect();
        let p = crate::Picture { width: w, height: h, frames: vec![crate::Frame { delay_ms: 0, rgba }] };
        crate::jpeg_bytes(&p, 80).unwrap()
    }

    #[test]
    fn the_exif_thumbnail_and_an_mpf_preview_are_found() {
        let (main, small, mid) = (tiny_jpeg(64, 32), tiny_jpeg(16, 8), tiny_jpeg(32, 16));
        let thumbed = made::with_thumbnail(&main, &small);
        assert_eq!(embedded(&thumbed), vec![&small[..]]);
        let both = made::with_mpf(&thumbed, &mid);
        let found = embedded(&both);
        assert_eq!(found.len(), 2);
        assert!(found.contains(&&small[..]) && found.contains(&&mid[..]));
    }

    #[test]
    fn a_plain_jpeg_has_none_and_garbage_finds_none() {
        assert!(embedded(&tiny_jpeg(16, 8)).is_empty());
        assert!(embedded(b"").is_empty());
        assert!(embedded(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]).is_empty());
    }
}
