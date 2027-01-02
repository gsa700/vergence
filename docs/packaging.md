# Packaging notes

What a package of Vergence needs from the system, collected as it comes up.
`tools/install.sh` does
these things on a machine by hand today; a package (an xbps template, a
Debian package, a port) has to do the same through its own means:
dependencies, files it owns, and steps after installing. Void is packaged
today; Raspberry Pi OS installs from source (below; Debian and Ubuntu
should do the same, untested); the FreeBSD
sections describe code that is kept but not tested since December 2026.

## Void: the signed package repository

Test builds are published as a signed xbps repository at
https://gsa700.github.io/vergence-repo/current (`vergence` with its core
and apps, below, and the `wpewebkit` its browser uses). xbps asks to import the signing key the first
time; the key's fingerprint is stated here, apart from the repository, so a
repository that was tampered with cannot also change what to check it
against:

    20:9f:56:80:a5:63:e3:f1:dd:71:07:76:fb:a9:f2:02

The repository also has a spare key, not in use:

    fc:7d:e0:e2:14:09:b2:6c:83:2e:e2:5e:53:d3:87:18

`vergence-core` brings its public half (since 0.7.5), so that a machine which
has it can be moved to the spare without a question, should the first key be
lost or have to be replaced. A key change is announced here first; an import
prompt with any other fingerprint should be declined.

### The packages

