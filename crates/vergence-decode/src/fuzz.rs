//! Damaged and crafted pictures (hostile input milestone 1, step 2).
//!
//! In this process: our own readers under damage, BMP (bmp.rs), the JPEG
//! orientation walker (jpegturn.rs), the embedded previews' walk (preview.rs)
//! and the helper's answer as the asking
//! program reads it ([`super::parse`]): an error or a sound result, never a
//! panic or a loop. Through the real helper, confined as it runs for every
//! program: damaged files of each format, and crafted bombs (sizes that lie,
//! frames past counting, drawings that refer to themselves): each ends as an
//! answer within the limits, a refusal or a stopped helper, within
//! [`TIMEOUT`] and the time it takes to stop it.
//!
//! Deterministic (a fixed seed); FUZZ_ITERS lengthens the in-process runs:
//! `FUZZ_ITERS=2000000 cargo test --release -p vergence-decode fuzz`. The
//! helper runs (a process each) take FUZZ_HELPER_ITERS, and need the
//! helper built in the same profile first (they are skipped without it):
//! `cargo build --release -p vergence-decode --bins`.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};

use super::*;

/// The helper, a bin of this crate, in the profile's folder (target/debug)
/// some levels above this test binary (how many is cargo's layout), or None
/// when it is not built. tests/helper.rs is what makes `cargo test` build it:
/// a crate's bins are built for its integration tests, never for its unit
/// tests alone, so `cargo test --lib` runs these against whatever helper an
/// earlier build left.
fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().skip(1).map(|d| d.join("vergence-decode")).find(|p| p.is_file())
}

/// A BMP file: `bpp` bits, the header's size (40, 108 or 124), top-down or
/// not, bit fields (compression 3) for 16 and 32 when asked. Pixels a pattern.
fn bmp_file(rng: &mut Rng, w: u32, h: u32, bpp: u16, header: u32, top_down: bool, fields: bool) -> Vec<u8> {
    let palette = if bpp <= 8 { 1usize << bpp } else { 0 };
    let masks = if fields && header == 40 { 12 } else { 0 };
    let offset = 14 + header as usize + masks + palette * 4;
    let row = (w as usize * bpp as usize).div_ceil(32) * 4;
    let mut b = b"BM".to_vec();
    b.extend(((offset + row * h as usize) as u32).to_le_bytes());
    b.extend([0u8; 4]);
    b.extend((offset as u32).to_le_bytes());
    let mut hdr = vec![0u8; header as usize];
    hdr[0..4].copy_from_slice(&header.to_le_bytes());
    hdr[4..8].copy_from_slice(&(w as i32).to_le_bytes());
    hdr[8..12].copy_from_slice(&(if top_down { -(h as i32) } else { h as i32 }).to_le_bytes());
    hdr[12..14].copy_from_slice(&1u16.to_le_bytes());
    hdr[14..16].copy_from_slice(&bpp.to_le_bytes());
    let compression: u32 = if fields && (bpp == 16 || bpp == 32) { 3 } else { 0 };
    hdr[16..20].copy_from_slice(&compression.to_le_bytes());
    hdr[32..36].copy_from_slice(&(palette as u32).to_le_bytes());
    let (rm, gm, bm, am): (u32, u32, u32, u32) =
        if bpp == 16 { (0xf800, 0x07e0, 0x001f, 0) } else { (0x00ff_0000, 0x0000_ff00, 0xff, 0xff00_0000) };
    if header >= 56 {
        for (i, m) in [rm, gm, bm, am].into_iter().enumerate() {
            hdr[40 + 4 * i..44 + 4 * i].copy_from_slice(&m.to_le_bytes());
        }
    }
    b.extend(hdr);
    if masks > 0 {
        for m in [rm, gm, bm] {
            b.extend(m.to_le_bytes());
        }
    }
    for i in 0..palette {
        b.extend([(i * 7) as u8, (i * 13) as u8, (i * 29) as u8, 0]);
    }
    b.extend(rng.bytes(row * h as usize));
    b
}

fn bmp_samples() -> Vec<Vec<u8>> {
    let mut rng = Rng::new(0xb3);
    let mut out = Vec::new();
    for bpp in [1u16, 4, 8, 16, 24, 32] {
        for header in [40u32, 108, 124] {
            for (top_down, fields) in [(false, false), (true, false), (false, true)] {
                if fields && !(bpp == 16 || bpp == 32) {
                    continue;
                }
                let (w, h) = (1 + rng.below(13) as u32, 1 + rng.below(9) as u32);
                out.push(bmp_file(&mut rng, w, h, bpp, header, top_down, fields));
            }
        }
    }
    // Each sample is one this decoder reads: the damage below starts from sound files.
    for s in &out {
        bmp::decode(s).unwrap();
    }
    out
}

