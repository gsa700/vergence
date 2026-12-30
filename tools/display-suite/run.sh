#!/bin/sh
# The display suite, on the machine it tests (headless milestone 1, step 5).
# On your own machine (the lab runs it on a dev box with
# tools/lab/display-suite.sh <host>):
#
#   sh tools/display-suite/run.sh [-j N] [scenario...]     # e.g. 04-hotplug-add
#
# -j N: N scenarios at a time, each worker with a headless session of its own
# (its own folder, ~/.cache/vergence-headless-wK), the longest first by the
# last run's times; one at a time in ~/.cache/vergence-headless by default.
#
# VERGENCE_SUITE_SLOT=name (letters and digits): a run beside another on the
# same machine, each from a checkout of its own (two changes tested at once).
# Its sessions' folders, its results folder and the one thing a scenario
# makes machine-wide (17's disk image) carry the name, so neither run meets
# the other's. Two runs with the same name, or both with none, would stop
# each other's sessions: the second is refused. To keep each run's timing its
# own, give each its own processors (taskset -c 0-7 sh tools/... -j 8).
#
# Builds the server, the checker and the test pattern into target-check
# (never the build a session runs), then runs each scenario
# (tools/display-suite/NN-*.sh) in a headless session of its own: the
# session on the monitors is never touched. One line per scenario, PASS or
# FAIL, its checks below a failure; everything in
# ~/.cache/vergence-lab/display-suite/<time>/. Exit 1 if any failed.
set -u
JOBS=${VERGENCE_SUITE_JOBS:-1}
if [ "${1:-}" = "-j" ]; then
    JOBS=${2:-1}
    shift 2
fi
case "$JOBS" in '' | *[!0-9]* | 0) echo "run.sh: -j takes a number" >&2; exit 2 ;; esac
SLOT=${VERGENCE_SUITE_SLOT:-}
case "$SLOT" in *[!A-Za-z0-9]*) echo "run.sh: VERGENCE_SUITE_SLOT takes letters and digits" >&2; exit 2 ;; esac
export VERGENCE_SUITE_SLOT="$SLOT"
# Where this run's sessions live: the worker folders are this with -wK.
SESSIONS=$HOME/.cache/vergence-headless${SLOT:+-$SLOT}
# One run at a time in these folders: each scenario begins by stopping the
# session in its worker's folder, which would be the other run's. mkdir is the
# claim; one left by a run that was killed is taken over.
LOCK=$SESSIONS.suite
if ! mkdir "$LOCK" 2>/dev/null; then
    other=$(cat "$LOCK/pid" 2>/dev/null)
    if [ -n "$other" ] && kill -0 "$other" 2>/dev/null; then
        echo "run.sh: another run (pid $other) has these sessions; give this one a name: VERGENCE_SUITE_SLOT=b" >&2
        exit 2
    fi
fi
echo $$ >"$LOCK/pid"
trap 'rm -rf "$LOCK"' EXIT
trap 'exit 130' INT TERM
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export ROOT
TARGET=$ROOT/target-check/release
echo "building into target-check"
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-ui --example testpattern || exit 2
# What a sound server plays, summed up (Remote's sound: 337).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-sound --example heard || exit 2
# A window that copies and pastes files (338-remote-clipboard).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-ui --example clip || exit 2
# The toolkit's web view beside widgets (web milestone 2, step 4).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vwebview || exit 2
# The toolkit's shared parts in one window (uniformity milestone 1).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vparts || exit 2
# The Passwords window over a stand-in for its service (372-passwords-window).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-passwords --example passwords-stand-in || exit 2
# Markdown drawn by the toolkit's document view (206-markdown-view).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vmarkdown || exit 2
# The toolkit's part chooser by itself (134-part-chooser).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vchooser || exit 2
# A program sharing the screen through the portal, and a PipeWire video
# reader (146-screencast).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-dbus --example portal-cast || exit 2
# Holds over D-Bus, as other desktops' programs ask (199-screen-hold).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-dbus --example hold || exit 2
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-screencast --example pw-watch || exit 2
# Every program of the workspace, not a list: a headless session runs
# programs from here first on its PATH, and one left out stays as old as its
# last build (the terminal, two days and five bus versions behind, opened over
# Wayland in headless sessions).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" --workspace --bins || exit 2
# The fault library the faults-* scenarios load into an app (vergence-faults:
# a library, which --bins leaves out).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-faults --lib || exit 2
# Navigate's web process extension (Protection's address table; a library
# too): without it the page processes weigh every list in WebKit's own
# rules, and Protection is tested as it no longer ships.
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-web-extension --lib || exit 2
PATTERN=$TARGET/examples/testpattern
HARNESS=$TARGET/vergence-harness
BASE=${XDG_CACHE_HOME:-$HOME/.cache}/vergence-lab/display-suite/$(date +%Y%m%d-%H%M%S)${SLOT:+-$SLOT}
mkdir -p "$BASE"
# Vergence Remote asks at the desk for a connection that did not come
# through SSH; the suite's sessions have no desk, so they let local ones in
# (honored only by sessions started without monitors).
export VERGENCE_REMOTE_LOCAL=allow

