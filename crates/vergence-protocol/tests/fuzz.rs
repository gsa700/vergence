//! Random and mutated input into the wire format and the bus messages: nothing
//! may panic, and what encodes must decode to the same thing (a security
//! pass). Deterministic (a fixed seed); FUZZ_ITERS raises the count for a
//! long run: `FUZZ_ITERS=2000000 cargo test --release -p vergence-protocol`.

use vergence_protocol::bus::{
    AppInfo, ClientMsg, ErrorCode, GpuClient, GpuEngine, InputInfo, InputKind, OutputInfo, ServerMsg, Setting,
    SettingValue, Topic,
};
use vergence_protocol::wire::{FrameReader, MAX_FRAME};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn string(&mut self, max: usize) -> String {
        let n = self.below(max + 1);
        (0..n)
            .map(|_| match self.below(6) {
                0 => char::from_u32(0x80 + self.below(0x7ff) as u32).unwrap_or('?'),
                1 => ['é', '漢', '🙂', '\u{301}', '\u{200b}', '\0'][self.below(6)],
                _ => (b' ' + self.below(95) as u8) as char,
            })
            .collect()
    }
    fn f64(&mut self) -> f64 {
        (self.next() as u32 as f64) / 7.0 - 1000.0
    }
}

fn iters() -> usize {
    std::env::var("FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000)
}

fn mutate(rng: &mut Rng, data: &mut Vec<u8>) {
    match rng.below(6) {
        0 if !data.is_empty() => {
            let i = rng.below(data.len());
            data[i] = rng.next() as u8;
        }
        1 if !data.is_empty() => {
            let i = rng.below(data.len());
            data[i] ^= 1 << rng.below(8);
        }
        2 if !data.is_empty() => {
            let n = rng.below(data.len());
            data.truncate(n);
        }
        3 => {
            let i = rng.below(data.len() + 1);
            data.insert(i, rng.next() as u8);
        }
        4 if !data.is_empty() => {
            let i = rng.below(data.len());
            data.remove(i);
        }
        _ if data.len() >= 4 => {
            let i = rng.below(data.len() - 3);
            let v = [0u8, 0xff, 0x7f, 0x80][rng.below(4)];
            data[i..i + 4].fill(v);
        }
        _ => {}
    }
}

fn topic(rng: &mut Rng) -> Topic {
    [Topic::Outputs, Topic::Settings][rng.below(2)]
}

fn client(rng: &mut Rng) -> ClientMsg {
    let serial = rng.next() as u32;
    match rng.below(12) {
        10 => ClientMsg::ListApps { serial },
        11 => ClientMsg::ServerGpu { serial },
        8 => ClientMsg::ListPlaces { serial },
        9 => ClientMsg::ForgetPlaces { serial, app: rng.string(40) },
        0 => ClientMsg::Hello { version: rng.next() as u32, app_id: rng.string(60), oldest: rng.next() as u32 },
        1 => ClientMsg::Ping { serial },
        2 => ClientMsg::Subscribe { serial, topic: topic(rng) },
        3 => ClientMsg::Unsubscribe { serial, topic: topic(rng) },
        4 => ClientMsg::GetOutputs { serial },
        5 => ClientMsg::GetSettings { serial },
        6 => ClientMsg::Notify {
            serial,
            replaces: rng.next() as u32,
            summary: rng.string(200),
            body: rng.string(2000),
            urgency: rng.next() as u8,
            timeout_ms: rng.next() as i32,
            actions: (0..rng.below(6)).map(|_| (rng.string(30), rng.string(30))).collect(),
        },
        _ => ClientMsg::CloseNotification { serial, id: rng.next() as u32 },
    }
}

fn output(rng: &mut Rng) -> OutputInfo {
    OutputInfo {
        id: rng.string(16),
        name: rng.string(12),
        description: rng.string(40),
        x: rng.next() as i32,
        y: rng.next() as i32,
        width: rng.next() as i32,
        height: rng.next() as i32,
        scale: rng.f64(),
        note: rng.string(80),
        default_scale: rng.f64(),
        base_scale: rng.f64(),
        shown_by: rng.string(40),
        drawn_by: rng.string(40),
        modes: (0..rng.below(6))
            .map(|_| vergence_protocol::bus::ModeInfo {
                width: rng.next() as u32,
                height: rng.next() as u32,
                refresh_mhz: rng.next() as u32,
                preferred: rng.below(2) == 1,
            })
            .collect(),
        mode: rng.next() as u32,
        text_ratio: rng.f64(),
        vrr: rng.below(2) == 1,
    }
}

fn setting(rng: &mut Rng) -> Setting {
    let value = match rng.below(6) {
        0 => SettingValue::Bool(rng.below(2) == 1),
        1 => SettingValue::U32(rng.next() as u32),
        2 => SettingValue::I32(rng.next() as i32),
        3 => SettingValue::F64(rng.f64()),
        4 => SettingValue::Str(rng.string(100)),
        _ => SettingValue::Rgb(rng.f64(), rng.f64(), rng.f64()),
    };
    Setting { namespace: rng.string(40), key: rng.string(40), value }
}

fn server(rng: &mut Rng) -> ServerMsg {
    let serial = rng.next() as u32;
    match rng.below(13) {
        11 => ServerMsg::Apps {
            serial,
            apps: (0..rng.below(4))
                .map(|_| AppInfo {
                    key: rng.string(30),
                    name: rng.string(30),
                    // No icon: one is 4 KiB and the frame 64.
                    icon_side: 0,
                    icon: Vec::new(),
                    responding: rng.below(2) == 1,
                    quitting: rng.below(2) == 1,
                    pids: (0..rng.below(20)).map(|_| rng.next() as u32).collect(),
                })
                .collect(),
        },
        12 => ServerMsg::ServerGpu {
            serial,
            pid: rng.next() as u32,
            clients: (0..rng.below(4))
                .map(|_| GpuClient {
                    driver: rng.string(12),
                    id: rng.next(),
                    pdev: rng.string(20),
                    resident: rng.next(),
                    engines: (0..rng.below(5))
                        .map(|_| GpuEngine {
                            name: rng.string(12),
                            cycles: rng.below(2) == 1,
                            busy: rng.next(),
                            total: rng.next(),
                            capacity: rng.next() as u32,
                        })
                        .collect(),
                })
                .collect(),
        },
        9 => {
            ServerMsg::Places { serial, apps: (0..rng.below(6)).map(|_| (rng.string(30), rng.next() as u32)).collect() }
        }
        0 => ServerMsg::Welcome { version: rng.next() as u32, client_id: rng.next() as u32 },
        1 => ServerMsg::Pong { serial },
        2 => ServerMsg::Done { serial },
        3 => ServerMsg::Error { serial, code: ErrorCode::from_wire(rng.next() as u16), message: rng.string(100) },
        4 => ServerMsg::Outputs {
            serial,
            outputs: (0..rng.below(5)).map(|_| output(rng)).collect(),
            setup: rng.string(20),
        },
        5 => ServerMsg::Settings {
            serial,
            complete: rng.below(2) == 1,
            settings: (0..rng.below(12)).map(|_| setting(rng)).collect(),
        },
        6 => ServerMsg::Notified { serial, id: rng.next() as u32 },
        7 => ServerMsg::NotificationClosed { id: rng.next() as u32, reason: rng.next() as u32 },
        8 => ServerMsg::Inputs {
            serial,
            devices: (0..rng.below(6))
                .map(|_| InputInfo { name: rng.string(60), kind: InputKind::from_wire(rng.next() as u8) })
                .collect(),
            seen: (0..rng.below(5)).map(|_| InputKind::from_wire(rng.next() as u8)).collect(),
        },
        _ => ServerMsg::ActionInvoked { id: rng.next() as u32, key: rng.string(40) },
    }
}

/// Feed `bytes` in random chunks; decode every frame both ways.
fn feed(rng: &mut Rng, reader: &mut FrameReader, bytes: &[u8]) -> Vec<Result<ClientMsg, ()>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let n = (1 + rng.below(64)).min(bytes.len() - i);
        reader.push(&bytes[i..i + n]);
        i += n;
        loop {
            match reader.next_frame() {
                Ok(Some(frame)) => {
                    let _ = ServerMsg::decode(&frame);
                    out.push(ClientMsg::decode(&frame).map_err(|_| ()));
                }
                Ok(None) => break,
                Err(_) => {
                    *reader = FrameReader::new();
                    break;
                }
            }
        }
    }
    out
}

