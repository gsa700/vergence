# Start page milestone 1, step 4: Trails. A page that leads to the next (by
# its own script, as a followed link does) and that one to a third: one
# trail, named from its first page, its pages in order and where it was
# left shown on a new tab's start page. An address typed: a second trail.
# A trail renamed, closed (to the archive, found there by words), resumed
# from it (open again, its last page shown), and kept for the next start,
# in a file of the person's own. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/share/vergence/web/trails" "$home/.local/state/vergence/navigate-tabs" \
        "$home/.local/state/vergence/navigate-hints"
    site=$OUT/site
    mkdir -p "$site"
    page() { # page <file> <title> [next]
        go=""
        [ -n "${3:-}" ] && go="<script>setTimeout(function () { location.href = '$3'; }, 400);</script>"
        printf '<!doctype html><title>%s</title><body><h1>%s</h1>%s</body>\n' "$2" "$2" "$go" > "$site/$1"
    }
    page a.html "Trail A" b.html
    page b.html "Trail B" c.html
    page c.html "Trail C"
    page d.html "Other Thing"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    w() { nav_line | cut -d' ' -f1; }
    open_address() {
        vctl act "$(w)" "$(node 'field "Address"')" set "$1" >/dev/null
        vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    }
    new_tab() { vctl focus "$(w)" >/dev/null; sleep 0.3; vctl key ctrl+t >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "gather here as a trail"')" "no trails yet: the start page says what they will be"

    open_address "file://$site/a.html"
    check "$(yes_if 'titled "Trail C — Navigate"')" "a page leads to a second, and that to a third ($(nav_title))"
    new_tab
    check "$(yes_if 'has "button \"Resume Trail A\""')" "one trail, named from its first page, with Resume"
    check "$(yes_if 'has "Go to Trail C in Trail A, where it was left"')" "its pages in order, where it was left marked"
    check "$(yes_if 'has "button \"Go to Trail B in Trail A\""')" "the page between them on it"

    open_address "file://$site/d.html"
    check "$(yes_if 'titled "Other Thing — Navigate"')" "an address typed in the field ($(nav_title))"
    new_tab
    check "$(yes_if 'has "button \"Resume Other Thing\""')" "starts a second trail"
    check "$(yes_if 'has "button \"Resume Trail A\""')" "the first still there"
    sleep 0.6
    shot MEM-1 trails >/dev/null

    vctl act "$(w)" "$(node 'button "Rename Trail A"')" press >/dev/null
    check "$(yes_if 'has "field \"Trail name\""')" "Rename: a field for the trail's name"
    vctl act "$(w)" "$(node 'field "Trail name"')" set "Power supplies" >/dev/null
    vctl act "$(w)" "$(node 'field "Trail name"')" press >/dev/null
    check "$(yes_if 'has "button \"Resume Power supplies\""')" "renamed"

    vctl act "$(w)" "$(node 'button "Close Power supplies"')" press >/dev/null
    check "$(yes_if 'gone "button \"Resume Power supplies\""')" "Close: gone from the open trails"
    check "$(yes_if 'has "1 closed trail"')" "and in the archive"
    vctl act "$(w)" "$(node 'field "Search closed trails"')" set "trail c" >/dev/null
    check "$(yes_if 'has "button \"Resume Power supplies\""')" "found there by a page's words"
    vctl act "$(w)" "$(node 'field "Search closed trails"')" set "nothing like it" >/dev/null
    check "$(yes_if 'has "No closed trail has those words."')" "and not by words it lacks"
    vctl act "$(w)" "$(node 'field "Search closed trails"')" set "power" >/dev/null
    has 'button "Resume Power supplies"' >/dev/null
    sleep 0.4
    shot MEM-1 archive >/dev/null
    vctl act "$(w)" "$(node 'button "Resume Power supplies"')" press >/dev/null
    check "$(yes_if 'titled "Trail C — Navigate"')" "Resume: the tab back where it was left ($(nav_title))"
    new_tab
    check "$(yes_if 'has "button \"Resume Power supplies\""')" "and the trail open again"

    # Closed by the person, tab by tab: the trails kept for the next start.
    i=0; while [ -n "$(nav_line)" ] && [ $i -lt 10 ]; do vctl focus "$(w)" >/dev/null; vctl key ctrl+w >/dev/null; sleep 0.3; i=$((i + 1)); done
    f=$home/.local/share/vergence/web/trails
    i=0; while ! grep -q 'Power supplies' "$f" 2>/dev/null && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q 'Power supplies' '$f'")" "the trails kept as the web service ends"
    check "$(yes_if "[ \"\$(stat -c %a '$f' 2>/dev/null || stat -f %Lp '$f')\" = 600 ]")" "in a file of the person's own"
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"Resume Power supplies\""')" "and there at the next start"
}
