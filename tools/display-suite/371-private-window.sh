# A private window and a secret copy (bus v81): the window's own pixels are in
# no screenshot, recording, thumbnail or picture vctl takes, nor blurred in the
# frost of what is over it, nor its words in its tree; a viewer sees it. The
# same is asked of the same window made public first, or the test would say
# nothing. A secret on the clipboard is given to whoever pastes, and goes when
# something else is copied (which stays), after a minute, and at the lock.
magenta() { # how many pixels in a thousand are the pattern's color, or tinted by it
    python3 - "$ROOT/tools/display-suite" "$1" <<'E'
import sys
sys.path.insert(0, sys.argv[1])
import region
w, h, bpp, rows = region.read(sys.argv[2])
n = 0
for r in rows[::2]:
    for x in range(0, w * bpp, 2 * bpp):
        n += r[x] > r[x + 1] + 40 and r[x + 2] > r[x + 1] + 25
print(n * 1000 // (len(rows[::2]) * len(range(0, w, 2))))
E
}

scenario() {
    command -v python3 >/dev/null || { echo "  .. skipped: python3 is not installed"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    until_() { n=$(($1 * 10)); shift; while [ $n -gt 0 ]; do eval "$*" >/dev/null 2>&1 && return 0; sleep 0.1; n=$((n - 1)); done; return 1; }
    pattern Secrets --size 900 600 || { check 0 "the test pattern"; return; }
    move Secrets 300 200
    # Something with glass over a part of it.
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    rest=$(awk '/^\[/ { on = $0 == "[files]" } !on' "$cfg")
    printf '%s\n\n[files]\nopacity = 0.3\nfrost = 0\n' "$rest" >"$cfg"
    vctl spawn "$TARGET/vergence-files $HEADLESS_HOME" >/dev/null
    until_ 10 "vctl windows | grep -q vergence-files"
    sleep 1
    f=$(vctl windows | grep vergence-files | head -1 | cut -d' ' -f1)
    vctl move "$f" 800 400 >/dev/null
    view=$(vctl remote start MEM-1 1920x1080 Control | sed -E 's/remote view ([0-9]+)/\1/')
    seen() { sleep 0.5; rm -f "$SHOTS/remote-$view.png"; vctl remote check "$view" >/dev/null; until_ 8 "[ -s '$SHOTS/remote-$view.png' ]"; sleep 0.3; cp "$SHOTS/remote-$view.png" "$OUT/$1.png"; }
    thumb() { t=$(win_index Secrets); rm -f "$SHOTS"/thumb-*.png; vctl thumb "$t" 400 >/dev/null; until_ 8 "ls '$SHOTS' | grep -q '^thumb-'"; sleep 0.3; cp "$SHOTS"/thumb-*.png "$OUT/$1.png"; }
    captured() { rm -f "$OUT/$2.png"; vctl capture $1 --to "$OUT/$2.png" >/dev/null; until_ 8 "[ -s '$OUT/$2.png' ]"; sleep 0.4; }
    recorded() {
        rm -rf "$HEADLESS_HOME/Videos"
        vctl record start screen MEM-1 >/dev/null
        until_ 6 "vctl record | grep -q ' by '" || { vctl record stop >/dev/null; return 1; }
        sleep 1.5
        vctl record stop >/dev/null
        until_ 10 "! vctl record | grep -q '^recording'"
        v=$(ls "$HEADLESS_HOME/Videos/Screen Recordings"/*/*.mp4 "$HEADLESS_HOME/Videos/Screen Recordings"/*/*.webm 2>/dev/null | head -1)
        rm -f "$OUT/$1.png"
        timeout 20 gst-launch-1.0 -q filesrc location="$v" ! decodebin ! videoconvert ! video/x-raw,format=RGB ! pngenc snapshot=true ! filesink location="$OUT/$1.png" >/dev/null 2>&1
        [ -s "$OUT/$1.png" ]
    }
    # all NAME: every way there is, each a picture of its own.
    all() {
        seen "$1-viewer"
        shot MEM-1 "$1-shot" >/dev/null
        picture Secrets "$1-picture" >/dev/null
        thumb "$1-thumb"
        captured screen "$1-screen"
        captured "window $(win_index Secrets)" "$1-window"
        recorded "$1-recording" || echo "  .. no recording here: that part is skipped"
        vctl tree >"$OUT/$1-tree.txt"
    }
    ways="shot picture thumb screen window recording"

    all public
    for way in viewer $ways; do
        [ -s "$OUT/public-$way.png" ] || { [ $way = recording ] || check 0 "public: $way was made"; continue; }
        m=$(magenta "$OUT/public-$way.png")
        check "$(yes_if "[ '$m' -gt 100 ]")" "public, $way: the window is in it ($m in 1000)"
    done
    check "$(yes_if "grep -q 'pattern words' '$OUT/public-tree.txt'")" "public: its words are in its tree"

    vctl focus "$(win_index Secrets)" >/dev/null; sleep 0.4
    vctl key p >/dev/null; sleep 0.5
    vctl focus "$(vctl windows | grep vergence-files | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    all private
    for way in $ways; do
        [ -s "$OUT/private-$way.png" ] || { [ $way = recording ] || check 0 "private: $way was made"; continue; }
        m=$(magenta "$OUT/private-$way.png")
        check "$(yes_if "[ '$m' = 0 ]")" "private, $way: nothing of it ($m in 1000)"
    done
    check "$(yes_if "! grep -q 'pattern words' '$OUT/private-tree.txt'")" "private: its words are in no tree"
    vctl focus "$(win_index Secrets)" >/dev/null; sleep 0.4
    vctl key p >/dev/null; sleep 0.8; vctl tree >"$OUT/again-tree.txt"
    check "$(yes_if "grep -q 'pattern words' '$OUT/again-tree.txt'")" "public again: they are"
    vctl key p >/dev/null; sleep 0.8; vctl tree >"$OUT/private-again-tree.txt"
    check "$(yes_if "! grep -q 'pattern words' '$OUT/private-again-tree.txt'")" "and private again: they are not"
    vctl focus "$(vctl windows | grep vergence-files | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    m=$(magenta "$OUT/private-viewer.png")
    check "$(yes_if "[ '$m' -gt 100 ]")" "private: a viewer sees it ($m in 1000)"
    # What the pictures left behind: the screen's frost over it is as it was.
    seen private-after
    d=$(python3 "$ROOT/tools/display-suite/region.py" "$OUT/private-viewer.png" "$OUT/private-after.png" 800 400 380 380)
    check "$(yes_if "awk 'BEGIN { exit !($d < 1) }'")" "and the frost over it is as before the pictures (differs by $d)"
    vctl remote stop "$view" >/dev/null

    # The clipboard.
    a=$HEADLESS/secret
    rm -rf "$a"; mkdir -p "$a"
    echo "not for everyone" >"$a/copy.txt"
    vctl spawn "$TARGET/examples/clip $a" >/dev/null; until_ 8 "vctl windows | grep -q '\"clip\"'"
    secret() { grep -q x-kde-passwordManagerHint "$1/kinds"; }
    vctl focus "$(vctl windows | grep '"clip"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    vctl key s >/dev/null
    check "$(yes_if "until_ 5 secret '$a'")" "a secret copied is on the clipboard, and marked"
    vctl key v >/dev/null
    check "$(yes_if "until_ 5 cmp -s '$a/copy.txt' '$a/pasted.txt'")" "and is pasted"
    began=$(date +%s)
    rm -f "$a/pasted.txt"; vctl key d >/dev/null; sleep 1; vctl key v >/dev/null
    check "$(yes_if "until_ 5 cmp -s '$a/copy.txt' '$a/pasted.txt' && secret '$a'")" "and so is one copied right after something else"
    vctl key t >/dev/null; sleep 0.5
    vctl key r >/dev/null; vctl focus "$(win_index Secrets)" >/dev/null; sleep 3
    check "$(yes_if "! secret '$a' && grep -q text/plain '$a/kinds' && ! grep -q refused '$a/kinds'")" "one copied without the keyboard is refused"
    vctl focus "$(vctl windows | grep '"clip"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    rm -f "$a/pasted.txt"; vctl key v >/dev/null
    check "$(yes_if "until_ 5 cmp -s '$a/copy.txt' '$a/pasted.txt'")" "and what was there before is still pasted"
    vctl key s >/dev/null; until_ 5 secret "$a"; began=$(date +%s)
    vctl key t >/dev/null
    check "$(yes_if "until_ 5 '! secret $a' && grep -q text/plain '$a/kinds'")" "something else copied takes its place"
    sleep 20
    vctl key s >/dev/null; until_ 5 secret "$a"
    while [ $(($(date +%s) - began)) -lt 65 ]; do sleep 1; done
    check "$(yes_if "secret '$a'")" "a later secret does not go at the first one's time"
    check "$(yes_if "until_ 25 '! secret $a' && ! grep -q text/plain '$a/kinds'")" "but at its own, and nothing is left"
    rm -f "$a/pasted.txt"; vctl key v >/dev/null
    check "$(yes_if "until_ 8 '[ -f $a/pasted.txt ]' && ! [ -s '$a/pasted.txt' ]")" "nor pasted"
    vctl key t >/dev/null; sleep 61
    check "$(yes_if "grep -q text/plain '$a/kinds'")" "what is no secret stays"
    vctl key s >/dev/null; until_ 5 secret "$a"
    vctl lock now >/dev/null
    check "$(yes_if "until_ 5 '! secret $a'")" "the session locks: the secret goes"
}
