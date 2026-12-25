# The Media Player's window by what it plays: a sound opens small, a video
# large, and each comes back at the size it was last given, from a new start
# too. A window playing one after the other takes each one's size as it turns,
# and what it was turned to is not kept as the first one's. A sound's queue
# has its list beside the waveform, not out of its room. The whole screen is
# left alone. Sound goes nowhere, at the real rate.
scenario() {
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    for e in videotestsrc vp8enc webmmux playbin appsink; do
        gst-inspect-1.0 --exists "$e" || { echo "  skip GStreamer has no $e"; return; }
    done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    kept=$HEADLESS_HOME/.local/state/vergence/player-session
    rm -f "$kept" "$HEADLESS_HOME/.local/state/vergence/player-places"
    d=$OUT/media; rm -rf "$d"; mkdir -p "$d"
    gst-launch-1.0 -q videotestsrc num-buffers=900 pattern=ball ! video/x-raw,format=I420,width=320,height=180,framerate=30/1 ! \
        vp8enc deadline=1 ! webmmux ! filesink location="$d/ball.webm" >/dev/null 2>&1
    [ -s "$d/ball.webm" ] || { check 0 "the clip made"; return; }
    python3 - "$d" <<'PY' || { check 0 "the sounds made"; return; }
import sys, wave
for name, secs in (("one.wav", 60), ("two.wav", 60)):
    w = wave.open(sys.argv[1] + "/" + name, "wb"); w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000)
    w.writeframes(bytes(16000 * secs)); w.close()
PY
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    line() { vctl windows | grep '"vergence-player"' | head -1; }
    geo() { line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    size() { geo | awk '{ print $3 "x" $4 }'; }
    # is <size>: the window comes to it (it may be asked for a moment later).
    is() { i=0; while [ "$(size)" != "$1" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.4; [ "$(size)" = "$1" ]; }
    play() { f=; for n in "$@"; do f="$f $d/$n"; done; vctl spawn "$run $TARGET/vergence-player$f" >/dev/null; wait_for 12 win_up vergence-player; }
    keys() { vctl focus "$(line | cut -d' ' -f1)" >/dev/null; sleep 0.3; vctl key "$1" >/dev/null; sleep "$2"; }
    gone() { ! win_up vergence-player; }
    shut() { keys ctrl+w 0; wait_for 8 gone; sleep 0.5; }
    # pull <dx> <dy>: its lower right corner.
    pull() {
        set -- $(geo) "$1" "$2"
        vctl focus "$(line | cut -d' ' -f1)" >/dev/null; sleep 0.3
        vctl pointer $(($1 + $3 + 1)) $(($2 + $4 + 1)) >/dev/null; sleep 0.3
        vctl press left >/dev/null; sleep 0.2
        vctl pointer $(($1 + $3 + 1 + $5 / 2)) $(($2 + $4 + 1 + $6 / 2)) >/dev/null; sleep 0.2
        vctl pointer $(($1 + $3 + 1 + $5)) $(($2 + $4 + 1 + $6)) >/dev/null; sleep 0.3
        vctl release left >/dev/null; sleep 1
    }

    play ball.webm
    check "$(yes_if "is 960x620")" "a video opens large ($(size))"
    pull 100 60; video=$(size)
    check "$(yes_if "[ '$video' != 960x620 ]")" "its corner pulled: $video"
    shut
    play one.wav
    check "$(yes_if "is 720x360")" "a sound after it opens small, not at the video's size ($(size))"
    shot MEM-1 sound >/dev/null
    pull 80 40; sound=$(size)
    vctl move "$(line | cut -d' ' -f1)" 150 200 >/dev/null; sleep 0.8
    at=$(geo)
    check "$(yes_if "[ '$sound' != 720x360 ]")" "pulled and moved: $at"
    shut
    play ball.webm
    check "$(yes_if "is $video")" "the video again: at its own size ($(size))"
    shut
    play one.wav
    check "$(yes_if "is $sound && [ \"\$(geo)\" = '$at' ]")" "the sound again: its own size and place ($(geo))"

    # From one to the other in the same window.
    play ball.webm
    check "$(yes_if "is $video")" "a video opened where the sound played: the window takes the video's size ($(size))"
    shot MEM-1 turned >/dev/null
    shut
    play one.wav
    check "$(yes_if "is $sound")" "closed so, the sound still has its own ($(size))"
    keys F11 1.5
    play ball.webm; sleep 1
    check "$(yes_if "[ '$(size)' = 1920x1080 ]")" "in the whole screen a video changes nothing ($(size))"
    keys F11 0
    check "$(yes_if "is $video")" "and has its size when that is left ($(size))"
    shut

    # A queue of sounds: the list's room is added, and is not kept.
    play one.wav two.wav
    wide=$((${sound%x*} + 240))x${sound#*x}
    check "$(yes_if "is $wide")" "two sounds: wider by the list ($(size))"
    shot MEM-1 queue >/dev/null
    shut
    play two.wav
    check "$(yes_if "is $sound")" "one again: without it ($(size))"
    shut
    # A queue of both.
    play one.wav ball.webm
    check "$(yes_if "is $wide")" "a sound and a video queued: the sound's size and the list ($(size))"
    keys ctrl+Right 0
    check "$(yes_if "is $video")" "on to the video: the video's ($(size))"
    keys ctrl+Left 0
    check "$(yes_if "is $wide")" "and back ($(size))"
    shut
    sed 's/^/  .. kept: /' "$kept"
}