fn small_picture(w: u32, h: u32) -> Picture {
    let rgba = (0..w * h).flat_map(|i| [(i * 9) as u8, (i * 31) as u8, 200, 255]).collect();
    Picture { width: w, height: h, frames: vec![Frame { delay_ms: 0, rgba }] }
}

fn jpeg_samples() -> Vec<Vec<u8>> {
    let plain = jpeg_bytes(&small_picture(16, 8), 90).unwrap();
    // The three cases jpegturn knows: no EXIF (a segment goes in), the tag
    // (set in place) from either byte order, and EXIF without the tag.
    let tagged = jpegturn::turned(&plain, 1).unwrap();
    let mut little = tagged.clone();
    if let Some(i) = little.windows(4).position(|w| w == b"MM\0*") {
        // The same tag, its numbers counted from the small end.
        little[i..i + 4].copy_from_slice(b"II*\0");
        let le = |b: &mut [u8], at: usize, n: usize| b[at..at + n].reverse();
        le(&mut little, i + 4, 4); // IFD offset
        le(&mut little, i + 8, 2); // entry count
        le(&mut little, i + 10, 2); // tag
        le(&mut little, i + 12, 2); // type
        le(&mut little, i + 14, 4); // count
        le(&mut little, i + 18, 2); // value
    }
    vec![plain, tagged, little]
}

#[test]
fn damaged_bmps_fail_or_decode_soundly() {
    let samples = bmp_samples();
    let mut rng = Rng::new(10);
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("decode-bmp", &data);
        let t = Instant::now();
        if let Ok((w, h, rgba)) = bmp::decode(&data) {
            assert_eq!(rgba.len(), w as usize * h as usize * 4, "iteration {i}");
            // No more pixels than the file could hold (a lie stopped before
            // the memory is taken): at least a bit a pixel, after the header.
            assert!((w as u64 * h as u64) <= data.len() as u64 * 8, "iteration {i}: {w} x {h} from {}", data.len());
        }
        assert!(t.elapsed() < Duration::from_secs(1), "iteration {i}: {:?}", t.elapsed());
    }
}

#[test]
fn damaged_previews_are_found_or_refused_soundly() {
    // Camera-shaped files: an EXIF thumbnail, an MPF preview after the
    // picture, both; the walk and the whole of `--preview` under damage.
    let main = jpeg_bytes(&small_picture(64, 32), 80).unwrap();
    let thumb = jpeg_bytes(&small_picture(16, 8), 80).unwrap();
    let mid = jpeg_bytes(&small_picture(32, 16), 80).unwrap();
    let thumbed = preview::made::with_thumbnail(&main, &thumb);
    let samples = [thumbed.clone(), preview::made::with_mpf(&main, &mid), preview::made::with_mpf(&thumbed, &mid)];
    let mut rng = Rng::new(17);
    for i in 0..iters(5_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("decode-preview", &data);
        for j in preview::embedded(&data) {
            assert!(j.len() <= data.len(), "iteration {i}");
        }
        if let Ok(out) = preview_bytes(&data) {
            let p = parse(&out[8..]).unwrap_or_else(|| panic!("iteration {i}: a garbled answer"));
            assert!(p.width > 0 && p.height > 0, "iteration {i}");
        }
    }
}

#[test]
fn damaged_jpegs_turn_or_are_refused() {
    let samples = jpeg_samples();
    let mut rng = Rng::new(11);
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("decode-jpeg-turn", &data);
        let o = jpegturn::orientation(&data);
        if let Ok(o) = o {
            assert!((1..=8).contains(&o), "iteration {i}: {o}");
        }
        let turns = rng.below(4) as u8;
        if let Ok(out) = jpegturn::turned(&data, turns) {
            assert_eq!(&out[..2], &[0xFF, 0xD8], "iteration {i}");
            // The tag set in place, or one small segment put in: never more.
            assert!(out.len() == data.len() || out.len() == data.len() + 36, "iteration {i}");
            // Turned, it reads back as turned.
            assert_eq!(jpegturn::orientation(&out), Ok(jpegturn::after_turns(o.unwrap(), turns)), "iteration {i}");
        }
    }
}

