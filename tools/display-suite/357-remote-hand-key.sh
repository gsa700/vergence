# The Hand key held at the Remote window is the hand in the session it shows,
# both computers having chosen it (356). The two sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept_cfg=$(cat "$cfg" 2>/dev/null)
    printf '[keyboard]\ncaps-lock = "hand"\n' >"$cfg"
    pair hand-test || { printf '%s\n' "$kept_cfg" >"$cfg"; return; }
    printf '\n[keyboard]\ncaps-lock = "hand"\n' >>"$base/home/.config/vergence/desktop.toml"
    viewer
    far spawn "'$bin/vergence-reader $ROOT/docs/Vergence-Whitepaper.pdf'" >/dev/null; there far vergence-reader; sleep 2
    far focus "$(index far vergence-reader)" >/dev/null
    go vergence-remote-viewer
    # shellcheck disable=SC2046 # its x and y
    set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), .*/\1 \2/')
    x0=$1 y0=$2
    # shellcheck disable=SC2046 # x, y, width, height
    set -- $(far windows | grep '"vergence-reader"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    x=$((x0 + $1 + $3 / 2)) y=$((y0 + $2 + $4 / 2))
    at() { near pointer "$1" "$2" >/dev/null; sleep 0.8; }
    shape() { near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.* cursor=([A-Za-z]+).*/\1/'; }
    at $x $y; s=$(shape)
    check "$(yes_if "[ '$s' = Text ]")" "over the pages there: the Text tool ($s)"
    near hold caps >/dev/null; sleep 0.8; s=$(shape)
    check "$(yes_if "[ '$s' = Grab ]")" "the key held here: the hand ($s)"
    a=$(shot MEM-1 before)
    near press left >/dev/null; at $x $((y - 100)); s=$(shape)
    check "$(yes_if "[ '$s' = Grabbing ]")" "dragging there ($s)"
    b=$(shot MEM-1 dragged)
    moved=$(python3 -I -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
a, b = region.read('$a'), region.read('$b')
part = lambda im, down: region.region(im, $x - 300, $y - 210 + down, 280, 200)
to = part(b, 0)
print(min(range(0, 150), key=lambda d: sum(abs(p[0] - q[0]) for p, q in zip(part(a, d), to))))")
    check "$(yes_if "[ '$moved' = 100 ]")" "the pages there go with the pointer ($moved of 100)"
    near release left >/dev/null; near let-go caps >/dev/null; sleep 0.8; s=$(shape)
    check "$(yes_if "[ '$s' = Text ]")" "let go: the Text tool ($s)"
    pair_ends
    printf '%s\n' "$kept_cfg" >"$cfg"
}
