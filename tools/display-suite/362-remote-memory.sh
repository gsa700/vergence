# Vergence Remote's desktop remembers across a log out, as one at a desk does:
# what was running starts again at the next connection, its window where it was,
# also when the viewer's window is another size by then. It keeps files of its
# own: the desk's list and places are neither read nor written. What was closed
# before the log out stays closed. Its session as 29's: a throwaway HOME and
# runtime folder, stopped by its process group.
scenario() {
    base=$HEADLESS/remote-memory-test
    mrun=$base/run
    mhome=$base/home
    pidfile=$base/session.pid
    ours() { [ -s "$pidfile" ] && pgrep -g "$(cat "$pidfile")" >/dev/null 2>&1; }
    stop_it() {
        if ours; then
            kill -- "-$(cat "$pidfile")" 2>/dev/null
            i=0; while ours && [ $i -lt 30 ]; do sleep 0.2; i=$((i + 1)); done
            ours && kill -9 -- "-$(cat "$pidfile")" 2>/dev/null
        fi
        rm -f "$pidfile"
    }
    stop_it
    rm -rf "$base"
    state=$mhome/.local/state/vergence
    config=$mhome/.config/vergence
    mkdir -p "$config" "$state" "$mhome/.local/share/applications" "$base/sshrun"
    cp "$ROOT/data/applications/vergence-calc.desktop" "$ROOT/data/applications/vergence-hardware.desktop" \
        "$mhome/.local/share/applications/" 2>/dev/null
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    chmod 755 "$base/session.sh"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$config/desktop.toml"
    # The desk's own, which Remote leaves alone: an app it must not start.
    printf 'running = ["vergence-edit"]\npending = false\nstrikes = 0\n' > "$state/session.toml"
    printf 'skip = ["nobody"]\n' > "$config/server-windows.toml"
    cp "$state/session.toml" "$base/desk-session"; cp "$config/server-windows.toml" "$base/desk-windows"
    probe() {
        env -u WAYLAND_DISPLAY -u VERGENCE_BUS XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \
            VERGENCE_MONITORLESS_DIR="$mrun" \
            VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \
            VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" \
            "$TARGET/vergence-remote-probe" "$@" -- "$TARGET/vergence-remote"
    }
    far() { VCTL_SOCKET=$mrun/vergence-control vctl "$@"; }
    line() { far windows 2>/dev/null | grep "\"$1\"" | head -1; }
    geo() { line "$1" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    shows() { i=0; while [ -z "$(line "$1")" ] && [ $i -lt 60 ]; do sleep 0.25; i=$((i + 1)); done; sleep 1; [ -n "$(line "$1")" ]; }
    log_out() {
        far action session.exit >/dev/null; sleep 0.7
        far key Return >/dev/null
        i=0; while ours && [ $i -lt 60 ]; do sleep 0.25; i=$((i + 1)); done
        ! ours
    }
    start() { far spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/$1" >/dev/null; shows "$1"; }

    probe --size 1600x900 --frames 1 --seconds 40 > "$OUT/first.txt" 2>&1
    sleep 4
    check "$(yes_if "[ -z \"\$(line vergence-edit)\" ]")" "what the desk had running is not started"
    check "$(yes_if "start vergence-calc")" "an app opened"
    far move "$(line vergence-calc | cut -d' ' -f1)" 700 200 >/dev/null; sleep 1.5
    was=$(geo vergence-calc)
    check "$(yes_if "grep -q 'vergence-calc' '$state/session-remote.toml'")" "it is on the list of what is running"
    check "$(yes_if "log_out")" "logged out"
    check "$(yes_if "grep -q 'vergence-calc' '$config/server-windows-remote.toml'")" "its place is kept"

    probe --size 1600x900 --frames 1 --seconds 40 > "$OUT/second.txt" 2>&1
    check "$(yes_if "shows vergence-calc")" "connected again: it is started"
    now=$(geo vergence-calc)
    # The log's times: the screen made, and what was running started.
    at() { grep -a "$1" "$mhome/.local/state/vergence/server.log" | tail -1 | grep -oE '[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:.]+Z' | head -1; }
    made=$(date -d "$(at 'MEM-1: in memory')" +%s%3N) began=$(date -d "$(at 'session: restored')" +%s%3N)
    check "$(yes_if "[ $((began - made)) -lt 1000 ]")" "without a wait ($((began - made)) ms after the screen)"
    check "$(yes_if "[ -n '$was' ] && [ '$now' = '$was' ]")" "where it was ($now, $was wanted)"
    check "$(yes_if "log_out")" "logged out again"

    # A viewer's window two pixels wider: a size not seen before.
    probe --size 1602x900 --frames 1 --seconds 40 > "$OUT/third.txt" 2>&1
    check "$(yes_if "shows vergence-calc")" "from a window of another size: it is started"
    # shellcheck disable=SC2046 # two windows' numbers
    set -- $was $(geo vergence-calc)
    near=no
    [ $# = 8 ] && [ $(($5 - $1)) -ge -3 ] && [ $(($5 - $1)) -le 3 ] && [ $(($6 - $2)) -ge -3 ] && [ $(($6 - $2)) -le 3 ] && near=yes
    check "$(yes_if "[ $near = yes ]")" "and where it was, in proportion ($*)"
    far focus "$(line vergence-calc | cut -d' ' -f1)" >/dev/null
    far key ctrl+w >/dev/null; sleep 2.5
    check "$(yes_if "log_out")" "closed, then logged out"
    probe --size 1600x900 --frames 1 --seconds 40 > "$OUT/fourth.txt" 2>&1
    sleep 6
    check "$(yes_if "far windows >/dev/null 2>&1 && [ -z \"\$(line vergence-calc)\" ]")" "what was closed stays closed"
    check "$(yes_if "cmp -s '$state/session.toml' '$base/desk-session' && cmp -s '$config/server-windows.toml' '$base/desk-windows'")" "the desk's own are as they were"
    cp "$state/server.log" "$OUT/remote-server.log" 2>/dev/null
    cp "$state/session-remote.toml" "$config/server-windows-remote.toml" "$OUT/" 2>/dev/null
    stop_it
}