#[test]
fn damaged_answers_are_refused_or_sound() {
    // What the asking program reads from the helper: a helper that has been
    // taken over by a crafted file says whatever it likes.
    let mut two = small_picture(3, 2);
    two.frames.push(Frame { delay_ms: 40, rgba: vec![7; 24] });
    let samples = [encode(&small_picture(5, 4)), encode(&two), encode(&small_picture(1, 1))];
    let mut rng = Rng::new(12);
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("decode-answer", &data);
        if let Some(p) = parse(&data) {
            let size = p.width as usize * p.height as usize * 4;
            assert!(!p.frames.is_empty() && p.frames.len() <= MAX_FRAMES, "iteration {i}");
            assert!(p.frames.iter().all(|f| f.rgba.len() == size), "iteration {i}");
            assert!(size * p.frames.len() <= MAX_PIXEL_BYTES);
        }
    }
}

/// How the helper ended for one file.
#[derive(Debug, PartialEq)]
enum Ended {
    Answer(u32, u32, usize),
    Refused,
    Stopped,
}

/// One file through the confined helper, as the asking program runs it: a
/// sound answer, a refusal in words, or stopped (a limit, a fault, or past
/// the time). Panics on anything else, and if it takes longer than the time
/// allowed and the stop.
fn through_helper(helper: &Path, data: &[u8], args: &[&str]) -> Ended {
    let mut child = Command::new(helper)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut si = child.stdin.take().unwrap();
    let feed = data.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = si.write_all(&feed);
    });
    let mut so = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = so.by_ref().take(MAX_PIXEL_BYTES as u64 + 64).read_to_end(&mut out);
        out
    });
    let t = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if t.elapsed() > TIMEOUT {
            // As the asking program's watchman does.
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let out = reader.join().unwrap();
    let _ = writer.join();
    assert!(t.elapsed() < TIMEOUT + Duration::from_secs(2), "took {:?}", t.elapsed());
    match status.and_then(|s| s.code()) {
        Some(0) => {
            let p = parse(&out).expect("the helper said yes with a garbled answer");
            Ended::Answer(p.width, p.height, p.frames.len())
        }
        Some(1) => Ended::Refused,
        // A limit (killed), a fault caught (exit 3, 101), or past the time.
        _ => Ended::Stopped,
    }
}

fn encoded(format: image::ImageFormat, w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8 * 9, y as u8 * 20, 7, 255]));
    let mut out = Vec::new();
    let pic = if format == image::ImageFormat::Jpeg {
        image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(img).to_rgb8())
    } else {
        image::DynamicImage::ImageRgba8(img)
    };
    pic.write_to(&mut std::io::Cursor::new(&mut out), format).unwrap();
    out
}

fn gif(frames: usize, w: u16, h: u16) -> Vec<u8> {
    use image::codecs::gif::GifEncoder;
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut out);
        for i in 0..frames {
            let img = image::RgbaImage::from_pixel(w as u32, h as u32, image::Rgba([(i * 80) as u8, 0, 0, 255]));
            enc.encode_frame(image::Frame::from_parts(img, 0, 0, image::Delay::from_numer_denom_ms(100, 1))).unwrap();
        }
    }
    out
}

#[test]
fn damaged_files_through_the_helper_end_cleanly() {
    let Some(helper) = helper() else { return };
    let mut rng = Rng::new(13);
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><g><rect width="20" height="10" fill="#ff0000"/><circle cx="5" cy="5" r="3"/></g></svg>"##.to_vec();
    let samples = [
        encoded(image::ImageFormat::Png, 16, 8),
        encoded(image::ImageFormat::Jpeg, 16, 8),
        encoded(image::ImageFormat::WebP, 16, 8),
        gif(3, 4, 4),
        bmp_samples().swap_remove(10),
        svg,
    ];
    let n = std::env::var("FUZZ_HELPER_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    for i in 0..n {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("decode-through-helper", &data);
        let args: &[&str] = match rng.below(3) {
            0 => &[],
            1 => &["--at-least=6x3"],
            _ => &["--within=8x8"],
        };
        let ended = through_helper(&helper, &data, args);
        if let Ended::Answer(w, h, frames) = ended {
            assert!(w > 0 && h > 0 && frames > 0, "iteration {i}");
        }
    }
}

