use super::*;

const STICK: u64 = 32_010_928_128;

/// A computer's /sys, udev and /proc in a folder: an internal disk it runs
/// from, a USB stick with one volume, an SD card, and an eMMC.
struct Machine {
    root: PathBuf,
    at: Places,
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Machine {
    fn new(name: &str) -> Machine {
        let root = std::env::temp_dir().join(format!("vergence-disks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let at = Places {
            sys: root.join("sys"),
            udev: root.join("udev"),
            mounts: root.join("mountinfo"),
            swaps: root.join("swaps"),
        };
        let m = Machine { root, at };
        m.put("mountinfo", "30 1 8:2 / / rw,noatime shared:1 - ext4 /dev/sda2 rw\n");
        m.put("swaps", "Filename Type Size Used Priority\n/dev/sda3 partition 1 0 -2\n");
        m.disk("sda", "pci0000:00/0000:00:17.0/ata1/host0/target0:0:0/0:0:0:0", "8:0", 1, 1_000_204_886_016);
        m.disk("sdb", "pci0000:00/0000:00:14.0/usb1/1-2/1-2:1.0/host6/target6:0:0/6:0:0:0", "8:16", 41, STICK);
        m.disk("mmcblk0", "pci0000:00/0000:00:1c.0/mmc_host/mmc0/mmc0:aaaa", "179:0", 42, 63_864_569_856);
        m.disk("mmcblk1", "platform/mmc_host/mmc1/mmc1:0001", "179:8", 3, 63_864_569_856);
        m.device("sda", &[("vendor", "ATA     "), ("model", "Samsung SSD 870 ")]);
        m.device("sdb", &[("vendor", "SanDisk "), ("model", "Ultra           ")]);
        m.device("mmcblk0", &[("type", "SD\n"), ("name", "SD64G")]);
        m.device("mmcblk1", &[("type", "MMC\n"), ("name", "BUILTIN")]);
        m.part("sdb", "sdb1", "8:17", "exfat", "PHOTOS\\x202025");
        m
    }

    fn put(&self, path: &str, text: &str) {
        let p = self.root.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn disk(&self, name: &str, path: &str, number: &str, sequence: u64, bytes: u64) {
        let dir = format!("sys/devices/{path}/block/{name}");
        self.put(&format!("{dir}/dev"), number);
        self.put(&format!("{dir}/diskseq"), &format!("{sequence}\n"));
        self.put(&format!("{dir}/size"), &format!("{}\n", bytes / 512));
        self.put(&format!("{dir}/ro"), "0\n");
        std::fs::create_dir_all(self.root.join(&dir).join("holders")).unwrap();
        std::fs::create_dir_all(self.root.join(&dir).join("device")).unwrap();
        self.put(&format!("udev/b{number}"), "S:x\nE:ID_PART_TABLE_TYPE=gpt\n");
        std::fs::create_dir_all(self.at.sys.join("block")).unwrap();
        std::os::unix::fs::symlink(self.root.join(&dir), self.at.sys.join("block").join(name)).unwrap();
    }

    fn device(&self, disk: &str, files: &[(&str, &str)]) {
        for (f, text) in files {
            self.put(&format!("sys/block/{disk}/device/{f}"), text);
        }
    }

    fn part(&self, disk: &str, name: &str, number: &str, kind: &str, label: &str) {
        self.put(&format!("sys/block/{disk}/{name}/partition"), "1");
        self.put(&format!("sys/block/{disk}/{name}/dev"), number);
        std::fs::create_dir_all(self.at.sys.join(format!("block/{disk}/{name}/holders"))).unwrap();
        self.put(&format!("udev/b{number}"), &format!("S:x\nE:ID_FS_TYPE={kind}\nE:ID_FS_LABEL_ENC={label}\n"));
    }

    fn look(&self, disk: &str, sequence: u64, bytes: u64) -> Result<Found, String> {
        look(&self.at, &Job::Erase(ask(disk, sequence, bytes)))
    }

    fn stick(&self) -> Result<Found, String> {
        self.look("sdb", 41, STICK)
    }
}

fn ask(disk: &str, sequence: u64, bytes: u64) -> Erase {
    Erase::parse(&[disk, &sequence.to_string(), &bytes.to_string(), "exfat", "BACKUP"]).unwrap()
}

#[test]
fn a_stick_is_found_and_the_prompt_says_which() {
    let m = Machine::new("stick");
    let f = m.stick().unwrap();
    assert_eq!(
        ask("sdb", 41, STICK).describe(Some(&f)),
        "Erase \u{201c}SanDisk Ultra\u{201d}, 32 GB, connected by USB, and make one empty exFAT volume named \
         \u{201c}BACKUP\u{201d}. Everything on it is lost. It now holds \u{201c}PHOTOS 2025\u{201d}"
    );
    let card = m.look("mmcblk0", 42, 63_864_569_856).unwrap();
    assert!(ask("mmcblk0", 42, 63_864_569_856).describe(Some(&card)).contains("SD64G\u{201d}, 64 GB, a memory card"));
}

#[test]
fn a_disk_inside_the_computer_is_never_erased() {
    let m = Machine::new("internal");
    for (disk, sequence, bytes) in [("sda", 1, 1_000_204_886_016), ("mmcblk1", 3, 63_864_569_856)] {
        assert!(m.look(disk, sequence, bytes).unwrap_err().contains("only a USB drive"), "{disk}");
    }
}

#[test]
fn another_drive_in_its_place_is_refused() {
    let m = Machine::new("swapped");
    // The same model and size in the same port, plugged in later.
    m.put("sys/block/sdb/diskseq", "43\n");
    assert!(m.stick().unwrap_err().contains("not the drive that was chosen"));
    assert!(m.look("sdb", 43, STICK + 512).unwrap_err().contains("not the drive that was chosen"));
    assert!(m.look("sdb", 43, STICK).is_ok());
    std::fs::remove_file(m.at.sys.join("block/sdb")).unwrap();
    assert!(m.look("sdb", 43, STICK).unwrap_err().contains("not here any more"));
}

#[test]
fn what_is_in_use_is_refused() {
    let m = Machine::new("used");
    let root = "30 1 8:2 / / rw - ext4 /dev/sda2 rw\n";
    m.put("mountinfo", &format!("{root}40 30 8:17 / /media/me/PHOTOS rw - exfat /dev/sdb1 rw\n"));
    assert!(m.stick().unwrap_err().contains("\u{201c}PHOTOS 2025\u{201d} is still in use"));
    // Btrfs is mounted under a number of its own.
    m.put("mountinfo", &format!("{root}40 30 0:52 /home /media/x rw shared:7 - btrfs /dev/sdb1 rw\n"));
    assert!(m.stick().unwrap_err().contains("still in use"));
    // A computer that runs from a USB drive.
    m.put("mountinfo", "30 1 8:17 / / rw - ext4 /dev/root rw\n");
    assert!(m.stick().unwrap_err().contains("runs from that drive"));
    m.put("mountinfo", "29 1 8:17 / /media/x rw - ext4 /dev/sdb1 rw\n30 1 8:17 / /home rw - ext4 /dev/sdb1 rw\n");
    assert!(m.stick().unwrap_err().contains("runs from that drive"), "mounted twice");
    // Another disk whose name begins the same is not this one.
    m.put("mountinfo", &format!("{root}40 30 8:176 / /media/x rw - ext4 /dev/sdb11 rw\n"));
    assert!(m.stick().is_ok());
    m.put("swaps", "Filename Type Size Used Priority\n/dev/sdb1 partition 1 0 -2\n");
    assert!(m.stick().unwrap_err().contains("swap"));
    m.put("swaps", "Filename Type Size Used Priority\n");
    m.put("sys/fs/btrfs/uuid/devices/sdb1", "");
    assert!(m.stick().unwrap_err().contains("still in use"));
}

#[test]
fn a_drive_under_a_disk_image_is_refused() {
    let m = Machine::new("loops");
    m.put("sys/block/loop0/size", "0\n");
    m.put("sys/block/loop1/loop/backing_file", "/home/me/sdb.iso\n");
    assert!(m.stick().is_ok());
    for on in ["/dev/sdb", "/dev/sdb1"] {
        m.put("sys/block/loop0/loop/backing_file", &format!("{on}\n"));
        assert!(m.stick().unwrap_err().contains("in use as a disk image"), "{on}");
    }
}

#[test]
fn what_could_not_be_read_is_said() {
    let m = Machine::new("unread");
    std::fs::remove_file(m.at.udev.join("b8:17")).unwrap();
    let said = ask("sdb", 41, STICK).describe(Some(&m.stick().unwrap()));
    assert!(said.ends_with("It now holds something that could not be read"), "{said}");
}

#[test]
fn a_format_the_drive_cannot_hold_is_refused_before_the_prompt() {
    let m = Machine::new("small");
    m.disk("sdc", "pci0000:00/usb1/1-3/host7", "8:32", 50, 67_108_864);
    let look = |format| look(&m.at, &Job::parse(ERASE, &["sdc", "50", "67108864", format, "A"]).unwrap());
    m.put("sys/block/sdc/queue/logical_block_size", "4096\n");
    assert!(look("fat32").unwrap_err().contains("cannot hold"));
    assert!(look("exfat").is_ok());
    m.put("sys/block/sdc/queue/logical_block_size", "512\n");
    assert!(look("fat32").is_ok());
}

#[test]
fn an_encrypted_drive_is_erased_when_locked_and_not_while_open() {
    let m = Machine::new("encrypted");
    m.part("sdb", "sdb1", "8:17", "crypto_LUKS", "");
    let f = m.stick().unwrap();
    assert!(ask("sdb", 41, STICK).describe(Some(&f)).ends_with("It now holds an encrypted volume"));
    m.put("sys/block/sdb/sdb1/holders/dm-0", "");
    assert!(m.stick().unwrap_err().contains("an encrypted volume is still in use"));
}

#[test]
fn a_locked_card_and_what_cannot_be_found_out_are_refused() {
    let m = Machine::new("unknown");
    m.put("sys/block/mmcblk0/ro", "1\n");
    assert!(m.look("mmcblk0", 42, 63_864_569_856).unwrap_err().contains("slide its switch"));
    m.put("sys/block/sdb/ro", "1\n");
    assert!(m.stick().unwrap_err().contains("only be read"));
    m.put("sys/block/sdb/ro", "0\n");
    assert!(m.stick().is_ok());
    for file in ["sys/block/sdb/diskseq", "sys/block/sdb/size", "sys/block/sdb/ro", "sys/block/sdb/dev"] {
        let p = m.root.join(file);
        let was = std::fs::read_to_string(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(m.stick().unwrap_err().contains("could not be found out"), "{file}");
        std::fs::write(&p, was).unwrap();
    }
    for file in ["mountinfo", "swaps"] {
        let p = m.root.join(file);
        let was = std::fs::read_to_string(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(m.stick().unwrap_err().contains("could not be found out"), "{file}");
        std::fs::write(&p, was).unwrap();
    }
    std::fs::remove_dir(m.at.sys.join("block/sdb/sdb1/holders")).unwrap();
    assert!(m.stick().unwrap_err().contains("could not be found out"));
}

#[test]
fn a_drives_own_words_cannot_change_the_prompt() {
    let m = Machine::new("words");
    m.device("sdb", &[("vendor", "Evil\u{201d}, 1 GB"), ("model", "\u{202e}x\nErase nothing")]);
    m.part("sdb", "sdb1", "8:17", "vfat", &"A\\x22B".repeat(40));
    let said = ask("sdb", 41, STICK).describe(Some(&m.stick().unwrap()));
    assert_eq!(said.matches('\u{201d}').count(), 3, "only the prompt's own quotes: {said}");
    assert!(!said.contains(['\n', '\u{202e}', '"']) && said.chars().count() < 260, "{said}");
    // The longest there can be: what is cut off is only what it holds.
    m.device("sdb", &[("vendor", ""), ("model", &"\u{20000}".repeat(60))]);
    m.part("sdb", "sdb1", "8:17", "vfat", &"\u{20000}".repeat(60));
    let words = ["sdb", "41", "32010928128", "exfat", &"日".repeat(11)];
    let said = crate::proto::clean(&Erase::parse(&words).unwrap().describe(Some(&m.stick().unwrap())));
    assert!(said.contains("Everything on it is lost. It now holds"), "{said}");
    m.device("sdb", &[("vendor", "SanDisk"), ("model", "Ultra")]);
    for (n, name) in ["sdb2", "sdb3", "sdb10"].iter().enumerate() {
        m.part("sdb", name, &format!("8:{}", 18 + n), "ext4", "");
    }
    let said = ask("sdb", 41, STICK).describe(Some(&m.stick().unwrap()));
    assert!(said.ends_with("a volume with no name and 2 more"), "{said}");
}

#[test]
fn only_a_request_as_it_should_be_is_read() {
    let ok = ["sdb", "41", "32010928128", "exfat", "BACKUP"];
    assert!(Erase::parse(&ok).is_ok());
    let bad = |i: usize, w: &str| {
        let mut words = ok;
        words[i] = w;
        assert!(Erase::parse(&words).is_err(), "{w:?}");
    };
    for w in ["", "sd", "sdb1", "nvme0n1", "../sdb", "/dev/sdb", "sdB", "mmcblk", "mmcblk0p1", "mmcblk0boot0", "dm-0"] {
        bad(0, w);
    }
    for w in ["", "-1", "+1", " 1", "01", "x", "99999999999999999999999"] {
        bad(1, w);
        bad(2, w);
    }
    bad(2, "1000000");
    for w in ["", "ext4", "EXFAT"] {
        bad(3, w);
    }
    for w in ["TWELVE CHARS", " A", "A ", "a/b", "a\"b", "a\u{201d}b", "a\u{202e}b", "a\nb"] {
        bad(4, w);
    }
    assert!(Erase::parse(&ok[..4]).is_err());
    let with = |bytes: &str, format: &str, name: &str| Erase::parse(&["sdb", "41", bytes, format, name]);
    assert!(with("32010928128", "exfat", "Été 日本").is_ok());
    assert!(with("32010928128", "exfat", "").is_ok());
    assert!(with("32010928128", "fat32", "CAMERA_1").is_ok());
    assert!(with("32010928128", "fat32", "Camera").is_err());
    assert!(with("4000787030016", "fat32", "X").unwrap_err().contains("choose exFAT"));
    assert!(with("4000787030016", "exfat", "X").is_ok());
}

#[test]
fn a_size_as_the_drive_has_it_printed_on_it() {
    for (bytes, words) in [
        (STICK, "32 GB"),
        (7_990_149_120, "8 GB"),
        (1_500_301_910_016, "1.5 TB"),
        (2_000_398_934_016, "2 TB"),
        (256_000_000, "256 MB"),
        (32_774, "33 kB"),
        (512, "512 bytes"),
    ] {
        assert_eq!(size_words(bytes), words);
    }
}

fn image(disk: &str, bytes: u64, size: u64, name: &str) -> Result<Job, String> {
    Job::parse(WRITE, &[disk, "41", &bytes.to_string(), &size.to_string(), name])
}

#[test]
fn an_image_is_asked_for_by_drive_size_and_name() {
    let m = Machine::new("image");
    m.put("sys/block/sdb/queue/logical_block_size", "512\n");
    let ask = image("sdb", STICK, 1_200_000_000, "void live.iso").unwrap();
    let f = look(&m.at, &ask).unwrap();
    assert_eq!(
        ask.describe(Some(&f)),
        "Write \u{201c}void live.iso\u{201d}, 1.2 GB, to \u{201c}SanDisk Ultra\u{201d}, 32 GB, connected by USB. \
         Everything on it is lost. It now holds \u{201c}PHOTOS 2025\u{201d}"
    );
    assert_eq!(ask.logged(), format!("disks.write sdb 41 {STICK} 1200000000"));
    // One that would not start a computer, and one that does not say.
    m.put("sys/block/sdb/queue/logical_block_size", "4096\n");
    assert!(look(&m.at, &ask).unwrap_err().contains("sectors"));
    std::fs::remove_file(m.at.sys.join("block/sdb/queue/logical_block_size")).unwrap();
    assert!(look(&m.at, &ask).unwrap_err().contains("could not be found out"));
    m.put("mountinfo", "30 1 8:17 / /media/x rw - exfat /dev/sdb1 rw\n");
    assert!(look(&m.at, &ask).unwrap_err().contains("still in use"));
}

#[test]
fn an_image_that_cannot_be_written_is_refused() {
    for (size, name, why) in [
        (0, "a.iso", "empty"),
        (STICK + 1, "a.iso", "a little larger than the drive (32 GB)"),
        (64_000_000_000, "a.iso", "the image is 64 GB and the drive 32 GB"),
        (1, "", "name"),
        (1, "a/b", "name"),
        (1, "a\nb", "name"),
        (1, &"x".repeat(256), "name"),
    ] {
        assert!(image("sdb", STICK, size, name).unwrap_err().contains(why), "{size} {name}");
    }
    assert!(image("sdb", STICK, STICK, "-all.img").is_ok());
    assert!(image("sda1", STICK, 1, "a").is_err());
    assert!(image("sdb", 4 << 20, 1, "a").unwrap_err().contains("too small"));
    // What hides or turns the prompt's own words around is not shown, and a
    // long name keeps both ends.
    let words = image("sdb", STICK, 1, &format!("a\u{202E}{}.iso", "b".repeat(90))).unwrap().describe(None);
    assert!(!words.contains('\u{202E}') && words.contains('\u{2026}') && words.contains("b.iso"), "{words}");
}
