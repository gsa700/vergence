# The launcher, the panel the dock's orb opens: over the orb and a little left
# of it, one size whatever it shows; its search field takes typing at once and
# its caret blinks; typing finds applications and named actions, Enter starts
# the first; Tab goes through the categories; the list scrolls; a right click
# makes an application a favorite; one dragged to the dock is pinned there;
# a press elsewhere closes it. Pictures: open-1..5, typed, category, menu.
scenario() {
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    # Applications of its own, enough that the list scrolls.
    apps=$HEADLESS_HOME/.local/share/applications
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$apps" "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    rm -f "$OUT"/started-*
    for n in 01 02 03 04 05 06 07 08 09 10 11 12; do
        printf '[Desktop Entry]\nType=Application\nName=Aa Suite %s\nExec=touch %s\nCategories=Office;\n' \
            "$n" "$OUT/started-$n" > "$apps/aa-suite-$n.desktop"
    done
    launcher_checks
    rm -f "$apps"/aa-suite-*.desktop
    printf '%s\n' "$kept" > "$cfg"
}

apps_line() { vctl apps | sed -n "s/^$1: //p"; }
apps_scroll() { vctl apps | sed -nE 's/.*scroll ([0-9]+) of.*/\1/p'; }
apps_closed() { [ "$(vctl apps)" = closed ]; }
click() { # click <x> <y> [button]
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2
    vctl press "$3" >/dev/null; vctl release "$3" >/dev/null; sleep 0.4
}

launcher_checks() {
    WAYLAND=on headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 1.5
    set -- $(vctl shelf | head -1 | sed -E 's/^dock (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
    dx=$1 dy=$2 dh=$4
    ox=$((dx + dh / 2)) oy=$((dy + dh / 2))
    click "$ox" "$oy" left
    vctl apps > "$OUT/apps-open.txt"
    set -- $(sed -nE 's/^open at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+);.*/\1 \2 \3 \4/p' "$OUT/apps-open.txt") "" "" "" ""
    x=$1 y=$2 w=$3 h=$4
    check "$(yes_if "[ '$w' = 440 ] && [ '$h' = 560 ]")" "the orb opens the launcher (${w:-not open} x $h)"
    [ -n "$x" ] || return
    check "$(yes_if "[ $x -eq $((dx - 36)) ] && [ $((y + h)) -eq $((dy - 6)) ]")" \
        "just above the dock, a little left of the orb ($x,$y; the dock $dx,$dy)"

    # Its caret: there in some pictures, gone in others.
    for i in 1 2 3 4 5; do shot MEM-1 "open-$i" >/dev/null; sleep 0.12; done
    seen=$(python3 - "$ROOT/tools/display-suite" "$OUT" $((x + 49)) $((y + 22)) <<'PY'
import sys
sys.path.insert(0, sys.argv[1]); import region
out, x, y = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
print(len({sum(sum(p[:3]) for p in region.region(region.read(f"{out}/open-{i}.png"), x, y, 5, 18)) for i in range(1, 6)}))
PY
    )
    check "$(yes_if "[ '${seen:-0}' -ge 2 ]")" "its caret blinks ($seen looks in five pictures)"

    vctl type "mu" >/dev/null; sleep 0.3
    shot MEM-1 typed >/dev/null
    check "$(yes_if "apps_line list | grep -q 'Mute sound'")" "typing finds named actions ($(apps_line list | cut -c1-60))"
    check "$(yes_if "vctl apps | grep -q 'open at $x,$y 440x560'")" "the panel is the same size with what was found"
    vctl key Escape >/dev/null
    vctl type "suite 07" >/dev/null; sleep 0.3
    check "$(yes_if "[ \"\$(apps_line list)\" = 'Aa Suite 07' ]")" "and applications by their names ($(apps_line list | cut -c1-60))"
    vctl key Return >/dev/null
    wait_for 5 test -e "$OUT/started-07"
    check "$(yes_if "[ -e '$OUT/started-07' ] && apps_closed")" "Enter starts the first and closes the launcher"

    vctl key Super >/dev/null; sleep 0.4
    vctl key Tab >/dev/null; sleep 0.3
    shot MEM-1 category >/dev/null
    check "$(yes_if "! vctl apps | grep -q 'category All' && [ -z \"\$(apps_line favorites)\" ]")" \
        "Tab goes to a category ($(vctl apps | sed -nE 's/.*category ([^;]*);.*/\1/p'))"
    vctl key Escape >/dev/null; sleep 0.2
    check "$(yes_if apps_closed)" "Escape closes it"

    vctl key Super >/dev/null; sleep 0.4
    # The list's first row: 180 points down, and 6 of room.
    rx=$((x + 120)) ry=$((y + 204))
    vctl pointer "$rx" "$ry" >/dev/null; vctl wheel 3 >/dev/null; sleep 0.4
    down=$(apps_scroll)
    vctl wheel -9 >/dev/null; sleep 0.4
    check "$(yes_if "[ '${down:-0}' -gt 0 ] && [ \"\$(apps_scroll)\" = 0 ]")" "the wheel scrolls the list (to $down, and back)"
    first=$(apps_line list | cut -d, -f1)
    click "$rx" "$ry" right
    shot MEM-1 menu >/dev/null
    for i in 1 2 3; do vctl key Down >/dev/null; done
    vctl key Return >/dev/null; sleep 0.5
    check "$(yes_if "apps_line favorites | grep -q '$first'")" "a right click adds $first to the favorites"
    check "$(yes_if "grep -q '^favorites = .*aa-suite-01' '$HEADLESS_HOME/.config/vergence/desktop.toml'")" "and they are kept"

    # Six favorites take a second row: the list begins 78 points lower.
    vctl pointer "$rx" $((ry + 78)) >/dev/null; vctl press left >/dev/null
    vctl pointer "$rx" $((ry + 40)) >/dev/null; sleep 0.2
    check "$(yes_if apps_closed)" "an application dragged: the launcher makes way"
    vctl pointer $((ox + dh)) "$oy" >/dev/null; sleep 0.3
    vctl release left >/dev/null; sleep 0.5
    vctl shelf > "$OUT/shelf-pinned.txt"
    check "$(yes_if "grep -q 'aa-suite-01.* pinned\|$first.* pinned' '$OUT/shelf-pinned.txt'")" "let go on the dock, it is pinned there"
    check "$(yes_if "[ ! -e '$OUT/started-01' ]")" "and not started"

    vctl key Super >/dev/null; sleep 0.4
    click 40 40 left
    check "$(yes_if apps_closed)" "a press elsewhere closes it"
}
