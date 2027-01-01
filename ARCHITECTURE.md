# Vergence architecture

Vergence is a desktop written in Rust. It has its own display server, its own
native protocol between that server and applications, its own toolkit, and a
set of applications built on that toolkit. It is developed and tested on
Linux: Void Linux on x86-64, and Raspberry Pi OS (Debian-based, systemd) on
64-bit ARM from source; other Debian-family systems untested; the code keeps its FreeBSD paths, untested since
December 2026. Other Wayland applications, and X11 applications through
Xwayland, run beside the native ones.

The design, and the reasons for it, are in
[docs/Vergence-Whitepaper.md](docs/Vergence-Whitepaper.md). Its three
contracts come up throughout this file:

1. **Geometry in visual size.** Sizes on the wire are in reference units
   (points at 96 to the inch). The server calculates each screen's scale from
   its EDID, and every native window is drawn at the exact scale of the
   screen it is on.
2. **Placement owned by the server.** Applications may ask for a place; the
   server decides and remembers it per monitor setup.
3. **Meaning, not just pixels.** Every native window publishes a tree of
   roles, names and values. Accessibility tools, the magnifier and software
   agents read it.

How to read this file: look at the diagram, then read the tour in order. Each
section names the files to open. The crate table at the end says what every
crate is for. Paths are relative to the repository root.

## The picture

```text
                 applications: one process each, run as the user
 .---------------------------. .-------------------. .--------------------.
 | toolkit apps              | | other Wayland     | | vctl (test         |
 | (vergence-ui, -widgets):  | | apps              | |   sessions only)   |
 | Terminal, Settings, Edit, | |                   | | vagent, vergence-  |
 | FileView, Reader, ...     | | X11 apps through  | |   agent-mcp        |
 |                           | | Xwayland (opt-in) | | vtile, vbus        |
 '-------------+-------------' '---------+---------' '---------+----------'
               | native protocol         | Wayland,            | control
               | (VERGENCE_BUS: bus,     | X11                 | socket,
               |  windows, agents)       |                     | bus
 .-------------v-------------------------v---------------------v----------.
 | vergence-server: one authority over the screens and the input          |
 |                                                                        |
 |  the bus: bus.rs, native.rs,      | the edges: handlers/ (Smithay's    |
 |   agents.rs, meaning.rs           |  Wayland front end), Xwayland,     |
 |  control.rs (vctl)                |  dbus.rs (D-Bus), portal.rs        |
 |  ---------------------------------+----------------------------------  |
 |  window space: win.rs place.rs memory.rs snap.rs style.rs focus.rs     |
 |  input: input.rs keys.rs dispatch.rs  -->  vergence-seat (decisions)   |
 |  its own parts: decor.rs (bars, from vergence-bar), shelf.rs (dock),   |
 |   launcher.rs, appmenu.rs (the app button's menu), menu.rs (right-     |
 |   click menus), tiles.rs, drives.rs, notify.rs, lock.rs, greeter.rs    |
 |  drawing: scenes.rs (app scenes, vergence-render), backdrop.rs (frost) |
 |   composited on the GPU (Smithay's GLES renderer, our shaders)         |
 |  output: drm.rs (DRM/KMS, GBM, EGL, libinput, libseat); winit.rs when  |
 |   nested in another desktop; headless screens for tests                |
 '--------+---------------------------------------+-----------------------'
          | unlock, session,                      | started by the server
          | greeter sockets                       | and by apps
 .--------v----------.  .-------------------------v-----------------------.
 | vdm (root)        |  | confined helpers (libexec/vergence)             |
 | the only PAM      |  |  vergence-decode  vergence-pdf  vergence-hymie  |
 | caller; starts    |  |  vergence-hymie-aac  (seccomp; Capsicum on BSD) |
 | sessions and the  |  |                                                 |
 | login screen      |  |                                                 |
 '-------------------'  '-------------------------------------------------'
                 kernel: DRM/KMS, evdev, the GPU (EGL, GLES)
```

One server process owns every screen and every input device. Applications
reach it three ways: toolkit apps on the native protocol, everything else on
Wayland (or X11 through Xwayland). The session bus is the server itself, on
the same socket as native windows. `vdm` is a separate root daemon. The
helpers are short-lived processes that parse untrusted files and can do
nothing else.

The diagram names the files a newcomer meets first, not all of them: the
server's full list of modules is the `mod` lines at the top of
[crates/vergence-server/src/main.rs](crates/vergence-server/src/main.rs).

## The tour

### How an app gets a window

A toolkit app opens its window through `vergence-ui`. In a Vergence session
the server exports `VERGENCE_BUS`, the path of its bus socket in
`$XDG_RUNTIME_DIR`. The toolkit connects, sends `ClientMsg::Hello` with the
protocol version and its application id, and then
`WinRequest::Create`: a role, a persistence token, a title, a size in
reference units, an optional parent and an optional place.

