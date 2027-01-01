# Navigate: tabs given back before the network is there fail, and are loaded
# again by themselves once it has come (network.rs); on a network that stays
# as it is, a page that failed is left alone. The site is a server not
# started yet, and the network's coming a name servers' file of our own.
# Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    site=$OUT/site
    mkdir -p "$site"
    for n in one two; do printf '<!doctype html><title>%s</title><p>%s</p>\n' $n $n >"$site/$n.html"; done
    port=$(python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
    : >"$OUT/resolv"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    mkdir -p "$state"
    rm -rf "$state"/navigate-tabs*
    printf 'front 1\nhttp://127.0.0.1:%s/one.html\nhttp://127.0.0.1:%s/two.html\n' "$port" "$port" >"$state/navigate-tabs"
    vctl spawn "env VERGENCE_TEST_RESOLV=$OUT/resolv $TARGET/vergence-browser" >/dev/null
    wait_for 10 win_up vergence-browser
    sleep 4
    python3 -I -m http.server --bind 127.0.0.1 --directory "$site" "$port" >"$OUT/http.log" 2>&1 &
    srv=$!
    loads() { grep -c "GET /$1.html " "$OUT/http.log"; }
    loaded() { [ "$(loads "$1")" -ge 1 ]; }
    sleep 4
    check "$(yes_if '[ "$(loads one)$(loads two)" = 00 ]')" "the same network: a page that failed is not asked for again"
    echo "nameserver 127.0.0.1" >"$OUT/resolv"
    check "$(yes_if 'wait_for 8 loaded two && wait_for 8 loaded one')" "the network has come: both tabs are loaded, unasked"
    title() { vctl windows | grep '"vergence-browser"' | grep -q '"two — Navigate"'; }
    check "$(yes_if 'wait_for 5 title')" "and the one in front shows its page"
    echo "nameserver 127.0.0.2" >"$OUT/resolv"
    sleep 3
    check "$(yes_if '[ "$(loads one)$(loads two)" = 11 ]')" "a page that has come is left alone ($(loads one), $(loads two))"
    kill $srv 2>/dev/null
}
