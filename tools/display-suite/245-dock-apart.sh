# The dock's line before the running applications that are not pinned
# (dock milestone, 0.7): Calculator pinned and nothing else running, no
# line; Terminal (not pinned) started, the line stands before it, drawn in
# the dock's separator color; Terminal closed, the line is gone. Pictures:
# apart.png, alone.png.
scenario() {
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
    check "$(yes_if "vctl shelf | grep -qE '^0 .*\"Calculator\".* pinned'")" "Calculator on the dock, pinned"
    check "$(yes_if "! vctl shelf | grep -q '^apart'")" "nothing running that is not pinned: no line"
    vctl spawn "$TARGET/vergence-term" >/dev/null
    n=0; while ! vctl shelf | grep -q '^apart' && [ $n -lt 50 ]; do sleep 0.2; n=$((n + 1)); done
    vctl shelf > "$OUT/shelf.txt"
    line=$(grep '^apart' "$OUT/shelf.txt")
    check "$(yes_if "[ -n '$line' ]")" "Terminal started (not pinned): a line before it ($line)"
    check "$(yes_if "grep -qE '^1 .*\"Terminal\"' '$OUT/shelf.txt' && echo '$line' | grep -q '^apart before 1 '")" "the line before Terminal, after Calculator"
    # Drawn: the line's column differs from the dock beside it, halfway along.
    set -- $(echo "$line" | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+)$/\1 \2/')
    t=$(head -1 "$OUT/shelf.txt" | sed -E 's/^dock -?[0-9]+,-?[0-9]+ ([0-9]+)x([0-9]+).*/\1 \2/' | awk '{ print ($1 < $2 ? $1 : $2) }')
    sleep 0.5
    s=$(shot MEM-1 apart)
    diff=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
y = $2 + $t // 2
line = region.region(img, $1, y - 4, 1, 9)
beside = region.region(img, $1 + 6, y - 4, 1, 9)
a = [sum(p[i] for p in line) / len(line) for i in range(3)]
b = [sum(p[i] for p in beside) / len(beside) for i in range(3)]
print(round(max(abs(x - z) for x, z in zip(a, b))))")
    check "$(yes_if "[ $diff -ge 10 ]")" "and drawn there (it differs from the dock beside it by $diff)"
    pid=$(vctl windows | grep '"vergence-term"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    n=0; while vctl shelf | grep -q '^apart' && [ $n -lt 50 ]; do sleep 0.2; n=$((n + 1)); done
    check "$(yes_if "! vctl shelf | grep -q '^apart'")" "Terminal closed: the line is gone"
    shot MEM-1 alone >/dev/null
    printf '%s\n' "$kept" > "$cfg"
}
