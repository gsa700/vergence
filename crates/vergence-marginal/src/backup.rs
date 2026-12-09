//! What Undo needs of a file, kept small: the Avalonia Marginal's backup.
//!
//! A write changes only what is before and after a file's audio, and proves
//! the audio the same, so a backup is those two parts of the original (its
//! head and tail) and the hashes of the whole and of its audio. Undo puts the
//! old head and tail around the file's audio as it is then, and the result
//! must hash as the original did.
//!
//! Pictures the write left as they were are cut out of the head and tail
//! (an album's covers made most of a backup), and only where each sat is
//! kept, with its hash; Undo takes their bytes back from the file. A picture
//! changed since, like audio changed since, means that file cannot be undone.
//!
//! These are kept as they are, not compressed: the Avalonia Marginal reads a
//! head or tail without ".gz" the same, so the format is its own.

use crate::hex_sha256;

/// Pictures under this size are kept in the backup as they are.
pub const LEAVE_OUT_FROM: usize = 1024;

/// One picture cut out: from the head or the tail, at what offset of the
/// original bytes, how long, and its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub tail: bool,
    pub offset: usize,
    pub len: usize,
    pub sha256: String,
}

/// `bytes` with every place one of `kept` appears cut out, each cut recorded
/// (in `cuts`, by ascending offset).
pub fn leave_out(bytes: &[u8], tail: bool, kept: &[Vec<u8>], cuts: &mut Vec<Cut>) -> Vec<u8> {
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for picture in kept.iter().filter(|p| p.len() >= LEAVE_OUT_FROM) {
        let sha = hex_sha256(picture);
        if !seen.insert(sha.clone()) {
            continue;
        }
        let mut at = 0;
        while let Some(i) = find(&bytes[at..], picture) {
            let offset = at + i;
            if !found.iter().any(|(o, n, _)| offset < o + n && *o < offset + picture.len()) {
                found.push((offset, picture.len(), sha.clone()));
            }
            at = offset + picture.len();
        }
    }
    if found.is_empty() {
        return bytes.to_vec();
    }
    found.sort();
    let mut rest = Vec::with_capacity(bytes.len());
    let mut from = 0;
    for (offset, len, sha256) in found {
        rest.extend_from_slice(&bytes[from..offset]);
        from = offset + len;
        cuts.push(Cut { tail, offset, len, sha256 });
    }
    rest.extend_from_slice(&bytes[from..]);
    rest
}

/// The head or tail with its cut pictures back in place, from `now` (the
/// file's pictures as they are). An error when one is no longer there.
pub fn put_back(stored: &[u8], tail: bool, cuts: &[Cut], now: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let damaged = || "the backup's picture list is damaged".to_string();
    let mut mine: Vec<&Cut> = cuts.iter().filter(|c| c.tail == tail).collect();
    mine.sort_by_key(|c| c.offset);
    let mut out = Vec::with_capacity(stored.len() + mine.iter().map(|c| c.len).sum::<usize>());
    let mut from = 0;
    for c in mine {
        let take = c.offset.checked_sub(out.len()).ok_or_else(damaged)?;
        out.extend_from_slice(stored.get(from..from + take).ok_or_else(damaged)?);
        from += take;
        let picture = now
            .iter()
            .find(|p| p.len() == c.len && hex_sha256(p) == c.sha256)
            .ok_or("its pictures have changed since the write, so there is nothing to go back to")?;
        out.extend_from_slice(picture);
    }
    out.extend_from_slice(stored.get(from..).ok_or_else(damaged)?);
    Ok(out)
}

/// The cuts as a .pics file's lines: `head|tail <tab> offset <tab> length <tab> sha256`.
pub fn cuts_text(cuts: &[Cut]) -> String {
    cuts.iter()
        .map(|c| format!("{}\t{}\t{}\t{}\n", if c.tail { "tail" } else { "head" }, c.offset, c.len, c.sha256))
        .collect()
}

/// A .pics file read back, every line checked: one that does not parse
/// means the list is not used at all.
pub fn parse_cuts(text: &str) -> Result<Vec<Cut>, String> {
    let damaged = || "the backup's picture list is damaged".to_string();
    let mut cuts = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let p: Vec<&str> = line.split('\t').collect();
        let [place, offset, len, sha] = p[..] else { return Err(damaged()) };
        let tail = match place {
            "head" => false,
            "tail" => true,
            _ => return Err(damaged()),
        };
        let offset: usize = offset.parse().map_err(|_| damaged())?;
        let len: usize = len.parse().map_err(|_| damaged())?;
        if len < LEAVE_OUT_FROM || !is_hash(sha) {
            return Err(damaged());
        }
        cuts.push(Cut { tail, offset, len, sha256: sha.into() });
    }
    Ok(cuts)
}

pub fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_cut_out_come_back_in_their_places() {
        let pic = vec![7u8; 2000];
        let small = vec![9u8; 10];
        let mut bytes = b"front".to_vec();
        bytes.extend_from_slice(&pic);
        bytes.extend_from_slice(b"middle");
        bytes.extend_from_slice(&small);
        bytes.extend_from_slice(&pic);
        bytes.extend_from_slice(b"end");
        let mut cuts = Vec::new();
        let kept = vec![pic.clone(), small.clone()];
        let stored = leave_out(&bytes, false, &kept, &mut cuts);
        assert_eq!(cuts.len(), 2, "both copies of the large one, not the small one");
        assert_eq!(stored.len(), bytes.len() - 4000);
        let cuts = parse_cuts(&cuts_text(&cuts)).unwrap();
        assert_eq!(put_back(&stored, false, &cuts, &kept).unwrap(), bytes);
        // Gone from the file since: nothing to go back to.
        assert!(put_back(&stored, false, &cuts, &[small]).is_err());
    }

    #[test]
    fn a_damaged_picture_list_is_refused() {
        assert!(parse_cuts("head\t1\t2000\tnothex").is_err());
        assert!(parse_cuts("side\t1\t2000\t".to_string().as_str()).is_err());
        assert!(parse_cuts(&format!("head\t1\t10\t{}", "A".repeat(64))).is_err());
        assert!(parse_cuts(&format!("tail\t1\t2000\t{}\n", "A".repeat(64))).is_ok());
    }
}