#[test]
fn client_messages_round_trip() {
    let mut rng = Rng::new(1);
    for _ in 0..iters() {
        let m = client(&mut rng);
        let bytes = m.encode().expect("encodes");
        let mut reader = FrameReader::new();
        let got = feed(&mut rng, &mut reader, &bytes);
        assert_eq!(got, vec![Ok(m.clone())], "{m:?}");
        assert_eq!(reader.pending(), 0);
    }
}

#[test]
fn server_messages_round_trip() {
    let mut rng = Rng::new(2);
    for _ in 0..iters() {
        let m = server(&mut rng);
        let bytes = m.encode().expect("encodes");
        let mut reader = FrameReader::new();
        reader.push(&bytes);
        let frame = reader.next_frame().unwrap().expect("one frame");
        assert_eq!(ServerMsg::decode(&frame).unwrap(), m);
        assert_eq!(reader.pending(), 0);
    }
}

#[test]
fn mutated_frames_never_panic() {
    let mut rng = Rng::new(3);
    let mut reader = FrameReader::new();
    for _ in 0..iters() {
        let mut bytes =
            if rng.below(2) == 0 { client(&mut rng).encode().unwrap() } else { server(&mut rng).encode().unwrap() };
        let rounds = 1 + rng.below(4);
        for _ in 0..rounds {
            mutate(&mut rng, &mut bytes);
        }
        let _ = feed(&mut rng, &mut reader, &bytes);
        if reader.pending() > MAX_FRAME + 6 {
            reader = FrameReader::new();
        }
    }
}

