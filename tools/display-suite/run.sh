#!/bin/sh
# The display suite, on the machine it tests (headless milestone 1, step 5).
# On your own machine (the lab runs it on a dev box with
# tools/lab/display-suite.sh <host>):
#
#   sh tools/display-suite/run.sh [scenario...]     # e.g. 04-hotplug-add
#
# Builds the server, the checker and the test pattern into target-check
# (never the build a session runs), then runs each scenario
# (tools/display-suite/NN-*.sh) in a headless session of its own: the
# session on the monitors is never touched. One line per scenario, PASS or
# FAIL, its checks below a failure; everything in
# ~/.cache/vergence-lab/display-suite/<time>/. Exit 1 if any failed.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export ROOT
TARGET=$ROOT/target-check/release
echo "building into target-check"
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-ui --example testpattern || exit 2
# The toolkit's web view beside widgets (web milestone 2, step 4).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vwebview || exit 2
# The toolkit's shared parts in one window (uniformity milestone 1).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" -p vergence-widgets --example vparts || exit 2
# Every program of the workspace, not a list: a headless session runs
# programs from here first on its PATH, and one left out stays as old as its
# last build (the terminal, two days and five bus versions behind, opened over
# Wayland in headless sessions).
CARGO_TARGET_DIR=$ROOT/target-check cargo build -q --release --manifest-path "$ROOT/Cargo.toml" --workspace --bins || exit 2
PATTERN=$TARGET/examples/testpattern
HARNESS=$TARGET/vergence-harness
BASE=${XDG_CACHE_HOME:-$HOME/.cache}/vergence-lab/display-suite/$(date +%Y%m%d-%H%M%S)
mkdir -p "$BASE"
# The test session's own place for sessions with no monitors (the same as
# vergence-headless gives its programs): vergence-remote run here must find
# the test session alone, not a real monitorless session the person left
# running (it looks in that place always).
export VERGENCE_MONITORLESS_DIR=$HOME/.cache/vergence-headless/monitorless
# Vergence Remote asks at the desk for a connection that did not come
# through SSH; the suite's sessions have no desk, so they let local ones in
# (honored only by sessions started without monitors).
export VERGENCE_REMOTE_LOCAL=allow

if [ $# -gt 0 ]; then
    list=$(for n in "$@"; do ls "$ROOT"/tools/display-suite/"$n"*.sh; done)
else
    # Every numbered scenario, in the order of their numbers (two digits or
    # more: with only two looked for, the hundredth was never run).
    list=$(ls "$ROOT"/tools/display-suite/[0-9][0-9]*-*.sh | sort -V)
fi
failed=0
total=0
for f in $list; do
    name=$(basename "$f" .sh)
    OUT=$BASE/$name
    mkdir -p "$OUT"
    total=$((total + 1))
    started=$(date +%s)
    # Each in a subshell: its own variables, its own headless session.
    (
        export ROOT TARGET PATTERN HARNESS OUT
        . "$ROOT/tools/display-suite/lib.sh"
        . "$f"
        scenario
        [ "$FAILS" -eq 0 ]
    ) >"$OUT/log.txt" 2>&1
    status=$?
    "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
    cp "$HOME/.cache/vergence-headless/server.log" "$OUT/server.log" 2>/dev/null
    took=$(($(date +%s) - started))
    if [ $status -eq 0 ]; then
        echo "PASS $name (${took}s)"
    else
        echo "FAIL $name (${took}s)"
        grep -E 'FAIL|error|Error' "$OUT/log.txt" | head -8 | sed 's/^/     /'
        failed=$((failed + 1))
    fi
done
echo "$((total - failed)) of $total scenarios passed; logs and shots in $BASE"
[ $failed -eq 0 ]
