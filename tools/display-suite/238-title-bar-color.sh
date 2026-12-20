# Settings > Appearance > Title bar color: a color of one's own for the
# windows' bars. Typed as #rrggbb and entered, every window's bar takes it
# (the focused one the color, the others the same drawn back toward gray),
# the titles in the ink that reads on it; "Style's own" takes it away and
# the bars are as they were.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    pid_of() { vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    vctl spawn "$TARGET/vergence-calc" > /dev/null
    wait_for 10 win_up vergence-calc || { check 0 "Calculator"; return; }
    vctl spawn "$TARGET/vergence-settings --page appearance" > /dev/null
    wait_for 10 win_up vergence-settings || { check 0 "Settings"; return; }
    sleep 2
    w=$(first vergence-settings)
    node() { vctl tree "$(first vergence-settings)" | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # The bar's strip of each window: the 36 points over its own place.
    strip() { # strip <app> <a.png> <b.png>: how much its bar differs between two pictures
        set -- $(app_geo "$1") "$2" "$3"
        region "$5" "$6" "$1" "$(($2 - 36))" "$3" 36
    }
    # The other window clear of Settings, so both bars are in the picture.
    vctl move "$(first vergence-calc)" 60 160 > /dev/null; sleep 0.5
    w=$(first vergence-settings)
    vctl focus "$(first vergence-settings)" > /dev/null; sleep 0.4
    enter() { # the field given its text, then Return in it
        vctl act "$(first vergence-settings)" "$(node 'field "Title bar color"')" reveal > /dev/null; sleep 0.2
        vctl act "$(first vergence-settings)" "$(node 'field "Title bar color"')" set "$1" > /dev/null; sleep 0.3
        vctl act "$(first vergence-settings)" "$(node 'field "Title bar color"')" focus > /dev/null; sleep 0.3
        vctl key Return > /dev/null
    }
    shot MEM-1 before > /dev/null
    enter "#1e3a5f"
    wait_for 5 grep -q '^bar-color = "#1e3a5f"' "$cfg"
    check "$(yes_if "grep -q '^bar-color = \"#1e3a5f\"' '$cfg'")" "a color typed and entered is kept ($(grep '^bar-color' "$cfg"))"
    sleep 1
    shot MEM-1 colored > /dev/null
    mine=$(strip vergence-settings "$OUT/before.png" "$OUT/colored.png")
    other=$(strip vergence-calc "$OUT/before.png" "$OUT/colored.png")
    echo "  .. the bars differ from before by $mine (the window in front) and $other (the other)" >&2
    check "$(yes_if "awk 'BEGIN { exit !($mine > 3 && $other > 3) }'")" "every window's bar takes it ($mine in front, $other behind)"
    # Not a color: said, and nothing kept.
    enter "navy"; sleep 0.6
    check "$(yes_if "grep -q '^bar-color = \"#1e3a5f\"' '$cfg' && vctl tree "$(first vergence-settings)" | grep -q 'write it as #rrggbb'")" "what is not a color is said, and the color kept stays"
    # The style's own again.
    vctl act "$(first vergence-settings)" "$(node "button \"Title bar color: the style's own\"")" press > /dev/null
    wait_for 5 not grep -q '^bar-color' "$cfg"
    sleep 1
    shot MEM-1 own > /dev/null
    back=$(strip vergence-calc "$OUT/before.png" "$OUT/own.png")
    check "$(yes_if "not grep -q '^bar-color' '$cfg' && awk 'BEGIN { exit !($back < 0.5) }'")" "Style's own takes it away: the bars as they were ($back)"
    for a in vergence-settings vergence-calc; do
        pid=$(pid_of $a)
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    done
    printf '%s\n' "$kept" > "$cfg"
}