#[test]
fn random_frames_never_panic() {
    let mut rng = Rng::new(4);
    let mut reader = FrameReader::new();
    for _ in 0..iters() {
        // A plausible header on random bytes, so the payload decoders run.
        let big = rng.below(10) == 0;
        let payload_len = rng.below(if big { 4000 } else { 40 });
        let len = (payload_len + 2) as u32;
        let mut bytes = len.to_le_bytes().to_vec();
        bytes.extend((rng.next() as u16 % 24).to_le_bytes());
        bytes.extend(rng.bytes(payload_len));
        if rng.below(5) == 0 {
            // Or no header at all.
            let n = rng.below(80);
            bytes = rng.bytes(n);
        }
        let _ = feed(&mut rng, &mut reader, &bytes);
    }
}

/// Window messages (native milestone 1): random and mutated frames, with a
/// random number of real descriptors waiting beside them. Nothing may panic;
/// a message never takes more descriptors than were there; what is refused
/// takes none it does not own (they close when dropped).
#[test]
fn window_messages_with_descriptors() {
    use std::collections::VecDeque;
    use std::os::fd::OwnedFd;
    use vergence_protocol::window::{Bar, Buffer, Damage, Fd, MenuEntry, Node, Place, Tab, WinEvent, WinRequest};
    let mut rng = Rng::new(0x5eed_0f_f1e5);
    let pipe = || Fd::new(vergence_protocol::sock::pipe().unwrap().0);
    // Good messages to mutate from.
    let seeds: Vec<WinRequest> = vec![
        WinRequest::Create {
            serial: 1,
            window: 1,
            role: "main".into(),
            token: String::new(),
            title: "t".into(),
            width: 640.0,
            height: 480.0,
            parent: 0,
            place: Place::Anywhere,
        },
        WinRequest::Attach {
            window: 1,
            buffer: Buffer::Shm { fd: pipe(), width: 64, height: 32, stride: 256, format: 0 },
            damage: vec![Damage { x: 0, y: 0, w: 8, h: 8 }],
        },
        WinRequest::Meaning {
            window: 1,
            focus: 2,
            caret: None,
            nodes: vec![Node {
                id: 2,
                parent: 0,
                role: "button".into(),
                name: "OK".into(),
                value: None,
                states: vec![],
                x: 0.0,
                y: 0.0,
                w: 10.0,
                h: 10.0,
                items: vec!["One".into(), "Two".into()],
            }],
        },
        WinRequest::Copy { input_serial: 3, kinds: vec!["text/plain".into()] },
        WinRequest::Style {
            window: 1,
            kind: vergence_protocol::window::WinKind::Dialog,
            modal: true,
            min: (320.0, 200.0),
            max: (1100.0, 0.0),
            frosted: true,
        },
        WinRequest::Bar {
            window: 1,
            bar: Bar::Tabs {
                tabs: vec![
                    Tab {
                        id: 1,
                        title: "a".into(),
                        closable: true,
                        alert: false,
                        edited: true,
                        sound: None,
                        attention: false,
                    },
                    Tab {
                        id: 2,
                        title: "b".into(),
                        closable: false,
                        alert: true,
                        edited: false,
                        sound: Some(true),
                        attention: true,
                    },
                ],
                front: 2,
                plus: true,
                accent: Some(0xff0000),
                menu: vec![MenuEntry { id: 7, label: "m".into() }],
            },
        },
    ];
    let encoded: Vec<Vec<u8>> = seeds.iter().map(|m| m.encode().unwrap().0).collect();
    let events = [
        WinEvent::Keymap { fd: pipe(), size: 10 }.encode().unwrap().0,
        WinEvent::ClipboardData { serial: 1, fd: pipe() }.encode().unwrap().0,
        WinEvent::TabOut { window: 1, tab: 2, place: Place::Monitor { id: "m".into(), x: 1.0, y: 2.0 } }
            .encode()
            .unwrap()
            .0,
        WinEvent::TabJoin { window: 1, tab: 2, into: 3, to: 0 }.encode().unwrap().0,
    ];
    for round in 0..iters() {
        let mut data = if rng.below(3) == 0 {
            events[rng.below(events.len())].clone()
        } else {
            encoded[rng.below(encoded.len())].clone()
        };
        for _ in 0..rng.below(4) {
            mutate(&mut rng, &mut data);
        }
        let opcode = 100 + rng.below(30) as u16;
        let payload = if data.len() > 6 { &data[6..] } else { &[][..] };
        let waiting = rng.below(4);
        let mut fds: VecDeque<OwnedFd> = (0..waiting).map(|_| vergence_protocol::sock::pipe().unwrap().0).collect();
        let before = fds.len();
        if round % 2 == 0 {
            let _ = WinRequest::decode(opcode, payload, &mut fds);
        } else {
            let _ = WinEvent::decode(opcode, payload, &mut fds);
        }
        assert!(fds.len() <= before);
    }
}

