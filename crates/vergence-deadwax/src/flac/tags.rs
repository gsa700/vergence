//! Vorbis comments, read and replaced.
//!
//! Replacing the comments copies the audio frames after the last metadata
//! block unchanged. A picture already in the file is kept as the bytes it
//! was. A front cover can be put in, which replaces only a front that was
//! there. An ID3v2 tag in front of `fLaC` is dropped, which is what writing
//! a track's tags does.

use std::collections::HashMap;

use crate::library::Tag;

const STREAMINFO: u8 = 0;
const PADDING: u8 = 1;
const VORBIS_COMMENT: u8 = 4;
const PICTURE: u8 = 6;
const GROW_PADDING: i64 = 4096;

type Fields = Vec<(String, Vec<String>)>;

struct FlacMeta {
    flac_start: usize,
    metadata_end: usize,
    streaminfo: Vec<u8>,
    kept: Vec<(u8, Vec<u8>)>,
    pictures: Vec<Vec<u8>>,
    vendor: String,
    fields: Fields,
}

/// Every comment, keys upper-cased, in the order each key first appears. A
/// repeated key is one entry per value.
pub fn read_tags(flac: &[u8]) -> Result<Vec<Tag>, String> {
    let meta = parse(flac)?;
    let mut tags = Vec::new();
    for (key, values) in meta.fields {
        for value in values {
            tags.push(Tag::new(key.clone(), value));
        }
    }
    Ok(tags)
}

/// The same comments, read from the start of a file. Stops at the last
/// metadata block, so the audio frames are never read. A metadata run longer
/// than 64 MB is refused.
pub fn read_tags_from(reader: &mut impl std::io::Read) -> Result<Vec<Tag>, String> {
    const CAP: usize = 64 * 1024 * 1024;
    let mut buf = Vec::new();
    read_n(reader, &mut buf, 10, CAP)?;
    let flac_start = id3_end(&buf);
    if flac_start > CAP {
        return Err("The metadata is larger than 64 MB.".into());
    }
    if flac_start > buf.len() {
        let need = flac_start - buf.len();
        read_n(reader, &mut buf, need, CAP)?;
    }
    if buf.len() < flac_start + 4 {
        let need = flac_start + 4 - buf.len();
        read_n(reader, &mut buf, need, CAP)?;
    }
    if buf.get(flac_start..flac_start + 4) != Some(b"fLaC") {
        return Err("Not a FLAC stream.".into());
    }
    let mut at = flac_start + 4;
    let mut last = false;
    while !last {
        if buf.len() < at + 4 {
            let need = at + 4 - buf.len();
            read_n(reader, &mut buf, need, CAP)?;
        }
        let kind = buf[at] & 0x7f;
        last = buf[at] & 0x80 != 0;
        if kind == 127 {
            return Err("A metadata block runs past the end.".into());
        }
        let size = (usize::from(buf[at + 1]) << 16) | (usize::from(buf[at + 2]) << 8) | usize::from(buf[at + 3]);
        let body_end =
            at.checked_add(4).and_then(|header| header.checked_add(size)).ok_or("The metadata ends early.")?;
        if body_end > CAP {
            return Err("The metadata is larger than 64 MB.".into());
        }
        if buf.len() < body_end {
            let need = body_end - buf.len();
            read_n(reader, &mut buf, need, CAP)?;
        }
        at = body_end;
    }
    read_tags(&buf)
}

fn read_n(reader: &mut impl std::io::Read, buf: &mut Vec<u8>, n: usize, cap: usize) -> Result<(), String> {
    if n == 0 {
        return Ok(());
    }
    if buf.len().saturating_add(n) > cap {
        return Err("The metadata is larger than 64 MB.".into());
    }
    let start = buf.len();
    buf.resize(start + n, 0);
    reader.read_exact(&mut buf[start..]).map_err(|_| "The metadata ends early.".to_string())
}

/// Replaces every Vorbis comment with `tags`. Repeated keys become several
/// values of one field. Blank values are dropped. The frames after the
/// metadata are the same bytes.
pub fn write_tags(flac: &[u8], tags: &[Tag]) -> Result<Vec<u8>, String> {
    let meta = parse(flac)?;
    render(flac, &meta, &group_tags(tags))
}

