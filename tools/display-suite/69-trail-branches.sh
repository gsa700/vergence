# Trails keep a branch: gone back and on by another link, the pages left
# stay on the trail (they gave way before), the new ones shown a step in
# under the page they came from; a right click on a branch's page removes
# it, the trail's own line left. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/share/vergence/web/trails" "$home/.local/state/vergence/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    # The first page follows a link to Old Way; come back to, to New Way
    # (pageshow: also when it comes back from the page cache).
    cat > "$site/a.html" <<'HTML'
<!doctype html><title>Branch Start</title><body><h1>start</h1>
<script>
addEventListener("pageshow", function () {
  var next = sessionStorage.getItem("been") ? "c.html" : "b.html";
  sessionStorage.setItem("been", "1");
  setTimeout(function () { location.href = next; }, 400);
});
</script></body>
HTML
    printf '<!doctype html><title>Old Way</title><h1>old</h1>\n' > "$site/b.html"
    printf '<!doctype html><title>New Way</title><h1>new</h1>\n' > "$site/c.html"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    w() { nav_line | cut -d' ' -f1; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" >/dev/null
    has 'field "Address"' >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" set "file://$site/a.html" >/dev/null
    vctl act "$(w)" "$(node 'field "Address"')" press >/dev/null
    check "$(yes_if 'titled "Old Way — Navigate"')" "a page followed a link ($(nav_title))"
    sleep 0.5
    press 'button "Back"'
    check "$(yes_if 'titled "New Way — Navigate"')" "back, and on by another link ($(nav_title))"
    vctl focus "$(w)" >/dev/null; sleep 0.3
    vctl key ctrl+t >/dev/null
    check "$(yes_if 'has "button \"Resume Branch Start\""')" "one trail on the start page"
    check "$(yes_if 'has "button \"Go to Old Way in Branch Start\""')" "the page left is kept"
    check "$(yes_if 'has "Go to New Way in Branch Start, where it was left"')" "the new branch, where it was left"
    sleep 0.6
    shot MEM-1 branch >/dev/null; sleep 2
    # A right click on the branch's page: its menu at the pointer; the third
    # line, Remove This Branch.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    gx=$1 gy=$2
    at=$(tree | grep -F 'Go to New Way in Branch Start, where it was left' | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) .*/\1 \2/')
    set -- $at
    # The tree's places are the window picture's, which Navigate draws under
    # its bar; the window's place is its content's, below the bar.
    barh=$(nav_line | sed -E 's/.* bar-h=([0-9]+).*/\1/')
    px=$((gx + $1 + 20)) py=$((gy + $2 - barh + 6))
    vctl pointer $px $py >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
    shot MEM-1 branch-menu >/dev/null; sleep 2
    vctl pointer $((px + 40)) $((py + 6 + 28 * 2 + 14)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    sleep 1
    shot MEM-1 branch-removed >/dev/null; sleep 2
    check "$(yes_if 'gone "Go to New Way in Branch Start, where it was left"')" "Remove This Branch: its page gone from the trail"
    check "$(yes_if 'has "button \"Go to Old Way in Branch Start\""')" "the trail's own line left"
}
