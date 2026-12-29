# What is lit in a menu follows the accent chosen in Settings: the launcher,
# the desktop's menu, an app's menu and a field's menu in its window, orange
# with an orange accent and green with a green one; a menu already open is
# drawn again as the accent changes. Pictures: launcher, desktop, app, field,
# desktop-green, notice.
scenario() {
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    accent "#e9763a"
    accent_checks
    printf '%s\n' "$kept" > "$cfg"
}

accent() { printf '%s\n\n[appearance]\ncolor-scheme = "dark"\naccent = "%s"\n' "$kept" "$1" > "$cfg"; }
click() { # click <x> <y> <button>
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2
    vctl press "$3" >/dev/null; vctl release "$3" >/dev/null; sleep 0.6
}
# tinted <picture> <hue in degrees> <x> <y> <w> <h>: how many points there are of that hue.
tinted() {
    python3 - "$ROOT/tools/display-suite" "$OUT/$1.png" "$2" "$3" "$4" "$5" "$6" <<'PY'
import colorsys, sys
sys.path.insert(0, sys.argv[1]); import region
hue, x, y, w, h = map(int, sys.argv[3:8])
n = 0
for p in region.region(region.read(sys.argv[2]), x, y, w, h):
    a, _, s = colorsys.rgb_to_hls(*(v / 255 for v in p[:3]))
    n += s > 0.12 and max(p[:3]) - min(p[:3]) > 20 and abs((a * 360 - hue + 180) % 360 - 180) < 14
print(n)
PY
}
lit() { # lit <picture> <hue> <x> <y> <w> <h> <what> [more points than]
    n=$(tinted "$1" "$2" "$3" "$4" "$5" "$6")
    check "$(yes_if "[ '${n:-0}' -gt ${8:-2500} ]")" "$7 ($n points)"
}

accent_checks() {
    WAYLAND=on headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 1.5
    set -- $(vctl shelf | head -1 | sed -E 's/^dock (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
    click $(($1 + $4 / 2)) $(($2 + $4 / 2)) left
    set -- $(vctl apps | sed -nE 's/^open at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+);.*/\1 \2 \3 \4/p') 0 0 0 0
    vctl pointer $(($1 + 200)) $(($2 + 260)) >/dev/null; sleep 0.5
    shot MEM-1 launcher >/dev/null
    # Right of the icons and names, where only the lit row has a color.
    lit launcher 21 $(($1 + 220)) $(($2 + 190)) 190 300 "the launcher's lit row is of the accent"
    vctl key Escape >/dev/null; sleep 0.4

    click 200 200 right
    vctl key Down >/dev/null; sleep 0.4
    shot MEM-1 desktop >/dev/null
    lit desktop 21 200 200 220 110 "so is the desktop's menu's"
    accent "#2e9d4e"; sleep 1.5
    shot MEM-1 desktop-green >/dev/null
    lit desktop-green 137 200 200 220 110 "the accent changed with the menu open: green at once"
    vctl key Escape >/dev/null
    accent "#e9763a"; sleep 1.5

    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit || { check 0 "Edit"; return; }
    sleep 1.5
    e=$(app_index vergence-edit)
    vctl focus "$e" >/dev/null; sleep 0.3
    vctl bar "$(app_index vergence-edit)" > "$OUT/bar.txt"
    set -- $(awk '$1 == "button" && $2 == "AppMenu" { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }' "$OUT/bar.txt") 0 0
    click "$1" "$2" left
    vctl key Down >/dev/null; sleep 0.4
    shot MEM-1 app >/dev/null
    lit app 21 $(($1 - 300)) $(($2 + 20)) 330 500 "and an app's menu's"
    vctl key Escape >/dev/null; sleep 0.4
    set -- $(app_geo vergence-edit) 0 0 0 0
    x=$(($1 + $3 / 2)) y=$(($2 + $4 / 2))
    click "$x" "$y" left
    vctl type "ab" >/dev/null; sleep 0.3
    click "$x" "$y" right
    vctl key Down >/dev/null; sleep 0.4
    shot MEM-1 field >/dev/null
    lit field 21 "$x" $((y - 200)) 300 440 "and a field's menu's in the window"
    vctl key Escape >/dev/null
    if command -v gdbus >/dev/null; then
        gdbus call --session --dest org.freedesktop.Notifications --object-path /org/freedesktop/Notifications \
            --method org.freedesktop.Notifications.Notify Suite 0 "" "Download finished" "report.pdf" '["open", "Open"]' '{"urgency": <byte 1>}' 0 >/dev/null 2>&1
        sleep 0.8; shot MEM-1 notice >/dev/null
        lit notice 21 780 30 380 200 "a notification's button is too" 1000
    fi
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