The server decides where the window goes: window memory for that identity
first, then the place the app asked for (if it fits wholly on a screen),
then the screen under the pointer. It answers `WinEvent::Created` and a
`WinEvent::Configure` with the size in reference units and the exact scale
of the screen. From then on the app sends pictures or scenes (next section)
and the server sends input, configures and frame callbacks.

The server draws every native window's bar, tabs included. The app describes
its tabs, buttons and commands (`WinRequest::Bar`, `Commands`, `Style`); the
server lays them out, hit-tests them and tells the app what was pressed.
This is why a window's name cannot be faked by the app.

The toolkit has no other road: outside a Vergence session, or when the
server refuses the window, an app says why and ends. Our programs never
speak Wayland.

Applications that are not ours speak Wayland to Smithay's front end, or X11
to Xwayland (off by default; `[x11] enabled = true` in desktop.toml turns it
on). Our own need neither: they find the session by `VERGENCE_BUS` alone,
and the Wayland socket (`[wayland] enabled`, on unless set false; Settings >
Windows > Applications for other desktops) is there only for other
desktops' programs. The server wraps every kind of window in one type, `Win`, so placement,
focus, bars and memory treat them alike.

Files to open:
- [crates/vergence-protocol/src/window.rs](crates/vergence-protocol/src/window.rs):
  `WinRequest` and `WinEvent`, opcodes 100 to 199.
- [crates/vergence-server/src/native.rs](crates/vergence-server/src/native.rs):
  the server's side of native windows, placement and the clipboard.
- [crates/vergence-ui/src/native.rs](crates/vergence-ui/src/native.rs): the
  toolkit's window on the native protocol; [crates/vergence-ui/src/lib.rs](crates/vergence-ui/src/lib.rs)
  holds the `App` trait, `Window` and `Input`.
- [crates/vergence-server/src/win.rs](crates/vergence-server/src/win.rs),
  [place.rs](crates/vergence-server/src/place.rs),
  [memory.rs](crates/vergence-server/src/memory.rs),
  [style.rs](crates/vergence-server/src/style.rs): the window space.
- [crates/vergence-server/src/handlers/](crates/vergence-server/src/handlers/):
  the Wayland and X11 handlers.

### How a frame reaches the screen

1. **The app builds a scene.** A widget program (`vergence-widgets`) builds a
   tree of elements from its state, lays it out at the window's size and
   draws it into a `vergence_scene::Scene`: a display list of fills, lines,
   glyph runs, images, clips and terminal cell grids, in reference units,
   with no scale in it.
2. **The toolkit sends it.** On the native road the scene is encoded in
   vergence-scene's keyed wire form, written into a memfd and sent as
   `WinRequest::Scene`. Images inside it are kept by the server under keys,
   so a later scene can name them without sending them again.
3. **The server draws it.** `scenes.rs` validates the scene and estimates
   its cost; `scene_worker.rs` draws it on a thread of its own with
   `vergence-render` on the GPU, at the scale of the screen the window is
   on, into one of three buffers the window takes in turn, so a window being
   drawn never holds up the compositor (it keeps the last picture until the
   new one is done). Only what changed is drawn: `vergence_scene::changed`
   compares the scene with the last one (a terminal grid cell by cell), the
   buffer is drawn again only where it is owed anything, and the picture
   carries what changed so the compositor redraws only that. A window that
   straddles two screens of different scales is drawn again for the other
   screen, so both halves are sharp. Where there is no GPU, the CPU
   reference renderer draws it.
4. **The server composites.** `decor.rs` builds each screen's list of
   elements front to back: windows, their bars and borders, the dock, menus
   and notifications. The bar is laid out and drawn from `vergence-bar`, the
   same code the toolkit uses under other desktops. The frost behind the dock
   and frosted windows is `backdrop.rs`, using vergence-render's blur shader.
   Final compositing uses Smithay's GLES renderer with our own shaders for
   rounded corners and frost.