/// The web protocol (web milestone 2): random messages round-trip; mutated
/// and random frames never panic either decoder.
mod web {
    use super::{Rng, iters, mutate};
    use vergence_protocol::web::{
        AcceptedCert, BookmarkInfo, DialogKind, EditCommand, Every, Keep, ListStatus, Policy, ProtectionState,
        Remembered, Security, SelectItem, TrailInfo, VisitInfo, WatchInfo, WebEvent, WebRequest,
    };
    use vergence_protocol::wire::FrameReader;

    fn request(rng: &mut Rng) -> WebRequest {
        let view = rng.next() as u32;
        match rng.below(68) {
            67 => WebRequest::AddBookmarkAt {
                folder: rng.next(),
                index: rng.next() as u32,
                name: rng.string(40),
                uri: rng.string(80),
            },
            66 => WebRequest::RemovePage { uri: rng.string(80) },
            58 => WebRequest::AcceptCertificate { view },
            59 => WebRequest::ForgetCertificate { host: rng.string(40) },
            60 => WebRequest::Download { view, uri: rng.string(80), mark: rng.next() as u32 },
            61 => WebRequest::ReloadFrame { view, uri: rng.string(80) },
            62 => WebRequest::SiteColor { view, on: rng.below(2) == 0 },
            63 => WebRequest::Memory,
            64 => WebRequest::RestoreState {
                view,
                part: (0..rng.below(64)).map(|_| rng.next() as u8).collect(),
                more: rng.below(2) == 0,
                fallback: "https://example.com/".into(),
            },
            55 => WebRequest::Visits { query: rng.string(40), from: rng.next() as u32 },
            56 => WebRequest::SetHistoryDays { days: rng.next() as u32 },
            57 => WebRequest::ClearHistory { since: rng.next(), keep_named: rng.below(2) == 0 },
            54 => WebRequest::ImportBookmarks { path: rng.string(80) },
            48 => WebRequest::Bookmarks { from: rng.next() as u32 },
            49 => WebRequest::AddBookmark { folder: rng.next(), name: rng.string(40), uri: rng.string(80) },
            50 => WebRequest::EditBookmark { id: rng.next(), name: rng.string(40), uri: rng.string(80) },
            51 => WebRequest::MoveBookmark { id: rng.next(), folder: rng.next(), index: rng.next() as u32 },
            52 => WebRequest::RemoveBookmark { id: rng.next() },
            53 => WebRequest::NewFolder { parent: rng.next(), name: rng.string(40) },
            39 => WebRequest::Watch { view, part: rng.below(2) == 0 },
            65 => WebRequest::WatchArea {
                view,
                x: rng.f64(),
                y: rng.f64(),
                width: rng.f64(),
                height: rng.f64(),
                confirm: rng.below(2) == 0,
            },
            45 => WebRequest::Shown { view, shown: rng.below(2) == 0 },
            46 => WebRequest::MayUnload { view },
            47 => WebRequest::RemoveBranch { trail: rng.next(), uri: rng.string(80) },
            40 => WebRequest::Watches,
            41 => WebRequest::SetWatch {
                watch: rng.next(),
                every: [Every::Hour, Every::Day, Every::Week][rng.below(3)],
                notify: rng.below(2) == 0,
            },
            42 => WebRequest::Unwatch { watch: rng.next() },
            43 => WebRequest::CheckWatches,
            44 => WebRequest::SeenWatches,
            34 => WebRequest::BlockedReport,
            35 => WebRequest::Trails { query: rng.string(40) },
            36 => WebRequest::ResumeTrail { view, trail: rng.next() },
            37 => WebRequest::RenameTrail { trail: rng.next(), name: rng.string(60) },
            38 => WebRequest::CloseTrail { trail: rng.next() },
            31 => WebRequest::Mute { view, muted: rng.below(2) == 0 },
            32 => WebRequest::LeaveFullscreen { view },
            33 => WebRequest::SetSiteAutoplay { site: rng.string(60), allow: rng.below(2) == 0 },
            26 => WebRequest::SetSiteData {
                site: rng.string(60),
                keep: [None, Some(Keep::Keep), Some(Keep::UntilQuit), Some(Keep::Forget)][rng.below(4)],
            },
            27 => WebRequest::SetDataDefault { keep: [Keep::Keep, Keep::UntilQuit, Keep::Forget][rng.below(3)] },
            28 => WebRequest::ForgetSite { site: rng.string(60) },
            29 => WebRequest::ForgetPermission { site: rng.string(60), kind: rng.string(20) },
            30 => WebRequest::SiteDataStatus,
            17 => WebRequest::ProtectionStatus,
            18 => WebRequest::SetProtection { on: rng.below(2) == 0 },
            19 => WebRequest::UpdateLists,
            20 => WebRequest::SetSiteProtection { site: rng.string(60), on: rng.below(2) == 0 },
            21 => WebRequest::AddList { name: rng.string(40), address: rng.string(120) },
            22 => WebRequest::RemoveList { address: rng.string(120) },
            23 => WebRequest::MyFilters,
            24 => WebRequest::SetMyFilters { text: rng.string(400) },
            25 => WebRequest::SetExtra { name: rng.string(20), on: rng.below(2) == 0 },
            11 => WebRequest::TopInset { view, points: rng.f64() },
            12 => WebRequest::Edit {
                view,
                command: [
                    EditCommand::Cut,
                    EditCommand::Copy,
                    EditCommand::Paste,
                    EditCommand::SelectAll,
                    EditCommand::Undo,
                    EditCommand::Redo,
                ][rng.below(6)],
            },
            13 => WebRequest::Find {
                view,
                text: rng.string(60),
                case_sensitive: rng.below(2) == 0,
                backwards: rng.below(2) == 0,
            },
            14 => WebRequest::Choose { view, index: rng.next() as i32 },
            15 => WebRequest::Answer {
                view,
                ask: rng.next() as u32,
                yes: rng.below(2) == 0,
                text: rng.string(80),
                remember: rng.below(2) == 0,
            },
            16 => WebRequest::SaveDownload { download: view, path: rng.string(200) },
            0 => WebRequest::Hello { min: rng.next() as u32, max: rng.next() as u32, app_id: rng.string(40) },
            1 => WebRequest::Open {
                view,
                token: rng.string(40),
                policy: Policy { scripts: rng.below(2) == 0, protection: rng.below(2) == 0, trails: rng.below(2) == 0 },
            },
            2 => WebRequest::Load { view, uri: rng.string(300) },
            3 => WebRequest::LoadHtml { view, html: rng.string(2000), base: rng.string(80) },
            4 => WebRequest::Back { view },
            5 => WebRequest::Forward { view },
            6 => WebRequest::Reload { view },
            7 => WebRequest::Stop { view },
            8 => WebRequest::Zoom { view, level: rng.f64(), text_only: rng.below(2) == 0 },
            9 => WebRequest::Close { view },
            _ => WebRequest::Load { view, uri: String::new() },
        }
    }

