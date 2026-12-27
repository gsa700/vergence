#!/usr/bin/env python3
"""Writes the Void templates of Vergence's app packages from APPS below, and
the `vergence` package that brings in the core and the apps (app packages
milestone 1, step 4):

    python3 tools/make-app-packages.py

- packaging/void/srcpkgs/<app>/template for each app: built alone from the
  same commit as the core, or its own (OWN_COMMITS) (`cargo build -p <crate>`), with the app's own
  version (its crate's) and revision; it installs the app's program, desktop
  entry and icon, and needs vergence-core at CORE_MIN or later (the first
  core whose bus takes it: the one number).
- packaging/void/srcpkgs/vergence/template: no files of its own; it brings in
  vergence-core and every app, until what a base install holds is decided.
- the `_apps` line of packaging/void/srcpkgs/vergence-core/template: the
  programs the core leaves to the app packages.

The commit, checksum and core version come from vergence-core's template, so
bump that first; an app's version comes from its crate. A rebuild of an app
whose version did not change (the toolkit changed under it) takes a new
revision: REVISIONS below.
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, ".."))
SRCPKGS = os.path.join(ROOT, "packaging", "void", "srcpkgs")

# The first vergence-core whose bus takes these apps (bus version 59, the
# window: app packages milestone 1). Raise it when an app needs a newer bus.
CORE_MIN = "0.5.1pre8"

# An app that needs a newer core than CORE_MIN for something beside the bus.
CORE_NEEDS = {
    # Navigate: the web service's protocol 33 (a download carries the number
    # of what asked for it).
    "vergence-browser": "0.7.2pre21",
    # Edit 0.9.0: Open Recent keeps a history, and its off switch is the
    # core's (Settings > Privacy).
    "vergence-edit": "0.6.1pre23",
    # Reader 0.5.4: a trackpad's pinch zooms (bus v69's gestures).
    "vergence-reader": "0.6.1pre6",
    # The playing helper (vergence-play) is the core's: Preview starts it too.
    "vergence-player": "0.6.1pre3",
    # Close-Up 0.7.1: a JPEG turned saved in place by its EXIF tag, a crop
    # saved as a JPEG copy (the core's picture helper: --turn, --jpeg).
    "vergence-closeup": "0.6.1pre7",
    # Marginal 0.1.0: Find art's cover.jpg made in the core's picture helper
    # (--art, vergence-decode's art module), first in the core after d79a4202.
    "vergence-marginal": "0.6.1pre24",
    # Deadwax 0.1.0: tested beside this core, and no earlier one.
    "vergence-deadwax": "0.7.2pre9",
}

# Package (= crate = program), what it is, extra run-time dependencies.
APPS = [
    ("vergence-term", "Vergence Terminal", ""),
    # WebKit: the pages are drawn by the core's web service with it (wpewebkit).
    ("vergence-browser", "Navigate, Vergence's web browser", "wpewebkit"),
    ("vergence-edit", "Edit, Vergence's text editor", ""),
    ("vergence-calc", "Vergence Calculator", ""),
    ("vergence-closeup", "Close-Up, Vergence's picture viewer", ""),
    ("vergence-reader", "Reader, Vergence's PDF reader", ""),
    ("vergence-disks", "Disks, Vergence's disk utility", ""),
    # htop: its menus open a process (or all of them) in htop in a terminal.
    ("vergence-hw", "System Monitor for Vergence", "htop"),
    ("vergence-albumwall", "AlbumWall for Vergence, a wall of every album you own", ""),
    ("vergence-remote-viewer", "Vergence Remote Viewer", ""),
    # GStreamer: files are decoded with it by the core's playing helper; no codecs of ours.
    ("vergence-player", "Media Player for Vergence, for video and sound files", "gst-plugins-base1 gst-plugins-good1"),
    ("vergence-marginal", "Marginal, Vergence's tag and art editor for a music library", ""),
    ("vergence-deadwax", "Deadwax, Vergence's CD ripper, each track checked against AccurateRip", ""),
]

# Programs a package installs beside its own (built from their own crates).
EXTRA_PROGRAMS = {
    # Holds Terminal's shells so a restart of the display server doesn't end them.
    "vergence-term": ["vergence-term-keeper"],
}

# An app released between cores: its own commit and that tarball's checksum,
# and the core's commit it was released beside. Once the core moves on, the
# entry no longer counts (the app is built from the core's commit again) and
# can go.
OWN_COMMITS = {
    # No lines in a picture it enlarges.
    "vergence-remote-viewer": (
        "477fca97b92f39f07c936275b2eb6e4bba8338c3",
        "1ee81edc73ae62edbddcd2c0f8dcff1bd9b42ab54cb0227253fcc91837bedf5a",
        "e2543c2348dceb85fe0dc7a5004b16029ac028b1",
    ),
}

# An app rebuilt without a new version: its revision here (default 1).
REVISIONS = {
    # Core 0.7.2pre22: every app built from the core's commit.
    "vergence-term": 18,
    "vergence-browser": 18,
    "vergence-edit": 30,
    "vergence-calc": 30,
    "vergence-closeup": 22,
    "vergence-reader": 20,
    "vergence-disks": 30,
    "vergence-hw": 29,
    "vergence-albumwall": 14,
    "vergence-remote-viewer": 39,
    "vergence-player": 30,
    "vergence-marginal": 14,
    "vergence-deadwax": 13,
}


def field(text, name):
    m = re.search(rf"^{name}=(.*)$", text, re.M)
    if not m:
        sys.exit(f"vergence-core's template has no {name}=")
    return m.group(1)


def crate_version(crate):
    text = open(os.path.join(ROOT, "crates", crate, "Cargo.toml")).read()
    m = re.search(r'^version\s*=\s*"([^"]+)"', text, re.M)
    if not m:
        sys.exit(f"{crate} has no version of its own (version.workspace): give it one")
    return m.group(1)


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


core_path = os.path.join(SRCPKGS, "vergence-core", "template")
core = open(core_path).read()
commit, checksum, core_version = field(core, "_commit"), field(core, "checksum"), field(core, "version")
maintainer, homepage = field(core, "maintainer"), field(core, "homepage")
makedepends = re.search(r'^makedepends="[^"]*"', core, re.M | re.S).group(0)

for pkg, desc, extra in APPS:
    version = crate_version(pkg)
    app_commit, app_checksum, built_from = commit, checksum, "Built from the same commit as vergence-core, alone."
    if pkg in OWN_COMMITS and OWN_COMMITS[pkg][2] == commit:
        app_commit, app_checksum, _ = OWN_COMMITS[pkg]
        built_from = "Built from a commit of its own, later than vergence-core's."
    programs = [pkg] + EXTRA_PROGRAMS.get(pkg, [])
    build_args = " ".join(f"-p {p}" for p in programs)
    vbins = "".join(f"\tvbin target/${{RUST_TARGET}}/release/{p}\n" for p in programs)
    deps = f"vergence-core>={CORE_NEEDS.get(pkg, CORE_MIN)}" + (f" {extra}" if extra else "")
    # Its desktop entry and icon, where it has them (Remote Viewer is started by Settings).
    entry = ""
    if os.path.exists(os.path.join(ROOT, "data", "applications", f"{pkg}.desktop")):
        entry += f"\tvinstall data/applications/{pkg}.desktop 644 usr/share/applications\n"
    if os.path.exists(os.path.join(ROOT, "data", "icons", f"{pkg}.svg")):
        entry += f"\tvinstall data/icons/{pkg}.svg 644 usr/share/icons/hicolor/scalable/apps\n"
    write(os.path.join(SRCPKGS, pkg, "template"), f"""# Template file for '{pkg}'
