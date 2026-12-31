#!/usr/bin/env python3
"""Installs a live image onto virtual disks and starts each of them.

    tools/live-image/install-test.py IMAGE [--cases a,b] [--engine FILE] [--out DIR] [-j N]

Needs QEMU and /dev/kvm, not root, and about 8 GB of room and 4 GB of memory
for each case at a time. No real disk is ever named to QEMU.

In each case the live session starts from a virtual stick, the engine is asked
for things it must refuse, and then installs. The disk is started without the
stick, its password typed where it is encrypted, and the new system looked over
(install-inside.sh); then once more, with the start-up image made again as a new
kernel does. --engine tries a vergence-install that is not the image's own.
"""
import argparse, concurrent.futures, os, pathlib, subprocess, sys, tarfile, time

import test as live

HERE = live.HERE
LOGIN, SECRET = "engine-test1", "zebra-y7"
CASES = {
    # German at the disk's prompt; a disk just like it beside; something on it before.
    "bios-encrypted": dict(kind="bios", disk="virtio", encrypt=1, recovery=1, keyboard="de", twin=1, old=1),
    "uefi-encrypted": dict(kind="uefi", disk="nvme", encrypt=1, keyboard="us", small=1),
    "uefi-plain": dict(kind="uefi", disk="sata", keyboard="de", old=1),
    "bios-large": dict(kind="bios", disk="nvme", size="3T", keyboard="us"),
    "uefi-4k": dict(kind="uefi", disk="virtio", sector=4096, encrypt=1, keyboard="de"),
    # Written to very slowly by QEMU.
    "uefi-emmc": dict(kind="uefi", disk="emmc", size="32G", keyboard="us", patience=600),
    # Killed in the middle, and installed again.
    "bios-stopped": dict(kind="bios", disk="sata", encrypt=1, keyboard="us", stopped=1),
    # A stick that reads otherwise than it was written: nothing may be erased.
    "bios-damaged": dict(kind="bios", disk="virtio", keyboard="us", damaged=1),
}
NAMES = {"virtio": ("vdb", "vdc"), "nvme": ("nvme0n1", "nvme1n1"), "sata": ("sda", "sdb"), "emmc": ("mmcblk0", "")}
# What is pressed on a US keyboard for a German one to say it.
GERMAN = {"y": "z", "z": "y", "/": "shift-7", "-": "slash"}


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


def start(case, image, out, files, what):
    """The installed disk alone: its password, the login screen, a look inside."""
    m = Machine(case, image, out, files, stick=False)
    try:
        m.german = case["keyboard"] == "de"
        if case.get("encrypt"):
            time.sleep(30 if case["kind"] == "uefi" else 25)
            m.picture("prompt")
            m.type(SECRET + "\n")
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
    yes = lambda k: "yes" if case.get(k) else "no"
    env = out / "case.env"
    env.write_text(
        f"target={first}\nother={second if 'twin' in case else ''}\nsmall={second if 'small' in case else ''}\n"
        f"old={case.get('old', '')}\nstopped={case.get('stopped', '')}\ndamaged={case.get('damaged', '')}\nlogin={LOGIN}\nsecret={SECRET if case.get('encrypt') else ''}\n"
        f"encrypt={yes('encrypt')}\nrecovery={yes('recovery')}\nkeyboard={case['keyboard']}\nnetworks=no\n")
    if "damaged" in case:
        copy = out / "damaged.iso"
        subprocess.run(["cp", "--reflink=auto", str(image), str(copy)], check=True)
        copy.chmod(0o600)
        with open(copy, "r+b") as f:
            # Its middle is in the middle of the compressed system.
            f.seek(copy.stat().st_size // 2)
            byte = f.read(1)
            f.seek(-1, os.SEEK_CUR)
            f.write(bytes([byte[0] ^ 1]))
        image = copy
        files.append(copy)
    case["brought"] = [env] + ([engine] if engine else [])
    m = Machine(case, image, out / "install", files[:len(kinds)], stick=True)
    try:
        live.desktop(m)
        if not m.fails:
            m.console("anon", "voidlinux", "install")
            m.answers(600)
        fails = list(m.fails)
        m.told("sync", 5)
    finally:
        m.end()
    if not fails and "damaged" not in case:
        fails += start(case, image, out / "first", files[:1], "installed again")
    if not fails and "damaged" not in case:
        fails += start(case, image, out / "second", files[:1], "installed")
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
