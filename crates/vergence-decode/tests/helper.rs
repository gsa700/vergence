//! The decoding helper through its front door: a small picture in, its
//! answer out. Being an integration test, this file is also what makes
//! `cargo test` build the helper, which the through-the-helper runs in
//! src/fuzz.rs find beside the tests.

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn a_small_png_comes_back_whole() {
    let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_vergence-decode"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&png).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    // The answer: a magic, then width, height and the number of frames,
    // then each frame's delay and pixels.
    let b = &out.stdout;
    assert_eq!(&b[..5], b"VDEC1");
    let word = |i: usize| u32::from_le_bytes(b[5 + i * 4..9 + i * 4].try_into().unwrap());
    assert_eq!((word(0), word(1), word(2)), (3, 2, 1));
    assert_eq!(b.len(), 17 + 4 + 3 * 2 * 4);
    assert_eq!(&b[21..25], &[10, 20, 30, 255]);
}
