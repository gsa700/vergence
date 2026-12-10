//! An M4A's iTunes tags (moov/udta/meta/ilst), edited as the Avalonia
//! Marginal's TagWriter edits them (by way of TagLib#).
//!
//! Only the ilst changes, and the boxes that hold it grow or shrink with it.
//! Where moov comes before the audio (mdat), its change in size would move
//! the audio: a `free` box right after moov takes it up when it can (iTunes
//! leaves hundreds of KB there for this), and otherwise every chunk offset
//! (stco, co64) is moved by as much, so each still points at its frame.
//! Every other box is copied as it was.
//!
//! Refused: a fragmented file (moof), more than one moov or mdat, and boxes
//! whose sizes do not add up.

use std::ops::Range;

use crate::Field;
use crate::change::{Change, Op};
use crate::fields::{COMPILATION, DISC, TRACK};
use crate::flac;

pub type Error = String;

const ITUNES: &str = "com.apple.iTunes";
/// Boxes that only hold other boxes, on the way to the chunk offsets.
const CONTAINERS: [&[u8; 4]; 6] = [b"trak", b"mdia", b"minf", b"stbl", b"edts", b"dinf"];

/// A box: its type, and where it is (whole, and its body) in the bytes it was found in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bx {
    pub kind: [u8; 4],
    pub start: usize,
    pub body: usize,
    pub end: usize,
}

fn be32(d: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(d[at..at + 4].try_into().unwrap())
}

/// The boxes laid end to end in `d[from..to]`.
pub fn boxes(d: &[u8], from: usize, to: usize) -> Result<Vec<Bx>, Error> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        if to - at < 8 {
            return Err("a box is cut short".into());
        }
        let size = be32(d, at) as u64;
        let kind: [u8; 4] = d[at + 4..at + 8].try_into().unwrap();
        let (size, header) = match size {
            0 => ((to - at) as u64, 8),
            1 => {
                let big = d.get(at + 8..at + 16).ok_or("a box is cut short")?;
                (u64::from_be_bytes(big.try_into().unwrap()), 16)
            }
            n => (n, 8),
        };
        if size < header as u64 || at as u64 + size > to as u64 {
            return Err(format!("a {} box's size does not fit", String::from_utf8_lossy(&kind)));
        }
        let end = at + size as usize;
        out.push(Bx { kind, start: at, body: at + header, end });
        at = end;
    }
    Ok(out)
}

fn child(d: &[u8], parent: Bx, kind: &[u8; 4]) -> Result<Option<Bx>, Error> {
    Ok(boxes(d, parent.body, parent.end)?.into_iter().find(|b| &b.kind == kind))
}

/// A box of `kind` around `body`.
fn make(kind: &[u8; 4], body: &[u8]) -> Result<Vec<u8>, Error> {
    let n = 8 + body.len();
    let n32 = u32::try_from(n).map_err(|_| "a box would be larger than 4 GB".to_string())?;
    let mut out = Vec::with_capacity(n);
    out.extend_from_slice(&n32.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    Ok(out)
}

/// Where meta's children begin: after its version and flags (as ISO and
/// iTunes write it), or at once (as QuickTime does).
fn meta_children(d: &[u8], meta: Bx) -> usize {
    if d.get(meta.body + 4..meta.body + 8) == Some(b"hdlr") { meta.body } else { meta.body + 4 }
}

#[derive(Debug, Clone)]
pub struct M4a {
    pub data: Vec<u8>,
    pub top: Vec<Bx>,
    pub moov: Bx,
    pub mdat: Bx,
    pub udta: Option<Bx>,
    pub meta: Option<Bx>,
    pub ilst: Option<Bx>,
}

/// One ilst item: its type and its whole box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: [u8; 4],
    pub bytes: Vec<u8>,
}

/// A data box in an item: its type code, locale and value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Data {
    pub code: u32,
    pub value: Vec<u8>,
}