    fn event(rng: &mut Rng) -> WebEvent {
        let view = rng.next() as u32;
        match rng.below(54) {
            53 => WebEvent::DownloadFailed { view, mark: rng.next() as u32, error: rng.string(60) },
            52 => WebEvent::PagesRemoved { uri: rng.string(80), site: rng.string(40) },
            51 => WebEvent::Places {
                view,
                back: rng.below(2) == 0,
                list: rng.next() as u32,
                places: (0..rng.below(4)).map(|_| (rng.string(80), rng.string(40))).collect(),
                more: rng.below(2) == 0,
            },
            49 => WebEvent::Painted { view },
            48 => WebEvent::Pinch {
                view,
                x: rng.f64(),
                y: rng.f64(),
                scale: rng.f64(),
                phase: [
                    vergence_protocol::window::GesturePhase::Begin,
                    vergence_protocol::window::GesturePhase::Update,
                    vergence_protocol::window::GesturePhase::End,
                    vergence_protocol::window::GesturePhase::Cancel,
                ][rng.below(4) as usize],
            },
            47 => WebEvent::Picture {
                view,
                part: (0..rng.below(64)).map(|_| rng.next() as u8).collect(),
                more: rng.below(2) == 0,
            },
            46 => WebEvent::SavedState {
                view,
                part: (0..rng.below(64)).map(|_| rng.next() as u8).collect(),
                more: rng.below(2) == 0,
            },
            45 => WebEvent::OverMemory { view },
            44 => WebEvent::Memory {
                used: rng.next(),
                budget: rng.next(),
                short: rng.below(2) == 0,
                pages: rng.next() as u32,
            },
            43 => WebEvent::KeysIn { view },
            42 => WebEvent::PageColor {
                view,
                hue: rng.f64(),
                saturation: rng.f64(),
                highlight: rng.f64(),
                theme: rng.below(2) == 0,
            },
            41 => WebEvent::CertificateError {
                view,
                uri: rng.string(60),
                host: rng.string(30),
                problems: rng.next() as u32,
                subject: rng.string(40),
                issuer: rng.string(40),
                not_after: rng.next(),
                fingerprint: rng.string(40),
            },
            39 => WebEvent::Visits {
                query: rng.string(20),
                from: rng.next() as u32,
                more: rng.below(2) == 0,
                days: rng.next() as u32,
                visits: (0..rng.below(4))
                    .map(|_| VisitInfo {
                        uri: rng.string(80),
                        title: rng.string(40),
                        at: rng.next(),
                        trail: rng.next(),
                    })
                    .collect(),
            },
            40 => WebEvent::HistoryCleared,
            38 => WebEvent::Imported {
                bookmarks: rng.next() as u32,
                folders: rng.next() as u32,
                already: rng.next() as u32,
                skipped: rng.next() as u32,
                error: rng.string(40),
            },
            36 => WebEvent::Bookmarks {
                revision: rng.next(),
                total: rng.next() as u32,
                from: rng.next() as u32,
                last_folder: rng.next(),
                items: (0..rng.below(4))
                    .map(|_| BookmarkInfo {
                        id: rng.next(),
                        parent: rng.next(),
                        folder: rng.below(2) == 0,
                        name: rng.string(40),
                        uri: rng.string(80),
                        added: rng.next(),
                    })
                    .collect(),
            },
            37 => WebEvent::BookmarksChanged { revision: rng.next() },
            32 => WebEvent::Watching { view, watch: rng.next(), part: rng.string(40), error: rng.string(20) },
            50 => WebEvent::AreaFound {
                view,
                x: rng.f64(),
                y: rng.f64(),
                width: rng.f64(),
                height: rng.f64(),
                part: rng.string(40),
                error: rng.string(20),
            },
            34 => WebEvent::MayUnload { view, ok: rng.below(2) == 0 },
            35 => WebEvent::NoHistory { view, back: rng.below(2) == 0 },
            33 => WebEvent::Watches {
                watches: (0..rng.below(3))
                    .map(|_| WatchInfo {
                        id: rng.next(),
                        uri: rng.string(80),
                        title: rng.string(40),
                        part: rng.string(40),
                        every: [Every::Hour, Every::Day, Every::Week][rng.below(3)],
                        notify: rng.below(2) == 0,
                        checked: rng.next(),
                        changed: rng.next(),
                        before: rng.string(60),
                        after: rng.string(60),
                        seen: rng.below(2) == 0,
                        error: rng.string(20),
                    })
                    .collect(),
            },
            31 => WebEvent::Trails {
                query: rng.string(20),
                closed: rng.next() as u32,
                trails: (0..rng.below(3))
                    .map(|_| {
                        // One flag a page, as the service sends them.
                        let n = rng.below(4);
                        TrailInfo {
                            id: rng.next(),
                            name: rng.string(40),
                            pages: (0..n).map(|_| (rng.string(80), rng.string(40))).collect(),
                            last: rng.next() as u32,
                            updated: rng.next(),
                            closed: rng.below(2) == 0,
                            branched: (0..n).map(|_| rng.below(2) == 0).collect(),
                        }
                    })
                    .collect(),
            },
            30 => WebEvent::BlockedReport {
                days: rng.next() as u32,
                total: rng.next() as u32,
                sites: (0..rng.below(5)).map(|_| (rng.string(40), rng.next() as u32)).collect(),
            },
            29 => WebEvent::MediaUnsupported {
                view,
                src: rng.string(200),
                kind: rng.string(60),
                playable: rng.below(2) == 0,
            },
            27 => WebEvent::Fullscreen { view, on: rng.below(2) == 0 },
            28 => WebEvent::Playing { view, audio: rng.below(2) == 0, muted: rng.below(2) == 0 },
            26 => WebEvent::SiteData {
                default: [Keep::Keep, Keep::UntilQuit, Keep::Forget][rng.below(3)],
                sites: (0..rng.below(4)).map(|_| (rng.string(40), Keep::Forget)).collect(),
                permissions: (0..rng.below(4))
                    .map(|_| Remembered { site: rng.string(40), kind: rng.string(12), allow: rng.below(2) == 0 })
                    .collect(),
                autoplay: (0..rng.below(3)).map(|_| rng.string(40)).collect(),
                certificates: (0..rng.below(3))
                    .map(|_| AcceptedCert { host: rng.string(30), fingerprint: rng.string(40), not_after: rng.next() })
                    .collect(),
            },
            22 => {
                let n = rng.below(6);
                let lists = (0..n)
                    .map(|_| ListStatus {
                        name: rng.string(30),
                        address: rng.string(80),
                        filters: rng.next() as u32,
                        carried: rng.next() as u32,
                        updated: rng.next(),
                        error: rng.string(40),
                    })
                    .collect();
                WebEvent::Protection {
                    on: rng.below(2) == 0,
                    state: [ProtectionState::Ready, ProtectionState::Fetching, ProtectionState::Compiling]
                        [rng.below(3)],
                    error: rng.string(60),
                    lists,
                    sites_off: (0..rng.below(4)).map(|_| rng.string(40)).collect(),
                    own: (0..rng.below(3)).map(|_| rng.string(80)).collect(),
                    mine: rng.next() as u32,
                    extras: (0..rng.below(3)).map(|_| rng.string(20)).collect(),
                    missing: (0..rng.below(3)).map(|_| (rng.string(20), rng.next() as u32)).collect(),
                }
            }
            23 => WebEvent::Site {
                view,
                site: rng.string(60),
                protection: rng.below(2) == 0,
                keep: [Keep::Keep, Keep::UntilQuit, Keep::Forget][rng.below(3)],
                permissions: (0..rng.below(3)).map(|_| (rng.string(12), rng.below(2) == 0)).collect(),
                autoplay: rng.below(2) == 0,
            },
            24 => WebEvent::MyFilters { text: rng.string(400) },
            25 => WebEvent::Blocked { view, count: rng.next() as u32 },
            10 => WebEvent::Security {
                view,
                level: [Security::Local, Security::Secure, Security::Mixed, Security::Insecure, Security::Broken]
                    [rng.below(5)],
            },
            11 => WebEvent::LoadFailed { view, uri: rng.string(200), message: rng.string(100) },
            12 => WebEvent::NewViewRequested {
                view,
                uri: rng.string(200),
                user: rng.below(2) == 0,
                behind: rng.below(2) == 0,
            },
            13 => WebEvent::CloseRequested { view },
            14 => WebEvent::ContextMenu {
                view,
                x: rng.f64(),
                y: rng.f64(),
                link: rng.string(100),
                image: rng.string(100),
                media: rng.string(100),
                editable: rng.below(2) == 0,
                selection: rng.below(2) == 0,
                frame: rng.string(60),
                frame_title: rng.string(30),
                selected: rng.string(30),
            },
            15 => {
                let n = rng.below(30);
                let items = (0..n)
                    .map(|_| SelectItem {
                        label: rng.string(30),
                        enabled: rng.below(2) == 0,
                        selected: rng.below(2) == 0,
                        group_label: rng.below(2) == 0,
                        group_child: rng.below(2) == 0,
                    })
                    .collect();
                WebEvent::SelectList { view, x: rng.f64(), y: rng.f64(), width: rng.f64(), height: rng.f64(), items }
            }
            16 => WebEvent::PermissionRequested {
                view,
                ask: rng.next() as u32,
                kind: rng.string(20),
                origin: rng.string(80),
            },
            17 => WebEvent::ScriptDialog {
                view,
                ask: rng.next() as u32,
                kind: [DialogKind::Alert, DialogKind::Confirm, DialogKind::Prompt, DialogKind::BeforeUnload]
                    [rng.below(4)],
                message: rng.string(200),
                text: rng.string(50),
            },
            18 => WebEvent::Found { view, matches: rng.next() as u32 },
            19 => WebEvent::Download {
                view,
                download: rng.next() as u32,
                uri: rng.string(200),
                name: rng.string(60),
                mark: rng.next() as u32,
            },
            20 => WebEvent::DownloadProgress { download: view, fraction: rng.f64() },
            21 => WebEvent::DownloadDone { download: view, path: rng.string(200), error: rng.string(60) },
            0 => WebEvent::Welcome { version: rng.next() as u32 },
            1 => WebEvent::Opened { view },
            2 => WebEvent::Refused { view, reason: rng.string(80) },
            3 => WebEvent::Title { view, title: rng.string(200) },
            4 => WebEvent::Address { view, uri: rng.string(300) },
            5 => WebEvent::Progress { view, fraction: rng.f64(), loading: rng.below(2) == 0 },
            6 => WebEvent::History { view, back: rng.below(2) == 0, forward: rng.below(2) == 0 },
            7 => WebEvent::HoveredLink { view, uri: rng.string(300) },
            8 => WebEvent::Crashed { view },
            _ => WebEvent::Closed { view },
        }
    }

