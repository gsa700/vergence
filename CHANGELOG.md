# Changelog

What changed in each release of Vergence, newest first. Between releases the lab builds are numbered after the last release (0.6.1pre1, pre2, …); the section for the next release names the lab build where each change first came. Each release's notes on GitHub are its section here. Where things stand now is in [STATUS.md](STATUS.md).

## 0.7.5, January 2, 2027

Safety fixes after a review of the whole system, SSH in Settings, and faster pages with long lists.

### Safer

- **Full screen is for the program with the keyboard.** A window from another desktop's program could fill the screen from behind, and pass for the lock screen.
- **"Always allow"**, for pictures of the screen and for sharing it, is offered only for a program installed by the system that does not run others. A script, or a program in the home folder, is asked about each time, and answers kept for one no longer count.
- **The VPN prompt** says when a connection takes most of the computer's traffic, however the file puts it, and which server is asked for names.
- **Files from a USB drive, a share or an archive** are opened with more care: a pipe that poses as a file is not waited on, a small picture cannot ask for a gigabyte of memory, and an archive that does not say how large it is brings up the question first. An archive holding only a hidden folder goes into a folder named after the archive, where it can be seen.
- **Reader** ends a search at 10,000 matches and says so, and tries a password without the window standing still.
- **Deadwax** asks AccurateRip over HTTPS, and refuses a disc that claims to be longer than a CD can be.
- **A spare signing key** comes with the core. If the package repository's key ever has to be replaced, a computer that has this release is not asked about a new one.

### New

- **SSH is turned on and off in Settings**, Privacy, Remote, with the keys that are let in to your account. Vergence Remote needs it, and a new install has it off.
- **A Wi-Fi adapter plugged in while Wi-Fi is off** brings a notification that says why it is off, with a button to its settings. An adapter plugged in later works without running vergence-setup again.
- **Navigate starts with five bookmarks** for someone who has kept none.

### Fixed

- **Settings, Theme and fonts** follows the window while it is resized. With many fonts installed it trailed by almost half a second. Every app's choices gain from it.
- **Restart, Sleep and Shut Down are refused at once** while a drive is erased or an image is written to it, and say why. Before, every app closed first.
- **Navigate's tabs** given back at a login that is quicker than the network are loaded again when the network comes.
- **A Wi-Fi card that is ready late** gets its page in Settings by itself.
- **An app opened from an icon on the desktop** has the keyboard.

The live image has an installer now. It is not published yet.

## 0.7.4, December 31, 2026

The time zone and the keyboard layout are chosen in Settings, and a live image greets a person with them.

