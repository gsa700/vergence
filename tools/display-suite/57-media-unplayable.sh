# Media milestone 1, step 6: a page's video that cannot play its source is
# told to the program with its address, type, and whether its format plays
# here (a damaged file) or not (a codec missing) (the service, through vweb);
# Navigate names what is missing in a bar under its toolbar, once a page,
# closed with a click. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/unplayable.html" "$site/"
    head -c 4096 /dev/urandom > "$site/broken.mp4"
    head -c 4096 /dev/urandom > "$site/odd.webm"
    head -c 4096 /dev/urandom > "$site/hevc.mp4"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/unplayable.html

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<F
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
F
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vnative --title unplayable --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'said "^unsupported damaged  .*broken.mp4"')" "a damaged file told as such: its format plays here ($(grep 'broken.mp4' "$log" | head -1))"
    check "$(yes_if 'said "^unsupported codec video/webm; codecs=\"zz99\" .*odd.webm"')" "a codec nothing plays told, with its type"
    # H.265 plays where any decoder for it is installed, the GPU's included
    # (VA-API on Intel and AMD).
    if gst-inspect-1.0 --exists avdec_h265 || gst-inspect-1.0 --exists libde265dec \
        || gst-inspect-1.0 --exists vah265dec || gst-inspect-1.0 --exists vaapih265dec; then
        h265=no
    else
        h265=yes
        check "$(yes_if 'said "^unsupported codec video/mp4; codecs=\"hvc1.*hevc.mp4"')" "H.265, missing here, told as a codec"
    fi
    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-

    # Navigate: the bar names the codec it can (H.265, where it is missing).
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $url" >/dev/null
    if [ "$h265" = yes ]; then
        check "$(yes_if 'has "needs H.265, which this computer cannot play"')" "Navigate's bar names the missing codec"
    else
        check "$(yes_if 'has "no codec for"')" "Navigate's bar says a codec is missing"
    fi
    sleep 0.5
    shot MEM-1 codec-note >/dev/null
    w=$(nav_line | cut -d' ' -f1)
    vctl act "$w" "$(node 'button "Close the codec note"')" press >/dev/null
    check "$(yes_if 'gone "Codec note"')" "closed with its button"
    kill $srv 2>/dev/null
}