    #[test]
    fn web_messages_round_trip() {
        let mut rng = Rng::new(11);
        for _ in 0..iters() {
            let (r, e) = (request(&mut rng), event(&mut rng));
            for (bytes, is_request) in [(r.encode().unwrap(), true), (e.encode().unwrap(), false)] {
                let mut reader = FrameReader::new();
                reader.push(&bytes);
                let f = reader.next_frame().unwrap().expect("one frame");
                if is_request {
                    assert_eq!(WebRequest::decode(&f).unwrap(), r);
                } else {
                    assert_eq!(WebEvent::decode(&f).unwrap(), e);
                }
            }
        }
    }

    #[test]
    fn mutated_web_frames_never_panic() {
        let mut rng = Rng::new(12);
        let mut reader = FrameReader::new();
        for _ in 0..iters() {
            let mut bytes =
                if rng.below(2) == 0 { request(&mut rng).encode().unwrap() } else { event(&mut rng).encode().unwrap() };
            if rng.below(4) == 0 {
                // A plausible header on random bytes.
                let n = rng.below(60);
                bytes = ((n + 2) as u32).to_le_bytes().to_vec();
                bytes.extend((rng.next() as u16 % 124).to_le_bytes());
                bytes.extend(rng.bytes(n));
            }
            for _ in 0..1 + rng.below(4) {
                mutate(&mut rng, &mut bytes);
            }
            reader.push(&bytes);
            loop {
                match reader.next_frame() {
                    Ok(Some(f)) => {
                        let _ = WebRequest::decode(&f);
                        let _ = WebEvent::decode(&f);
                    }
                    Ok(None) => break,
                    Err(_) => {
                        reader = FrameReader::new();
                        break;
                    }
                }
            }
            if reader.pending() > vergence_protocol::wire::MAX_FRAME + 6 {
                reader = FrameReader::new();
            }
        }
    }
}
