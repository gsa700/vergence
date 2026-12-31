# Contributing to Vergence

Vergence is a desktop written in Rust: its own display server, native window
protocol, toolkit and apps. ARCHITECTURE.md is the map; STATUS.md says what is
built and what is next; docs/Vergence-Whitepaper.md is the design. This file
is how to build it, run it, test it, and the rules the code keeps.

## Platforms

Developed and tested on Linux: Void Linux (glibc) first, on x86-64, and
Raspberry Pi OS (Debian-based, systemd) on a Raspberry Pi 5, 64-bit ARM,
from source. Debian and Ubuntu take the same path but are not tested yet:
reports welcome. Void defines what a feature is; elsewhere it builds,
is tested where a machine runs it, and uses the equivalents where they exist.
Vergence installs on top of a stock system set up by its own installer: disk
layout, encryption and backups are the system's business, not ours. FreeBSD
was supported until December 2026 and is not tested now; its code paths stay,
and the license is dual so the BSDs can carry Vergence: a port is welcome, as
are ports to other systems by those who use them. Keep one platform's
interfaces (udev, /sys, systemd, logind; devd, sysctl) out of the core: where
the platforms must differ, say so in the code and the docs. Code that names
numbers the kernel defines (open flags, ioctls, system calls) chooses them by
processor as well as by system: they differ between x86 and ARM.

## Build

You need Rust (rustup's stable, or the system's package), a C toolchain, and
the system's graphics stack (DRM/KMS, GBM, EGL and OpenGL ES through Mesa),
libinput, xkbcommon and seatd (or logind). The packages, as the project's
own machines have them:

