---
title: "Why Vergence"
subtitle: "Every window the right size, in the right place, on every screen"
author: "David Erickson (AB0R), with Claude"
date: "December 20, 2026 — Draft 0.1"
---

# Why Vergence

**Every window the right size, in the right place, on every screen**

David Erickson (AB0R), with Claude · Draft 0.1 · December 20, 2026

---

## Your windows stay where you put them

Plug in a monitor. Unplug it. Take the laptop out of its docking station, open it on the train, plug it in at home. Restart for an update. On Vergence your windows are where you left them, the same size on every screen, and sharp on every screen.

Vergence is a desktop for Linux. It looks familiar: windows, a dock, a launcher, a settings app. What is different is underneath. On most desktops, knowledge about your screens and your windows is scattered: the display system counts pixels, each application guesses its own size, and nothing remembers where anything was. On Vergence **one component, the display server, knows every monitor you own and every window you open, and it draws and places all of them.** That one decision is where everything on this page comes from. Vergence isn't built on X11 or Wayland, though it runs their programs; more on that below.

This page is the why, told through the situations where it shows. How it is built is in the [whitepaper](https://github.com/gsa700/vergence/blob/main/docs/Vergence-Whitepaper.pdf).

---

## 1. A laptop's day: office, train, home

**The situation.** A laptop that goes everywhere. At the office it sits in a docking station with two monitors: mail on the left monitor, the editor in the middle one, a terminal on the laptop's own screen. On the train home it is just the laptop. At home in the evening it plugs into one big monitor on the desk.

**What usually happens.** Unplug from the docking station and every window piles onto the laptop screen, some of them larger than the screen itself. At home they pile onto the big monitor, or stay on the laptop, wherever the desktop happens to put them, and you arrange them again. The next morning at the office you arrange them again. If the laptop has a dense panel, text on it is either tiny or, once you have fixed that, huge on the monitors.

**What Vergence does.** It knows each monitor by the name and serial number the monitor reports about itself (its EDID), not by the port it happens to be plugged into. Each combination of monitors is a **setup** with its own layout, so this laptop has three: the office, the laptop alone, and home.

- **Leaving the office.** Unplug, and every window from the office monitors comes onto the laptop screen, fitted inside it, so you can keep working on the train. Move things around however you like: that arrangement is kept for "the laptop alone."
- **Home in the evening.** Plug into the monitor at home. The first time, the windows start on the screens there and you arrange them once, the way you want them at home. From then on, every evening, each window goes straight to its place on the home monitor or the laptop screen.
- **Back at the office the next morning.** Plug into the docking station and every window goes back to its place on the office monitors, as you left it the day before. Nothing to drag.
- **The right size on every screen.** Each screen gets a scale **worked out from its size and how far away you sit**, so you never guess percentages. A 14-inch 4K laptop panel, seen from closer up, comes out at 3×; a 27-inch 4K monitor at the office at 2×; an ordinary 24-inch 1080p at 1×. One preference, "how big I like things," adjusts all of them together.
- **Brightness for every screen.** The brightness keys work on the desk monitors too, not only the laptop's own panel, and the dock's Display tile has a slider for each screen. Most monitors accept the change over their own control channel (DDC/CI). Each monitor keeps its own level, known by its identity wherever it is plugged in, so the office monitors come back at office brightness and the home monitor at its own.
- **The lid does what you mean.** Close the lid at the docking station and the laptop keeps working on the monitors. Close it with no other screen and it sleeps. If something wakes it in the bag, a USB device for instance, it goes back to sleep. A laptop someone is using through Vergence Remote (scenario 6) stays awake with its lid shut.
- **The dock follows you.** If the screen Vergence's dock was on goes away, the dock moves to another screen with the main role.

**Why it can.** Remembering windows takes two things at once: knowing which monitors are there, and knowing which window is which. On a traditional Linux desktop (X11) applications can put their windows anywhere but nothing remembers where; on Wayland applications are not allowed to place their windows, and most desktops don't remember either. Windows does remember places per monitor setup, and it is the benchmark here. Vergence's server owns both halves, so it can do the same and more: places are kept **per setup and per resolution and scale of that setup**, and every window has a stable identity, so two windows of the same application each go back to their own place.

---

## 2. Monitors that don't match

**The situation.** A desk that grew over the years: a new 27-inch 5K in the middle, the older 27-inch 1440p monitor it replaced beside it, and an old 24-inch 1080p turned on its side for documents.

**What usually happens.** The 5K needs everything drawn twice as large as the other two do, so no single scale suits all three, and many toolkits accept only one. Some applications are the right size on one monitor and wrong on the others; some are blurry wherever a fractional scale is used. Drag a window from one monitor to the next and it changes size halfway across, or is fuzzy on one side.

**What Vergence does.**

- **Every monitor is drawn at its own native resolution**, in a picture of its own. Nothing is drawn large and shrunk, and nothing is stretched.
- **Every screen gets its own scale.** Here the 5K comes out at 200% and the other two at 100%, so a window is the same physical size on the 5K as on the 1440p beside it, because the 5K has exactly twice the pixels per inch. Monitors that are alike come out alike: a 27-inch 5K and a 32-inch 6K are both 200%, and match. By default Vergence picks the sharpest whole-number scale near the one it calculated, because whole numbers are crisp in every application. If you would rather have things *exactly* the same physical size on every screen, one switch, "windows the same size on every screen," gives each screen its exact calculated scale, and Vergence's own applications draw at that final size directly, so a fractional scale is not blurry for them either.
- **A window across two monitors is sharp on both halves.** Vergence's own applications don't send the server a finished picture; they send a description of what to draw. The server draws each half for the screen it is on, at that screen's density. No other current desktop does this.
- Text and interface size are separate preferences, because they are separate needs.

**Why it can.** Only the component that knows every monitor can give every application the same answer about size. On other desktops each toolkit works out its own, and they disagree.

---

## 3. A bigger desk

**The situation.** A workstation with many monitors, perhaps more than one graphics card driving them.

**What usually happens.** On X11 the whole desktop is one giant picture, which has to fit in a single buffer the graphics card can handle (often 16,384 pixels wide) and in X's own limit of 32,767. Join several cards into one desktop and either features are switched off or one card renders everything and copies it to the others, every frame.

**What Vergence does.** Every monitor has a picture of its own, sized to that panel, so there is no giant picture and no width limit; the only limit is what one panel needs. Every graphics card with connectors is opened, and because the server owns all input, several cards make one desktop. Screens on a second graphics card work today (a laptop's HDMI port wired to its second GPU, for instance), and with no screen on it that card is left asleep: on the development laptop, about 9.4 W idle instead of 15.

A setup is just a list of monitors, of any length, so twelve monitors are simply a larger setup, and every subset that appears (one panel unplugged, one card's screens off) gets a layout of its own. That is how the design works; it has not yet been tried with twelve.

One honest limit: many inexpensive monitors report no serial number, so twelve identical ones look alike. They are then told apart by the port they are plugged into, and swapping two cables swaps their layouts. No desktop can do better, because the identity has to come from the monitor or the port.

---

## 4. Changing your mind, and Monday morning

**The situation.** You try a different resolution on one monitor. You put the computer to sleep. You update the desktop while a long job is running in a terminal. You restart the computer for an update.

**What usually happens.** A new resolution scrambles the windows on that screen, and going back doesn't unscramble them. Waking from sleep can pile everything onto one screen while the monitors come back one at a time. Restarting the desktop after an update usually means logging out, and logging out ends whatever was running in your terminals. After a restart you open every application again and arrange it again.

**What Vergence does.**

- A change of resolution or scale asks **"Keep this resolution?"** and goes back by itself after 15 seconds if you don't answer.
- **Each resolution and scale of a setup keeps its own window places.** Try another one and come back: your windows are where they were for the old one.
- **Sleep and wake never pile windows onto one screen.**
- **Your shells outlive the desktop.** When Vergence itself is updated, or its display server restarts for any reason, the programs running in Vergence's terminal keep running: a long build, a copy to a server, an SSH session to another machine. Terminal's shells are held by a small helper of their own, the **keeper**, outside the terminal and outside the display server. When the desktop comes back, Terminal reattaches to each one with its recent output, and you carry on where you were. On a Wayland desktop, the display server going down ends every program on it, and every shell in every terminal with them. If you like, one setting, "Keep shells running after logging out," lets your shells wait for you through a logout too. Any shell running as root is closed at logout, so a root prompt is never left waiting unattended. A reboot ends them all, as it should.
- After an update and a full restart of the computer, **session restore** starts the applications that were running, in their places; Vergence's terminal reopens its tabs. Only applications you have installed are started, never a remembered command line, and a session that keeps failing after a restore starts clean instead.

---

## 5. Windows the desktop draws

**The situation.** Any day, any applications.

**What usually happens.** Every application draws its own title bar, so the close button is in different places, some windows can be dragged by their tabs and some can't, and a window can call itself anything it likes.

**What Vergence does.**

- **The server draws every window's title bar**, with the controls on the side you chose, the same in every application.
- **Applications describe their tabs, and the server draws them.** Drag a tab out and it becomes a window where you drop it; drop it on another window of the same application and it joins it, in every application with tabs.
- **Snapping:** drag a window to a screen's edge for half, a corner for a quarter, the top for the whole screen; Super with the arrow keys does the same.
- The dock knows which screen each window is on: rest on an application's icon to see its windows as small live pictures, grouped by screen.
- **An application's name on its title bar cannot be faked**, because the application doesn't draw it.

---

## 6. From another room

**The situation.** The computer you want is somewhere else: the workstation downstairs, or a machine in a closet with no monitor at all. You are on a laptop.

**What usually happens.** A remote desktop sends you a video of the other machine's screen, shrunk or stretched to fit your window. Text is soft, a 5K screen squeezed into a laptop window is unreadable, and the person at the other desk may have no idea anyone is watching.

**What Vergence does.** Vergence Remote, still being finished, treats your view the way the server treats every screen: something with a size and a scale of its own, drawn for directly.

- **A machine with no monitors gives you a screen of your own.** The session the host starts for you has one screen, which exists only in memory, made at your window's size and your laptop's scale. To the server it is a monitor like any other: windows open on it and are placed on it, and applications are told its scale and draw for it. Resize your viewer window and it is as if that monitor changed resolution: the windows are laid out again to fit.
- **Viewing a screen at the desk, it is drawn again for you.** The host doesn't shrink the desk's picture: it draws that screen a second time, at your window's size and your scale. Text is rendered at your screen's resolution, and Vergence's own windows are drawn again from their descriptions, as for a window across two monitors. Only what changed is sent, and a slow connection gets fewer, larger updates instead of falling behind.
- **The desk always knows.** Only the server has every frame and every key press, so only the server can show the person at the desk that someone is watching, and it does: a tile on the dock with the viewer's name and where they connected from, which ends the visit with one click. A viewer can also blank the desk's monitors while working, behind a curtain that keeps the desk locked.
- **Nothing new listens on the network.** Remote goes over SSH, with the keys you already use, and it is off until you turn it on.

---

## Not X11, not Wayland, and it runs their programs

Linux desktops today are built on one of two display systems: X11, from 1984, or Wayland, its successor. **Vergence is neither.** Its server speaks a protocol of its own, written for what this page describes: sizes in units that look the same on every screen, windows with identities the server can remember, a server that draws title bars and tabs, and windows that tell the server what is in them. Neither X11 nor Wayland has room for all of that, so Vergence's own applications speak only Vergence's protocol, and none of them uses Wayland or X11 at all.

Your other programs still run. The server has a **Wayland layer** for programs written for other Linux desktops (Firefox, Thunderbird, GTK and Qt applications), and under it an **X11 layer** for older programs, through Xwayland. They open beside Vergence's own windows and work as they do anywhere else:

- **They are placed and remembered** like every other window, per monitor setup, and they never pile onto one screen when a monitor goes.
- **A mark on the dock tells you which they are.** An application from another desktop has an amber badge on the corner of its dock icon, **W** for Wayland or **X** for X11, and its windows' pictures on the dock say "Wayland" or "X11." Vergence's own applications have none.
- **They get the right size for each screen.** Firefox, for one, scales per monitor and is sharp on every screen.
- **Copy and paste works both ways** between them and Vergence's applications.
- **The same safety rules apply:** they can't read other windows or keystrokes, or place themselves over other windows.

What they don't get is what depends on Vergence's own protocol. They draw their own pixels, so a window across two monitors is sharp on one side only, and they don't yet tell the server what is in their windows, so the magnifier and agents see less of them. Dragging and dropping between them and Vergence's applications is still to come.

The layers are a switch in Settings. The Wayland layer is on unless you turn it off, and X11 is off until you turn it on. With both off, the server opens no Wayland socket at all, and a program that needs one says so.

---

## Built on the same foundation

The server owns the screens and the windows. Owning them lets it do more than placement.

**Applications that behave alike.** Applications don't make up their own menus and shortcuts; they tell the desktop what each command *is* (Copy, New tab, Close tab, Settings) and the desktop gives it its name, its place and its keys from one table. So Ctrl+W closes a tab in every application that has tabs, and closes the window in one that doesn't; Settings is always Ctrl+comma, in the same place. Open and Save is one dialog for every application; spelling, find and replace, and editing text work the same everywhere.

**Meaning, not just pixels.** Every window built on Vergence's own toolkit tells the server what is in it: this is a button named Save, this field holds a search, this is where the text cursor is. The magnifier uses it to follow your typing, and because the server can redraw the window rather than enlarge its pixels, text at four times its size is still sharp. A software agent working for you can read the same description and press a button by name instead of guessing from a screenshot, but only with your permission, asked in a dialog the server draws, shown on the dock while it works, and never by taking your pointer or keyboard. A screen reader will use the same description.

**Safety from other applications.** An application on Vergence can't read another's windows or keystrokes, can't place itself over another, and can't draw a fake password prompt: the lock screen and the login screen are drawn by the server. Screen recordings are made by the server too, so a password prompt is left out of them, a recording stops by itself when the screen locks, and a tile on the dock shows while one is running.

---

## Where things stand

Vergence is the author's daily desktop, on Linux. Release 0.7.0 came out on December 21, 2026, as packages for Void Linux; it also runs on a Raspberry Pi 5 under Raspberry Pi OS, built from source.

- **Graphics:** Intel and AMD; NVIDIA as a second graphics card through the open-source drivers. NVIDIA's own driver isn't supported yet.
- **Vergence's own applications get everything on this page:** a terminal, Edit, FileView, Navigate (the web browser), Reader, Close-Up, Media Player, AlbumWall, Calculator, System Monitor, Disks and the rest.
- **Programs written for other Linux desktops** run alongside them through the Wayland and X11 layers, placed and remembered the same way (see "Not X11, not Wayland" above).

### Why Vergence's toolkit isn't meant for other desktops

Vergence's applications are built on its own toolkit, and a fair question is whether other programs could use it too. Today it is the toolkit of this desktop, on purpose: everything above depends on applications speaking Vergence's own protocol, so the toolkit speaks nothing else. Making it a general-purpose toolkit would take interfaces kept stable for developers on their own schedule, documentation for them, finished support for writing systems that need more than left-to-right Latin text (complex scripts, right-to-left text, input methods), and either a way to run on other desktops, which gives up what makes it worth using, or developers willing to write for Vergence alone. None of that is ruled out; none of it is the goal today.

---

## Read more

- **[The Vergence whitepaper](https://github.com/gsa700/vergence/blob/main/docs/Vergence-Whitepaper.pdf):** the design in full: the three contracts (size, placement, meaning), the server, the toolkit, security, and what is still open.
- **[Try it](https://github.com/gsa700/vergence#try-it):** packages for Void Linux.

*Vergence: the movement of both eyes converging on one point so that you see one clear image. Here, every monitor and every application converge on one answer.*
