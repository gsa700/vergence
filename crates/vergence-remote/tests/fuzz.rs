//! Damaged and crafted input into Vergence Remote's messages and frames
//! (hostile input milestone 1, step 1). The viewer reads what another machine
//! sends, in its own process with no helper around it, and the host reads
//! what the viewer sends: both sides' readers, the LZ blocks and a frame's
//! application to the picture must fail cleanly on anything, never panic,
//! loop or take memory the bytes did not bring.
//!
//! Deterministic (a fixed seed); FUZZ_ITERS lengthens it for the overnight
//! run: `FUZZ_ITERS=2000000 cargo test --release -p vergence-remote --test fuzz`.

use std::time::{Duration, Instant};

use vergence_fuzz::{Rng, iters, mutate, trying};
use vergence_remote::proto::{self, Encoding, Frame, MAX_RECTS, MAX_SIDE, Rect, ToHost, ToViewer};
use vergence_remote::{clip, lz};

/// The longest one damaged message may take to read and apply. Generous for
/// a loaded machine; a loop or a bomb takes far longer.
const SLOW: Duration = Duration::from_secs(2);

fn bytes_of_viewer(m: &ToViewer) -> Vec<u8> {
    let mut b = Vec::new();
    m.write(&mut b).unwrap();
    b
}

fn bytes_of_host(m: &ToHost) -> Vec<u8> {
    let mut b = Vec::new();
    m.write(&mut b).unwrap();
    b
}

/// Pictures with runs and with noise, so both encodings and long matches show up.
fn picture(rng: &mut Rng, w: u32, h: u32) -> Vec<u8> {
    let n = (w * h * 4) as usize;
    match rng.below(3) {
        0 => [10u8, 20, 30, 255].repeat(n / 4),
        1 => rng.bytes(n),
        _ => (0..n).map(|i| ((i / 37) % 7) as u8 * 30).collect(),
    }
}

fn viewer_samples() -> Vec<Vec<u8>> {
    let mut rng = Rng::new(0x5eed);
    let mut out = vec![
        bytes_of_viewer(&ToViewer::Welcome {
            host: "desk".into(),
            screens: vec![("eDP-1".into(), 1920, 1080), ("HDMI-A-1".into(), 3840, 2160)],
        }),
        bytes_of_viewer(&ToViewer::Notice { text: "Ended from the desk".into() }),
        bytes_of_viewer(&ToViewer::Bye { reason: "bye".into() }),
        bytes_of_viewer(&ToViewer::Privacy { on: true }),
        bytes_of_viewer(&ToViewer::Outdated { log_out: true }),
        bytes_of_viewer(&ToViewer::LoggedOut),
        bytes_of_viewer(&ToViewer::Shape { shape: 9 }),
    ];
    out.extend(clip_samples().into_iter().map(|m| bytes_of_viewer(&ToViewer::Clip(m))));
    for (w, h) in [(16u32, 8u32), (64, 32), (33, 17)] {
        let mut rects = Vec::new();
        let (rw, rh) = (w / 2, h / 2);
        for (x, y) in [(0, 0), (rw, 0), (0, rh)] {
            rects.push(Rect::new(x, y, rw, rh, &picture(&mut rng, rw, rh)));
        }
        out.push(bytes_of_viewer(&ToViewer::Frame(Frame { seq: 9, width: w, height: h, scale: 1.5, rects })));
    }
    out
}

fn clip_samples() -> Vec<clip::Msg> {
    vec![
        clip::Msg::Share { on: true, files: false },
        clip::Msg::Offer { offer: 2, text: true, picture: true, files: clip::Files::None, copy: 7, seen: 1 },
        clip::Msg::Ask { id: 1, offer: 2, what: clip::What::Text },
        clip::Msg::Piece { id: 1, data: b"what was copied".to_vec() },
        clip::Msg::Heard { id: 1 },
        clip::Msg::End { id: 1, why: clip::Why::Done },
        clip::Msg::Stop { id: 1 },
        clip::Msg::Share { on: true, files: true },
        clip::Msg::Offer { offer: 3, text: true, picture: false, files: clip::Files::Cut, copy: 8, seen: 1 },
        clip::Msg::Ask { id: 2, offer: 3, what: clip::What::List },
        clip::Msg::AskFiles { id: 3, offer: 3, ticket: 9 },
        clip::Msg::Ready { id: 3 },
    ]
}

