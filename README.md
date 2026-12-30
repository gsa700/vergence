# Vergence

![A desktop in use, planning a trip: Navigate on NOAA's aurora forecast, Edit with the trip's notes in Markdown, and FileView on Pictures, over a photo wallpaper, with the dock and its orb below](docs/screenshots/desktop.jpg)

Vergence is the movement of both eyes converging on one point so that you see
one clear image. This project does the same for a desktop: every monitor and
every toolkit converge on one answer, so every application is the right size,
in the right place and readable, on any monitor setup, for every user.

Vergence is a desktop written in Rust from the display server up: its own
server (no X11 or Wayland compositor underneath), its own native window
protocol, its own toolkit, and a set of apps built on them. It is inspired by
NeXTSTEP: few, clear apps that work alike, a desktop drawn by one hand, and
documents that are the center of things.

**Platforms:** developed and tested on Linux: **Void Linux** on x86-64,
and **Raspberry Pi OS** on a Raspberry Pi 5 (64-bit ARM, Debian-based, with
systemd), built from source. Other Debian-family systems (Debian, Ubuntu)
take the same path and should work, but are not tested yet. FreeBSD was supported until
December 2026 and is not tested now; its code paths remain, and the dual
license (below) is there so the BSDs can carry Vergence: a port is welcome.

## What it is

- **A display server** that draws every screen at its own scale from the
  windows' display lists, so text is sharp on any monitor, and that keeps
  each window's place for each monitor setup. Wayland programs (Firefox,
  GTK, Qt) run in it too; X11 programs can, if you switch them on.
- **One look, drawn by the server**: title bars with tabs, frost, light and
  dark styles with contrast floors, a dock with live tiles, a launcher, an
  overview, snapping, Alt+Tab.
- **Apps on its own toolkit**: FileView (the file manager, with a Quick
  Look-style preview), Navigate (the web browser, on WebKit), AlbumWall (a
  wall of your albums that plays them), Edit, Reader (PDF on its own engine),
  Close-Up (pictures), Terminal (with suggestions from each command's manual
  as you type), Media Player, Marginal (tags and art), Deadwax (a CD ripper),
  Disks, Remote Viewer (another Vergence computer in a window), Settings,
  Calculator, System Monitor, Force Quit and Screenshot.
- **A login and lock screen** of its own (vdm).
- **Agents as first-class users**: every widget publishes what it means, and
  an AI agent (or a screen reader) can act on an app by name, with the
  user's permission per agent and per app.
- **Untrusted files in confined helpers**: pictures, PDFs and sound are
  parsed in processes that can do nothing else (seccomp on Linux; the
  FreeBSD code uses Capsicum).

STATUS.md says what is built and what comes next.

## Screenshots

<table>
<tr>
<td><a href="docs/screenshots/overview.jpg"><img src="docs/screenshots/overview.jpg" alt="The overview, Super+Tab: Edit, FileView, Navigate, Calculator, Terminal and Reader at a glance, with a field to find a window by typing"></a><br>The overview (Super+Tab): every window at a glance.</td>
<td><a href="docs/screenshots/dark-tint.jpg"><img src="docs/screenshots/dark-tint.jpg" alt="Dark style in the evening: Navigate showing the Rust book in its own dark theme, System Monitor on the processors, and Terminal after a release build"></a><br>Dark style: pages that have a dark look show it.</td>
</tr>
<tr>
<td><a href="docs/screenshots/reader.jpg"><img src="docs/screenshots/reader.jpg" alt="Reader on a photography club's field card about photographing the aurora, beside Edit with trip notes"></a><br>Reader, on its own PDF engine, beside Edit.</td>
<td><a href="docs/screenshots/edit-terminal.jpg"><img src="docs/screenshots/edit-terminal.jpg" alt="A small Rust project: Edit with syntax colors on its source, Navigate on the standard library's documentation, and Terminal with its tests passing"></a><br>Edit, Navigate and Terminal on a small Rust project.</td>
</tr>
</table>

Each staged in a fresh session with the shipped defaults: a made-up
person's files and public web pages, nobody's own.

## Try it

**On Void Linux (glibc)**, from Vergence's signed package repository. As
root:

    xbps-install -Su    # the system up to date first (run it again if xbps updates itself)
    echo 'repository=https://gsa700.github.io/vergence-repo/current' > /etc/xbps.d/20-vergence.conf
    xbps-install -S vergence
    vergence-setup      # once: lists what it enables (seatd, vdm and the rest), asks once

xbps asks to import the repository's key the first time: accept it only if
its fingerprint is `20:9f:56:80:a5:63:e3:f1:dd:71:07:76:fb:a9:f2:02`
(docs/packaging.md). The login screen starts when the setup is done.
Updates come with the rest of the system (`xbps-install -Su`).

**From the source** (development, and Raspberry Pi OS; Debian and Ubuntu
untested):

    cargo build --release
    sudo tools/install.sh --vdm
    vergence            # from a text console, or choose Vergence at the login screen

On Debian-family systems install.sh sets up their PAM files and systemd
service as well (tested on Raspberry Pi OS). Navigate needs Vergence's WebKit (the wpewebkit package on
Void): where none is found (Raspberry Pi OS, whose WebKit lacks the
API Navigate uses), install.sh leaves Navigate out and links open in the
system's own browser, Chromium on a Pi.

CONTRIBUTING.md has the details: what to install first, running a session
from the checkout or headless, the tests, and removing Vergence.

## Read on

- [ARCHITECTURE.md](ARCHITECTURE.md): the map of the code, crate by crate.
- [CONTRIBUTING.md](CONTRIBUTING.md): building, running, testing, and the
  rules the code keeps.
- [STATUS.md](STATUS.md): where things stand.
- [CHANGELOG.md](CHANGELOG.md): what each release brought, and what is new
  since the last one.
- [docs/Vergence-Whitepaper.md](docs/Vergence-Whitepaper.md): the design
  (a PDF beside it).
- [docs/Vergence-17-Days.pdf](docs/Vergence-17-Days.pdf): how Vergence went
  from an idea to its first release in 17 days.
- [docs/remote-protocol.md](docs/remote-protocol.md) and
  [docs/syntax-files.md](docs/syntax-files.md): formats for others to write to.

## License

Copyright 2026 David Erickson.

Vergence is licensed under either of

- the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)), or
- the GNU General Public License, version 2 or (at your option) any later
  version ([LICENSE-GPL](LICENSE-GPL)),

at your option (SPDX: `Apache-2.0 OR GPL-2.0-or-later`). One part is
GPL-2.0-or-later only: crates/vergence-hymie-aac, the AAC decoder ported from
FAAD2, which runs as a helper program of its own (libexec/vergence/
vergence-hymie-aac) and is linked into nothing else. Apache-2.0 for
permissive use, as in the Rust and BSD worlds, with its patent grant; the GPL
for GPL projects, including GPLv2 ones, which cannot take Apache-2.0 code.
Both come with no warranty and no liability for the authors.

Unless you say otherwise, a contribution you submit is licensed the same way,
with no additional terms.

The code Vergence is built with keeps its own licenses: see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md), generated by
`tools/notices.py` (run it after changing dependencies). Code copied in keeps
its license file beside it (crates/vergence-server/LICENSE-smithay.txt,
third_party/drm-rs/LICENSE).
