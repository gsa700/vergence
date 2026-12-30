#!/usr/bin/env python3
"""The saved passwords' service with the real vdm, as root, in a virtual
machine: logins, locks, sleep, vdm restarted, a service that is stopped.

  run.py VDM KEYS EXAMPLE
        vdm, vergence-keys and vergence-keys' example "keys-vm", all built

Needs qemu-system-x86_64, /dev/kvm, cpio, openssl, and this system's own
kernel and tools, from which the machine's memory disk is made (guest.sh is
its first program). No root here. Output: ~/.cache/vergence-lab/keys-vm/.
"""
import os
import platform
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORK = Path.home() / ".cache/vergence-lab/keys-vm"
TOOLS = """bash cat ls mkdir mkfifo mount sleep chmod grep sed tr tail setsid setpriv kill mknod readlink seq stat dd sha256sum head
 date chown rm rev cp insmod umount unshare
 fsfreeze""".split()
LIMIT = 1200


def memory_disk(vdm, keys, example):
    root = WORK / "root"
    shutil.rmtree(root, ignore_errors=True)
    for d in """proc sys dev run tmp etc/pam.d var/lib/vdm var/empty usr/bin usr/lib usr/libexec/vergence
             usr/share/wayland-sessions home/tester home/other""".split():
        (root / d).mkdir(parents=True)
    for link, to in {"bin": "usr/bin", "sbin": "usr/bin", "lib": "usr/lib", "lib64": "usr/lib", "usr/sbin": "bin",
                     "usr/lib64": "lib"}.items():
        (root / link).symlink_to(to)

    def program(src, to, mode=0o755):
        to = root / to.lstrip("/")
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(os.path.realpath(src), to)
        to.chmod(mode)
        for line in subprocess.run(["ldd", src], capture_output=True, text=True).stdout.splitlines():
            lib = next((w for w in line.split() if w.startswith("/")), None)
            if lib and not (root / "usr/lib" / os.path.basename(lib)).exists():
                program(lib, "/usr/lib/" + os.path.basename(lib))

    for t in TOOLS:
        where = shutil.which(t, path="/usr/bin:/usr/sbin:/bin:/sbin")
        if not where:
            sys.exit(f"{t} is not installed here")
        program(where, f"/usr/bin/{t}")
    (root / "usr/bin/sh").symlink_to("bash")
    program(vdm, "/usr/bin/vdm")
    # As installed: nobody but root may read it, so nobody can attach to it.
    program(keys, "/usr/libexec/vergence/vergence-keys", 0o711)
    program(example, "/usr/bin/vergence-server")
    # The window as it is installed, and a program that is not it.
    program(example, "/usr/bin/vergence-passwords", 0o711)
    program(example, "/usr/bin/another")
    for m in ("permit", "unix"):
        program(f"/usr/lib/security/pam_{m}.so", f"/usr/lib/security/pam_{m}.so")
    checked = "".join(f"{k} required pam_unix.so\n" for k in ("auth", "account", "password"))
    for s in ("vdm", "vdm-unlock", "vdm-elevate"):
        (root / "etc/pam.d" / s).write_text(checked + "session required pam_permit.so\n")
    (root / "etc/pam.d/vdm-greeter").write_text("".join(
        f"{k} required pam_permit.so\n" for k in ("auth", "account", "session")))
    (root / "usr/share/wayland-sessions/vergence.desktop").write_text(
        "[Desktop Entry]\nName=Vergence\nExec=/usr/bin/vergence-server session\n")
    # For a drive that does not answer; none where the kernel has it built in.
    for m in Path("/lib/modules", platform.release(), "kernel/fs/fuse").glob("fuse.ko*"):
        shutil.copy(m, root)
    # And for one that stands still for a while.
    needed = []
    for m in ("virtio_pci", "virtio_blk", "ext4"):
        said = subprocess.run(["modprobe", "-S", platform.release(), "-D", m], capture_output=True, text=True).stdout
        needed += [w[1] for w in map(str.split, said.splitlines()) if w and w[0] == "insmod" and w[1] not in needed]
    (root / "modules").mkdir()
    for n, m in enumerate(needed):
        shutil.copy(m, root / "modules" / f"{n:02}-{os.path.basename(m)}")
    shutil.copy(HERE / "guest.sh", root / "init")
    (root / "init").chmod(0o755)
    (root / "etc/passwd").write_text(
        "root:x:0:0::/:/bin/bash\ntester:x:1000:1000::/home/tester:/bin/bash\n"
        "other:x:1001:1001::/home/other:/bin/bash\n_vdm:x:300:300::/var/empty:/bin/false\n")
    (root / "etc/group").write_text("root:x:0:\nwheel:x:4:tester\ntester:x:1000:\nother:x:1001:\n_vdm:x:300:\n")
    (root / "etc/nsswitch.conf").write_text("passwd: files\ngroup: files\nshadow: files\n")

    def hashed(word):
        return subprocess.run(["openssl", "passwd", "-6", word], capture_output=True, text=True, check=True).stdout.strip()

    (root / "etc/shadow").write_text(
        f"root:*:20000::::::\ntester:{hashed('correct-horse-1')}:20000:0:99999:7:::\n"
        f"other:{hashed('other-pass-2')}:20000:0:99999:7:::\n_vdm:*:20000::::::\n")
    (root / "etc/shadow").chmod(0o600)
    out = WORK / "memory-disk"
    # Everything root's but the homes, which the machine's first program hands over.
    with open(out, "wb") as f:
        names = subprocess.run(["find", "."], cwd=root, capture_output=True).stdout
        subprocess.run(["cpio", "-o", "-H", "newc", "-R", "0:0", "--quiet"], cwd=root, input=names, stdout=f, check=True)
    return out


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    os.umask(0o022)
    WORK.mkdir(parents=True, exist_ok=True)
    disk, said = memory_disk(*sys.argv[1:]), WORK / "said"
    slow = WORK / "slow"
    slow.unlink(missing_ok=True)
    with open(slow, "wb") as f:
        f.truncate(64 << 20)
    subprocess.run(["mkfs.ext4", "-q", str(slow)], check=True)
    said.unlink(missing_ok=True)
    kernel = platform.release()
    with open(WORK / "console.log", "wb") as log:
        run = subprocess.Popen(
            ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "2048", "-smp", "2", "-nodefaults",
             "-display", "none", "-vga", "std", "-no-reboot", "-nic", "none",
             "-kernel", f"/boot/vmlinuz-{kernel}", "-initrd", str(disk),
             "-append", "console=tty0 console=ttyS0 vergence.keys-vm quiet loglevel=4",
             "-drive", f"file={slow},format=raw,if=virtio", "-serial", "stdio", "-serial", f"file:{said}"], stdin=subprocess.DEVNULL, stdout=log, stderr=log)
    shown, lines = 0, []
    until = time.monotonic() + LIMIT
    try:
        while time.monotonic() < until and run.poll() is None and "over" not in lines:
            time.sleep(0.2)
            lines = said.read_text(errors="replace").splitlines() if said.exists() else []
            for line in lines[shown:]:
                print(line, flush=True)
            shown = len(lines)
    finally:
        run.kill()
        run.wait()
    passed, failed = (sum(x.startswith(w) for x in lines) for w in ("PASS", "FAIL"))
    whole = "over" in lines
    print(f"{passed} passed, {failed} failed" + ("" if whole else f"; it did not reach its end: {WORK}/console.log"))
    sys.exit(0 if whole and passed and not failed else 1)


main()
