# Where Vergence stands

The one status page. Each milestone's plan and progress
is in docs/<area>-milestone-N.md; the order of work and its reasons are in
the whitepaper's §9 (docs/Vergence-Whitepaper.md); wishes and what comes
after are in the roadmap.

Vergence runs as the daily desktop on Void Linux machines, Intel and AMD
graphics through Mesa; NVIDIA works as a second GPU through Mesa, and
NVIDIA's own driver waits for explicit sync. It also runs on a Raspberry Pi 5
under Raspberry Pi OS (Debian, systemd, 64-bit ARM), built from source. It is
developed and tested on Linux; FreeBSD was supported until December 2026 and
is not tested now (its code paths remain; a port is welcome).

## In progress

- **Vergence Remote** (remote milestone 1, for a later release): steps 1
  to 4 and the first part of step 6 built, the far computer's sound and the shared clipboard; next in the order of
  work (below). Left: files (the rest of step 5), the desk login taking the monitorless
  session onto the monitors, and full screen for every app (proposed).

## History

What each release brought, and what the lab builds have added since the
last one, is in [CHANGELOG.md](CHANGELOG.md).

## Next

The order after 0.7.1:

1. **Navigate basics**: history under the Back button, Bookmarks and
   History refinements.
2. **Vergence Remote**, the rest of it (remote milestone 1, redrafted;
   Connect, connect milestone 1): an app to use a Vergence machine from
   another as if at it (a KVM for use, not hardware), over SSH (WireGuard
   as the path), our own protocol only: display lists and compressed
   pixels, input, clipboard, files by SFTP, the login screen, the
   Dockworker's "viewing" tile, no prompt for the same user. The Vergence
   viewer first, then the Mac through the toolkit's portable build. Sound
   compressed for slow links, and video, later, with the recording
   milestone's encoder.
3. **The Vergence system** (live ISO milestone 1, answered): try Vergence
   live from a USB stick, our own installer (LUKS2 root), which also
   decides what a base install holds.
4. **Passwords** (passwords milestone 1): the desktop's own password store.
   The encrypted file, the service that opens it with the login and closes
   it with the lock, the window, the ways back in, backup and import are built;
   export is next. Not for real passwords before a security review.

After those: the rest of **Disks** milestone 1 (writing an image
to a stick, then burning one to a disc, and health behind Advanced);
what AlbumWall's milestone 2 left (compact mode, the equalizer); Mail on the web component.

## Built

