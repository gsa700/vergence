# Caps Lock as the Hand key (Settings > Keyboard): held, a drag moves the page
# in Navigate by exactly as much, whichever part of it has the keyboard, and
# the page hears nothing of it; a box in it moves alone; the key let go in the
# middle of a drag ends it. In Reader it is the Hand tool while held. It never
# locks. Navigate's part is skipped where WebKit is not installed.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    st=$HEADLESS_HOME/.local/state/vergence
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    rm -f "$st/reader-tool" "$st/reader-places" "$st/reader-session" "$st/navigate-tabs"
    printf '[keyboard]\ncaps-lock = "hand"\n' >"$cfg"
    done_with() { printf '%s\n' "$kept" >"$cfg"; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; done_with; return; }
    at() { vctl pointer $((x + $1)) $((y + $2)) >/dev/null; sleep 0.25; }
    hold() { vctl hold caps >/dev/null; sleep 0.3; }
    let_go() { vctl let-go caps >/dev/null; sleep 0.3; }
    press() { vctl press left >/dev/null; sleep 0.2; }
    release() { vctl release left >/dev/null; sleep 0.3; }
    line() { vctl windows | grep "\"$app\"" | head -1; }
    shape() { line | sed -E 's/.* cursor=([A-Za-z]+).*/\1/'; }
    place() {
        vctl focus "$(line | cut -d' ' -f1)" >/dev/null; sleep 0.4
        # shellcheck disable=SC2046 # x, y, width, height
        set -- $(app_geo "$app") 0 0 0 0
        x=$1 y=$2 w=$3 h=$4
    }

    app=vergence-reader
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$OUT/paper.pdf"
    vctl spawn "$TARGET/vergence-reader $OUT/paper.pdf" >/dev/null
    wait_for 10 win_up vergence-reader; sleep 2.5; place
    at $((w / 2)) $((h / 2))
    s=$(shape); check "$(yes_if "[ '$s' = Text ]")" "Reader, the key up: the Text tool ($s)"
    hold; s=$(shape); check "$(yes_if "[ '$s' = Grab ]")" "held: the open hand, at once ($s)"
    a=$(shot MEM-1 reader-before)
    press; at $((w / 2)) $((h / 2 - 80)); s=$(shape)
    check "$(yes_if "[ '$s' = Grabbing ]")" "dragging: the closed hand ($s)"
    release; let_go; b=$(shot MEM-1 reader-after)
    moved=$(python3 -I -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
a, b = region.read('$a'), region.read('$b')
part = lambda im, down: region.region(im, $x + $w // 4, $y + 200 + down, $w // 2, 250)
to = part(b, 0)
print(min(range(0, 150), key=lambda d: sum(abs(p[0] - q[0]) for p, q in zip(part(a, d), to))))")
    check "$(yes_if "[ '$moved' = 80 ]")" "the pages went as far as the pointer ($moved of 80)"
    s=$(shape); check "$(yes_if "[ '$s' = Text ]")" "let go: the Text tool again ($s)"
    check "$(yes_if "[ ! -e '$st/reader-tool' ]")" "and no tool was chosen by it"
    spstop -f "$TARGET/vergence-reader( |$)"; sleep 0.5

    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip Navigate: WebKit is not installed (the wpewebkit package)"
        done_with; return
    fi
    app=vergence-browser
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser file://$ROOT/tools/display-suite/web/hand.html" >/dev/null
    # The page's title: its place across and down, the box's, presses heard, letters chosen.
    says() { line | sed -nE 's/^[0-9]+ native "hand (-?[0-9]+ -?[0-9]+ [0-9]+ [0-9]+ [0-9]+).*/\1/p'; }
    is() { i=0; while [ "$(says)" != "$1" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(says)" = "$1" ]; }
    i=0; while [ -z "$(says)" ] && [ $i -lt 150 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1; place
    # The keyboard in the address bar: the hand is the pointer's all the same.
    vctl key ctrl+l >/dev/null; sleep 0.4
    at 700 500; hold; s=$(shape)
    check "$(yes_if "[ '$s' = Grab ]")" "Navigate, the keyboard in its address bar: held, the open hand ($s)"
    press; s=$(shape); at 640 350; at 580 260
    check "$(yes_if "[ '$s' = Grabbing ] && is '120 240 0 0 0'")" "the page went as far as the pointer, both ways, and heard no press ($(says); $s)"
    shot MEM-1 navigate-hand >/dev/null
    at 620 300; check "$(yes_if "is '80 200 0 0 0'")" "and back with it ($(says))"
    let_go; at 500 200
    check "$(yes_if "is '80 200 0 0 0'")" "the key let go in the middle: it stays ($(says))"
    release
    check "$(yes_if "is '80 200 0 0 0'")" "and the page hears nothing of the button either ($(says))"
    hold; at 500 200; press; at 700 450; at 900 700; release; let_go
    check "$(yes_if "is '0 0 0 0 0'")" "dragged back to its start, no further ($(says))"
    hold; at 700 500; press
    n=1; while [ $n -le 25 ]; do vctl pointer $((x + 700)) $((y + 500 - n)) >/dev/null; n=$((n + 1)); done
    release; let_go
    check "$(yes_if "is '0 25 0 0 0'")" "a slow drag, a point at a time, loses nothing ($(says))"
    hold; at 700 400; press; at 700 500; release; let_go; is '0 0 0 0 0'
    # The wheel while it is held goes to what is under the pointer now.
    hold; at 150 200; vctl wheel 1 >/dev/null; let_go
    check "$(yes_if "is '0 0 60 0 0'")" "the wheel still scrolls what the pointer is on ($(says))"
    vctl wheel -1 >/dev/null; is '0 0 0 0 0'
    # The box, near the page's top left; the bar and the toolbar are above it.
    top=48
    hold; at 150 $((top + 180)); press; at 150 $((top + 130)); at 150 $((top + 90)); release; let_go
    check "$(yes_if "is '0 0 90 0 0'")" "a box in the page moves alone ($(says))"
    # The page's own drag, begun before the key: it goes on.
    at 400 $((top + 72)); press; at 600 $((top + 72)); hold; at 800 $((top + 72)); let_go; release
    check "$(yes_if "says | grep -qE '^0 0 90 1 [1-9][0-9]*$'")" "text being selected when the key goes down goes on ($(says))"
    vctl hold caps >/dev/null; vctl let-go caps >/dev/null; vctl key ctrl+l >/dev/null; vctl type abc >/dev/null; sleep 0.5
    check "$(yes_if "vctl tree | grep -q '= \"abc'")" "tapped, it locks nothing: small letters ($(vctl tree | grep -oE '= "(abc|ABC)[^"]*"' | head -1))"
    spstop -f "$TARGET/vergence-browser( |$)"
    done_with
}