- **The time zone can be chosen**: Settings, Date & Time, Change…, by city or country. The Dock's clock, the lock screen and Vergence's own apps follow at once, where they kept the old zone until they were started again. An administrator's password is asked for, except in a live session.
- **The keyboard layout can be chosen**: Settings, Keyboard, Layout, from 47 layouts with Latin letters. The session, the login screen and the text consoles use the same one. A session kept to US before, whatever the login screen had.
- **A Welcome window** opens with the live image: the time zone, the keyboard with a field to try it in, and Wi-Fi, each on the page Settings has for it. An installed system does not open it.
- **Navigate is in the Dock** from the start, after FileView. A Dock whose apps were changed keeps its own.
- **An app in the autostart folder has the keyboard** when it opens with the session, as one started from the Dock has. It opened behind the desktop and waited for a click.
- **Over Remote, Settings says at once** that the time zone and the keyboard layout can only be changed at the computer itself, where it let one be chosen and then refused.
- **Search boxes are not spell checked**, in any app: a name or part of a word was underlined in red.
- **exFAT disks made by Disks pass an older fsck.exfat** (exfatprogs 1.2.9, Debian 13's): it called their table of capital letters damaged, by a fault of its own with one of full size. The table is written compressed now, as other systems write theirs. The disks were sound.
- **Back from a text console** (Ctrl+Alt+F2 and the like) the screen is drawn whole. In a virtual machine with QEMU's standard graphics card the console's text stayed where nothing had changed since.
- **tools/live-image/test.py** boots a live image in virtual machines and tries it: the login, the services, every app, and the screen as a monitor would show it. And build.sh works on a computer that has never used Vergence's repository. The live image sets its clock from the network.

## 0.7.3, December 30, 2026

Fixes to 0.7.2, two of them for new installs and virtual machines.

- **On a new Void install the apps have their icons** in the Dock and the launcher. They showed a letter unless another program had brought in the icon folders' list.
- **In a virtual machine without 3D** the screen is drawn whole. Parts of windows and the Dock could stay missing, and with QEMU's standard graphics card the picture stood still.
- **Remote**: the Dock's tile for someone viewing this computer shows the name alone, where the address after it was cut off. The window of a connection that was refused is titled with the saved computer's name.
- **A live image** can be built: tools/live-image/build.sh. It is not published yet.

## 0.7.2, December 30, 2026

Tested as the lab builds 0.7.2pre2 to 0.7.2pre50 (December 22 to 30, 2026), the last of them the release candidate.

Vergence Remote becomes a way to work at another computer, with its sound, clipboard and files. USB drives are copied to, erased, written and ejected without guessing. Screens can be calibrated. Deadwax rips CDs. A password store comes along as a preview.

### Vergence Remote

- **Sound, clipboard and files**: the far computer's sound, text and pictures copied on one and pasted on the other, and files and folders both ways with the ordinary Copy and Paste.
- **The desktop's size is yours to choose** for a computer with no monitor: as the window, or looking like a size you pick, drawn sharp or, for a small graphics chip or a slow connection, light.
- **Faster over a distance**: several frames are on their way at once, as many as the connection carries, and nothing is drawn twice.
- **One pointer** over the picture, in the shape of the one there.
- **Whole screen**, with a bar that comes when the pointer rests at the top.
- **Opening a computer**: from an icon on the desktop, from the Dock icon's menu, or from the list. Each has one window, which opens as it was left.
- **A session made for Remote** has a desktop with its icons, remembers its applications and windows across a log out, and closes its window when you log out. A session older than what is installed says so and offers Log Out. Restart and Shut Down are not done from there, and say so at once.
- **A computer does not open the one it is being viewed from**, or itself: each screen would be in the other without end. Both computers need this version.
- **A page in Navigate** is shrunk with the window around it, where it was cut off.
- **Safer**: only a login made through the system's own SSH server is let in without asking, and a desk that was blanked stays locked however the connection ends.

### Files and USB drives

- **Transfers**: one window for copies and for Navigate's downloads, with speed, time left, Pause, Cancel and Try Again. One job at a time writes to a drive that can be pulled out. A download cannot be paused.
- **A copy to a USB drive is done when it says so**, and Eject waits for the writing and says when the drive is safe to remove.
- **Disks** erases a USB drive or a memory card, writes a disk image to one and compares it, and ejects the whole drive. It shows a ZFS pool as the tree it is, and Btrfs volumes.
- **What is thrown away on a USB drive stays on it**, in a trash of its own there; its menu has Empty Trash.
- **A drag between two disks copies**, and moves within one. Ctrl copies and Shift moves.
- **A drive that cannot be mounted** is tried a few times, then left alone.
- **FileView** has a dark title bar and, below full opacity, a frame of frosted glass; files chosen by pulling a box over them; long names cut in the middle; a tip with the whole name. Undoing a move never takes the place of a newer file.
- **The desktop works as FileView does**: renaming in place, Undo, Open With, Compress and the rest of its menu.
- **The Space preview** goes from picture to picture without a flash, at the right size on a scaled screen, and says when one cannot be shown.

### The desktop

- **The launcher** is a panel on the orb, one size whatever is installed: search, categories, favorites, and Lock and Power.
- **An application's own rows** in its Dock icon's menu, Remote's computers first.
- **Calibrate a screen** with a colorimeter of the i1Display Pro family (Settings, the screen's page, Color): the monitor's white and brightness are set, its colors measured, and the graphics chip corrects what is left. The meter has to be unlocked by ArgyllCMS, which is installed separately.
- **Glass takes about a sixth of the graphics time it did**, so scrolling stays smooth with several frosted windows open.
- **Dark title bars** are a plain gray, and what passes under them can be seen.
- **Menus and the launcher** light in your accent color.
- **Caps Lock can be a hand** (Settings, Keyboard): held, a drag moves the page in Navigate and Reader.
- **Smooth scrolling** in Navigate and Reader (Settings, Mouse), off unless chosen. One notch of the wheel goes as far in every app.
- **Every app's About** shows its icon, and settings windows are tall enough for their pages.
- **Applications come back at once** after a login, without a wait.
- **Other desktops' programs**: one frame where a program draws its own, the right size after being maximized, and X11 windows open where they ask to. A new check, `tools/compat-check.sh`, tries 21 of them.
- **Displays**: a monitor on a second graphics card shows its picture again after the screens were off.

### The apps

- **Deadwax 0.1.0**, new: rips a CD, checks each track against AccurateRip, and files it as FLAC with tags, cover, log and cue sheet.
- **Navigate 0.6.20**: pages draw at the screen's own refresh rate; the pages under Back and Forward by a right click or a hold; bookmarks and links by dragging; history by day, with Remove from History and Forget This Site; Ctrl+1 to Ctrl+9 for tabs; each window keeps its own tabs. Protection reads uBlock's lists whole again.
- **Terminal 0.11.12**: Slate, a darker default; a split tab comes back split, at its size; typing never waits for a program that is not reading.
- **Edit 0.9.2**: unsaved work is kept more surely, saving asks before it goes over a file that changed on disk, and typing does not wait for the disk.
- **Media Player 0.1.5**: a sound's waveform is its position, over its cover.
- **AlbumWall 0.7.10** and **Marginal 0.1.5**: layouts and resizing as their originals'; Marginal's Undo leaves alone, or can skip, what has changed since.
- **Reader 0.5.10**: a frosted title bar, and less painted while scrolling.
- **Close-Up 0.7.7**: a PNG copy cut short by a full disk is not taken for saved.
- **Disks 0.3.3** and **Remote Viewer 0.4.0**: as above.

### Passwords, a preview

A store for passwords, opened by the login and closed by the lock. Showing or copying one asks for your login password each time. It has a recovery key, backup and restore, and import from and export to other programs. A window with a secret in it is gray in screenshots, recordings and shared screens.

**Do not keep your only copy of a real password in it yet.** It has had a security review of our own, not an outside audit, and is still being tried by hand. It works only at the computer itself, not over Remote, and Navigate does not fill passwords in from it.

### Sturdier

- A review of the whole tree before this release: some fifty faults mended, among them a wrong clock locking an account out, a late answer from the login service opening a later lock, and one failing screen darkening the others.

### Known problems

- **Two identical monitors that report no serial number** look the same to Vergence, so a window can come back on the wrong one.
- **Remote's sound** is not compressed and needs about 1.5 Mbit/s.
- **A page in Navigate seen over Remote at another size** is a little softer than the window around it.

## 0.7.1, December 21, 2026

A point release after 0.7.0, tested as two release candidates: four of its known problems mended, sound that comes back after a restart, AlbumWall's meters, menu and Properties, and digits that line up.

### The desktop

- **Digits of one width** in the desktop's own text and every app's labels and fields, so columns of numbers line up and a counting number stands still. Long text (Reader, Edit, Markdown, lyrics) keeps its digits as they were.
- **The dock's orb goes with the dock** when it hides, where it stood at the screen's edge.
- **A tab torn off** Edit, FileView or Reader opens as large as the window it left, where it was let go.
- **A program in the background stays there**: asking for another place, a size or to be maximized, it gets it where its window stands, not in front of yours.
- **A monitor's own brightness** is put back when it takes another's place on a port, not only the first time the port is used in a session.
- **Sound after a restart**: a session started again while the last one's sound programs were still ending took them for its own, and had no sound once they had gone. It now waits for them, then starts its own.
- **xdg-open in a session** opens a file or link with the application Vergence has for it, and `BROWSER` does the same unless you have set one.

### The apps

- **AlbumWall 0.7.6**: a click on the play bar's meters goes through four kinds (VU, LED bars, a 31-band analyzer and blue output meters); a right-click menu on albums and tracks, with Edit in Marginal; and Properties for an album or a track. In an open album, the track playing keeps its line lit.
- **Close-Up 0.7.6**: a PNG turned or cropped is saved as a copy beside it, the original left as it is. A JPEG only turned is still saved in its place, since nothing is lost by it.
- **Marginal** opens on a folder it is given.

### Recording and sharing

- **A screen larger than 4096 × 2304** shared with another program gives a whole picture, not a garbled one.

### Sturdier

- Leftovers of the 0.7.0 review of unsafe code: the web service's debug output leaves out cookies and sign-in headers; Protection is off, not kept in `/tmp`, where a session has no runtime folder of its own; the media helpers keep a GStreamer registry of their own; helpers never signal a process that has already ended; and the recording helper checks the graphics buffers it is handed.

### Known problems

- **Two identical monitors that report no serial number** look the same to Vergence, so a window can come back on the wrong one.

## 0.7.0, December 21, 2026

Tested as the lab builds 0.6.1pre1 to 0.6.1pre41 and four release candidates (December 11 to 21, 2026). Where a change first came in a lab build, the build is named in brackets, for those following the test packages.

The release where the desktop gets its finish: a dock with an apps button that says so, Navigate's own look in light and dark, the same keys in every app, screen recording, Media Player and Marginal, and a long list of things that used to wait or fail quietly.

### The desktop and the dock

- **The orb.** The apps button is a round button built into the dock's head, a point larger than the dock is thick, with the mark whose two lines meet at a glowing point; the dock's panel tucks under it. [pre40, pre41]
- **Running apps that aren't pinned stand apart** on the dock, after a line that shows only while one runs. [pre40]
- **Room around the orb and before the tiles**: the first icon stands as far from the orb as icons stand from each other, the tiles' line has room on both sides, and a recording's time fits its tile. [rc4]
- **A Bluetooth tile** on the dock: the radio's switch, and the paired devices with Connect, Disconnect and their charge. [pre34]
- **Another desktop's program is marked** with an amber W (Wayland) or X (X11) on its dock icon, and its window pictures say so. [pre27]
- **A press on a dock icon is answered at once**: it shows pressed from the next frame. [pre26]
- **Title bars in a color of your own** (Settings › Appearance), the bars' text kept readable on it. [pre33]
- **Windows keep their places** across a logout, and a window a program opens from another goes back where it was. [pre10, pre11]
- **A window across two screens of different scale** shows its part on the less dense screen whole and shrunk to it, where it showed its corner at twice the size when the window wasn't drawn again for that screen (an app drawing pixels, or a busy machine). [rc2]
- **Something can keep the screens on**: Navigate and Media Player while a video plays, and other programs through D-Bus. AlbumWall keeps the computer awake while music plays, and lets the screens go off; Settings › Energy names what is holding them.
- **Gestures**: a trackpad's pinch zooms in Reader, Navigate and Close-Up, and the desktop has swipes of its own.
- **No Wayland for Vergence's own apps**: they speak only Vergence's protocol. Settings › Windows has a switch for the Wayland layer (on unless turned off), with X11 under it; with it off, no Wayland socket is opened at all. [pre20]

### Settings

- **The settings file is never written unreadable**; if it is damaged, the last good copy is read in its place and the next change mends it. The screens' settings are kept in a file of their own (`displays.toml`). [pre37]
- **Sound**: a digital output (optical, HDMI) can be given a fixed rate, for a receiver that plays only at its own; the output chosen with "Use this" shows as the default at once. [pre32, pre39]
- **Keyboard**: special keys (Caps Lock, Compose, swapped keys, Num Lock) and a sheet of the Compose sequences. [pre27]
- **Bluetooth**: a paired device's charge drawn as a battery; a battery that powers only its own device (a mouse, a headset) is no longer counted as the computer's. [pre27]
- Wallpaper's grid of pictures centered; Shell counts prompt frameworks as setting the prompt. [pre26, pre28]

### The same keys in every app

- **Every app's keys come from one command table**, so a command an app has is on the same keys as in the others: Ctrl+Q quits, Ctrl+W closes the tab (or the window where there are no tabs), Ctrl+F finds, Alt+F4 closes the window, F5 reads again. **F1 opens Keyboard Shortcuts**, made from that table. In Terminal the Ctrl keys belong to the programs running in it, so its own commands add Shift (Ctrl+Shift+Q, Ctrl+Shift+W), and F1 goes to the program. [pre27]
- Dialogs: Escape closes, and Enter presses the button marked for it. Shift+Tab goes back, Ctrl+Tab leaves a text area, and the keypad's Enter and arrows are Enter and arrows. The server's own menus, the screen question and the password prompt take keys too. [pre27, pre28]

### Navigate (0.6.6 to 0.6.16)

- **Its own look in light and dark**: the toolbar, the tab in front and now the title bar take a soft tone of the page's color (Mood Lighting), and the dark style has deep tones of its own. **Pages follow the dark style**: a site with a dark version shows it while Navigate is dark (Settings › Pages). [pre39]
- **Find in Page**, **Reopen Closed Tab**, the page's commands with keys, and Ctrl+L choosing the whole address. [pre35, pre36, pre38]
- **Downloads**: a button that shows a download under way and opens the list; a link to a file is a download. [pre30, pre34]
- **Watch Part of This Page**, by dragging out an area. [pre27]
- **Pages in WebKit's own sandbox** (bubblewrap). [pre19]
- **Protection** goes further: an address table, style sheets per site, YouTube's scriptlets, hiding by the names a page uses, and the network rules, the page itself and pop-ups judged by Vergence's own code outside WebKit, so Protection costs little: on Speedometer's two news-site tests, a score within about 10% of the one without it. [pre22 to pre25]
- A page held up by a server that never answers goes on without it; a tab from the last session comes back with its history; zoom in 10% steps; tabs open beside the tab that opened them; a selection is searched for or gone to. [pre7, pre29]
- **WebKit 2.54.5** in Vergence's own package, with its private libxml2 and libxslt. [pre38]

### The apps

- **Media Player** (new): video and sound in a window of its own, decoded by GStreamer in a confined helper that draws straight into the window; subtitles, a queue, controls over the picture that fade while it plays. Space's preview plays video and sound the same way.
- **Marginal** (new, 0.1): the tag and cover editor for a music library: FLAC, MP3 and M4A tags written safely with Undo, MusicBrainz and the Cover Art Archive, lyrics, clean-ups. [pre24]
- **Edit 0.9**: line commands, patterns in Find, UTF-16 and the Western encodings, change case, convert indentation, invisible characters shown, Open Recent, and a Markdown preview with tables, task lists and pictures. [pre23, pre24]
- **FileView**: its context menu lists only what applies, in one order; thumbnails on screen come first; Up and Down in the icon view move by real rows; and the app is called FileView everywhere. [pre26, pre32]
- **Close-Up 0.7**: cropping, saving by the photo's own turn, whole screen, and a large photo's preview shown at once.
- **Reader**: the first page as soon as the document opens, the pages ahead drawn before they are reached, a wheel notch as far as in every other app, R turns. [pre22, pre27]
- **Terminal**: a tab torn off keeps the window's size, and what was copied pastes there. [pre28]
- **AlbumWall**: Now Playing shows a cover kept inside the music files. [pre28]

### Recording and sharing

- **Screen recording**: Super+Shift+5 records the screen, with the computer's sound, the microphone or both, through GStreamer in a confined helper, on the graphics chip's encoder where it can; Settings › Screen Capture for the format and folder. A password prompt is left out, and a recording stops when the screen locks. [pre14 to pre18]
- **Screen sharing**: other programs share the screen through the portal, asked of the person first. [pre14]

### Faster

- **Each input is timed** to the screen refresh that showed its answer, and the test suite holds the budgets: typing within two frames, typically; a press, a wheel notch or a new window within 100 ms; no frame missed in a scroll. [pre22]
- A new window's first frame comes two frames sooner, every app starts sooner, and changing a tab's title no longer draws every screen again. [pre22, pre31]

### Sturdier

- **Faults on purpose**: a full disk, a folder that can't be written, a mount that never answers or a drive pulled out, tried on seven apps, each saying the failure in a person's words and keeping its window. [pre22]
- **Fuzzing**: the parsers of untrusted input (sound files, AAC, pictures, archives, WireGuard files) and both sides of the remote protocol. Marginal's own tag readers are not fuzzed yet.
- The media and unpack helpers load what they need before they are confined. [pre22]
- Each app is checked against the written app spec (app-check), in parallel, as the display suite now runs too.
- **The playing and recording helpers are shut in tighter**: io_uring, other processes' memory and descriptors, BPF and the like refused; the session's runtime folder read only; the playing helper started with only what playing needs of the environment, and taken on the bus only to join and draw its window, so a decoder taken over by a crafted file cannot open links or start programs. [rc3]
- A recording through a graphics reset, Wayland turned on mid-session, and a sound server restarted after a crash no longer risk reading freed memory or signaling the wrong program. [rc3]

### Documents

- **Why Vergence**, the why told through situations, with its PDF; the whitepaper brought to Draft 0.31.
- **How Vergence Is Tested** (docs/Testing.md, with its PDF), for people working on the project: headless screens, the layers of tests, how to run them and how to write a display scenario.

### Known problems

- **Close-Up's Save replaces a PNG in place**: what a crop cut off is gone, and the file is written again as an 8-bit still, without 16-bit color, its color profile or its animation. Edit a copy if you want to keep the original.
- **Sharing a screen larger than 4096 × 2304** (a 5K screen, for one) with another program gives a garbled picture. Recording one is not affected.
- **A monitor's own brightness** is put back only the first time its port is used in a session: another monitor on the same port later keeps the level it has.
- **Two identical monitors that report no serial number** look the same to Vergence, so a window can come back on the wrong one.
- A tab torn off in Edit, FileView or Reader opens at the usual size in the middle of the screen, not where it was dropped.

## 0.6.0, December 10, 2026

Bluetooth, WireGuard VPN, a package per app, the terminal's standards and a redraw that costs only what changed. Developed and tested on Void Linux (glibc, x86-64) and on a Raspberry Pi 5 under Raspberry Pi OS (64-bit ARM, built from source).

### New

- **Bluetooth**: Settings > Bluetooth turns the radio on or off and pairs, connects and forgets devices through BlueZ, a pairing's question asked in the page; sound to a paired speaker through PipeWire; an adapter pulled and put back is noticed with the page open.
- **VPN**: Settings > VPN keeps WireGuard tunnels, each added from the settings file its server or provider hands out and turned on with a switch. Vergence's own code asks the kernel directly (no wg-quick, so nothing a settings file says is ever run); a tunnel for some networks or for everything, the far network's name servers asked first while it is up.
- **A package per app**: `vergence-core`, ten apps, and `vergence`, which brings them all in, each app with its own version saying how mature it is. The bus became a window of versions, so an app built for an older bus keeps working with a newer server; an app-only change is one small package and no session restart.
- **Terminal standards**: what Claude Code, Codex and curses programs expect: mode reports, colors asked for, styled and colored underlines, blink, the bell, links (OSC 8 and addresses, Ctrl+click), the kitty keyboard protocol, cursor shapes, titles kept and put back, sizes in pixels.
- **Suggestions as you type** in Terminal: a command's options by the cursor, read from its man page or a guarded `--help`, with values of the right kind for an option's argument; Alt+Enter takes one, Tab and Enter stay the shell's. Off by default where the shell already runs a suggestion plugin.
- **Actions on things**: a right click in Terminal's output on a process's number, a file or folder, or an address puts that thing's own menu first (System Monitor's process menu, Open in Files, cd Here).
- **Emoji and every script**: grapheme clusters with Unicode 18's widths, color emoji, CJK and emoji fonts installed with Vergence.
- **Performance**, measured on a Raspberry Pi 5 at 4K: the pointer on the display's cursor plane, a window's scene drawn only where it changed and on a thread of its own, the desktop no longer redrawn for a passing pointer, and a frame report (`VERGENCE_FRAME_TIMES`). Pointer shapes follow the active window only and wait a moment before changing, as scroll bars do before widening.
- **A laptop's lid and battery**: a laptop awake with its lid shut and no other screen goes back to sleep; on the battery, cards at 10 % and 7 %, and at 5 % a minute's count, then shut down (or sleep, or nothing).
- **At rest while nobody looks**: System Monitor and Disks read nothing while minimized or locked; the VPN page reads only while a tunnel is up.
- **One way to read and change desktop.toml** for every program, owner-only, never over a file that could not be read.
- **64-bit ARM and Debian**: Vergence builds and runs on a Raspberry Pi 5 under Raspberry Pi OS (Debian's PAM and systemd, the display GPU chosen by its connectors).
- Navigate's new icon; the dock's picker and Alt+Tab show a web page instead of an empty frame.

### Fixes

- AlbumWall picks up where it was after any session end; its session file is its owner's only.
- A file opened from elsewhere goes to the running Navigate as a tab; no white under a web page while it first draws.
- The lock screen goes dark again 30 seconds after waking there.
- On 64-bit ARM, the helpers' open flags were x86's values, so a link that should have been refused was followed: fixed, with seccomp lists per processor.

### In more detail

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

## 0.5.0, December 2, 2026

Navigate, System Monitor, Disks, brightness and AlbumWall's music server. Developed for the Void Linux (glibc) and FreeBSD platforms.

### New

- **Navigate, the browser**, on WPE WebKit in a web service process of Vergence's own: tabs (more than fit scroll, tabs in back unloaded), bookmarks with import from another browser, history and trails (going back and on by another link loses nothing), a start page with what changed on watched pages and a Privacy Report, video and sound with autoplay per site and page fullscreen, cookies and permissions remembered per site, a site's own certificate warned about and accepted, the site icon dragged to the desktop as a shortcut.
- **Protection** in Navigate: filter lists (uBlock's default set and lists of one's own), scriptlets run before a page's scripts, cookie notices and social trackers, the blocked count on the shield.
- **Web views inside any toolkit window**: regions composited by the server, with the glass band under a window's bar.
- **AlbumWall**: a Navidrome server as a library, lyrics, and Now Playing for the whole desktop (every MPRIS player) with the media keys and a dock tile.
- **System Monitor** (was Hardware): the cores in the chip's real shape, P and E in color, a process list under each resource with the kind of core each process ran on and GPU use per process, a details pane, ending and reprioritizing processes (another user's through the elevation prompt).
- **Disks**: disks, partitions and ZFS pools on Linux and FreeBSD, Open and Eject.
- **Brightness**: panels through vdm, external screens over DDC/CI, the brightness keys, a Display tile, each screen's level kept.
- Variable refresh (FreeSync, Adaptive-Sync) for full-screen apps; the server draws on change, not on a timer; a second GPU sleeps until a screen is on it.
- Optional wallpaper collections on the Wallpaper page; WebP pictures in the picker.
- Sound: outputs on a card's other profile offered; digital outputs' volume fixed at full.
- The clock is 12-hour by default, and times show as the person's clock does.

### Security

- Wi-Fi through vdm: wpa_supplicant's socket is root's again, and vdm-wifi passes on only Vergence's own commands; WPA3 only as WPA2+WPA3, on the network joined.
- Vergence Remote: a connection not through SSH is asked about at the desk first.
- Agents: lasting grants tied to a key from the agent's own configuration (bus v57).
- Mark of the web: downloads keep where they came from, and a marked launcher always asks.
- Full screen and key capture only for the window with the keyboard; Super+L always locks.
- Fixes from two passes over the web service, screenshots, elevation, archives, the terminal's paste and TLS.

### In more detail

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
  Wi-Fi through vdm-wifi, Remote connections asked about at the desk,
  agent grants tied to a key, downloads marked with where they came from.
- Variable refresh for full-screen apps; drawing on change, not on a
  timer; a second GPU asleep until a screen is on it; optional wallpaper
  collections.

## 0.4.1, November 26, 2026

Two fixes on 0.4.0. Developed for the Void Linux (glibc) and FreeBSD platforms.

### Fixed

- **FreeBSD: every Wayland program's window was marked as the superuser's** (the red bar). The server asked the Wayland library who owned each connection, and off Linux that library answers user 0 for everyone. The server now reads each program's user and process from the socket itself when it connects (the kernel's own answer on both systems), so the red bar means the superuser again, and Force Quit and window memory find Wayland programs on FreeBSD too. Vergence's own windows were never affected.
- **Terminal: Shift+Return** (and Alt+Return) now send Escape then Return: a new line within what is being typed in Claude Code and line editors, Return to a shell. It was a plain Return, so Claude Code submitted instead.

