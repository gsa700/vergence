#!/bin/sh
# The fuzz tests' long run (hostile input milestone 1, step 4): every crate
# whose tests read FUZZ_ITERS, in release, with many more tries than an
# ordinary `cargo test`. Overnight on a dev box before each release, not on
# every change; tools/lab/fuzz-long.sh <host> runs it there from the machine
# that holds the git copy.
#
#   sh tools/fuzz-long.sh [-n ITERS] [-H HELPER_ITERS] [-t MINUTES] [crate...]
#
# -n: FUZZ_ITERS, the tries of each in-process test (default 2,000,000);
# -H: FUZZ_HELPER_ITERS, the files sent through a helper process each
#     (default 3,000); -t: the most minutes one crate may take before it is
#     stopped and counted as failed (default 120: a loop is a failure too).
#     With no crate named, every crate with fuzz tests.
#
# Builds into target-check (never the build a session runs), the crates'
# helpers first: a test that sends files through a helper (decode's, the
# archive's) finds it beside the test binary and skips without a word when
# it is not built. Niced, so the box stays usable.
#
# A crate that fails is run again with FUZZ_KEEP set: the runs are the same
# for their seed, and each test then writes every input to a file before it
# tries it (vergence_fuzz::trying), so the input it ended on is kept even
# when it ended in an abort or a loop. They are left in the run's folder,
# keep/<crate>/<test>.bin; the fix adds the one that broke something to the
# crate's test data with a test that replays it.
#
# Everything goes to ~/.cache/vergence-lab/fuzz-long/<time>/: a log a
# crate, summary.txt. Exit 1 if any crate failed.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
iters=2000000
helper_iters=3000
minutes=120
while getopts n:H:t: o; do
    case $o in
    n) iters=$OPTARG ;;
    H) helper_iters=$OPTARG ;;
    t) minutes=$OPTARG ;;
    *) sed -n '9,16p' "$0" >&2; exit 2 ;;
    esac
done
shift $((OPTIND - 1))

if [ $# -gt 0 ]; then
    crates="$*"
else
    # Every crate whose code reads FUZZ_ITERS, itself or through the shared
    # crate, which is left out.
    crates=$(grep -rlE --include='*.rs' 'FUZZ_ITERS|vergence_fuzz::iters' "$root/crates" | sed "s|$root/crates/||; s|/.*||" | sort -u | grep -vx vergence-fuzz)
fi

run=${XDG_CACHE_HOME:-$HOME/.cache}/vergence-lab/fuzz-long/$(date +%Y%m%d-%H%M%S)
mkdir -p "$run"
export CARGO_TARGET_DIR="$root/target-check"
echo "fuzz-long: FUZZ_ITERS=$iters FUZZ_HELPER_ITERS=$helper_iters, at most $minutes min a crate; in $run"

# The helpers, in the profile the tests run in.
with_bins=""
for c in $crates; do
    if [ -d "$root/crates/$c/src/bin" ] || grep -q '^\[\[bin\]\]' "$root/crates/$c/Cargo.toml"; then
        with_bins="$with_bins -p $c"
    fi
done
if [ -n "$with_bins" ]; then
    # shellcheck disable=SC2086 # one word a crate
    nice -n 10 cargo build -q --release --manifest-path "$root/Cargo.toml" --bins $with_bins > "$run/build.log" 2>&1 || {
        echo "fuzz-long: the helpers did not build (build.log)"
        exit 2
    }
fi

failed=0
: > "$run/summary.txt"
for c in $crates; do
    start=$(date +%s)
    FUZZ_ITERS=$iters FUZZ_HELPER_ITERS=$helper_iters timeout --signal=KILL "${minutes}m" \
        nice -n 10 cargo test -q --release --manifest-path "$root/Cargo.toml" -p "$c" > "$run/$c.log" 2>&1
    rc=$?
    took=$(($(date +%s) - start))
    if [ $rc -eq 0 ]; then
        line="PASS $c (${took}s)"
    else
        failed=1
        why="exit $rc"
        [ $rc -eq 137 ] && why="stopped after $minutes min"
        grep -q "memory allocation of" "$run/$c.log" && why="memory refused (an abort)"
        line="FAIL $c (${took}s, $why)"
        # Again with every input kept, to the same point: the last one each
        # test wrote is the one it ended on.
        mkdir -p "$run/keep/$c"
        FUZZ_KEEP="$run/keep/$c" FUZZ_ITERS=$iters FUZZ_HELPER_ITERS=$helper_iters timeout --signal=KILL "${minutes}m" \
            nice -n 10 cargo test -q --release --manifest-path "$root/Cargo.toml" -p "$c" > "$run/$c.keep.log" 2>&1
        kept=$(ls "$run/keep/$c" 2>/dev/null | tr '\n' ' ')
        [ -n "$kept" ] && line="$line; inputs kept: keep/$c/ ($kept)"
    fi
    echo "$line" | tee -a "$run/summary.txt"
    [ $rc -ne 0 ] && grep -E "panicked at|memory allocation of|^---- " "$run/$c.log" | head -4 | sed 's/^/    /' | tee -a "$run/summary.txt"
done
echo "fuzz-long: $(grep -c '^PASS' "$run/summary.txt") passed, $(grep -c '^FAIL' "$run/summary.txt") failed; $run/summary.txt"
exit $failed
