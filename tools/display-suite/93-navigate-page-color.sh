# Navigate look milestone 1, step 6: Mood Lighting, the page's color. Navigate's toolbar
# takes the front page's tone (vergence-look's palette, as AlbumWall's play
# bar takes a cover's) and gives it to the server for the tab in front, so
# the tab and the toolbar are one color, the bookmarks bar a deeper step of
# it above a hairline: a page's theme-color, a colored band
# across a page's top (mixed at full strength, set here: the default 40%
# is too subtle to tell colors apart by, from the toolbar's own color, a
# soft tone of the accent: here the default blue), and a plain
# white page in that tone alone; a
# page with no theme-color colored by what is in view (a picture), and
# again, faded to, once scrolled to another; and
# with Mood Lighting turned off in Settings > Pages, the accent's tone at
# once, and the choice kept; its transition chosen and kept; a site's own
# color (off by default, on here from the start) turned off (the theme-color
# page then takes its colors in view, white: the accent's tone), and on
# again, kept. And the address field
# lets go of the keyboard when a click in the page takes it.
# Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    state=$HEADLESS_HOME/.local/state/vergence
    prefs=$state/navigate-prefs
    mkdir -p "$state"
    rm -f "$state/navigate-tabs" "$prefs"
    marks=$HEADLESS_HOME/.local/share/vergence/web/bookmarks
    mkdir -p "$(dirname "$marks")"
    printf 'vergence-bookmarks 1\nlast 3\nmark 3 1 0 file://%s/color-plain.html A bookmark\n' "$web" >"$marks"
    # Full strength, and the quickest transition (2 s) to wait for: a
    # page's first color fades in too.
    printf 'bookmarks-bar on\npage-color-level 100\npage-color-transition quick\npage-color-site on\n' >"$prefs"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # avg <shot> <x> <y> <w> <h>: the mean color there.
    avg() { python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, $4, $5)
