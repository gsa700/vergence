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
  to 4 and the first part of step 6 built; next in the order of work (below).
  Left: clipboard and files (step 5), the desk login taking the monitorless
  session onto the monitors, and full screen for every app (proposed).

## Since v0.6.0

In the lab builds (0.6.1pre1 to pre25, the last on 2026-12-16), for the
next release:

- **Media Player** (media player milestone 1): video and sound in a
  window of its own, decoded by the system's GStreamer in a confined helper
  (vergence-play) that draws into the window's region, never in the app;
  the sound formats Hymie knows played by Hymie, gapless; subtitles, the
  queue, controls over the picture that fade while it plays; MPRIS shared
  with AlbumWall. Space's preview plays video and sound through the same
  helper.
- **Screen recording and sharing** (recording milestones 1 and 2):
  Super+Shift+5's bar records the screen, with the computer's sound, the
  microphone or both, through GStreamer in a confined helper
  (vergence-record): the graphics chip's encoder (VA-API) where it takes the
  size, openh264 in software otherwise, the pictures handed over in
  graphics memory, off the server's main thread, at a chosen frame rate;
  Settings > Screen Capture for the format and folder; a recording that
  cannot start says truly why. Other programs share the screen through the
  portal's ScreenCast (vergence-screencast, PipeWire), asked of the person
  first.
- **No Wayland for our own** (no Wayland milestone 1): the session is named
  by its bus (`VERGENCE_BUS`); the toolkit's Wayland road is removed;
  Settings > Windows has a switch for the Wayland layer (on unless set
  off), X11 under it; with it off no Wayland socket is opened, and a
  program that needs it says so. The dock tells other desktops' windows
  from ours. The display suite runs with the layer off.
- **Perception** (perception milestone 1, whitepaper principle 9): each
  input timed to the vertical blank that showed its answer (bus v70); the
  suite holds the budgets (typing within two frames, a press, a wheel
  notch or a window's start within 100 ms, no frame missed in a scroll).
  A new window's first frame two frames sooner; every app starts sooner
  (its GPU renderer made only when needed); Reader's first page and
  Close-Up's preview at once.
- **Holds** (bus v71): a program keeps the screens on or the machine awake
  (Navigate while a video plays, Media Player, AlbumWall; D-Bus screensaver
  inhibit at the edge); Settings > Energy names what holds them.
- **Gestures** (gestures milestones 1 and 2): a trackpad's pinch to windows
  (zoom in Reader, Navigate and Close-Up), and the desktop's own swipes.
- **Navigate** 0.6.6 to 0.6.7: zoom in 10% steps, tabs opened beside their
  opener, a selection searched for or gone to, Mood Lighting from the first
  frame, a new icon. Pages in WebKit's own sandbox (bubblewrap,
  xdg-dbus-proxy). **Protection milestone 4**: generic hiding by the names a
  page has, and the network rules, the page itself and pop-ups judged by
  our own code outside WebKit (WebKit's rules 26,274 to 2,442), so a news
  page with Protection on loads within about 10% of its time with it off.
- **Edit** 0.9.0 (editor milestones 2 to 4): line commands, patterns in
  Find on our own vergence-regex, UTF-16 and the Western encodings, change
  case, convert indentation, invisible characters shown, Open Recent, and a
  Markdown preview (vergence-markdown: tables, task lists, pictures).
- **Close-Up** 0.7: cropping, saving by the EXIF turn and replacing an
  original only where nothing is lost, the whole screen.
- **Marginal** 0.1.0, the tag and cover editor, on the toolkit: FLAC, MP3
  and M4A tags written safely with Undo, MusicBrainz and the Cover Art
  Archive, lyrics, clean-ups.
- **Window memory**: a logout keeps each window's place; a window a
  program opens from another goes back where it was.
- **Faults and fuzzing**: fault scenarios (a mount that never answers, a
  disk gone) for ten apps, each saying the failure in a person's words and
  keeping its window (APP-29, APP-30); every parser of untrusted input
  (Hymie and its tags, AAC, pictures, archives, WireGuard files) and both
  sides of the remote protocol fuzzed.
- **The app spec and app-check**: each app checked against the written
  rules, in parallel (`-j N`), as the display suite now runs too.


**v0.6.0 released 2026-12-10**, after a day's soak as the lab build
0.5.1pre43. Closed since v0.5.0, all in 0.6.0:

- **Performance** (performance milestone 1, steps 1-3, measured on a
  Raspberry Pi 5 at 4K): the pointer on the display's cursor plane (moving
  it costs no frame; its images were in a format the plane refused, on every
  machine); a window's scene drawn only where it changed (a text cursor's
  blink redraws a cell, not the window) and on a thread of its own, so a
  window being drawn never holds up the pointer; the desktop no longer
  redrawn for a pointer passing over it; a frame report for measuring
  (`VERGENCE_FRAME_TIMES`, or a `vergence-frame-times` file in the runtime
  folder of a running session).
