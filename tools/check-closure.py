#!/usr/bin/env python3
"""What a fresh install of Vergence brings in, and whether any of it is a
display system's or a toolkit's we ship without (Void):

    python3 tools/check-closure.py [--repo URL|DIR]... [--pkg NAME] [--forbid NAME]...

Asks xbps itself: a dry run of `xbps-install vergence` into an empty root,
from the repositories given (first given, first asked, as /etc/xbps.d
orders them; without --repo, this machine's), so the answer is the one a
real install would get, repository order included. Prints the number of
packages and their size, and for each forbidden package found, the
packages in the install that need it. Exit 1 if any forbidden package is
in the install.

Forbidden by default: wayland and gtk+3, and the packages that only ever
brought them in (libdecor, SDL3). Programs of other desktops bring these
themselves; Vergence itself must install without them.
"""
import argparse
import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile

FORBIDDEN = ["wayland", "gtk+3", "libdecor", "SDL3"]


def conf_repos():
    """This machine's repositories, in xbps's order (files by name, lines in order)."""
    files = {}
    for d in ("/usr/share/xbps.d", "/etc/xbps.d"):
        for f in sorted(glob.glob(os.path.join(d, "*.conf"))):
            files[os.path.basename(f)] = f  # /etc's overrides /usr/share's of the same name
    repos = []
    for name in sorted(files):
        with open(files[name]) as fh:
            for line in fh:
                m = re.match(r"\s*repository\s*=\s*(\S+)", line)
                if m:
                    repos.append(m.group(1))
    return repos


def name_of(pkgver):
    return pkgver.rsplit("-", 1)[0]


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", action="append", default=[], help="a repository, first given first asked")
    ap.add_argument("--pkg", default="vergence")
    ap.add_argument("--forbid", action="append", help="a package that must not be installed (default: %s)" % ", ".join(FORBIDDEN))
    args = ap.parse_args()
    repos = [os.path.abspath(r) if os.path.isdir(r) else r for r in (args.repo or conf_repos())]
    forbidden = args.forbid or FORBIDDEN

    root = tempfile.mkdtemp(prefix="check-closure-")
    try:
        # The signing keys this machine trusts, so signed repositories are read.
        keys = os.path.join(root, "var/db/xbps/keys")
        shutil.copytree("/var/db/xbps/keys", keys)
        confdir = os.path.join(root, "xbps.d")
        os.makedirs(confdir)
        # One file, the repositories in order: xbps asks them as listed.
        with open(os.path.join(confdir, "00-repos.conf"), "w") as fh:
            fh.writelines(f"repository={r}\n" for r in repos)
        base = ["-C", confdir, "-r", root]
        run = subprocess.run(["xbps-install", *base, "-S", "-M", "-n", "-y", args.pkg], capture_output=True, text=True)
        if run.returncode != 0:
            sys.stderr.write(run.stdout + run.stderr)
            return 2
        # A dry run's line: pkgver, action, arch, repository, installed size, download size.
        plan = []  # (pkgver, repository, installed bytes, download bytes)
        num = lambda f, i: int(f[i]) if len(f) > i and f[i].isdigit() else 0
        for line in run.stdout.splitlines():
            f = line.split()
            if len(f) >= 4 and f[1] == "install":
                plan.append((f[0], f[3], num(f, 4), num(f, 5)))
        names = {name_of(p): (p, r) for p, r, *_ in plan}
        installed, download = sum(p[2] for p in plan), sum(p[3] for p in plan)
        print(f"{args.pkg}: {len(plan)} packages, {installed / 1e6:.0f} MB installed ({download / 1e6:.0f} MB to download), from:")
        for r in repos:
            print(f"  {sum(1 for p in plan if p[1] == r):4}  {r}")
        found = [n for n in forbidden if n in names]
        for n in found:
            # What in the install needs it (one step up: the road it came in on),
            # from the repositories' own reverse dependencies.
            q = subprocess.run(["xbps-query", *base, "-M", "-R", "-X", n], capture_output=True, text=True)
            need = sorted({name_of(p) for p in q.stdout.split()} & set(names))
            print(f"FORBIDDEN {names[n][0]} (from {names[n][1]}), needed by: {' '.join(need)}")
        if not found:
            print("none of: " + ", ".join(forbidden))
        return 1 if found else 0
    finally:
        shutil.rmtree(root, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
