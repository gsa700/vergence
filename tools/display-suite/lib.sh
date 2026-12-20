# Helpers for the display suite's scenarios (headless milestone 1, step 5).
# Sourced by tools/display-suite/run.sh before each scenario; POSIX sh.
# Everything talks to the scenario's own headless session (VCTL_SOCKET),
# through the checkout's vctl.

vctl() { sh "$ROOT/tools/vctl" "$@"; }

# This scenario's session's folder (run.sh gives each worker its own, so
# scenarios run side by side), and the throwaway HOME in it.
HEADLESS=${VERGENCE_HEADLESS_DIR:-$HOME/.cache/vergence-headless}
HEADLESS_HOME=$HEADLESS/home
export VERGENCE_HEADLESS_DIR=$HEADLESS
# Terminal's user keeper (Keep shells running after logging out) has its
# folder in this session's folder, not /tmp: the one in /tmp serves every
# session of the user on the machine, so a scenario's (92) would take the
# Terminals of another worker's scenario (87), and the keeper of the person
# at the machine would take every scenario's.
export VERGENCE_TERM_KEEPER_TMPDIR=$HEADLESS/tmp
mkdir -p "$VERGENCE_TERM_KEEPER_TMPDIR"
# A recording's sound in a test session is the helper's tones, never a real
# microphone or what the machine plays.
export VERGENCE_RECORD_TEST_SOUND=1
# WebKit's library, for the scenarios that need it: a lab build named by
# VERGENCE_WEBKIT_LIB, else where the system keeps it (/usr/lib on some
# systems, /usr/lib64 or a multiarch folder on others); empty where it is not
# installed.
WEBKIT_LIB=${VERGENCE_WEBKIT_LIB:-}
if [ -z "$WEBKIT_LIB" ]; then
    for d in /usr/lib /usr/lib64 /usr/lib/*-linux-gnu /usr/local/lib /usr/local/lib64; do
        if [ -e "$d/libWPEWebKit-2.0.so.1" ]; then
            WEBKIT_LIB=$d/libWPEWebKit-2.0.so.1
            break
        fi
    done
fi

# Processes of this scenario's session alone, found as pgrep finds them
# (spgrep -x name, spgrep -f pattern): another worker's session runs the
# same programs. Its runtime directory in their environment tells them.
# True if any. spkill stops those (by pid: never another session's).
spgrep() {
    found=1
    for p in $(pgrep "$@"); do
        if [ -r "/proc/$p/environ" ]; then
            tr '\0' '\n' <"/proc/$p/environ" 2>/dev/null
        else
            procstat -e "$p" 2>/dev/null | tr ' ' '\n'
        fi | grep -qx "XDG_RUNTIME_DIR=$HEADLESS/run" && { echo "$p"; found=0; }
    done
    return $found
}
spkill() { for p in $(spgrep "$@"); do kill "$p" 2>/dev/null; done; }
# spkill, then waits (10 s at most) until each is gone by its pid: a process
# that is exiting stops matching spgrep (its environment reads empty once its
# memory is freed) while it still holds its sockets, so a program started
# then could still reach it and lose it a moment later.
spstop() {
    pids=$(spgrep "$@")
    for p in $pids; do kill "$p" 2>/dev/null; done
    for p in $pids; do
        i=0; while kill -0 "$p" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    done
}

# A free TCP port on this machine, for a scenario's own server.
free_port() { python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'; }

# Start this scenario's session with its screens ("WxH MMxMM@HZ" each).
headless() {
    "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
    n=$#
    for s in "$@"; do set -- "$@" --screen "$s"; done
    shift "$n"
    # Vergence Remote is off by default (Privacy > Remote): on for the suite,
    # whatever an earlier scenario left in the throwaway profile.
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    grep -q '^\[remote\]' "$cfg" 2>/dev/null || printf '\n[remote]\nenabled = true\n' >> "$cfg"
    # The tables a setting is most often written into are in the file already,
    # as they are in a person's who has used the desktop a while: a change is
    # then made to a table that is there, not only to one that is added.
    for table in appearance files network sound terminal wallpaper; do
        grep -q "^\\[$table\\]" "$cfg" 2>/dev/null || printf '\n[%s]\n' "$table" >> "$cfg"
    done
    # The Wayland layer off, as our own apps need it: a scenario that starts a
    # program of another desktop sets WAYLAND=on before this (130). The table
    # is written anew each time, whatever an earlier scenario left.
    sed -i '/^\[wayland\]/,/^enabled/d' "$cfg"
    printf '\n[wayland]\nenabled = %s\n' "$([ "${WAYLAND:-off}" = on ] && echo true || echo false)" >> "$cfg"
    home=$HEADLESS_HOME
    # An empty ~/.zshrc, not none: zsh greets a home without one with its
    # setup menu, which takes what a scenario types into a Terminal. 34 and 85
    # leave one; a worker's new folder has none yet.
    [ -e "$home/.zshrc" ] || : > "$home/.zshrc"
    # Protection off, its lists and filters gone, whatever an earlier scenario
    # left: a web view must never start fetching the real lists in a test.
    rm -rf "$home/.config/vergence/protection" "$home/.config/vergence/protection-filters" \
        "$home/.local/share/vergence/web/lists" "$home/.local/share/vergence/web/filters"
    # Navigate's pages at 100%: a zoom is kept per site (file: pages all one
    # site), and one an earlier scenario left (62, 136 zoom) moves every
    # place a scenario clicks on a page.
    rm -f "$home/.local/state/vergence/navigate-zoom"
    VERGENCE_SERVER="$TARGET/vergence-server" "$ROOT/tools/vergence-headless" start "$@" >/dev/null || return 1
    eval "$("$ROOT/tools/vergence-headless" env)"
    SHOTS=$HEADLESS_HOME/.cache/vergence-lab/shots
    mkdir -p "$SHOTS"
}

# Checks: each prints a line; any failure makes the scenario fail.
FAILS=0
check() { # check <0|1 (1 = ok)> <what>
    if [ "$1" = 1 ]; then echo "  ok   $2"; else echo "  FAIL $2"; FAILS=$((FAILS + 1)); fi
}
yes_if() { if eval "$1"; then echo 1; else echo 0; fi; }
# near <a> <b> <tolerance>: floats within tolerance.
near() { awk -v a="$1" -v b="$2" -v t="$3" 'BEGIN { d = a - b; if (d < 0) d = -d; exit !(d <= t) }'; }

# A screen's line in `vctl screen`; its x, y, width, height in points; its scale.
screen_line() { vctl screen | grep "^$1 "; }
screen_geo() { screen_line "$1" | sed -E 's/.* ([0-9]+)x([0-9]+) pt at (-?[0-9]+),(-?[0-9]+) scale.*/\3 \4 \1 \2/'; }
screen_scale() { screen_line "$1" | sed -E 's/.* scale ([0-9.]+).*/\1/'; }