/// The largest picture a FLAC can hold. A metadata block is at most 16 MB, and
/// the picture's own fields take 42 bytes of it.
pub const MAX_PICTURE: usize = 0x00FF_FFFF - 42;

const FRONT_COVER: u32 = 3;

/// Puts `image` in as the front cover, byte for byte, ahead of the pictures
/// the file already had. An earlier front is replaced and any other picture
/// is kept. The comments and the frames are not changed. The size and depth
/// fields stay 0, which the format allows for a picture nobody measured.
pub fn embed_front(flac: &[u8], image: &[u8]) -> Result<Vec<u8>, String> {
    if image.len() > MAX_PICTURE {
        return Err("The cover is too large for a FLAC (over 16 MB).".into());
    }
    let mut meta = parse(flac)?;
    meta.pictures.retain(|picture| picture_type(picture) != Some(FRONT_COVER));
    meta.pictures.insert(0, front_block(image));
    render(flac, &meta, &meta.fields)
}

fn front_block(image: &[u8]) -> Vec<u8> {
    let mime: &[u8] = if image.starts_with(b"\x89PNG\r\n\x1a\n") { b"image/png" } else { b"image/jpeg" };
    let mut block = Vec::with_capacity(image.len() + 42);
    block.extend_from_slice(&FRONT_COVER.to_be_bytes());
    block.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    block.extend_from_slice(mime);
    // No description, then width, height, depth and palette size.
    block.extend_from_slice(&[0u8; 20]);
    block.extend_from_slice(&(image.len() as u32).to_be_bytes());
    block.extend_from_slice(image);
    block
}

/// Whether any picture block is a front cover.
///
/// The type is the first four bytes of the block, and 3 is the front cover.
/// A file that cannot be read counts as having none, so a check can say the
/// cover is missing.
pub fn has_front_cover(flac: &[u8]) -> bool {
    let Ok(meta) = parse(flac) else {
        return false;
    };
    meta.pictures.iter().any(|picture| picture_type(picture) == Some(FRONT_COVER))
}