/// A PNG whose header says `w` x `h`, with one tiny, valid IDAT of a single
/// row: the size is a lie the decoder must not believe with its memory.
fn png_lying(w: u32, h: u32) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        let crc = crc32(&out[start..]);
        out.extend(crc.to_be_bytes());
    }
    fn crc32(b: &[u8]) -> u32 {
        let mut c = !0u32;
        for &x in b {
            c ^= x as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]); // 8 bits, RGBA
    chunk(&mut out, b"IHDR", &ihdr);
    // A zlib stream of a few stored zero bytes: far fewer than w x h asks.
    chunk(&mut out, b"IDAT", &[0x78, 0x01, 0x01, 0x05, 0x00, 0xfa, 0xff, 0, 0, 0, 0, 0, 0, 0x05, 0x00, 0x01]);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn bombs_through_the_helper_end_within_the_limits() {
    let Some(helper) = helper() else { return };
    let mut gif_huge_screen = gif(2, 2, 2);
    // The logical screen (bytes 6..10) set to 65535 x 65535: every frame is
    // composed on a canvas that size.
    gif_huge_screen[6..10].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
    let mut jpeg_huge = encoded(image::ImageFormat::Jpeg, 16, 8);
    if let Some(i) = jpeg_huge.windows(2).position(|w| w == [0xFF, 0xC0]) {
        // SOF0's height and width (after its length and precision) at 65500.
        jpeg_huge[i + 5..i + 9].copy_from_slice(&[0xff, 0xdc, 0xff, 0xdc]);
    }
    let mut webp_huge = encoded(image::ImageFormat::WebP, 16, 8);
    if let Some(i) = webp_huge.windows(4).position(|w| w == b"VP8L") {
        // VP8L's 14-bit width and height minus one, both at the largest.
        webp_huge[i + 9..i + 13].copy_from_slice(&[0xff, 0xff, 0xff, 0x0f]);
    }
    let mut bmp_lie = bmp_samples().swap_remove(12);
    bmp_lie[18..26].copy_from_slice(&[0, 0x80, 0, 0, 0, 0x20, 0, 0]); // 32768 x 8192
    // A drawing that draws itself ten times over, nine levels deep (10^9 uses).
    let mut laughs = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100" height="100"><defs><rect id="l0" width="1" height="1"/>"#,
    );
    for level in 1..=9 {
        laughs.push_str(&format!(r#"<g id="l{level}">"#));
        for _ in 0..10 {
            laughs.push_str(&format!(r##"<use xlink:href="#l{}"/>"##, level - 1));
        }
        laughs.push_str("</g>");
    }
    laughs.push_str(r##"</defs><use xlink:href="#l9"/></svg>"##);
    let svg_self = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="10" height="10"><g id="a"><use xlink:href="#a"/></g></svg>"##.to_vec();
    let svg_huge = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1e9" height="1e9"><rect width="1e9" height="1e9" fill="red"/></svg>"##.to_vec();
    let svg_blur = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16384" height="16384"><filter id="f"><feGaussianBlur stdDeviation="9999"/></filter><rect width="16384" height="16384" filter="url(#f)"/></svg>"##.to_vec();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("png 60000 x 60000", png_lying(60_000, 60_000)),
        ("png 1 x 268M strip", png_lying(1, 268_000_000)),
        ("png 2^31 x 2^31", png_lying(1 << 31, 1 << 31)),
        ("gif 2000 frames", gif(2000, 1, 1)),
        ("gif 65535 x 65535 screen", gif_huge_screen),
        ("jpeg 65500 x 65500", jpeg_huge),
        ("webp 16384 x 16384", webp_huge),
        ("bmp 32768 x 8192, few bytes", bmp_lie),
        ("svg a billion uses", laughs.into_bytes()),
        ("svg that uses itself", svg_self),
        ("svg 1e9 x 1e9", svg_huge),
        ("svg 16384 blur", svg_blur),
    ];
    let mut report = Vec::new();
    for (name, data) in &cases {
        for args in [&[][..], &["--at-least=600x400"][..], &["--within=256x256"][..]] {
            let t = Instant::now();
            let ended = through_helper(&helper, data, args);
            if let Ended::Answer(w, h, frames) = ended {
                let bytes = w as usize * h as usize * 4 * frames;
                assert!(bytes <= MAX_PIXEL_BYTES, "{name} {args:?}: {w} x {h} x {frames}");
                if args.first().is_some_and(|a| a.starts_with("--within")) {
                    assert!(w <= 256 && h <= 256, "{name}: {w} x {h} within 256");
                }
                if args.first().is_some_and(|a| a.starts_with("--at-least")) {
                    assert!(w as u64 * h as u64 <= AT_LEAST_PIXELS, "{name}: {w} x {h}");
                }
            }
            report.push(format!("{name:<30} {:<20} {:?} in {:?}", args.first().unwrap_or(&""), ended, t.elapsed()));
        }
    }
    // Shown with --nocapture: what each bomb came to.
    for line in report {
        println!("{line}");
    }
}
