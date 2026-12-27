# The sound of a session with no monitors, for Vergence Remote: a sound server
# of its own whose one output is no device; what plays there comes out of
# `vergence-remote --sound`, only while a viewer looks. Its session as 29's: a
# throwaway HOME and runtime folder, stopped by its process group.
scenario() {
    base=$HEADLESS/sound-test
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
            "$TARGET/vergence-remote-probe" "$@" -- "$TARGET/vergence-remote" $side
    }
    for p in pipewire wireplumber pipewire-pulse pw-cat python3; do
        command -v $p >/dev/null || { echo "  .. skipped: $p is not installed"; return; }
    done
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    log=$mhome/.local/state/vergence/server.log
    # 440 Hz on the left alone, eight seconds.
    python3 - "$base/tone.wav" <<'E'
import sys, wave, math, struct
w = wave.open(sys.argv[1], 'wb'); w.setnchannels(2); w.setsampwidth(2); w.setframerate(48000)
w.writeframes(b''.join(struct.pack('<hh', int(12000 * math.sin(i * 2 * math.pi * 440 / 48000)), 0) for i in range(48000 * 8)))
E
    inside() { env -u PULSE_SERVER -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$mrun" HOME="$mhome" "$@"; }
    side=
    # Started by one viewer, looked at by the next: the first is above the
    # session, so ending that one's programs would end the session.
    probe --size 1280x720 --frames 1 --seconds 40 > "$OUT/start.txt" 2>&1
    probe --size 1280x720 --frames 100000 --seconds 90 --script "wait 50000" > "$OUT/view.txt" 2>&1 & viewer=$!
    i=0; while ! inside pw-cat --version >/dev/null 2>&1 || ! [ -S "$mrun/pulse/native" ]; do sleep 0.3; i=$((i + 1)); [ $i -gt 60 ] && break; done
    sleep 1.5
    inside wpctl status > "$OUT/status.txt" 2>&1
    check "$(yes_if "[ \"\$(sed -n '/Sinks:/,/Sources:/p' '$OUT/status.txt' | grep -c 'vol:')\" = 1 ] && grep -q 'Vergence Remote' '$OUT/status.txt'")" "one output, Vergence Remote, and none of this computer's"
    check "$(yes_if "[ -z \"\$(sed -n '/^Audio/,/Sinks:/p' '$OUT/status.txt' | grep '[0-9]\\.')\" ]")" "no device opened"
    side=--sound
    probe --sound --seconds 2 > "$OUT/silent.txt" 2>&1
    check "$(yes_if "grep -q 'sound: 0 block' '$OUT/silent.txt'")" "nothing playing: nothing sent ($(tail -1 "$OUT/silent.txt"))"
    env -u PULSE_SERVER XDG_RUNTIME_DIR="$mrun" HOME="$mhome" pw-cat -p "$base/tone.wav" & tone=$!
    sleep 0.7
    probe --sound --seconds 3 > "$OUT/tone.txt" 2>&1
    said=$(tail -1 "$OUT/tone.txt")
    n=$(echo "$said" | sed -nE 's/.*sound: ([0-9]+) block.*/\1/p')
    check "$(yes_if "echo '$said' | grep -qE 'left 1[12][0-9]{3} right 0, 4[34][0-9] Hz' && [ '${n:-0}' -gt 200 ]")" "a tone played there is what comes ($said)"
    kill $tone 2>/dev/null; wait $tone 2>/dev/null
    # Vergence's own programs play there too, by both their ways: a sound file
    # by our code, a video's sound by GStreamer.
    gst-launch-1.0 -q webmmux name=m ! filesink location="$base/clip.webm" \
        videotestsrc num-buffers=300 ! video/x-raw,format=I420,width=320,height=180,framerate=30/1 ! vp8enc deadline=1 ! m. \
        audiotestsrc num-buffers=430 freq=440 volume=0.4 ! audio/x-raw,rate=44100,channels=2 ! vorbisenc ! m. >/dev/null 2>&1
    for f in tone.wav clip.webm; do
        [ -s "$base/$f" ] || { echo "  .. skipped: $f could not be made"; continue; }
        VCTL_SOCKET=$mrun/vergence-control vctl spawn "$TARGET/vergence-player $base/$f" >/dev/null
        sleep 2.5
        probe --sound --seconds 2 > "$OUT/$f.txt" 2>&1
        said=$(tail -1 "$OUT/$f.txt")
        check "$(yes_if "echo '$said' | grep -qE 'left [1-9][0-9]{3,} right [0-9]+, 4[34][0-9] Hz'")" "the player's $f is heard ($said)"
        sleep 7
    done
    # The viewer going ends the sound too.
    probe --sound --seconds 30 > "$OUT/left.txt" 2>&1 & ear=$!
    sleep 1
    gone() { for q in $(pgrep -P "$1"); do gone "$q"; done; kill "$1" 2>/dev/null; }
    gone $viewer; wait $ear 2>/dev/null
    check "$(yes_if "grep -q 'bye: the viewer left' '$OUT/left.txt'")" "the viewer gone, so is the sound ($(tail -1 "$OUT/left.txt"))"
    probe --sound --seconds 5 > "$OUT/nobody.txt" 2>&1
    check "$(yes_if "grep -q 'bye: nobody there is viewing' '$OUT/nobody.txt'")" "and it is not to be had with nobody looking"
    cp "$log" "$OUT/monitorless-server.log" 2>/dev/null
    first=$(cat "$pidfile")
    stop_it; sleep 0.5
    left=$(for p in $(pgrep -x 'pipewire|wireplumber|pipewire-pulse'); do tr '\0' '\n' < /proc/$p/environ 2>/dev/null | grep -x "XDG_RUNTIME_DIR=$mrun"; done)
    check "$(yes_if "[ -z '$left' ]")" "its sound server ends with it"
}