impl M4a {
    pub fn parse(data: &[u8]) -> Result<M4a, Error> {
        if data.get(4..8) != Some(b"ftyp") {
            return Err("not an MP4 file".into());
        }
        let top = boxes(data, 0, data.len())?;
        let one = |kind: &[u8; 4], what: &str| -> Result<Bx, Error> {
            let mut found = top.iter().filter(|b| &b.kind == kind);
            match (found.next(), found.next()) {
                (Some(b), None) => Ok(*b),
                (None, _) => Err(format!("it has no {what}")),
                _ => Err(format!("it has more than one {what}, which Marginal does not write")),
            }
        };
        if top.iter().any(|b| &b.kind == b"moof") {
            return Err("it is a fragmented MP4, which Marginal does not write".into());
        }
        let moov = one(b"moov", "movie box (moov)")?;
        let mdat = one(b"mdat", "media data (mdat)")?;
        if mdat.end == mdat.body {
            return Err("it has no audio".into());
        }
        let udta = child(data, moov, b"udta")?;
        let meta = match udta {
            Some(u) => child(data, u, b"meta")?,
            None => None,
        };
        let ilst = match meta {
            Some(m) => boxes(data, meta_children(data, m), m.end)?.into_iter().find(|b| &b.kind == b"ilst"),
            None => None,
        };
        let m = M4a { data: data.to_vec(), top, moov, mdat, udta, meta, ilst };
        for item in m.items()? {
            let b = boxes(&item.bytes, 0, item.bytes.len())?;
            boxes(&item.bytes, b[0].body, b[0].end)?;
        }
        Ok(m)
    }

    /// The audio: the media data's body.
    pub fn audio_range(&self) -> Range<usize> {
        self.mdat.body..self.mdat.end
    }

    pub fn items(&self) -> Result<Vec<Item>, Error> {
        let Some(ilst) = self.ilst else { return Ok(Vec::new()) };
        Ok(boxes(&self.data, ilst.body, ilst.end)?
            .into_iter()
            .map(|b| Item { kind: b.kind, bytes: self.data[b.start..b.end].to_vec() })
            .collect())
    }

    /// Every item as the Raw view shows it.
    pub fn raw(&self) -> Vec<(String, String)> {
        self.items().unwrap_or_default().iter().map(raw_line).collect()
    }

    /// The first value under `key` (any case): "©nam", "----:com.apple.iTunes:LABEL".
    pub fn find(&self, key: &str) -> Option<String> {
        self.raw().into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    pub fn get(&self, field: Field) -> Option<String> {
        self.find(field.mp4).filter(|v| !v.trim().is_empty())
    }

    /// The pictures in covr, as pictures (the first is the cover: MP4 has no
    /// picture types).
    pub fn pictures(&self) -> Vec<flac::Picture> {
        let items = self.items().unwrap_or_default();
        let Some(covr) = items.iter().find(|i| &i.kind == b"covr") else { return Vec::new() };
        datas(&covr.bytes)
            .into_iter()
            .map(|d| flac::Picture {
                kind: 0,
                mime: mime_of(d.code).into(),
                description: Vec::new(),
                width: 0,
                height: 0,
                depth: 0,
                colors: 0,
                data: d.value,
            })
            .collect()
    }
}

fn mime_of(code: u32) -> &'static str {
    match code {
        13 => "image/jpeg",
        14 => "image/png",
        27 => "image/bmp",
        _ => "",
    }
}

/// An item's data boxes.
pub fn datas(item: &[u8]) -> Vec<Data> {
    let Ok(outer) = boxes(item, 0, item.len()) else { return Vec::new() };
    let Ok(children) = boxes(item, outer[0].body, outer[0].end) else { return Vec::new() };
    children
        .into_iter()
        .filter(|b| &b.kind == b"data" && b.end - b.body >= 8)
        .map(|b| Data { code: be32(item, b.body) & 0x00FF_FFFF, value: item[b.body + 8..b.end].to_vec() })
        .collect()
}

