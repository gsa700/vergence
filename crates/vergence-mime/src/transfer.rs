//! The two transfer encodings undone: base64 and quoted-printable.
//!
//! Both read whatever they are given: what is not of the encoding is passed
//! over (base64) or kept as it stands (quoted-printable), as mail programs
//! do, and the answer is never longer than `most` bytes.

fn six(b: u8) -> Option<u32> {
    Some(match b {
        b'A'..=b'Z' => b - b'A',
        b'a'..=b'z' => b - b'a' + 26,
        b'0'..=b'9' => b - b'0' + 52,
        b'+' | b'-' => 62,
        b'/' | b'_' => 63,
        _ => return None,
    } as u32)
}

/// Base64, the standard alphabet and the one for addresses both. Line ends
/// and anything else outside the alphabet are passed over; padding ends it.
pub(crate) fn base64(data: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity((data.len() / 4 * 3).min(most));
    let (mut bits, mut have) = (0u32, 0u32);
    for b in data {
        if *b == b'=' {
            break;
        }
        let Some(v) = six(*b) else { continue };
        bits = bits << 6 | v;
        have += 6;
        if have >= 8 {
            have -= 8;
            if out.len() >= most {
                break;
            }
            out.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    out
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// Quoted-printable. `header`: the form inside an encoded word, where an
/// underscore is a space and there are no lines.
pub(crate) fn quoted_printable(data: &[u8], header: bool, most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len().min(most));
    let mut i = 0;
    while i < data.len() && out.len() < most {
        let b = data[i];
        i += 1;
        if b == b'_' && header {
            out.push(b' ');
        } else if b != b'=' {
            out.push(b);
        } else if let (Some(h), Some(l)) = (data.get(i).copied().and_then(hex), data.get(i + 1).copied().and_then(hex))
        {
            out.push(h << 4 | l);
            i += 2;
        } else {
            // A line that goes on: "=" then spaces, if any, and the line end.
            let mut j = i;
            while matches!(data.get(j), Some(b' ' | b'\t')) {
                j += 1;
            }
            match (data.get(j), data.get(j + 1)) {
                (Some(b'\r'), Some(b'\n')) => i = j + 2,
                (Some(b'\n'), _) => i = j + 1,
                (None, _) => i = j,
                // Not of the encoding: kept as it stands.
                _ => out.push(b'='),
            }
        }
    }
    out
}
