#!/usr/bin/env python3
"""The lab's: what a change needs tested, worked out from what it touches.

    tools/lab/test-scope.py [--base REF | --base A..B] [--run] <host>
    tools/lab/test-scope.py [--base REF | --base A..B] [--run] local

Compares the working tree with REF (default origin/main: everything not yet
pushed, committed or not, untracked files too), or the commits A..B, maps the changed files to
the workspace's crates, and follows the dependency graph (cargo metadata on
<host>, after syncing the tree there) to every program that is built from a
changed crate. Then it says one of two things:

- SCOPED: only some programs change. Their crates' tests, clippy on the
  changed crates, fmt, and the display scenarios that start those programs,
  on <host> alone. With --run it runs them there.
- FULL: the server, the toolkit every app shares (vergence-ui,
  vergence-widgets), the build, the test tools or something it does not know
  changed: the whole workspace's tests and the whole display suite on
  each machine of the test pool, as before. It prints those commands; it
  never runs them.

`local` (or this machine's own name) is for a machine that holds a checkout
of its own: nothing is synced and nothing goes over ssh; the same commands
run in this checkout.

A program's binaries are separate: a change no other program is built from
cannot break another one. What a scenario starts is read from its script
(the names of the workspace's programs in it).
"""
import json
import os
import re
import shlex
import socket
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
SUITE = os.path.join(ROOT, "tools", "display-suite")

# Changing these reaches nearly everything: the full run.
WIDE = {"vergence-server", "vergence-ui", "vergence-widgets"}
# Paths that build or run nothing tests could see.
QUIET = ("docs/", "packaging/", "tools/lab/", "tools/notices.py", "tools/make-", "data/unicode/", "LICENSE",
         "THIRD-PARTY-NOTICES.md", "README.md", "ARCHITECTURE.md", "STATUS.md", "CONTRIBUTING.md", "CLAUDE.md",
         ".gitignore")
# The shell setups: their own tests, and the scenario that runs one in Terminal.
SHELL = ("data/shell/", "tools/shell-tests/")
SHELL_SCENARIO = "34-term-shell"
# Names scenarios use for a program besides its own.
ALIASES = {"vweb": "vergence-web"}


def git(*args):
    return subprocess.run(["git", "-C", ROOT, *args], capture_output=True, text=True, check=True).stdout


def changed_files(base):
    if ".." in base:
        return sorted(set(git("diff", "--name-only", base).split()))
    files = set(git("diff", "--name-only", base).split())
    files |= set(git("ls-files", "--others", "--exclude-standard").split())
    return sorted(files)


def lock_packages(base):
    """The packages whose entries the change to Cargo.lock touches (each
    hunk's `name = ` lines)."""
    diff = git("diff", "-U4", base, "--", "Cargo.lock")
    touched = set()
    for hunk in diff.split("\n@@")[1:]:
        touched |= set(re.findall(r'^[ +-]name = "([^"]+)"', hunk, re.M))
    return touched


def on(host, script, **kw):
    """Runs a shell script on <host> in its copy of the tree, or here in this
    checkout when host is None. In sh, whatever the login shell is."""
    if host is None:
        return subprocess.run(["sh", "-c", script], cwd=ROOT, text=True, **kw)
    return subprocess.run(["ssh", host, "sh -c " + shlex.quote("cd ~/src/vergence && " + script)], text=True, **kw)


def metadata(host):
    out = on(host, "cargo metadata --format-version 1 --no-deps", capture_output=True, check=True).stdout
    return json.loads(out)


