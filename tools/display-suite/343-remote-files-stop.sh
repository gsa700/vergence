# A copy of files under way through the Remote window (remote files milestone 1,
# step 4): a line over the picture says how far it is, with Stop; closing the
# window asks first; stopped, nothing half copied is left. The connections for
# files are slowed here, or there would be nothing to stop. The far session as
# 338's.
scenario() {
    base=$HEADLESS/stop-test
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
    mkdir -p "$mhome/.config/vergence" "$base/sshrun" "$base/bin"
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    # ssh ... -- HOST vergence-remote [--desktop=WxH]: that command, here, in
    # an environment as a login's own.
    cat > "$base/bin/ssh" <<EOF
#!/bin/sh
while [ "\$1" != -- ]; do shift; done
shift 3
exec env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \\
    VERGENCE_MONITORLESS_DIR="$mrun" VERGENCE_REMOTE_LOCAL=allow \\
    VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \\
    VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" "$TARGET/vergence-remote" "\$@"
EOF
    chmod 755 "$base/session.sh" "$base/bin/ssh"
    far() { VCTL_SOCKET=$mrun/vergence-control vctl "$@"; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # A program by its process id, for the test to end just that one.
    printf '#!/bin/sh\necho $$ >"$1"; shift\nexec "$@"\n' >"$base/as.sh"
    chmod 755 "$base/as.sh"
    end() { [ -s "$base/$1.pid" ] && kill "$(cat "$base/$1.pid")" 2>/dev/null; rm -f "$base/$1.pid"; sleep 0.5; }
    kept=$HEADLESS_HOME/.config/vergence
    mkdir -p "$kept"
    echo far >"$kept/remote-machines"
    rm -f "$kept/remote-clipboard"
    near() { vctl "$@"; }
    index() { "$1" windows | grep "\"$2\"" | head -1 | cut -d' ' -f1; }
    there() { i=0; while ! [ -n "$(index "$1" "$2")" ] && [ $i -lt 80 ]; do sleep 0.25; i=$((i + 1)); done; }
    viewer() {
        vctl spawn "env PATH=$base/bin:$PATH $base/as.sh $base/viewer.pid $TARGET/vergence-remote-viewer ${1:-far}" >/dev/null
        there near vergence-remote-viewer
    }
    # To a window here (through the viewer, to the one there).
    go() { near focus "$(index near "$1")" >/dev/null; sleep 0.5; }
    # until SECONDS COMMAND: whether it came true in time.
    until_() { n=$(($1 * 10)); shift; while [ $n -gt 0 ]; do eval "$*" >/dev/null 2>&1 && return 0; sleep 0.1; n=$((n - 1)); done; return 1; }
    log=$base/ssh.log
    # The files' connections: about 600 kB a second, each process noted.
    cat >"$base/slow.sh" <<'EOF'
#!/bin/sh
while dd bs=32k count=1 2>/dev/null >"$1" && [ -s "$1" ]; do cat "$1" || exit; sleep 0.05; done
EOF
    mv "$base/bin/ssh" "$base/bin/ssh-fast"
    cat >"$base/bin/ssh" <<EOF
#!/bin/sh
case "\$*" in
*--files*)
    echo \$\$ >>"$log"
    mkfifo "$base/fifo.\$\$"
    sh "$base/slow.sh" "$base/piece.\$\$" <"$base/fifo.\$\$" &
    exec "$base/bin/ssh-fast" "\$@" >"$base/fifo.\$\$"
    ;;
esac
exec "$base/bin/ssh-fast" "\$@"
EOF
    chmod 755 "$base/bin/ssh"
    there=$base/there back=$base/back
    mkdir -p "$there" "$back"
    echo words >"$there/a.txt"
    head -c 30000000 /dev/urandom >"$there/big"
    key() { near key "$1" >/dev/null; sleep "${2:-0.8}"; }
    carrying() { for p in $(cat "$log" 2>/dev/null); do kill -0 "$p" 2>/dev/null && return 0; done; return 1; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.1; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4; }
    # The place of the viewer's picture: x y width.
    place() { near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/'; }
    close_viewer() {
        set -- $(vctl bar "$(index near vergence-remote-viewer)" | sed -n 's/^button Close //p')
        click "$(awk -v a="$1" -v b="$3" 'BEGIN { print int(a + b / 2) }')" "$(awk -v a="$2" -v b="$4" 'BEGIN { print int(a + b / 2) }')"
        sleep 0.6
    }

    press_button() {
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }

    viewer
    i=0; while ! far windows >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    far spawn "$TARGET/vergence-files $there" >/dev/null; there far vergence-files; sleep 1
    go vergence-remote-viewer; far focus "$(index far vergence-files)" >/dev/null; sleep 0.5
    key ctrl+a 0.6; key ctrl+c 1
    vctl spawn "$TARGET/vergence-files $back" >/dev/null; there near vergence-files; sleep 1
    go vergence-files; key ctrl+v 0.5
    check "$(yes_if "until_ 10 carrying")" "a copy from there is under way"
    sleep 2; go vergence-remote-viewer; vctl pointer 5 5 >/dev/null; sleep 0.6
    shot MEM-1 going >/dev/null
    # What has come so far has a hidden name.
    part() { find "$back" -name big -size +500k | grep -q '/\.'; }
    check "$(yes_if "until_ 5 part")" "and part of it has come"

    # The window asks before it closes on it.
    close_viewer
    check "$(yes_if "until_ 5 \"near tree | grep -q 'Stop and close?'\"")" "closing the window asks first"
    shot MEM-1 asks >/dev/null
    key Return
    check "$(yes_if "carrying && [ -n \"\$(index near vergence-remote-viewer)\" ]")" "Return keeps it going"

    # Stop is at the line's right end; the rest of the line does nothing.
    go vergence-remote-viewer
    set -- $(place); x=$(($1 + $3 / 2)) y=$(($2 + 38)) end_=$(($1 + $3 / 2 + 260))
    while carrying && [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "until_ 3 '! carrying'")" "Stop on the line stops it"
    shot MEM-1 stopped >/dev/null
    check "$(yes_if "until_ 5 \"near tree | grep -q 'Not everything was copied'\"")" "and FileView says that not everything came"
    check "$(yes_if "[ ! -e '$back/big' ] && [ -z \"\$(find '$back' -mindepth 1 -name '.*')\" ]")" "nothing half copied is left"
    check "$(yes_if "[ -n \"\$(index near vergence-remote-viewer)\" ]")" "the window goes on"

    # Again, and closed with it.
    rm -rf "$back"/*
    go vergence-files; key ctrl+v 0.5
    until_ 10 carrying; sleep 1
    close_viewer
    until_ 5 "near tree | grep -q 'Stop and close?'"
    sleep 0.5; press_button "Stop and Close"
    check "$(yes_if "until_ 8 '! carrying' && [ -z \"\$(index near vergence-remote-viewer)\" ]")" "Stop and Close ends both"
    check "$(yes_if "[ ! -e '$back/big' ] && [ -z \"\$(find '$back' -mindepth 1 -name '.*')\" ]")" "and leaves nothing half copied"
    end viewer; rm -f "$kept/remote-machines"
    stop_it
}