# A window by its title: its line in `vctl windows`, index, place and size
# in points, and a field such as scale= or text= or bar-h=.
win_line() { vctl windows | grep "\"$1\" \"" | head -1; }
win_index() { win_line "$1" | cut -d' ' -f1; }
win_geo() { win_line "$1" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
win_field() { win_line "$1" | sed -E "s/.* $2=([^ ]+).*/\\1/"; }
win_on() { win_line "$1" | sed -E 's/.* on \["([^"]+)".*/\1/'; }

# Open the test pattern (vergence-ui's example) titled $1, extra arguments
# after; wait for its window.
pattern() {
    title=$1
    shift
    vctl spawn "$PATTERN --title $title $*" >/dev/null
    i=0
    while [ -z "$(win_line "$title")" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.5
    [ -n "$(win_line "$title")" ]
}

move() { # move <title> <x> <y>
    vctl move "$(win_index "$1")" "$2" "$3" >/dev/null
    sleep 0.6
}

# A shot of a screen, copied to $OUT/<name>.png; prints the path.
shot() { # shot <screen> <name>
    rm -f "$SHOTS/$1.png"
    vctl shot >/dev/null
    i=0
    while [ ! -s "$SHOTS/$1.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.3
    cp "$SHOTS/$1.png" "$OUT/$2.png"
    echo "$OUT/$2.png"
}

# A window's own picture (vctl picture), copied to $OUT/<name>.png.
picture() { # picture <title> <name>
    idx=$(win_index "$1")
    rm -f "$SHOTS/window-$idx.png"
    vctl picture "$idx" >/dev/null
    i=0
    while [ ! -s "$SHOTS/window-$idx.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.3
    cp "$SHOTS/window-$idx.png" "$OUT/$2.png"
    echo "$OUT/$2.png"
}

# Is a window wholly inside a screen? inside <title> <screen>
inside() {
    set -- $(win_geo "$1") $(screen_geo "$2")
    [ "$1" -ge "$5" ] && [ "$2" -ge "$6" ] && [ $(($1 + $3)) -le $(($5 + $7)) ] && [ $(($2 + $4)) -le $(($6 + $8)) ]
}

# For the faults-* scenarios (hostile input milestone 1, B3), run inside a
# fault place ($FAULTS: full/, readonly/, gone/, control; tools/fault-place.sh).
# FAULTLIB: vergence-faults, loaded into an app as `env LD_PRELOAD=$FAULTLIB
# VERGENCE_FAULTS='<prefix>=<effect>' program` (crates/vergence-faults).
FAULTLIB=${TARGET:-}/libvergence_faults.so
# responds <app>: whether the app answers the server's "are you alive?"
# (Force Quit's "not responding"): asked, then asked again past the server's
# three seconds, so a window whose thread is held shows as it is.
responds() {
    vctl running >/dev/null
    sleep 3.5
    vctl running > "$OUT/running.txt" 2>&1
    grep "$1" "$OUT/running.txt" | grep -q "$(printf '\t')responding"
}
# app_tree <app>: the meaning tree of that app's windows alone.
app_tree() { vctl tree | awk -v a="$1" '/^window / { on = index($0, a) > 0 } on'; }
# says <app> <pattern>: whether one of its windows shows words matching the
# pattern (grep -E, any case): a failure said where the person is (APP-30).
says() { app_tree "$1" | grep -qiE "$2"; }
# wait_for <seconds> <command...>: until the command is true, or the time is up.
# True as soon as it is true once: it is not asked again after that (asked a
# second time, something true only in passing, an old title still up, was
# taken for a failure with no wait at all).
wait_for() {
    t=$(($1 * 10))
    shift
    i=0
    while [ $i -lt $t ]; do
        "$@" && return 0
        sleep 0.1
        i=$((i + 1))
    done
    "$@"
}
# unplug: the drive at $FAULTS/gone pulled, now: its folder empties (the
# fault place unmounts it), and a file already open there fails with EIO in
# an app started with `env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$FAULTS/gone=gone:$FAULTS/pulled`
# (an unmount alone leaves open files readable; a pulled stick does not).
unplug() { : > "$FAULTS/pulled"; echo unplug > "$FAULTS/control"; sleep 0.5; }
# win_up <app>: whether one of the app's windows is shown.
win_up() { vctl windows | grep -q "\"$1\""; }
# not <command...>: the command's answer turned round (for wait_for).
not() { ! "$@"; }

# For the budget scenarios (perception milestone 1, step 2): vctl latency's
# figures. latency_of <app> <kind> <count|p50|p95|worst|guessed>, from the
# report in $OUT/latency.txt (`vctl latency > "$OUT/latency.txt"` first);
# empty if that app and kind were not timed.
latency_of() {
    awk -v a="$1" -v k="$2" -v f="$3" '$1 == a && $2 == k {
        i = (f == "count") ? 3 : (f == "p50") ? 4 : (f == "p95") ? 5 : (f == "worst") ? 6 : 7
        print $i; exit }' "$OUT/latency.txt"
}
# missed_of <app>: frames it missed while moving (0 if none were).
missed_of() { sed -n "s/^frames missed while moving: $1 //p" "$OUT/latency.txt" | grep . || echo 0; }
# below <value> <limit>: whether a number is at most the limit.
below() { awk -v v="$1" -v l="$2" 'BEGIN { exit !(v != "" && v + 0 <= l + 0) }'; }
# app_geo <app>: x y w h of its first window, by its app name.
app_geo() {
    vctl windows | grep "\"$1\"" | head -1 |
        sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'
}
app_index() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
