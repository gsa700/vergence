# Vergence Remote turned off while a viewer's connection still waits for vdm's
# word on its sshd: that viewer is not let in when the word comes. The same
# word is heard over a real socket on the way: yes lets a login in, no makes
# it a program like any other, refused here, where nobody can answer.
#
# As in 297 a user namespace stands in for root's sshd. Its /run/vdm holds a
# stand-in for vdm, which answers yes, no, and yes after five seconds.
scenario() {
    base=$HEADLESS/off-test
    mrun=$base/run
    mhome=$base/home
    pidfile=$base/session.pid
    cfg=$mhome/.config/vergence/desktop.toml
    # Only what this test started, by its process group (as in 29).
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
    if [ ! -d /run/vdm ] || ! unshare -Urm mount -t tmpfs none /run/vdm 2>/dev/null; then
        echo "  (no user namespaces, or no /run/vdm, on this machine: nothing checked)"
        return
    fi
    rm -rf "$base"
    mkdir -p "$mhome/.config/vergence" "$base/sshrun"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$cfg"
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    chmod 755 "$base/session.sh"
    cp /bin/sh "$base/sshd"
    cat > "$base/vdm.py" <<'EOF'
import socket, sys, time
s = socket.socket(socket.AF_UNIX)
s.bind("/run/vdm/elevate")
s.listen(8)
print("up", flush=True)
for n, (yes, wait) in enumerate([(1, 0), (0, 0), (1, 5)], 1):
    c, _ = s.accept()
    got = b""
    while len(got) < 32:  # Hello, IsSshd
        more = c.recv(64)
        if not more:
            break
        got += more
    print("asked", n, len(got), got[7:8].hex(), flush=True)
    time.sleep(wait)
    c.sendall(bytes([0, 2, 24, yes]))
    print("said", n, flush=True)
    c.close()
EOF
    login() { # login <name> <seconds>: one through the stand-in sshd
        echo "'$base/sshd' -c '\"$TARGET/vergence-remote-probe\" --size 1280x720 --frames 100000 --seconds $2 --name $1 -- \"$TARGET/vergence-remote\"; :' > '$OUT/$1.txt' 2>&1"
    }
    cat > "$base/logins.sh" <<EOF
mount -t tmpfs none /run/vdm || exit 1
python3 -I "$base/vdm.py" > "$OUT/vdm.txt" 2>&1 &
vdm=\$!
i=0; while ! grep -q '^up' "$OUT/vdm.txt" && [ \$i -lt 50 ]; do sleep 0.1; i=\$((i + 1)); done
$(login first 25) &
i=0; while [ ! -e "$base/go" ] && [ \$i -lt 300 ]; do sleep 0.1; i=\$((i + 1)); done
$(login denied 4)
$(login late 12)
kill \$vdm 2>/dev/null
wait
EOF
    env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VERGENCE_REMOTE_LOCAL XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \
        SSH_CONNECTION="192.0.2.5 1 192.0.2.6 22" VERGENCE_MONITORLESS_DIR="$mrun" \
        VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \
        VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" \
        unshare -Urm sh "$base/logins.sh" > "$OUT/logins.txt" 2>&1 &
    all=$!
    log=$mhome/.local/state/vergence/server.log
    check "$(yes_if "wait_for 15 grep -qs 'is \"first (192.0.2.5)\"' '$log'")" "vdm says yes: let in"
    : > "$base/go"
    check "$(yes_if "wait_for 15 grep -q '^asked 3 32 0b' '$OUT/vdm.txt'")" "vdm is asked about each login"
    check "$(yes_if "grep -q 'not allowed at this computer' '$OUT/denied.txt' && ! grep -q '^frame' '$OUT/denied.txt'")" "vdm says no: not let in"
    sed -i 's/^enabled = true$/enabled = false/' "$cfg"
    check "$(yes_if "wait_for 4 grep -q 'remote: off' '$log' && ! grep -q '^said 3' '$OUT/vdm.txt'")" "turned off while vdm is still asked"
    wait "$all"
    check "$(yes_if "grep -q '^said 3' '$OUT/vdm.txt'")" "vdm said yes then"
    sed 's/^/  .. /' "$OUT/late.txt"
    check "$(yes_if "! grep -q '^frame' '$OUT/late.txt' && ! grep -q 'is \"late' '$log'")" "the viewer that waited is not let in"
    check "$(yes_if "grep -q 'turned off on this computer' '$OUT/late.txt'")" "and is told why"
    cp "$log" "$OUT/monitorless-server.log" 2>/dev/null
    stop_it
    rm -rf "$base"
}
