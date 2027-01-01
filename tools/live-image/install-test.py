#!/usr/bin/env python3
"""Installs a live image onto virtual disks and starts each of them.

    tools/live-image/install-test.py IMAGE [--cases a,b] [--engine FILE] [--out DIR] [-j N]

Needs QEMU and /dev/kvm, not root, and about 8 GB of room and 4 GB of memory
for each case at a time. No real disk is ever named to QEMU.

In each case the live session starts from a virtual stick, the engine is asked
for things it must refuse, and then installs. The disk is started without the
stick, its password typed where it is encrypted (wrong first, and the recovery key
in its place the second time), and the new system looked over
(install-inside.sh); then once more, with the start-up image made again as a new
kernel does. --engine tries a vergence-install that is not the image's own.

The window-* cases go a person's way instead: the installer's window, opened
from Welcome or the desktop, vdm's prompt, and Restart at the end, with a
keyboard and a mouse and nothing else. The recovery key is read off the screen,
which only the prompt ever shows it on. One of them declines at each page, and
its disk, which something is on, has to be the same afterwards, byte for byte.
"""
import argparse, concurrent.futures, datetime, json, os, pathlib, socket, subprocess, sys, tarfile, time, zoneinfo

import test as live

HERE = live.HERE
LOGIN, SECRET = "engine-test1", "zebra-y7"
CASES = {
    # German at the disk's prompt; a disk just like it beside; something on it before.
    "bios-encrypted": dict(kind="bios", disk="virtio", encrypt=1, recovery=1, keyboard="de", twin=1, old=1),
    "uefi-encrypted": dict(kind="uefi", disk="nvme", encrypt=1, keyboard="us", small=1),
    "uefi-plain": dict(kind="uefi", disk="sata", keyboard="de", old=1, shell="bash"),
    "bios-large": dict(kind="bios", disk="nvme", size="3T", keyboard="us"),
    "uefi-4k": dict(kind="uefi", disk="virtio", sector=4096, encrypt=1, keyboard="de"),
    # A Windows on the disk beside, with a program of ours in its place: in our
    # menu, which starts it, and first in the computer's own list.
    "uefi-windows": dict(kind="uefi", disk="nvme", keyboard="us", twin=1, windows=1),
    # Written to very slowly by QEMU.
    "uefi-emmc": dict(kind="uefi", disk="emmc", size="32G", keyboard="us", patience=600),
    # Killed in the middle, and installed again.
    "bios-stopped": dict(kind="bios", disk="sata", encrypt=1, keyboard="us", stopped=1),
    # A stick that reads otherwise than it was written: nothing may be erased.
    "bios-damaged": dict(kind="bios", disk="virtio", keyboard="us", damaged=1),
    "window-uefi-encrypted": dict(kind="uefi", disk="nvme", encrypt=1, recovery=1, keyboard="us", window=1),
    "window-bios-plain": dict(kind="bios", disk="sata", keyboard="us", window=1, icon=1),
    # Two disks alike; and vdm started anew in the middle, which goes on, and
    # still holds a restart back.
    "window-vdm-anew": dict(kind="uefi", disk="nvme", keyboard="us", window=1, twin=1, anew=1),
    "window-declined": dict(kind="uefi", disk="virtio", encrypt=1, recovery=1, keyboard="us", window=1, declined=1),
}
NAMES = {"virtio": ("vdb", "vdc"), "nvme": ("nvme0n1", "nvme1n1"), "sata": ("sda", "sdb"), "emmc": ("mmcblk0", "")}
# What is pressed on a US keyboard for a German one to say it.
GERMAN = {"y": "z", "z": "y", "/": "shift-7", "-": "slash"}
live.KEYS[">"] = "shift-dot"
# The digits as the prompt draws them at scale 1, 12 by 15 points: bright or
# not, a bit each. Any two differ in at least 28.
CELL = (12, 15)
DIGITS = {
    "-": 0x0000000000000000000000001f8000000000000000000,
    "0": 0x0f01f830c30c20620620626626620620630430c3dc1f8,
    "1": 0x0600f03f03300300300300300300300300300303fe3fe,
    "2": 0x0f01f830c30c20c00c00c0180380700e01c03803fc3fe,
    "3": 0x3fc3fc01c0380700600f803c00c00c00c60c30c3fc1f0,
    "4": 0x0100300700600c00c018030c30c60c7fc3fc00c00c00c,
    "5": 0x3fc3fc3003003003003f83fc00c00c00c30c30c3fc1f8,
    "6": 0x0300600600c00c01801f83fc30c60660660630c3fc1f8,
    "7": 0x3fe3fe30630c00c00c0180180300300300600600c00c0,
    "8": 0x0f01f830c30c30c30c1f80f839c30c60660630c3fc1f8,
    "9": 0x0f01f830c70660660630e38c1fc0180380300700600c0,
}


