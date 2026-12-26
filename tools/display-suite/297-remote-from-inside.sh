# A program inside a session is no SSH login, though the session itself was
# started by one: vergence-remote starts a session with no monitors below
# itself, so until that connection ends every program in it has sshd above.
# One of them that connects is asked about like any other, and refused here,
# where nobody can answer.
#
# The real sshd is root's. A user namespace stands in for it: in there this
# account is root, and so a shell called sshd is root's sshd. Its /run/vdm is
# an empty one, so nothing here reaches the machine's own vdm.
scenario() {
    base=$HEADLESS/inside-test
    mrun=$base/run
    mhome=$base/home
    pidfile=$base/session.pid
    # Only the session this test started, by its process group (as in 29).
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
    if ! unshare -Urm sh -c '[ ! -d /run/vdm ] || mount -t tmpfs none /run/vdm' 2>/dev/null; then
        echo "  (no user namespaces on this machine: nothing checked)"
        return
    fi
    rm -rf "$base"
    mkdir -p "$mhome/.config/vergence" "$base/sshrun"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    chmod 755 "$base/session.sh"
    cp /bin/sh "$base/sshd"
    cat > "$base/login.sh" <<EOF
[ ! -d /run/vdm ] || mount -t tmpfs none /run/vdm || exit 1
"$base/sshd" -c '"$TARGET/vergence-remote-probe" --size 1280x720 --frames 100000 --seconds 25 --name Login \
    -- "$TARGET/vergence-remote"; :'
EOF
    cat > "$base/inside.sh" <<EOF
"$TARGET/vergence-remote-probe" --size 1280x720 --frames 1 --seconds 5 --name Inside \
    -- "$TARGET/vergence-remote" > "$OUT/inside.txt" 2>&1
echo done >> "$OUT/inside.txt"
EOF
    # The suite's own way in for local viewers, off.
    env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VERGENCE_REMOTE_LOCAL XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \
        SSH_CONNECTION="192.0.2.5 1 192.0.2.6 22" VERGENCE_MONITORLESS_DIR="$mrun" \
        VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \
        VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" \
        unshare -Urm sh "$base/login.sh" > "$OUT/login.txt" 2>&1 &
    login=$!
    log=$mhome/.local/state/vergence/server.log
    check "$(yes_if "wait_for 15 grep -qs 'through SSH from 192.0.2.5' '$log'")" "the login that started the session is let in"
    sleep 1
    VCTL_SOCKET=$mrun/vergence-control vctl spawn "sh $base/inside.sh" >/dev/null
    wait_for 12 grep -qs '^done' "$OUT/inside.txt"
    sed 's/^/  .. /' "$OUT/inside.txt"
    grep 'remote: connection' "$log" > "$OUT/server-remote.txt"
    check "$(yes_if "kill -0 $login 2>/dev/null")" "the login is still connected"
    check "$(yes_if "grep -q 'not through SSH: to be asked' '$OUT/server-remote.txt'")" "a program in the session is no SSH login"
    check "$(yes_if "grep -q '^done' '$OUT/inside.txt' && ! grep -q 'probe: 1 frame' '$OUT/inside.txt'")" "it got no picture"
    cp "$log" "$OUT/monitorless-server.log" 2>/dev/null
    stop_it
    wait "$login" 2>/dev/null
    rm -rf "$base"
}
