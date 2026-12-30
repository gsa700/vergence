#!/usr/bin/env python3
"""The saved passwords' store on a real file system, in a virtual machine whose
power is cut at a random moment, again and again.

  cuts.py EXAMPLE [TIMES] [btrfs|ext4]
        vergence-keys' example "keys-cuts", built

After each cut the store has to open, hold what the last finished save put in it
(or the one that was going on), and its older versions have to open too. What
the machine had not yet written is lost at a cut; what it had sent to its disk
is not, so a disk that lies about that is not tried here.

Needs qemu-system-x86_64, /dev/kvm, cpio, mkfs, Python 3.14, and this system's own
kernel. No root. Output: ~/.cache/vergence-lab/keys-cuts/.
"""
import os
import platform
import random
import re
import select
import shutil
import subprocess
import sys
import time
from compression import zstd
from pathlib import Path

WORK = Path.home() / ".cache/vergence-lab/keys-cuts"
KERNEL = platform.release()


def memory_disk(example, system):
    root = WORK / "root"
    shutil.rmtree(root, ignore_errors=True)
    for d in "proc dev disk modules usr/lib".split():
        (root / d).mkdir(parents=True)
    for link in ("lib", "lib64", "usr/lib64"):
        (root / link).symlink_to("usr/lib" if "/" not in link else "lib")
    shutil.copy(example, root / "init")
    for line in subprocess.run(["ldd", example], capture_output=True, text=True).stdout.splitlines():
        lib = next((w for w in line.split() if w.startswith("/")), None)
        if lib:
            shutil.copy(os.path.realpath(lib), root / "usr/lib" / os.path.basename(lib))
    seen = []
    # btrfs asks for its checksum by name, which no list of what it needs says.
    for m in ("virtio_pci", "virtio_blk", "crypto-crc32c", system):
        said = subprocess.run(["modprobe", "-S", KERNEL, "-D", m], capture_output=True, text=True).stdout
        seen += [w[1] for w in (line.split() for line in said.splitlines()) if w and w[0] == "insmod" and w[1] not in seen]
    for n, m in enumerate(seen):
        to = root / "modules" / f"{n:02}.ko"
        if m.endswith(".zst"):
            to.write_bytes(zstd.decompress(Path(m).read_bytes()))
        else:
            shutil.copy(m, to)
    out = WORK / "memory-disk"
    with open(out, "wb") as f:
        names = subprocess.run(["find", "."], cwd=root, capture_output=True).stdout
        subprocess.run(["cpio", "-o", "-H", "newc", "-R", "0:0", "--quiet"], cwd=root, input=names, stdout=f, check=True)
    return out


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    times = int(sys.argv[2]) if len(sys.argv) > 2 else 100
    system = sys.argv[3] if len(sys.argv) > 3 else "btrfs"
    seed = int(os.environ.get("CUTS_SEED", time.time()))
    chance = random.Random(seed)
    os.umask(0o022)
    WORK.mkdir(parents=True, exist_ok=True)
    first, disk = memory_disk(sys.argv[1], system), WORK / f"disk-{system}"
    disk.unlink(missing_ok=True)
    with open(disk, "wb") as f:
        f.truncate(512 << 20)
    subprocess.run([f"mkfs.{system}", "-q", str(disk)], check=True)
    last, saves, in_save, bad = 0, 0, 0, 0
    print(f"seed {seed}", flush=True)
    for cut in range(times):
        run = subprocess.Popen(
            ["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-m", "768", "-smp", "2", "-nodefaults", "-display", "none",
             "-no-reboot", "-nic", "none", "-kernel", f"/boot/vmlinuz-{KERNEL}", "-initrd", str(first),
             "-append", f"console=ttyS0 quiet loglevel=1 panic=-1 cuts={system}", "-serial", "stdio",
             "-drive", f"file={disk},format=raw,if=virtio,cache=writeback"],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        said, until = b"", time.monotonic() + 60
        started = False
        while time.monotonic() < until and run.poll() is None:
            if select.select([run.stdout], [], [], 0.002)[0]:
                said += os.read(run.stdout.fileno(), 65536)
            if not started and b"whole" in said and said.endswith(b"\n"):
                started, until = True, time.monotonic() + chance.uniform(0, 1.2)
            if b"LOST" in said:
                break
        run.kill()
        said += run.stdout.read()
        run.wait()
        text = said.decode(errors="replace")
        found = re.search(r"found (\d+) entries (\d+) older (\d+) whole (\d+)", text)
        now = int(found[1]) if found else -1
        if not found or not last <= now <= last + 1 or found[2] != "300" or found[3] != found[4]:
            bad += 1
            print(f"FAIL at cut {cut}: {last} was saved; {found[0] if found else text[:1500]}", flush=True)
            shutil.copy(disk, WORK / f"bad-{system}-{cut}")
            if not found:
                break
        in_save += now == last + 1
        done = [int(n) for n in re.findall(r"saved (\d+)\r?\n", text)]
        saves += len(done)
        last = done[-1] if done else now
    print(f"{cut + 1} cuts on {system}, {saves} saves, {in_save} times the one not yet finished was there, {bad} failed")
    sys.exit(1 if bad else 0)


main()
