# The size of the desktop in a session with no monitors, chosen for a computer
# in Remote Viewer: `vergence-remote --desktop=1280x720`. The session has that
# size at scale 1 whatever the viewer's window, its picture is never drawn
# larger (the viewer enlarges it), and a window resized does not change it;
# another size next time changes the running session; and with none chosen it is
# the window's again, at the viewer's scale. Its session as 29's: a throwaway
# HOME and runtime folder, stopped by its process group.
scenario() {
    base=$HEADLESS/desktop-size-test
    mrun=$base/run
    mhome=$base/home
    # Only the session this test started, by its process group (its
    # vergence-session is the group's leader: vergence-remote starts it with
    # setsid), never by name: a person's own session with no monitors runs
    # the same commands (one was killed so once).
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
    mkdir -p "$mhome/.config/vergence" "$base/sshrun"
    # The session starter: notes its pid (the group's), then the real one.
    # (Its comment for vergence-remote's check that it knows --monitorless.)
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    chmod 755 "$base/session.sh"
    printf '[remote]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    probe() {
        # XDG_RUNTIME_DIR as an SSH login's own (empty: no session there), so
        # the search never reaches the usual places, where the real session is.
        env -u WAYLAND_DISPLAY -u VERGENCE_BUS XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \
            VERGENCE_MONITORLESS_DIR="$mrun" \
            VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \
            VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" \
            "$TARGET/vergence-remote-probe" "$@" -- "$TARGET/vergence-remote" ${size:+--desktop=$size}
    }
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    log=$mhome/.local/state/vergence/server.log
    size=1280x720
    probe --size 2560x1440 --scale 2 --frames 2 --seconds 40 > "$OUT/first.txt" 2>&1
    check "$(yes_if "grep -q 'MEM-1: in memory.*1280x720.*scale 1.0000' '$log'")" "a session started at the size chosen, at scale 1"
    check "$(yes_if "grep -q 'probe: 2 frame(s), 1280x720 scale 1.000' '$OUT/first.txt'")" "its picture no larger than that, for a window twice as large"
    probe --size 2560x1440 --frames 2 --seconds 10 --script "wait 300; resize 1600 900; wait 1500" > "$OUT/resize.txt" 2>&1
    check "$(yes_if "! grep -q 'MEM-1: now' '$log'")" "a window resized does not change it"
    probe --size 640x360 --frames 1 --seconds 10 > "$OUT/small.txt" 2>&1
    check "$(yes_if "grep -q 'probe: 1 frame(s), 640x360 scale 0.500' '$OUT/small.txt'")" "a smaller window has a smaller picture"
    size=1920x1080
    probe --size 2560x1440 --frames 3 --seconds 10 > "$OUT/other.txt" 2>&1
    check "$(yes_if "grep -q 'MEM-1: now 1920x1080 (was 1280x720)' '$log' && grep -q ' 1920x1080 scale 1.000' '$OUT/other.txt'")" "another size chosen: the running session takes it"
    size=
    probe --size 1600x900 --scale 2 --frames 3 --seconds 10 > "$OUT/follow.txt" 2>&1
    check "$(yes_if "grep -q 'MEM-1: now 1600x900 (was 1920x1080)' '$log' && grep -q ' 1600x900 scale 2.000' '$OUT/follow.txt'")" "none chosen: the window's size again, at the viewer's scale"
    probe --size 1600x900 --frames 3 --seconds 10 --script "wait 300; resize 1280 800; wait 2000" > "$OUT/follows.txt" 2>&1
    check "$(yes_if "grep -q 'MEM-1: now 1280x800 (was 1600x900)' '$log'")" "and it follows the window"
    size=99999x1
    probe --size 1280x800 --frames 1 --seconds 10 > "$OUT/bad.txt" 2>&1
    check "$(yes_if "grep -q 'probe: 1 frame(s), 1280x800' '$OUT/bad.txt'")" "a size that is none is passed over"
    cp "$log" "$OUT/monitorless-server.log" 2>/dev/null
    stop_it
}
