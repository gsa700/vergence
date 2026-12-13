# A page whose process ends (navigate memory milestone 1): the tab keeps its
# title and address, says the page stopped, and Reload opens it again. Twice:
# a page process ended from outside (a crash), and a page that grows past the
# memory a page may hold (forced small by VERGENCE_WEB_PAGE_LIMIT_MB), ended
# by WebKit alone, the other tab untouched. Skipped where WebKit is not
# installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Plain</title><p>a page</p>\n' > "$site/plain.html"
    # Grows by 32 MB of numbers it touches every 100 ms, to 1.5 GB.
    printf '<!doctype html><title>Greedy</title><p>growing</p><script>var k=[];var t=setInterval(function(){var a=new Float64Array(4194304);for(var i=0;i<a.length;i+=512)a[i]=i;k.push(a);if(k.length>48)clearInterval(t);},100);</script>\n' > "$site/greedy.html"
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    base=http://127.0.0.1:$(cat "$OUT/port")
    loads() { grep -c "GET /$1 " "$OUT/http.log"; }

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }
    said() { i=0; while ! vctl tree | grep -qF "$1" && [ $i -lt "${2:-50}" ]; do sleep 0.2; i=$((i + 1)); done; vctl tree | grep -qF "$1"; }
    # This test's web service, and the page processes under it (WebKit's
    # web processes, its network process aside).
    service() { spgrep -f "$TARGET/vergence-web\$" | head -1; }
    page_procs() {
        s=$(service)
        [ -n "$s" ] || return
        # At any depth: in WebKit's sandbox each sits under bubblewrap's
        # processes, a level or two below the service.
        under() {
            for c in $(pgrep -P "$1"); do
                case "$(cat /proc/$c/comm 2>/dev/null)" in *WebProcess*) echo "$c" ;; esac
                under "$c"
            done
        }
        under "$s"
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_PAGE_LIMIT_MB=400 VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $base/greedy.html $base/plain.html" >/dev/null
    check "$(yes_if 'titled "Plain — Navigate"')" "two tabs, the plain one in front ($(nav_title))"
    sleep 1
    procs=$(page_procs | tr '\n' ' ')
    check "$(yes_if '[ -n "$procs" ]')" "page processes found ($procs)"

    # The plain page's process ended from outside: a crash. Only that one
    # (a page process each per site: both pages are one site here, so the
    # greedy one, in back, ends with it and is loaded again when chosen).
    for p in $procs; do kill -9 "$p" 2>/dev/null; done
    check "$(yes_if 'said "This page stopped working"')" "the front tab says its page stopped"
    check "$(yes_if 'titled "Plain — Navigate"')" "its title kept ($(nav_title))"
    shot MEM-1 stopped >/dev/null
    key ctrl+r
    i=0; while [ "$(loads plain.html)" -lt 2 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(loads plain.html)" = 2 ]')" "Reload opens it again ($(loads plain.html) loads)"
    check "$(yes_if '! vctl tree | grep -qF "This page stopped working"')" "and the note goes"

    # The greedy page chosen: it grows past 400 MB and WebKit ends it alone.
    key ctrl+Tab
    check "$(yes_if 'titled "Greedy — Navigate"')" "the greedy page chosen ($(nav_title))"
    check "$(yes_if 'said "held more memory than a page may" 150')" "it was stopped for its memory, and says so"
    shot MEM-1 over-memory >/dev/null
    check "$(yes_if '[ -n "$(nav_line)" ]')" "Navigate still runs"
    key ctrl+Tab
    check "$(yes_if 'titled "Plain — Navigate"')" "the other tab ($(nav_title))"
    kill $srv 2>/dev/null
}