print(*(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"; }
    # near <a> <b>: two colors within 8 of each other in every channel.
    near() { python3 -c "
a = [int(v) for v in '$1'.split()]; b = [int(v) for v in '$2'.split()]
raise SystemExit(0 if len(a) == 3 and len(b) == 3 and all(abs(x - y) <= 8 for x, y in zip(a, b)) else 1)"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $web/color-theme.html" >/dev/null
    check "$(yes_if 'titled "color theme — Navigate"')" "Navigate opens the first page ($(nav_title))"
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 w=$3 h=$4
    # Where the page starts: its green mark is 300 points down its left edge.
    sleep 3.5
    s=$(shot MEM-1 theme)
    oy=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
for yy in range($y, $y + $h):
    p = region.region(img, $x + 4, yy, 1, 1)[0]
    if p[1] > 200 and p[0] < 60 and p[2] < 60:
        print(yy - 300); sys.exit()
print(-1)")
    check "$(yes_if "[ $oy -gt $y ]")" "the page found under the toolbar (its top at $((oy - y)))"
    # Its picture (the dock's picker, Alt+Tab) shows the page, at the
    # picture's scale, not a hole where the page's window fills Navigate's
    # region: the page's green mark is in it, at its left edge.
    nav=$(nav_line | cut -d' ' -f1)
    rm -f "$SHOTS/thumb-$nav.png"
    vctl thumb "$nav" 480 >/dev/null
    i=0; while [ ! -s "$SHOTS/thumb-$nav.png" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done
    mark=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$SHOTS/thumb-$nav.png')
w, h = img[0], img[1]
for yy in range(h):
    for xx in range(w // 8):
        p = region.region(img, xx, yy, 1, 1)[0]
        if p[1] > 180 and p[0] < 90 and p[2] < 90 and p[3] > 250:
            print(xx, yy, 'of', w, h); sys.exit()
print('none in', w, h)" 2>/dev/null || echo error)
    check "$(yes_if "echo '$mark' | grep -q ' of '")" "Navigate's window picture shows its page (the page's mark at $mark)"
    # The strip: at the window's right edge, above the bookmarks bar (30
    # points, its last the hairline) above the page; the tab in front: in the
    # server's bar (above the window's own top), past its title.
    strip() { avg "$1" $((x + w - 6)) $((oy - 44)) 3 6; }
    marksbar() { avg "$1" $((x + w - 6)) $((oy - 14)) 3 6; }
    hairline() { avg "$1" $((x + w - 40)) $((oy - 1)) 30 1; }
    tab() { avg "$1" $((x + 360)) $((y - 12)) 6 6; }
    st=$(strip "$s") tb=$(tab "$s")
    set -- $st
    check "$(yes_if "[ ${1:-0} -gt $(( ${3:-0} + 25 )) ]")" "a theme-color (#c4552f): the toolbar in its warm tone ($st)"
    check "$(yes_if "near '$tb' '$st'")" "and the tab in front the same color ($tb)"
    # The address field across the toolbar: its star near the right end
    # (the shield and its margins past it), not after a few letters.
    star=$(tree | grep -E 'button "(Bookmark This Page|Edit This Bookmark)"' | head -1 | sed -nE 's/.* at (-?[0-9]+),.*/\1/p')
    check "$(yes_if "[ -n '$star' ] && [ '${star:-0}' -gt $((w - 140)) ]")" "the address field across the toolbar (its star at $star of $w)"
    mb=$(marksbar "$s") hl=$(hairline "$s")
    check "$(yes_if "python3 -c \"
s = [int(v) for v in '$st'.split()]; m = [int(v) for v in '$mb'.split()]; h = [int(v) for v in '$hl'.split()]
# Frosted: its deeper tone over the white page's frost, so a shade apart from
# the strip (lighter here, over white) and still of the page's warm color.
apart = sum(abs(a - b) for a, b in zip(s, m)) > 15
warm = m[0] > m[2] + 8
raise SystemExit(0 if apart and warm and sum(h) < sum(m) - 20 else 1)\"")" "the bookmarks bar a frosted shade of it ($mb), a hairline under it ($hl)"

    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null
    sleep 0.3
    # The keyboard in the address field (Ctrl+L), then a click in the page:
    # the field lets it go, no caret left in it.
    address() { tree | grep -F 'field "Address"' | head -1; }
    vctl key ctrl+l >/dev/null
    i=0; while ! address | grep -q focused && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if 'address | grep -q focused')" "Ctrl+L: the address field has the keyboard ($(address))"
    vctl pointer $((x + 120)) $((oy + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "color header — Navigate"')" "the second page ($(nav_title))"
    i=0; while address | grep -q focused && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if '! address | grep -q focused')" "a click in the page: the address field let the keyboard go ($(address))"
    sleep 3.5
    s=$(shot MEM-1 header)
    st=$(strip "$s") tb=$(tab "$s")
    set -- $st
    check "$(yes_if "[ ${2:-0} -gt $(( ${1:-0} + 15 )) ] && [ ${3:-0} -gt $(( ${1:-0} + 15 )) ]")" "a teal band across its top: the toolbar teal ($st)"
    check "$(yes_if "near '$tb' '$st'")" "and the tab in front with it ($tb)"

    vctl pointer $((x + 120)) $((oy + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "color plain — Navigate"')" "the third page ($(nav_title))"
    sleep 3.5
    s=$(shot MEM-1 plain)
    st=$(strip "$s")
    tb=$(tab "$s")
    set -- $st
    check "$(yes_if "[ ${3:-0} -gt $(( ${1:-0} + 20 )) ] && near '$tb' '$st'")" "a plain white page: the accent's soft blue, the tab with it ($st, $tb)"
    plain=$st

    # Its content's color: an orange picture in view; scrolled to the
    # bottom, a green one.
    vctl pointer $((x + 120)) $((oy + 190)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    check "$(yes_if 'titled "color content — Navigate"')" "a page with no theme-color ($(nav_title))"
    sleep 3.5
    s=$(shot MEM-1 content)
    st=$(strip "$s") tb=$(tab "$s")
    set -- $st
    check "$(yes_if "[ ${1:-0} -gt $(( ${3:-0} + 20 )) ] && [ ${1:-0} -gt $(( ${2:-0} + 10 )) ]")" "its orange picture in view: the toolbar orange ($st)"
    check "$(yes_if "near '$tb' '$st'")" "and the tab in front ($tb)"
    vctl pointer $((x + 700)) $((oy + 600)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.2
    n=0; while [ $n -lt 6 ]; do vctl key Page_Down >/dev/null; n=$((n + 1)); done
    sleep 3.5
    s=$(shot MEM-1 scrolled)
    st=$(strip "$s") tb=$(tab "$s")
    set -- $st
    check "$(yes_if "[ ${2:-0} -gt $(( ${1:-0} + 15 )) ] && [ ${2:-0} -gt $(( ${3:-0} + 10 )) ]")" "scrolled to the green picture: the toolbar green ($st)"
    check "$(yes_if "near '$tb' '$st'")" "and the tab in front with it ($tb)"
    vctl act "$(nav_line | cut -d' ' -f1)" "$(node 'button "Back"')" press >/dev/null
    titled "color plain — Navigate"

    # Back to the theme-color page, then the setting: its switch and its
    # strength in Settings > Pages; turned off, the toolbar the accent's tone.
    vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl act "$(nav_line | cut -d' ' -f1)" "$(node 'button "Back"')" press >/dev/null
    titled "color header — Navigate"
    vctl act "$(nav_line | cut -d' ' -f1)" "$(node 'button "Back"')" press >/dev/null
    check "$(yes_if 'titled "color theme — Navigate"')" "back to the first page ($(nav_title))"
    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Pages"')" press >/dev/null
    check "$(yes_if 'has "switch \"Mood Lighting\""')" "Settings > Pages: Mood Lighting's switch"
    check "$(yes_if 'has "slider \"Mood Lighting strength\""')" "and its strength"
    check "$(yes_if 'has "choice \"Mood Lighting transition\" = \"Quick\""')" "and its transition, Quick as set"
    sleep 0.6
    shot MEM-1 settings >/dev/null
    # Slow chosen and kept, then Quick again (Slow is 12 s: the fade that
    # turning off begins would outlast the check after it; and the choice
    # is dimmed once Mood Lighting is off).
    vctl act "$sw" "$(node 'choice "Mood Lighting transition"')" choose Slow >/dev/null
    i=0; while ! grep -q '^page-color-transition slow' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^page-color-transition slow' '$prefs'")" "Slow chosen, and kept"
    vctl act "$sw" "$(node 'choice "Mood Lighting transition"')" choose Quick >/dev/null
    i=0; while ! grep -q '^page-color-transition quick' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    # A site's own color off: the theme-color page (white) takes the colors
    # in view, the accent's tone; on again, its warm tone.
    check "$(yes_if 'has "switch \"Mood Lighting site colors\".*on"')" "and a site's own color, on as set"
    vctl act "$sw" "$(node 'switch "Mood Lighting site colors"')" press >/dev/null
    i=0; while grep -q '^page-color-site' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ -s '$prefs' ] && ! grep -q '^page-color-site' '$prefs'")" "a site's own color turned off, the default (no line kept)"
    sleep 2.6
    s=$(shot MEM-1 site-off)
    st=$(strip "$s")
    check "$(yes_if "near '$st' '$plain'")" "the theme-color page by its colors in view: white, the accent's tone ($st)"
    vctl act "$sw" "$(node 'switch "Mood Lighting site colors"')" press >/dev/null
    i=0; while ! grep -q '^page-color-site on' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^page-color-site on' '$prefs'")" "a site's own color turned on, and kept"
    sleep 2.6
    s=$(shot MEM-1 site-on)
    st=$(strip "$s")
    set -- $st
    check "$(yes_if "[ ${1:-0} -gt $(( ${3:-0} + 25 )) ]")" "on again: its theme-color's warm tone ($st)"
    vctl act "$sw" "$(node 'switch "Mood Lighting"')" press >/dev/null
    i=0; while ! grep -q '^page-color off' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^page-color off' '$prefs'")" "turned off, and kept"
    sleep 2.6
    s=$(shot MEM-1 turned-off)
    st=$(strip "$s")
    check "$(yes_if "near '$st' '$plain'")" "the theme-color page's toolbar the accent's tone (a fade under way ends there) ($st)"

    # Another accent chosen (Settings writes desktop.toml): the toolbar,
    # Mood Lighting off, follows it while open, as every window does.
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '%s\n\n[appearance]\naccent = "#c01c28"\n' "$kept" >"$cfg"
    sleep 3.5
    s=$(shot MEM-1 accent-red)
    st=$(strip "$s")
    set -- $st
    check "$(yes_if "[ ${1:-0} -gt $(( ${3:-0} + 15 )) ]")" "another accent chosen: the toolbar its tone, while open ($st)"
    printf '%s\n' "$kept" >"$cfg"

    rm -f "$prefs" "$state/navigate-tabs"
}
