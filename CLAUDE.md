# Working in this repository

Vergence is a Rust desktop: its own display server, native protocol, toolkit
and apps, developed and tested on Linux (Void on x86-64; Raspberry Pi OS on arm64,
from source; plain Debian and Ubuntu untested). FreeBSD is not tested now,
but its code paths stay: never write "Linux only".
Start here:

- **README.md**: what it is. **ARCHITECTURE.md**: the map of the code.
  **STATUS.md**: where things stand. **docs/Vergence-Whitepaper.md**: the
  design. **docs/borrowed-review.md**: every part not written here.
- **CONTRIBUTING.md**: building, running, testing, and the rules the code
  keeps: Rust throughout; our own parts unless borrowing is necessary and
  the maintainer agrees; the license; security; the bus grows by addition;
  comments that explain why (not who decided, or when: git keeps that);
  American spelling; rustfmt at width 120.

A maintainer's local notes, when present, are loaded from `CLAUDE.local.md`
(not in the repository).

## Building and testing

- `cargo test -q --workspace` on Linux (x86-64; arm64 too for changes near
  the platform: system calls, open flags, ioctls, seccomp, GPU choice);
  `cargo fmt --all -- --check` clean; clippy on the crates you touch. Build
  and test into a target directory of their own
  (`CARGO_TARGET_DIR=target-check`): a rebuilt target/release under a
  running session can break it.
- After a new crate, dependency or version, commit Cargo.lock.
- **What to test**: what a change reaches. `tools/lab/test-scope.py
  [--run] <host>` follows the crate graph from the changed files to the
  programs built from them: their tests and scenarios alone, or the full
  run when the server, the shared toolkit or the build changed.
- **The display suite** (`sh tools/display-suite/run.sh [scenario...]`):
  each scenario in a headless session of its own (`tools/vergence-headless`),
  never touching the session on the monitors. Before pushing anything that
  draws. `-j N` runs N at a time, each worker's session in a folder of its
  own (`VERGENCE_HEADLESS_DIR`); scenarios find their session's processes
  with `spgrep`/`spkill` (lib.sh), never by name alone. Never run another
  headless test in the same folder while it runs. Full runs use `-j 8`
  (about 4.5 min on a development machine, clean); `-j 16` is a stress run that finds a
  scenario's waits too short: fix the scenario, never back off. A scenario
  sets up what it needs (hints, ~/.zshrc, prefs) instead of counting on one
  run before it: the order changes run to run. `tools/app-check.sh -j N`
  likewise (folders -cK). Two runs at once on one machine, each from a
  checkout of its own: give one `VERGENCE_SUITE_SLOT=name` (its folders
  carry the name; a second run without one is refused). Logs and shots go to
  `~/.cache/vergence-lab/display-suite/`: look at the shots.
- **The display check** (`tools/lab/display-check.sh`) changes a live
  screen's scale for minutes: never on a screen someone is working at
  without asking; `--headless "<spec>"` instead.
- **Installing:** `cargo build --release`, then `sudo tools/install.sh`;
  a package on Void (packaging/void, docs/packaging.md). Restart the session
  (`vctl restart`) only when the server changed or the bus version moved.
- Nothing of the lab's in a home folder's top level: tools' output, scratch
  scripts, screenshots and logs go to `~/.cache/vergence-lab/<tool>/`.

## Driving a session

- `vctl` (tools/vctl) talks to a session's control socket in
  `$XDG_RUNTIME_DIR` (the server opens one with `VERGENCE_CONTROL=1`, or
  when `~/.config/vergence/control-socket` exists). `vctl shot` returns
  before the PNG is written: wait about 2 s. Window indices are the stacking
  order (they change on focus). `vctl tree` prints every native window's
  meaning tree.
- `vctl key` goes to the focused window, and a vctl-spawned window takes no
  focus: **never type into a session a person is using.** `vctl type` sends
  only small letters, digits, space and `- = , . ;`. vctl refuses while the
  screen is locked.
- The agent interface (`vagent --name Claude ...`, or `vergence-agent-mcp`)
  needs `XDG_RUNTIME_DIR` and `VERGENCE_BUS` (`vergence-bus-1`, the
  session's, in that folder); each app is asked of the
  person in a server-drawn dialog. A text area's value in the tree is cut at
  512 characters: read the whole of it with `vagent read <client> <window>
  <node>`. Terminals: `vagent terminal open`, then `vagent type|key`.
- Never start the login screen on a machine where someone is logged in (vdm
  refuses while a session is registered).
- Scripts use the checkout's tools/vctl, never an installed one, and name
  their session by `VCTL_SOCKET` (a test must never fall through to the
  session on the monitors).
- `VERGENCE_SOUND_OFF=pace` plays sound nowhere at the real rate: test
  sessions make no sound.
- **Tests never kill by name:** stop only what a test started (by pid or
  process group), with a throwaway HOME.

## GPU hangs: keep the evidence

A full-speed build or test run beside a live session can starve it or (seen
with FreeBSD's drm-kmod) hang the GPU: run the tests there as
`VERGENCE_NO_GPU=1 nice -n 20 tools/test-guard.sh 480 -- cargo test -q
--workspace -j 3` (the GPU tests skip). On any hang run `tools/gpu-report.sh [pid...]` before killing
or rebooting, and keep the report.

## Working with the maintainer

- Plans first: a plan with questions and leans; build after the answers.
  Changes that reach every app (the app menu, the look) are shown before
  and after and wait for a yes.
- No borrowing without asking first: what it is, why it is necessary, what
  our own would take.
- A wish is a feature for any user, not one machine's setup.