| Area | What | Plan |
|---|---|---|
| Server | The display server: DRM/KMS, GPU rendering with a CPU fallback, every screen at its own scale, several GPUs, headless screens | server-, gpus-, headless-milestone-1 |
| Protocol | The session bus and native window protocol (a window of versions, grown by addition, with a compatibility test), the control socket for tests | bus-, native-, app-packages-milestone-1 |
| Display lists | Toolkit windows sent as scenes and drawn by the server; the magnifier sharp | display-lists-milestone-1 |
| Toolkit | vergence-ui and vergence-widgets: text, widgets, the Open/Save dialog, text areas, spelling | toolkit-milestone-1, -2; editor-milestone-1 |
| Windows | The server-drawn bar with tabs, window memory, snapping, Alt+Tab, styles (dialogs, palettes, sidebar windows), full screen | bar-, windows-, window-styles-milestone-1 |
| Seat | Pointer, keyboard and touch decided in vergence-seat | seat-milestone-1 |
| Look | Frost, light and dark with contrast floors, rounded corners, our own icons, pointers and fonts | look-milestone-1 |
| Shell | The dock with live tiles and the drawer, the launcher, named desktop actions, the overview | shelf-milestone-1, -2; dock-, overview-milestone-1 |
| Login | vdm: the login screen and the lock screen | vdm-milestone-1 |
| Session | Everything back after a restart; documents fresh after a deliberate close | session-milestone-1 |
| Meaning | Contract 3: widgets acted on by meaning, the agent interface with permission, the magnifier | meaning-milestone-1 |
| Terminal agent | Terminal on the agent interface: tabs read and typed in by grant per tab, the agent's own window, refusals at password prompts and root tabs, marks in the bar, Escape twice to stop | terminal-agent-milestone-1 |
| Archives | FileView extracts archives (zip, tar.*, 7z, rar and more) and compresses to .zip, through libarchive in a confined helper; nothing written outside, links only inside | archive-milestone-1 |
| Settings | Grouped pages, displays, input, Wi-Fi, energy, notifications, apps | settings-milestone-1, -2; app-settings-milestone-1 |
| Sound | OSS, ALSA and the PulseAudio protocol: outputs, volume, playback streams | sound-milestone-1 |
| Apps | Edit, FileView (tabs, sidebar, drives, disk images, the Space preview), Navigate (the web browser), AlbumWall, Marginal, Deadwax (the CD ripper), Media Player, Reader (PDF on our own engine), Close-Up, Terminal, Calculator, System Monitor, Disks, Remote Viewer, Force Quit, Screenshot | editor-, files-milestone-1..3, reader-, pdf-, tools-, screenshots-milestone-1 |
| Drives | One drive list kept by the server, eject that lets a stick go; what is thrown away on a stick stays in a trash of its own there | drives-milestone-1 |
| Preview | Space's window shaped for what it shows; Hymie (WAV, FLAC, MP3, ALAC, AAC) in Rust | preview-milestone-1 |
| Recording | Screen recording through GStreamer in a confined helper, the graphics chip's encoder where it takes the size; screen sharing for other programs through the portal | recording-milestone-1, -2 |
| Gestures | Pinch to windows, the desktop's swipes | gestures-milestone-1, -2 |
| Perception | Each input timed to the frame that showed its answer; the suite's budgets | perception-milestone-1 |
| No Wayland | Our apps native only; the Wayland layer a switch for other desktops' programs | no-wayland-milestone-1 |
| The tree | One format, files split by part, comments that keep the why, these documents | tree-milestone-1 |

## Built, with checks by hand still open

Seat 1 (key repeat, X11, drag and drop by hand), shelf 1 (two monitors on one
machine), look 1, VDM 1 (a YubiKey at the login screen, several monitors):
each milestone doc lists what is left.

## Known issues

- **The dock's tiles are marked changed every frame** though their pixels
  stay the same (found by the remote view's damage: a 240x48
  strip of tiles damaged ~60 times a second on a still desktop). Monitors
  redraw that strip for nothing (power); remote views send nothing for it
  (a pull sends only pixels that differ).

- **Avalonia apps on Wayland show the old X11 pointer**: Avalonia's Wayland backend loads the pointer theme
  with no name at size 24 (WaylandCursorManager.cs), ignoring XCURSOR_THEME,
  so libwayland-cursor falls back to its built-in cursors. Later: a "default"
  theme inheriting Vergence's at login, and an upstream Avalonia change
  (theme, size, scale, wp-cursor-shape-v1).
- **The HDMI/DisplayPort sound of a monitor is not offered** as an output yet
  where PipeWire picked the analog profile; choosing outputs later.

- **A GPU reset can leave the screen white**: once seen when a driver
  reset the server's GL context after repeated GPU hangs (an Intel UHD 630
  under FreeBSD's drm-kmod); the server kept running but drew only white
  until restarted. Our part: the server does not notice every lost GL
  context and rebuild its renderer.
- **A lab tile can flood the log**: "vtile: more than 16 rows, 240
  chart values or 8 controls", thousands of lines a day from a tile script
  that sends too much (lab tiles are not in packages).

- **A stale `/run/vdm/power-key`** (vdm killed and not restarted) makes
  acpid ignore the power key until a reboot (packaging review, L3).

## Not built yet

The drawer's filter field; a calendar in the clock's card; weather and
system-log tiles; docks on several screens; explicit sync and NVIDIA's own
driver (whitepaper §8.3); the rest of Smithay's replacement
(docs/borrowed-review.md); connecting to servers from FileView; packages for
other distributions (Raspberry Pi OS builds from source today; plain Debian
and Ubuntu should too, untested).