- **Pointer shapes and scroll bars:** only the active window (and its dialogs)
  sets the pointer's shape, as on macOS; a new shape shows after 60 ms, a
  scroll bar widens after 120 ms, so a pointer passing by changes nothing;
  scroll bars narrow when the pointer leaves (Reader's now widens too).
- **64-bit ARM and Debian**: Vergence builds and runs on a Raspberry Pi 5
  under Raspberry Pi OS: install.sh's PAM and systemd setup for Debian, the
  display GPU chosen by its connectors (the Pi shows with one chip and draws
  with another), the helpers' seccomp lists and the open flags by processor
  (on ARM, a link that should have been refused was followed: fixed).
  Navigate is left out where no usable WebKit is found.

- **App packages** (app packages milestone 1): the bus became a window of
  versions (bus version 59: the server takes programs from `bus::FLOOR` up,
  and Hello and Welcome agree on a version, so an app built for an older bus
  keeps working with a newer server, and the protocol grows only by
  addition); a program can say the oldest bus it needs; a compatibility
  test replays frames recorded from real sessions; and Vergence ships as a
  package per app (`vergence-core`, ten apps, and `vergence`, which brings
  them all in), each app with its own version saying how mature it is.
  An app-only change is now one small package and no session restart.
- **Terminal standards** (terminal standards milestone 1): what Claude
  Code, Codex and curses programs expect: mode reports, colors asked for,
  styled and colored underlines, blink, the bell, links (OSC 8 and
  addresses, Ctrl+click), the kitty keyboard protocol, cursor shapes,
  titles kept and put back, sizes in pixels.
- **Suggestions as you type** (completion milestone 1): Terminal shows a
  command's options by the cursor, read from its man page (mdoc and man(7):
  84% of the pages that have options) or, for packaged programs, a guarded
  `--help` (vergence-options); an option's argument gets values of its kind
  (files, processes, signals, hosts, users, packages). It sits on top of the
  shell: Alt+Enter takes a suggestion, and Tab, Enter and the arrows stay
  the shell's. Vergence's zsh setup reports the line as it's edited (OSC
  6973); other shells are read off the screen. A switch in Terminal's
  settings, off by default where the shell already runs a suggestion plugin.
- **Actions on things** (actions milestone 1): each kind of thing has one
  menu, wherever it shows up (vergence-actions). A right click in Terminal's
  output on a process's number (under a `PID` heading, after `kill` or
  `wait`, in `pgrep`'s or `pidof`'s output, or as `pid=`), on a file or
  folder that is there, or on an address puts its actions at the head of
  the menu: a process gets System Monitor's own menu (Quit and Force Quit
  ask first; another user's goes through the elevation prompt; Show in
  System Monitor is `vergence-hw --pid`), a folder Open in Files, New Tab
  Here and, at an empty prompt, cd Here. Found only at the click: nothing
  scans or marks the output. System Monitor's process menu is built from
  the same lines.
  The zsh setup's folder report (OSC 7) now encodes spaces and accents
  correctly, so new tabs open in such folders.
