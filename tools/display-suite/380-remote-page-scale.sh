# A page in Navigate, seen from another computer whose view is drawn smaller or
# larger than the desk, is all there and as large as the window around it. It was
# cropped to its top left part, drawn at the desk's size. The mark is the page's
# far corner: missing where the page is cropped, too large where it is not
# shrunk. Pictures: desk, smaller, larger.
scenario() {
    [ -n "$WEBKIT_LIB" ] || { echo "  skip (no WPE WebKit here)"; return; }
    page=$OUT/page.html
    cat >"$page" <<'EOF'
<!doctype html><title>Corners</title>
<style>html, body { margin: 0; background: #fff } div { position: fixed; width: 120px; height: 120px }</style>
<div style="left: 0; top: 0; background: #00f"></div>
<div style="right: 0; bottom: 60px; background: #f0f"></div>
<p style="margin: 160px 40px; font: 28px sans-serif">The whole page, to its far corner.</p>
EOF
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-browser file://$page" >/dev/null
    shown() { vctl windows | grep '"vergence-browser"' | grep -q Corners; }
    wait_for 20 shown || { check 0 "the page"; return; }
    sleep 2
    # Where the mark is in a picture, and how large: x y w h.
    mark() {
        python3 - "$1" <<EOF
import sys; sys.path.insert(0, "$ROOT/tools/display-suite"); import region
img = region.read(sys.argv[1])
w, h = img[0], img[1]
pink = lambda p, least: min(p[0], p[2]) - p[1] > least
px = region.region(img, 0, 0, w, h)
at = [(i % w, i // w) for i, p in enumerate(px) if pink(p, 150)]
xs, ys = [a[0] for a in at], [a[1] for a in at]
print(min(xs), min(ys), max(xs) - min(xs) + 1, max(ys) - min(ys) + 1) if at else print("none")
# Its color anywhere else: the page's edges must not mix with each other.
stray = [i for i, p in enumerate(px) if pink(p, 12) and at and i % w < min(xs) - 4]
print(len(stray), file=open("$OUT/stray.txt", "w"))
EOF
    }
    desk=$(mark "$(shot MEM-1 desk)")
    check "$(yes_if "[ '$desk' != none ]")" "the page's far corner on the desk ($desk)"
    seen() { # seen <name> <pixels> <times>
        id=$(vctl remote start MEM-1 "$2" Control | sed -E 's/remote view ([0-9]+)/\1/')
        sleep 1.5; vctl remote check "$id" >/dev/null; sleep 1.5
        cp "$SHOTS/remote-$id.png" "$OUT/$1.png"
        vctl remote stop "$id" >/dev/null
        got=$(mark "$OUT/$1.png")
        ok=$(echo "$desk $got" | awk -v k="$3" 'NF != 8 { print 0; exit }
            { for (i = 1; i <= 4; i++) { d = $i * k - $(i + 4); if (d < -3 || d > 3) { print 0; exit } } print 1 }')
        [ "$(cat "$OUT/stray.txt")" = 0 ] || ok=0
        check "$ok" "$1, in a view of $2: in its place, at $3 times its size ($got), and nowhere else"
    }
    seen smaller 960x540 0.5
    seen larger 2880x1620 1.5
}