/// A freeform item's mean and name (each a full box: version, flags, text).
fn mean_name(item: &[u8]) -> Option<(String, String)> {
    let outer = boxes(item, 0, item.len()).ok()?;
    let children = boxes(item, outer[0].body, outer[0].end).ok()?;
    let text = |kind: &[u8; 4]| {
        children
            .iter()
            .find(|b| &b.kind == kind && b.end - b.body >= 4)
            .map(|b| String::from_utf8_lossy(&item[b.body + 4..b.end]).into_owned())
    };
    Some((text(b"mean")?, text(b"name")?))
}

/// An item's type as text: "©nam" for the bytes A9 'n' 'a' 'm'.
fn kind_text(kind: &[u8; 4]) -> String {
    kind.iter().map(|&b| b as char).collect()
}

/// The bytes of a key's type: "©nam" back to A9 'n' 'a' 'm'.
fn kind_bytes(key: &str) -> Option<[u8; 4]> {
    let b: Vec<u8> = key.chars().map(|c| u8::try_from(c as u32).ok()).collect::<Option<_>>()?;
    b.try_into().ok()
}

pub fn key_of(item: &Item) -> String {
    if &item.kind == b"----"
        && let Some((mean, name)) = mean_name(&item.bytes)
    {
        return format!("----:{mean}:{name}");
    }
    kind_text(&item.kind)
}

fn raw_line(item: &Item) -> (String, String) {
    let values: Vec<String> = datas(&item.bytes)
        .into_iter()
        .map(|d| match (&item.kind, d.code) {
            (b"trkn" | b"disk", 0) if d.value.len() >= 6 => {
                let n = u16::from_be_bytes([d.value[2], d.value[3]]);
                let of = u16::from_be_bytes([d.value[4], d.value[5]]);
                match (n, of) {
                    (0, 0) => String::new(),
                    (n, 0) => n.to_string(),
                    (n, of) => format!("{n}/{of}"),
                }
            }
            (_, 1) => String::from_utf8_lossy(&d.value).into_owned(),
            (_, 2) => String::from_utf16_lossy(
                &d.value.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect::<Vec<_>>(),
            ),
            (_, 21 | 22) if matches!(d.value.len(), 1 | 2 | 4 | 8) => {
                let mut n: i64 = if d.code == 21 && d.value[0] & 0x80 != 0 { -1 } else { 0 };
                for b in &d.value {
                    n = n << 8 | *b as i64;
                }
                n.to_string()
            }
            (_, 13 | 14 | 27) => format!("{} · {} bytes", mime_of(d.code), d.value.len()),
            _ => format!("({} bytes)", d.value.len()),
        })
        .collect();
    (key_of(item), values.join("; "))
}

// ---- editing ------------------------------------------------------------------------

fn data_box(code: u32, value: &[u8]) -> Vec<u8> {
    let mut body = code.to_be_bytes().to_vec();
    body.extend_from_slice(&[0; 4]);
    body.extend_from_slice(value);
    make(b"data", &body).expect("a tag value under 4 GB")
}

fn item(kind: [u8; 4], datas: &[Vec<u8>]) -> Item {
    Item { kind, bytes: make(&kind, &datas.concat()).expect("a tag under 4 GB") }
}

fn freeform(name: &str, value: &str) -> Item {
    let full = |kind: &[u8; 4], text: &str| make(kind, &[&[0u8; 4][..], text.as_bytes()].concat()).unwrap();
    let body = [full(b"mean", ITUNES), full(b"name", name), data_box(1, value.as_bytes())].concat();
    Item { kind: *b"----", bytes: make(b"----", &body).unwrap() }
}

/// `items` without every item `matches` picks; `new` where the first was, or at the end.
fn replace(items: &mut Vec<Item>, matches: impl Fn(&Item) -> bool, new: Option<Item>) {
    let at = items.iter().position(&matches);
    items.retain(|i| !matches(i));
    if let Some(n) = new {
        items.insert(at.unwrap_or(items.len()).min(items.len()), n);
    }
}

