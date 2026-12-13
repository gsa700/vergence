# Navigate's start page: Trails from its top in the wide column, the Privacy
# Report and What changed beside them in the narrow one; no more trails
# than the most set in Settings (navigate-prefs' trails-shown), Show all for
# the rest and Show fewer back; each part folded away with Hide beside its
# name, and kept so. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HEADLESS_HOME
    marks=$home/.local/share/vergence/web/bookmarks
    state=$home/.local/state/vergence
    prefs=$state/navigate-prefs
    site=$OUT/site
    mkdir -p "$(dirname "$marks")" "$state" "$site"
    # The hints as on a first start (58 leaves them used up): the arrow shows.
    rm -f "$state/navigate-tabs" "$state/navigate-hints" "$home/.local/share/vergence/web/trails"
    # Four pages, a bookmark for each: opened from the start page, each is
    # an errand of its own, so a trail of its own.
    {
        echo "vergence-bookmarks 1"
        echo "last 6"
        for n in 1 2 3 4; do
            printf '<!doctype html><title>Errand %s</title><p>errand %s' "$n" "$n" >"$site/e$n.html"
            echo "mark $((n + 2)) 1 0 file://$site/e$n.html Errand $n"
        done
    } >"$marks"
    printf 'trails-shown 3\n' >"$prefs"

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    resumes() { tree | grep -c 'button "Resume Errand'; }
    # Where a part's name is on the start page: its left edge.
    left_of() { tree | grep -F "$1" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) .*/\1/'; }
    top_of() { tree | grep -F "$1" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) .*/\2/'; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser" >/dev/null
    check "$(yes_if 'has "button \"bookmark Errand 1\""')" "a new window: the start page"
    for n in 1 2 3 4; do
        press "button \"bookmark Errand $n\""
        check "$(yes_if "titled 'Errand $n — Navigate'")" "errand $n opened ($(nav_title))"
        sleep 1.2
        # A new tab for the next: its start page.
        vctl focus "$(w)" >/dev/null; sleep 0.3
        vctl key ctrl+t >/dev/null
        has "button \"bookmark Errand 1\"" >/dev/null
        sleep 0.4
    done
    check "$(yes_if 'has "button \"Show all 4 trails\""')" "four trails, three the most: Show all for the rest"
    check "$(yes_if "[ $(resumes) = 3 ]")" "three shown ($(resumes))"
    # Trails in the wide column from the top; What changed beside them, under
    # the Privacy Report.
    tx=$(left_of 'label "Trails"') ty=$(top_of 'label "Trails"')
    cx=$(left_of 'label "What changed"') cy=$(top_of 'label "What changed"')
    ry=$(top_of 'label "Privacy Report"')
    check "$(yes_if "[ -n '$tx' ] && [ -n '$cx' ] && [ '${cx:-0}' -gt $(( ${tx:-0} + 500 )) ]")" "What changed in the column beside Trails ($cx, Trails at $tx)"
    check "$(yes_if "[ '${cy:-0}' -gt '${ry:-9999}' ]")" "under the Privacy Report ($cy, the report at $ry)"
    check "$(yes_if "[ '${ty:-9999}' -lt '${cy:-0}' ]")" "Trails from the top of the page ($ty)"
    # The arrow over the Privacy Report stands under the shield (both as
    # wide: the same left edge, within a point's rounding).
    ax=$(left_of "Protection's settings are under the shield") sx=$(left_of '"Protection"')
    d=$(( ${ax:-0} - ${sx:-999} ))
    check "$(yes_if "[ -n '$ax' ] && [ $d -ge -1 ] && [ $d -le 1 ]")" "the arrow under the shield (arrow $ax, shield $sx)"
    shot MEM-1 parts >/dev/null
    press 'button "Show all 4 trails"'
    check "$(yes_if 'has "button \"Show fewer\""')" "Show all: Show fewer in its place"
    check "$(yes_if "[ $(resumes) = 4 ]")" "all four shown ($(resumes))"
    press 'button "Show fewer"'
    check "$(yes_if 'has "button \"Show all 4 trails\""')" "Show fewer: three again"
    # Each part folds away, kept in Navigate's choices.
    press 'button "Hide Trails"'
    check "$(yes_if 'gone "button \"Resume Errand"')" "Hide: Trails folded away"
    check "$(yes_if "grep -q '^start-hide trails' '$prefs' && grep -q '^trails-shown 3' '$prefs'")" "kept, the most trails with it"
    press 'button "Hide the Privacy Report"'
    check "$(yes_if 'gone "Turn Protection on"')" "the Privacy Report folded away"
    shot MEM-1 folded >/dev/null
    press 'button "Show Trails"'
    check "$(yes_if 'has "button \"Resume Errand"')" "Show: Trails there again"
    press 'button "Show the Privacy Report"'
    check "$(yes_if 'has "Turn Protection on"')" "and the Privacy Report"
    check "$(yes_if "! grep -q '^start-hide' '$prefs'")" "nothing kept folded"
    # A window wide enough for all three side by side (maximized, by its
    # button): What changed beside the trails, level with them, and left of
    # the Privacy Report.
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    vctl pointer $(($1 + 90)) $(($2 - 22)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null
    i=0; while [ "$(top_of 'label "What changed"')" != "$(top_of 'label "Trails"')" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done
    tx=$(left_of 'label "Trails"') ty=$(top_of 'label "Trails"')
    cx=$(left_of 'label "What changed"') cy=$(top_of 'label "What changed"')
    rx=$(left_of 'label "Privacy Report"')
    d=$(( ${cy:-0} - ${ty:-999} ))
    check "$(yes_if "[ $d -ge -4 ] && [ $d -le 4 ]")" "a wide window: What changed level with Trails ($cy, Trails at $ty)"
    check "$(yes_if "[ '${cx:-0}' -gt $(( ${tx:-0} + 500 )) ] && [ '${cx:-9999}' -lt $(( ${rx:-0} - 300 )) ]")" "beside them, left of the Privacy Report ($tx, $cx, $rx)"
    shot MEM-1 wide >/dev/null
    # Mood Lighting on the start page takes the wallpaper's color behind the
    # window (told by the server in light style too, bus v63): a red
    # wallpaper chosen, the page's top turns toward red; before, with none
    # set in the suite's profile, it was the accent's blue.
    top_color() { # the page's ground just under the bars, at the window's left: r g b
        pic=$1
        set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/') 0 0
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$pic'), $(($1 + 12)), $(($2 + 78)), 20, 6)
print(*(sum(p[i] for p in px) // len(px) for i in range(3)))"
    }
    set -- $(top_color "$OUT/wide.png") 0 0 0
    check "$(yes_if "[ $3 -ge $1 ]")" "no wallpaper told: the page's top in the accent's tone ($1 $2 $3)"
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    printf '%s\n\n[wallpaper]\ncolor = "#b02020"\nimage = ""\n' "$kept" >"$cfg"
    sleep 3.5
    s=$(shot MEM-1 red-wallpaper)
    set -- $(top_color "$s") 0 0 0
    check "$(yes_if "[ $1 -gt $(( $3 + 8 )) ]")" "a red wallpaper chosen: the page's top takes its color ($1 $2 $3)"
    printf '%s\n' "$kept" >"$cfg"
    rm -f "$prefs"
}
