//! A picture made ready to be an album's cover.jpg or back.jpg (Marginal's art picker), in the helper.
//!
//! Kept as it came when it can be: "as printed" at its own size and quality is the picture's
//! bytes untouched, save for dropping camera and editor metadata, which is done by dropping JPEG
//! segments, not by decoding and encoding again. Anything else (a crop, a pad, a smaller size, a
//! quality, a PNG) is decoded once and encoded as JPEG by the `image` crate's encoder (borrowed,
//! in docs/borrowed-review.md). All of it runs in the helper after it confines itself: the
//! picture may come from anywhere (the Cover Art Archive takes anyone's upload).
//!
//! Never decoded past [`MAX_PIXELS`], read from the header first: a 1 MB PNG can say 20000 x
//! 20000 (1.5 GB of pixels), and padding a long strip to a square makes it larger still.
//!
//! Start reading: [`make`] (what the helper does), [`Job`] (what it is asked).

use image::ImageDecoder;

/// The most pixels a picture is decoded at, or padded to.
pub const MAX_PIXELS: u64 = 50_000_000;
/// The JPEG quality when one must be chosen.
pub const DEFAULT_QUALITY: u8 = 92;
/// The largest JPEG an answer carries.
pub const MAX_JPEG: usize = 64 << 20;

/// The shape a picture is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// As it is.
    AsPrinted,
    /// The center square: a cover scanned with a margin, or a back cut to
    /// fit (which loses its spines).
    CropSquare,
    /// The whole picture on a white square: nothing lost.
    PadSquare,
}

/// What the helper is asked to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    pub shape: Shape,
    /// Shrunk so its longer side is at most this (never enlarged); None keeps the size.
    pub max_side: Option<u32>,
    /// A JPEG quality; None keeps the original when nothing else asks for a
    /// new encode ([`DEFAULT_QUALITY`] when one is needed).
    pub quality: Option<u8>,
    /// Drop camera and editor metadata.
    pub strip: bool,
}

impl Job {
    /// As the helper's argument: `--art=SHAPE,SIDE,QUALITY,STRIP` (0 for none).
    pub fn arg(&self) -> String {
        let shape = match self.shape {
            Shape::AsPrinted => "printed",
            Shape::CropSquare => "crop",
            Shape::PadSquare => "pad",
        };
        format!(
            "--art={shape},{},{},{}",
            self.max_side.unwrap_or(0),
            self.quality.unwrap_or(0),
            if self.strip { 1 } else { 0 }
        )
    }

    /// The argument read back (after `--art=`).
    pub fn parse(s: &str) -> Option<Job> {
        let mut p = s.split(',');
        let shape = match p.next()? {
            "printed" => Shape::AsPrinted,
            "crop" => Shape::CropSquare,
            "pad" => Shape::PadSquare,
            _ => return None,
        };
        let side: u32 = p.next()?.parse().ok()?;
        let quality: u8 = p.next()?.parse().ok()?;
        let strip = match p.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        if p.next().is_some() || quality > 100 {
            return None;
        }
        Some(Job {
            shape,
            max_side: (side > 0).then_some(side.min(16384)),
            quality: (quality > 0).then_some(quality),
            strip,
        })
    }
}

/// What was made: the picture's size and its JPEG bytes, and whether it was
/// encoded again (false: the bytes as they came, perhaps less metadata).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    pub width: u32,
    pub height: u32,
    pub reencoded: bool,
    pub jpeg: Vec<u8>,
}