fn host_samples() -> Vec<Vec<u8>> {
    let plain = [
        ToHost::Hello { name: "Control".into(), width: 2880, height: 1800, screen: "eDP-1".into(), scale: 2.0 },
        ToHost::Resize { width: 1280, height: 720 },
        ToHost::Ack { seq: 7 },
        ToHost::Key { code: 30, pressed: true },
        ToHost::Pointer { x: 10.5, y: 20.25 },
        ToHost::Button { code: 0x110, pressed: false },
        ToHost::Scroll { dx: 0.0, dy: -3.0 },
        ToHost::Bye,
        ToHost::Privacy { on: true },
        ToHost::Locks { caps: true, num: false },
        ToHost::Desktop { width: 1920, height: 1080 },
        ToHost::Listen,
        ToHost::Files { ticket: 77, gives: true },
        ToHost::LogOut,
        ToHost::OwnPointer,
        ToHost::Sharp,
    ];
    plain.into_iter().chain(clip_samples().into_iter().map(ToHost::Clip)).map(|m| bytes_of_host(&m)).collect()
}

/// A frame applied to a picture: on an error nothing changed; on success the
/// picture is exactly the view's size.
fn apply_checked(f: &Frame, pic: &mut Vec<u8>, size: &mut (u32, u32)) {
    let before = (pic.clone(), *size);
    match f.apply(pic, size) {
        Ok(()) => {
            assert_eq!(*size, (f.width, f.height));
            assert_eq!(pic.len(), f.width as usize * f.height as usize * 4);
        }
        Err(_) => assert!((pic.clone(), *size) == before, "a refused frame changed the picture"),
    }
}

#[test]
fn damaged_messages_to_the_viewer_fail_cleanly() {
    let samples = viewer_samples();
    let mut rng = Rng::new(1);
    let (mut pic, mut size) = (Vec::new(), (0, 0));
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("remote-to-viewer", &data);
        let t = Instant::now();
        if let Ok(m) = ToViewer::read(&mut data.as_slice()) {
            // What was read writes and reads back the same.
            assert_eq!(ToViewer::read(&mut bytes_of_viewer(&m).as_slice()).unwrap(), m, "iteration {i}");
            if let ToViewer::Frame(f) = &m {
                apply_checked(f, &mut pic, &mut size);
            }
        }
        assert!(t.elapsed() < SLOW, "iteration {i} took {:?}", t.elapsed());
    }
}

#[test]
fn damaged_messages_to_the_host_fail_cleanly() {
    let samples = host_samples();
    let mut rng = Rng::new(2);
    for i in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("remote-to-host", &data);
        if let Ok(m) = ToHost::read(&mut data.as_slice()) {
            assert_eq!(ToHost::read(&mut bytes_of_host(&m).as_slice()).unwrap(), m, "iteration {i}");
            // What the host acts on is in range.
            match m {
                ToHost::Hello { width, height, scale, .. } => {
                    assert!((1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height));
                    assert!((0.5..=4.0).contains(&scale));
                }
                ToHost::Resize { width, height } => {
                    assert!((1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height));
                }
                ToHost::Pointer { x, y } | ToHost::Scroll { dx: x, dy: y } => assert!(x.is_finite() && y.is_finite()),
                _ => {}
            }
        }
    }
}

