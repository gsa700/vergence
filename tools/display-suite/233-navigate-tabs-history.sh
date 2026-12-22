# A tab of the last session comes back with its history. Three pages reached
# one from another; Navigate ended from outside (as a logout or a crash ends
# it) and started again: the tab shows the page it was left at, Back and
# Forward go where they went, the trail it was on goes on (no second trail
# like it, its pages' times as they were: giving a tab back is not a visit,
# and when it was picked up again is kept), and Clear History, everything,
# takes the tabs' kept histories and the open tabs with it.
scenario() {
    site=$OUT/site
    rm -rf "$site"; mkdir -p "$site"
    for p in "a b" "b c" "c a"; do
        set -- $p
        up=$(echo "$1" | tr a-c A-C)
        printf '<!doctype html><html><head><title>Page %s</title></head><body style="margin:0"><a href="%s.html" style="display:block;width:600px;height:300px;font-size:60px">on from %s</a></body></html>\n' "$up" "$2" "$up" > "$site/$1.html"
    done
    port=$(free_port)
    (cd "$site" && exec python3 -I -m http.server --bind 127.0.0.1 "$port") > "$OUT/site.log" 2>&1 &
    site_pid=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid 2>/dev/null; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    rm -rf "$state/navigate-tabs" "$state/navigate-tabs.states"
    # The browser's window (its settings window is the program's too).
    nav_title() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1 | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { [ "$(nav_title)" = "$1 — Navigate" ]; }
    nav_pid() { vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    # Ended from outside, and the web service with it (it stays a moment
    # after its last program: 1 s here), so the next start is a new sitting.
    end() {
        pid=$(nav_pid)
        case "$pid" in *[!0-9]* | '') ;; *) kill -9 "$pid" 2>/dev/null ;; esac
        wait_for 10 not win_up vergence-browser
        wait_for 20 not spgrep -x vergence-web
        sleep 0.5
    }
    start() { vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser $1" > /dev/null; wait_for 15 win_up vergence-browser; }
    # The link fills the page's top left: 600 by 300, under the toolbar.
    follow() {
        set -- $(app_geo vergence-browser)
        vctl pointer $(($1 + 200)) $(($2 + 48 + 150)) > /dev/null; sleep 0.3
        vctl press left > /dev/null; vctl release left > /dev/null
    }
    trails=$(find "$HEADLESS_HOME" -name trails -path '*web*' 2>/dev/null | head -1)
    [ -n "$trails" ] && : > "$trails"

    start "http://127.0.0.1:$port/a.html"
    wait_for 15 titled "Page A"
    follow; wait_for 10 titled "Page B"
    follow; wait_for 10 titled "Page C"
    check "$(yes_if "titled 'Page C'")" "three pages reached, each from the one before"
    # Kept with the tabs (written at most every few seconds).
    wait_for 12 test -s "$state/navigate-tabs.states/0"
    check "$(yes_if "[ -s '$state/navigate-tabs.states/0' ] && [ \"\$(stat -c %a '$state/navigate-tabs.states/0')\" = 600 ]")" "the tab's history is kept beside the session file, the person's alone"
    end
    trails=$(find "$HEADLESS_HOME" -name trails -path '*web*' 2>/dev/null | head -1)
    cp "$trails" "$OUT/trails-before.txt" 2>/dev/null
    before=$(grep -c '^trail ' "$OUT/trails-before.txt")
    at_before=$(grep '^at ' "$OUT/trails-before.txt" | tail -1)

    # What a write cut short leaves: a whole copy of the history or the tabs,
    # under a name of its own (no process has this number).
    web=$(dirname "$trails")
    cp "$trails" "$web/trails.4294967295.1.part"
    cp "$state/navigate-tabs" "$state/navigate-tabs.4294967295.1.part"

    # Started again with nothing asked: the tab as it was left.
    start ""
    wait_for 20 titled "Page C"
    check "$(yes_if "titled 'Page C'")" "started again: the tab shows the page it was left at"
    check "$(yes_if "[ ! -e '$web/trails.4294967295.1.part' ] && [ ! -e '$state/navigate-tabs.4294967295.1.part' ]")" "what a write cut short left of the history and the tabs is removed"
    sleep 2
    end
    cp "$trails" "$OUT/trails-after.txt" 2>/dev/null
    after=$(grep -c '^trail ' "$OUT/trails-after.txt")
    at_after=$(grep '^at ' "$OUT/trails-after.txt" | tail -1)
    echo "  .. trails $before then $after; times [$at_before] then [$at_after]; $(grep '^resumed ' "$OUT/trails-after.txt" | tail -1)" >&2
    check "$(yes_if "[ '$before' -ge 1 ] && [ '$after' = '$before' ]")" "it goes on with the trail it was on: no second trail like it ($before, then $after)"
    check "$(yes_if "[ -n '$at_before' ] && [ '$at_after' = '$at_before' ]")" "its pages keep the times they were reached: giving a tab back is not a visit"
    check "$(yes_if "[ \"\$(grep -c '^resumed ' '$OUT/trails-after.txt')\" = 1 ]")" "and when it was picked up again is kept with the trail"

    # Back and Forward, as they went.
    start ""
    wait_for 20 titled "Page C"
    vctl focus "$(app_index vergence-browser)" > /dev/null; sleep 0.4
    vctl key alt+Left > /dev/null; wait_for 10 titled "Page B"
    check "$(yes_if "titled 'Page B'")" "Back goes to the page before"
    vctl key alt+Left > /dev/null; wait_for 10 titled "Page A"
    check "$(yes_if "titled 'Page A'")" "and to the one before that"
    vctl key alt+Right > /dev/null; wait_for 10 titled "Page B"
    check "$(yes_if "titled 'Page B'")" "Forward comes back"
    shot MEM-1 back > /dev/null

    # Clear History, everything: clear means clear. The dialog says what
    # goes; the tabs' kept histories go, and the open tabs with them.
    wait_for 12 test -s "$state/navigate-tabs.states/0"
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    vctl key ctrl+, > /dev/null
    wait_for 8 win_up "Navigate Settings"
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Bookmarks & History"')" press > /dev/null; sleep 0.6
    vctl act "$sw" "$(node 'button "Clear History"')" reveal > /dev/null; sleep 0.3
    vctl act "$sw" "$(node 'button "Clear History"')" press > /dev/null; sleep 0.5
    wait_for 5 has 'keep their Back and Forward until they are closed'
    check "$(yes_if "has 'keep their Back and Forward until they are closed'")" "a part of history: the dialog says the open tabs keep their Back and Forward"
    vctl act "$sw" "$(node 'choice "Clear how far back"')" choose Everything > /dev/null; sleep 0.5
    wait_for 5 has 'Clearing everything also closes the tabs open now'
    check "$(yes_if "has 'Clearing everything also closes the tabs open now'")" "everything: the dialog says the open tabs go too"
    shot MEM-1 clear-dialog > /dev/null
    vctl act "$sw" "$(node 'button "Clear History now"')" press > /dev/null
    wait_for 10 has 'text field "Address" = ""'
    tabs=$(vctl bar "$(vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1 | cut -d' ' -f1)" | grep -c '^tab ')
    check "$(yes_if "has 'text field \"Address\" = \"\"' && not has 'web view \"Page' && [ '$tabs' = 1 ]")" "cleared: one new tab, the others gone ($tabs)"
    check "$(yes_if "[ ! -e '$state/navigate-tabs.states/0' ]")" "and the tabs' kept histories with them"
    sleep 0.5
    shot MEM-1 cleared > /dev/null
    end
    left=$(grep -c '^trail ' "$trails" 2>/dev/null)
    check "$(yes_if "[ '$left' = 0 ]")" "no trail is left ($left)"
    kill $site_pid 2>/dev/null
}
