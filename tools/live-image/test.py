#!/usr/bin/env python3
"""Boots a live image in virtual machines and tries it, unchanged.

    tools/live-image/test.py IMAGE [--machines bios,uefi,gl] [--out DIR] [--qemu DIR]

Needs QEMU and /dev/kvm, not root. Three machines, one after another:

    bios  an old BIOS and QEMU's standard graphics card, no 3D
    uefi  UEFI and virtio graphics, no 3D
    gl    UEFI and virtio graphics with 3D (needs a render node here). QEMU
          has no picture of it to give, so its screen is not looked at.

In each the image starts from a virtual USB stick through its own boot menu.
When the desktop stands still, a time zone is chosen in the Welcome window with
the keyboard alone. Then a text console is opened with the keyboard and
check-inside.sh is run there, handed over on a second disk; its answers come
back on the serial port. The screen is looked at from outside, as a monitor
would show it: whole, moving, and full of windows once the apps are open.

--qemu: the root folder of a QEMU that is not installed (xbps-install -r).
Pictures and logs go to --out (default: live-image-test beside the image).
Exit 1 if anything failed.
"""
import argparse, itertools, os, pathlib, socket, struct, subprocess, sys, tarfile, time, zlib

HERE = pathlib.Path(__file__).resolve().parent
SOCKETS = itertools.count()
KEYS = {" ": "spc", "/": "slash", "-": "minus", ".": "dot", "\n": "ret"}