`vergence` is what to install: it brings in `vergence-core` and every app,
and holds no files of its own. `vergence-core` is the core: the server (with
the bar, the dock and the desktop), the login screen, Settings, Files, Force
Quit, the web service, the helpers, the icon theme and fonts. Each app is a
package of its own, named after its program: `vergence-term`,
`vergence-browser` (Navigate), `vergence-edit`, `vergence-calc`,
`vergence-closeup`, `vergence-reader`, `vergence-disks`, `vergence-hw`
(System Monitor), `vergence-albumwall`, `vergence-remote-viewer`. An app
carries its own version (its crate's; how mature it is, below) and needs a
`vergence-core` whose bus takes it (the bus's window of versions, crates/vergence-protocol), so an app
updates alone, and a newer core keeps older apps working.

An app's version says how far along it is toward done, not how much work
went in: the minor number on a scale (0.1 to 0.2 works but misses basics;
0.3 to 0.4 usable with gaps you hit; 0.5 to 0.6 everyday use, the gaps are
extras; 0.7 to 0.8 complete for its purpose; 0.9 polish; 1.0 when the
maintainer says it is done), a step up the scale a judgment; milestones and
fixes within a step move the patch number.

`tools/make-app-packages.py` writes the apps' templates and `vergence`'s from
its list, taking the commit and core version from `vergence-core`'s template:
bump that, run it, and bump an app's crate version (or its revision in the
script, for a rebuild that changes nothing of its own) when it changed.

## The optional wallpaper collections

Each collection is a package of its own, `vergence-wallpapers-<number>`
(packaging/void/srcpkgs/vergence-wallpapers-1), built from
github.com/gsa700/vergence-wallpapers and published in the same signed
repository. Its pictures go in `share/backgrounds/vergence-wallpapers-<number>/`;
the vergence package carries only their previews
(`share/vergence/wallpaper-previews/<number>/`) and the list of collections
its release offers (crates/vergence-dm/src/collections.rs). The Wallpaper
page offers them; vdm installs or removes one (`wallpapers.install`,
`wallpapers.remove`) with the system's package manager after the
administrator's password, the package's name made from the number. A
collection is frozen once shipped: new pictures make the next one. A
collection left off the list is retired: no longer offered or installed,
kept by whoever has it.

## Raspberry Pi OS (and Debian, Ubuntu, untested): from source

No packages yet: `cargo build --release`, then `sudo tools/install.sh --vdm`.
On a Debian-family system install.sh also:

- writes vdm's PAM files from Debian's own stack (`@include common-auth`,
  `common-account`, `common-session`, `common-password`), so pam_systemd
  registers the session with logind;
- installs `vdm.service` for systemd (in place of Void's runit service) and
  a system-sleep hook, and enables the service with `--vdm`;
- leaves Navigate out when no usable WebKit is found (install.sh asks
  `vergence-web --check-webkit`; `--no-browser` leaves it out by choice): Debian's
  `libwpewebkit` lacks the API Navigate uses, so links open in the system's
  browser (Chromium on a Raspberry Pi; building WebKit on a Pi takes hours).

logind gives the seat and polkit sees the active session, so the polkit
rules and seatd that Void needs (below) are not needed. The build and run
packages are listed in CONTRIBUTING.md. Builds for 64-bit ARM come from the
same source (a Raspberry Pi 5 builds a release in about ten minutes).

## FreeBSD: the package (kept, not tested since December 2026)

`tools/freebsd/make-pkg.sh` makes `dist/vergence-<version>.pkg` from a
release build as an ordinary user (`pkg create`; the version is the
workspace's plus a UTC date stamp, so a later build sorts after an earlier
one). Installed with `pkg install ./dist/vergence-….pkg` as root. It
carries:

- the files `install.sh --destdir` stages, plus what install.sh writes
  into the system: `etc/rc.d/vdm`, the PAM files in
  `/usr/local/etc/pam.d` (vdm looks there after `/etc/pam.d` on FreeBSD,
  vergence-dm `paths::PAM_DIRS`), `etc/fonts/conf.d/90-vergence-fonts.conf`,
  `/etc/autofs/special_vergence_media`;
- the setuid helpers as `root:vergence 4750` (in the packing list);
- dependencies: the packages owning the libraries our programs link
  themselves, plus seatd, dbus, mesa-dri and xkeyboard-config;
- a pre-install script (the `vergence` group, the `_vdm` account in
  `video`) and a post-install script (`/var/db/vdm`, the font cache).

What stays the administrator's, said in the message pkg shows: enabling
seatd, dbus, vdm and autofs (`sysrc`), each user into `video` and
`vergence`, `vdm login-screen on` for the login screen at boot, and the
`/media` line in `/etc/auto_master`. The list is checked on a machine where
the person installing is not root: every step that needs root is one a real
user meets too.

A machine set up earlier with `install.sh` has PAM files in `/etc/pam.d`;
they are found first, so remove `/etc/pam.d/vdm*` after installing the
package.

## One rule for every platform

- **An app needs a core at least as new as its bus version.** The server
  takes apps from `bus::FLOOR` to its own bus version (version 59's window),
  so a package of an app requires the core (`vergence`) at the bus version
  it was built for or later; older apps keep working with a newer core.
- **Two setuid helpers** (the FreeBSD code only): `libexec/vergence/sound-default`
  and `libexec/vergence/media-eject`, owner root, group video, mode 4750.
- `libexec/vergence/vergence-decode` (the confined picture helper) and
  `libexec/vergence/vergence-choose` (the file dialog for other apps) are
  plain programs.

## Removable drives

The session mounts a USB stick or card when it is plugged in
(files milestone 1), `noexec` and `nosuid` on every system.

**Linux** (udisks2, over the system bus):

- Needs: `udisks2` (which brings `polkit`) and a running system D-Bus.
- **With logind** (systemd distributions; tested on Raspberry Pi OS):
  nothing more. polkit
  sees the active local session and udisks2's own rules allow the mount.
- **Without logind** (Void with seatd): polkit cannot tell the
  person at the machine from anyone else, so udisks2 refuses every mount
  ("Not authorized") until a rule allows it. Install
  `tools/linux/50-vergence-drives.rules` as
  `/etc/polkit-1/rules.d/50-vergence-drives.rules` (mode 644). It lets the
  seat group (`_seatd` on Void) mount, eject and power off removable
  drives only; internal disks (udisks2's `*-system` actions) still need an
  administrator.
- **Without logind**, RealtimeKit refuses real-time priority for the same
  reason, and sound runs at ordinary priority: the session bus's realtime
  portal (org.freedesktop.portal.Realtime, which PipeWire asks first) passes
  requests on to RealtimeKit (`rtkit`, its service enabled by vergence-setup),
  and `tools/linux/50-vergence-realtime.rules` lets the seat group have it.
  RealtimeKit keeps its own limits; the portal raises only the asking
  program's own threads.
- **Without logind**, polkitd must run as a service (Void:
  `/var/service/polkitd`); udisksd starts on demand over D-Bus.
- **After installing polkit**, the system bus has to reload its
  configuration (`dbus-send --system --dest=org.freedesktop.DBus /
  org.freedesktop.DBus.ReloadConfig`, or a reboot) before polkitd can claim
  its name; until then polkitd starts and exits again every second ("Lost
  the name org.freedesktop.PolicyKit1").

**FreeBSD** (the base system's automounter; not tested since December 2026):

- Nothing to install: autofs is in the base system.
- `/etc/autofs/special_vergence_media` from `tools/freebsd/media-map`
  (mode 755): only removable devices (`da`, `mmcsd`, `sdda`, `cd`), FAT
  writable by the video group.
- `/etc/auto_master`: `/media  -vergence_media  -nosuid,noatime,autoro`
  in place of the system's `/media` line (install.sh keeps the original as
  `/etc/auto_master.before-vergence`).
- `autofs_enable=YES` in rc.conf; automountd and autounmountd running.
- exFAT and NTFS sticks need `fusefs-exfat` and `fusefs-ntfs` (FreeBSD's
  own map says so in the system log when one is plugged in).

## The seat

- **With logind**: nothing.
- **Without logind**: `seatd` enabled (Void: `/var/service/seatd`;
  FreeBSD: `seatd_enable` in rc.conf), and each user of the session in the
  seat group (`_seatd` on Void, `video` on FreeBSD).

## Packages a Void machine needed

For building: `base-devel pkg-config` and the `-devel` packages of
`libseat libinput libxkbcommon MesaLib libgbm wayland eudev-libudev
libdrm`. At run time: `seatd libinput libxkbcommon xkeyboard-config
mesa-dri mesa-vulkan-intel wayland xorg-server-xwayland (only for X11
apps, off by default) fontconfig noto-fonts-ttf noto-fonts-cjk-sans-variable noto-fonts-emoji adwaita-icon-theme hicolor-icon-theme
linux-firmware-intel openbsd-netcat (vctl) xrdb (Xft.dpi for X apps)
udisks2 polkit`; for screens on an NVIDIA GPU, `mesa-vulkan-nouveau
vulkan-loader` (install.sh says so when it finds one).

## Wi-Fi

Without NetworkManager, `wpa_supplicant` enabled for each card, its
control socket for the `wheel` group (`ctrl_interface_group=wheel`,
`update_config=1`); the settings app's Wi-Fi page works for users in wheel.
