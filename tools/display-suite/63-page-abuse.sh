# Navigate keeps a page from flooding the person (security pass of
# 2026-11-30): a page showing dialogs in a loop is offered "Stop Dialogs from
# This Page" from the second one, and once stopped its loop runs on unseen;
# one click opening six tabs opens three, with a note saying so; a page
# going fullscreen is named in a notice with the way out, and F11 leaves.
# Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    state=$home/.local/state/vergence
    rm -f "$state/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    cat > "$site/abuse.html" <<'EOF'
<!doctype html><title>abuse</title>
<body style="margin:0;font:24px sans-serif">
<div id="a" style="height:200px;background:#fdd">alerts</div>
<div id="b" style="height:200px;background:#dfd">tabs</div>
<div id="c" style="height:200px;background:#ddf">fullscreen</div>
<script>
document.getElementById("a").onclick = function () {
  for (var n = 1; n <= 5; n++) { alert("number " + n); document.title = "alerts:" + n; }
};
document.getElementById("b").onclick = function () {
  for (var n = 0; n < 6; n++) window.open("b.html?" + n, "_blank");
  document.title = "opened";
};
document.getElementById("c").onclick = function () { document.documentElement.requestFullscreen(); };
</script>
</body>
EOF
    printf '<!doctype html><title>B</title><p>b</p>\n' > "$site/b.html"

    nav_line() { vctl windows | grep '"vergence-browser"' | grep -v '"A page"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    dialog() { vctl windows | grep '"A page"' | head -1 | cut -d' ' -f1; }
    opened() { i=0; while [ -z "$(dialog)" ] && [ $i -lt 60 ]; do sleep 0.1; i=$((i + 1)); done; [ -n "$(dialog)" ]; }
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$1" "$(node "$1" "$2")" press >/dev/null; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    tabs() { tail -n +2 "$state/navigate-tabs" 2>/dev/null | grep -c .; }
    tabs_are() { i=0; while [ "$(tabs)" != "$1" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(tabs)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    click() { vctl focus "$(w)" >/dev/null; sleep 0.2; vctl pointer $((x + 300)) $((y + 84 + $1)) >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser file://$site/abuse.html" >/dev/null
    check "$(yes_if 'titled "abuse — Navigate"')" "the page opens ($(nav_title))"
    sleep 0.8
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2

    # Dialogs in a loop: the first as ever; the second offers to stop them.
    click 100
    check "$(yes_if opened)" "a page's first dialog"
    d=$(dialog)
    check "$(yes_if '! vctl tree "$d" | grep -q "Stop dialogs"')" "with no offer to stop (one is not a loop)"
    press "$d" 'button "OK"'
    i=0; while [ "$(dialog)" = "$d" ] && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if opened)" "the next dialog of the loop"
    d=$(dialog)
    check "$(yes_if 'vctl tree "$d" | grep -q "Stop dialogs from this page"')" "offers Stop Dialogs from This Page"
    sleep 0.4
    shot MEM-1 stop-dialogs >/dev/null
    press "$d" 'button "Stop dialogs from this page"'
    check "$(yes_if 'titled "alerts:5 — Navigate"')" "stopped: the loop runs on to its end unseen ($(nav_title))"
    check "$(yes_if '[ -z "$(dialog)" ]')" "and no dialog is left"

    # One click, six windows asked for: three tabs, a note.
    click 300
    check "$(yes_if 'titled "B — Navigate"')" "the page asked for six tabs, the first in front ($(nav_title))"
    check "$(yes_if 'tabs_are 4')" "three opened, the rest not ($(tabs) tabs)"
    check "$(yes_if 'has "tried to open more tabs"')" "a note in front says so"
    # Back to the page that asked (the three closed).
    for n in 1 2 3; do vctl focus "$(w)" >/dev/null; vctl key ctrl+w >/dev/null; sleep 0.4; done
    check "$(yes_if 'titled "opened — Navigate"')" "the asking page again ($(nav_title))"

    # Fullscreen: named, the way out told; F11 leaves.
    click 500
    check "$(yes_if 'has "is full screen. Press Esc or F11 to leave"')" "a page fullscreen is named in a notice, with the way out"
    sleep 0.6
    f=$(shot MEM-1 fullscreen)
    # Seen, not only in the tree: the notice's card in the top middle of the
    # screen, darker than the page's white there.
    seen=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$f')
w = img[0]
px = region.region(img, w // 2 - 150, 20, 300, 60)
print(sum(1 for p in px if p[0] < 200 or p[1] < 200 or p[2] < 200))")
    check "$(yes_if "[ ${seen:-0} -gt 200 ]")" "the notice is drawn over the page ($seen dark points)"
    vctl key F11 >/dev/null
    check "$(yes_if 'has "field \"Address\""')" "F11 leaves it: the toolbar is back"
}