- **Emoji and every script** (terminal emoji milestone 1): grapheme
  clusters with widths from Unicode 18's own tables, color emoji (an
  emoji's sequence one glyph, in both renderers), the CJK and emoji fonts
  installed with Vergence.
- **A laptop's lid and battery:** a laptop awake with its lid shut and no
  other screen is put back to sleep, and what woke it (a USB device) cannot
  again until the lid opens; on the battery, a card at 10 %, one that stays
  at 7 %, and at 5 % a count of a minute, then a shut down (or sleep, or
  nothing: `[energy.battery] critical`).
- **Bluetooth** (steps 1 and 2): Settings > Bluetooth turns the radio on or
  off, and pairs, connects and forgets devices through BlueZ, a pairing's
  question asked in the page. Pairing is root's on the system bus (BlueZ's
  own policy lets any local account pair a keyboard): vdm's helper does it
  for the people at the machine. Sound to a paired speaker is PipeWire's.
  Devices that say what they are are listed first, the rest in range kept
  out of the way. By hand: a speaker, a mouse and a phone (its six digits
  asked in the page), sound to the speaker with the session locked, and an
  adapter on USB pulled and put back with the page open.
- **One way to read and change desktop.toml:** every program finds the
  person's file in the same place and reads what is in effect (Navigate
  missed the machine's settings); every change to it, from Settings, an
  app's settings window or the dock, is made the same way: one at a time,
  never over a file that could not be read, owner-only. A table's line may
  carry a comment; a layer that is not used is said so.
- **At rest while nobody looks:** System Monitor and Disks read nothing
  while their windows are minimized or the session is locked (the toolkit's
  `Seen`, for any app that reads on a timer); Settings' VPN page reads again
  only while a tunnel is up.
- **VPN** (VPN milestone 1): Settings > VPN keeps WireGuard tunnels, each
  added from the settings file its server or provider hands out and turned
  on with a switch. Our own code asks the kernel directly (no wg-quick, so
  nothing a settings file says is ever run: one that asks for a command is
  refused). vdm keeps the keys, root's alone; anyone at the machine may turn
  a tunnel on, an administrator adds or removes one at the prompt. A tunnel
  for some networks or for everything; the far network's name servers asked
  first while it is up (where /etc/resolv.conf is a plain file, as with
  dhcpcd). Not yet: systemd-resolved, a tunnel on by itself away from home,
  a sign on the dock. By hand: a laptop to a home network's server, from
  inside that network and from a phone's hotspot outside it, names found
  through the tunnel.
- Fixes: AlbumWall picks up where it was after any session end; a file
  opened from elsewhere goes to the running Navigate as a tab; the lock
  screen goes dark again 30 seconds after waking there; white under a web
  page while it first draws; AlbumWall's session file is its owner's only,
  as its list of libraries is.

**v0.5.0 released 2026-12-02**, after a day's soak as the lab build
0.4.2pre72. Closed since v0.4.1, all in 0.5.0:

- **Navigate and the web** (web milestones 1 and 2): WPE WebKit in a
  service process of our own, web views inside any toolkit window, and
  Navigate, the browser: tabs, bookmarks and history, trails, the start
  page, Protection (filter lists, scriptlets, the Privacy Report), video
  and sound, cookies and permissions per site, a site's own certificate.
- **AlbumWall milestone 2**: a Navidrome server as a library, lyrics, Now
  Playing for the whole desktop (every MPRIS player) and the media keys.