def key_on(picture):
    """The recovery key on a picture of the prompt: two rows of four groups of
    six digits. None where it cannot be read for certain."""
    w, h, rgb = picture
    on = lambda x, y: 0 <= x < w and 0 <= y < h and min(rgb[(y * w + x) * 3:(y * w + x) * 3 + 3]) > 150
    wide = 27 * CELL[0]
    left = (w - wide) // 2
    read, y = [], 0
    while y < h - CELL[1]:
        # A row of it starts under an empty line, and fills every cell.
        row = ""
        if not any(on(x, y) for x in range(left, left + wide)):
            for n in range(27):
                seen = 0
                for dy in range(1, CELL[1] + 1):
                    for dx in range(CELL[0]):
                        seen = seen << 1 | on(left + n * CELL[0] + dx, y + dy)
                off, digit = min((bin(seen ^ d).count("1"), c) for c, d in DIGITS.items())
                if off > 3:
                    break
                row += digit
        if len(row) == 27:
            read.append(row)
            y += CELL[1]
        y += 1
    key = "-".join(read)
    return key if len(read) == 2 and [len(g) for g in key.split("-")] == [6] * 8 else None


class Machine(live.Machine):
    def __init__(self, case, image, out, files, stick):
        self.case, self.german = case, False
        self.files, self.stick, self.disks = files, stick, []
        super().__init__(case["kind"], image, out, None)

    def command(self, cmd):
        if not self.stick:
            i = cmd.index("usb-storage,drive=stick,bootindex=1")
            del cmd[i - 1:i + 1]
        c = self.case
        # A computer of today: without a floppy drive, which GRUB waits on.
        cmd += ["-machine", "q35"]
        if not self.stick:
            # QEMU's old BIOS starts no NVMe disk where memory goes past 4 GB.
            cmd[cmd.index("-m") + 1] = "2048"
        if "windows" in c:
            # As Windows keeps it, where the plan says the computer is.
            at = datetime.datetime.now(zoneinfo.ZoneInfo("America/Chicago"))
            cmd += ["-rtc", at.strftime("base=%Y-%m-%dT%H:%M:%S")]
            if not self.stick:
                cmd[cmd.index("-nic") + 1] = "none"
        if "window" in c:
            # A restart ends it: then it did restart.
            cmd += ["-no-reboot", "-qmp", f"unix:{self.sock}q,server,nowait"]
        boot = "" if self.stick else ",bootindex=0"
        for n, f in enumerate(self.files):
            cmd += ["-drive", f"file={f},format=qcow2,if=none,id=t{n},discard=unmap"]
            first = boot if n == 0 else ""
            sector = f",logical_block_size={c['sector']},physical_block_size={c['sector']}" if "sector" in c else ""
            cmd += {
                "virtio": ["-device", f"virtio-blk-pci,drive=t{n}{first}{sector}"],
                "nvme": ["-device", f"nvme,drive=t{n},serial=SAME{n}{first}"],
                "sata": ["-device", f"ich9-ahci,id=ahci{n}", "-device", f"ide-hd,drive=t{n},bus=ahci{n}.0{first}"],
                "emmc": ["-device", "sdhci-pci", "-device", f"emmc,drive=t{n}"],
            }[c["disk"]]
        return cmd

    def contents(self, tar):
        for f in ("install-inside.sh",):
            tar.add(HERE / f, f)
        for f in self.case["brought"]:
            tar.add(f, f.name)

    def type(self, text):
        if not self.german:
            return super().type(text)
        for c in text:
            self.told("sendkey " + GERMAN.get(c, live.KEYS.get(c, "shift-" + c.lower() if c.isupper() else c)))
            time.sleep(0.05)

    def console(self, who, password, what):
        """Logs in on a text console and starts install-inside.sh there."""
        self.told("sendkey ctrl-alt-f2")
        time.sleep(4)
        for line, wait in ((who, 2), (password, 5), ("sudo tar xf /dev/disk/by-id/virtio-check -C /tmp", 2), (password, 3),
                           (f"sudo sh /tmp/install-inside.sh {what}", 0)):
            self.type(line + "\n")
            time.sleep(wait)

    def keys(self, *keys):
        """Keys, one after another; words are typed."""
        for k in keys:
            if k.startswith("'"):
                self.type(k[1:])
            else:
                self.told("sendkey " + k)
            time.sleep(0.6)

    def double_click(self, x, y, size):
        """With the tablet: QEMU's monitor moves only a mouse."""
        q = socket.socket(socket.AF_UNIX)
        q.connect(self.sock + "q")
        f = q.makefile("rw")
        f.readline()
        at = [dict(type="abs", data=dict(axis=a, value=v * 32767 // s)) for a, v, s in zip("xy", (x, y), size)]
        button = lambda down: [dict(type="btn", data=dict(button="left", down=down))]
        for ask in [dict(execute="qmp_capabilities")] + [
                dict(execute="input-send-event", arguments=dict(events=e))
                for e in (at, button(True), button(False), button(True), button(False))]:
            f.write(json.dumps(ask) + "\n")
            f.flush()
            while "return" not in (said := json.loads(f.readline())):
                if "error" in said:
                    raise RuntimeError(f"the mouse: {said}")
            time.sleep(0.08)
        q.close()

    def end(self):
        super().end()
        pathlib.Path(self.sock + "q").unlink(missing_ok=True)

    def answers(self, wait):
        end = time.monotonic() + wait
        begun = time.monotonic() + 60
        while time.monotonic() < end:
            time.sleep(1)
            text = self.serial.read_text(errors="replace").replace("\r", "") if self.serial.exists() else ""
            lines = text.split("\n")
            if time.monotonic() > begun and not any(l.startswith(("ok ", "FAIL ", "note ")) for l in lines):
                self.picture("console")
                self.say("FAIL nothing was started (console.png)")
                break
            if "END" in lines or self.proc.poll() is not None:
                break
        else:
            self.picture("late")
            self.say("FAIL no end after %d s (late.png)" % wait)
        for line in lines:
            if line.startswith(("ok ", "FAIL ", "note ")):
                self.say(line)

    def say(self, line):
        print(f"{self.case['name']}: {line}", flush=True)
        if line.startswith("FAIL"):
            self.fails.append(line)


def open_window(m):
    """The installer's window: its icon on the desktop, or Welcome's button."""
    if "icon" in m.case:
        m.double_click(60, 345, (1280, 800))
    else:
        # From the time zone's Change on: the keyboard's, the field, Install.
        m.keys("tab", "tab", "tab", "tab", "ret")
    time.sleep(4)


def to_prompt(m):
    """Every page of the window, as far as vdm's prompt."""
    m.picture("1-disk")
    # Past the other disk too, where there is one: Return on Not Now closes it.
    m.keys("tab", "spc", *["tab"] * ("twin" in m.case), "tab", "tab", "ret")
    m.keys("'Ada Lovelace")
    m.picture("2-person")
    m.keys("ret")
    if m.case.get("encrypt"):
        m.keys("tab", "spc")
        m.picture("3-protection")
        m.keys("tab", "tab", "tab", "ret")
    else:
        m.picture("3-protection")
        m.keys("tab", "tab", "tab", "ret")
    m.picture("4-review")
    m.keys("ret")
    time.sleep(3)
    m.picture("5-erase")


def passwords(m):
    """From ERASE to the recovery key, which is what comes back."""
    m.keys("'ERASE", "ret", "'" + LOGIN, "ret", "'" + LOGIN, "ret")
    if not m.case.get("encrypt"):
        return ""
    m.picture("6-disk-password")
    m.keys("'" + SECRET, "ret", "'" + SECRET, "ret")
    time.sleep(1)
    key = key_on(m.picture("7-key"))
    m.say("ok the recovery key can be read" if key else "FAIL no recovery key on the screen (7-key.png)")
    return key or ""


def in_window(m):
    """One install through the window, or everything declined in it."""
    for k in ("tab", "ret", "tab", "tab", "'chicago", "tab", "ret"):
        m.keys(k)
        time.sleep(1)
    time.sleep(2)
    open_window(m)
    to_prompt(m)
    if "declined" in m.case:
        # At the first page, at a password, and with the key on the screen.
        m.keys("esc")
        m.picture("declined-1")
        # Not at once, and not by Return pressed once too often.
        time.sleep(12)
        m.keys("tab", "tab", "ret")
        time.sleep(3)
        m.keys("'ERASE", "ret", "'" + LOGIN, "ret", "esc")
        m.picture("declined-2")
        # Not at once, and not by Return pressed once too often.
        # Each pause is longer than the one before.
        time.sleep(35)
        m.keys("tab", "tab", "ret")
        time.sleep(3)
        passwords(m)
        m.keys("esc")
        m.picture("declined-3")
        m.console("anon", "voidlinux", "window")
        return m.answers(60)
    key = passwords(m)
    m.case["key"] = key.replace("-", "")
    if key:
        m.keys("ret", "'" + key)
        m.picture("8-typed")
        m.keys("ret")
    time.sleep(4)
    m.picture("9-working")
    if "anew" in m.case:
        m.console("anon", "voidlinux", "window")
        return to_the_end(m)
    # The window closed in the middle, and opened again: it is where it was.
    m.keys("ctrl-q")
    time.sleep(1)
    m.picture("10-closed")
    if "icon" not in m.case:
        # Welcome has the keyboard again, on the same button.
        m.keys("ret")
        time.sleep(3)
    else:
        open_window(m)
    m.picture("11-again")
    # Restart, in the middle: refused, and the session goes on.
    m.keys("ctrl-alt-delete", "tab", "tab", "ret")
    time.sleep(2)
    m.picture("12-no-restart")
    m.keys("esc")
    m.told("sendkey ctrl-alt-f2")
    time.sleep(4)
    m.keys("'anon\n")
    time.sleep(2)
    m.keys("'voidlinux\n")
    time.sleep(4)
    m.keys(f"'echo {key.replace('-', '')} > /tmp/key\n", "'exit\n")
    time.sleep(2)
    m.console("anon", "voidlinux", "window")
    to_the_end(m)


def to_the_end(m):
    """What the console says of the install, and the window's Restart."""
    m.answers(m.case.get("patience", 400))
    m.keys("'exit\n")
    # A vdm started anew has put its login screen on the first of these.
    for back in ("ctrl-alt-f8", "ctrl-alt-f7") if "anew" in m.case else ("ctrl-alt-f7", "ctrl-alt-f8"):
        # The session's own screen: one with colors.
        m.keys(back)
        time.sleep(3)
        if live.colors(m.picture("13-done")) > 300:
            break
    if m.fails:
        return
    # Later, then Restart; in the dialog it opens, Restart again.
    m.keys("tab", "tab", "ret")
    time.sleep(2)
    m.picture("14-restart")
    m.keys("tab", "tab", "ret")
    try:
        m.proc.wait(90)
        m.say("ok Restart restarts")
    except subprocess.TimeoutExpired:
        m.picture("15-still-on")
        m.say("FAIL it did not restart")


def start(case, image, out, files, what):
    """The installed disk alone: its password, the login screen, a look inside."""
    m = Machine(case, image, out, files, stick=False)
    try:
        m.german = case["keyboard"] == "de"
        if case.get("encrypt"):
            time.sleep(30 if case["kind"] == "uefi" else 25)
            asks = live.colors(m.picture("prompt")) > 250
            m.say("ok the start-up screen asks" if asks else "FAIL no start-up screen (prompt.png)")
            # Not right, and then right: with the recovery key at the second start.
            m.type("wrong\n")
            time.sleep(6)
            m.picture("prompt-again")
            key = case.get("key") if what == "installed" else None
            m.type((key or SECRET) + "\n")
            if key:
                m.say("note the recovery key was typed")
        # The login screen, standing still.
        live.desktop(m)
        m.picture("login")
        if m.fails:
            return m.fails
        m.console("ada", LOGIN, what)
        m.answers(case.get("patience", 200))
        m.told("sendkey ctrl-alt-f1", 5)
        m.told("system_powerdown")
        try:
            m.proc.wait(40)
        except subprocess.TimeoutExpired:
            m.say("note it did not turn off by itself")
        return m.fails
    finally:
        m.end()


def windows_in_menu(case, image, out, files):
    """Chosen in Vergence's menu, the other system starts."""
    m = Machine(case, image, out, files, stick=False)
    try:
        # It stays where it is, and the menu stops counting down.
        for _ in range(24):
            m.told("sendkey home")
            time.sleep(0.5)
        m.picture("menu")
        m.keys("down", "down", "ret")
        m.answers(30)
        return m.fails
    finally:
        m.end()


def same(before, after):
    return subprocess.run(["qemu-img", "compare", "-q", "-f", "qcow2", "-F", "qcow2", str(before), str(after)]).returncode == 0


def turn_a_bit(file, at):
    with open(file, "r+b") as f:
        f.seek(at)
        byte = f.read(1)
        f.seek(at)
        f.write(bytes([byte[0] ^ 1]))


def run(name, image, out, engine):
    case = dict(CASES[name], name=name)
    out.mkdir(parents=True, exist_ok=True)
    first, second = NAMES[case["disk"]]
    kinds = ["target"] + ["twin"] * ("twin" in case) + ["small"] * ("small" in case)
    files = []
    for k in kinds:
        f = out / f"{k}.qcow2"
        f.unlink(missing_ok=True)
        size = "8G" if k == "small" else case.get("size", "24G")
        subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", str(f), size], check=True)
        files.append(f)
    if "window" in case and "twin" in case:
        # Nothing is to be written to the one that was not chosen.
        empty = out / "empty.qcow2"
        empty.unlink(missing_ok=True)
        subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", str(empty), case.get("size", "24G")], check=True)
        files.append(empty)
    if "declined" in case:
        # Something on it, at the start and far in.
        subprocess.run(["qemu-io", "-f", "qcow2", "-c", "write -q -P 0x5a 0 8M", "-c", "write -q -P 0xa5 9G 8M", str(files[0])],
                       check=True, stdout=subprocess.DEVNULL)
        before = out / "before.qcow2"
        subprocess.run(["cp", "--reflink=auto", str(files[0]), str(before)], check=True)
        files.append(before)
    yes = lambda k: "yes" if case.get(k) else "no"
    env = out / "case.env"
    env.write_text(
        f"target={first}\nother={second if 'twin' in case else ''}\nsmall={second if 'small' in case else ''}\n"
        f"old={case.get('old', '')}\nstopped={case.get('stopped', '')}\ndamaged={case.get('damaged', '')}\nlogin={LOGIN}\nsecret={SECRET if case.get('encrypt') else ''}\n"
        f"shell={case.get('shell', 'zsh')}\nencrypt={yes('encrypt')}\nrecovery={yes('recovery')}\nkeyboard={case['keyboard']}\nnetworks=no\n"
        f"computer={'ada-desktop' if 'window' in case else 'engine'}\ndeclined={case.get('declined', '')}\nanew={case.get('anew', '')}\nwindows={case.get('windows', '')}\n"
        f"windows_menu={yes('windows')}\nwindows_first={yes('windows')}\nnow={int(time.time())}\n")
    case["brought"] = [env] + ([engine] if engine else [])
    if "damaged" in case:
        copy = out / "damaged.iso"
        subprocess.run(["cp", "--reflink=auto", str(image), str(copy)], check=True)
        copy.chmod(0o600)
        image = copy
        files.append(copy)
        # In the compressed system. The desktop has to start all the same, and
        # which files it needs are where is another thing in every image.
        for eighths in (4, 5, 3, 6):
            turn_a_bit(copy, copy.stat().st_size * eighths // 8)
            m = Machine(case, image, out / "install", files[:1], stick=True)
            try:
                live.desktop(m)
            except BaseException:
                m.end()
                raise
            if not m.fails:
                break
            m.end()
            m.say(f"note the desktop needs what is at {eighths} eighths: damaged elsewhere")
            turn_a_bit(copy, copy.stat().st_size * eighths // 8)
    else:
        m = Machine(case, image, out / "install", files[:len(kinds)], stick=True)
    try:
        if "damaged" not in case:
            live.desktop(m)
        if not m.fails and "window" in case:
            in_window(m)
        elif not m.fails:
            m.console("anon", "voidlinux", "install")
            m.answers(600)
            m.told("sync", 5)
        fails = list(m.fails)
        if case.get("recovery") and "window" not in case:
            said = (out / "install/serial.log").read_text(errors="replace").replace("\r", "").split("\n")
            case["key"] = next(l[4:] for l in said if l.startswith("key "))
    finally:
        m.end()
    if "window" in case and "twin" in case:
        m.say("ok the other disk was not touched" if same(empty, files[1]) else "FAIL the other disk was written to")
        fails = list(m.fails)
    if "declined" in case:
        m.say("ok the disk is the same, byte for byte" if same(before, files[0]) else "FAIL the disk was written to")
        fails = list(m.fails)
    if not fails and not {"damaged", "declined"} & case.keys():
        fails += start(case, image, out / "first", files[:1], "installed again")
    if not fails and not {"damaged", "declined"} & case.keys():
        fails += start(case, image, out / "second", files[:1], "installed")
    if not fails and "windows" in case:
        fails += windows_in_menu(case, image, out / "windows", files[:2])
    print(f"{name}: {'PASS' if not fails else f'{len(fails)} failed'}", flush=True)
    if not fails:
        for f in files:
            f.unlink()
    return len(fails)


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("image", type=pathlib.Path)
    a.add_argument("--cases", default=",".join(CASES))
    a.add_argument("--engine", type=pathlib.Path)
    a.add_argument("--out", type=pathlib.Path)
    a.add_argument("-j", type=int, default=3)
    a = a.parse_args()
    image = a.image.resolve(strict=True)
    engine = a.engine.resolve(strict=True) if a.engine else None
    if engine and engine.name != "vergence-install":
        sys.exit("install-test.py: --engine takes a file named vergence-install")
    out = (a.out or image.parent / "install-test").resolve()
    names = a.cases.split(",")
    if unknown := [n for n in names if n not in CASES]:
        sys.exit(f"install-test.py: no case called {unknown[0]}")
    failed = 0
    with concurrent.futures.ThreadPoolExecutor(a.j) as pool:
        for name, job in [(n, pool.submit(run, n, image, out / n, engine)) for n in names]:
            try:
                failed += job.result()
            except (RuntimeError, OSError, subprocess.CalledProcessError) as e:
                print(f"{name}: FAIL {e}", flush=True)
                failed += 1
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
