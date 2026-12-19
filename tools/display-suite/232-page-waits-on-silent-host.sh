# A page held up by a host that never answers goes on without it. Its first
# script is asked of a second host that takes the connection and says nothing
# (as a host behind a firewall that drops, or a blocker's address nobody
# reaches): the page stays white, its title unread. The web service says
# what the page waits for, tries the host itself, finds it not answering
# (named so here, VERGENCE_WEB_SILENT_HOSTS: on this machine every host
# answers), has the page processes refuse it, and loads the page again: the
# page shows, its title read, within seconds and not minutes. Navigate says
# what the page waits for while it does, and the shield's panel what was
# left out.
scenario() {
    site=$OUT/site
    rm -rf "$site"; mkdir -p "$site"
    port=$(free_port); hang=$(free_port)
    cat > "$site/index.html" <<EOF
<!doctype html><html><head>
<script src="http://127.0.0.2:$hang/consent.js"></script>
<title>The page went on</title>
</head><body><h1>Here</h1></body></html>
EOF
    # The page's own host, and the one that never answers a request.
    (cd "$site" && exec python3 -I -m http.server --bind 127.0.0.1 "$port") > "$OUT/site.log" 2>&1 &
    site_pid=$!
    python3 -I - "$hang" > "$OUT/hang.log" 2>&1 <<'PY' &
import socket, sys, time
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.2", int(sys.argv[1]))); s.listen(16)
held = []
while True:
    c, _ = s.accept()
    held.append(c)
    print("held", len(held), flush=True)
PY
    hang_pid=$!
    export VERGENCE_WEB_DEBUG=1 VERGENCE_WEB_SILENT_HOSTS=127.0.0.2
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid $hang_pid 2>/dev/null; return; }
    rm -rf "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    vctl spawn "$TARGET/vergence-browser http://127.0.0.1:$port/" > /dev/null
    wait_for 15 win_up vergence-browser || { check 0 "Navigate opened"; kill $site_pid $hang_pid 2>/dev/null; return; }
    titled() { vctl tree "$(app_index vergence-browser)" | grep -q ' web view "The page went on"'; }
    # The session's own log, as it is written (the suite copies it out after).
    log=$HEADLESS/server.log
    said() { grep -a -q "$1" "$log"; }
    sleep 3.5
    check "$(yes_if "not titled")" "held up by the host that says nothing: the page's title is not read yet"
    wait_for 6 said 'waits for 127.0.0.2'
    check "$(yes_if "said 'waits for 127.0.0.2'")" "the service knows which host the page waits for"
    shows() { vctl tree "$(app_index vergence-browser)" | grep -q "$1"; }
    wait_for 3 shows 'label "Waiting for 127.0.0.2…"'
    check "$(yes_if "shows 'label \"Waiting for 127.0.0.2…\"'")" "and Navigate says so, at the page's foot"
    shot MEM-1 waiting > /dev/null
    wait_for 15 titled
    check "$(yes_if "titled")" "the page went on without it, in seconds"
    check "$(yes_if "said '127.0.0.2 is not answering' && said 'loaded again without 127.0.0.2'")" "the host tried, found not answering, the page loaded again"
    check "$(yes_if "said 'left out http://127.0.0.2:$hang/consent.js'")" "its request refused by the page process on the second load"
    n=$(grep -a -c 'loaded again without' "$log")
    check "$(yes_if "[ '$n' = 1 ]")" "loaded again once ($n)"
    check "$(yes_if "not shows 'Waiting for'")" "nothing is said to be waited for any more"
    # The shield's panel says what was left out of the page.
    w=$(app_index vergence-browser)
    vctl act "$w" "$(vctl tree "$w" | grep -E 'button "Protection"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press > /dev/null
    wait_for 5 shows 'label "Not answering"'
    check "$(yes_if "shows 'label \"Not answering\"' && shows 'label \"127.0.0.2\"'")" "the shield's panel lists the host left out as not answering"
    sleep 0.4
    shot MEM-1 panel > /dev/null
    shot MEM-1 end > /dev/null
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    kill $site_pid $hang_pid 2>/dev/null
}
