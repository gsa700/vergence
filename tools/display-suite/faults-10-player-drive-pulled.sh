# Player playing a clip from a USB stick that is pulled (hostile input
# milestone 1, B3): the window keeps answering and says the clip is gone.
# A minute of noise (snow barely compresses: tens of megabytes), so the
# player still has the file to read when the stick goes.
# Skipped where GStreamer cannot make the clip (as 120-player).
scenario() {
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    for e in videotestsrc vp8enc vorbisenc webmmux playbin appsink; do
        gst-inspect-1.0 --exists "$e" || { echo "  skip GStreamer has no $e"; return; }
    done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    usb=$FAULTS/gone
    gst-launch-1.0 -q webmmux name=m ! filesink location="$usb/ball.webm" \
        videotestsrc num-buffers=1800 pattern=snow ! video/x-raw,width=320,height=180,framerate=30/1 ! vp8enc deadline=1 ! m. \
        audiotestsrc num-buffers=2600 ! audio/x-raw,rate=44100 ! vorbisenc ! m. >/dev/null 2>&1
    [ -s "$usb/ball.webm" ] || { check 0 "the clip made"; return; }
    vctl spawn "env VERGENCE_SOUND_OFF=pace LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$usb=gone:$FAULTS/pulled $TARGET/vergence-player $usb/ball.webm" >/dev/null
    wait_for 10 win_up vergence-player
    sleep 2
    unplug
    sleep 3
    check "$(yes_if "responds vergence-player")" "Player keeps answering"
    app_tree vergence-player > "$OUT/player.tree.txt"
    check "$(yes_if "says vergence-player 'cannot be played|gone|could not|couldn.t|no longer|not found|removed'")" "it says the clip is gone"
}
