# A site whose certificate no authority vouches for (a router's or a
# server's own): Navigate warns in the page's place, Go Back first;
# Advanced shows the certificate and Accept the Risk and Continue shows the
# site, the certificate kept for its host; Navigate started again shows the
# site without asking. Skipped where WebKit, openssl or python3 is missing.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v openssl >/dev/null && command -v python3 >/dev/null || { echo "  skip openssl or python3 missing"; return; }
    home=$HOME/.cache/vergence-headless/home
    kept=$home/.local/share/vergence/web/certificates
    rm -f "$kept" "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    printf '<!doctype html><title>Own certificate</title><h1>Shown</h1>\n' >"$site/index.html"
    openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=suite-own-cert" \
        -keyout "$OUT/key.pem" -out "$OUT/cert.pem" >/dev/null 2>&1
    port=$((20000 + $$ % 20000))
    cat >"$OUT/serve.py" <<PY
import http.server, ssl, functools
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory="$site")
s = http.server.HTTPServer(("127.0.0.1", $port), h)
c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
c.load_cert_chain("$OUT/cert.pem", "$OUT/key.pem")
s.socket = c.wrap_socket(s.socket, server_side=True)
s.serve_forever()
PY
    python3 -I "$OUT/serve.py" >"$OUT/serve.log" 2>&1 &
    server=$!
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    close_nav() {
        pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
        [ -n "$pid" ] && kill "$pid" 2>/dev/null
        i=0; while [ -n "$(nav_line)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
        # The service gone too (its linger), so the next start is a new one.
        i=0; while pgrep -f "$TARGET/vergence-web\$" >/dev/null && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill "$server"; return; }
    sleep 0.5
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser https://127.0.0.1:$port/" >/dev/null
    check "$(yes_if 'has "This site.s certificate isn.t trusted"')" "a certificate of its own: the warning in the page's place"
    check "$(yes_if 'has "No authority vouches for it"')" "saying what is wrong with it"
    check "$(yes_if 'has "button \"Go Back\""')" "Go Back offered"
    shot MEM-1 certificate-warning >/dev/null; sleep 2
    press 'button "Advanced"'
    check "$(yes_if 'has "suite-own-cert"')" "Advanced: the certificate's words"
    shot MEM-1 certificate-advanced >/dev/null; sleep 2
    press 'button "Accept the Risk and Continue"'
    check "$(yes_if 'titled "Own certificate — Navigate"')" "accepted: the site shown ($(nav_title))"
    check "$(yes_if "grep -q '^host 127.0.0.1 ' '$kept' && [ \"\$(ls -l '$kept' | cut -c1-10)\" = -rw------- ]")" "the certificate kept for its host, the file the person's alone"

    close_nav
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser https://127.0.0.1:$port/" >/dev/null
    check "$(yes_if 'titled "Own certificate — Navigate"')" "started again: shown without asking ($(nav_title))"

    close_nav
    kill "$server" 2>/dev/null
    rm -f "$kept"
}