#[test]
fn a_damaged_stream_ends_and_never_reads_past_itself() {
    // Several messages back to back, damaged as a whole: reading goes on
    // until an error, and never more messages than bytes.
    let (viewer, host) = (viewer_samples(), host_samples());
    let mut rng = Rng::new(3);
    for _ in 0..iters(3_000) {
        let mut v: Vec<u8> = proto::MAGIC.iter().copied().chain(proto::VERSION.to_be_bytes()).collect();
        let mut h = v.clone();
        for _ in 0..1 + rng.below(6) {
            let (a, b) = (rng.below(viewer.len()), rng.below(host.len()));
            v.extend(&viewer[a]);
            h.extend(&host[b]);
        }
        let (v, h) = (mutate(&mut rng, &v), mutate(&mut rng, &h));
        trying("remote-stream-viewer", &v);
        trying("remote-stream-host", &h);
        let mut r = v.as_slice();
        if proto::read_opening(&mut r).is_ok() {
            let mut n = 0;
            while ToViewer::read(&mut r).is_ok() {
                n += 1;
                assert!(n <= v.len());
            }
        }
        let mut r = h.as_slice();
        if proto::read_opening(&mut r).is_ok() {
            let mut n = 0;
            while ToHost::read(&mut r).is_ok() {
                n += 1;
                assert!(n <= h.len());
            }
        }
    }
}

#[test]
fn damaged_lz_blocks_fail_or_fill_exactly() {
    let mut rng = Rng::new(4);
    for i in 0..iters(20_000) {
        let (w, h) = (1 + rng.below(24) as u32, 1 + rng.below(24) as u32);
        let px = picture(&mut rng, w, h);
        let good = lz::compress(&px);
        assert_eq!(lz::decompress(&good, px.len()).unwrap(), px, "iteration {i}: round trip");
        let bad = mutate(&mut rng, &good);
        trying("remote-lz", &bad);
        // The size asked is the rectangle's, sometimes not the one compressed.
        let size = if rng.one_in(4) { rng.below(px.len() * 2 + 1) } else { px.len() };
        if let Ok(out) = lz::decompress(&bad, size) {
            assert_eq!(out.len(), size, "iteration {i}");
        }
        // And blocks of nothing but noise.
        let k = rng.below(64);
        let noise = rng.bytes(k);
        trying("remote-lz-noise", &noise);
        if let Ok(out) = lz::decompress(&noise, size) {
            assert_eq!(out.len(), size);
        }
    }
}

#[test]
fn a_frame_larger_than_its_view_is_refused_before_decoding() {
    // The bomb: rectangles that are each the whole view, each a few bytes of
    // LZ that would decode to all of it. Before any is decoded, the frame is
    // refused for covering more than its view.
    // A 512 x 512 view: each block (about 4 KB) truly decodes to the view's
    // 1 MiB, so the whole frame would be 4 GiB decoded before this check.
    let (w, h) = (512u32, 512u32);
    let block = lz::compress(&vec![7u8; (w * h * 4) as usize]);
    assert!(block.len() < 8 << 10, "a run compresses to little: {}", block.len());
    let whole = Rect { x: 0, y: 0, w, h, encoding: Encoding::Lz, data: block };
    let bomb = Frame { seq: 1, width: w, height: h, scale: 1.0, rects: vec![whole; MAX_RECTS] };
    let (mut pic, mut size) = (Vec::new(), (0, 0));
    let t = Instant::now();
    assert!(bomb.apply(&mut pic, &mut size).is_err());
    assert!(pic.is_empty(), "nothing made for a refused frame");
    assert!(t.elapsed() < Duration::from_millis(100), "refused unread: {:?}", t.elapsed());

    // The whole view once, which the host sends after a resize, still applies.
    let px = vec![5u8; 8 * 8 * 4];
    let once = Frame { seq: 2, width: 8, height: 8, scale: 1.0, rects: vec![Rect::new(0, 0, 8, 8, &px)] };
    assert!(once.apply(&mut pic, &mut size).is_ok());
    assert_eq!(pic, px);
}

#[test]
fn a_lying_length_costs_what_was_sent() {
    // A message claiming the longest length with nine bytes behind it fails
    // as soon as the bytes end (and does not first make room for the claim).
    let mut m = vec![2u8];
    m.extend((proto::MAX_MESSAGE as u32).to_be_bytes());
    m.extend([0u8; 9]);
    let t = Instant::now();
    assert!(ToViewer::read(&mut m.as_slice()).is_err());
    assert!(ToHost::read(&mut m.as_slice()).is_err());
    assert!(t.elapsed() < Duration::from_millis(100), "{:?}", t.elapsed());
}

