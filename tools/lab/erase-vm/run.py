#!/usr/bin/env python3
"""Erases made-up USB drives and a memory card with the real vdm, as root, in a
virtual machine; no drive of this computer is given to it.

  run.py VDM EXAMPLE DRIVES FILES [image|mounts]
        vdm, vergence-dm's example "erase-vm", vergence-media's "drives-vm"
        and the tests of vergence-files, all built; with "image" the writing
        of images instead, and a computer started from one that was written;
        with "mounts" what the session mounts, and leaves alone

Needs qemu-system-x86_64, /dev/kvm, cpio, udisks2, dbus, and this system's own kernel, tools
and modules, from which the machine's memory disk is made (guest.sh is its
first program). No root here. Output: ~/.cache/vergence-lab/erase-vm/.
"""
import json
import os
import platform
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORK = Path.home() / ".cache/vergence-lab/erase-vm"
KERNEL = platform.release()
TOOLS = """bash sh cat ls mkdir mount umount sleep stty chmod grep sed tr head tail cmp sync setsid setpriv unshare
 modprobe udevd udevadm sfdisk blkid fsck.exfat fsck.vfat cryptsetup dmsetup losetup kill readlink mknod touch seq
 dbus-daemon cksum tr stat cp chown""".split()
MODULES = """xhci-pci usb-storage sd_mod virtio_pci virtio_scsi exfat vfat ufs dm-crypt dm-mod loop fuse sdhci-pci mmc_block
 nls_iso8859-1 nls_utf8 nls_cp437 xts aesni-intel algif_skcipher af_alg algif_hash""".split()
LIMIT = 560
GB = 1000 * 1000 * 1000


def image(name, size):
    p = WORK / f"{name}.img"
    p.unlink(missing_ok=True)
    with open(p, "wb") as f:
        f.truncate(size)
    return str(p)


STARTED = b"started from the stick"


def boot_image():
    """A disk whose first sector says STARTED on the serial line; the rest is noise."""
    code = bytes.fromhex("31c08ed8be157cac08c07406baf803eeebf5f4ebfd") + STARTED + b"\n\0"
    return code.ljust(510, b"\0") + b"\x55\xaa" + os.urandom(9_500_123 - 512)


def starts(name):
    """Whether a computer starts from the stick as it was left."""
    out = WORK / "started.log"
    run = subprocess.Popen(
        ["qemu-system-x86_64", "-enable-kvm", "-m", "256", "-nodefaults", "-display", "none", "-serial", f"file:{out}",
         "-device", "qemu-xhci", "-blockdev", f"driver=raw,node-name=s,file.driver=file,file.filename={WORK}/{name}.img",
         "-device", "usb-storage,drive=s,bootindex=1"], stdin=subprocess.DEVNULL)
    try:
        for _ in range(300):
            if out.exists() and STARTED in out.read_bytes():
                return True
            time.sleep(0.1)
        return False
    finally:
        run.kill()
        run.wait()


