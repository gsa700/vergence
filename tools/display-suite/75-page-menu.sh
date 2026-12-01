# Navigate's one menu and its page's right-click menu: the toolbar holds no
# menu button (the title bar's app button is the menu); a right click on a
# page offers Bookmark This Page, Save Page As, Take Screenshot and View
# Page Source beside Back, Forward and Reload. Super+Shift+4 with Space
# picks a window under a camera, not the arrow; Copy Link works while the
# page holds the keys; Super+Shift+5 with Window
# last chosen is ready at once and one click takes the window. Skipped
# where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    rm -f "$home/.local/state/vergence/navigate-tabs"
    page=$ROOT/tools/display-suite/web/page.html
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$page" >/dev/null
    has 'button "Bookmark This Page"' >/dev/null
    check "$(yes_if '! tree | grep -q "button \"Menu\""')" "no menu button in the toolbar: the app button is the menu"
    sleep 1
    set -- $(win_geo "web suite — Navigate")
    x=$1 y=$2
    vctl focus "$(w)" >/dev/null; sleep 0.3
    # A right click on the page's bare part, below its blocks.
    vctl pointer $((x + 700)) $((y + 650)) >/dev/null; sleep 0.3
    vctl press right >/dev/null; vctl release right >/dev/null
    sleep 1
    shot MEM-1 page-menu >/dev/null; sleep 2
    vctl key Escape >/dev/null; sleep 0.3
    check "$(yes_if '[ -n "$(nav_line)" ]')" "the page's menu opened and closed, Navigate still there"

    # Copy Link while the page has the keys: on the clipboard all the same
    # (the window's own program may copy), pasted into the address field.
    vctl pointer $((x + 300)) $((y + 600)) >/dev/null; vctl press left >/dev/null; vctl release left >/dev/null
    sleep 0.3
    vctl pointer $((x + 480)) $((y + 236)) >/dev/null; sleep 0.2
    vctl press right >/dev/null; vctl release right >/dev/null
    sleep 1
    shot MEM-1 link-menu >/dev/null; sleep 2
    # Its third line: Open Link in New Tab, Open Link in New Window, Copy Link.
    vctl pointer $((x + 560)) $((y + 236 + 76)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    sleep 0.5
    vctl key ctrl+l >/dev/null; sleep 0.3
    vctl key ctrl+v >/dev/null
    check "$(yes_if 'has "field \"Address\".*asks.html"')" "Copy Link with the page holding the keys: pasted into the address field"
    vctl key Escape >/dev/null

    # Super+Shift+4, Space: choosing a window, the pointer a camera.
    vctl pointer $((x + 500)) $((y + 400)) >/dev/null
    vctl key super+shift+4 >/dev/null; sleep 0.5
    vctl key space >/dev/null; sleep 0.3
    vctl pointer $((x + 520)) $((y + 420)) >/dev/null; sleep 0.6
    shot MEM-1 camera >/dev/null; sleep 2
    vctl key Escape >/dev/null; sleep 0.3

    # Super+Shift+5 with Window last chosen: ready at once, as the Mac's:
    # the window under the pointer lit, the camera, one click takes it.
    state=$home/.local/state/vergence
    mkdir -p "$state"
    keep=$(cat "$state/screenshots" 2>/dev/null)
    printf 'mode=window\n' >"$state/screenshots"
    pics=$home/Pictures/Screenshots
    before=$(find "$pics" -name '*.png' 2>/dev/null | wc -l)
    vctl pointer $((x + 520)) $((y + 420)) >/dev/null
    vctl key super+shift+5 >/dev/null; sleep 0.8
    vctl pointer $((x + 530)) $((y + 430)) >/dev/null; sleep 0.4
    shot MEM-1 bar-window >/dev/null; sleep 2
    vctl press left >/dev/null; vctl release left >/dev/null
    i=0; while [ "$(find "$pics" -name '*.png' 2>/dev/null | wc -l)" -le "$before" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '[ "$(find "$pics" -name "*.png" 2>/dev/null | wc -l)" -gt "$before" ]')" "Super+Shift+5 in Window mode: one click on the window takes it"
    # The test session's choices as they were.
    if [ -n "$keep" ]; then printf '%s\n' "$keep" >"$state/screenshots"; else rm -f "$state/screenshots"; fi
}
