//! Vergence's Disks app: the disks, their partitions and file systems, and ZFS pools.
//!
//! Disks milestone 1, step 1: seeing only, as any user may. The
//! readings are this crate's library (sysfs and udev on Linux, GEOM on FreeBSD, `zpool` for
//! pools), read again every five seconds; Open and Eject go through the toolkit's drive actions
//! (the server's, drives milestone 1). Erasing a removable drive is sheet.rs, by vdm. Health
//! (behind Advanced) and the other changes (Rename, Check, Scrub) come in later steps.
//!
//! Start reading: `Disks::view`, then `disk_page` and `pool_page`.
//!
//! Rule: nothing here opens a device or reads a disk's bytes.

mod sheet;
mod writing;

use std::path::Path;
use std::time::Duration;

use vergence_disks::{BtrfsFs, Disk, Kind, Part, Pool, Segment, Vdev, disk_use, scan_running, size_text, volume_for};
use vergence_scene::Color;
use vergence_ui::{AppCommand as C, BarStyle, Role, Seen};
use vergence_widgets::chart::meter;
use vergence_widgets::filedialog::{FileDialog, Filter};
use vergence_widgets::{
    Align, ButtonLook, Chip, Element, Length, Padding, Program, Theme, Waker, Window, button, chip, column, label,
    panel, row, rule, scroll, space, vrule,
};

const APP_ID: &str = "vergence-disks";
const SIDEBAR: f32 = 220.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sel {
    Disk(usize),
    Pool(usize),
}

#[derive(Debug, Clone)]
enum Msg {
    Pick(Sel),
    Part(usize),
    Open(String),
    Eject(String),
    /// The whole drive, mounted or not.
    EjectDrive,
    Erase,
    WriteImage,
}

struct Disks {
    disks: Vec<Disk>,
    pools: Vec<Pool>,
    btrfs: Vec<BtrfsFs>,
    /// What is chosen, kept by name across readings (disks come and go).
    sel: Option<(bool, String)>,
    part: Option<String>,
    /// The last action's outcome, shown under the page's title ("Safe to remove" comes from
    /// the server; this is for a refusal).
    note: String,
    desktop: String,
    /// Whether the window is seen: the thread that reads waits on it.
    seen: std::sync::Arc<Seen>,
    /// The reading thread's latest (disks, pools, btrfs), taken when it wakes the
    /// window; and how to ask it to read again at once (after an eject).
    fresh: Fresh,
    again: Option<std::sync::mpsc::Sender<()>>,
    /// Whether any reading has come yet (before it, "Reading the disks…").
    read_once: bool,
    /// To wake this window, and what a thread has to say: a drive ejected, or how an erase ended
    /// whose own window was closed meanwhile.
    waker: Option<Waker>,
    news: sheet::News,
    /// The image chosen in the file dialog, and the drive it is for.
    picked: std::sync::Arc<std::sync::Mutex<Option<(std::path::PathBuf, Option<u64>)>>>,
}

type Fresh = std::sync::Arc<std::sync::Mutex<Option<(Vec<Disk>, Vec<Pool>, Vec<BtrfsFs>)>>>;

/// How long the window waits for its first reading before it shows without
/// it (APP-29): long enough for lsblk, udev and df on a working machine;
/// a mount that does not answer makes `df` slower than that.
const FIRST_WAIT: Duration = Duration::from_millis(300);

fn reading() -> (Vec<Disk>, Vec<Pool>, Vec<BtrfsFs>) {
    (vergence_disks::disks(), vergence_disks::pools(), vergence_disks::btrfs_volumes())
}

