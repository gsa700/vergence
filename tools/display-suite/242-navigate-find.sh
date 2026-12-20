# Navigate's Find in Page. Ctrl+F opens a bar under the toolbar with the
# keyboard in its field; what is typed is looked for in the page and the bar
# says how many were found; capitals can be told apart; words that are not
# there are said so; Escape closes the bar and the page has the keyboard
# again; Ctrl+G with no bar opens it.
scenario() {
    site=$OUT/site; rm -rf "$site"; mkdir -p "$site"
    cat > "$site/find.html" <<'EOF'
<!doctype html><html><head><title>Find Page</title></head><body style="font-size:28px">
<p>A kestrel hovers over the field.</p>
<p>The second kestrel waits on a post; a third kestrel calls.</p>
<p>Kestrel, said the sign, with a capital.</p>
</body></html>
EOF
    port=$(free_port)
    (cd "$site" && exec python3 -I -m http.server --bind 127.0.0.1 "$port") > "$OUT/site.log" 2>&1 &
    site_pid=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid 2>/dev/null; return; }
    nav() { vctl windows | grep '"vergence-browser"' | head -1 | cut -d' ' -f1; }
    titled() { vctl windows | grep '"vergence-browser"' | grep -q "\"$1 — Navigate\""; }
    tree() { vctl tree "$(nav)"; }
    has() { tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    field() { tree | grep -E 'field "Find in page"' | head -1; }
    vctl spawn "env VERGENCE_WEB_LINGER=1 $TARGET/vergence-browser http://127.0.0.1:$port/find.html" > /dev/null
    wait_for 15 win_up vergence-browser || { check 0 "Navigate"; kill $site_pid 2>/dev/null; return; }
    wait_for 15 titled "Find Page"
    vctl focus "$(nav)" > /dev/null; sleep 0.5
    check "$(yes_if "[ -z \"\$(field)\" ]")" "no bar until it is asked for"
    shot MEM-1 before > /dev/null

    vctl key ctrl+f > /dev/null
    wait_for 5 eval '[ -n "$(field)" ]'
    check "$(yes_if "field | grep -q focused")" "Ctrl+F opens the bar, the keyboard in its field"
    vctl type "kestrel" > /dev/null
    wait_for 5 has 'label "4 found"'
    check "$(yes_if "field | grep -q '= \"kestrel\"' && has 'label \"4 found\"'")" "what is typed is looked for, and the bar says how many (4, capital or not)"
    sleep 0.5
    shot MEM-1 found > /dev/null
    vctl act "$(nav)" "$(node 'button "Next match"')" press > /dev/null; sleep 0.4
    vctl act "$(nav)" "$(node 'button "Previous match"')" press > /dev/null; sleep 0.4
    check "$(yes_if "has 'label \"4 found\"'")" "the next match and the one before: the count stands"
    vctl act "$(nav)" "$(node 'button "Match case"')" press > /dev/null
    wait_for 5 has 'label "3 found"'
    check "$(yes_if "has 'label \"3 found\"'")" "capitals told apart: three, the capital one left out"
    vctl act "$(nav)" "$(node 'field "Find in page"')" set "zebra" > /dev/null
    wait_for 5 has 'label "Not found"'
    check "$(yes_if "has 'label \"Not found\"'")" "words that are not in the page are said so"
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl act "$(nav)" "$(node 'field "Find in page"')" focus > /dev/null; sleep 0.3
    vctl key Escape > /dev/null
    wait_for 5 eval '[ -z "$(field)" ]'
    check "$(yes_if "[ -z \"\$(field)\" ]")" "Escape closes the bar"
    vctl key ctrl+g > /dev/null
    wait_for 5 eval '[ -n "$(field)" ]'
    check "$(yes_if "[ -n \"\$(field)\" ]")" "Ctrl+G with no bar opens it"
    vctl act "$(nav)" "$(node 'button "Close Find"')" press > /dev/null
    wait_for 5 eval '[ -z "$(field)" ]'
    check "$(yes_if "[ -z \"\$(field)\" ]")" "and its own button closes it"
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    kill $site_pid 2>/dev/null
}
