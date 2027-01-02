//! The whole install, in order. Each step is a function that says what it is
//! to do; [`Install::run`] is the list of them.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::disk::{self, Found, OPENED, Open, Places};
use crate::layout::{self, FINISHED, Numbers};
use crate::plan::Plan;
use crate::progress::{Copying, Writing};
use crate::source::{self, IMAGE, KIND, STICK, SYSTEM};
use crate::tools::{Job, SECOND, Tools, job};
use crate::windows::{self, Beside, Seen};
use crate::{Wrong, check, early, radio, texts};

/// Everything of an install that is mounted or kept while it runs.
pub const WORK: &str = "/run/vergence-install";
/// The Wi-Fi networks, in the session and in the new system.
const NETWORKS: &str = "etc/wpa_supplicant/wpa_supplicant.conf";

/// What the person hears of it: step this of so many, how much of it is done
/// (of a hundred), in words.
pub struct Told<'a>(pub usize, pub usize, pub u8, pub &'a str);

pub struct Secrets<'a> {
    /// The account's.
    pub login: &'a [u8],
    /// The disk's; empty when it is not encrypted.
    pub disk: &'a [u8],
    /// The recovery key, which the person has on paper by now; empty when none
    /// was wanted.
    pub recovery: &'a [u8],
}

pub struct Install<'a> {
    pub plan: &'a Plan,
    pub secrets: Secrets<'a>,
    pub numbers: Numbers,
    pub tools: Tools,
    pub tell: Box<dyn FnMut(Told) + 'a>,
    /// The disk has been written to.
    begun: bool,
    found: Option<Found>,
    starts: bool,
    /// The Windows on the disks that were not chosen.
    windows: Beside,
}

const STEPS: usize = 9;

