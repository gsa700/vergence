---
title: "How Vergence Is Tested"
subtitle: "Screens that exist only in memory, and what runs on them"
author: "David Erickson (AB0R), with Claude"
date: "December 20, 2026 — Draft 0.1"
---

# How Vergence Is Tested

**Screens that exist only in memory, and what runs on them**

David Erickson (AB0R), with Claude · Draft 0.1 · December 20, 2026

---

This is for people who work on Vergence: what the tests are, why they are shaped the way they are, how to run them, and how to write a new one. How to build and run the project is in [CONTRIBUTING.md](../CONTRIBUTING.md). Why the project exists is in [Why Vergence](Why-Vergence.md).

## The problem

A display server's bugs live on screens you don't have. A window one pixel too tall at 120%, a window that moves when you unplug a monitor, text the wrong size on a 5K panel beside a 1080p one: each shows up only on one combination of monitors, scales and events. Checking them by hand means owning the monitors, plugging and unplugging cables, and looking closely at pixels, again after every change. That was the real bottleneck of the project (whitepaper, §9): writing code is quick, and looking at it on real hardware is not.

So Vergence tests itself on **screens that exist only in memory**.

## Headless screens

The server can run with `--headless`: its screens are buffers in memory instead of monitors. Each one has a size in pixels, a size in millimeters and a refresh rate, as a monitor's EDID would give them, and from there it is an output like any other: the server works out its scale from its physical size, places windows on it, remembers them per setup and composes them each frame. Screens can be added and removed while the session runs (`vctl screen add --fake 2560x1440 597x336`), which is a hot-plug without a cable.

`tools/vergence-headless start|env|stop` runs such a session beside whatever runs on the real monitors, never touching it: its own HOME and runtime folder under `~/.cache/vergence-headless`, its own bus and control socket, no sound device (PipeWire is out of reach; media plays into a silent sink that keeps time), and no lock, screen blanking or sleep. `eval "$(tools/vergence-headless env)"` points `tools/vctl` at it, so a test can open windows, move them, type, click, take pictures and read the window list and each app's tree of controls.

The idea came out of the X11 daemon that preceded the server. Linux's DRM layer can make a connector look plugged in and report any EDID, and with that the daemon ran against monitors from the public linuxhw EDID database without a cable touched: all **174,759** EDIDs parsed without fault, and **2,000** ran as fake monitors in under five minutes, broken ones included (no physical size, no serial number, identical twins). Screens in memory are the same idea, inside the server.

## The layers

| Layer | What it checks | How to run it |
|---|---|---|
| Unit tests | Over 2,100 tests in about 180 test binaries; the window geometry at every clean scale with no GPU | `cargo test --workspace` |
| Fuzz tests | Everything read from outside: the protocols, pictures, sound files, PDFs, archives, tunnel files (20 crates) | `cargo test`; the long run `sh tools/fuzz-long.sh` |
| Display check | A test pattern with a one-pixel line on each edge, stepped through the scales and checked pixel by pixel | `sh tools/display-check.sh --headless "2560x1440 597x336@60"` |
| Display suite | 227 scenarios, each in a headless session of its own: windows, pixels, app behavior, timing, faults | `sh tools/display-suite/run.sh` |
| App check | Every app against the written [app spec](app-spec.md) | `sh tools/app-check.sh` |
| Other desktops' apps | GNOME, KDE, Electron, Avalonia and plain X11 apps, installed in a folder of their own and run on Wayland, on X11 and with both off; the report has pictures and a captioned film | `sh tools/compat-check.sh install`, then `sh tools/compat-check.sh` |
| Shell tests | The zsh and bash setups in throwaway homes | `sh tools/shell-tests/run.sh` |
| Install tests | `install.sh` where the packages are installed, in a sandbox (bubblewrap) | `sh tools/install-tests.sh` |
| Agent check | An MCP agent driving Edit, Settings and FileView | `tools/agent-check.sh` |
| Lint | rustfmt (width 120) and no new clippy warnings | `cargo fmt --all -- --check`, `cargo clippy --workspace` |

### Unit and geometry tests