def main():
    args = sys.argv[1:]
    base, run = "origin/main", False
    if "--base" in args:
        i = args.index("--base")
        base = args[i + 1]
        del args[i:i + 2]
    if "--run" in args:
        args.remove("--run")
        run = True
    if len(args) != 1:
        sys.exit(__doc__)
    host = args[0]
    # This machine's own checkout: no sync, no ssh.
    local = host in ("local", socket.gethostname())
    where = None if local else host

    files = changed_files(base)
    if not files:
        print("nothing changed against", base)
        return
    if not local:
        # sync.sh has said why on stderr (a host that holds a checkout of its own is refused).
        if subprocess.run([os.path.join(HERE, "sync.sh"), host], stdout=subprocess.DEVNULL).returncode != 0:
            sys.exit(f"not synced to {host}: nothing checked")
    meta = metadata(where)
    names = {p["name"] for p in meta["packages"]}
    dirs = {p["name"]: os.path.relpath(os.path.dirname(p["manifest_path"]), meta["workspace_root"])
            for p in meta["packages"]}
    rev = {n: set() for n in names}
    for p in meta["packages"]:
        for d in p["dependencies"]:
            if d["name"] in names:
                rev[d["name"]].add(p["name"])
    bins = {p["name"]: [t["name"] for t in p["targets"] if "bin" in t["kind"]] for p in meta["packages"]}

    crates, scenarios, full = set(), set(), []
    shell = False
    lock_crates = set()
    for f in files:
        owner = next((n for n, d in dirs.items() if f.startswith(d + "/")), None)
        if owner:
            crates.add(owner)
        elif f == "Cargo.lock":
            # Only the changed crates' own entries (a version moved): nothing more to test.
            lock = lock_packages(base)
            if not lock <= names:
                full.append("Cargo.lock (" + ", ".join(sorted(lock - names)) + ")")
            else:
                lock_crates = lock
        elif m := re.match(r"tools/display-suite/(\d\d-[^/]+)\.sh$", f):
            scenarios.add(m.group(1))
        elif f.startswith(SHELL):
            shell = True
            scenarios.add(SHELL_SCENARIO)
        elif f.startswith(QUIET) or f.endswith(".md"):
            continue
        else:
            full.append(f)

    # A workspace crate's lock entry changed but none of its files: tested like a changed crate.
    crates |= lock_crates
    # Every crate built from a changed one, and the programs among them.
    reach, todo = set(crates), list(crates)
    while todo:
        for user in rev[todo.pop()]:
            if user not in reach:
                reach.add(user)
                todo.append(user)
    programs = {b for c in reach for b in bins[c]}
    full += sorted(reach & WIDE)

    print(f"changed against {base}: {len(files)} files")
    print("  crates:", " ".join(sorted(crates)) or "none")
    print("  programs built from them:", " ".join(sorted(programs)) or "none")
    if full:
        print("FULL: " + ", ".join(full))
        print("  on each machine of the test pool:")
        print("    CARGO_TARGET_DIR=target-check cargo test -q --workspace")
        print("    python3 tools/app-check-source.py   (seconds: the apps' code against the app spec)")
        print("    tools/lab/display-suite.sh <host>   (here: sh tools/display-suite/run.sh)")
        if shell:
            print("    sh tools/shell-tests/run.sh")
        return

    known = {b for bs in bins.values() for b in bs} | set(ALIASES)
    for path in sorted(os.listdir(SUITE)):
        m = re.match(r"(\d\d-.+)\.sh$", path)
        if not m:
            continue
        text = open(os.path.join(SUITE, path), encoding="utf-8").read()
        starts = {ALIASES.get(t, t) for t in re.findall(r"[a-z][a-z-]*", text) if t in known}
        if starts & programs:
            scenarios.add(m.group(1))
    tests = " ".join(f"-p {c}" for c in sorted(reach))
    lint = " ".join(f"-p {c}" for c in sorted(crates))
    steps = []
    if shell:
        steps.append("sh tools/shell-tests/run.sh")
    if tests:
        steps.append(f"CARGO_TARGET_DIR=target-check nice cargo test -q {tests}")
    if lint:
        steps.append(f"CARGO_TARGET_DIR=target-check nice cargo clippy -q {lint} --all-targets")
    steps.append("cargo fmt --all -- --check")
    if programs:
        # The app spec's rules read from the code: seconds, so whenever an app changed.
        steps.append("python3 tools/app-check-source.py")
    print("SCOPED, in this checkout alone:" if local else f"SCOPED, on {host} alone:")
    for s in steps:
        print("   ", s)
    print("  display scenarios:", " ".join(sorted(scenarios)) or "none")
    if not run:
        return
    failed = False
    for s in steps:
        print(f"== {s}", flush=True)
        # Its status, not the filter's.
        script = f"{{ {s}; }} >/tmp/test-scope.$$ 2>&1; rc=$?; " \
            f"grep -v '^\\.*$' /tmp/test-scope.$$ | tail -25; rm -f /tmp/test-scope.$$; exit $rc"
        failed |= on(where, script).returncode != 0
    if scenarios:
        failed |= on(where, "sh tools/display-suite/run.sh " + " ".join(sorted(scenarios))).returncode != 0
    print("SCOPED RUN " + ("FAILED" if failed else "PASSED"))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