impl<'a> Install<'a> {
    pub fn new(
        plan: &'a Plan,
        secrets: Secrets<'a>,
        numbers: Numbers,
        tools: Tools,
        tell: Box<dyn FnMut(Told) + 'a>,
    ) -> Install<'a> {
        Install {
            plan,
            secrets,
            numbers,
            tools,
            tell,
            begun: false,
            found: None,
            starts: false,
            windows: Beside::default(),
        }
    }

    /// From the first look to a disk that starts. Whatever happens, nothing
    /// stays mounted or open.
    pub fn run(mut self) -> Result<(), Wrong> {
        let done = self.steps();
        let closed = self.close();
        let done = done.and(closed).and_then(|()| self.finish());
        if let Err(why) = &done {
            self.tools.note(&format!("stopped: {why}"));
        }
        done.map_err(|why| Wrong { why, begun: self.begun })
    }

    fn steps(&mut self) -> Result<(), String> {
        self.left_open()?;
        // Before the stick is read, which takes a while; and again just before
        // the disk is opened.
        if !self.tools.dry() {
            self.look()?;
        }
        if !self.tools.dry() {
            self.windows = Seen::look(&Places::system()).beside(&self.plan.disk);
            self.tools.note(&format!("Windows on other disks: {:?}", self.windows));
        }
        self.step(1, "Checking the USB stick");
        check_stick(&mut self.tools)?;
        self.open_image()?;
        self.step(2, "Dividing the disk");
        self.divide()?;
        if self.plan.encrypt {
            self.step(3, "Encrypting the disk");
            self.encrypt()?;
        }
        self.step(4, "Making the file systems");
        self.file_systems()?;
        self.step(5, "Copying the system");
        self.copy()?;
        self.step(6, "Setting it up");
        self.undo_live()?;
        self.radios()?;
        self.settings()?;
        self.step(7, "Making your account");
        self.account()?;
        self.step(8, "Checking the new system");
        self.start_up_image()?;
        self.menu()?;
        self.look_over()?;
        self.step(9, "Making it start");
        self.loader()
    }

    fn step(&mut self, n: usize, words: &str) {
        self.tools.note(&format!("== {n}/{STEPS} {words}"));
        (self.tell)(Told(n, STEPS, 0, words));
    }

    /// The new system's folder, and a file in it.
    fn new_system(&self, file: &str) -> PathBuf {
        Path::new(WORK).join("new").join(file)
    }

    fn image(&self, file: &str) -> PathBuf {
        Path::new(WORK).join("system").join(file)
    }

    fn write(&mut self, file: &str, text: &str, mode: u32) -> Result<(), String> {
        self.tools.note(&format!("write {file}"));
        if self.tools.dry() {
            return Ok(());
        }
        put(&self.new_system(file), text.as_bytes(), mode).map_err(|e| format!("{file} could not be written ({e})"))
    }

    /// The disk is asked for its number before each tool that is given its name.
    fn disk(&self) -> Result<String, String> {
        if self.tools.dry() {
            return Ok(format!("/dev/{}", self.plan.disk));
        }
        let f = self.found.as_ref().ok_or("no disk was looked at")?;
        if disk::still(Path::new("/sys"), f) {
            Ok(format!("/dev/{}", f.name))
        } else {
            Err("the disk was taken out".into())
        }
    }

    /// Partition 1 to 4, found by the number it was given.
    fn part(&self, n: usize) -> Result<String, String> {
        let guid = &self.numbers.parts[n - 1];
        match &self.found {
            Some(f) if !self.tools.dry() => disk::part(Path::new("/sys"), f, guid),
            _ => Ok(format!("/dev/disk/by-partuuid/{guid}")),
        }
    }

    /// What the system's file system is on.
    fn root(&self) -> Result<String, String> {
        if self.plan.encrypt { Ok(format!("/dev/mapper/{OPENED}")) } else { self.part(4) }
    }

    fn mount(&mut self, options: &str, what: &str, at: &Path) -> Result<(), String> {
        if !self.tools.dry() {
            std::fs::create_dir_all(at).map_err(|e| format!("{} could not be made ({e})", at.display()))?;
        }
        self.tools.run(job("mount", ["-o", options, what, &at.to_string_lossy()])).map(drop)
    }

    // ---- the steps ----

    /// An install that was stopped short (its mounts went with it) leaves the
    /// encrypted disk open, and that disk would then be in use.
    fn left_open(&mut self) -> Result<(), String> {
        if self.tools.dry() || !Path::new("/dev/mapper").join(OPENED).exists() {
            return Ok(());
        }
        self.tools.run(job("cryptsetup", ["close", OPENED])).map(drop)
    }

    /// The image once more, only for reading. Its inner file system gets a
    /// loop device of its own: the session has the other one.
    fn open_image(&mut self) -> Result<(), String> {
        let outer = Path::new(WORK).join("image");
        self.mount("ro,loop", &format!("{STICK}/{IMAGE}"), &outer)?;
        let inner = outer.join(SYSTEM);
        let device = self.tools.run(job("losetup", ["-r", "-f", "--show", &inner.to_string_lossy()]))?;
        let device = if self.tools.dry() { "/dev/loopN" } else { device.trim() }.to_string();
        let at = Path::new(WORK).join("system");
        let mounted = self.mount("ro,noload", &device, &at);
        // Goes away by itself when nothing uses it any more.
        let _ = self.tools.run(job("losetup", ["-d", &device]));
        mounted?;
        if self.tools.dry() {
            self.starts = true;
            return Ok(());
        }
        let kind =
            std::fs::read_to_string(self.image(KIND)).map_err(|_| "this is not an image that can be installed")?;
        let kind = source::kind(&kind);
        if kind.lab {
            return Err("this image was made for testing and is not to be installed".into());
        }
        self.starts = kind.starts;
        let zone = Path::new("usr/share/zoneinfo").join(&self.plan.zone);
        if !self.image("").join(zone).is_file() {
            return Err("the time zone is not one the system knows".into());
        }
        Ok(())
    }

    fn look(&self) -> Result<Found, String> {
        let at = Places::system();
        let mounts = std::fs::read_to_string(&at.mounts).unwrap_or_default();
        let stick = source::disks(&mounts, &at.sys, STICK);
        disk::chosen(&at, self.plan, stick.as_deref())
    }

    fn divide(&mut self) -> Result<(), String> {
        if self.tools.dry() {
            self.tools.note(&format!("write the table of /dev/{}", self.plan.disk));
            return Ok(());
        }
        let f = self.look()?;
        self.tools.note(&format!("the disk: {} {}, serial ...{}, {} bytes", f.name, f.model, f.serial, f.bytes));
        let mut open = Open::new(&f)?;
        self.begun = true;
        let failed = |e: vergence_diskfmt::Error| format!("the disk could not be written ({e})");
        layout::clear(&mut open.0, f.bytes, &f.parts).map_err(failed)?;
        let told = open.discard(f.bytes);
        self.tools.note(&format!("the disk was told that {told} bytes of it are empty"));
        layout::write(&mut open.0, f.bytes, f.sector, self.plan.encrypt, &self.numbers).map_err(failed)?;
        open.read_again()?;
        drop(open);
        self.found = Some(f);
        (1..=4).try_for_each(|n| self.part(n).map(drop))
    }

    fn encrypt(&mut self) -> Result<(), String> {
        let part = self.part(4)?;
        let format =
            ["luksFormat", "--type", "luks2", "--batch-mode", "--uuid", &self.numbers.luks, "--key-file=-", &part];
        self.tools.run(job("cryptsetup", format).input(self.secrets.disk))?;
        if self.plan.recovery {
            // Of 159 random bits nothing can be guessed, so it needs no slow
            // hashing, which is there for passwords.
            let quick = ["--pbkdf", "pbkdf2", "--pbkdf-force-iterations", "1000"];
            let add =
                ["luksAddKey", "--batch-mode", "--key-file=-"].into_iter().chain(quick).chain([part.as_str(), SECOND]);
            self.tools.run(job("cryptsetup", add).input(self.secrets.disk).second(self.secrets.recovery))?;
            let try_it = ["open", "--test-passphrase", "--key-file=-", &part];
            self.tools.run(job("cryptsetup", try_it).input(self.secrets.recovery))?;
        }
        // With the password itself: that it opens the disk is thereby shown.
        let open = ["open", "--key-file=-", &part, OPENED];
        self.tools.run(job("cryptsetup", open).input(self.secrets.disk)).map(drop)
    }

    fn file_systems(&mut self) -> Result<(), String> {
        let (efi, boot, root) = (self.part(2)?, self.part(3)?, self.root()?);
        self.tools.together(vec![
            job("mkfs.vfat", ["-F", "32", "-n", "EFI", "-i", &self.numbers.efi, &efi]),
            job("mkfs.ext4", ["-q", "-F", "-E", "nodiscard", "-L", "boot", "-U", &self.numbers.boot, &boot]),
            job("mkfs.btrfs", ["-q", "-f", "-K", "-L", FINISHED, "-U", &self.numbers.root, &root]),
        ])?;
        let new = self.new_system("");
        self.mount(texts::OPTIONS, &root, &new)?;
        for (part, _) in texts::PARTS {
            self.tools.run(job("btrfs", ["-q", "subvolume", "create", &new.join(part).to_string_lossy()]))?;
        }
        self.tools.run(job("umount", [new.to_string_lossy()]))?;
        for (part, at) in texts::PARTS {
            self.mount(&format!("{},subvol={part}", texts::OPTIONS), &root, &self.new_system(at))?;
        }
        self.mount("noatime", &boot, &self.new_system("boot"))?;
        self.mount("umask=0077", &efi, &self.new_system("boot/efi"))
    }

    /// Several copies at once, each of its own folders: one alone waits most
    /// of the time for the image to be unpacked, which uses one processor.
    fn copy(&mut self) -> Result<(), String> {
        let (from, to) = (self.image(""), self.new_system(""));
        let jobs = if self.tools.dry() { vec![vec!["usr".to_string()]] } else { shares(&from)? };
        // The folders several copies are in: made before, or two would make
        // one at the same moment and the slower one fail.
        for shared in ["usr", "usr/lib"].iter().filter(|_| !self.tools.dry()) {
            let mode = std::fs::metadata(from.join(shared)).map(|m| m.permissions());
            mode.and_then(|mode| {
                std::fs::create_dir(to.join(shared))?;
                std::fs::set_permissions(to.join(shared), mode)
            })
            .map_err(|e| format!("/{shared} could not be made ({e})"))?;
        }
        let jobs = jobs.into_iter().map(|names| {
            let args = ["-a", "--parents", "-t"].map(String::from).into_iter();
            let args = args.chain([to.to_string_lossy().into_owned(), "--".into()]).chain(names);
            job("cp", args).inside(&from)
        });
        let jobs: Vec<Job> = jobs.collect();
        // Not knowing how much there is, is no reason to stop.
        let args = ["-B1", "--output=used,iused"].map(String::from).into_iter();
        let size = self.tools.run(job("df", args.chain([from.to_string_lossy().into_owned()]))).unwrap_or_default();
        let mut copying = Copying::new(&size);
        let tell = &mut self.tell;
        let mut look = |numbers: &[u32]| {
            if let Some((part, words)) = copying.look(numbers) {
                tell(Told(5, STEPS, part, &words));
            }
        };
        let copied = self.tools.watched(jobs, Some(&mut look));
        self.tools.note(&copying.said());
        copied.map_err(|e| format!("the system could not be copied: {e}"))?;
        // What is copied may be in memory still, most of it on a computer with
        // much memory and a slow disk.
        let writing = Writing::new();
        let tell = &mut self.tell;
        let mut look = |_: &[u32]| {
            let (part, words) = writing.look();
            tell(Told(5, STEPS, part, &words));
        };
        look(&[]);
        self.tools.watched(vec![job("sync", ["-f", &to.to_string_lossy()])], Some(&mut look)).map(drop)
    }

    fn undo_live(&mut self) -> Result<(), String> {
        for f in check::ONLY_LIVE {
            self.tools.note(&format!("take away {f}"));
            if self.tools.dry() {
                continue;
            }
            match std::fs::remove_file(self.new_system(f)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("{f} could not be removed ({e})"));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The image runs these everywhere, being for any computer; the new system
    /// only with something for them to manage.
    fn radios(&mut self) -> Result<(), String> {
        // Networks taken along were joined with a card, if it is out now too.
        let wifi = self.plan.networks || radio::wifi(Path::new("/sys"));
        for (service, wanted) in [(radio::WIFI, wifi), (radio::BLUETOOTH, radio::bluetooth(Path::new("/sys")))] {
            self.tools.note(&format!("{service}: {}", if wanted { "stays on" } else { "off, nothing here for it" }));
            if !wanted && !self.tools.dry() {
                radio::off(&self.new_system(""), service)
                    .map_err(|e| format!("{service} could not be turned off ({e})"))?;
            }
        }
        Ok(())
    }

    fn settings(&mut self) -> Result<(), String> {
        let (n, encrypt) = (self.numbers.clone(), self.plan.encrypt);
        self.write("etc/fstab", &texts::fstab(&n), 0o644)?;
        self.write("etc/hostname", &format!("{}\n", self.plan.computer), 0o644)?;
        self.write("etc/issue", texts::GREETING, 0o644)?;
        // Void makes this when D-Bus is installed and never again, so nobody
        // else would.
        self.write("var/lib/dbus/machine-id", &format!("{}\n", n.machine), 0o644)?;
        self.write("etc/dracut.conf.d/10-vergence.conf", texts::START_UP, 0o644)?;
        self.write("etc/sudoers.d/wheel", texts::ADMINISTRATORS, 0o440)?;
        let given = std::fs::read_to_string(self.image("etc/default/grub")).unwrap_or_default();
        self.write("etc/default/grub", &texts::grub(&given, &n, encrypt), 0o644)?;
        self.tools.note(&format!("the zone {}, the keyboard {}", self.plan.zone, self.plan.keyboard.name));
        if self.tools.dry() {
            return Ok(());
        }
        let zone = self.new_system("etc/localtime");
        let _ = std::fs::remove_file(&zone);
        std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{}", self.plan.zone), &zone)
            .map_err(|e| format!("the time zone could not be set ({e})"))?;
        vergence_dm::keyboard::set_in(&self.new_system(""), self.plan.keyboard)
            .map_err(|e| format!("the keyboard layout could not be set ({e})"))?;
        if self.windows.there {
            let rc = std::fs::read_to_string(self.new_system("etc/rc.conf")).unwrap_or_default();
            self.write("etc/rc.conf", &texts::local_clock(&rc, &self.plan.zone), 0o644)?;
        }
        if self.plan.windows_menu && !self.windows.starts.is_empty() {
            self.write("etc/grub.d/15_windows", &texts::windows_menu(&self.windows.starts), 0o755)?;
        }
        if self.plan.networks {
            let joined = std::fs::read_to_string(Path::new("/").join(NETWORKS));
            let joined = texts::networks(&joined.map_err(|e| format!("no networks to take along ({e})"))?);
            put(&self.new_system(NETWORKS), joined.as_bytes(), 0o600)
                .map_err(|e| format!("the networks could not be kept ({e})"))?;
        }
        Ok(())
    }

    /// Administrator, with sudo asking for their own password; root itself has none.
    fn account(&mut self) -> Result<(), String> {
        let new = self.new_system("").to_string_lossy().into_owned();
        let user = self.plan.user.as_str();
        let home = self.new_system("home").join(user);
        let shell = format!("/bin/{}", self.plan.shell);
        let (home, home_there) = (home.to_string_lossy().into_owned(), format!("/home/{user}"));
        // A person's home is a part of its own, and so is what programs keep
        // only for speed: snapshots of the first leave the second out.
        self.tools.run(job("btrfs", ["-q", "subvolume", "create", &home]))?;
        self.tools.run(job("cp", ["-a", &self.new_system("etc/skel/.").to_string_lossy(), &home]))?;
        self.tools.run(job("btrfs", ["-q", "subvolume", "create", &format!("{home}/.cache")]))?;
        let add = [&new, "useradd", "-M", "-d", &home_there, "-s", &shell, "-c", &self.plan.full_name, "-G"];
        self.tools.run(job("chroot", add.into_iter().chain(["wheel,audio,video,_seatd", user])))?;
        self.tools.run(job("chroot", [&new, "chown", "-R", &format!("{user}:{user}"), &home_there]))?;
        self.tools.run(job("chroot", [&new, "chmod", "700", &home_there]))?;
        let line = vergence_dm::secret::Wiping([user.as_bytes(), b":", self.secrets.login, b"\n"].concat());
        self.tools.run(job("chroot", [&new, "chpasswd"]).input(&line.0))?;
        // Not "locked", which keeps what was there: none at all.
        self.tools.run(job("chroot", [&new, "usermod", "-p", "!", "root"])).map(drop)
    }

    /// The system's own folders for the tools that run inside it.
    fn system_folders(&mut self) -> Result<(), String> {
        for f in ["dev", "proc", "sys", "run/udev"] {
            let at = self.new_system(f);
            if !self.tools.dry() {
                std::fs::create_dir_all(&at).map_err(|e| format!("{f} could not be made ({e})"))?;
            }
            self.tools.run(job("mount", ["--rbind", &format!("/{f}"), &at.to_string_lossy()]))?;
        }
        Ok(())
    }

    /// The image's own with the keyboard layout added; made anew only where
    /// the image has none that fits.
    fn start_up_image(&mut self) -> Result<(), String> {
        self.system_folders()?;
        let kernels: Vec<String> = std::fs::read_dir(self.new_system("boot"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_prefix("vmlinuz-").map(str::to_string))
            .collect();
        for k in kernels {
            let file = format!("boot/initramfs-{k}.img");
            if !self.starts {
                let new = self.new_system("").to_string_lossy().into_owned();
                self.tools.run(job("chroot", [&new, "dracut", "--force", "--kver", &k, &format!("/{file}")]))?;
                continue;
            }
            self.tools.note(&format!("the keyboard layout into {file}"));
            let failed = |e: std::io::Error| format!("the start-up image could not be finished ({e})");
            let layout = std::fs::read(self.new_system("etc/vconsole.conf")).map_err(failed)?;
            let mut f = std::fs::OpenOptions::new().append(true).open(self.new_system(&file)).map_err(failed)?;
            let mut more = vec![0; early::gap(f.metadata().map_err(failed)?.len())];
            more.extend(early::archive("etc", "etc/vconsole.conf", &layout));
            // Its name, for the start-up screen.
            let theme = vergence_dm::keyboard::START_UP_THEME;
            if let Ok(name) = std::fs::read(self.new_system(theme).join("yours.png")) {
                more.extend(early::archive(theme, &format!("{theme}/yours.png"), &name));
            }
            f.write_all(&more).and_then(|()| f.sync_all()).map_err(failed)?;
        }
        Ok(())
    }

    fn menu(&mut self) -> Result<(), String> {
        let new = self.new_system("").to_string_lossy().into_owned();
        if !self.tools.dry() {
            std::fs::create_dir_all(self.new_system("boot/grub")).map_err(|e| format!("/boot/grub: {e}"))?;
        }
        self.tools.run(job("chroot", [&new, "grub-mkconfig", "-o", "/boot/grub/grub.cfg"])).map(drop)
    }

    fn look_over(&mut self) -> Result<(), String> {
        if self.tools.dry() {
            return Ok(());
        }
        let wrong = check::over(&self.new_system(""), &self.plan.user, self.plan.networks);
        for w in &wrong {
            self.tools.note(&format!("wrong: {w}"));
        }
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(format!("the new system is not as it should be: {}", wrong.join("; ")))
        }
    }

    /// Last of all that is written into the system: from here the disk starts.
    /// It is made to start both ways; only the way this computer started now
    /// has to work (GRUB has none for the old BIOS on some disks).
    fn loader(&mut self) -> Result<(), String> {
        let new = self.new_system("").to_string_lossy().into_owned();
        let uefi = Path::new("/sys/firmware/efi").exists();
        let disk = self.disk()?;
        let bios = self.tools.run(job("chroot", [&new, "grub-install", "--target=i386-pc", &disk]));
        let efi = |more: &[&'static str]| {
            let args = [new.as_str(), "grub-install", "--target=x86_64-efi", "--efi-directory=/boot/efi"];
            job("chroot", args.into_iter().chain(more.iter().copied()))
        };
        // Where a computer looks that was told nothing, or has forgotten.
        let by_itself = self.tools.run(efi(&["--removable", "--no-nvram"]));
        let (needed, other) = if uefi { (by_itself, bios) } else { (bios, by_itself) };
        needed.map_err(|why| format!("the disk could not be made to start: {why}"))?;
        if let Err(why) = other {
            self.tools.note(&format!("it starts only the way this computer does: {why}"));
        }
        if uefi || self.tools.dry() {
            // Some computers refuse a new entry; it starts by the one above then.
            if let Err(why) = self.tools.run(efi(&["--bootloader-id=Vergence"])) {
                self.tools.note(&format!("no entry in the computer's own list: {why}"));
            }
            if self.plan.windows_first {
                self.windows_first();
            }
        }
        Ok(())
    }

    /// The computer's own list as it was, with ours behind Windows. Where it
    /// does not take that, both are in it and a person can put them in order.
    fn windows_first(&mut self) {
        let order = windows::windows_first(&Places::system().efi, &self.windows.starts, &self.numbers.parts[1]);
        let done = match order {
            Some(order) => self.tools.run(job("efibootmgr", ["-q", "-o", &order])).map(drop),
            None => Err("the computer's own list does not have both".into()),
        };
        if let Err(why) = done {
            self.tools.note(&format!("Windows could not be put first: {why}"));
        }
    }

    /// Everything unmounted and closed, also after a failure.
    fn close(&mut self) -> Result<(), String> {
        if self.tools.dry() {
            return Ok(());
        }
        let mut wrong = None;
        for f in ["new", "system", "image"] {
            let at = Path::new(WORK).join(f);
            let at = at.to_string_lossy();
            let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            if !mounts.lines().any(|l| l.split(' ').nth(4) == Some(&at)) {
                continue;
            }
            if f == "new"
                && let Err(e) = self.tools.run(job("sync", ["-f", &at]))
            {
                wrong.get_or_insert(e);
            }
            // The system's folders in it are parts of the running one: let go
            // of, not unmounted for everybody.
            for inside in ["dev", "proc", "sys", "run/udev"].iter().filter(|_| f == "new") {
                let _ = self.tools.run(job("umount", ["-l", &format!("{at}/{inside}")]));
            }
            if let Err(e) = self.tools.run(job("umount", ["-R", &at])) {
                wrong.get_or_insert(format!("not everything could be written: {e}"));
            }
        }
        if Path::new("/dev/mapper").join(OPENED).exists()
            && let Err(e) = self.tools.run(job("cryptsetup", ["close", OPENED]))
        {
            wrong.get_or_insert(e);
        }
        wrong.map_or(Ok(()), Err)
    }

    /// The table calls the system by its name now: an install is done. Opened
    /// as at the beginning, by this process alone: that also shows that
    /// nothing of the install is still mounted or open.
    fn finish(&mut self) -> Result<(), String> {
        self.tools.note(&format!("the system on /dev/{} is called {FINISHED}", self.plan.disk));
        let Some(f) = self.found.clone() else {
            return if self.tools.dry() { Ok(()) } else { Err("no disk was looked at".into()) };
        };
        let mut open = Open::new(&f)?;
        layout::finish(&mut open.0, f.bytes, f.sector, self.plan.encrypt, &self.numbers)
            .map_err(|e| format!("the disk could not be written ({e})"))?;
        open.read_again()
    }
}

/// Whether the image on the stick is as it was made: a stick that reads badly
/// gives a system that fails later, in ways nobody can explain.
pub fn check_stick(tools: &mut Tools) -> Result<(), String> {
    let image = format!("{STICK}/{IMAGE}");
    let said =
        tools.run(job("sha256sum", ["-b", &image])).map_err(|e| format!("the USB stick could not be read: {e}"))?;
    if tools.dry() {
        return Ok(());
    }
    let made = std::fs::read_to_string(format!("{image}.sha256"))
        .map_err(|_| "this is not an image that can be installed: it has no checksum")?;
    let sum = |s: &str| s.split_whitespace().next().filter(|s| s.len() == 64).map(str::to_string);
    if sum(&made).is_some() && sum(&made) == sum(&said) {
        Ok(())
    } else {
        Err("the USB stick is damaged: what is on it is not what was written. Write it again, or use another".into())
    }
}

/// What each of the copies takes: every name in the image is in one of them.
fn shares(from: &Path) -> Result<Vec<Vec<String>>, String> {
    let names = |at: &str| -> Result<Vec<String>, String> {
        let mut all = Vec::new();
        for e in std::fs::read_dir(from.join(at)).map_err(|e| format!("the image could not be read ({e})"))? {
            let name = e.map_err(|e| format!("the image could not be read ({e})"))?.file_name();
            let name = name.into_string().map_err(|_| "a name in the image is not text")?;
            all.push(if at.is_empty() { name } else { format!("{at}/{name}") });
        }
        all.sort();
        Ok(all)
    };
    let rest = |at: &str, but: &[&str]| -> Result<Vec<String>, String> {
        Ok(names(at)?.into_iter().filter(|n| !but.contains(&n.as_str())).collect())
    };
    let big = ["usr/lib/firmware", "usr/lib/modules", "usr/lib/llvm", "usr/share"];
    let mut all: Vec<Vec<String>> = big.iter().filter(|p| from.join(p).is_dir()).map(|p| vec![p.to_string()]).collect();
    all.push(rest("usr/lib", &big)?);
    all.push(rest("usr", &["usr/lib", "usr/share"])?);
    all.push(rest("", &["usr", "lost+found"])?);
    all.retain(|s| !s.is_empty());
    Ok(all)
}

/// A file with these contents and rights, its folder made if it is not there.
fn put(at: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(folder) = at.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Never through a link the image has there.
    match std::fs::remove_file(at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(at)?;
    f.set_permissions(std::fs::Permissions::from_mode(mode))?;
    f.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::tests::numbers;
    use crate::tools::tests::Kept;

    const KEY: &[u8] = b"123456789012345678901234567890123456789012345678";

    fn dry(plan: &str) -> (String, Vec<String>) {
        let plan = Plan::parse(plan).unwrap();
        let log = Kept::default();
        let told = std::cell::RefCell::new(Vec::new());
        let tell = Box::new(|t: Told| {
            told.borrow_mut().push(format!("{}/{} {}", t.0, t.1, t.3));
        });
        let disk: &[u8] = if plan.encrypt { b"disk-secret" } else { b"" };
        let recovery: &[u8] = if plan.recovery { KEY } else { b"" };
        let secrets = Secrets { login: b"login-secret", disk, recovery };
        let tools = Tools::new(Box::new(log.clone()), true);
        Install::new(&plan, secrets, numbers(), tools, tell).run().unwrap();
        (log.text(), told.into_inner())
    }

    #[test]
    fn no_password_is_in_the_log_or_an_argument() {
        let (log, told) = dry(crate::PLAN);
        for said in [log.as_str(), &told.join("\n")] {
            assert!(!said.contains("disk-secret") && !said.contains("login-secret"));
            assert!(!said.contains("123456"), "the recovery key");
        }
        assert!(log.contains("luksAddKey"));
    }

    #[test]
    fn the_loader_comes_after_everything() {
        let (log, _) = dry(crate::PLAN);
        let at = |what: &str| log.find(what).unwrap_or_else(|| panic!("{what} is not in {log}"));
        let order =
            ["sha256sum", "write the table", "luksFormat", "mkfs.btrfs", "$ cp -a", "chpasswd", "grub-mkconfig"];
        let order = order.into_iter().chain(["grub-install", "is called"]);
        let places: Vec<usize> = order.map(at).collect();
        assert!(places.is_sorted(), "{places:?}");
    }

    #[test]
    fn a_disk_without_encryption() {
        let plain = crate::PLAN.replace("encrypt=yes\nrecovery=yes", "encrypt=no\nrecovery=no");
        let (log, told) = dry(&plain);
        assert!(!log.contains("cryptsetup") && !log.contains("mapper"));
        assert!(!told.iter().any(|t| t.contains("Encrypting")));
    }

    #[test]
    fn partitions_only_by_the_number_given() {
        let (log, _) = dry(crate::PLAN);
        // The disk by its name only where the loader and the last word go on it.
        let named: Vec<&str> = log.lines().filter(|l| l.contains("/dev/vdb")).collect();
        assert_eq!(named.len(), 3, "{named:?}");
        assert!(!log.contains("/dev/vdb1") && !log.contains("/dev/vdb4"));
    }

    #[test]
    fn every_name_is_copied_once() {
        let d = std::env::temp_dir().join(format!("vergence-install-shares-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for f in ["usr/lib/firmware/a", "usr/lib/modules/b", "usr/lib/c", "usr/share/d", "usr/bin/e", "etc/f", "boot/g"]
        {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), "").unwrap();
        }
        std::fs::create_dir_all(d.join("lost+found")).unwrap();
        let mut all: Vec<String> = shares(&d).unwrap().concat();
        all.sort();
        assert_eq!(all, ["boot", "etc", "usr/bin", "usr/lib/c", "usr/lib/firmware", "usr/lib/modules", "usr/share"]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_file_replaces_a_link() {
        let d = std::env::temp_dir().join(format!("vergence-install-put-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("other"), "kept").unwrap();
        std::os::unix::fs::symlink("other", d.join("link")).unwrap();
        put(&d.join("link"), b"new", 0o440).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("other")).unwrap(), "kept");
        assert_eq!(std::fs::read_to_string(d.join("link")).unwrap(), "new");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
