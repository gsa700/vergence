# Perception milestone 1, step 6: a press on a dock icon is answered at
# once. While the button is down the icon shows pressed (a little smaller,
# on a rounded ground), from the next frame; let go, it comes back up and
# the application starts (its starting mark). Pictures: before.png,
# pressed.png (the dock's look pressed, for the eye).
scenario() {
    # Calculator pinned on the dock, before the session reads the settings
    # (under [shelf]'s header if there is one: a second makes the file invalid).
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    if grep -qx '\[shelf\]' "$cfg" 2>/dev/null; then
        printf '%s\n' "$kept" | awk '/^\[shelf\]$/ { print; print "pinned = [\"vergence-calc\"]"; on = 1; next }
            /^\[/ { on = 0 } on && /^pinned *=/ { next } { print }' > "$cfg"
    else
        printf '%s\n\n[shelf]\npinned = ["vergence-calc"]\n' "$kept" > "$cfg"
    fi
    headless "1920x1080 531x299@60" || { check 0 "headless session"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1
    vctl shelf > "$OUT/shelf.txt"
    # Calculator's icon if the dock has it, else the first application's.
    line=$(grep -E '^[0-9]+ .*"Calculator"' "$OUT/shelf.txt" | head -1)
    [ -n "$line" ] || line=$(grep -E '^[0-9]+ ' "$OUT/shelf.txt" | head -1)
    [ -n "$line" ] || { check 0 "an application on the dock ($(head -1 "$OUT/shelf.txt"))"; return; }
    # (not i: lib.sh's shot uses i for its own wait)
    item=${line%% *}
    name=$(echo "$line" | sed -E 's/^[0-9]+ [^"]*"([^"]*)".*/\1/')
    set -- $(echo "$line" | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+)$/\1 \2/')
    # The slot's middle: half the dock's thickness in from its corner.
    t=$(head -1 "$OUT/shelf.txt" | sed -E 's/^dock -?[0-9]+,-?[0-9]+ ([0-9]+)x([0-9]+).*/\1 \2/' | awk '{ print ($1 < $2 ? $1 : $2) }')
    x=$(($1 + t / 2)) y=$(($2 + t / 2))
    # Before its name shows (the dock names an icon the pointer rests on):
    # then the only change a press can make is the pressed look.
    vctl pointer "$x" "$y" >/dev/null; sleep 0.3
    shot MEM-1 before >/dev/null
    t0=$(date +%s%3N)
    vctl press left >/dev/null
    pressed=""
    while [ $(($(date +%s%3N) - t0)) -lt 1000 ]; do
        if vctl shelf | grep -E "^$item " | grep -q ' pressed$'; then pressed=$(($(date +%s%3N) - t0)); break; fi
        sleep 0.005
    done
    check "$(yes_if "[ -n '$pressed' ]")" "held down, $name shows pressed (${pressed:-not in 1 s} ms)"
    sleep 0.1
    shot MEM-1 pressed >/dev/null
    # (Not compared by file: the dock's live tiles, the network's speed, change
    # by themselves. The pictures are for the eye.)
    vctl release left >/dev/null; sleep 0.3
    check "$(yes_if "! vctl shelf | grep -E '^$item ' | grep -q ' pressed$'")" "let go, it is up again"
    i2=0; while ! vctl shelf | grep -E "^[0-9]+ .*\"$name\"" | grep -qE 'windows [1-9]' && [ $i2 -lt 50 ]; do sleep 0.2; i2=$((i2 + 1)); done
    check "$(yes_if "vctl shelf | grep -E '^[0-9]+ .*\"$name\"' | grep -qE 'windows [1-9]'")" "and $name started (a window of it)"
    # A press that becomes a drag is not a press any more: the icon goes with
    # the pointer, and is not drawn pressed. (Let go back on its own place:
    # nothing is moved.)
    vctl pointer "$x" "$y" >/dev/null; sleep 0.3
    vctl press left >/dev/null; sleep 0.1
    vctl pointer $((x + 4)) $((y - 60)) >/dev/null; sleep 0.2
    vctl pointer $((x + 4)) $((y - 80)) >/dev/null; sleep 0.2
    check "$(yes_if "! vctl shelf | grep -E '^[0-9]+ ' | grep -q ' pressed$'")" "dragged, it is not drawn pressed"
    vctl pointer "$x" "$y" >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.3
    pid=$(vctl windows | grep -i "\"$name\"\|calc" | head -1 | sed -nE 's/.* pid ([0-9]+).*/\1/p')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    printf '%s\n' "$kept" > "$cfg"
}