`cargo test --workspace` is the floor. The geometry tests (`crates/vergence-server/src/geometry_tests.rs`) run the server's window arithmetic at each clean stop of the scale slider (100%, 120%, 125%, 133%, 150%, 188%, 200%, 300% and 75%) and at some scales off the grid, over a range of places and sizes, and need no GPU at all.

### Fuzz tests

Every parser of input from outside the process is fuzzed, both sides of the remote protocol included. Ordinary `cargo test` gives each fuzz test a short run; `FUZZ_ITERS=<n>` makes it longer. New fuzz tests use the test-only crate `vergence-fuzz` (its generator, its mutators, and `trying()` before each input, so a failure names the input).

`tools/fuzz-long.sh` runs every fuzz test in release with two million tries each (and 3,000 files through each helper process), overnight on a development machine before each release. A crate that fails is run again keeping its inputs, so the one it ended on is on disk; it goes into the crate's test data with a test that replays it.

### The display suite

The main event. Each scenario in `tools/display-suite/NN-*.sh` starts a headless session with the screens it needs, drives it, and checks what happened. A full run is 216 numbered scenarios and 11 `faults-*` scenarios. They cover, among much else:

- **Screens:** hot-plug (a screen added, one removed and its windows rescued, then given back their places when it returns), scales changed under a window, two scales side by side, setups remembered.
- **Pictures:** the toolkit drawn on the GPU against its CPU reference (02), seams at every scale (01), the magnifier, syntax colors, the frosted terminal, contrast in light and dark styles.
- **Apps:** each app opens, answers, keeps its place, and does its main jobs: Navigate's address bar and history, Terminal's splits and its shells outliving a restart, AlbumWall's wall playing, Settings' pages.
- **Perception budgets** (161-168): each input is timed by the server to the vertical blank that showed its answer. A typed character must be shown within two frames (the median; the 95th percentile within three); a press, a wheel notch and a window's start must be answered within 100 ms; a scroll must miss no frame.
- **The machine going wrong** (`faults-*`): a full disk, a read-only folder, a hung mount, a pulled drive, a slow disk, under each app that touches files. The app must keep answering, say what failed in a person's words, and lose nothing. `tools/fault-place.sh` makes the places without root; the `vergence-faults` library, loaded with `LD_PRELOAD`, adds read errors, hung mounts and slow disks by path.

`run.sh -j 8` runs eight scenarios at a time, each worker with a headless session of its own, the longest first by the last run's times. Everything is built in release into the checkout's `target-check/`, never the build a running session uses. Results, logs and pictures go to `~/.cache/vergence-lab/display-suite/<time>/`, one line per scenario, PASS or FAIL, the failed checks below. Two runs can share a machine with `VERGENCE_SUITE_SLOT=b`, each from its own checkout.

The `live-*` scenarios are kept beside the suite but are not part of a full run: they reach real web sites to time page loads, so their results depend on the network.

### The app check

[docs/app-spec.md](app-spec.md) is the contract every app keeps: it starts quickly, rests while idle, keeps long work off its window's thread, says a failure where the person is, and so on. `tools/app-check.sh` runs each app alone in a headless session and checks the rules that can be checked by running it: the window comes back where it was, idle means idle (wakeups counted over ten seconds), every command has its own key and Ctrl+, opens the app's settings, every control has a name, what the app keeps is owner-only, it has a desktop entry and icon, and it has a display-suite scenario. Rules that can be read from the code are checked by `tools/app-check-source.py` first; exceptions, each with its reason, are in `tools/app-check-allow.txt`.

## Anatomy of a scenario

A scenario is a POSIX shell function, `scenario()`, using the helpers in `tools/display-suite/lib.sh`. Here is 08, two screens of different scale:

```sh
# Two screens of different scale side by side: a window takes the scale
# and text of the screen most of it is on, and draws at that many pixels.
scenario() {
    headless "1920x1080 531x299@60" "3840x2160 600x340@60" || { check 0 "headless session"; return; }
    pattern W --size 400 300 || check 0 "window opens"
    move W 200 200
    check "$(yes_if "near '$(win_field W scale)' 1 0.0001")" "on the first screen, scale 1: $(win_field W scale)"
    set -- $(screen_geo MEM-2)
    move W $(($1 + 100)) 200
    sleep 1
    s2=$(screen_scale MEM-2)
    check "$(yes_if "near '$(win_field W scale)' '$s2' 0.0001")" "on the second, its scale $s2: $(win_field W scale)"
    ...
}
```