5. **The screen shows it.** `drm.rs` drives DRM/KMS: one buffer per screen at
   its native resolution, page flips at that screen's pace. A screen on a
   second GPU is drawn by the primary GPU and copied across. After a screen
   is drawn the server sends `WinEvent::Frame` to the windows on it. A screen
   is drawn only when something may have changed (`wake.rs`): every event
   source marks the server changed, a screen with nothing new goes idle,
   and anything drawn from the clock in steps says when it next changes.
   A screen that can (FreeSync, Adaptive-Sync) changes its refresh to meet
   the frames, for full-screen apps by default. The pointer is shown on the
   display's cursor plane where it fits, so moving it draws nothing.
   `VERGENCE_FRAME_TIMES` (or a `vergence-frame-times` file in a running
   session's runtime folder) logs where each screen's and each scene's time
   goes, for measuring. What the person waits for is measured always
   (`latency.rs`): each input a native window is given, timed to the VBlank
   of the frame that showed its answer (the toolkit says which inputs a
   picture answers, `WinRequest::Answers`; other windows are guessed), and
   frames a moving window missed; `vctl latency` reports them.

Scenes are untrusted input. A scene over the cost budget, or too slow to
draw, switches that window off scenes: the server sends `WinEvent::ScenesOff`
and the toolkit sends its own pixels from then on. Pixels (shared memory or
a GPU buffer) are the other way a window can be shown; `VERGENCE_UI_PIXELS=1`
keeps an app on them. Wayland and X11 apps always send pixels.

The server's own panels (the dock, bars, menus, the lock) are scenes too,
drawn by vergence-render and kept until something in them changes.

Files to open:
- [crates/vergence-scene/src/lib.rs](crates/vergence-scene/src/lib.rs) and
  [wire.rs](crates/vergence-scene/src/wire.rs): the display list and its
  validation.
- [crates/vergence-render/src/lib.rs](crates/vergence-render/src/lib.rs): the
  CPU renderer (`cpu.rs`) and the GPU renderer (`gpu.rs`, `gl.rs`), which
  must agree.
- [crates/vergence-server/src/scenes.rs](crates/vergence-server/src/scenes.rs),
  [decor.rs](crates/vergence-server/src/decor.rs),
  [backdrop.rs](crates/vergence-server/src/backdrop.rs),
  [drm.rs](crates/vergence-server/src/drm.rs),
  [gpus.rs](crates/vergence-server/src/gpus.rs).
- [crates/vergence-text/src/lib.rs](crates/vergence-text/src/lib.rs): fonts,
  fallback and the glyph cache, shared by the server and the toolkit;
  [unicode.rs](crates/vergence-text/src/unicode.rs): character widths and
  grapheme clusters, from tables generated by tools/make-unicode-tables.py.

### Where input goes

Devices come in through libinput and libseat (seatd on Void; logind where
systemd runs, as on Debian). From there:

1. `input.rs` takes each event. Keys go through the server's own xkb state
   (`keys.rs`); touch is mapped to its panel's screen (`touch.rs`); the
   pointer is kept on the screens.
2. The server tells `vergence-seat` what is under the point: an open menu or
   the launcher first, then a notification card, then the dock and the
   windows front to back, else the bare desktop. The seat knows no Smithay
   types; windows are numbers to it.
3. The seat decides who gets the event: pointer focus and the implicit grab,
   moving and resizing, menus, the lock. For keys it filters the server's own
   first (Ctrl+Alt+Backspace, console switching, volume keys, Super alone,
   Alt+Tab, Super with an arrow), then the focused window has the rest.
4. `dispatch.rs` carries out the decision after the seat returns, never
   inside one of Smithay's callbacks. A native window hears the event as a
   `WinEvent` (`PointerMotion`, `PointerButton`, `Key`, `Touch`...) in its own
   reference units. A Wayland or X11 surface hears it through Smithay. The
   server's own parts (bars, the dock, menus, tiles, the launcher) act on it
   in the server.

Keyboard focus moves only on the user's action. `opened.rs` decides whether a
new window takes the keyboard; when a window closes, the keyboard goes back
to its parent or the window in front. While the screen is locked, every key
and press is the lock's.

Files to open:
- [crates/vergence-seat/src/lib.rs](crates/vergence-seat/src/lib.rs): the
  rules, each with tests.
- [crates/vergence-server/src/input.rs](crates/vergence-server/src/input.rs),
  [keys.rs](crates/vergence-server/src/keys.rs),
  [dispatch.rs](crates/vergence-server/src/dispatch.rs),
  [focus.rs](crates/vergence-server/src/focus.rs),
  [opened.rs](crates/vergence-server/src/opened.rs).

### The bus, the control socket and agents

**The session bus.** The server is the bus. It listens on
`$XDG_RUNTIME_DIR/vergence-bus-<wayland socket>` (mode 0600, the peer's uid
checked) and exports the path as `VERGENCE_BUS`. Frames are
`[u32 length][u16 opcode][payload]`, little-endian, at most 64 KiB; file
descriptors travel beside them. Clients subscribe to topics (`Outputs`,
`Settings`, `Inputs`, `Drives`) and get the current state, then changes. They
make requests: notifications, opening files with the right application,
live tiles on the dock, Force Quit's list, ejecting a drive, and more.

The server and the apps speak a **window of protocol versions**
(`vergence_protocol::bus::FLOOR` to `VERSION`, since version 59): each
client's Hello and the server's Welcome agree on one, the server sends a
client nothing newer, and the protocol grows only by addition, so an app
built for an older version keeps working with a newer server.

**The D-Bus edge.** Programs that expect a D-Bus session bus get one from the
server, written by the project (`vergence-dbus` for the wire format,
`dbus.rs` for the bus). Well-known interfaces are translated into core
services (notifications, the desktop portal's file chooser and settings). A
name nobody owns gets "service unknown"; nothing is started on demand.

**The control socket.** `vctl` (in [tools/vctl](tools/vctl)) drives a running
server: screenshots, window lists, moving, typing, fake screens (the full list
of commands is the match in [crates/vergence-server/src/control.rs](crates/vergence-server/src/control.rs)). It goes
around the security model, so it exists only when the server starts with
`VERGENCE_CONTROL=1`. A session started from a checkout has it; an installed
session does not.

**Agents (Contract 3).** Each native window sends its meaning tree
(`WinRequest::Meaning`) as the toolkit lays it out. `meaning.rs` keeps every
tree with its place on the screens and finds widgets by path
(`"Calculator > button:7"`). The agent interface (opcodes 200 to 299 in
`agent.rs`) lets an agent list windows, read trees and act on a widget by
name: the server sends the window `WinEvent::Act` and the toolkit performs
the action on that widget. No input is faked. The first time an agent asks
about an app, the server asks the person in a dialog it draws itself, and
grants are per agent (name and program) and per app. A secret field is a
role and a name, never a value. `vergence-agent-mcp` adapts this to the
Model Context Protocol on stdio, for any MCP agent.

Files to open:
- [crates/vergence-protocol/src/bus.rs](crates/vergence-protocol/src/bus.rs),
  [wire.rs](crates/vergence-protocol/src/wire.rs),
  [agent.rs](crates/vergence-protocol/src/agent.rs),
  [tile.rs](crates/vergence-protocol/src/tile.rs),
  [commands.rs](crates/vergence-protocol/src/commands.rs).
- [crates/vergence-server/src/bus.rs](crates/vergence-server/src/bus.rs),
  [dbus.rs](crates/vergence-server/src/dbus.rs),
  [control.rs](crates/vergence-server/src/control.rs),
  [meaning.rs](crates/vergence-server/src/meaning.rs),
  [agents.rs](crates/vergence-server/src/agents.rs).
- The small clients in
  [crates/vergence-protocol/src/bin/](crates/vergence-protocol/src/bin/):
  `vbus`, `vtile`, `vweb`, `vagent`, `vergence-agent-mcp`, `vergence-screenshot`.

### Untrusted files: decoding apart

Pictures, PDFs and sound files come from anywhere, so no app and not the
server parses them in their own process. Each kind has a helper program in
`libexec/vergence/`:

| Helper | Crate | Reads |
|---|---|---|
| `vergence-decode` | vergence-decode | PNG, JPEG, GIF, WebP, SVG, BMP |
| `vergence-pdf` | vergence-pdf (drawing with vergence-raster) | PDF documents |
| `vergence-hymie` | vergence-hymie | WAV, FLAC, MP3, ALAC, MP4, tags, cover art |
| `vergence-hymie-aac` | vergence-hymie-aac | AAC (GPL-2.0-or-later, kept apart) |

The caller opens the file and hands it to the helper as standard input, so
the helper needs no file system. Before it parses anything the helper calls
`vergence_decode::confine`: on Linux it sets no-new-privileges and enters a
seccomp filter (its system calls listed for x86-64 and arm64); the FreeBSD
code enters Capsicum capability mode. Either way it closes every other
descriptor and lowers its limits on CPU time, memory and open files. A crash or a hang in the helper is an error for the caller, not a
crash.

The FreeBSD code has two small setuid helpers, `media-eject` (vergence-media)
and `sound-default` (vergence-sound), each doing one fixed thing; Linux has
neither (udisks2 and the sound server do those jobs).

Files to open:
[crates/vergence-decode/src/lib.rs](crates/vergence-decode/src/lib.rs)
(`confine`, `decode_file`),
[crates/vergence-pdf/src/helper.rs](crates/vergence-pdf/src/helper.rs),
[crates/vergence-hymie/src/helper.rs](crates/vergence-hymie/src/helper.rs).

### Web pages: a service and regions

No program links WebKit. A program that shows a page asks the server for a
region of its window (`WinRequest::Embed`, bus v49) and is given a one-time
token; it hands the token to `vergence-web`, the session's web service, over
the web protocol (vergence-protocol `web.rs`: its own owner-only socket in
the runtime directory, a window of versions from the start, engine-neutral).
The first program that asks starts the service; it goes a while after the
last view closes. For each view the service makes a WebKitWebView on our own
WPE platform and joins the region on its own server connection
(`EmbedJoin`): its frames are attached there (GPU buffers as they are), the
server composites them inside the program's window, under the window's glass
band if it has one, and sends the input over the region straight to the
service. The page's pixels never pass through the program. The service tells
the program the title, address, progress, history and the link under the
pointer.

The service also keeps what a person chose about sites, so every program
that shows pages agrees: Protection's filters (`protection.rs`,
`filters.rs`), what is kept of each site's cookies and data, and the
permissions a site was answered (`sitedata.rs`). WebKit names a site's data
by its registrable domain, so a site's data is found and removed without a
public suffix list of our own; data set to be forgotten when its tabs close
goes a little after the site's last view does, and what is kept only for the
session goes at the first start of the service in a new one
(`VERGENCE_SESSION`). A remembered permission is answered by the service
without asking the program.

Files to open:
[crates/vergence-protocol/src/web.rs](crates/vergence-protocol/src/web.rs),
[crates/vergence-web/src/bin/vergence-web.rs](crates/vergence-web/src/bin/vergence-web.rs),
[crates/vergence-web/src/platform.rs](crates/vergence-web/src/platform.rs),
the server's region code in
[crates/vergence-server/src/native.rs](crates/vergence-server/src/native.rs)
(`EmbedJoin`) and [decor.rs](crates/vergence-server/src/decor.rs)
(`embed_elements`). `vweb` (vergence-protocol src/bin) is the program side
from a shell; in a toolkit program a `WebView` handle and the `web_view`
element do it (vergence-widgets web.rs; the example `vwebview`).

### Login, lock and the session

`vdm` ([crates/vergence-dm/src/bin/vdm.rs](crates/vergence-dm/src/bin/vdm.rs))
is a root daemon started by the init system, and **the only program that
talks to PAM**. It learns who is asking from the kernel (the socket peer),
never from the request, and runs each check in a child process with a time
limit.

- **The login screen** is the same server run as `vergence-server --greeter`
  under an account that owns nothing. In greeter mode it starts no program
  and opens no bus, D-Bus edge or Xwayland. It draws the login dialog itself
  (`greeter.rs`) and passes the PAM conversation to vdm.
- **A session** runs on a virtual terminal of its own, through the user's
  login shell, as [tools/vergence-session](tools/vergence-session), which
  runs `vergence-server --drm` and starts it again after `vctl restart`. A
  session can also be started by hand from a text console with `vergence`.
- **The lock** is the server, not a separate program (`lock.rs`). It draws
  only the wallpaper and the lock while locked, keeps the typed password in
  locked, wiped memory (vergence-dm's `secret`), and asks vdm to check it.
  vdm locks every session before the machine sleeps.
- **Saved passwords** open with the login and close with the lock. vdm runs
  one service per person logged in at the machine, as that person
  (`vergence-keys`, in libexec), and after PAM's yes hands it what was typed
  and the machine's half of the key, down a private channel (vergence-dm's
  `keys.rs`). The server tells it whether the desk is locked
  (`passwords.rs`); `rules.rs` in vergence-keys says when the store may be
  used. The window (vergence-passwords) gets a list of names, and each
  password only after a yes of its own at the elevation prompt; the recovery key
  is shown and typed in that prompt alone, never told to a program. A copy of
  the file is kept at each change, and going back to one, or taking over a
  file from another machine, writes over nothing. Two rules: a login or a lock never waits for it or fails because of
  it, and whatever is not expected closes the store. When it is closed,
  `keys.open` asks for the password at the elevation prompt. A session with no
  monitors has none yet.
- **What saved passwords do not protect against.** A program that runs as the
  person can draw a window that looks like Passwords, or put a file of its own
  where the window's is, and ask: the prompt then names what is wanted, one
  secret or an export of all of them, and only a yes gives that out. The names,
  addresses and user names it is told without one, and it can add entries,
  replace a password, remove an entry or delete the file: against that there
  is the backup kept elsewhere. It can also ask so often that this person's own
  prompts are held up, no one else's. Root can read everything.
  A password that is shown is seen by a viewer of the same screen over Remote;
  the recovery key is not. The names of entries, which are no secrets here, may
  stay in the memory of every program they went through. What drew a shown
  password is wiped after it, but pieces of it may stay for a while in memory
  that was given back, the graphics card's too. The service is kept out
  of swap (all of it, or where the system does not let it, the keys alone), but
  the window and the clipboard are not, so swap should be encrypted.
- **Elevation:** vdm can carry out a short list of named actions for a
  program after the person approves them in a prompt the server draws
  (`elevate.rs` in both crates).
- **Erasing a removable drive** is one of those actions (`disks.rs`). vdm
  looks at the drive itself, before the prompt and after it. Two processes do
  the work (`disks/run.rs`): one, as root, opens the drive for itself alone
  and checks it is the one chosen; the other is given only that open drive,
  gives up its rights and every way to open anything, and writes and reads
  back (`disks/write.rs`).

When the server starts as a session it brings back the applications that
were running (`session.rs`), and they put their windows and documents back.

### Where settings and state live

All of it is the user's alone: the server makes these folders 0700 at start.

- `~/.config/vergence/desktop.toml`: the desktop's settings, one table per
  area (`[appearance]`, `[shelf]`, `[windows]`, `[displays]`, `[lock]`,
  `[agents]`, `[x11]`...) and one per app (`[app."<id>"]`). The settings app
  edits it; the server rereads it within a second and pushes changes on the
  `Settings` topic. See
  [crates/vergence-server/src/settings.rs](crates/vergence-server/src/settings.rs).
- `~/.config/vergence/settings.toml`: theme, icons, cursor and fonts, also
  served to X11 apps as XSETTINGS.
- `~/.config/vergence/server-windows.toml`: window memory (Contract 2), per
  monitor setup and per resolution and scale of it. Vergence Remote's desktop
  (a session with no monitors) keeps its own, `server-windows-remote.toml`.
- `~/.config/vergence/control-socket`: if this file exists, an installed
  session turns on the control socket.
- `~/.local/state/vergence/`: the server's log (`server.log`), the running
  apps for session restore (`session.toml`; `session-remote.toml` for
  Remote's desktop), monitors and input devices seen,
  agent grants and their log (`agents.tsv`, `agents.log`), dock and app-menu
  state, and each app's own state (the editor's unsaved work, the file
  dialog's recent places, Reader's places, and so on).
- `$XDG_RUNTIME_DIR`: the sockets (Wayland, bus, D-Bus, control). The server
  refuses a runtime directory that is a link, not its own, or open to others.

## What each crate is for

There are 40 crates in [crates/](crates/). Each has a doc comment at the top
of its entry file saying what it is for and where to start.

**The server and its libraries**

| Crate | What it is | Start at |
|---|---|---|
| vergence-server | The display server: screens, input, windows, the bus, the dock and everything it draws | `src/main.rs` |
| vergence-seat | Who gets each pointer, keyboard and touch event, as plain decisions | `src/lib.rs` |
| vergence-shell | The shell's logic with no drawing: dock geometry, applications from desktop entries, icons, snapping, named actions, the app menu's lines (`appmenu.rs`, opened by the server's `appmenu.rs`); `vergence-open` | `src/lib.rs` |
| vergence-dbus | Our own D-Bus wire protocol, for the session bus's edge and a small system-bus client | `src/lib.rs` |
| vergence-edid | EDID parser: identity, physical size, native mode, primaries | `src/lib.rs` |
| vergence-calibrate | Calibrating a screen with that meter: which screen it is on, the monitor's own brightness and white set, the screen measured into an ICC profile and a report, what it shows corrected, and in seconds whether it still holds (`src/drift.rs`); Settings runs it (`--told`) from a screen's page (its `color.rs`), the server when a meter is plugged in (its `meter.rs`) | `src/lib.rs` |
| vergence-color | A screen's ICC profile read, what a calibration came to in a few numbers (`src/facts.rs`) and whether it has drifted (`src/drift.rs`), and what the graphics chip is to do to every color so that sRGB comes out true; the server gives it to the chip (its `color.rs`) | `src/lib.rs` |
| vergence-meter | The colorimeter for calibrating screens (i1Display Pro family): found, asked, its readings made colors, suited to the kind of light a screen has (`src/lights.rs`) | `src/lib.rs` |
| vergence-profile | Monitor-setup keys and scales calculated from EDIDs | `src/lib.rs` |
| vergence-xsettings | The XSETTINGS wire format, for X11 apps | `src/lib.rs` |

**The protocol**

| Crate | What it is | Start at |
|---|---|---|
| vergence-protocol | The native protocol: bus, windows, agents, tiles, commands, wire format; no dependencies. Also `vbus`, `vtile`, `vagent`, `vergence-agent-mcp`, `vergence-screenshot` | `src/lib.rs`, `src/bus.rs` |

**The toolkit** (also drawn with by the server)

| Crate | What it is | Start at |
|---|---|---|
| vergence-scene | The display list: a window as validated data in reference units | `src/lib.rs` |
| vergence-render | A scene into pixels: CPU reference renderer and GPU renderer; frost and corner shaders | `src/lib.rs` |
| vergence-text | Fonts, fallback per character, glyph positions, glyph cache | `src/lib.rs` |
| vergence-ui | A window, its input and its frames, on the native protocol | `src/lib.rs`, `src/native.rs` |
| vergence-widgets | Widgets, layout and meaning; text areas, the Open/Save dialog, file views, app settings windows, web views (`web_view`) | `src/lib.rs`, `src/ui.rs` |
| vergence-web | The web service (`vergence-web`, libexec): WPE WebKit, loaded at run time, behind a WPE platform of our own; web views filling programs' regions; what Protection blocked, trails (history by task) and watched pages, kept on this computer | `src/bin/vergence-web.rs`, `src/platform.rs`, `src/report.rs`, `src/trails.rs`, `src/watches.rs` |
| vergence-filter | Filter lists (uBlock Origin, EasyList, hosts files) read into an engine-neutral model, what cannot be carried counted; compiled into WebKit's content blockers, which vergence-web keeps in WebKit's store (`src/filters.rs`) | `src/parse.rs`, `src/compile.rs` |
| vergence-bar | The window bar: buttons, title or tabs; laid out, hit-tested and drawn for server and toolkit alike | `src/lib.rs` |
| vergence-look | The shared look: radii, sizes, colors, light and dark | `src/lib.rs` |

**Applications**

| Crate | What it is | Start at |
|---|---|---|
| vergence-term | Terminal: tabs in the bar, split panes; its meaning tree for agents (meaning.rs) | `src/main.rs` |
| vergence-term-keeper | Holds Terminal's shells outside it, so a restart of the display server doesn't end them: hands Terminal each pty's master, keeps recent output for a terminal that attaches after a restart, ends with the session (`vergence-session`'s pid), or with Terminal's "Keep shells running after logging out" outlives it on a socket of the user's in /tmp (root's shells hung up at logout); serves only the installed Terminal; the pty code | `src/main.rs`, `src/lib.rs` |
| vergence-settings | The settings app | `src/main.rs` |
| vergence-edit | Edit, the text editor | `src/main.rs` |
| vergence-files | FileView, the file manager; also the desktop's icons and Space preview | `src/main.rs` |
| vergence-closeup | Close-Up, the picture and text viewer | `src/main.rs` |
| vergence-reader | Reader, for PDF documents | `src/main.rs` |
| vergence-browser | Navigate, the web browser: tabs of web views shown by vergence-web, Protection's shield and settings, the start page (What changed, Trails, the Privacy Report) drawn with the toolkit | `src/main.rs`, `src/start.rs`, `src/settings.rs` |
| vergence-calc | Calculator with exact decimal arithmetic | `src/main.rs`, `src/lib.rs` |
| vergence-quit | Force Quit | `src/main.rs` |
| vergence-transfers | Transfers: every copy and download of the session in one window, with Pause and Cancel; the list and each drive's turns are the server's (its `transfers.rs`), the work each program's own (FileView's `report.rs`, the web service's `landing.rs`) | `src/main.rs` |
| vergence-passwords | Passwords: the window to the saved passwords. A private window that asks vergence-keys for one secret at a time, each with a yes at the server's prompt, and lets go of it after half a minute; it makes backups, brings in the file another program wrote, and hands the service a file to write all of them to | `src/lib.rs`, `src/model.rs`, `src/view.rs`, `src/import.rs`, `src/export.rs` |
| vergence-hw | System Monitor: the machine and what runs on it (graphs, processes) | `src/main.rs` |

**Helpers and file formats**

| Crate | What it is | Start at |
|---|---|---|
| vergence-decode | Pictures decoded in a confined helper; `confine` for all helpers | `src/lib.rs` |
| vergence-pdf | Our own PDF reader and its confined helper | `src/lib.rs` |
| vergence-raster | Our own vector rasterizer, for PDF pages | `src/lib.rs` |
| vergence-hymie | Audio decoders, tags, peaks, and their confined helper | `src/lib.rs` |
| vergence-hymie-aac | AAC decoder and its own helper (GPL-2.0-or-later) | `src/lib.rs` |
| vergence-deadwax | Deadwax's engine: disc ids, AccurateRip, ReplayGain, release tags, filing, a FLAC encoder for CD audio, a Linux read of the disc's table of contents and of a track, C2 flags remembered on the open drive, and only a refusal settles a drive that has none, a best copy of several reads, a measurement of the drive's sample offset on every core, and filing a rip from audio the caller read. The library draws nothing; the window is the program, which also asks MusicBrainz, the Cover Art Archive and, through Marginal's client, LRCLIB | `src/lib.rs`, `src/app/main.rs` |
| vergence-thumbs | Thumbnails by the freedesktop spec | `src/lib.rs` |
| vergence-types | File types by name and first bytes; which app opens each | `src/lib.rs` |
| vergence-diskfmt | GPT, MBR, FAT32 and exFAT writers: they write and seek, and never open a device or take a path | `src/lib.rs` |
| vergence-install | The installer's engine, root's and only in a live session: a plan, the passwords and the recovery key in, a disk that starts out. It copies the live image's own system. vdm starts it, after asking for all of these but the plan in its own prompt (vergence-dm `src/install.rs`). `tools/live-image/install-test.py` installs onto virtual disks and starts them | `src/lib.rs`, `src/steps.rs` |
| vergence-installer | The installer's window, in a live session: which disk, who, how it is protected, and how far it is. No rights and no password of its own; what it asks for is vdm's action `system.install` | `src/main.rs`, `src/asking.rs` |
| vergence-keys | The store of saved passwords: its file format, the sealing (libsodium, called from here only), the recovery key, saves that leave a whole store at every moment, and the service that holds the open store. Its window is vergence-passwords | `src/lib.rs`, `src/store.rs`, `src/rules.rs`, `src/bin/vergence-keys/main.rs` |
| vergence-spell | Spelling checker over the shipped word list | `src/lib.rs` |
| vergence-regex | Patterns (regular expressions) for finding text: our own Pike machine, in time proportional to the text; no back-references or lookaround | `src/lib.rs` |
| vergence-markdown | Markdown read into a document tree (CommonMark and GitHub's tables, task lists, strikethrough, autolinks), each block with its source lines; draws nothing | `src/lib.rs` |
| vergence-mime | A mail message read: its fields, addresses, date and tree of parts, their contents decoded; any bytes are a message, within fixed limits. Programs ask its confined helper (`vergence-mime`), whose answers are checked like the messages | `src/lib.rs`, `src/helper.rs` |
| vergence-options | A command's options from its man page or a guarded `--help`, kept per program | `src/lib.rs` |
| vergence-actions | What can be done to a thing (a process, a file or folder, an address): one menu per kind, the same in System Monitor and on Terminal's right click; signals and priority carried out, through the elevation prompt when not the person's own | `src/lib.rs` |

**System interfaces**

| Crate | What it is | Start at |
|---|---|---|
| vergence-dm | VDM: the root daemon `vdm`, PAM, the unlock protocol, the password buffer, the saved passwords' service started and ended | `src/lib.rs`, `src/bin/vdm.rs`, `src/keys.rs` |
| vergence-sqlite | The system's SQLite through a small interface of our own (no bindings crate): a database opened private, logged ahead and flushed at each commit; statements with bound values; transactions taken back unless they finish | `src/lib.rs` |
| vergence-mailstore | One mail account kept on this computer: message files written once and never changed, and a database (vergence-sqlite) of where each belongs and what a list shows of it (read by vergence-mime's confined helper). A message is on the disk before it is recorded; the files and the database can be checked against each other, and the mail given back from the files alone | `src/lib.rs` |
| vergence-media | Removable drives and disk images: udisks2 on Linux, autofs on FreeBSD; the drive list (`drives::scan`), which the server's `drives.rs` watches and sends on the `Drives` topic | `src/lib.rs` |
| vergence-sound | Sound outputs, volume, playback: OSS, ALSA, the PulseAudio protocol | `src/lib.rs` |
| vergence-net | Network interfaces and a wpa_supplicant client | `src/lib.rs` |
| vergence-power | Batteries, mains power, GPU power state | `src/lib.rs` |
| vergence-sysinfo | Processors, memory, disks, temperatures | `src/lib.rs` |

**Testing**

| Crate | What it is | Start at |
|---|---|---|
| vergence-harness | Test tool: EDID sweeps, fake monitors, picture checks for the display suite | `src/main.rs` |
| vergence-fuzz | Test-only (a dev-dependency, never a program's): the fuzz tests' shared generator and the mutators that damage a valid sample; `FUZZ_ITERS` for the long run | `src/lib.rs` |
| vergence-faults | Test-only (never installed): a library loaded into a program under test with LD_PRELOAD that makes chosen file calls fail or wait by path: a read error mid-file, a drive pulled, a hung mount, a slow disk, a full disk; with tools/fault-place.sh (a real full disk and read-only folder in a user namespace) | `src/lib.rs` |

## What is not ours

The server started from Smithay's example compositor and still uses Smithay
for its Wayland front end, DRM/KMS and libinput back ends, and final
compositing. Files marked "Based on Smithay's smallvil example" at the top
carry that code. The seat (input decisions) has already been replaced; the
window space and the renderer are next. Everything borrowed, and the plan for
each part, is in [docs/borrowed-review.md](docs/borrowed-review.md); licenses
are in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Testing in brief

- `cargo test --workspace` runs the unit tests, including the server's pixel
  geometry at every clean scale
  ([crates/vergence-server/src/geometry_tests.rs](crates/vergence-server/src/geometry_tests.rs))
  and fuzz tests of the protocol, D-Bus and terminal parsers (`FUZZ_ITERS=<n>`
  for a longer run).
- The display suite, `sh tools/display-suite/run.sh [scenario...]`, runs each
  scenario in [tools/display-suite/](tools/display-suite/) in a headless
  server with screens in memory, and checks the pictures with
  `vergence-harness`. It builds into `target-check`, apart from your normal
  build.
- `sh tools/agent-check.sh` runs an MCP agent against Edit, Settings and
  FileView in a headless session.
- [tools/vergence-headless](tools/vergence-headless) starts a headless session
  by hand; `eval "$(tools/vergence-headless env)"` points `vctl` at it.

Building, running a nested session and the project's rules are in
CONTRIBUTING.md.