## 0.4.0, November 26, 2026

**AlbumWall for Vergence.** The author's music player, rebuilt in Rust on Vergence's own toolkit and its Hymie engine, looking and working as the AlbumWall on the Mac, Windows and the Raspberry Pi. Developed for the Void Linux (glibc) and FreeBSD platforms.

### What is new since 0.3.0

### AlbumWall

- **The wall:** every album you own as covers that fill the window's width, title and artist under each, never cropped; only the rows in view are built, so a library of thousands scrolls freely. One or more music folders (a local disk, an external drive, a network share), several libraries never mixed, a picker in the bottom bar. FLAC, MP3, ALAC/M4A, WAV and AAC.
- **An album unfolds in place** under its row, tinted from its cover, the track list in two columns, the sleeve as the play button and the tile turning over to its back.
- **Playing:** gapless, at each file's own rate (bit-perfect where the sound system allows it), ReplayGain by album, by track or off. When an album ends: stop, the next album, a random album, or every song shuffled; the wall follows what plays. It picks up where you left off.
- **The play bar** with the VU meters, and **colors from your covers**: the window's ground from your collection's hue, each album's panel from its art, every text held to a readable contrast.
- **Search** as you type, with `art:missing`, `art:small` and `art:nonsquare`; the whole **keyboard** (arrows cover to cover and into the tracks, Space, Ctrl+arrows, Shift+arrows, Ctrl+L, `/`, F11, the Esc chain); a full **app menu** with its shortcuts.
- **Settings** in pages, as in the original: your libraries and their numbers (file types, bitrates, lossless rates, cover art), playback, appearance (Light, Tint, Bars), keys and search. Motion, text size and contrast are the desktop's.
- Its covers and tags are read only in confined helpers, as every untrusted file in Vergence is.
- Not yet: the music server (Navidrome), lyrics, MPRIS and the media keys, compact mode, the other meters and the equalizer: AlbumWall's milestone 2.

