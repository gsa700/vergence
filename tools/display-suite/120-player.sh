# Media player milestone 1: a clip made by the suite (GStreamer's own tools)
# opened in the player plays at once in the window: the helper fills the
# picture's region, and the picture changes. The picture pressed pauses it
# and it rests; the subtitles of a file beside it show in the picture, and S
# takes them away; paused, the picture wears the play mark, and pressed twice it takes the whole screen, and again comes
# back; Right steps on through it; Space plays it to its end, where
# it stops, and plays it again from the start. A file that is no video says
# it cannot be played, in the same window: started again, the running player
# takes the file. On the session bus it is a media player (Now Playing).
# In File Viewer, Space on the clip opens Preview with
# the video playing in it, and Escape closes it, its helper gone. Sound goes
# nowhere, at the real rate. Skipped where GStreamer cannot make the clip.
scenario() {
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    for e in videotestsrc vp8enc vorbisenc webmmux playbin appsink; do
        gst-inspect-1.0 --exists "$e" || { echo "  skip GStreamer has no $e"; return; }
    done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -f "$home/.local/state/vergence/player-session" "$home/.local/state/vergence/player-places" \
        "$home/.local/state/vergence/files-session"
    d=$OUT/media
    rm -rf "$d"
    mkdir -p "$d"
    # Twenty seconds of a moving ball and a tone.
    gst-launch-1.0 -q webmmux name=m ! filesink location="$d/ball.webm" \
        videotestsrc num-buffers=600 pattern=ball ! video/x-raw,width=320,height=180,framerate=30/1 ! vp8enc deadline=1 ! m. \
        audiotestsrc num-buffers=870 ! audio/x-raw,rate=44100 ! vorbisenc ! m. >/dev/null 2>&1
    [ -s "$d/ball.webm" ] || { check 0 "the clip made"; return; }
    # Words under the picture for the whole of it, in a file beside it.
    printf '1\n00:00:00,000 --> 00:00:20,000\nWORDS UNDER THE PICTURE\n' > "$d/ball.srt"
    printf "this is not a video\n" > "$d/broken.mkv"
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    # tree <title>: the part of `vctl tree` for the window with that title.
    tree() { vctl tree | awk -v t="\"$1\"" '/^window / { on = index($0, t) > 0 } on'; }
    at() { tree ball.webm | sed -n 's/.*slider "Position" = "\([0-9.]*\)".*/\1/p' | head -1; }
    # until_shown <Play|Pause>: the player's button says so (the tree
    # follows the window's frames, a moment behind the press).
    until_shown() { i=0; while ! tree ball.webm | grep -q "button \"$1\"" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; }
    # The playing helpers of this session alone (by its runtime directory:
    # a player in the session on the monitors has helpers of its own), the
    # dead ones not yet collected left out.
    helpers() {
        for p in $(pgrep -x vergence-play); do
            [ "$(ps -o stat= -p "$p" | cut -c1)" = Z ] && continue
            tr '\0' '\n' < "/proc/$p/environ" 2>/dev/null | grep -qx "XDG_RUNTIME_DIR=$HOME/.cache/vergence-headless/run" && echo "$p"
        done | wc -l
    }

    vctl spawn "$run $TARGET/vergence-player $d/ball.webm" >/dev/null
    i=0; while [ -z "$(win_line ball.webm)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    i=0; while ! tree ball.webm | grep -q 'region "Video" \[filled\]' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "tree ball.webm | grep -q 'region \"Video\" \\[filled\\]'")" "the clip opens in the player, its picture filled by the helper"
    check "$(yes_if "tree ball.webm | grep -q 'button \"Pause\"'")" "it plays at once"
    # On the session bus as a media player, for Now Playing and the media keys.
    status() {
        dbus-send --session --print-reply --dest=org.mpris.MediaPlayer2.vergenceplayer /org/mpris/MediaPlayer2 \
            org.freedesktop.DBus.Properties.Get string:org.mpris.MediaPlayer2.Player string:"$1" 2>&1
    }
    if command -v dbus-send >/dev/null; then
        check "$(yes_if "status PlaybackStatus | grep -q '\"Playing\"'")" "on the session bus: a media player, Playing"
        check "$(yes_if "status Metadata | grep -A1 'xesam:title' | grep -q 'ball.webm'")" "its title there is the file's name"
    else
        echo "  ok   skipped: no dbus-send on this machine"
    fi
    set -- $(win_geo ball.webm)
    one=$(shot MEM-1 playing-1); sleep 0.5; two=$(shot MEM-1 playing-2)
    moved=$(region "$one" "$two" $(($1 + 40)) $(($2 + 60)) $(($3 - 80)) $(($4 - 160)))
    check "$(yes_if "awk -v m=$moved 'BEGIN { exit !(m > 0.05) }'")" "the picture changes as it plays (differs by $moved)"
    w=$(win_index ball.webm)
    n=$(vctl tree "$w" | grep 'button "Pause the video"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" press >/dev/null
    until_shown Play
    a=$(at); sleep 1; b=$(at)
    check "$(yes_if "tree ball.webm | grep -q 'button \"Play\"' && [ '$a' = '$b' ]")" "the picture pressed: paused, resting ($a)"
    if command -v dbus-send >/dev/null; then
        check "$(yes_if "status PlaybackStatus | grep -q '\"Paused\"'")" "the bus is told: Paused"
    fi
    # Subtitles: there in the paused picture's lower part, gone after S.
    vctl focus "$w" >/dev/null
    set -- $(win_geo ball.webm)
    with=$(shot MEM-1 subtitles-on)
    vctl key s >/dev/null; sleep 1.5
    without=$(shot MEM-1 subtitles-off)
    words=$(region "$with" "$without" $(($1 + 200)) $(($2 + 420)) 560 170)
    check "$(yes_if "awk -v m=$words 'BEGIN { exit !(m > 0.3) }'")" "the subtitles beside the file show in the picture; S takes them away (differs by $words)"
    vctl key s >/dev/null; sleep 0.5
    # Paused, the picture wears the play mark: a triangle in its middle, seen
    # in the window's own picture (the video is the helper's, behind it).
    own=$(picture ball.webm mark)
    mark=$(region "$own" - 380 240 200 200)
    check "$(yes_if "awk -v m=$mark 'BEGIN { exit !(m > 1) }'")" "paused, the play mark stands on the picture (brightness $mark)"
    vctl pointer $(($1 + 300)) $(($2 + 200)) >/dev/null; sleep 0.5
    # Pressed twice: the whole screen, the playing as it was; and back.
    twice() { vctl press left >/dev/null; vctl release left >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null; sleep 1.5; }
    twice
    check "$(yes_if "[ \"\$(win_geo ball.webm | cut -d' ' -f3,4)\" = '1920 1080' ] && tree ball.webm | grep -q 'button \"Play\"'")" "the picture pressed twice: the whole screen, still paused"
    twice
    check "$(yes_if "[ \"\$(win_geo ball.webm | cut -d' ' -f3)\" = $3 ]")" "pressed twice again: back in its window"
    vctl key Right >/dev/null
    i=0; while [ "$(at)" = "$a" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    c=$(at)
    check "$(yes_if "awk -v a=$a -v c=$c 'BEGIN { exit !(c - a > 4.5 && c - a < 5.5) }'")" "Right steps five seconds on through it ($a to $c)"
    vctl key space >/dev/null
    until_shown Pause
    i=0; while ! tree ball.webm | grep -q 'button "Play"' && [ $i -lt 300 ]; do sleep 0.1; i=$((i + 1)); done
    e=$(at)
    check "$(yes_if "awk -v e=$e 'BEGIN { exit !(e > 19.5) }'")" "Space plays it to its end, where it stops ($e)"
    vctl key space >/dev/null
    until_shown Pause
    sleep 0.5
    f=$(at)
    check "$(yes_if "tree ball.webm | grep -q 'button \"Pause\"' && awk -v f=$f 'BEGIN { exit !(f < 6.0) }'")" "Space at the end plays it again from the start ($f)"
    # Its controls lie over the picture's foot and go when it is left alone
    # while it plays; the pointer moved brings them back.
    set -- $(win_geo ball.webm)
    vctl pointer $(($1 + 300)) $(($2 + 200)) >/dev/null
    sleep 4.5
    check "$(yes_if "! tree ball.webm | grep -q 'button \"Pause\"'")" "left alone while it plays, its controls go"
    vctl pointer $(($1 + 320)) $(($2 + 220)) >/dev/null
    until_shown Pause
    check "$(yes_if "tree ball.webm | grep -q 'button \"Pause\"'")" "the pointer moved: they are back"
    vctl spawn "$run $TARGET/vergence-player $d/broken.mkv" >/dev/null
    i=0; while ! tree broken.mkv | grep -q 'cannot be played' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "tree broken.mkv | grep -q 'broken.mkv cannot be played'")" "a file that is no video: said in the window"
    check "$(yes_if "[ \$(vctl windows | grep -c '\"vergence-player\"') = 1 ] && [ -z \"\$(win_line ball.webm)\" ]")" "started again with another file: the one player takes it, in its window"
    shot MEM-1 broken >/dev/null
    kill "$(win_line broken.mkv | sed -n -E 's/.* pid ([0-9]+).*/\1/p')" 2>/dev/null; sleep 1
    check "$(yes_if "[ \$(helpers) = 0 ]")" "the player gone, its helpers gone with it"

    # Preview: Space on the clip in File Viewer.
    vctl spawn "$run $TARGET/vergence-files $d" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-files"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    n=$(vctl tree "$w" | grep -E 'button "ball.webm"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" press >/dev/null; sleep 0.4
    vctl focus "$w" >/dev/null; vctl key space >/dev/null
    i=0; while ! tree ball.webm | grep -q 'region "Video" \[filled\]' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    tree ball.webm > "$OUT/preview-tree.txt"
    check "$(yes_if "vctl windows | grep 'kind=Dialog' | grep -q '\"ball.webm\" \"vergence-files\"' && grep -q 'region \"Video\" \\[filled\\]' '$OUT/preview-tree.txt'")" "Preview: Space on the clip shows the video in a window of its own"
    check "$(yes_if "grep -q 'button \"Pause\"' '$OUT/preview-tree.txt' && grep -q 'slider \"Position\"' '$OUT/preview-tree.txt'")" "it plays at once, with Pause and a slider through it"
    s=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | sed -n 's/.*width: \([0-9]*\), height: \([0-9]*\) }).*/\1 \2/p' | head -1)
    check "$(yes_if "[ -n '$s' ] && near \$(echo $s | awk '{ print (\$1 - 16) / (\$2 - 16 - 46) }') 1.778 0.1")" "the window at the video's proportions over its controls ($s)"
    shot MEM-1 preview >/dev/null
    p=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    vctl focus "$p" >/dev/null; vctl key Escape >/dev/null; sleep 1.2
    check "$(yes_if "! vctl windows | grep 'kind=Dialog' | grep -q '\"vergence-files\"' && [ \$(helpers) = 0 ]")" "Escape closes the preview, its helper gone"
}