#[test]
fn damaged_sound_fails_cleanly() {
    use vergence_remote::sound::{FromHost, FromViewer, Held};
    let samples: Vec<Vec<u8>> = [
        FromHost::Block { seq: 3, samples: (0..960).map(|i| i * 30).collect() },
        FromHost::Quiet,
        FromHost::Bye { reason: "the viewer left".into() },
    ]
    .iter()
    .map(|m| {
        let mut b = Vec::new();
        m.write(&mut b).unwrap();
        b
    })
    .collect();
    let mut rng = Rng::new(5);
    let mut held = Held::new(Duration::from_millis(30));
    for _ in 0..iters(20_000) {
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &samples[k]);
        trying("remote-sound", &data);
        let _ = FromViewer::read(&mut data.as_slice());
        match FromHost::read(&mut data.as_slice()) {
            Ok(FromHost::Block { samples, .. }) => held.put(&samples),
            Ok(FromHost::Quiet) => held.quiet(),
            _ => {}
        }
        if let Some(b) = held.take() {
            assert_eq!(b.len(), 960, "a block is always 10 ms");
        }
        assert!(held.frames() < 48_000, "never more than a second held");
    }
}

#[test]
fn damaged_clipboard_messages_fail_cleanly() {
    // Heard by a side with pastes of its own under way: never more held than
    // may be on its way, and nothing answered that was not asked.
    let samples = clip_samples();
    let said = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = said.clone();
    let queue = clip::Queue::default();
    let written = queue.clone();
    let mut t = clip::Traffic::new(queue, move |_| {
        written.written();
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    let mut rng = Rng::new(6);
    for i in 0..iters(20_000) {
        if i % 500 == 0 {
            let (r, w) = vergence_protocol::sock::pipe().unwrap();
            t.take(1, clip::What::Text, w);
            drop(r);
        }
        let k = rng.below(samples.len());
        let data = mutate(&mut rng, &bytes_of_viewer(&ToViewer::Clip(samples[k].clone())));
        trying("remote-clipboard", &data);
        if let Ok(ToViewer::Clip(m)) = ToViewer::read(&mut data.as_slice()) {
            if let clip::Msg::Piece { data, .. } = &m {
                assert!((1..=clip::PIECE).contains(&data.len()));
            }
            t.hear(m);
        }
    }
    assert!(said.load(std::sync::atomic::Ordering::Relaxed) < iters(20_000));
}

#[test]
fn damaged_file_streams_fail_cleanly() {
    // A whole stream damaged anywhere: what comes out is no more than went in,
    // and it always ends.
    use vergence_remote::files::{self, Msg};
    let mut sample = Vec::new();
    for m in [Msg::Piece(vec![7; 300]), Msg::Still, Msg::Piece(vec![8; 40]), Msg::End] {
        m.write(&mut sample).unwrap();
    }
    let opening = [Msg::Open { ticket: 5, gives: false }, Msg::Go, Msg::Heard, Msg::Bye { reason: "stopped".into() }];
    let mut rng = Rng::new(7);
    for i in 0..iters(5_000) {
        let data = mutate(&mut rng, &sample);
        trying("remote-files", &data);
        let (out, w) = vergence_protocol::sock::pipe().unwrap();
        let came = std::sync::atomic::AtomicU64::new(0);
        let (t, mut said) = (Instant::now(), Vec::new());
        let r = files::take(w, &mut data.as_slice(), &mut said, &came);
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut std::fs::File::from(out), &mut got).unwrap();
        assert_eq!(got.len() as u64, came.into_inner());
        assert!(got.len() <= data.len(), "iteration {i}: {r:?}");
        let mut one = Vec::new();
        opening[rng.below(opening.len())].write(&mut one).unwrap();
        if let Ok(m) = Msg::read(&mut mutate(&mut rng, &one).as_slice()) {
            let mut again = Vec::new();
            m.write(&mut again).unwrap();
            assert!(again.len() <= 5 + files::PIECE);
        }
        assert!(t.elapsed() < SLOW, "iteration {i} took {:?}", t.elapsed());
    }
}
