# Text weight (Settings › Theme and fonts › Text weight, `[appearance]
# text-weight`): changed while a window is open, its text is drawn again at
# once, heavier at Full and lighter at Light than at Standard, with no
# restart; and Settings shows the choice.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    weight() { # weight <word>: desktop.toml's [appearance] says so, all else kept
        # Written whole and moved into place: the server reads it when it
        # changes, and must never catch it half written (no [appearance]).
        {
            printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip'
            printf '\n[appearance]\ncolor-scheme = "light"\ntext-weight = "%s"\n' "$1"
        } > "$cfg.new"
        mv "$cfg.new" "$cfg"
    }
    weight standard
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $ROOT/README.md" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 60 ] && break; done
    sleep 2
    # ink <name>: Edit's window pictured, and how dark its text area is.
    ink() {
        idx=$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)
        rm -f "$SHOTS/window-$idx.png"
        vctl picture "$idx" >/dev/null
        j=0; while [ ! -s "$SHOTS/window-$idx.png" ] && [ $j -lt 80 ]; do sleep 0.1; j=$((j + 1)); done
        sleep 0.3
        cp "$SHOTS/window-$idx.png" "$OUT/edit-$1.png"
        python3 -I - "$ROOT/tools/display-suite" "$OUT/edit-$1.png" <<'PY'
import sys
sys.path.insert(0, sys.argv[1])
from region import read, region
px = region(read(sys.argv[2]), 0, 60, 560, 110)
print(round(1000 * sum(255 - min(p[:3]) for p in px) / len(px)))
PY
    }
    standard=$(ink standard)
    weight full; sleep 3
    full=$(ink full)
    weight light; sleep 3
    light=$(ink light)
    echo "ink: light $light, standard $standard, full $full"
    check "$(yes_if "[ ${full:-0} -gt $(( ${standard:-0} * 104 / 100 )) ]")" "Full: the open window's text drawn heavier, at once ($full against $standard)"
    check "$(yes_if "[ ${light:-0} -lt $(( ${standard:-0} * 97 / 100 )) ]")" "Light: lighter than Standard ($light against $standard)"
    weight standard; sleep 3
    back=$(ink back)
    check "$(yes_if "[ \"$back\" = \"$standard\" ]")" "Standard again: the text as it was ($back)"
    # Settings shows the choice on Theme and fonts.
    weight full; sleep 2
    vctl spawn "$TARGET/vergence-settings --page themeandfonts" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-settings"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 60 ] && break; done
    sleep 2
    vctl tree > "$OUT/settings.tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'Text weight.*Full' \"$OUT/settings.tree.txt\"")" "Settings: Text weight shows Full"
    printf '%s\n' "$kept" > "$cfg"
}
