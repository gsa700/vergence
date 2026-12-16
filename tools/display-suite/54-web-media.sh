# Media milestone 1, steps 2 to 4: a VP9 and Opus WebM made by the suite,
# served over HTTP, played in a web view. With sound it does not start by
# itself; a click plays it, its frames change, the view is told it plays
# sound, and muting it is told too. A site allowed to play sound by itself
# starts it at once. The page's fullscreen is told to the program and ended
# by it. Sound goes to a silent sink (tools/vergence-headless). Skipped
# where WebKit is not installed or has no media, or GStreamer cannot make
# the clip.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    for e in vp9enc opusenc webmmux; do
        gst-inspect-1.0 --exists "$e" || { echo "  skip GStreamer has no $e (gst-plugins-good1)"; return; }
    done
    home=$HEADLESS_HOME
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/media.html" "$site/"
    # Five seconds of moving test picture and a tone. 8-bit 4:2:0, as the web
    # uses: a libvpx built for high bit depth would otherwise pick 12-bit 4:4:4.
    gst-launch-1.0 -q webmmux name=m ! filesink location="$site/clip.webm" \
        videotestsrc num-buffers=150 pattern=ball ! video/x-raw,format=I420,width=320,height=180,framerate=30/1 ! vp9enc deadline=1 ! m. \
        audiotestsrc num-buffers=235 ! audioconvert ! opusenc ! m. >/dev/null 2>&1
    [ -s "$site/clip.webm" ] || { check 0 "the clip made"; return; }
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/media.html

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }
    last_playing() { grep '^playing' "$log" | tail -1; }
    played() { i=0; while [ "$(last_playing)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_playing)" = "$1" ]; }
    last_data() { grep '^data ' "$log" | tail -1; }
    dataed() { i=0; while [ "$(last_data)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_data)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vnative --title web-media --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'said "^title "')" "the page opens"
    if titled "autoplay:NotSupportedError" || grep -q "^title autoplay:NotSupportedError" "$log"; then
        echo "  skip this WebKit has no media (NotSupportedError: built without video)"
        echo "close" >&9; exec 9>&-; kill $srv 2>/dev/null; return
    fi
    check "$(yes_if 'titled "autoplay:NotAllowedError"')" "video with sound does not start by itself ($(last_title))"

    set -- $(win_geo web-media)
    x=$1 y=$2
    vctl focus "$(win_index web-media)" >/dev/null
    sleep 0.3
    click() { vctl pointer $((x + 20 + $1)) $((y + 20 + $2)) >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; }
    click 100 410
    check "$(yes_if 'titled "playing"')" "a click plays it ($(last_title))"
    check "$(yes_if 'played "playing sound"')" "the view told it plays sound ($(last_playing))"
    # Its frames change: two shots of the video a moment apart differ.
    sleep 0.5
    a=$(shot MEM-1 frame-a)
    sleep 0.7
    b=$(shot MEM-1 frame-b)
    differ=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
pa = region.region(region.read('$a'), $x + 20, $y + 20, 640, 360)
pb = region.region(region.read('$b'), $x + 20, $y + 20, 640, 360)
lit = sum(1 for p in pa if max(p[:3]) > 40)
diff = sum(1 for p, q in zip(pa, pb) if abs(p[0] - q[0]) + abs(p[1] - q[1]) + abs(p[2] - q[2]) > 30)
print(1 if lit > 500 and diff > 200 else 0, lit, diff)")
    check "${differ%% *}" "its picture is drawn and moves (lit, changed: ${differ#* })"
    echo "mute on" >&9
    check "$(yes_if 'said "^playing .*muted"')" "muted, told ($(last_playing))"
    echo "mute off" >&9
    check "$(yes_if 'played "playing sound"')" "unmuted, told"

    # Fullscreen: asked by the page, told to the program, ended by it.
    click 300 410
    check "$(yes_if 'said "^fullscreen on"')" "the page's fullscreen told to the program"
    check "$(yes_if 'titled "fullscreen:on"')" "and granted to the page ($(last_title))"
    echo "leavefullscreen" >&9
    check "$(yes_if 'said "^fullscreen off"')" "ended by the program, told"
    check "$(yes_if 'titled "fullscreen:off"')" "and the page knows ($(last_title))"

    # A site allowed to play sound by itself.
    echo "autoplay 127.0.0.1 on" >&9
    check "$(yes_if 'dataed "data 127.0.0.1 keep autoplay"')" "the site allowed to play sound by itself, told"
    check "$(yes_if "grep -q '^autoplay 127.0.0.1' '$home/.config/vergence/protection'")" "and kept"
    echo "reload" >&9
    check "$(yes_if 'titled "autoplay:played"')" "reloaded, it starts by itself ($(last_title))"
    echo "autoplay 127.0.0.1 off" >&9
    check "$(yes_if 'dataed "data 127.0.0.1 keep"')" "allowed no more, told"

    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-
    kill $srv 2>/dev/null
}
