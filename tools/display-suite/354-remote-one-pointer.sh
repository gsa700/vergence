# One pointer over the Remote window's picture: the one here, in the shape of
# the one there, which is left out of the picture unless something else moved
# it. The two sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair pointer-test || return
    viewer
    go vergence-remote-viewer
    # shellcheck disable=SC2046 # its x, y and width
    set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/')
    x0=$1 y0=$2 w=$3
    at() { near pointer $((x0 + $1)) $((y0 + $2)) >/dev/null; sleep 0.8; }
    shape() { near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.* cursor=([A-Za-z]+).*/\1/'; }
    # The window's own picture has no pointer of this computer's: what stands
    # out from the bare desktop in it, above the dock there, is the far one.
    drawn() {
        python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$(picture "$(near windows | grep '"vergence-remote-viewer"' | head -1 | cut -d'"' -f2)" "$1")'), 20, 60, 1200, 560)
print(sum(max(abs(a - b) for a, b in zip(p[:3], px[0][:3])) > 40 for p in px))"
    }
    at 500 400; n=$(drawn ours)
    check "$(yes_if "[ '$n' = 0 ]")" "moved here: no second pointer in the picture ($n pixels)"
    check "$(yes_if "[ \"$(shape)\" = Default ]")" "on the desktop: the arrow ($(shape))"
    far pointer 700 500 >/dev/null; sleep 1; n=$(drawn theirs)
    check "$(yes_if "[ '$n' -gt 20 ]")" "moved by somebody there: it is seen ($n pixels)"
    at 200 300; n=$(drawn again)
    check "$(yes_if "[ '$n' = 0 ]")" "moved here again: it is gone ($n pixels)"
    far spawn "'$bin/vergence-term'" >/dev/null; there far vergence-term; sleep 2
    # Its middle there, as a place in the picture (drawn 1:1 or fitted).
    # shellcheck disable=SC2046 # x, y, width, height
    set -- $(far windows | grep '"vergence-term"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    far focus "$(index far vergence-term)" >/dev/null
    at $(($1 + $3 / 2)) $(($2 + $4 / 2 + 40))
    check "$(yes_if "[ \"$(shape)\" = Text ]")" "over text there: the text pointer ($(shape))"
    shot MEM-1 text >/dev/null
    at $((w / 2)) 10
    check "$(yes_if "[ \"$(shape)\" = Default ]")" "on the window's own bar: the arrow ($(shape))"
    pair_ends
}
