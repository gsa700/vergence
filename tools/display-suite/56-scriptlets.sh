# Protection milestone 2: scriptlets. A stand-in player page served over
# HTTP keeps ad fields in its first data, in a fetched response and in one
# read over XMLHttpRequest. With Protection off they all reach the page; on,
# a list of the suite's own (named as uBlock's, so its trusted scriptlets
# are taken) sets the first to undefined, prunes the fetched JSON and
# rewrites the other's text, before the page reads them; Protection off for
# the site lets them through again. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.config/vergence/protection" "$home/.local/share/vergence/web"
    site=$OUT/site
    mkdir -p "$site"
    cp "$ROOT/tools/display-suite/web/player.html" "$site/"
    printf '{"adPlacements":[{"ad":1}],"playerAds":[{"ad":2}],"streamingData":{"formats":[]}}' > "$site/player.json"
    printf '{"adPlacements":[{"ad":3}],"streamingData":{"formats":[]}}' > "$site/player2.json"
    cat > "$OUT/list.txt" <<'EOF'
! Title: uBlock suite
! Expires: 4 days
127.0.0.1##+js(set, ytInitialPlayerResponse.adPlacements, undefined)
127.0.0.1##+js(json-prune-fetch-response, adPlacements playerAds, , propsToMatch, /player\.json/)
127.0.0.1##+js(trusted-replace-xhr-response, '"adPlacements"', '"no_ads"', player2.json)
127.0.0.1##+js(aost, somewhere)
EOF
    rm -f "$OUT/port"
    python3 -c "
import functools, http.server
h = functools.partial(http.server.SimpleHTTPRequestHandler, directory='$site')
s = http.server.ThreadingHTTPServer(('127.0.0.1', 0), h)
open('$OUT/port', 'w').write(str(s.server_address[1]))
s.serve_forever()" > "$OUT/http.log" 2>&1 &
    srv=$!
    i=0; while [ ! -s "$OUT/port" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    url=http://127.0.0.1:$(cat "$OUT/port")/player.html

    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS="uBlock suite=file://$OUT/list.txt" $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    last_title() { grep '^title' "$log" | tail -1 | cut -c7-; }
    titled() { i=0; while [ "$(last_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(last_title)" = "$1" ]; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "$TARGET/vnative --title scriptlets --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    check "$(yes_if 'titled "init=ad fetch=ad xhr=ad"')" "Protection off: every ad field reaches the page ($(last_title))"

    echo "protection on" >&9
    check "$(yes_if 'said "^  list uBlock suite 3/4 updated=[1-9]"')" "the list read: three of its four scriptlet rules carried"
    check "$(yes_if 'said "^  missing aost 1"')" "the one it lacks named in Protection's state"
    check "$(yes_if 'said "^protection on ready"')" "made ready"
    echo "reload" >&9
    check "$(yes_if 'titled "init=gone fetch=gone xhr=gone"')" "on: the first data's set, the fetch pruned, the XHR rewritten ($(last_title))"

    # From a blank page straight to the site (a page process of its own,
    # as a first visit is): its first load has the scriptlets already.
    echo "load about:blank" >&9
    sleep 0.5
    echo "load $url" >&9
    check "$(yes_if 'titled "init=gone fetch=gone xhr=gone"')" "the first load after a blank page has them ($(last_title))"

    echo "site 127.0.0.1 off" >&9
    echo "reload" >&9
    check "$(yes_if 'titled "init=ad fetch=ad xhr=ad"')" "off for the site: no scriptlet runs there ($(last_title))"
    echo "site 127.0.0.1 on" >&9
    echo "reload" >&9
    check "$(yes_if 'titled "init=gone fetch=gone xhr=gone"')" "on again ($(last_title))"

    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-

    # Started afresh straight at the site (the service gone, as when a
    # browser opens with the site in its first tab): the first load has them,
    # from the scriptlets kept on disk, before the lists are read again.
    sleep 5
    log=$OUT/vweb2.log
    fifo=$OUT/vweb2.in
    rm -f "$fifo" "$log"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill2.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=3 VERGENCE_PROTECTION_LISTS="uBlock suite=file://$OUT/list.txt" $TARGET/vweb open "\$1" $url <"$fifo" >"$log" 2>>"$OUT/vweb.err"
EOF
    vctl spawn "$TARGET/vnative --title scriptlets2 --size 800x600 --region 20,20,760,560 --embed-run 'sh $OUT/fill2.sh {token}'" >/dev/null
    check "$(yes_if 'titled "init=gone fetch=gone xhr=gone"')" "started afresh at the site: the first load has them ($(last_title))"
    echo "close" >&9
    said '^closed' >/dev/null
    exec 9>&-
    kill $srv 2>/dev/null
}
