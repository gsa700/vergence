# Navigate lets go of pages only when they are over the machine's budget for
# them (navigate memory milestone 1): with memory to spare every tab stays
# loaded; over a budget (forced small here by VERGENCE_WEB_BUDGET_MB, each
# page counted at 115 MB) tabs in back go, those used longest ago first, a
# page holding text typed and not sent kept (the next in line goes instead),
# until the pages fit. A tab let go keeps its title and is loaded again when
# chosen. Tabs in back less than VERGENCE_TAB_UNLOAD_SECS (five minutes
# outside tests) are kept. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Plain</title><p>a page</p>\n' > "$site/plain.html"
    # A history of two pages: the first goes on to the second once (its
    # history entry remembers it did), the second scrolls itself down once;
    # the title says where it is.
    printf '<!doctype html><title>Hist</title><p>first</p><script>if(!history.state){history.replaceState(1,"");setTimeout(function(){location.assign("long.html")},300);}</script>\n' > "$site/hist.html"
    printf '<!doctype html><title>Long 0</title><body style="background:#2050c0"><div style="height:20000px">tall</div><script>function say(){document.title="Long "+Math.round(scrollY);}onscroll=say;onload=function(){if(!history.state){history.replaceState(1,"");scrollTo(0,3000);}say();};</script>\n' > "$site/long.html"
    # Text in a field the page did not put there: typed, not sent.
    printf '<!doctype html><title>Typed</title><input id="f" value=""><script>document.getElementById("f").value = "a draft";</script>\n' > "$site/typed.html"
    printf '<!doctype html><title>Front</title><p>front</p>\n' > "$site/front.html"
    printf '<!doctype html><title>Other</title><p>other</p>\n' > "$site/other.html"
    printf '<!doctype html><title>Spare</title><p>spare</p>\n' > "$site/spare.html"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
import time
class H(http.server.SimpleHTTPRequestHandler):
    long = 0
    def do_GET(self):
        # The long page, asked again (its tab come back): slow, so its
        # picture shows a while.
        if self.path.startswith('/long.html'):
            H.long += 1
            if H.long > 1:
                time.sleep(4)
        super().do_GET()
h = functools.partial(H, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
s.daemon_threads = True
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    node() { vctl tree | grep -F "$1" | head -1 | sed -E 's/^ *#([0-9]+) .*/\1/'; }
    press() { vctl act "$(nav_line | cut -d' ' -f1)" "$(node "$1")" press >/dev/null; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }

    # Over a budget of 300 MB: four pages are 460; two must go to be under
    # 90% of it, the typed one kept. Each page is opened in front, one at a
    # time (the later ones handed over by another start, each a new tab at
    # the end, in front), so every tab has been seen: a tab never seen would
    # go at the first look, before its page had even loaded (under load, the
    # typed page asked before its script had typed), and the order they go
    # in would be the race's. Seen, a tab in back is kept for
    # VERGENCE_TAB_UNLOAD_SECS, then they go used longest ago first.
    vctl spawn "sh -c 'echo \$\$ > $OUT/nav.pid; exec env VERGENCE_TAB_UNLOAD_SECS=3 VERGENCE_WEB_BUDGET_MB=300 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/hist.html'" >/dev/null
    check "$(yes_if 'titled "Long 3000 — Navigate"')" "the first tab, on its second page, scrolled ($(nav_title))"
    for p in typed:Typed other:Other front:Front; do
        vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/${p%%:*}.html" >/dev/null
        titled "${p#*:} — Navigate" || break
    done
    check "$(yes_if 'titled "Front — Navigate"')" "four tabs, each seen, the last in front ($(nav_title))"
    check "$(yes_if '[ "$(loads hist.html)" = 1 ] && [ "$(loads long.html)" = 1 ] && [ "$(loads typed.html)" = 1 ] && [ "$(loads other.html)" = 1 ]')" "each page loaded once (the first on to its second)"
    # Past the wait, and a few looks after it.
    sleep 8
    check "$(yes_if 'grep -q "long.html" "$home/.local/state/vergence/navigate-tabs"')" "the tabs still kept with their addresses"
    key ctrl+Tab
    # While it comes again (its page held back by the server): its picture
    # in the page's place, the page's blue, not an empty page.
    sleep 1
    s=$(shot MEM-1 coming-back)
    blue=$(python3 -c "
import struct, zlib, sys
d = open('$s', 'rb').read()
pos, w, h, idat = 8, 0, 0, b''
while pos < len(d):
    n = struct.unpack('>I', d[pos:pos+4])[0]; k = d[pos+4:pos+8]; c = d[pos+8:pos+8+n]; pos += 12 + n
    if k == b'IHDR': w, h, depth, ctype = struct.unpack('>IIBB', c[:10])
    elif k == b'IDAT': idat += c
raw = zlib.decompress(idat); bpp = 4 if ctype == 6 else 3; stride = w * bpp
rows, prev = [], bytearray(stride); i = 0
for y in range(h):
    f = raw[i]; line = bytearray(raw[i+1:i+1+stride]); i += 1 + stride
    for x in range(stride):
        a = line[x-bpp] if x >= bpp else 0; b = prev[x]; cc = prev[x-bpp] if x >= bpp else 0
        if f == 1: line[x] = (line[x] + a) & 255
        elif f == 2: line[x] = (line[x] + b) & 255
        elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
        elif f == 4:
            p = a + b - cc; pa, pb, pc = abs(p-a), abs(p-b), abs(p-cc)
            line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else cc)) & 255
    rows.append(line); prev = line