fn set_field(items: &mut Vec<Item>, field: Field, to: Option<&str>) -> Result<(), Error> {
    let key = field.mp4;
    if field == TRACK || field == DISC {
        let (n, total) = crate::fields::split_pair(to);
        let num = |s: Option<String>| -> Result<u16, Error> {
            s.map_or(Ok(0), |s| s.parse().map_err(|_| format!("{} must be a number up to 65535 in M4A", field.name)))
        };
        let (n, total) = (num(n)?, num(total)?);
        let kind = kind_bytes(key).unwrap();
        let mut value = vec![0, 0];
        value.extend_from_slice(&n.to_be_bytes());
        value.extend_from_slice(&total.to_be_bytes());
        if field == TRACK {
            value.extend_from_slice(&[0, 0]);
        }
        let new = (n != 0 || total != 0).then(|| item(kind, &[data_box(0, &value)]));
        replace(items, |i| i.kind == kind, new);
        return Ok(());
    }
    if field == COMPILATION {
        let new = to.map(|t| item(*b"cpil", &[data_box(21, &[u8::from(t.trim() == "1")])]));
        replace(items, |i| &i.kind == b"cpil", new);
        return Ok(());
    }
    if let Some(name) = key.strip_prefix("----:com.apple.iTunes:") {
        let new = to.map(|t| freeform(name, t));
        replace(
            items,
            |i| {
                &i.kind == b"----"
                    && mean_name(&i.bytes).is_some_and(|(m, n)| m == ITUNES && n.eq_ignore_ascii_case(name))
            },
            new,
        );
        return Ok(());
    }
    let kind = kind_bytes(key).ok_or_else(|| format!("{} has no MP4 item", field.name))?;
    let new = to.map(|t| item(kind, &[data_box(1, t.as_bytes())]));
    replace(items, |i| i.kind == kind, new);
    Ok(())
}

fn embed_front(items: &mut Vec<Item>, image: &[u8]) -> Result<(), Error> {
    let code = if flac::is_jpeg(image) {
        13
    } else if flac::is_png(image) {
        14
    } else {
        return Err("the new cover is not a JPEG or a PNG".into());
    };
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    let mut replaced = false;
    if let Some(covr) = items.iter().find(|i| &i.kind == b"covr") {
        for d in datas(&covr.bytes) {
            let is_image = flac::Picture {
                kind: 0,
                mime: String::new(),
                description: Vec::new(),
                width: 0,
                height: 0,
                depth: 0,
                colors: 0,
                data: d.value.clone(),
            }
            .is_image();
            if is_image && !replaced {
                replaced = true;
                continue;
            }
            pictures.push(data_box(d.code, &d.value));
        }
    }
    // The new cover first: MP4 has no picture types, and the first is the front.
    pictures.insert(0, data_box(code, image));
    replace(items, |i| &i.kind == b"covr", Some(item(*b"covr", &pictures)));
    Ok(())
}