impl Disks {
    fn new() -> Disks {
        let desktop = vergence_config::effective_text_with(vergence_widgets::prefs::desktop_path().as_deref());
        let mut d = Disks {
            disks: Vec::new(),
            pools: Vec::new(),
            btrfs: Vec::new(),
            sel: None,
            part: None,
            note: String::new(),
            desktop,
            seen: Default::default(),
            fresh: Default::default(),
            again: None,
            read_once: false,
            waker: None,
            news: Default::default(),
            picked: Default::default(),
        };
        // The first reading, waited for a moment: on a working machine the
        // window opens with the disks in it. Later ones come from the
        // reading thread (`waker`), never from the window's.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(reading());
        });
        if let Ok((disks, pools, btrfs)) = rx.recv_timeout(FIRST_WAIT) {
            d.take(disks, pools, btrfs);
        }
        d
    }

    fn take(&mut self, disks: Vec<Disk>, pools: Vec<Pool>, btrfs: Vec<BtrfsFs>) {
        self.read_once = true;
        self.disks = disks;
        self.pools = pools;
        self.btrfs = btrfs;
        if self.current().is_none() {
            self.sel = self.disks.first().map(|d| (false, d.name.clone()));
            self.part = None;
        }
    }

    fn current(&self) -> Option<Sel> {
        let (pool, name) = self.sel.as_ref()?;
        if *pool {
            self.pools.iter().position(|p| &p.name == name).map(Sel::Pool)
        } else {
            self.disks.iter().position(|d| &d.name == name).map(Sel::Disk)
        }
    }

    fn group(&self, t: &Theme, title: Option<&str>, rows: Vec<Element<Msg>>) -> Element<Msg> {
        let mut inner = Vec::new();
        for (i, r) in rows.into_iter().enumerate() {
            if i > 0 {
                inner.push(panel(rule()).padding(Padding::hv(0.0, 12.0)).width(Length::FILL));
            }
            inner.push(r);
        }
        let card = panel(column(inner).width(Length::FILL)).color(t.card).radius(10.0).padding(2.0).width(Length::FILL);
        match title {
            Some(h) => column(vec![label(h).size(12.0).dim().weight(600), card]).spacing(6.0).width(Length::FILL),
            None => card,
        }
    }

    fn line(name: &str, value: impl Into<String>) -> Element<Msg> {
        // Values read as data (an identifier, a path) in the monospace family.
        let value = label(value.into()).dim().align(Align::End);
        let value = if DATA_LINES.contains(&name) { value.mono() } else { value };
        Disks::line_with(name, value)
    }

    /// A line whose value is a part of its own (a health chip).
    fn line_with(name: &str, value: Element<Msg>) -> Element<Msg> {
        panel(row(vec![label(name).width(Length::FILL), value]).spacing(16.0).align(Align::Center).width(Length::FILL))
            .padding(Padding::hv(8.0, 12.0))
            .width(Length::FILL)
    }

    fn wide(child: Element<Msg>) -> Element<Msg> {
        panel(child).padding(Padding::hv(10.0, 12.0)).width(Length::FILL)
    }

    /// The partition bar: each segment a button as wide as its share of the disk (a small one
    /// still wide enough to press), tinted by its file system, the chosen one ringed.
    fn bar(&self, t: &Theme, d: &Disk) -> Element<Msg> {
        let segs = d.segments();
        let total = d.size.max(1) as f64;
        let cells: Vec<Element<Msg>> = segs
            .iter()
            .map(|s| {
                let (title, size, fill, msg, chosen) = match s {
                    Segment::Part(i) => {
                        let p = &d.parts[*i];
                        let title = if !p.label.is_empty() {
                            p.label.clone()
                        } else if !p.fs.is_empty() {
                            p.fs.clone()
                        } else {
                            p.name.clone()
                        };
                        let chosen = self.part.as_deref() == Some(p.name.as_str());
                        (title, p.size, fs_color(&p.fs, t), Some(Msg::Part(*i)), chosen)
                    }
                    Segment::Free { size, .. } => {
                        ("Free".to_string(), *size, Color::rgba(t.dim.r, t.dim.g, t.dim.b, 25), None, false)
                    }
                };
                let share = size as f64 / total;
                let weight = ((share * 1000.0).round() as u16).max(40);
                let edge = chosen.then_some((t.accent, 2.0));
                // Words only where there is room for them (EFI, boot and swap
                // side by side wrote over each other); the list under the bar names every one.
                let words: Vec<Element<Msg>> = if share >= 0.12 {
                    vec![label(title.clone()).size(11.0).weight(600), label(size_text(size)).size(10.0).dim()]
                } else {
                    Vec::new()
                };
                let mut b = button(column(words).spacing(2.0).width(Length::FILL))
                    .name(title)
                    .look(ButtonLook::Custom { fill: Some(fill), edge, radius: 6.0 })
                    .padding(Padding::hv(6.0, 8.0))
                    .width(Length::Fill(weight))
                    .height(Length::Fixed(54.0));
                if let Some(m) = msg {
                    b = b.on_press(m);
                }
                b
            })
            .collect();
        row(cells).spacing(3.0).width(Length::FILL)
    }

    /// Every partition by name under the bar, each a row to choose it by: its tint, its label
    /// or name and type, its file system and size.
    fn part_list(&self, t: &Theme, d: &Disk) -> Element<Msg> {
        let mut order: Vec<usize> = (0..d.parts.len()).collect();
        order.sort_by_key(|&i| d.parts[i].start);
        let rows: Vec<Element<Msg>> = order
            .into_iter()
            .map(|i| {
                let p = &d.parts[i];
                let chosen = self.part.as_deref() == Some(p.name.as_str());
                let name = if p.label.is_empty() { p.name.clone() } else { format!("{} ({})", p.label, p.name) };
                let right = [p.fs.as_str(), &size_text(p.size)]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                let swatch = fs_color(&p.fs, t);
                let soft = |l: Element<Msg>| l.dim();
                button(
                    row(vec![
                        panel(space()).color(swatch).radius(3.0).width(Length::Fixed(12.0)).height(Length::Fixed(12.0)),
                        column(vec![label(name.clone()), soft(label(p.ptype.clone()).size(11.0))])
                            .spacing(1.0)
                            .width(Length::FILL),
                        {
                            let mut col = vec![soft(label(right).align(Align::End))];
                            let at = p.mount.clone().unwrap_or_else(|| p.role.clone());
                            if !at.is_empty() {
                                col.push(soft(label(at).size(11.0).align(Align::End)));
                            }
                            column(col).spacing(1.0).align(Align::End)
                        },
                    ])
                    .spacing(10.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
                .look(if chosen { ButtonLook::Selected } else { ButtonLook::Plain })
                .padding(Padding::hv(7.0, 12.0))
                .on_press(Msg::Part(i))
                .width(Length::FILL)
                .name(name)
            })
            .collect();
        self.group(t, Some("Partitions"), rows)
    }

    /// Lets go of a drive on a thread of its own, for what was copied to it is
    /// written first; what `work` then says is shown.
    fn eject(&mut self, work: impl FnOnce() -> String + Send + 'static) {
        self.note = "Ejecting…".into();
        let (news, waker, again) = (self.news.clone(), self.waker.clone(), self.again.clone());
        std::thread::spawn(move || {
            *news.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(work());
            // Read again at once, on the reading thread.
            if let Some(again) = again {
                let _ = again.send(());
            }
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn part_rows(p: &Part, external: bool) -> Vec<Element<Msg>> {
        let mut rows = Vec::new();
        if let Some((total, free)) = p.usage {
            let used = total.saturating_sub(free);
            rows.push(Disks::wide(
                column(vec![
                    label(format!("{} used of {}, {} free", size_text(used), size_text(total), size_text(free))),
                    meter(used as f64 / total.max(1) as f64, 10.0).width(Length::FILL),
                ])
                .spacing(6.0)
                .width(Length::FILL),
            ));
        }
        let mut add = |k: &str, v: &str| {
            if !v.is_empty() {
                rows.push(Disks::line(k, v.to_string()));
            }
        };
        add("File system", &p.fs);
        add("Label", &p.label);
        add("Type", &p.ptype);
        add("Size", &size_text(p.size));
        add("Mounted at", p.mount.as_deref().unwrap_or(""));
        add("In use", &p.role);
        add("Device", &format!("/dev/{}", p.name));
        add("UUID", &p.uuid);
        if p.mount.is_none() && p.role.is_empty() && !p.fs.is_empty() {
            add("Mounted at", "Not mounted");
        }
        if let Some(m) = &p.mount {
            let mut buttons = vec![
                button(label("Open"))
                    .look(ButtonLook::Normal)
                    .padding(Padding::hv(5.0, 14.0))
                    .on_press(Msg::Open(m.clone()))
                    .name("Open"),
            ];
            if external {
                buttons.push(
                    button(label("Eject"))
                        .look(ButtonLook::Normal)
                        .padding(Padding::hv(5.0, 14.0))
                        .on_press(Msg::Eject(m.clone()))
                        .name("Eject"),
                );
            }
            rows.push(Disks::wide(row(buttons).spacing(8.0)));
        }
        rows
    }

    fn disk_page(&self, t: &Theme, d: &Disk) -> Vec<Element<Msg>> {
        let mut v = Vec::new();
        let what = match d.rotational {
            Some(true) => "hard disk",
            Some(false) if d.bus != "USB" => "solid-state disk",
            _ if d.kind == Some(Kind::Image) => "disk image",
            _ => "disk",
        };
        v.push(label(format!("{} {} {}, {}", size_text(d.size), d.bus, what, d.name).replace("  ", " ")).dim());
        if !d.parts.is_empty() {
            v.push(self.bar(t, d));
            v.push(self.part_list(t, d));
            let chosen = self.part.as_ref().and_then(|n| d.parts.iter().find(|p| &p.name == n));
            match chosen {
                Some(p) => v.push(self.group(
                    t,
                    Some(&format!("Partition {}", p.index)),
                    Disks::part_rows(p, d.kind == Some(Kind::External)),
                )),
                None => v.push(label("Choose a partition to see its details.").dim()),
            }
        } else if let Some(w) = &d.whole {
            v.push(self.group(t, Some("The whole disk"), Disks::part_rows(w, d.kind == Some(Kind::External))));
        } else {
            v.push(
                label(
                    "No partitions and no file system: this disk is blank, or holds something this system cannot read.",
                )
                .dim()
                .wrap(),
            );
        }
        let mut seen_btrfs = Vec::new();
        for p in d.parts.iter().chain(d.whole.iter()) {
            if p.fs == "Btrfs"
                && let Some(vol) = volume_for(&self.btrfs, &p.uuid, &p.name)
                && !seen_btrfs.iter().any(|u| u == &vol.uuid)
            {
                seen_btrfs.push(vol.uuid.clone());
                v.push(self.btrfs_group(t, vol));
            }
        }
        if d.seq.is_some() {
            let action = |name: &str, what: &str, word: &str, m: Msg| {
                Disks::wide(
                    row(vec![
                        column(vec![label(name), label(what).size(11.0).dim().wrap()]).spacing(1.0).width(Length::FILL),
                        button(label(word)).padding(Padding::hv(5.0, 14.0)).on_press(m).name(word),
                    ])
                    .spacing(16.0)
                    .align(Align::Center)
                    .width(Length::FILL),
                )
            };
            v.push(self.group(
                t,
                None,
                vec![
                    action("Eject this drive", "Then it is safe to unplug.", "Eject", Msg::EjectDrive),
                    action(
                        "Erase this drive",
                        "Everything on it is lost, and it gets one new, empty volume.",
                        "Erase…",
                        Msg::Erase,
                    ),
                    action(
                        "Write an image to this drive",
                        "Such as an installer that a computer starts from. Everything on the drive is lost.",
                        "Write Image…",
                        Msg::WriteImage,
                    ),
                ],
            ));
        }
        let mut rows = Vec::new();
        let mut add = |k: &str, v: String| {
            if !v.is_empty() {
                rows.push(Disks::line(k, v));
            }
        };
        add("Model", d.model.clone());
        add("Serial number", d.serial.clone());
        add("Firmware", d.firmware.clone());
        add("Connection", d.bus.clone());
        add(
            "Kind",
            match d.rotational {
                Some(true) => "Spinning disk".into(),
                Some(false) => "Solid state".into(),
                None => String::new(),
            },
        );
        add(
            "Partition table",
            match d.scheme.as_str() {
                "GPT" => "GUID (GPT)".into(),
                "MBR" => "Master boot record (MBR)".into(),
                "" if d.whole.is_some() => "None (one file system on the whole disk)".into(),
                s => s.to_string(),
            },
        );
        add("Capacity", format!("{} ({} bytes)", size_text(d.size), group_digits(d.size)));
        add("Temperature", d.temp.map(|c| format!("{c:.0} °C")).unwrap_or_default());
        add("Device", format!("/dev/{}", d.name));
        v.push(self.group(t, Some("This disk"), rows));
        v
    }

    /// A Btrfs volume over all its devices: profiles, allocated and used, and
    /// that free space is only an estimate.
    fn btrfs_group(&self, t: &Theme, vol: &BtrfsFs) -> Element<Msg> {
        let mut rows = Vec::new();
        if !vol.devices.is_empty() {
            rows.push(Disks::line("Devices", vol.devices.join(", ")));
        }
        if !vol.data_profile.is_empty() {
            rows.push(Disks::line("Data", vol.data_profile.clone()));
        }
        if !vol.metadata_profile.is_empty() {
            rows.push(Disks::line("Metadata", vol.metadata_profile.clone()));
        }
        if vol.allocated > 0 {
            rows.push(Disks::line(
                "Allocated",
                format!("{} allocated, {} used", size_text(vol.allocated), size_text(vol.used)),
            ));
        }
        if !vol.doing.is_empty() {
            rows.push(Disks::line("Now", vol.doing.clone()));
        }
        rows.push(Disks::wide(
            label("Free space is an estimate: Btrfs counts copies and reserved metadata apart from the bytes a file can still take.")
                .dim()
                .wrap(),
        ));
        self.group(t, Some("Btrfs"), rows)
    }

    fn pool_page(&self, t: &Theme, p: &Pool) -> Vec<Element<Msg>> {
        let mut v = vec![label(format!("ZFS pool, {}", health_word(&p.health))).dim()];
        let used = p.alloc;
        v.push(self.group(
            t,
            None,
            vec![
                Disks::wide(
                    column(vec![
                        label(format!("{} used of {}, {} free", size_text(used), size_text(p.size), size_text(p.free))),
                        meter(used as f64 / p.size.max(1) as f64, 10.0).width(Length::FILL),
                    ])
                    .spacing(6.0)
                    .width(Length::FILL),
                ),
                Disks::line_with("Health", health_chip(t, &p.health)),
                Disks::line("Errors", if p.errors.is_empty() { "—".into() } else { p.errors.clone() }),
                Disks::line("Last check", scan_words(p)),
            ],
        ));
        let members = vdev_rows(t, &p.tree, 0);
        if !members.is_empty() {
            v.push(self.group(t, Some("Disks in the pool"), members));
        } else if !p.members.is_empty() {
            let flat: Vec<Element<Msg>> =
                p.members.iter().map(|(m, s)| Disks::line_with(m, health_chip(t, s))).collect();
            v.push(self.group(t, Some("Disks in the pool"), flat));
        }
        v
    }
}

fn scan_words(p: &Pool) -> String {
    if p.scan.is_empty() {
        return "Never scrubbed".into();
    }
    let kind = if p.scan.to_ascii_lowercase().contains("resilver") { "Resilver" } else { "Scrub" };
    if vergence_disks::scan_paused(&p.scan) {
        return match vergence_disks::scan_percent_words(&p.scan) {
            Some(n) => format!("{kind} paused, {n} done"),
            None => format!("{kind} paused"),
        };
    }
    if scan_running(&p.scan) {
        if let Some(n) = vergence_disks::scan_percent_words(&p.scan) {
            return format!("{kind} under way, {n} done");
        }
        return p.scan.clone();
    }
    p.scan.clone()
}

fn vdev_rows(t: &Theme, tree: &[Vdev], depth: usize) -> Vec<Element<Msg>> {
    let mut rows = Vec::new();
    for v in tree {
        let pad = "    ".repeat(depth);
        let title = format!("{pad}{}", vdev_row_name(v));
        let errs = v.read_errors + v.write_errors + v.cksum_errors;
        let value = if v.state.is_empty() && errs == 0 {
            label("").dim()
        } else if errs == 0 {
            health_chip(t, &v.state)
        } else {
            row(vec![
                health_chip(t, &v.state),
                label(format!("{} read, {} write, {} checksum", v.read_errors, v.write_errors, v.cksum_errors)).dim(),
            ])
            .spacing(8.0)
            .align(Align::Center)
        };
        rows.push(Disks::line_with(&title, value));
        rows.extend(vdev_rows(t, &v.children, depth + 1));
    }
    rows
}

/// Log, Cache and Spares stand alone. A mirror or RAID-Z keeps its name, which
/// tells mirror-0 from mirror-1.
fn vdev_row_name(v: &Vdev) -> String {
    match v.kind.as_str() {
        "disk" => v.name.clone(),
        "log" | "cache" | "spare"
            if v.name.eq_ignore_ascii_case("logs")
                || v.name.eq_ignore_ascii_case("cache")
                || v.name.eq_ignore_ascii_case("spares")
                || v.name.eq_ignore_ascii_case(&v.kind) =>
        {
            vdev_title(&v.kind).into()
        }
        _ => format!("{} ({})", vdev_title(&v.kind), v.name),
    }
}

fn vdev_title(kind: &str) -> &'static str {
    match kind {
        "mirror" => "Mirror",
        "raidz" => "RAID-Z",
        "draid" => "dRAID",
        "replacing" => "Replacing",
        "spare" => "Spares",
        "log" => "Log",
        "cache" => "Cache",
        "special" => "Special",
        "dedup" => "Dedup",
        _ => "Disk",
    }
}

/// A file system's tint for the bar: light enough under the page's text in either scheme.
fn fs_color(fs: &str, t: &Theme) -> Color {
    let a = if t.dark { 90 } else { 70 };
    let (r, g, b) = match fs {
        "Btrfs" | "ext4" | "ext3" | "ext2" | "XFS" | "ext2/3/4" | "F2FS" => (66, 133, 244),
        "ZFS" | "UFS" => (52, 168, 83),
        "FAT32" | "FAT16" | "FAT12" | "exFAT" => (240, 150, 40),
        "NTFS" => (0, 150, 200),
        "Swap" => (150, 150, 150),
        s if s.starts_with("Encrypted") => (150, 90, 200),
        _ => (t.dim.r, t.dim.g, t.dim.b),
    };
    Color::rgba(r, g, b, a)
}

/// The lines whose values are data, shown in the monospace family.
const DATA_LINES: [&str; 5] = ["Serial number", "Firmware", "Device", "UUID", "Mounted at"];

/// A pool's or a disk's health as a chip: its words, in green while it is
/// well, orange while it runs short, red when it has failed.
fn health_chip(t: &Theme, h: &str) -> Element<Msg> {
    let kind = match h {
        "ONLINE" => Chip::Good,
        "DEGRADED" | "SUSPENDED" => Chip::Warn,
        "FAULTED" | "OFFLINE" | "UNAVAIL" | "REMOVED" => Chip::Bad,
        _ => Chip::Note,
    };
    chip(t, health_word(h), kind)
}

fn health_word(h: &str) -> String {
    match h {
        "ONLINE" => "Healthy".into(),
        "DEGRADED" => "Degraded: a disk is missing or failing".into(),
        "FAULTED" => "Faulted".into(),
        "OFFLINE" => "Offline".into(),
        "UNAVAIL" => "Not available".into(),
        "REMOVED" => "Removed".into(),
        "SUSPENDED" => "Suspended: I/O failures".into(),
        "AVAIL" => "Available".into(),
        o => o.to_string(),
    }
}

fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

impl Program for Disks {
    type Message = Msg;

    fn title(&self) -> String {
        "Disks".into()
    }

    fn app_id(&self) -> String {
        APP_ID.into()
    }

    fn theme(&self) -> Theme {
        Theme::from_desktop(&self.desktop, false, "[disks]")
    }

    fn bar_style(&self) -> Option<BarStyle> {
        Some(vergence_ui::bar_style_setting(&self.desktop, "[disks]", BarStyle::Light))
    }

    fn view(&self, t: &Theme) -> Element<Msg> {
        let cur = self.current();
        let mut side: Vec<Element<Msg>> = Vec::new();
        let groups = [(Kind::Internal, "Internal"), (Kind::External, "External"), (Kind::Image, "Disk images")];
        let entry = |title: String, sub: String, sel: Sel| -> Element<Msg> {
            let here = cur == Some(sel);
            button(
                column(vec![label(title.clone()).wrap().width(Length::FILL), label(sub).size(11.0).dim()])
                    .spacing(1.0)
                    .width(Length::FILL),
            )
            .look(if here { ButtonLook::Selected } else { ButtonLook::Plain })
            .padding(Padding::hv(6.0, 10.0))
            .on_press(Msg::Pick(sel))
            .width(Length::FILL)
            .name(title)
        };
        for (kind, heading) in groups {
            let items: Vec<(usize, &Disk)> =
                self.disks.iter().enumerate().filter(|(_, d)| d.kind == Some(kind)).collect();
            if items.is_empty() {
                continue;
            }
            side.push(panel(label(heading).size(11.0).dim().weight(600)).padding(Padding::hv(8.0, 10.0)));
            let described: Vec<(usize, String, String, &Disk)> = items
                .iter()
                .map(|&(i, d)| {
                    let title = if d.model.is_empty() { d.name.clone() } else { d.model.clone() };
                    let mut sub = format!("{} {}", size_text(d.size), d.bus).trim().to_string();
                    if let Some(u) = disk_use(d) {
                        sub = format!("{sub}, {u}");
                    }
                    (i, title, sub, d)
                })
                .collect();
            for (i, title, sub, d) in &described {
                // Two disks of one model and one use (two blank sticks) still need telling apart.
                let twin = described.iter().filter(|(_, t, s, _)| t == title && s == sub).count() > 1;
                let sub = if twin { format!("{sub}, {}", d.name) } else { sub.clone() };
                side.push(entry(title.clone(), sub, Sel::Disk(*i)));
            }
        }
        if !self.pools.is_empty() {
            side.push(panel(label("Pools").size(11.0).dim().weight(600)).padding(Padding::hv(8.0, 10.0)));
            for (i, p) in self.pools.iter().enumerate() {
                side.push(entry(p.name.clone(), format!("{} ZFS", size_text(p.size)), Sel::Pool(i)));
            }
        }
        let sidebar = panel(scroll(column(side).spacing(2.0).width(Length::FILL)))
            .color(t.sidebar)
            .padding(Padding { top: 6.0 + t.top, bottom: 12.0, left: 10.0, right: 10.0 })
            .radius(0.0)
            .width(Length::Fixed(SIDEBAR))
            .height(Length::FILL);
        let (title, body) = match cur {
            Some(Sel::Disk(i)) => {
                let d = &self.disks[i];
                (if d.model.is_empty() { d.name.clone() } else { d.model.clone() }, self.disk_page(t, d))
            }
            Some(Sel::Pool(i)) => (self.pools[i].name.clone(), self.pool_page(t, &self.pools[i])),
            // Before the first reading: said, never "no disks" (APP-29).
            None if !self.read_once => ("Disks".into(), vec![label("Reading the disks…").dim()]),
            None => ("Disks".into(), vec![label("No disks found.").dim()]),
        };
        let mut all = vec![label(title.clone()).size(18.0).weight(700)];
        if !self.note.is_empty() {
            all.push(label(self.note.clone()).dim().wrap());
        }
        all.extend(body);
        let page = scroll(
            panel(column(all).spacing(16.0).width(Length::FILL))
                .padding(Padding { top: 18.0 + t.top, bottom: 22.0, left: 22.0, right: 22.0 })
                .width(Length::FILL),
        )
        .name(title);
        row(vec![
            sidebar,
            vrule().color(t.line),
            page.width(Length::FILL).height(Length::FILL),
            space().width(Length::Fixed(0.0)),
        ])
        .width(Length::FILL)
        .height(Length::FILL)
    }

    fn update(&mut self, m: Msg, window: &mut Window) {
        match m {
            Msg::Pick(s) => {
                self.sel = Some(match s {
                    Sel::Disk(i) => (false, self.disks[i].name.clone()),
                    Sel::Pool(i) => (true, self.pools[i].name.clone()),
                });
                self.part = None;
                self.note.clear();
            }
            Msg::Part(i) => {
                if let Some(Sel::Disk(d)) = self.current() {
                    self.part = self.disks[d].parts.get(i).map(|p| p.name.clone());
                }
            }
            Msg::Open(path) => {
                if let Err(e) = std::process::Command::new("vergence-files").arg(&path).spawn() {
                    self.note = format!("Could not open FileView: {e}");
                }
            }
            Msg::Eject(path) => {
                self.eject(move || match vergence_widgets::files::eject(Path::new(&path)) {
                    Ok(_) => String::new(),
                    Err(e) => format!("Could not eject: {e}"),
                });
            }
            Msg::EjectDrive => {
                if let Some(Sel::Disk(i)) = self.current() {
                    let disk = self.disks[i].clone();
                    self.eject(move || {
                        let (Ok(said) | Err(said)) = vergence_disks::erase::eject(&disk);
                        said
                    });
                }
            }
            Msg::Erase => {
                if let Some(Sel::Disk(i)) = self.current() {
                    self.note.clear();
                    let (disk, again) = (self.disks[i].clone(), self.again.clone());
                    let sheet = sheet::Sheet::new(APP_ID, disk, self.waker.clone(), again, self.news.clone());
                    window.open_window(vergence_widgets::window(sheet));
                }
            }
            Msg::WriteImage => {
                if let Some(Sel::Disk(i)) = self.current() {
                    self.note.clear();
                    let (picked, waker, seq) = (self.picked.clone(), self.waker.clone(), self.disks[i].seq);
                    let done = move |paths: Vec<std::path::PathBuf>| {
                        let Some(p) = paths.into_iter().next() else { return };
                        *picked.lock().unwrap_or_else(|e| e.into_inner()) = Some((p, seq));
                        if let Some(w) = waker {
                            w.wake();
                        }
                    };
                    let kinds = vec![
                        Filter::new("Disk images (.iso, .img)", &["*.iso", "*.img"]),
                        Filter::new("All files", &[]),
                    ];
                    let d = FileDialog::open(APP_ID, "Write Image", self.theme(), done).accept("Choose").filters(kinds);
                    window.open_window(vergence_widgets::window(d));
                }
            }
        }
        window.redraw();
    }

    /// A reading every five seconds (or at once when asked: an eject), made on
    /// a thread of its own and handed to the window as it wakes it (APP-29:
    /// `df`, `lsblk` and `zpool` are programs, and a mount that never answers
    /// holds `df`). Only while the window is seen: minimized, or with the
    /// session locked, the thread sleeps and the disks and pools are not
    /// asked (the toolkit's [`Seen`]). Seen again, it reads at once, so a
    /// drive plugged in meanwhile is there.
    fn waker(&mut self, waker: Waker) {
        let (seen, fresh) = (self.seen.clone(), self.fresh.clone());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        self.again = Some(tx);
        self.waker = Some(waker.clone());
        let first = !self.read_once;
        std::thread::spawn(move || {
            let mut now = first;
            loop {
                if !now {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                now = false;
                if !seen.is_seen() {
                    seen.wait();
                }
                let r = reading();
                *fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                waker.wake();
            }
        });
    }

    fn seen(&mut self, seen: bool, _window: &mut Window) {
        self.seen.set(seen);
    }

    fn woken(&mut self, window: &mut Window) -> bool {
        let picked = self.picked.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((path, seq)) = picked {
            let w = writing::Writing::new(APP_ID, &path, self.disks.clone(), seq);
            window.open_window(vergence_widgets::window(w));
        }
        let news = self.news.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        let told = news.is_some();
        if let Some(news) = news {
            self.note = news;
        }
        let Some((disks, pools, btrfs)) = self.fresh.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return told;
        };
        let changed = !self.read_once || (&disks, &pools, &btrfs) != (&self.disks, &self.pools, &self.btrfs);
        self.take(disks, pools, btrfs);
        changed || told
    }

    fn commands(&self) -> Option<(bool, Vec<C>)> {
        Some((false, vec![C::role(1, Role::About), C::role(2, Role::CloseWindow)]))
    }

    fn command(&mut self, id: u32, window: &mut Window) {
        if id == 2 {
            return window.close();
        }
        // Disks is packaged with a version of its own: its About says it.
        if id == 1 {
            let about = vergence_widgets::about::About::new(
                APP_ID,
                "Disks",
                env!("CARGO_PKG_VERSION"),
                "The disks, their partitions, file systems and pools.",
                self.theme(),
            );
            window.open_window(vergence_widgets::window(about));
        }
    }

    fn under_bar(&self) -> bool {
        true
    }

    fn style(&self) -> vergence_ui::Style {
        vergence_ui::Style { kind: vergence_ui::WinKind::Sidebar, min: (680.0, 440.0), ..Default::default() }
    }

    fn bar_row(&self) -> Option<vergence_widgets::BarRow> {
        Some(vergence_widgets::BarRow::title().from(SIDEBAR))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("vergence-disks {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // `--list`: what the window would show, as text (for checking a machine over ssh).
    if args.iter().any(|a| a == "--list") {
        for d in vergence_disks::disks() {
            println!(
                "{} {:?} {} {} {} scheme={} temp={:?} serial={} fw={}",
                d.name,
                d.kind,
                d.bus,
                d.model,
                size_text(d.size),
                d.scheme,
                d.temp,
                d.serial,
                d.firmware
            );
            for p in d.parts.iter().chain(d.whole.iter()) {
                println!(
                    "  {} #{} start={} {} fs={} label={:?} type={} mount={:?} usage={:?} role={:?} aliases={:?}",
                    p.name,
                    p.index,
                    p.start,
                    size_text(p.size),
                    p.fs,
                    p.label,
                    p.ptype,
                    p.mount,
                    p.usage,
                    p.role,
                    p.aliases
                );
            }
        }
        for p in vergence_disks::pools() {
            println!(
                "pool {} {} {} alloc={} health={} members={:?} scan={:?} errors={:?} tree={}",
                p.name,
                size_text(p.size),
                p.size,
                p.alloc,
                p.health,
                p.members,
                p.scan,
                p.errors,
                p.tree.len()
            );
        }
        for v in vergence_disks::btrfs_volumes() {
            println!(
                "btrfs {} devices={:?} data={} metadata={} allocated={} used={} doing={:?}",
                v.uuid, v.devices, v.data_profile, v.metadata_profile, v.allocated, v.used, v.doing
            );
        }
        return;
    }
    // Asked for by FileView: the one window, without Disks'. An image's file, or
    // where the drive to erase is mounted.
    let size = (sheet::MIN.0 as u32, sheet::SHORT);
    let ran = match args.get(1..).unwrap_or_default() {
        [what, path] if what == "--write" => {
            let mut w = writing::Writing::new(APP_ID, path.as_ref(), vergence_disks::disks(), None);
            w.alone = true;
            vergence_widgets::run(w, size)
        }
        [what, path] if what == "--erase" => {
            let all = vergence_disks::image::drives(vergence_disks::disks());
            let on = |d: &Disk| d.parts.iter().chain(d.whole.iter()).any(|p| p.mount.as_ref() == Some(path));
            match all.into_iter().find(on) {
                Some(d) => {
                    let mut s = sheet::Sheet::new(APP_ID, d, None, None, Default::default());
                    s.alone = true;
                    vergence_widgets::run(s, size)
                }
                None => {
                    let why = "Only a USB drive or a memory card can be erased.";
                    vergence_widgets::words::card(APP_ID, "This drive cannot be erased here", why);
                    Ok(())
                }
            }
        }
        _ => vergence_widgets::run(Disks::new(), (900, 640)),
    };
    writing::wait();
    if let Err(e) = ran {
        eprintln!("vergence-disks: {e}");
        std::process::exit(1);
    }
}