/// JPEG by its first bytes.
pub fn is_jpeg(b: &[u8]) -> bool {
    b.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// Makes the picture `data` into what `job` asks. Runs in the helper.
pub fn make(data: &[u8], job: &Job) -> Result<Made, String> {
    let mime = vergence_types::of_bytes(data).unwrap_or(vergence_types::BINARY);
    if !matches!(mime, "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/bmp") {
        return Err(format!("{} is not a picture for a cover", vergence_types::describe(mime)));
    }
    let reader =
        image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let turned = orientation != image::metadata::Orientation::NoTransforms;
    let (w, h) = if matches!(
        orientation,
        image::metadata::Orientation::Rotate90
            | image::metadata::Orientation::Rotate270
            | image::metadata::Orientation::Rotate90FlipH
            | image::metadata::Orientation::Rotate270FlipH
    ) {
        (h, w)
    } else {
        (w, h)
    };
    if w == 0 || h == 0 {
        return Err("a picture with no pixels".into());
    }
    if w as u64 * h as u64 > MAX_PIXELS {
        return Err(format!("{w}×{h} is too large to make a cover of"));
    }
    let side = w.max(h) as u64;
    if job.shape == Shape::PadSquare && side * side > MAX_PIXELS {
        return Err(format!("{w}×{h} padded to a square would be too large"));
    }
    let shrink = job.max_side.is_some_and(|m| w.max(h) > m);
    let square = job.shape != Shape::AsPrinted && w != h;
    // Dropping the metadata of a picture turned by its orientation tag would
    // drop the turn with it: such a picture is encoded again, upright.
    if !shrink && !square && job.quality.is_none() && mime == "image/jpeg" && !(job.strip && turned) {
        let jpeg = if job.strip { strip_jpeg(data) } else { data.to_vec() };
        return Ok(Made { width: w, height: h, reencoded: false, jpeg });
    }

    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let mut rgb = on_white(img.to_rgba8());
    if square {
        rgb = match job.shape {
            Shape::CropSquare => {
                let s = rgb.width().min(rgb.height());
                image::imageops::crop_imm(&rgb, (rgb.width() - s) / 2, (rgb.height() - s) / 2, s, s).to_image()
            }
            _ => {
                let s = rgb.width().max(rgb.height());
                let mut sq = image::RgbImage::from_pixel(s, s, image::Rgb([255, 255, 255]));
                image::imageops::overlay(
                    &mut sq,
                    &rgb,
                    ((s - rgb.width()) / 2) as i64,
                    ((s - rgb.height()) / 2) as i64,
                );
                sq
            }
        };
    }
    if let Some(m) = job.max_side
        && rgb.width().max(rgb.height()) > m
    {
        let scale = m as f64 / rgb.width().max(rgb.height()) as f64;
        let to = |v: u32| ((v as f64 * scale).round() as u32).max(1);
        rgb = image::imageops::resize(&rgb, to(rgb.width()), to(rgb.height()), image::imageops::FilterType::CatmullRom);
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, job.quality.unwrap_or(DEFAULT_QUALITY).clamp(1, 100))
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    if jpeg.len() > MAX_JPEG {
        return Err("the cover came out larger than 64 MB".into());
    }
    Ok(Made { width: rgb.width(), height: rgb.height(), reencoded: true, jpeg })
}

/// Transparent parts on white: a JPEG has no transparency, and a cover's
/// see-through corners would otherwise come out black.
fn on_white(rgba: image::RgbaImage) -> image::RgbImage {
    let (w, h) = rgba.dimensions();
    let mut out = Vec::with_capacity(w as usize * h as usize * 3);
    for p in rgba.into_raw().as_chunks::<4>().0 {
        let a = p[3] as u32;
        for &c in &p[..3] {
            out.push(((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
    }
    image::RgbImage::from_raw(w, h, out).unwrap_or_default()
}

/// A JPEG without its camera and editor metadata: EXIF and XMP (APP1),
/// Photoshop's (APP13), the APP12 to APP15 blocks and comments go; the JFIF
/// header, the color profile (APP2) and Adobe's block (in APP14: whether the
/// colors are stored as RGB, YCbCr, CMYK or YCCK, without which they are read
/// wrong) stay. The picture itself is not
/// touched: segments are dropped, nothing decoded. A file that is not what
/// it seems is left as it was.
pub fn strip_jpeg(jpeg: &[u8]) -> Vec<u8> {
    if !is_jpeg(jpeg) {
        return jpeg.to_vec();
    }
    let mut out = Vec::with_capacity(jpeg.len());
    out.extend(&jpeg[..2]);
    let mut i = 2;
    while i + 4 <= jpeg.len() && jpeg[i] == 0xFF {
        let marker = jpeg[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        if marker == 0xDA {
            break;
        }
        let length = ((jpeg[i + 2] as usize) << 8) | jpeg[i + 3] as usize;
        if length < 2 || i + 2 + length > jpeg.len() {
            return jpeg.to_vec();
        }
        let colors = marker == 0xEE && jpeg[i + 4..i + 2 + length].starts_with(b"Adobe");
        let drop = matches!(marker, 0xE1 | 0xEC..=0xEF | 0xFE) && !colors;
        if !drop {
            out.extend(&jpeg[i..i + 2 + length]);
        }
        i += 2 + length;
    }
    out.extend(&jpeg[i..]);
    out
}

/// The answer on the pipe: `VART1`, width, height (u32 little-endian),
/// encoded again (one byte), then the JPEG.
pub(crate) const MAGIC: &[u8; 5] = b"VART1";

pub(crate) fn answer(m: &Made) -> Vec<u8> {
    let mut out = Vec::with_capacity(14 + m.jpeg.len());
    out.extend(MAGIC);
    out.extend(m.width.to_le_bytes());
    out.extend(m.height.to_le_bytes());
    out.push(m.reencoded as u8);
    out.extend(&m.jpeg);
    out
}

pub(crate) fn parse(b: &[u8]) -> Option<Made> {
    if b.get(..5)? != MAGIC {
        return None;
    }
    let u = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
    let (width, height) = (u(5)?, u(9)?);
    let reencoded = match *b.get(13)? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let jpeg = b.get(14..)?.to_vec();
    (is_jpeg(&jpeg) && jpeg.len() <= MAX_JPEG && width > 0 && height > 0).then_some(Made {
        width,
        height,
        reencoded,
        jpeg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, format: image::ImageFormat) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 7) as u8, (y * 3) as u8, 90]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), format).unwrap();
        out
    }

    fn job(shape: Shape, max_side: Option<u32>, quality: Option<u8>, strip: bool) -> Job {
        Job { shape, max_side, quality, strip }
    }

    fn size_of(jpeg: &[u8]) -> (u32, u32) {
        image::load_from_memory(jpeg).map(|i| (i.width(), i.height())).unwrap()
    }

    /// A JPEG with an EXIF block (APP1) and a comment after its JFIF header.
    fn with_metadata(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let exif = {
            let mut t = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
            t.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1]);
            t.extend(orientation.to_be_bytes());
            t.extend([0, 0, 0, 0, 0, 0]);
            t
        };
        let mut out = jpeg[..2].to_vec();
        out.extend([0xFF, 0xE1]);
        out.extend(((exif.len() + 2) as u16).to_be_bytes());
        out.extend(&exif);
        let note = b"made by a camera";
        out.extend([0xFF, 0xFE]);
        out.extend(((note.len() + 2) as u16).to_be_bytes());
        out.extend(note);
        out.extend(&jpeg[2..]);
        out
    }

    #[test]
    fn the_argument_reads_back() {
        for j in [
            job(Shape::AsPrinted, None, None, false),
            job(Shape::CropSquare, Some(1200), Some(85), true),
            job(Shape::PadSquare, Some(1000), None, false),
        ] {
            assert_eq!(Job::parse(j.arg().strip_prefix("--art=").unwrap()), Some(j));
        }
        assert_eq!(Job::parse("crop,1200,101,1"), None);
        assert_eq!(Job::parse("round,0,0,0"), None);
        assert_eq!(Job::parse("crop,0,0"), None);
    }

    #[test]
    fn as_printed_keeps_the_bytes() {
        let jpeg = picture(300, 200, image::ImageFormat::Jpeg);
        let m = make(&jpeg, &job(Shape::AsPrinted, None, None, false)).unwrap();
        assert_eq!((m.width, m.height, m.reencoded), (300, 200, false));
        assert_eq!(m.jpeg, jpeg);
        // Square already, so a crop has nothing to do either.
        let sq = picture(256, 256, image::ImageFormat::Jpeg);
        let m = make(&sq, &job(Shape::CropSquare, Some(1200), None, false)).unwrap();
        assert!(!m.reencoded && m.jpeg == sq);
    }

    #[test]
    fn stripping_drops_segments_and_keeps_the_picture() {
        let jpeg = picture(64, 64, image::ImageFormat::Jpeg);
        let fat = with_metadata(&jpeg, 1);
        let m = make(&fat, &job(Shape::AsPrinted, None, None, true)).unwrap();
        assert!(!m.reencoded);
        assert_eq!(m.jpeg, jpeg, "the EXIF block and the comment gone, nothing else");
        // Something that is not what it seems is left alone.
        let broken = [0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF, 1, 2];
        assert_eq!(strip_jpeg(&broken), broken);
    }

    #[test]
    fn stripping_keeps_how_the_colors_are_stored() {
        // Adobe's segment with transform 0: the three components are red,
        // green and blue as they are. Without it a reader takes them for YCbCr.
        let adobe = b"\xFF\xEE\x00\x0EAdobe\x00\x64\x00\x00\x00\x00\x00";
        let plain = picture(64, 64, image::ImageFormat::Jpeg);
        // The JFIF header says YCbCr: such a file has none.
        assert_eq!(plain[2..4], [0xFF, 0xE0]);
        let after = 4 + u16::from_be_bytes([plain[4], plain[5]]) as usize;
        let rgb = [&plain[..2], adobe, &plain[after..]].concat();
        let pixels = |b: &[u8]| image::load_from_memory(b).unwrap().to_rgb8().into_raw();
        assert!(pixels(&rgb) != pixels(&plain), "the segment changes how it is read");

        // Another program's block under the same marker is metadata.
        let other = b"\xFF\xEE\x00\x08camera";
        let fat = with_metadata(&[&rgb[..2], other, &rgb[2..]].concat(), 1);
        let m = make(&fat, &job(Shape::AsPrinted, None, None, true)).unwrap();
        assert!(!m.reencoded);
        assert!(pixels(&m.jpeg) == pixels(&rgb), "the same colors");
        assert!(m.jpeg == rgb, "and the rest of the metadata gone");
    }

    #[test]
    fn a_turned_picture_stays_upright_when_stripped() {
        // Orientation 6: shown turned a quarter, so 40 x 20 stored is 20 x 40 seen.
        let fat = with_metadata(&picture(40, 20, image::ImageFormat::Jpeg), 6);
        let m = make(&fat, &job(Shape::AsPrinted, None, None, true)).unwrap();
        assert!(m.reencoded, "encoded again rather than lose the turn");
        assert_eq!((m.width, m.height), (20, 40));
        assert_eq!(size_of(&m.jpeg), (20, 40));
    }

    #[test]
    fn crop_pad_and_shrink() {
        let wide = picture(400, 300, image::ImageFormat::Png);
        let m = make(&wide, &job(Shape::CropSquare, None, None, false)).unwrap();
        assert_eq!((m.width, m.height, m.reencoded), (300, 300, true));
        assert_eq!(size_of(&m.jpeg), (300, 300));
        let m = make(&wide, &job(Shape::PadSquare, Some(200), Some(80), false)).unwrap();
        assert_eq!((m.width, m.height), (200, 200));
        // The pad is white: the top row of a wide picture padded to a square.
        let img = image::load_from_memory(&m.jpeg).unwrap().to_rgb8();
        let p = img.get_pixel(100, 2);
        assert!(p.0.iter().all(|&c| c > 240), "white above the picture, got {p:?}");
        // Never enlarged.
        let m = make(&wide, &job(Shape::AsPrinted, Some(1200), None, false)).unwrap();
        assert_eq!((m.width, m.height), (400, 300));
    }

    #[test]
    fn transparency_comes_out_white() {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let m = make(&png, &job(Shape::AsPrinted, None, None, false)).unwrap();
        let out = image::load_from_memory(&m.jpeg).unwrap().to_rgb8();
        assert!(out.get_pixel(4, 4).0.iter().all(|&c| c > 240));
    }

    #[test]
    fn too_large_is_refused_before_decoding() {
        // A PNG header saying 20000 x 20000, with nothing behind it.
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(20000u32.to_be_bytes());
        png.extend(20000u32.to_be_bytes());
        png.extend([8, 2, 0, 0, 0]);
        png.extend(crc(&png[12..]).to_be_bytes());
        // Refused either way: by the size, or by the reader finding no pixels.
        assert!(make(&png, &job(Shape::CropSquare, Some(1200), None, false)).is_err());
        // A strip that fits, but not padded to a square (said before decoding).
        let strip = picture(9000, 10, image::ImageFormat::Png);
        assert!(make(&strip, &job(Shape::PadSquare, None, None, false)).unwrap_err().contains("padded"));
    }

    fn crc(b: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &x in b {
            c ^= x as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }

    #[test]
    fn not_a_picture() {
        assert!(make(b"%PDF-1.4 hello", &job(Shape::AsPrinted, None, None, false)).is_err());
    }

    #[test]
    fn the_answer_reads_back() {
        let m = Made { width: 3, height: 4, reencoded: true, jpeg: vec![0xFF, 0xD8, 0xFF, 0xE0, 1] };
        assert_eq!(parse(&answer(&m)), Some(m));
        assert_eq!(parse(b"VART1\x03\0\0\0\x04\0\0\0\x01not a jpeg"), None);
    }
}
