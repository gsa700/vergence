# Remote Viewer playing the far computer's sound: from a session with no
# monitors at once, whole and soon; the bar's Mute stops it, for that computer
# from then on, and Play Sound brings it back. The far session as 335's; what
# the viewer plays goes to a sound server of this test's own with no device in
# it, as the far session's, so nothing is heard here.
scenario() {
    base=$HEADLESS/sound-viewer-test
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
    for p in pipewire wireplumber pipewire-pulse pw-cat python3; do
        command -v $p >/dev/null || { echo "  .. skipped: $p is not installed"; return; }
    done
    near=$base/near
    mkdir -m 700 "$near"
    # 440 Hz: steady, then low with a loud tenth of a second in each second.
    python3 - "$base" <<'E'
import sys, wave, math, struct
def tone(name, seconds, level):
    w = wave.open(f'{sys.argv[1]}/{name}.wav', 'wb'); w.setnchannels(2); w.setsampwidth(2); w.setframerate(48000)
    w.writeframes(b''.join(struct.pack('<hh', int(level(i / 48000) * math.sin(i * 2 * math.pi * 440 / 48000)), 0) for i in range(48000 * seconds)))
tone('steady', 14, lambda t: 12000)
tone('beats', 14, lambda t: 12000 if t % 1 < 0.1 else 1000)
E
    # Both only with &: the shell started for it becomes the program, so that
    # its pid is the program's.
    there() { exec env -u PULSE_SERVER -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$mrun" HOME="$mhome" "$@"; }
    here() { exec env -u PULSE_SERVER -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$near" HOME="$mhome" \
        XDG_CONFIG_HOME="$mrun/vergence/sound/config" XDG_STATE_HOME="$near/state" "$@"; }
    heard() { env -u VERGENCE_SOUND_OFF "$TARGET/examples/heard" "$@" 2>>"$OUT/breaks.txt"; }
    kept=$HEADLESS_HOME/.config/vergence/remote-sound
    rm -f "$kept"
    vctl spawn "env -u VERGENCE_SOUND_OFF PULSE_SERVER=unix:$near/pulse/native PATH=$base/bin:$PATH $TARGET/vergence-remote-viewer far" >/dev/null
    i=0; while ! [ -S "$mrun/pulse/native" ] && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    here pipewire >"$OUT/near.log" 2>&1 & a=$!
    sleep 0.7
    here wireplumber >>"$OUT/near.log" 2>&1 & b=$!
    here pipewire-pulse >>"$OUT/near.log" 2>&1 & c=$!
    sleep 2
    there pw-cat -p "$base/steady.wav" & t=$!
    sleep 1.5
    heard 6 "$near" >"$OUT/steady.txt"
    said=$(cat "$OUT/steady.txt")
    check "$(yes_if "echo '$said' | grep -qE '^left 1[12][0-9]{3} right 0 hz 4[34][0-9] '")" "what the far computer plays is played here ($said)"
    check "$(yes_if "echo '$said' | grep -q ' breaks 0$'")" "and whole"
    kill $t 2>/dev/null; wait $t 2>/dev/null
    there pw-cat -p "$base/beats.wav" & t=$!
    sleep 1.5
    heard 8 "$mrun" "$near" >"$OUT/beats.txt"
    late=$(sed -nE 's/^delay ([0-9]+) ms.*/\1/p' "$OUT/beats.txt")
    echo "  .. $(tail -1 "$OUT/beats.txt")"
    check "$(yes_if "[ '${late:-999}' -le 130 ]")" "soon: ${late:-?} ms after it is played there"
    kill $t 2>/dev/null; wait $t 2>/dev/null
    w=$(vctl windows | grep '"vergence-remote-viewer"' | head -1 | cut -d' ' -f1)
    press_sound() {
        set -- $(vctl bar "$w" | awk '$1 == "tool" && $2 == 0 { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }') 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 1.2
    }
    there pw-cat -p "$base/steady.wav" & t=$!
    shot MEM-1 playing >/dev/null
    press_sound
    heard 1.5 "$near" >"$OUT/muted.txt"
    check "$(yes_if "grep -q '^left 0 right 0' '$OUT/muted.txt' && grep -qx 'far off' '$kept'")" "Mute: nothing here, and kept for this computer ($(cat "$OUT/muted.txt"))"
    shot MEM-1 muted >/dev/null
    press_sound
    heard 2 "$near" >"$OUT/again.txt"
    check "$(yes_if "grep -qE '^left 1[12][0-9]{3} ' '$OUT/again.txt' && grep -qx 'far on' '$kept'")" "Play Sound: back again ($(cat "$OUT/again.txt"))"
    kill $t 2>/dev/null; wait $t 2>/dev/null
    kill $c $b $a 2>/dev/null; wait $c $b $a 2>/dev/null
    rm -f "$kept"
    stop_it
}
