# The web service does what a program asked just before it went. Its last
# request waits in the socket while the service is busy (stopped here), and
# is read before the program is let go, also where the program left the
# service's own words unread. Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    marks=$HEADLESS_HOME/.local/share/vergence/web/bookmarks
    rm -f "$marks" "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    cat >"$OUT/last.py" <<'EOF'
import os, signal, socket, struct, sys, time
service, name, reads = int(sys.argv[1]), sys.argv[2], sys.argv[3] == 'reads'
def text(s):
    b = s.encode()
    return struct.pack('<I', len(b)) + b
def frame(op, body):
    return struct.pack('<IH', len(body) + 2, op) + body
s = socket.socket(socket.AF_UNIX)
s.connect(os.environ['XDG_RUNTIME_DIR'] + '/vergence-web.sock')
s.sendall(frame(1, struct.pack('<II', 1, 32) + text('suite')))
if reads:
    s.recv(4096)
time.sleep(0.5)
os.kill(service, signal.SIGSTOP)
try:
    s.sendall(frame(49, struct.pack('<Q', 0) + text(name) + text('https://example.org/' + name)))
    s.close()
finally:
    os.kill(service, signal.SIGCONT)
EOF
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser" >/dev/null
    wait_for 15 win_up vergence-browser
    wait_for 10 spgrep -x vergence-web >/dev/null
    sleep 1
    for how in reads leaves; do
        XDG_RUNTIME_DIR="$HEADLESS/run" python3 -I "$OUT/last.py" "$(spgrep -x vergence-web | head -1)" "last-$how" "$how" >"$OUT/last-$how.log" 2>&1
        [ -s "$OUT/last-$how.log" ] && cat "$OUT/last-$how.log"
        case $how in reads) what="a bookmark added as the program goes is kept" ;; *) what="and with words of the service's unread" ;; esac
        check "$(yes_if 'wait_for 5 grep -qs "last-$how" "$marks"')" "$what"
    done
    check "$(yes_if 'wait_for 3 win_up vergence-browser')" "Navigate goes on"
}