def memory_disk(vdm, example, drives, files):
    root = WORK / "root"
    shutil.rmtree(root, ignore_errors=True)
    for d in "proc sys dev run tmp etc/pam.d var/lib/vdm usr/bin usr/lib usr/libexec/vergence mnt home/tester".split():
        (root / d).mkdir(parents=True)
    for link, to in {"bin": "usr/bin", "sbin": "usr/bin", "lib": "usr/lib", "lib64": "usr/lib", "usr/sbin": "bin",
                     "usr/lib64": "lib"}.items():
        (root / link).symlink_to(to)
    copied = set()

    def put(src, to=None):
        to = root / str(to or src).lstrip("/")
        if to in copied:
            return
        copied.add(to)
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(os.path.realpath(src), to)
        # vdm takes a program others can write for nobody's.
        to.chmod(to.stat().st_mode & ~0o022)

    def program(src, to):
        put(src, to)
        for line in subprocess.run(["ldd", src], capture_output=True, text=True).stdout.splitlines():
            lib = next((w for w in line.split() if w.startswith("/")), None)
            if lib:
                put(lib, "/usr/lib/" + os.path.basename(lib))

    for t in TOOLS:
        where = shutil.which(t, path="/usr/bin:/usr/sbin:/bin:/sbin")
        if not where:
            sys.exit(f"{t} is not installed here")
        program(where, f"/usr/bin/{t}")
    program(vdm, "/usr/libexec/vergence/vdm")
    program(example, "/usr/libexec/vergence/vergence-server")
    program(drives, "/usr/bin/drives-vm")
    program(files, "/usr/bin/files-tests")
    program("/usr/libexec/udisks2/udisksd", "/usr/libexec/udisks2/udisksd")
    for f in Path("/usr/lib").glob("libbd_*.so*"):
        program(str(f), str(f))
    for d in ("/usr/share/dbus-1", "/etc/udisks2", "/etc/libblockdev"):
        if Path(d).is_dir():
            shutil.copytree(d, root / d.lstrip("/"), dirs_exist_ok=True, ignore_dangling_symlinks=True)
    for d in ("var/lib/udisks2", "run/udisks2", "run/dbus", "var/lib/dbus"):
        (root / d).mkdir(parents=True, exist_ok=True)
    (root / "etc/machine-id").write_text("0" * 31 + "1\n")
    program("/usr/lib/security/pam_permit.so", "/usr/lib/security/pam_permit.so")
    shutil.copytree("/usr/lib/udev", root / "usr/lib/udev", dirs_exist_ok=True, symlinks=True)
    for f in (Path("/usr/lib/modules") / KERNEL).glob("modules.*"):
        put(f)
    for m in MODULES:
        o = subprocess.run(["modprobe", "--show-depends", m], capture_output=True, text=True)
        for line in o.stdout.splitlines():
            if line.startswith("insmod"):
                put(line.split()[1], "/usr" + line.split()[1].removeprefix("/usr"))
    (root / "boot.img").write_bytes(boot_image())
    shutil.copy(HERE / "guest.sh", root / "init")
    (root / "init").chmod(0o755)
    (root / "etc/passwd").write_text("root:x:0:0::/:/bin/sh\ntester:x:1000:1000::/home/tester:/bin/sh\n"
                                     "nobody:x:65534:65534::/:/bin/false\ndbus:x:22:22::/:/bin/false\n")
    (root / "etc/group").write_text("root:x:0:\nwheel:x:4:tester\ntester:x:1000:\nnogroup:x:65534:\ndbus:x:22:\n")
    for s in "vdm vdm-unlock vdm-elevate".split():
        (root / "etc/pam.d" / s).write_text("auth required pam_permit.so\naccount required pam_permit.so\n")
    out = WORK / "memory-disk"
    with open(out, "wb") as f:
        names = subprocess.run(["find", "."], cwd=root, capture_output=True).stdout
        subprocess.run(["cpio", "-o", "-H", "newc", "-R", "0:0", "--quiet"], cwd=root, input=names, stdout=f, check=True)
    return out