r, g, b = rows[h//2][(w//2)*bpp:(w//2)*bpp+3]
print('yes' if b > 150 and r < 80 else 'no %d %d %d' % (r, g, b))
")
    check "$(yes_if '[ "$blue" = yes ]')" "its picture shows while it comes again ($blue)"
    check "$(yes_if 'titled "Long 3000 — Navigate"')" "chosen again: back on its second page, where it was scrolled to ($(nav_title))"
    # (The server notes a request once answered: the held one, 4 s on.)
    i=0; while [ "$(loads long.html)" -lt 2 ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(loads long.html)" = 2 ] && [ "$(loads hist.html)" = 1 ]')" "let go, its page loaded again, only that one ($(loads long.html), $(loads hist.html))"
    press 'button "Back"'
    check "$(yes_if 'titled "Hist — Navigate"')" "its history kept: Back goes to its first page ($(nav_title))"
    press 'button "Forward"'
    check "$(yes_if 'titled "Long 3000 — Navigate"')" "and Forward to the second again ($(nav_title))"
    key ctrl+Tab
    check "$(yes_if 'titled "Typed — Navigate"')" "the page with typed text ($(nav_title))"
    check "$(yes_if '[ "$(loads typed.html)" = 1 ]')" "kept, not let go ($(loads typed.html) load)"
    key ctrl+Tab
    check "$(yes_if 'titled "Other — Navigate"')" "the next in line ($(nav_title))"
    # Its title shows at once (kept while it comes again), before its page is asked for.
    i=0; while [ "$(loads other.html)" -lt 2 ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(loads other.html)" = 2 ]')" "let go in the typed one's place, loaded again ($(loads other.html) loads)"
    # Under the budget (the same web service, its 300 MB; two pages are
    # 230): a tab long in back is kept.
    kill "$(cat "$OUT/nav.pid")" 2>/dev/null
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$home/.local/state/vergence/navigate-tabs"
    vctl spawn "env VERGENCE_TAB_UNLOAD_SECS=2 VERGENCE_WEB_BUDGET_MB=300 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/spare.html $base/front.html" >/dev/null
    check "$(yes_if 'titled "Front — Navigate"')" "under the budget: two tabs ($(nav_title))"
    sleep 7
    key ctrl+Tab
    check "$(yes_if 'titled "Spare — Navigate"')" "the tab long in back chosen ($(nav_title))"
    sleep 1
    check "$(yes_if '[ "$(loads spare.html)" = 1 ]')" "still loaded: not let go under the budget ($(loads spare.html) load)"
    kill $srv 2>/dev/null
}