/// `data` (an M4A) with `changes` made, as new bytes.
pub fn apply(data: &[u8], changes: &[Change]) -> Result<Vec<u8>, Error> {
    let m = M4a::parse(data)?;
    let mut items = m.items()?;
    for c in changes {
        match c.op {
            Op::SetField => {
                let field = c.field.ok_or("a field change without its field")?;
                set_field(&mut items, field, c.to.as_deref().filter(|t| !t.is_empty()))?;
            }
            // An item is removed whole, as the Avalonia Marginal does.
            Op::RemoveFrame => items.retain(|i| !key_of(i).eq_ignore_ascii_case(&c.key)),
            Op::EmbedFront => embed_front(&mut items, c.data.as_deref().unwrap_or_default())?,
            Op::WriteFile => return Err("a file beside the tracks is not a change to a music file".into()),
            Op::RemoveTag => return Err("an ID3v1 or APE tag is removed from MP3s and FLACs only".into()),
        }
    }
    let d = &m.data;
    let ilst = make(b"ilst", &items.iter().flat_map(|i| i.bytes.clone()).collect::<Vec<_>>())?;

    // meta, with the new ilst in the old one's place (or after its other children).
    let meta = match m.meta {
        Some(meta) => {
            let at = meta_children(d, meta);
            let mut body = d[meta.body..at].to_vec();
            let mut put = false;
            for b in boxes(d, at, meta.end)? {
                if &b.kind == b"ilst" {
                    body.extend_from_slice(&ilst);
                    put = true;
                } else {
                    body.extend_from_slice(&d[b.start..b.end]);
                }
            }
            if !put {
                body.extend_from_slice(&ilst);
            }
            make(b"meta", &body)?
        }
        None => {
            // A handler saying "metadata directory", as iTunes writes it.
            let mut hdlr = vec![0u8; 8];
            hdlr.extend_from_slice(b"mdirappl");
            hdlr.extend_from_slice(&[0; 9]);
            make(b"meta", &[&[0u8; 4][..], &make(b"hdlr", &hdlr)?, &ilst].concat())?
        }
    };
    let udta = match m.udta {
        Some(udta) => {
            let mut body = Vec::new();
            let mut put = false;
            for b in boxes(d, udta.body, udta.end)? {
                if &b.kind == b"meta" {
                    body.extend_from_slice(&meta);
                    put = true;
                } else {
                    body.extend_from_slice(&d[b.start..b.end]);
                }
            }
            if !put {
                body.extend_from_slice(&meta);
            }
            make(b"udta", &body)?
        }
        None => make(b"udta", &meta)?,
    };
    let mut moov_body = Vec::new();
    let mut put = false;
    for b in boxes(d, m.moov.body, m.moov.end)? {
        if &b.kind == b"udta" {
            moov_body.extend_from_slice(&udta);
            put = true;
        } else {
            moov_body.extend_from_slice(&d[b.start..b.end]);
        }
    }
    if !put {
        moov_body.extend_from_slice(&udta);
    }
    let mut moov = make(b"moov", &moov_body)?;
    let grew = moov.len() as i64 - (m.moov.end - m.moov.start) as i64;

    // Lay the file out again: the free box after moov takes up the change
    // where it can; otherwise the audio moves and the offsets with it.
    let i = m.top.iter().position(|b| b.start == m.moov.start).unwrap();
    let next_free = m.top.get(i + 1).filter(|b| matches!(&b.kind, b"free" | b"skip"));
    let mut out = Vec::with_capacity(d.len() + moov.len());
    let mut skip_free = false;
    let mut new_free: Option<Vec<u8>> = None;
    if m.moov.start < m.mdat.start && grew != 0 {
        let fits = next_free.map(|f| (f.end - f.start) as i64 - grew);
        match fits {
            Some(0) => skip_free = true,
            Some(n) if n >= 8 => {
                skip_free = true;
                new_free = Some(make(&next_free.unwrap().kind, &vec![0; n as usize - 8])?);
            }
            _ => shift_offsets(&mut moov, grew)?,
        }
    }
    for (j, b) in m.top.iter().enumerate() {
        if j == i {
            out.extend_from_slice(&moov);
        } else if j == i + 1 && skip_free {
            if let Some(f) = &new_free {
                out.extend_from_slice(f);
            }
        } else {
            out.extend_from_slice(&d[b.start..b.end]);
        }
    }
    Ok(out)
}

/// Every chunk offset in `moov` (stco, co64, in every track) moved by `by`.
fn shift_offsets(moov: &mut [u8], by: i64) -> Result<(), Error> {
    let top = boxes(moov, 0, moov.len())?[0];
    for b in offset_boxes(moov, top)? {
        let wide = &b.kind == b"co64";
        let count = be32(moov, b.body + 4) as usize;
        let width = if wide { 8 } else { 4 };
        if b.body + 8 + count * width > b.end {
            return Err("a chunk offset table is damaged".into());
        }
        for k in 0..count {
            let at = b.body + 8 + k * width;
            if wide {
                let v = u64::from_be_bytes(moov[at..at + 8].try_into().unwrap()) as i64 + by;
                moov[at..at + 8]
                    .copy_from_slice(&u64::try_from(v).map_err(|_| "an offset went below 0")?.to_be_bytes());
            } else {
                let v = be32(moov, at) as i64 + by;
                let v = u32::try_from(v).map_err(|_| "the audio would move past 4 GB, where stco cannot point")?;
                moov[at..at + 4].copy_from_slice(&v.to_be_bytes());
            }
        }
    }
    Ok(())
}