# Generated by tools/make-app-packages.py: edit the list there, not this file.
pkgname={pkg}
version={version}
revision={REVISIONS.get(pkg, 1)}
# {built_from}
_commit={app_commit}
build_style=cargo
make_build_args="{build_args}"
hostmakedepends="pkg-config"
{makedepends}
# A core whose bus takes it (the bus's window of versions).
depends="{deps}"
short_desc="{desc}"
maintainer={maintainer}
license="Apache-2.0 OR GPL-2.0-or-later"
homepage={homepage}
distfiles="https://github.com/gsa700/vergence/archive/${{_commit}}.tar.gz"
checksum={app_checksum}

do_install() {{
{vbins}{entry}	vlicense LICENSE-APACHE
}}
""")

names = " ".join(p for p, _, _ in APPS)
# The core's build leaves every app package's programs to them.
app_programs = " ".join(q for p, _, _ in APPS for q in [p] + EXTRA_PROGRAMS.get(p, []))
write(os.path.join(SRCPKGS, "vergence", "template"), f"""# Template file for 'vergence'
# Generated by tools/make-app-packages.py: edit the list there, not this file.
# What a base install holds is not decided yet: until it is, this brings in
# the core and every app, as the one package did.
pkgname=vergence
version={core_version}
revision=1
metapackage=yes
depends="vergence-core>={core_version} {names}"
short_desc="Desktop with its own display server, toolkit and applications"
maintainer={maintainer}
license="Apache-2.0 OR GPL-2.0-or-later"
homepage={homepage}
""")

core = re.sub(r'^_apps=.*$', f'_apps="{app_programs}"', core, flags=re.M)
write(core_path, core)
print(f"{len(APPS)} app templates, vergence {core_version} (core {core_version}, apps need core {CORE_MIN})")