- **System Monitor** (was Hardware; system tools milestone 1): tabs
  for the machine's parts with the cores in the chip's real shape, a
  process list under each resource's graphs (htop's columns, sort, tree,
  search; the kind of core each process ran on, P or E; GPU use per
  process where the kernel keeps it), a details pane, ending and
  reprioritizing processes (another user's through the elevation prompt).
  The readings only root may read behind Advanced remain planned.
- **Disks** (disks milestone 1, step 1): the disk utility's seeing part,
  with ZFS pools.
- **Brightness** (brightness milestone 1): panels through vdm, external
  screens over DDC/CI, the brightness keys and a Display tile.
- **Security passes** on the web service and on the rest of Vergence:
  Wi-Fi through vdm-wifi, Remote connections asked about at the desk,
  agent grants tied to a key, downloads marked with where they came from.
- Variable refresh for full-screen apps; drawing on change, not on a
  timer; a second GPU asleep until a screen is on it; optional wallpaper
  collections.

Closed since v0.3.0, all in 0.4.0:

- **AlbumWall milestone 1** (albumwall milestone 1):
  AlbumWall for Vergence, rebuilt in Rust on the toolkit and Hymie, looking
  and working as the Avalonia AlbumWall: a folder library, the wall, albums
  unfolding in place, gapless playback at each file's own rate with
  ReplayGain, the play bar and VU meters, colors from the covers, search,
  the keyboard, its Settings, the app menu.
- **Edit syntax milestone 1** (edit syntax milestone 1):
  syntax colors by file type and each language's words in completion,
  languages added by definition files.
- **Frost milestone 1** (frost milestone 1): frosted
  glass behind a see-through terminal, its bar the window's glass, its text
  running up under the bar blurred.
- Bus v42: a window told when it cannot be seen, so it can stop drawing
  (Mind the battery, CONTRIBUTING.md).

**v0.3.0 released 2026-11-23**, closing two milestones the same day after
hands-on passes:

- **Archive milestone 1** (archive milestone 1): FileView extracts
  archives (a double click, Extract Here, Extract To…) and Compress makes a
  .zip, through libarchive in a confined helper (vergence-unpack); reviewed
  independently twice (two link escapes found and closed). Later: an
  archive browsed as a folder, Space previewing its list, passwords.
- **Terminal on the agent interface** (terminal agent milestone 1),
  with the fixes from its pass (the Dockworker's text kept in its slot, the
  agent tile gone after a stop, a closed tab's grant ended). **The agent
  layer is frozen**: no new agent features unless
  day-to-day use asks; maintained and reviewed; the meaning tree keeps
  growing for accessibility and testing; revisit after about a month of real
  use. Typing stays: its use is a person who cannot type,
  helped by voice; the safeguards that assume hands are the known work for a
  voice milestone (the milestone doc, "Why typing stays").

Earlier: sound for other programs on Void (sound milestone 1, in
v0.2.1: the session starts PipeWire; our D-Bus edge's name signals in
dbus-daemon's order); packaging and defaults milestones 1.
Every tag gets a GitHub Release.

## Next

The order agreed after 0.6.0:

1. **Navigate basics**: history under the Back button, Bookmarks and
   History refinements.
2. **Vergence Remote**, the rest of it (remote milestone 1, redrafted;
   Connect, connect milestone 1): an app to use a Vergence machine from
   another as if at it (a KVM for use, not hardware), over SSH (WireGuard
   as the path), our own protocol only: display lists and compressed
   pixels, input, clipboard, files by SFTP, the login screen, the
   Dockworker's "viewing" tile, no prompt for the same user. The Vergence
   viewer first, then the Mac through the toolkit's portable build. Sound
   and video later, with the recording milestone's encoder.
3. **The Vergence system** (live ISO milestone 1, answered): try Vergence
   live from a USB stick, our own installer (LUKS2 root), which also
   decides what a base install holds.
4. **Passwords** (passwords milestone 1): the desktop's own password store.

After those: the rest of **Disks** milestone 1 (health behind Advanced,
erasing a stick, writing an image to one, then burning one to a disc);
what AlbumWall's milestone 2 left (compact mode, the other meters, the
equalizer); Mail on the web component.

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
| Apps | Edit, FileView (tabs, sidebar, drives, disk images, the Space preview), Navigate (the web browser), AlbumWall, Marginal, Media Player, Reader (PDF on our own engine), Close-Up, Terminal, Calculator, System Monitor, Disks, Remote Viewer, Force Quit, Screenshot | editor-, files-milestone-1..3, reader-, pdf-, tools-, screenshots-milestone-1 |
| Drives | One drive list kept by the server, eject that lets a stick go | drives-milestone-1 |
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