class Machine:
    def __init__(self, disk, part):
        for s in ("qmp", "ask"):
            (WORK / s).unlink(missing_ok=True)
        inside, card = image("internal", 2 * GB), image("card", 4 << 30)
        self.log = open(WORK / "console.log", "wb")
        self.run = subprocess.Popen(
            ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "2048", "-smp", "2", "-nodefaults",
             "-display", "none", "-vga", "std", "-no-reboot", "-nic", "none",
             "-kernel", f"/boot/vmlinuz-{KERNEL}", "-initrd", str(disk),
             "-append", f"console=tty0 console=ttyS0 vergence.erase-vm vergence.part={part} quiet loglevel=4",
             "-serial", "stdio",
             "-chardev", f"socket,id=ask,path={WORK}/ask,server=on,wait=off", "-device", "isa-serial,chardev=ask",
             "-qmp", f"unix:{WORK}/qmp,server=on,wait=off",
             "-device", "qemu-xhci,id=usb",
             "-device", "virtio-scsi-pci,id=scsi",
             "-blockdev", f"driver=raw,node-name=inside,file.driver=file,file.filename={inside}",
             "-device", "scsi-hd,drive=inside,bus=scsi.0",
             "-blockdev", f"driver=raw,node-name=card,file.driver=file,file.filename={card}",
             "-device", "sdhci-pci,id=reader", "-device", "sd-card,drive=card"],
            stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log)
        self.qmp = self.connect("qmp").makefile("rw")
        self.qmp.readline()
        self.tell("qmp_capabilities")
        self.ask = self.connect("ask")
        self.count, self.devices = 0, {}

    def connect(self, name):
        for _ in range(100):
            s = socket.socket(socket.AF_UNIX)
            try:
                s.connect(str(WORK / name))
                return s
            except OSError:
                s.close()
                time.sleep(0.1)
        self.run.kill()
        sys.exit(f"the machine did not start: see {WORK}/console.log")

    def tell(self, what, **args):
        self.qmp.write(json.dumps({"execute": what, "arguments": args}) + "\n")
        self.qmp.flush()
        while True:
            said = json.loads(self.qmp.readline())
            if "error" in said:
                raise RuntimeError(f"{what}: {said['error']['desc']}")
            if "return" in said:
                return said["return"]

    def plug(self, name, *how):
        """how: size=GIGABYTES, sector=N, readonly, slow (1 MB/s), bad=SECTOR (a write there fails),
        badread=SECTOR (a read there does), again (with what was on it)."""
        o = dict(h.split("=") if "=" in h else (h, True) for h in how)
        path = str(WORK / f"{name}.img") if "again" in o else image(name, int(o.get("size", 8)) * GB)
        n = self.count = self.count + 1
        node = {"driver": "raw", "node-name": f"n{n}", "read-only": "readonly" in o,
                "file": {"driver": "file", "filename": path}}
        for word, kind in {"bad": "write", "badread": "read"}.items():
            if word in o:
                node["file"] = {"driver": "blkdebug", "image": node["file"], "inject-error": [
                    {"event": "none", "iotype": kind, "errno": 5, "sector": int(o[word]), "once": False}]}
        if "slow" in o:
            self.tell("object-add", **{"qom-type": "throttle-group", "id": f"t{n}", "limits": {"bps-write": 1000000}})
            node = {"driver": "throttle", "node-name": f"n{n}", "throttle-group": f"t{n}",
                    "file": {**node, "node-name": f"n{n}-raw"}}
        self.tell("blockdev-add", **node)
        sector = int(o.get("sector", 512))
        # A stick just unplugged keeps its image for a moment after the machine has seen it go.
        for left in range(100, -1, -1):
            try:
                self.tell("device_add", driver="usb-storage", id=f"d{n}", drive=f"n{n}", bus="usb.0",
                          logical_block_size=sector, physical_block_size=sector)
                break
            except RuntimeError as e:
                if "lock" not in str(e) or not left:
                    raise
                time.sleep(0.1)
        self.devices[name] = f"d{n}"

    def unplug(self, name):
        self.tell("device_del", id=self.devices[name])


def main():
    part = sys.argv[5] if len(sys.argv) == 6 else "erase"
    if len(sys.argv) not in (5, 6) or part not in ("erase", "image", "mounts"):
        sys.exit(__doc__)
    os.umask(0o022)
    WORK.mkdir(parents=True, exist_ok=True)
    (WORK / "started.log").unlink(missing_ok=True)
    m = Machine(memory_disk(*sys.argv[1:5]), part)
    failed, passed, whole = 0, 0, False
    until = time.monotonic() + LIMIT
    try:
        m.ask.settimeout(1)
        rest = b""
        while time.monotonic() < until and m.run.poll() is None and not whole:
            try:
                got = m.ask.recv(4096)
            except TimeoutError:
                continue
            if not got:
                break
            *lines, rest = (rest + got).split(b"\n")
            for line in lines:
                words = line.decode(errors="replace").strip().split(" ")
                if words[0] in ("plug", "unplug"):
                    try:
                        getattr(m, words[0])(*words[1:])
                        m.ask.sendall(b"done\n")
                    except Exception as e:
                        print("     host:", e)
                        m.ask.sendall(b"failed\n")
                elif words[0] == "over":
                    whole = True
                else:
                    print(" ".join(words), flush=True)
                    passed += words[0] == "PASS"
                    failed += words[0] == "FAIL"
    finally:
        m.run.kill()
        m.run.wait()
        if whole and part == "image":
            good = starts("p")
            print("PASS" if good else "FAIL", "a computer starts from the stick")
            passed, failed = passed + good, failed + (not good)
        for f in WORK.glob("*.img"):
            f.unlink()
    print(f"{passed} passed, {failed} failed" + ("" if whole else f"; it did not reach its end: {WORK}/console.log"))
    sys.exit(0 if whole and passed and not failed else 1)


main()
