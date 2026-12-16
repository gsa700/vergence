# Holds in the Media Player (screen hold milestone 1): a video playing keeps
# the screens on; paused, nothing is held; minimized while it plays, its
# sound keeps the machine awake only; a sound file playing holds the
# machine alone.
scenario() {
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/player-session" "$home/.local/state/vergence/player-places"
    d=$OUT/media
    mkdir -p "$d"
    gst-launch-1.0 -q webmmux name=m ! filesink location="$d/ball.webm" \
        videotestsrc num-buffers=600 pattern=ball ! video/x-raw,format=I420,width=320,height=180,framerate=30/1 ! vp8enc deadline=1 ! m. \
        audiotestsrc num-buffers=870 ! audio/x-raw,rate=44100 ! vorbisenc ! m. >/dev/null 2>&1
    gst-launch-1.0 -q oggmux name=m ! filesink location="$d/tone.ogg" \
        audiotestsrc num-buffers=870 ! audio/x-raw,rate=44100 ! vorbisenc ! m. >/dev/null 2>&1
    [ -s "$d/ball.webm" ] && [ -s "$d/tone.ogg" ] || { check 0 "the clips made"; return; }
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    held() { i=0; while ! vctl energy holds | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; vctl energy holds | grep -q "$1"; }
    none() { i=0; while [ "$(vctl energy holds)" != "no holds" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(vctl energy holds)" = "no holds" ]; }
    win() { vctl windows | grep "$1" | head -1 | cut -d' ' -f1; }
    vctl spawn "$run $TARGET/vergence-player $d/ball.webm" >/dev/null
    check "$(yes_if "held '^screens .*: playing a video'")" "a video playing keeps the screens on ($(vctl energy holds | head -1))"
    w=$(win ball.webm)
    vctl focus "$w" >/dev/null; sleep 0.3; vctl key space >/dev/null
    check "$(yes_if none)" "paused, nothing is held ($(vctl energy holds | head -1))"
    vctl key space >/dev/null
    check "$(yes_if "held '^screens'")" "playing again, held again"
    vctl minimize "$(win ball.webm)" >/dev/null
    check "$(yes_if "held '^machine .*: playing'")" "minimized, its sound keeps the machine awake only ($(vctl energy holds | head -1))"
    vctl restore >/dev/null
    # Paused first: the minimized video's hold is the one the sound file
    # should make, so a check made while it lasts would prove nothing.
    vctl focus "$(win ball.webm)" >/dev/null; sleep 0.3; vctl key space >/dev/null
    check "$(yes_if none)" "paused before the sound file, nothing is held ($(vctl energy holds | head -1))"
    vctl spawn "$run $TARGET/vergence-player $d/tone.ogg" >/dev/null
    check "$(yes_if "held '^machine .*: playing'")" "a sound file playing holds the machine alone ($(vctl energy holds | head -1))"
}