- **Void:** `xbps-install git rust cargo pkg-config libinput-devel
  libxkbcommon-devel libseat-devel libgbm-devel libdrm-devel
  eudev-libudev-devel wayland-devel wayland-protocols libsodium-devel sqlite-devel mesa-dri seatd
  fontconfig openbsd-netcat udisks2 dbus socklog-void pipewire wireplumber
  alsa-pipewire`, plus `xorg-server-xwayland` for X11 programs and Mesa's
  Vulkan driver for a second GPU (`mesa-vulkan-nouveau` for NVIDIA). The
  session starts PipeWire (with WirePlumber and pipewire-pulse) for other
  programs' sound, since a Void without systemd runs no sound server by
  itself; `[sound] pipewire = false` in desktop.toml leaves it out, and
  vergence-setup routes ALSA programs through it. udisks2 mounts drives and
  needs the system bus (install.sh enables `dbus`); a base Void runs no
  syslog, so enable socklog for vdm's log (`ln -s /etc/sv/socklog-unix
  /etc/sv/nanoklogd /var/service/`). On a fresh Void install a cold
  `cargo build --release` takes about a minute on a fast desktop CPU.
- **Raspberry Pi OS (tested), Debian and Ubuntu (untested; the same
  packages should do):** rustup's stable Rust (the system's
  may be too old), then `apt install build-essential pkg-config libarchive-dev
  libsodium-dev libsqlite3-dev libssl-dev libinput-dev libxkbcommon-dev libseat-dev libgbm-dev libdrm-dev
  libudev-dev libwayland-dev wayland-protocols libfontconfig-dev libpam0g-dev
  dbus udisks2 polkitd netcat-openbsd zsh nano pipewire wireplumber
  pipewire-alsa rtkit fonts-dejavu fonts-noto-core fonts-noto-cjk
  fonts-noto-color-emoji libegl1 libgles2 libgl1-mesa-dri`. logind gives the
  seat (no seatd needed); install.sh writes the PAM files from Debian's
  `common-*` stack and a systemd service for vdm. On a Raspberry Pi 5 a first
  `cargo build --release` takes about ten minutes; the Pi's own
  Chromium is the web browser there (install.sh leaves Navigate out where no
  usable WebKit is found).

    cargo build --release
    cargo test --workspace

If you run a Vergence session from your checkout's `target/`, build tests
into another directory (`CARGO_TARGET_DIR=target-check`), so a rebuild never
replaces the binaries a running session uses.

## Install (Void: the package)

On Void, Vergence installs under `/usr` as the xbps package `vergence`, which
brings in the core (`vergence-core`) and a package for each app
(packaging/void/srcpkgs; docs/packaging.md). They
enable nothing, Void's way; afterwards run `sudo vergence-setup`
once: it enables seatd, vdm, the system bus and polkitd, Wi-Fi and a system
log, adds you to the seat's group, listing every change and asking once. Then log out
and back in, or reboot.

Until the project has a repository of its own, build the package yourself:

    git clone --depth 1 https://github.com/void-linux/void-packages
    cd void-packages && ./xbps-src binary-bootstrap
    cp -r /path/to/vergence/packaging/void/srcpkgs/* srcpkgs/
    ./xbps-src pkg vergence
    sudo xbps-install --repository=hostdir/binpkgs vergence
    sudo vergence-setup

A machine has the package or a checkout's install (below, under
`/usr/local`), not both: **before** installing the package, remove a
checkout's install with `sudo tools/install.sh --uninstall` (install.sh
refuses to install over the package, and its uninstall removes only files it
wrote itself). If the package then will not unpack `/etc/sv/vdm/supervise`,
remove that folder (runit made it for the old service; vdm keeps running
until a reboot) and install again.

To remove it: `sudo vergence-setup --undo` (vdm disabled, which ends the
login screen and every Vergence session; automatic login and the login screen
at boot off; acpid's handler as it was), then the `sudo xbps-remove`
line it prints, which names every installed package whose name starts with
`vergence`: `vergence` alone holds no files, and removing it leaves the core
and the apps. WebKit (`wpewebkit`), which came with them, has a line of its
own there: remove it too if nothing else uses it. Your
settings under `~/.config/vergence` stay, as does the `_vdm` account (Void
keeps system accounts). Members of the seat's group (`_seatd`) may mount,
eject and power off removable drives and attach disk images (polkit's rule,
`/usr/share/polkit-1/rules.d/50-vergence-drives.rules`; a file of the same
name in `/etc/polkit-1/rules.d` replaces it): add only the people who sit at
the machine. The same group may have real-time priority from RealtimeKit,
which sound needs (`50-vergence-realtime.rules` beside it).

## Run

- **Installed from a checkout** (development): `sudo tools/install.sh` puts the server, the apps, the
  helpers (in libexec/vergence), the session files and the login screen's
  daemon under /usr/local (`--prefix`, `--destdir` for packages,
  `--uninstall`). Log in on a text console and run `vergence`. The login
  screen at boot is a choice: `sudo tools/install.sh --vdm` turns it on
  (or `sudo vdm login-screen on`, from vdm's next start), `--no-vdm` off. The server takes apps
  from `bus::FLOOR` to its own bus version, so an app needs a core at least
  as new as the bus version it was built for, and older apps keep working.
- **From the checkout:** `tools/vergence-session` starts a development
  session (the control socket on, so `tools/vctl` can drive it).
- **Headless:** `tools/vergence-headless start|env|stop` runs a session with
  screens in memory, its own home and runtime directory, the real monitors
  untouched; `eval "$(tools/vergence-headless env)"` points `tools/vctl` at
  it. This is how the display suite runs. It takes the server from
  `$VERGENCE_SERVER`, else `target-check/release`, else `target/release` in
  the checkout, else **the installed `vergence-server`**: with another
  `CARGO_TARGET_DIR`, set `VERGENCE_SERVER` or you test the installed one.
  Its home and runtime directory (`~/.cache/vergence-headless`) are one per
  user: one headless session (or suite run) at a time.
- **`vctl` without `VCTL_SOCKET`** (the `eval` line above) finds the session
  in your runtime directory: your real one. Mind which it is before sending
  keys or `quit`.
- The server's log is `~/.local/state/vergence/server.log`; settings are in
  `~/.config/vergence/desktop.toml`.

## Test

What the tests are and why, how to run them and how to write a display
scenario: [docs/Testing.md](docs/Testing.md).

- `cargo test --workspace`: unit tests, geometry tests at every clean scale
  (crates/vergence-server/src/geometry_tests.rs), and fuzz tests of
  everything read from outside: the protocols, pictures, sound files,
  archives, tunnel files (`FUZZ_ITERS=<n>` for a long run). New fuzz tests
  use the test-only crate vergence-fuzz (its generator, its mutators, and
  `trying()` before each input).
- **The machine going wrong under an app**: `sh tools/fault-place.sh DIR --
  command` runs a command (a headless session and its app, a scenario) where
  DIR/full is a full disk, DIR/readonly read-only and DIR/gone a drive that
  can be pulled, without root; crates/vergence-faults, loaded with
  LD_PRELOAD, adds read errors, hung mounts and slow disks by path. An app
  under them keeps answering, says what failed in words, and loses nothing.
- **The fuzz tests' long run**, `sh tools/fuzz-long.sh`: every fuzz test in
  release with millions of tries, before each release (overnight on a dev
  box). A crate that fails is run again keeping its inputs, so the one it
  ended on is on disk; it goes into the crate's test data with a test that
  replays it.
- `cargo fmt --all -- --check` and `cargo clippy --workspace`: the tree is
  formatted with rustfmt (rustfmt.toml: width 120); new code adds no clippy
  warnings.
- **The display suite**, `sh tools/display-suite/run.sh [scenario...]`: each
  scenario in tools/display-suite/NN-*.sh runs in a headless session of its
  own and checks windows, pixels and app behavior; logs and screenshots go to
  `~/.cache/vergence-lab/display-suite/`. Run it before pushing anything that draws. It
  builds what it needs in release into the checkout's `target-check/`
  (whatever `CARGO_TARGET_DIR` says), a few minutes the first time.
- **The shell tests**, `sh tools/shell-tests/run.sh [case...]`: the zsh and
  bash setups (data/shell) in throwaway homes, checking that a person's own
  settings survive startup and live reload. Run them after changing either
  file; scenario 34 shows the zsh setup in Terminal.
- **The display check**, `sh tools/display-check.sh <screen> [scale...]` (or
  `--headless "<spec>"`): one-pixel seams at each scale on a running session.
- **Other desktops' apps**, `sh tools/compat-check.sh [app...]` (`install`
  first; a Void machine): the apps of `tools/compat-apps.txt` on Wayland, on
  X11 and with both off, with pictures and a captioned film. Before a full
  release, and after changing how foreign windows are placed or sized.
- **The agent check**, `tools/agent-check.sh`: an MCP agent against Edit,
  Settings and FileView in a headless session.
- Fake monitors: `vergence-harness fake --name N --product 0xNNNN --serial N
  --mode 4k30|1080p60 --size-mm WxH --out FILE` makes an EDID;
  `vctl screen add --fake WxH MMxMM` adds a screen in memory to a running
  session.
- A GPU hang: run `tools/gpu-report.sh [pid...]` before killing anything;
  `tools/test-guard.sh SECONDS -- cargo test ...` does it for tests that run over.

A change is done when it builds and passes its tests on Void (x86-64); a
change near the platform (FFI, system calls, open flags, ioctls, seccomp,
GPU or display choice, install.sh, vdm) also on Raspberry Pi OS (64-bit
ARM, Debian-based, systemd). `VERGENCE_FRAME_TIMES=1` (or a `vergence-frame-times`
file in a running session's runtime folder) logs where frames and scene
draws spend their time, for changes that should make drawing cheaper.

## Rules the code keeps

- **Rust throughout.** EDID, profiles, decoders, protocols and the like live
  in library crates the server and apps share.
- **Our own parts, unless borrowing is necessary.** Before adding code from
  another project (a crate, a program, a protocol extension only for
  borrowed clients), open the question with the maintainer: what it is, why
  it is necessary, what writing our own would take. docs/borrowed-review.md
  lists everything not written here. Interfaces of the operating system
  (DRM/KMS, evdev, GBM, EGL, Vulkan, the system's libraries) are not
  borrowing. Ported code keeps its provenance and license beside it.
- **License: `Apache-2.0 OR GPL-2.0-or-later`** (LICENSE-APACHE, LICENSE-GPL).
  The one exception is crates/vergence-hymie-aac (GPL-2.0-or-later, ported
  from FAAD2), used only by its own helper program. Check a dependency's
  license before adding it (anything copyleft or unusual needs the
  maintainer's word) and rerun `python3 tools/notices.py` to regenerate
  THIRD-PARTY-NOTICES.md (`--check` says whether it is current).
- **Security** (whitepaper §7.3): no network socket in the server; no
  unauthenticated control interface (every socket checks its peer's uid; the
  control socket exists only in test sessions); saved state owner-only
  (0600). Untrusted files are parsed in confined helpers, never in an app's
  own process (whitepaper §6.10; vergence-decode's `confine`: seccomp on
  Linux, its system calls listed per processor; Capsicum in the FreeBSD code).
- **The bus grows by addition.** `vergence_protocol::bus::VERSION` changes
  with any change to the wire, and the server takes every client from
  `bus::FLOOR` up (version 59's window). So a change is an addition: a new
  message (its `since`), or a new field at a message's end, read as its
  default when an older peer leaves it off; nothing changes meaning. A change
  that can't be one waits for a release, which may raise `FLOOR`. Note the
  change at the top of crates/vergence-protocol/src/bus.rs and extend the
  round-trip and fuzz tests.
- **No compatibility layers.** Vergence runs natively; no emulation of one
  system on another and no shims for other desktops' internals.
- **X11 programs are off by default** (desktop.toml `[x11] enabled = true`
  starts Xwayland). **Our own programs never need Wayland**: they find the
  session by `VERGENCE_BUS`; the Wayland layer (`[wayland] enabled`) is for
  other desktops' programs, and the display suite runs with it off.
- **Comments explain why**, in plain present-tense American English: the
  rule and its reason, standing on their own. They say why, not who decided
  or when (git keeps that); a piece of work may be named by its milestone
  ("drives milestone 1"). The same goes for the docs.
- **American spelling** in code, comments, docs and the interface.
- **Mind the battery**: Vergence runs
  on laptops, so every choice that keeps the machine awake is weighed.
  Idle means idle: a window that is not in front, is hidden or minimized,
  or has nothing changing draws nothing and asks for no timer (a caret
  blinks only in the window with the keyboard; a player keeps playing but
  stops redrawing its clock and meters when it cannot be seen). Prefer
  being told (a waker, an event, inotify) to polling; when polling cannot
  be helped, slowly (minutes, not seconds) and only while it matters.
  Motion runs for its length and stops. A new timer, thread or wakeup in a
  plan says what it costs at idle. The server tells each window when it
  cannot be seen (minimized, or the session locked: bus v42,
  `WinEvent::Seen`); the toolkit then draws no motion, and a program that
  keeps time of its own stops its timers in `Program::seen`.
- After adding a crate, a dependency or a version, commit the updated
  Cargo.lock.

## How work is planned

Each piece of work is a milestone with a plan in docs/<area>-milestone-N.md:
why, what it does, the steps, what is not in it, questions for the
maintainer and their answers, then progress as it is built. A milestone
closes when its checks pass on both platforms and the maintainer has tried
it. The whitepaper's §9 holds the order of work; STATUS.md holds where things
stand.

## The project's own lab

tools/lab/ holds scripts for the machines Vergence is developed on (a git
copy on one machine, builds on dev boxes over ssh); CLAUDE.md describes that
lab and how its AI collaborator works in it. Nothing outside tools/lab/
depends on it.