class Machine:
    def __init__(self, kind, image, out, qemu_root):
        self.kind, self.out, self.fails = kind, out, []
        out.mkdir(parents=True, exist_ok=True)
        self.serial = out / "serial.log"
        self.serial.unlink(missing_ok=True)
        disk = out / "check.tar"
        with tarfile.open(disk, "w") as t:
            self.contents(t)
        # The control socket's path has to be short.
        self.sock = f"/tmp/vl-{os.getpid()}-{next(SOCKETS)}"
        root = pathlib.Path(qemu_root or "/")
        share = root / "usr/share/qemu"
        env = dict(os.environ)
        cmd = [str(root / "usr/bin/qemu-system-x86_64")]
        if qemu_root:
            env["LD_LIBRARY_PATH"] = str(root / "usr/lib")
            env["QEMU_MODULE_DIR"] = str(root / "usr/lib/qemu")
            cmd += ["-L", str(share)]
        if kind != "bios":
            # Not every QEMU package brings the empty settings store; the
            # firmware makes its own in a blank one of that size.
            vars_, given = out / "vars.fd", share / "edk2-i386-vars.fd"
            vars_.write_bytes(given.read_bytes() if given.exists() else bytes(540672))
            cmd += ["-drive", f"if=pflash,format=raw,readonly=on,file={share}/edk2-x86_64-code.fd",
                    "-drive", f"if=pflash,format=raw,file={vars_}"]
        cmd += {
            "bios": ["-vga", "std", "-display", "none"],
            "uefi": ["-vga", "none", "-device", "virtio-vga", "-display", "none"],
            "gl": ["-vga", "none", "-device", "virtio-vga-gl", "-display", "egl-headless"],
        }[kind]
        cmd += ["-enable-kvm", "-cpu", "host", "-smp", "4", "-m", "4096",
                "-drive", f"file={image},format=raw,if=none,id=stick,readonly=on", "-device", "qemu-xhci",
                "-device", "usb-storage,drive=stick,bootindex=1", "-device", "usb-kbd", "-device", "usb-tablet",
                "-drive", f"file={disk},format=raw,if=none,id=check,readonly=on",
                "-device", "virtio-blk-pci,drive=check,serial=check",
                "-audiodev", "none,id=a", "-device", "intel-hda", "-device", "hda-duplex,audiodev=a",
                "-nic", "user,model=virtio-net-pci", "-serial", f"file:{self.serial}",
                "-monitor", f"unix:{self.sock},server,nowait"]
        self.proc = subprocess.Popen(self.command(cmd), env=env, stdin=subprocess.DEVNULL, stdout=open(out / "qemu.log", "w"),
                                     stderr=subprocess.STDOUT)
        for _ in range(50):
            time.sleep(0.2)
            if self.proc.poll() is not None:
                raise RuntimeError("QEMU did not start: " + (out / "qemu.log").read_text().strip()[-400:])
            if os.path.exists(self.sock):
                break
        self.mon = socket.socket(socket.AF_UNIX)
        self.mon.connect(self.sock)
        self.told("")

    def contents(self, tar):
        """What is handed over on the second disk."""
        tar.add(HERE / "check-inside.sh", "vl.sh")

    def command(self, cmd):
        """The machine as it is started; install-test.py adds disks."""
        return cmd

    def told(self, line, wait=20.0):
        """One command to QEMU's monitor, and what it answers."""
        if line:
            self.mon.sendall(line.encode() + b"\n")
        said, end = b"", time.monotonic() + wait
        self.mon.settimeout(1)
        while not said.endswith(b"(qemu) ") and time.monotonic() < end:
            try:
                part = self.mon.recv(65536)
            except TimeoutError:
                continue
            if not part:
                raise RuntimeError("the machine ended")
            said += part
        return said.decode(errors="replace")

    def type(self, text):
        for c in text:
            self.told("sendkey " + KEYS.get(c, "shift-" + c.lower() if c.isupper() else c))
            time.sleep(0.05)

    def picture(self, name):
        """The screen as (width, height, RGB bytes), kept as a PNG."""
        ppm = self.out / f"{name}.ppm"
        ppm.unlink(missing_ok=True)
        self.told(f"screendump {ppm}")
        if not ppm.exists():
            return None
        magic, size, _, rgb = ppm.read_bytes().split(b"\n", 3)
        w, h = map(int, size.split())
        rows = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))
        chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
        (self.out / f"{name}.png").write_bytes(
            b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 1)) + chunk(b"IEND", b""))
        ppm.unlink()
        return w, h, rgb

    def say(self, line):
        print(f"{self.kind}: {line}", flush=True)
        if line.startswith("FAIL"):
            self.fails.append(line)

    def end(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        pathlib.Path(self.sock).unlink(missing_ok=True)


def differs(a, b):
    """The share of two pictures' pixels that are not alike (1: all of them)."""
    if a is None or b is None or a[:2] != b[:2]:
        return 1.0
    if a[2] == b[2]:
        return 0.0
    x, y = memoryview(a[2]), memoryview(b[2])
    n = sum(1 for i in range(0, len(x), 3)
            if x[i:i + 3] != y[i:i + 3] and max(abs(x[i + k] - y[i + k]) for k in range(3)) > 12)
    return n / (len(x) // 3)


def colors(p):
    return len({p[2][i:i + 3] for i in range(0, len(p[2]), 3 * 7)}) if p else 0


def desktop(m):
    """Waits until a colorful picture has stood still for 15 s: the desktop.
    The boot menus count down, and the boot's text has few colors."""
    if m.kind == "gl":
        time.sleep(75)
        return None
    last, since, end = None, time.monotonic(), time.monotonic() + 180
    while time.monotonic() < end:
        time.sleep(2)
        now = m.picture("first")
        if colors(now) < 300 or differs(last, now) > 0.002:
            last, since = now, time.monotonic()
        elif time.monotonic() - since >= 15:
            return now
    m.say("FAIL no desktop in 3 minutes")
    return last


def welcome(m):
    """Tokyo, in the Welcome window that is open: Change, the search beyond the
    way back, the one city found. check-inside.sh looks at what came of it."""
    for keys in ("tab", "ret", "tab", "tab", "tokyo", "tab", "ret"):
        if keys == "tokyo":
            m.type(keys)
        else:
            m.told("sendkey " + keys)
        time.sleep(1.5)
    time.sleep(2)
    return None if m.kind == "gl" else m.picture("welcome")


def run(m):
    desktop(m)
    if m.fails:
        return
    first = welcome(m)
    m.told("sendkey ctrl-alt-f2")
    time.sleep(3)
    for line, wait in (("anon\n", 2), ("voidlinux\n", 4), ("sudo tar xf /dev/disk/by-id/virtio-check -C /tmp\n", 1), ("voidlinux\n", 3), ("sudo sh /tmp/vl.sh\n", 0)):
        m.type(line)
        time.sleep(wait)
    seen, shots, end = 0, {}, time.monotonic() + 900
    while time.monotonic() < end:
        lines = m.serial.read_text(errors="replace").replace("\r", "").split("\n")[:-1] if m.serial.exists() else []
        # UEFI firmware writes to this port too.
        lines = [l for l in lines if l == "END" or l.startswith(("ok ", "FAIL ", "PICTURE ", "version "))]
        for line in lines[seen:]:
            if line == "END":
                break
            if line.startswith("PICTURE "):
                shots[line[8:]] = m.picture(line[8:])
            else:
                m.say(line)
        seen = len(lines)
        if "END" in lines:
            break
        if not lines and time.monotonic() > end - 840:
            m.picture("console")
            m.say("FAIL the checks did not start (console.png)")
            return
        time.sleep(0.5)
    else:
        m.say("FAIL the checks did not end")
        return
    if m.kind == "gl":
        return
    d = differs(first, shots.get("again"))
    # Everything drawn anew looks as it did, but for the clock and the network's numbers.
    m.say(f"{'ok' if d < 0.004 else 'FAIL'} the desktop drawn again is the same picture ({d:.2%} differs)")
    d = differs(shots.get("again"), shots.get("later"))
    m.say(f"{'ok' if 0 < d < 0.004 else 'FAIL'} a minute later only the Dock's numbers have moved ({d:.3%} differs)")
    d = differs(shots.get("later"), shots.get("apps"))
    m.say(f"{'ok' if d > 0.2 else 'FAIL'} the apps' windows are on the screen ({d:.0%} differs)")


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("image", type=pathlib.Path)
    a.add_argument("--machines", default="bios,uefi,gl")
    a.add_argument("--out", type=pathlib.Path)
    a.add_argument("--qemu")
    a = a.parse_args()
    image = a.image.resolve(strict=True)
    out = (a.out or image.parent / "live-image-test").resolve()
    failed = 0
    for kind in a.machines.split(","):
        if kind not in ("bios", "uefi", "gl"):
            sys.exit(f"test.py: no machine called {kind}")
        m = None
        try:
            m = Machine(kind, image, out / kind, a.qemu)
            run(m)
            bad = len(m.fails)
        except (RuntimeError, OSError) as e:
            print(f"{kind}: FAIL {e}", flush=True)
            bad = 1
        finally:
            if m:
                m.end()
        print(f"{kind}: {'PASS' if not bad else f'{bad} failed'}", flush=True)
        failed += bad
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
