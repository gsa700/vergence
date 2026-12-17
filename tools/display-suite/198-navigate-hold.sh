# Holds in Navigate (screen hold milestone 1): the screens are kept on while
# the front tab plays a video with its sound on, in a window that can be
# seen; paused, nothing is held; a muted loop holds nothing; minimized, the
# sound still playing holds the machine alone. WebKit's own hold through its
# sandbox's D-Bus proxy is never shown beside Navigate's, nor keeps the
# screens on while Navigate holds only the machine.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web" "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/hold.html" "$site/"
    gst-launch-1.0 -q webmmux name=m ! filesink location="$site/clip.webm" \
        videotestsrc num-buffers=900 pattern=ball ! video/x-raw,format=I420,width=320,height=180,framerate=30/1 ! vp9enc deadline=1 ! m. \
        audiotestsrc num-buffers=1410 ! audioconvert ! opusenc ! m. >/dev/null 2>&1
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
    url=http://127.0.0.1:$(cat "$OUT/port")/hold.html
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    geo() { nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    held() { i=0; while ! vctl energy holds | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; vctl energy holds | grep -q "$1"; }
    none() { i=0; while [ "$(vctl energy holds)" != "no holds" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(vctl energy holds)" = "no holds" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled ready')" "the page loaded ($(nav_title))"
    sleep 1
    check "$(yes_if none)" "a muted loop holds nothing ($(vctl energy holds | head -1))"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.3
    set -- $(geo)
    vctl pointer $(($1 + 300)) $(($2 + 300)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled playing')" "a click plays the video with its sound ($(nav_title))"
    check "$(yes_if "held '^screens .*: playing a video'")" "playing, it keeps the screens on ($(vctl energy holds | head -1))"
    sleep 1
    check "$(yes_if '[ "$(vctl energy holds | wc -l)" -eq 1 ]')" "one hold shown, Navigate's ($(vctl energy holds | tr '\n' ';'))"
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled paused')" "a click pauses it"
    check "$(yes_if none)" "paused, nothing is held ($(vctl energy holds | head -1))"
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if "held '^screens'")" "playing again, held again"
    vctl minimize "$w" >/dev/null 2>&1
    check "$(yes_if "held '^machine .*: playing sound'")" "minimized, its sound keeps the machine awake only ($(vctl energy holds | head -1))"
    sleep 1
    check "$(yes_if '! vctl energy holds | grep -q "^screens"')" "minimized, nothing keeps the screens on ($(vctl energy holds | tr '\n' ';'))"
    kill $srv 2>/dev/null
}
