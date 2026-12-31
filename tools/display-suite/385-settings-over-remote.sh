# In a session made for Remote, with no monitor, the time zone and the keyboard
# layout cannot be changed: vdm asks at the computer's own screen. Settings says
# so on the pages, and its buttons are off. Its session as 362's: a throwaway
# HOME and runtime folder, stopped by its process group.
scenario() {
    base=$HEADLESS/settings-remote-test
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
    mkdir -p "$mhome/.config/vergence" "$base/sshrun"
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    chmod 755 "$base/session.sh"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    env -u WAYLAND_DISPLAY -u VERGENCE_BUS XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \
        VERGENCE_MONITORLESS_DIR="$mrun" \
        VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \
        VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" \
        "$TARGET/vergence-remote-probe" --size 1600x900 --frames 1 --seconds 40 -- "$TARGET/vergence-remote" \
        > "$OUT/probe.txt" 2>&1
    far() { VCTL_SOCKET=$mrun/vergence-control vctl "$@"; }
    has() { i=0; while ! far tree 2>/dev/null | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; far tree | grep -q "$1"; }
    says='only be changed at the computer itself, not over Remote'
    page() { # its name, the button on it
        far spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-settings --page '$1'" >/dev/null
        check "$(yes_if "has 'button \"$2\"'")" "$1: the page is there"
        check "$(yes_if "has '$says'")" "$1: it says where this is changed"
        check "$(yes_if "far tree | grep 'button \"$2\"' | grep -qF '[off]'")" "$1: the button is off"
        far tree > "$OUT/$1.txt"
        far shot >/dev/null; sleep 2
        cp "$mhome/.cache/vergence-lab/shots/MEM-1.png" "$OUT/$1.png"
    }
    page 'date & time' "Change the time zone"
    page keyboard "Change the keyboard layout"
    stop_it
    check "$(yes_if "! ours")" "stopped"
}