### Elsewhere

- **Syntax colors in Edit** by file type (Python, Markdown, HTML with JavaScript and CSS, PHP, Rust, Shell, C, TOML, JSON, YAML, INI, XML, C#), each language's words in completion, matching brackets, spelling only in prose. More languages from definition files anyone can add.
- **Frosted glass behind a see-through Terminal**: its bar the window's glass, its text running up under the bar, blurred.
- **Mind the battery:** a window is told when it cannot be seen (minimized, or the screen locked) and draws nothing then; a caret blinks only in the window with the keyboard (steady and gray in the others).
- Sound streams are named for their program, and the sound card may follow the music's own rate.
- **Vergence Remote, a first look:** using a Vergence machine from another over SSH, the person at the desk shown who is watching. Off by default (Settings › Privacy › Remote, no socket while off); it is finished in 0.5.0.

### In more detail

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

## 0.3.0, November 23, 2026

**Archives in FileView.** Open a zip and it is extracted beside itself; select some files and Compress makes a .zip. No `zip`, `unzip` or `tar` needed. Developed for the Void Linux (glibc) and FreeBSD platforms.

### What is new since 0.2.1

- **Extract**: a double click on an archive (.zip, .tar and its compressed kinds, .7z, .rar, and more) extracts it beside itself, with progress and Stop, and selects the new folder. An archive whose contents sit in one folder is extracted as that folder, not wrapped in another. **Extract Here** and **Extract To…** are in the item's menu, for packages made of an archive too (.jar, .apk, .deb, .rpm). Undo puts what was extracted in the Trash.
- **Compress** makes a .zip (was a .tar.gz through the system's tar), with progress, Stop and undo.
- **Safe with untrusted archives.** An archive is read only in a confined helper (`vergence-unpack`: no file system or network; seccomp on Linux, Capsicum on FreeBSD). FileView itself makes every file, inside the folder it extracts into only: names with `..`, absolute names and drive letters are skipped; links are made last and only when they stay inside (resolved again on disk afterwards); nothing is made setuid or writable by others; no devices. Archives that would unpack past 20 GB, 100,000 items or a 1,000:1 ratio ask first. A stopped or failed extract leaves nothing behind. Reviewed independently, twice.
- It uses **libarchive**, the library behind bsdtar, already on every machine Vergence runs on (Void's package manager is built on it; FreeBSD has it in base).
- **Terminal on the agent interface** is finished: the tab marks and the dock's agent tile now fit and go away when the person stops the agent or closes the tab. The agent layer is now frozen (judged by day-to-day use).
- The dock's tiles keep their text inside their space (a long name is set a little smaller, then cut with "…").
- The confined helpers (pictures, PDFs, sound, archives) close every descriptor they inherited, however high.

### In more detail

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

## 0.2.1, November 22, 2026

**Sound for other programs on Void.** Developed for the Void Linux (glibc) and FreeBSD platforms.

### What is new since 0.2.0

- **The session starts PipeWire on Void** (with WirePlumber and pipewire-pulse), so programs that play through PulseAudio or ALSA have a sound server: AlbumWall and other players were silent on a fresh Void install. The package now depends on `pipewire`, `wireplumber` and `alsa-pipewire`, and `vergence-setup` routes ALSA programs through PipeWire. Turn it off with `[sound] pipewire = false` in desktop.toml.
- **Fixed: only "Dummy Output" with PipeWire.** Vergence's own D-Bus edge sent name-ownership signals in a different order than dbus-daemon (now NameLost, NameOwnerChanged, NameAcquired), which crashed WirePlumber's device reservation; the real sound card is found now.
- FreeBSD is unchanged (its sound is OSS).

## 0.2.0, November 22, 2026

**Terminal on the agent interface.** An AI agent or a screen reader can now read a terminal and, with the person's permission, type in it, under rules made for shell access. Developed for the Void Linux (glibc) and FreeBSD platforms.

### What is new since 0.1.0

- **Terminal publishes what it shows**: its tabs, panes, the screen as text, the scrollback (read in pages), the working folder, and states such as the program in front, `root`, and `password` while input does not echo.
- **Permission per tab, read and type apart**: the server-drawn dialog asks for one tab at a time ("Claude wants to read this tab", or "…type in this tab: anything it types runs as you"), Just now or For an hour; Terminal never offers Always.
- **The person stays in charge**: a granted tab is marked in the agent's own color in the bar (an outline to read, a tint and band to type); a pill says "Claude is typing · stop"; Escape twice in the tab, or a click on the pill, ends the grant at once.
- **Refusals**: an agent may not type at a password prompt or in a root tab, and more than one line at once goes in only as a paste (never run line by line). An agent can open a terminal window of its own.
- **Paged reading** of long text for agents (Edit's documents too: the old 512-character cut is gone).
- The bus protocol moved to version 39 (server and apps go together).

## 0.1.0, November 22, 2026

The first public release of **Vergence**: a desktop written in Rust from the display server up, with its own server (no X11 or Wayland compositor underneath), its own native window protocol, its own toolkit and its own applications. It is inspired by NeXTSTEP: few, clear apps that work alike, a desktop drawn by one hand, and documents at the center of things.

**Developed for the Void Linux (glibc) and FreeBSD platforms.** It is the daily desktop on its author's machines; this is an early release, made public so others can try it and say what they find.

### What is in it

- **A display server** that draws every screen at its own scale from the windows' display lists, so text is sharp on any monitor, and keeps each window's place for each monitor setup. Wayland programs (Firefox, GTK, Qt) run in it too; X11 programs can, if switched on.
- **One look, drawn by the server**: title bars with tabs, frost, light and dark styles, a dock with live tiles, a launcher, an overview, snapping, Alt+Tab; windows tinted with the wallpaper's color.
- **Apps on its own toolkit**: FileView (files, with a Quick Look-style preview), Edit, Reader (PDF on its own engine), Close-Up (pictures), Terminal, Settings, Calculator, Hardware, Force Quit, Screenshot.
- **Its own login and lock screen** (vdm), with the login screen's picture chosen in Settings.
- **Agents as first-class users**: every widget says what it means, and an AI agent or a screen reader can act on an app by name, with the person's permission per agent and per app (off until turned on).
- **Untrusted files in confined helpers**: pictures, PDFs and sound parsed in processes that can do nothing else (seccomp on Linux, Capsicum on FreeBSD).