if [ $# -gt 0 ]; then
    list=$(for n in "$@"; do ls "$ROOT"/tools/display-suite/"$n"*.sh; done)
else
    # Every numbered scenario, in the order of their numbers (two digits or
    # more: with only two looked for, the hundredth was never run).
    # The numbered scenarios, then the machine going wrong (faults-*).
    list=$(ls "$ROOT"/tools/display-suite/[0-9][0-9]*-*.sh | sort -V; ls "$ROOT"/tools/display-suite/faults-*.sh)
fi
# The longest first, by the last run's times, so the workers end together.
last=$(ls -dt "$BASE"/../*/times.txt 2>/dev/null | head -1)
if [ "$JOBS" -gt 1 ] && [ -n "$last" ]; then
    list=$(for f in $list; do
        t=$(awk -v n="$(basename "$f" .sh)" '$1 == n { print $2 }' "$last")
        echo "${t:-999} $f"
    done | sort -rn -k1,1 | cut -d' ' -f2)
fi
mkdir -p "$BASE/.claimed"

# One scenario in a headless session of its own: PASS or FAIL, and its time.
one() { # one <file> <session folder>
    f=$1
    name=$(basename "$f" .sh)
    OUT=$BASE/$name
    mkdir -p "$OUT"
    started=$(date +%s)
    # Each app as at a first login: where each one left off in an earlier
    # scenario of this worker is forgotten (its windows, tabs, documents and
    # drafts). Kept, Terminal brought back an earlier scenario's window
    # beside its own (31's measure then fell on the wrong one), and Edit an
    # earlier scenario's unsaved typing. A scenario that checks coming back
    # makes what it comes back to itself.
    st="$2/home/.local/state/vergence"
    rm -rf "$st/terminal-windows" "$st/edit" "$st/closeup-session" "$st/files-session" "$st/reader-session" \
        "$st/reader-places" "$st"/navigate-tabs* "$st/player-session" "$st/settings-windows.toml" \
        "$st/settings-page" "$st"/navigate-zoom.*.part
    case $name in
    faults-*)
        # The machine going wrong under an app (hostile input milestone 1,
        # B3): the whole scenario, its session and the app, inside a fault
        # place (tools/fault-place.sh): $FAULTS/full a full disk,
        # $FAULTS/readonly read-only, $FAULTS/gone a drive the scenario can
        # pull. Its prepare(), if it has one, runs first, outside, to put
        # files where the scenario will find them read-only. In the full run
        # since all passed (2026-12-14); alone: `run.sh faults-`.
        FAULTS=$OUT/place
        rm -rf "$FAULTS"
        mkdir -p "$FAULTS/full" "$FAULTS/readonly" "$FAULTS/gone"
        (
            export ROOT TARGET PATTERN HARNESS OUT FAULTS
            export VERGENCE_HEADLESS_DIR="$2"
            export VERGENCE_MONITORLESS_DIR="$2/monitorless"
            . "$ROOT/tools/display-suite/lib.sh"
            . "$f"
            if command -v prepare >/dev/null; then prepare; fi
            # shellcheck disable=SC2016 # expanded by the inner shell
            sh "$ROOT/tools/fault-place.sh" "$FAULTS" -- sh -c '
                . "$ROOT/tools/display-suite/lib.sh"
                . "$1"
                scenario
                [ "$FAILS" -eq 0 ]
            ' faults "$f"
        ) >"$OUT/log.txt" 2>&1
        status=$?
        ;;
    *)
        # Each in a subshell: its own variables, its own headless session.
        (
            export ROOT TARGET PATTERN HARNESS OUT
            export VERGENCE_HEADLESS_DIR="$2"
            # The session's own place for sessions with no monitors (as
            # vergence-headless gives its programs): vergence-remote run here
            # must find this session alone, not another worker's or a real
            # monitorless session the person left running.
            export VERGENCE_MONITORLESS_DIR="$2/monitorless"
            . "$ROOT/tools/display-suite/lib.sh"
            . "$f"
            scenario
            [ "$FAILS" -eq 0 ]
        ) >"$OUT/log.txt" 2>&1
        status=$?
        ;;
    esac
    VERGENCE_HEADLESS_DIR="$2" "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
    cp "$2/server.log" "$OUT/server.log" 2>/dev/null
    took=$(($(date +%s) - started))
    echo "$name $took $status" >>"$BASE/times.txt"
    if [ $status -eq 0 ]; then
        echo "PASS $name (${took}s)"
    else
        echo "FAIL $name (${took}s)"
        grep -E 'FAIL|error|Error' "$OUT/log.txt" | head -8 | sed 's/^/     /'
    fi
}

# A worker takes the next scenario no other has claimed (mkdir is the claim:
# it succeeds for one only) till none are left. Each scenario's lines are
# printed together, so workers' lines never interleave within one.
worker() { # worker <session folder>
    for f in $list; do
        mkdir "$BASE/.claimed/$(basename "$f" .sh)" 2>/dev/null || continue
        out=$(one "$f" "$1")
        echo "$out"
    done
}

if [ "$JOBS" -eq 1 ]; then
    worker "${VERGENCE_HEADLESS_DIR:-$SESSIONS}"
else
    k=1
    while [ $k -le "$JOBS" ]; do
        worker "$SESSIONS-w$k" &
        k=$((k + 1))
    done
    wait
fi
rm -rf "$BASE/.claimed"
total=$(wc -l <"$BASE/times.txt" 2>/dev/null || echo 0)
failed=$(awk '$3 != 0' "$BASE/times.txt" 2>/dev/null | wc -l)
total=$((total + 0))
failed=$((failed + 0))
echo "$((total - failed)) of $total scenarios passed; logs and shots in $BASE"
[ $failed -eq 0 ]