fn picture_type(block: &[u8]) -> Option<u32> {
    let bytes = block.get(..4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn parse(data: &[u8]) -> Result<FlacMeta, String> {
    let flac_start = id3_end(data);
    if data.get(flac_start..flac_start.saturating_add(4)) != Some(b"fLaC") {
        return Err("Not a FLAC stream.".into());
    }
    let mut at = flac_start + 4;
    let mut blocks = Vec::new();
    let mut last = false;
    while !last {
        let header_end = at.checked_add(4).filter(|end| *end <= data.len()).ok_or("The metadata ends early.")?;
        let kind = data[at] & 0x7f;
        last = data[at] & 0x80 != 0;
        let size = (usize::from(data[at + 1]) << 16) | (usize::from(data[at + 2]) << 8) | usize::from(data[at + 3]);
        at = header_end;
        let Some(body_end) = at.checked_add(size).filter(|end| *end <= data.len()).filter(|_| kind != 127) else {
            return Err("A metadata block runs past the end.".into());
        };
        blocks.push((kind, data[at..body_end].to_vec()));
        at = body_end;
    }
    if blocks.first().is_none_or(|block| block.0 != STREAMINFO) {
        return Err("STREAMINFO is not the first block.".into());
    }

    let mut vendor = String::new();
    let mut fields = Vec::new();
    let mut comment_read = false;
    let mut kept = Vec::new();
    let mut pictures = Vec::new();
    let streaminfo = blocks[0].1.clone();
    for (index, (kind, block)) in blocks.iter().enumerate() {
        if index == 0 {
            continue;
        }
        match *kind {
            STREAMINFO | PADDING => {}
            VORBIS_COMMENT => {
                if !comment_read && !block.is_empty() {
                    let parsed = parse_comment(block)?;
                    vendor = parsed.0;
                    fields = parsed.1;
                    comment_read = true;
                }
            }
            PICTURE => {
                if !block.is_empty() {
                    pictures.push(block.clone());
                }
            }
            _ => kept.push((*kind, block.clone())),
        }
    }
    Ok(FlacMeta { flac_start, metadata_end: at, streaminfo, kept, pictures, vendor, fields })
}

fn id3_end(data: &[u8]) -> usize {
    if data.len() < 10 || data[0] != b'I' || data[1] != b'D' || data[2] != b'3' {
        return 0;
    }
    let size = (usize::from(data[6] & 0x7f) << 21)
        | (usize::from(data[7] & 0x7f) << 14)
        | (usize::from(data[8] & 0x7f) << 7)
        | usize::from(data[9] & 0x7f);
    10 + size + if data[5] & 0x10 != 0 { 10 } else { 0 }
}

fn parse_comment(data: &[u8]) -> Result<(String, Fields), String> {
    let mut at = 0usize;
    let vendor_len = read_u32(data, &mut at)?;
    let vendor = take_str(data, &mut at, vendor_len)?;
    let count = read_u32(data, &mut at)?;
    if u64::from(count) * 4 > (data.len() - at) as u64 {
        return Err("The Vorbis comment ends early.".into());
    }
    // A walk of the list per key grows with the square of the number of keys.
    // One file can carry a very large comment block, and a library scan reads
    // one file per album.
    let mut fields = Fields::new();
    let mut index: HashMap<String, usize> = HashMap::with_capacity(count as usize);
    for _ in 0..count {
        let len = read_u32(data, &mut at)?;
        let comment = take_str(data, &mut at, len)?;
        let Some((key, value)) = comment.split_once('=') else { continue };
        let key = key.to_uppercase();
        if let Some(&existing) = index.get(&key) {
            fields[existing].1.push(value.to_string());
        } else if !value.trim().is_empty() {
            index.insert(key.clone(), fields.len());
            fields.push((key, vec![value.to_string()]));
        }
    }
    Ok((vendor, fields))
}

fn read_u32(data: &[u8], at: &mut usize) -> Result<u32, String> {
    let end = at.checked_add(4).filter(|end| *end <= data.len()).ok_or("The Vorbis comment ends early.")?;
    let mut buf = [0u8; 4];
    buf.copy_from_slice(&data[*at..end]);
    *at = end;
    Ok(u32::from_le_bytes(buf))
}

/// The field as text. A byte sequence that is not UTF-8 becomes U+FFFD, so an
/// old file whose comments were written as Latin-1 can still be read, and a
/// retag, which throws those comments away, can still be written.
fn take_str(data: &[u8], at: &mut usize, len: u32) -> Result<String, String> {
    let len = len as usize;
    let end =
        at.checked_add(len).filter(|end| *end <= data.len()).ok_or("A Vorbis comment field runs past the block.")?;
    let text = String::from_utf8_lossy(&data[*at..end]).into_owned();
    *at = end;
    Ok(text)
}

/// Groups by the key as it was written, then stores the upper-case key. A
/// later group whose upper-case key collides replaces the earlier one. A value
/// that is blank after trimming is left out. Each key is found by an index: a
/// walk of the list per key grows with the square of the number of keys.
fn group_tags(tags: &[Tag]) -> Fields {
    let mut groups: Fields = Vec::new();
    let mut grouped: HashMap<String, usize> = HashMap::with_capacity(tags.len());
    for tag in tags {
        if let Some(&at) = grouped.get(&tag.key) {
            groups[at].1.push(tag.value.clone());
        } else {
            grouped.insert(tag.key.clone(), groups.len());
            groups.push((tag.key.clone(), vec![tag.value.clone()]));
        }
    }
    let mut fields = Fields::new();
    let mut placed: HashMap<String, usize> = HashMap::with_capacity(groups.len());
    for (key, values) in groups {
        let key = key.to_uppercase();
        let kept: Vec<String> = values.into_iter().filter(|value| !value.trim().is_empty()).collect();
        if let Some(&at) = placed.get(&key) {
            if kept.is_empty() {
                fields.remove(at);
                placed.clear();
                for (i, (existing, _)) in fields.iter().enumerate() {
                    placed.insert(existing.clone(), i);
                }
            } else {
                fields[at].1 = kept;
            }
        } else if !kept.is_empty() {
            placed.insert(key.clone(), fields.len());
            fields.push((key, kept));
        }
    }
    fields
}

fn render(source: &[u8], meta: &FlacMeta, fields: &[(String, Vec<String>)]) -> Result<Vec<u8>, String> {
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    blocks.push((STREAMINFO, meta.streaminfo.clone()));
    blocks.extend(meta.kept.iter().cloned());
    blocks.push((VORBIS_COMMENT, render_comment(&meta.vendor, fields)?));
    for picture in &meta.pictures {
        blocks.push((PICTURE, picture.clone()));
    }
    let old_space = i64::try_from(meta.metadata_end.saturating_sub(meta.flac_start.saturating_add(4))).unwrap_or(0);
    let mut used = 0i64;
    for (_, data) in &blocks {
        used += 4 + i64::try_from(data.len()).unwrap_or(i64::MAX);
    }
    let mut padding = old_space - 4 - used;
    if padding < 0 {
        padding = GROW_PADDING;
    }
    if padding > 0 {
        let n = usize::try_from(padding).map_err(|_| "The padding does not fit in one block.".to_string())?;
        blocks.push((PADDING, vec![0u8; n]));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    let last = blocks.len() - 1;
    for (i, (kind, data)) in blocks.iter().enumerate() {
        let n = block_len(data.len())?;
        out.push(kind | if i == last { 0x80 } else { 0 });
        out.extend_from_slice(&n.to_be_bytes()[1..]);
        out.extend_from_slice(data);
    }
    out.extend_from_slice(&source[meta.metadata_end..]);
    Ok(out)
}

fn render_comment(vendor: &str, fields: &[(String, Vec<String>)]) -> Result<Vec<u8>, String> {
    let mut count = 0u32;
    for (_, values) in fields {
        let n = u32::try_from(values.len()).map_err(|_| "Too many Vorbis comments.".to_string())?;
        count = count.checked_add(n).ok_or("Too many Vorbis comments.")?;
    }
    let mut body = Vec::new();
    write_u32(
        &mut body,
        u32::try_from(vendor.len()).map_err(|_| "The vendor string does not fit in one comment block.".to_string())?,
    );
    body.extend_from_slice(vendor.as_bytes());
    write_u32(&mut body, count);
    for (key, values) in fields {
        for value in values {
            let mut line = String::with_capacity(key.len() + 1 + value.len());
            line.push_str(key);
            line.push('=');
            line.push_str(value);
            let bytes = line.as_bytes();
            write_u32(
                &mut body,
                u32::try_from(bytes.len()).map_err(|_| "A Vorbis comment does not fit in one block.".to_string())?,
            );
            body.extend_from_slice(bytes);
        }
    }
    if body.len() > 0x00FF_FFFF {
        return Err("A metadata block is too large for FLAC (over 16 MB).".into());
    }
    Ok(body)
}

fn block_len(n: usize) -> Result<u32, String> {
    let n = u32::try_from(n).map_err(|_| "A metadata block is too large for FLAC (over 16 MB).".to_string())?;
    if n > 0x00FF_FFFF {
        return Err("A metadata block is too large for FLAC (over 16 MB).".into());
    }
    Ok(n)
}

fn write_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flac::{decode_pcm, encode};

    fn sample_tags() -> Vec<Tag> {
        vec![
            Tag::new("ALBUMARTIST", "AC/DC"),
            Tag::new("TITLE", "Back in Black"),
            Tag::new("DATE", "2003-02-18"),
            Tag::new("PERFORMER", "Angus Young"),
            Tag::new("PERFORMER", "Brian Johnson"),
            Tag::new("TITLE_NOTE", "Crücial Crüe – ’"),
        ]
    }

    #[test]
    fn tags_round_trip_and_the_frames_stay() {
        let audio = vec![0u8; 64 * 4];
        let flac = encode(&audio, "Deadwax test").unwrap();
        let tags = sample_tags();
        let once = write_tags(&flac, &tags).unwrap();
        let twice = write_tags(&once, &tags).unwrap();
        let read = read_tags(&twice).unwrap();
        assert_eq!(sorted(&read), sorted(&tags));

        let original = parse(&flac).unwrap();
        let rewritten = parse(&twice).unwrap();
        assert_eq!(&flac[original.metadata_end..], &twice[rewritten.metadata_end..]);
        assert_eq!(rewritten.vendor, "Deadwax test");
        let (pcm, _) = decode_pcm(&twice).unwrap();
        assert_eq!(pcm, audio);
    }

    #[test]
    fn a_front_cover_goes_in_first_and_replaces_only_a_front() {
        let audio = vec![0u8; 64 * 4];
        let flac = write_tags(&encode(&audio, "Deadwax test").unwrap(), &sample_tags()).unwrap();
        assert!(!has_front_cover(&flac));
        let mut with_back = parse(&flac).unwrap();
        let mut back = front_block(b"the back");
        back[3] = 4;
        with_back.pictures.push(back.clone());
        let fields = parse(&flac).unwrap().fields;
        let flac = render(&flac, &with_back, &fields).unwrap();

        let once = embed_front(&flac, b"\xff\xd8\xffone").unwrap();
        let twice = embed_front(&once, b"\xff\xd8\xfftwo").unwrap();
        assert!(has_front_cover(&twice));
        let meta = parse(&twice).unwrap();
        assert_eq!(meta.pictures.len(), 2);
        assert!(meta.pictures[0].ends_with(b"two"));
        assert_eq!(meta.pictures[1], back);
        assert_eq!(meta.pictures[0].len(), 42 + 6);
        assert_eq!(&meta.pictures[0][8..18], b"image/jpeg");
        assert_eq!(read_tags(&twice).unwrap(), read_tags(&flac).unwrap());
        assert_eq!(decode_pcm(&twice).unwrap().0, audio);
        // New tags leave the cover in.
        assert!(has_front_cover(&write_tags(&twice, &sample_tags()).unwrap()));
        assert!(embed_front(&flac, &vec![0u8; MAX_PICTURE + 1]).is_err());
    }

    #[test]
    fn an_id3_prefix_is_dropped() {
        let audio = vec![0u8; 32 * 4];
        let flac = encode(&audio, "Deadwax test").unwrap();
        let mut wrapped = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 0];
        wrapped.extend_from_slice(&flac);
        let tagged = write_tags(&wrapped, &[Tag::new("TITLE", "A")]).unwrap();
        assert!(tagged.starts_with(b"fLaC"));
        let (pcm, _) = decode_pcm(&tagged).unwrap();
        assert_eq!(pcm, audio);
        let original = parse(&flac).unwrap();
        let rewritten = parse(&tagged).unwrap();
        assert_eq!(&flac[original.metadata_end..], &tagged[rewritten.metadata_end..]);
    }

    #[test]
    fn tags_are_read_from_the_metadata_and_the_frames_stay_unread() {
        let encoded = encode(&[0u8; 64], "test").unwrap();
        let tagged = write_tags(&encoded, &[Tag::new("ALBUMARTIST", "AC/DC")]).unwrap();
        let mut bytes = tagged.clone();
        bytes.extend(std::iter::repeat_n(0xA5, 2_000_000));
        let mut watch = HighWater { inner: std::io::Cursor::new(bytes), pos: 0, high: 0 };
        let tags = read_tags_from(&mut watch).unwrap();
        assert!(watch.high <= tagged.len(), "read {} of {}", watch.high, tagged.len());
        assert_eq!(tags.iter().find(|tag| tag.key == "ALBUMARTIST").map(|tag| tag.value.as_str()), Some("AC/DC"));
    }

    struct HighWater<R> {
        inner: R,
        pos: usize,
        high: usize,
    }

    impl<R: std::io::Read> std::io::Read for HighWater<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.pos += n;
            self.high = self.high.max(self.pos);
            Ok(n)
        }
    }

    #[test]
    fn a_block_of_type_127_is_refused() {
        let flac = encode(&[0u8; 16], "Deadwax test").unwrap();
        let mut bad = flac.clone();
        let meta = parse(&flac).unwrap();
        // The second block header is the comment. Its type byte is the first of that header.
        let comment_at = 8 + meta.streaminfo.len();
        bad[comment_at] = 0xff;
        let err = read_tags(&bad).unwrap_err();
        assert!(err.contains("metadata block"), "{err}");
    }

    #[test]
    fn a_comment_that_is_not_utf8_is_read() {
        let mut flac = encode(&[0u8; 16], "Deadwax test").unwrap();
        let at = flac.windows(12).position(|window| window == b"Deadwax test").unwrap();
        flac[at] = 0xff;
        let meta = parse(&flac).unwrap();
        assert_eq!(meta.vendor, "\u{FFFD}eadwax test");
        let tagged = write_tags(&flac, &[Tag::new("TITLE", "A")]).unwrap();
        assert_eq!(read_tags(&tagged).unwrap(), vec![Tag::new("TITLE", "A")]);
        let rewritten = parse(&tagged).unwrap();
        assert_eq!(&flac[meta.metadata_end..], &tagged[rewritten.metadata_end..]);

        let (_, fields) = parse_comment(&comment_block(b"v", &[b"TITLE=\xe9"])).unwrap();
        assert_eq!(fields, vec![("TITLE".into(), vec!["\u{FFFD}".into()])]);
    }

    #[test]
    fn a_blank_first_value_is_dropped_and_a_later_one_kept() {
        let block = comment_block(b"v", &[b"TITLE=  ", b"TITLE=A", b"TITLE="]);
        let (_, fields) = parse_comment(&block).unwrap();
        assert_eq!(fields, vec![("TITLE".into(), vec!["A".into(), String::new()])]);
    }

    #[test]
    fn a_later_spelling_replaces_the_key_and_a_blank_one_removes_it() {
        assert_eq!(
            group_tags(&[
                Tag::new("Title", "A"),
                Tag::new("Title", " "),
                Tag::new("ARTIST", "X"),
                Tag::new("title", "B")
            ]),
            vec![("TITLE".into(), vec!["B".into()]), ("ARTIST".into(), vec!["X".into()])]
        );
        // The blank spelling removes TITLE, and the index has to find ARTIST
        // at its new place or the last value lands on the wrong key.
        assert_eq!(
            group_tags(&[
                Tag::new("Title", "A"),
                Tag::new("ARTIST", "X"),
                Tag::new("title", "  "),
                Tag::new("Artist", "Y"),
            ]),
            vec![("ARTIST".into(), vec!["Y".into()])]
        );
    }

    #[test]
    fn many_keys_are_found_without_a_long_walk() {
        const N: usize = 50_000;
        let mut block = Vec::new();
        let vendor = b"Deadwax test";
        block.extend_from_slice(&(u32::try_from(vendor.len()).unwrap()).to_le_bytes());
        block.extend_from_slice(vendor);
        block.extend_from_slice(&(u32::try_from(N + 1).unwrap()).to_le_bytes());
        for i in 0..N {
            let line = format!("K{i:05}=v");
            block.extend_from_slice(&(u32::try_from(line.len()).unwrap()).to_le_bytes());
            block.extend_from_slice(line.as_bytes());
        }
        let again = b"K00000=v2";
        block.extend_from_slice(&(u32::try_from(again.len()).unwrap()).to_le_bytes());
        block.extend_from_slice(again);

        let started = std::time::Instant::now();
        let (read_vendor, fields) = parse_comment(&block).unwrap();
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "read took {:?}", started.elapsed());
        assert_eq!(read_vendor, "Deadwax test");
        assert_eq!(fields.len(), N);
        assert_eq!(fields[0].0, "K00000");
        assert_eq!(fields[0].1, ["v", "v2"]);
        assert_eq!(fields[N - 1].0, format!("K{:05}", N - 1));

        let tags: Vec<Tag> =
            (0..N).map(|i| Tag::new(format!("K{i:05}"), "v")).chain([Tag::new("K00000", "v2")]).collect();
        let started = std::time::Instant::now();
        let grouped = group_tags(&tags);
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "group took {:?}", started.elapsed());
        assert_eq!(grouped.len(), N);
        assert_eq!(grouped[0].1, ["v", "v2"]);
        assert_eq!(grouped[N - 1].0, format!("K{:05}", N - 1));
    }

    fn comment_block(vendor: &[u8], comments: &[&[u8]]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&(u32::try_from(vendor.len()).unwrap()).to_le_bytes());
        body.extend_from_slice(vendor);
        body.extend_from_slice(&(u32::try_from(comments.len()).unwrap()).to_le_bytes());
        for comment in comments {
            body.extend_from_slice(&(u32::try_from(comment.len()).unwrap()).to_le_bytes());
            body.extend_from_slice(comment);
        }
        body
    }

    fn sorted(tags: &[Tag]) -> Vec<String> {
        let mut lines: Vec<String> = tags.iter().map(|tag| format!("{}={}", tag.key, tag.value)).collect();
        lines.sort();
        lines
    }
}