/// The stco and co64 boxes under `parent`, at any depth through the containers.
pub fn offset_boxes(d: &[u8], parent: Bx) -> Result<Vec<Bx>, Error> {
    let mut out = Vec::new();
    for b in boxes(d, parent.body, parent.end)? {
        if &b.kind == b"stco" || &b.kind == b"co64" {
            out.push(b);
        } else if CONTAINERS.contains(&&b.kind) {
            out.extend(offset_boxes(d, b)?);
        }
    }
    Ok(out)
}

/// The chunk offsets of every track, in order.
pub fn offsets(d: &[u8], moov: Bx) -> Result<Vec<u64>, Error> {
    let mut out = Vec::new();
    for b in offset_boxes(d, moov)? {
        let wide = &b.kind == b"co64";
        let count = be32(d, b.body + 4) as usize;
        let width = if wide { 8 } else { 4 };
        for k in 0..count {
            let at = b.body + 8 + k * width;
            let v = d.get(at..at + width).ok_or("a chunk offset table is damaged")?;
            out.push(if wide { u64::from_be_bytes(v.try_into().unwrap()) } else { be32(v, 0) as u64 });
        }
    }
    Ok(out)
}

/// `moov`'s children and theirs, as bytes, with udta left out and the offset
/// tables emptied: what must be the same before and after a write.
pub fn skeleton(d: &[u8], parent: Bx) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut out = Vec::new();
    for b in boxes(d, parent.body, parent.end)? {
        let name = kind_text(&b.kind);
        if &b.kind == b"udta" {
            // The tags' home, compared on its own (it may be new).
            continue;
        } else if &b.kind == b"stco" || &b.kind == b"co64" {
            out.push((name, Vec::new()));
        } else if CONTAINERS.contains(&&b.kind) {
            out.push((name, d[b.start + 4..b.body].to_vec()));
            out.extend(skeleton(d, b)?);
        } else {
            out.push((name, d[b.start..b.end].to_vec()));
        }
    }
    Ok(out)
}

/// udta's other children (not meta) and meta's (not ilst), as bytes.
pub fn udta_rest(m: &M4a) -> Result<Vec<Vec<u8>>, Error> {
    let d = &m.data;
    let mut out = Vec::new();
    if let Some(u) = m.udta {
        for b in boxes(d, u.body, u.end)? {
            if &b.kind != b"meta" {
                out.push(d[b.start..b.end].to_vec());
            }
        }
    }
    if let Some(meta) = m.meta {
        out.push(d[meta.body..meta_children(d, meta)].to_vec());
        for b in boxes(d, meta_children(d, meta), meta.end)? {
            if &b.kind != b"ilst" {
                out.push(d[b.start..b.end].to_vec());
            }
        }
    }
    Ok(out)
}

/// The keys a change may alter.
pub fn touched(c: &Change) -> Vec<String> {
    match c.op {
        Op::SetField => c.field.map(|f| vec![f.mp4.to_string()]).unwrap_or_default(),
        Op::RemoveFrame => vec![c.key.clone()],
        Op::EmbedFront => vec!["covr".into()],
        Op::WriteFile | Op::RemoveTag => Vec::new(),
    }
}

/// The value Hymie reads for `field`, where it reads one.
pub fn hymie_value(t: &vergence_hymie::Tags, field: Field) -> Option<Option<String>> {
    use crate::fields::*;
    let v = |k: &str| t.values.get(k).cloned();
    Some(match field {
        f if f == TITLE => t.title.clone(),
        f if f == ARTIST => t.artist.clone(),
        f if f == ALBUM => t.album.clone(),
        f if f == ALBUM_ARTIST => v("ALBUMARTIST"),
        f if f == DATE => v("DATE"),
        f if f == LYRICS => v("LYRICS"),
        f if f == TRACK => v("TRACKNUMBER"),
        f if f == DISC => v("DISCNUMBER"),
        f if f.mp4.starts_with("----:com.apple.iTunes:") => v(&f.mp4[22..].to_ascii_uppercase()),
        _ => return None,
    })
}
