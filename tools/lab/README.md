# tools/lab: the project's own lab

Scripts for the machines this project is developed on, not for building or
running Vergence elsewhere. They assume the lab's way of working: the git
copy on one machine (a Mac with no Rust), the builds and tests on dev boxes
reached over ssh by name. CLAUDE.md describes
those machines.

- `sync.sh [host]`: copy the working tree to a dev box (~/src/vergence);
  refused when the box holds a git checkout of its own there.
- `display-suite.sh <host> [scenario...]`: the display suite on a dev box.
  On your own machine: `tools/display-suite/run.sh`.
- `display-check.sh <host> <screen> [scale...]`: the display check on a dev
  box. On your own machine: `tools/display-check.sh`.
- `fuzz-long.sh <host> [-n N] [-H N] [-t MIN] [crate...]`: the fuzz tests'
  long run on a dev box, detached (hours; before each release). On your own
  machine: `tools/fuzz-long.sh`.
- `erase-vm/run.py VDM EXAMPLE`: erases made-up USB drives and a memory card
  with the real vdm, as root in a virtual machine (in use, swapped, read-only,
  encrypted, failing, pulled out halfway, and asked for through the prompt).
  After any change to vdm's disks code.
- `keys-vm/run.py VDM KEYS EXAMPLE`: the saved passwords' service with the real
  vdm and PAM, as root in a virtual machine (logins, locks, sleep, vdm
  restarted, the service stopped or killed). After any change to vdm's checks,
  its sessions, or vergence-keys.
- `keys-vm/cuts.py EXAMPLE [TIMES] [btrfs|ext4]`: the power cut in the middle of
  saving the passwords, over and over, in a virtual machine whose drive loses
  what was not flushed. After any change to how the store is written.
- `fetch-gpu-reports.sh [host...]`: copy the boxes' GPU hang reports
  (`tools/gpu-report.sh`) off them.
- `ups-tile`, `vtile-demo`, `autostart.desktop`: dock tiles fed by scripts
  (the rack's UPS over NUT), installed by tools/install.sh as examples.
- From earlier phases, kept for reference: `sizebox/` and `xtest.sh` (window
  sizes across toolkits, phase 1), `vterm-stress/` (the terminal's stress
  runs), `start-xfce`, `install-session.sh`, `run-server-drm.sh` (ways the
  server was started before the session and login screen existed).
