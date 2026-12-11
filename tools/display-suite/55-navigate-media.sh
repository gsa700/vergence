# Media milestone 1, steps 3 and 4, in Navigate: a video's fullscreen makes
# the window fullscreen with the page alone (no toolbar), and Escape brings
# it back; the shield's panel allows the site to play sound by itself.
# Skipped where WebKit is not installed or GStreamer cannot make the clip.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    command -v gst-launch-1.0 >/dev/null || { echo "  skip no gst-launch-1.0"; return; }
    for e in vp9enc opusenc webmmux; do
        gst-inspect-1.0 --exists "$e" || { echo "  skip GStreamer has no $e (gst-plugins-good1)"; return; }
    done
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web" "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/media.html" "$site/"
    gst-launch-1.0 -q webmmux name=m ! filesink location="$site/clip.webm" \
        videotestsrc num-buffers=150 pattern=ball ! video/x-raw,width=320,height=180,framerate=30/1 ! vp9enc deadline=1 ! m. \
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

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1 — Navigate" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1 — Navigate" ]; }
    geo() { nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    whole() { i=0; while [ "$(geo)" != "0 0 1920 1080" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(geo)" = "0 0 1920 1080" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $url" >/dev/null
    check "$(yes_if 'titled "autoplay:NotAllowedError"')" "the video waits for a click ($(nav_title))"
    w=$(nav_line | cut -d' ' -f1)
    vctl focus "$w" >/dev/null; sleep 0.3
    before=$(geo)
    set -- $before
    x=$1 y=$2
    # The page's fullscreen button, found where it is drawn: below the black
    # video, the first row light all across 240 to 400 points in (wider than
    # the video's ball).
    s=$(shot MEM-1 page)
    by=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
black = False
for yy in range($y, $y + 760):
    row = region.region(img, $x + 240, yy, 160, 1)
    if row and all(max(p[:3]) < 20 for p in row): black = True
    elif black and row and all(min(p[:3]) > 200 for p in row): print(yy + 20); sys.exit()
print(0)")
    check "$(yes_if '[ "$by" -gt 0 ]')" "the fullscreen button found on screen (y $by)"
    # Played first (its play button, left of fullscreen), then fullscreen.
    vctl pointer $((x + 100)) "$by" >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "playing"')" "a click plays the video ($(nav_title))"
    vctl pointer $((x + 320)) "$by" >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "fullscreen:on"')" "the video's fullscreen granted ($(nav_title))"
    check "$(yes_if whole)" "the window covers the screen ($(geo))"
    check "$(yes_if 'gone "field \"Address\""')" "with the page alone, no toolbar"
    check "$(yes_if 'has "is full screen. Press Esc or F11 to leave"')" "a notice names the site and the way out"
    sleep 1
    f=$(shot MEM-1 fullscreen)
    look=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$f')
# The top band either side of the notice (in the middle while it shows).
top = region.region(img, 200, 0, 500, 40) + region.region(img, 1220, 0, 500, 40)
mid = region.region(img, 0, 100, 1920, 880)
light_top = sum(1 for p in top if min(p[:3]) > 150)
lit = sum(1 for p in mid if max(p[:3]) > 40)
print(1 if light_top < 100 and lit > 2000 else 0, light_top, lit)")
    check "${look%% *}" "the video drawn across the screen, no band over it (band, lit: ${look#* })"
    vctl key Escape >/dev/null
    check "$(yes_if 'titled "fullscreen:off"')" "Escape leaves it ($(nav_title))"
    check "$(yes_if 'has "field \"Address\""')" "the toolbar back"
    i=0; while [ "$(geo)" != "$before" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(geo)" = "$before" ]')" "the window where it was ($(geo))"

    # The tab plays sound: a speaker before its title (the server's), muted
    # with a click. Its place: the tab's close button sits 4 points in from
    # the tab's start (after the window's buttons), the speaker right after
    # it, in the bar above the window's top; the row starts one window
    # button (32 points at Standard) after those buttons, the grab space.
    sleep 0.5
    a=$(shot MEM-1 tab-sound)
    sx=$((x + 147 + 32)) sy=$((y - 17))
    vctl pointer "$sx" "$sy" >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    sleep 0.5
    vctl pointer $((x + 600)) $((y + 600)) >/dev/null; sleep 0.3
    b=$(shot MEM-1 tab-muted)
    changed=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
pa = region.region(region.read('$a'), $sx - 9, $sy - 9, 18, 18)
pb = region.region(region.read('$b'), $sx - 9, $sy - 9, 18, 18)
ink = sum(1 for p in pa if max(p[:3]) < 110)
diff = sum(1 for p, q in zip(pa, pb) if abs(p[0] - q[0]) + abs(p[1] - q[1]) + abs(p[2] - q[2]) > 60)
print(1 if ink > 12 and diff > 8 else 0, ink, diff)")
    check "${changed%% *}" "a speaker on the sounding tab, struck through when clicked (ink, changed: ${changed#* })"

    # Allowed to play sound by itself, from the shield's panel.
    vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
    check "$(yes_if 'has "switch \"Play sound by itself\".*off"')" "the panel offers Play sound by itself, off"
    vctl act "$w" "$(node 'switch "Play sound by itself"')" press >/dev/null
    check "$(yes_if 'has "switch \"Play sound by itself\".*on"')" "turned on"
    check "$(yes_if "grep -q '^autoplay 127.0.0.1' '$home/.config/vergence/protection'")" "and kept"
    vctl key Escape >/dev/null
    vctl key ctrl+r >/dev/null
    check "$(yes_if 'titled "autoplay:played"')" "reloaded, the video starts by itself ($(nav_title))"

    kill $srv 2>/dev/null
}
