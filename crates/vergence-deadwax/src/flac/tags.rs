//! Vorbis comments, read and replaced.
//!
//! Replacing the comments copies the audio frames after the last metadata
//! block unchanged. A picture already in the file is kept as the bytes it
//! was. This does not add one: cover art stays beside the files. An ID3v2
//! tag in front of `fLaC` is dropped, which is what writing a track's tags
//! does.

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

/// Replaces every Vorbis comment with `tags`. Repeated keys become several
/// values of one field. Blank values are dropped. The frames after the
/// metadata are the same bytes.
pub fn write_tags(flac: &[u8], tags: &[Tag]) -> Result<Vec<u8>, String> {
    let meta = parse(flac)?;
    render(flac, &meta, &group_tags(tags))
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
    let vendor = take_str(data, &mut at, vendor_len)?.to_string();
    let count = read_u32(data, &mut at)?;
    if u64::from(count) * 4 > (data.len() - at) as u64 {
        return Err("The Vorbis comment ends early.".into());
    }
    let mut fields = Fields::new();
    for _ in 0..count {
        let len = read_u32(data, &mut at)?;
        let comment = take_str(data, &mut at, len)?;
        let Some((key, value)) = comment.split_once('=') else { continue };
        let key = key.to_uppercase();
        if let Some((_, values)) = fields.iter_mut().find(|(existing, _)| existing == &key) {
            values.push(value.to_string());
        } else if !value.trim().is_empty() {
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

fn take_str<'a>(data: &'a [u8], at: &mut usize, len: u32) -> Result<&'a str, String> {
    let len = len as usize;
    let end =
        at.checked_add(len).filter(|end| *end <= data.len()).ok_or("A Vorbis comment field runs past the block.")?;
    let text = std::str::from_utf8(&data[*at..end]).map_err(|_| "A Vorbis comment is not UTF-8.".to_string())?;
    *at = end;
    Ok(text)
}

/// Groups by the key as it was written, then stores the upper-case key. A
/// later group whose upper-case key collides replaces the earlier one. A value
/// that is blank after trimming is left out.
fn group_tags(tags: &[Tag]) -> Fields {
    let mut groups: Fields = Vec::new();
    for tag in tags {
        if let Some((_, values)) = groups.iter_mut().find(|(key, _)| key == &tag.key) {
            values.push(tag.value.clone());
        } else {
            groups.push((tag.key.clone(), vec![tag.value.clone()]));
        }
    }
    let mut fields = Fields::new();
    for (key, values) in groups {
        let key = key.to_uppercase();
        let kept: Vec<String> = values.into_iter().filter(|value| !value.trim().is_empty()).collect();
        if let Some(at) = fields.iter().position(|(existing, _)| existing == &key) {
            if kept.is_empty() {
                fields.remove(at);
            } else {
                fields[at].1 = kept;
            }
        } else if !kept.is_empty() {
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
    fn a_comment_that_is_not_utf8_is_refused() {
        let mut flac = encode(&[0u8; 16], "Deadwax test").unwrap();
        let at = flac.windows(12).position(|window| window == b"Deadwax test").unwrap();
        flac[at] = 0xff;
        let err = read_tags(&flac).unwrap_err();
        assert!(err.contains("UTF-8"), "{err}");
    }

    fn sorted(tags: &[Tag]) -> Vec<String> {
        let mut lines: Vec<String> = tags.iter().map(|tag| format!("{}={}", tag.key, tag.value)).collect();
        lines.sort();
        lines
    }
}