The helpers fall into a few groups:

- **The session:** `headless "WxH MMxMM@HZ" ...` starts this scenario's session with those screens; `unplug` removes one.
- **Windows:** `pattern` opens the test-pattern window; `move`, `win_geo`, `win_field`, `win_on`, `win_up`, `app_geo`.
- **Screens:** `screen_geo`, `screen_scale`, `screen_line`.
- **Pictures:** `shot` and `picture` take them; `vergence-harness same`, `seams`, `colors`, `zoomed` and `sharper` compare them.
- **Apps:** `app_tree` reads an app's controls by meaning; `says` looks for words in it; `responds` checks that it answers.
- **Timing:** `wait_for`, `latency_of`, `missed_of`, `below`.
- **Checks:** `check <1|0> "what"` prints one line; any 0 fails the scenario. `yes_if`, `near` and `not` build the 1 or 0.
- **Processes:** `spgrep`, `spkill`, `spstop` find and stop this scenario's own processes, never another worker's or the person's.

### Rules for writing one

- **Call `headless` first.** Before it, `$HOME` is the real home of the person running the suite. Anything a scenario writes or reads (settings, files, a probe's output) goes under `$HEADLESS_HOME`, after `headless`.
- **Stop only what you started**, by its pid, with `spkill` or `spstop`. Never `pkill` by name: on a development machine the same programs run in the person's own session.
- **Leave the throwaway home as you would want to find it.** The next scenario in the same worker reuses it; `headless` resets the settings it knows scenarios change (the web view's zoom, Protection's lists), and a new one belongs there.
- **Check what a person would see.** A window's place and scale, the pixels of a picture, the words an app says: not internal state that could be right while the screen is wrong.
- **Say what was found in the check's text.** `"drawn at its pixels: $px, $want wanted"` explains a failure without opening a log.
- **Allow for eight at a time.** Timing budgets are held at the median, with the tail looser, because the suite shares one GPU among eight sessions where a person's machine runs one.

## What a change needs

`tools/lab/test-scope.py` works out what a change needs tested from the files it touches. It maps the changed files to crates, follows the dependency graph to every program built from them, and says one of two things:

- **Scoped:** only some programs change. Their crates' tests, clippy on the changed crates, rustfmt, and the display scenarios that start those programs (read from each scenario's script).
- **Full:** the server, the toolkit every app shares (`vergence-ui`, `vergence-widgets`), the build, the test tools, or something it doesn't recognize changed. The whole workspace's tests and the whole display suite, on each development machine.

A change is done when it builds and passes its tests on Void Linux (x86-64). A change near the platform (FFI, system calls, ioctls, seccomp, GPU or display choice, `install.sh`, VDM) is also tested on Raspberry Pi OS (64-bit ARM). The development machines have Intel, AMD and NVIDIA (nouveau) graphics between them, so the GPU paths are covered by real drivers, not only by the CPU reference.

A release adds a full run on every development machine, the fuzz tests' long run, and a release candidate used as the daily desktop for at least a day before it is tagged.

## What it has caught

A few examples:

- **One pixel at 120%.** The first runs of the display suite found a picture drawn one pixel taller than the window it was shown in, at 120% only: rounding in single precision. No one had seen it on a real screen.
- **Owner-only files.** Run in fresh homes, the app check found that Settings wrote its wallpaper previews readable by every user on the machine (APP-20), and that Reader with no document open never came back where it was (APP-1). An older shared test home had hidden both.
- **Half an address chosen.** Ctrl+L in Navigate chose only part of the address: the field shows the site's name until it has the keyboard, and the selection made on focus kept the short text's length. Scenario 220 now types after Ctrl+L and checks that the whole address was replaced; it failed before the fix.

## What stays manual

Screens in memory cover what the server does with monitors; they can't stand in for the monitors themselves. These are still checked by a person:

- Real docking stations and KVM switches, and what their firmware reports on the way.
- Sleep and wake on real hardware.
- GPU driver hangs (`tools/gpu-report.sh` keeps the evidence before anything is restarted).
- Whether "the right size" is right to the eyes of the person in front of the screen.

The rest is automated, and a change that draws is not pushed until the suite has passed.
