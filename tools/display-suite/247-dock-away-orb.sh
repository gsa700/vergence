# The orb goes with a hidden dock (dock milestone, 0.7.1): with [shelf] hide =
# "always" and the dock away, only its glass sliver stays at the bottom edge,
# no dome of the orb standing on it; brought out by the pointer on the sliver,
# the orb is back. Pictures: away.png, out.png.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    if grep -qx '\[shelf\]' "$cfg" 2>/dev/null; then
        printf '%s\n' "$kept" | awk '/^\[shelf\]$/ { print; print "hide = \"always\""; on = 1; next }
            /^\[/ { on = 0 } on && /^hide *=/ { next } { print }' > "$cfg"
    else
        printf '%s\n\n[shelf]\nhide = "always"\n' "$kept" > "$cfg"
    fi
    headless "1920x1080 531x299@60" || { check 0 "headless session"; printf '%s\n' "$kept" > "$cfg"; return; }
    vctl pointer 960 400 >/dev/null
    n=0; while ! vctl shelf | head -1 | grep -q 'away now' && [ $n -lt 50 ]; do sleep 0.2; n=$((n + 1)); done
    vctl shelf > "$OUT/shelf-away.txt"
    check "$(yes_if "head -1 '$OUT/shelf-away.txt' | grep -q 'away now'")" "the dock is away"
    set -- $(head -1 "$OUT/shelf-away.txt" | sed -E 's/^dock (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
    x=$1 w=$3 h=$4
    t=$(( w < h ? w : h ))
    sleep 0.5
    s=$(shot MEM-1 away)
    # The bottom rows under the orb's middle against the same rows under the
    # dock's second place: alike when only the sliver's glass is there.
    diff=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
img = region.read('$s')
def mean(x):
    px = region.region(img, x - 2, 1080 - 10, 5, 10)
    return [sum(p[i] for p in px) / len(px) for i in range(3)]
a, b = mean($x + $t // 2), mean($x + $t + $t // 2)
print(round(max(abs(p - q) for p, q in zip(a, b))))")
    check "$(yes_if "[ $diff -lt 12 ]")" "away, no orb at the edge (under the orb's place differs from beside it by $diff)"
    # The pointer on the sliver brings it out, the orb with it.
    vctl pointer $((x + w / 2)) 1079 >/dev/null
    n=0; while vctl shelf | head -1 | grep -q 'away now' && [ $n -lt 50 ]; do sleep 0.2; n=$((n + 1)); done
    sleep 0.5
    vctl shelf > "$OUT/shelf-out.txt"
    check "$(yes_if "! head -1 '$OUT/shelf-out.txt' | grep -q 'away now'")" "the pointer on the sliver brings the dock out"
    set -- $(head -1 "$OUT/shelf-out.txt" | sed -E 's/^dock (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
    o=$(shot MEM-1 out)
    seen=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
a, b = region.read('$s'), region.read('$o')
x, y = $1 + $t // 2, $2 + $t // 4
p, q = region.region(a, x - 2, y - 2, 5, 5), region.region(b, x - 2, y - 2, 5, 5)
m = lambda px: [sum(c[i] for c in px) / len(px) for i in range(3)]
print(round(max(abs(u - v) for u, v in zip(m(p), m(q)))))")
    check "$(yes_if "[ $seen -ge 20 ]")" "out, the orb is drawn (its place differs from the away picture by $seen)"
    printf '%s\n' "$kept" > "$cfg"
}
