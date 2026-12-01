# History, through the web service: a page reached in a view that makes
# trails is in history with when it was reached, beside the trails kept
# from before; newest first, each page once, found by words. Kept for a time
# set, older pages go; cleared from a time on, named trails kept whole or
# not, every program told. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    web=$home/.local/share/vergence/web
    settings=$home/.config/vergence/protection
    page=$ROOT/tools/display-suite/web/page.html
    log=$OUT/vweb.log
    fifo=$OUT/vweb.in
    rm -f "$fifo" "$log" "$web/trails" "$settings"
    mkdir -p "$web"
    now=$(date +%s)
    # Kept from before: a page of long ago, one of an hour ago, and a trail
    # the person named, two hours ago.
    {
        echo "trail 1 closed $((now - 3600)) 1 "
        echo "page https://old.example/ Long ago"
        echo "page https://recent.example/ An hour ago"
        echo "at $((now - 90 * 86400)) $((now - 3600))"
        echo "trail 2 closed $((now - 7200)) 0 Radio trip"
        echo "page https://named.example/ Kept by name"
        echo "at $((now - 7200))"
    } >"$web/trails"
    mkfifo "$fifo"
    exec 9<>"$fifo"
    cat >"$OUT/fill.sh" <<EOF
#!/bin/sh
exec env VERGENCE_WEB_LINGER=2 $TARGET/vweb open "\$1" file://$page --trails <"$fifo" >>"$log" 2>>"$OUT/vweb.err"
EOF
    said() { i=0; while ! grep -q "$1" "$log" 2>/dev/null && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; grep -q "$1" "$log" 2>/dev/null; }
    ask() { : >"$log"; echo "$1" >&9; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vnative --title web-host --size 800x600 --region 40,60,720,500 --embed-run 'sh $OUT/fill.sh {token}'" >/dev/null
    said '^progress 1.00 done' >/dev/null
    sleep 0.5

    ask "history"
    check "$(yes_if 'said "^visits 0 4 end days=0"')" "four pages in history: the one just reached and three kept"
    said '^  visit' >/dev/null
    first=$(grep -m1 '^  visit' "$log")
    check "$(yes_if "echo '$first' | grep -q 'page.html'")" "the page just reached first ($first)"
    check "$(yes_if "grep -q '^  visit $((now - 90 * 86400)) 1 https://old.example/ Long ago' '$log'")" "a kept page with when it was reached"

    ask "history 0 kept NAME"
    check "$(yes_if 'said "^visits 0 1 end" && grep -q named.example "$log"')" "found by words in its title, any case"

    ask "historydays 30"
    sleep 0.3
    ask "history"
    check "$(yes_if 'said "^visits 0 3 end days=30"')" "kept for 30 days: the page of long ago gone"
    check "$(yes_if "grep -q '^history-days 30' '$settings'")" "the time kept in the settings"
    check "$(yes_if "! grep -q old.example '$web/trails'")" "and gone from the trails' file"

    # The last three hours cleared, named trails kept: the named one stays.
    ask "clearhistory $((now - 3 * 3600)) keepnamed"
    check "$(yes_if 'said "^historycleared"')" "cleared: the program told"
    ask "history"
    check "$(yes_if 'said "^visits 0 1 end" && grep -q named.example "$log"')" "only the named trail's page left"
    ask "clearhistory 0"
    said '^historycleared' >/dev/null
    ask "history"
    check "$(yes_if 'said "^visits 0 0 end"')" "all of it cleared"

    # The test session's home as the other scenarios expect it.
    ask "historydays 0"
    sleep 0.3
    ask "close"
    exec 9>&-
    # The service writes its trails as it ends: gone first, then the file.
    i=0; while pgrep -f "$TARGET/vergence-web\$" >/dev/null && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done
    rm -f "$fifo" "$web/trails"
}
