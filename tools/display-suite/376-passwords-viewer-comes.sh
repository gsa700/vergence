# A password is shown at the desk, and a remote viewer comes: the viewer's very
# first picture has a plain gray place where the window is, and then the window
# with the password hidden. A window that does not answer (its program is
# stopped) stays gray. The program is passwords-stand-in, private as installed.
# And a name as long as they come is broken into lines beside its buttons.
# Pictures: long.png; first.ppm, then.ppm and stopped.ppm, as the viewer has them.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET"); s=$HEADLESS/keys; rm -f "$s"*
    asked() { [ "$(grep -c 'purpose: Show' "$s.asked" 2>/dev/null)" -ge "$1" ]; }
    # The colors in a part of a viewer's picture (x, y, width, height).
    colors() {
        python3 - "$@" <<'END'
import sys
name, x, y, w, h = sys.argv[1], *map(int, sys.argv[2:6])
data = open(name, "rb").read()
magic, size, most, px = data.split(b"\n", 3)
wide = int(size.split()[0])
seen = {px[(v * wide + u) * 3:(v * wide + u) * 3 + 3] for v in range(y, y + h) for u in range(x, x + w)}
print(len(seen), *(sorted(tuple(c) for c in seen)[0] if len(seen) == 1 else ()))
END
    }
    viewer() { # viewer FRAMES PICTURE
        env XDG_RUNTIME_DIR="$run" "$TARGET/vergence-remote-probe" --size 1920x1080 --frames "$1" --seconds 12 --name Viewer \
            --out "$OUT/$2" -- "$TARGET/vergence-remote" >"$OUT/$2.txt" 2>&1
    }
    show() { vctl pointer $((x + 763)) $((y + 153)) >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.2; vctl pointer 200 20 >/dev/null; }

    vctl spawn "$TARGET/examples/passwords-stand-in $s open" >/dev/null
    wait_for 10 win_up vergence-passwords || { check 0 "the window opened"; return; }
    sleep 1.5
    # shellcheck disable=SC2046 # its place and size
    set -- $(win_geo Passwords); x=$1 y=$2 w=$3 h=$4
    echo "  .. the window at $x,$y $w x $h"
    show; wait_for 5 asked 1; sleep 1.2
    check "$(yes_if "asked 1")" "a password is shown"
    viewer 1 first.ppm
    c=$(colors "$OUT/first.ppm" $((x + 260)) $((y + 60)) 600 300)
    check "$(yes_if "[ '$c' = '1 128 128 128' ]")" "a viewer comes: its first picture has gray there ($c)"

    sleep 0.5; show; wait_for 5 asked 2; sleep 1.2
    check "$(yes_if "asked 2")" "shown again"
    viewer 3 then.ppm
    c=$(colors "$OUT/then.ppm" $((x + 260)) $((y + 60)) 600 300)
    dots=$(colors "$OUT/then.ppm" $((x + 408)) $((y + 146)) 60 16); rest=$(colors "$OUT/then.ppm" $((x + 500)) $((y + 143)) 60 20)
    check "$(yes_if "[ '${c%% *}' -gt 10 ] && [ '${dots%% *}' -gt 1 ] && [ '${rest%% *}' = 1 ]")" "then the window, its password hidden ($c colors; $dots, $rest where it was)"

    sleep 0.5; show; wait_for 5 asked 3; sleep 1.2
    pid=$(vctl windows | grep '"vergence-passwords"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill -STOP "$pid"
    (i=0; while [ $i -lt 60 ]; do vctl pointer $((200 + i * 5)) 20 >/dev/null; sleep 0.05; i=$((i + 1)); done) &
    viewer 12 stopped.ppm; wait $!
    kill -CONT "$pid"
    c=$(colors "$OUT/stopped.ppm" $((x + 260)) $((y + 60)) 600 300)
    check "$(yes_if "asked 3 && grep -q '^frame 12' '$OUT/stopped.ppm.txt' && [ '$c' = '1 128 128 128' ]")" "one that does not answer stays gray ($c)"
    spstop -f "$TARGET/examples/passwords-stand-in"

    rm -f "$s"*
    vctl spawn "$TARGET/examples/passwords-stand-in $s open seen" >/dev/null
    wait_for 10 win_up vergence-passwords; sleep 1.5
    has() { app_tree vergence-passwords | grep -qF -- "$1"; }
    press() { # press <button>: its window's number changes as others come and go
        i=$(app_index vergence-passwords)
        vctl act "$i" "$(vctl tree "$i" | grep -F "button \"$1\"" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')" press >/dev/null
    }
    vctl focus "$(app_index vergence-passwords)" >/dev/null; sleep 0.4
    press Add; wait_for 5 has 'The password made for you'
    vctl type 'averylongnamethatgoesonandonwithnoplacetobreakitanywhereuntilitisfarwiderthanthewindowitisshownin' >/dev/null
    # The password too: three fields on, in place of the one that was made.
    for t in 1 2 3; do vctl key Tab >/dev/null; done; sleep 0.2
    vctl key ctrl+a >/dev/null; vctl type 'apasswordasfarfromshortastheycomeandwithnoplacetobreakiteither,whichistobereadinfullwhenitisshownandnotcutoffattheedge' >/dev/null; sleep 0.5
    press Save; wait_for 5 has 'Saved.'; press Show; wait_for 5 has 'button "Hide"'; sleep 0.4
    picture Passwords long >/dev/null
    # shellcheck disable=SC2046
    set -- $(app_tree vergence-passwords | grep 'label "averylong' | tail -1 | sed -E 's/.* at ([0-9]+),([0-9]+) ([0-9]+)x([0-9]+).*/\1 \3 \4/') $(app_tree vergence-passwords | grep 'button "Edit"' | sed -E 's/.* at ([0-9]+),.*/\1/')
    check "$(yes_if "[ $((${1:-0} + ${2:-0})) -le ${4:-0} ] && [ ${3:-0} -gt 40 ]")" "a long name: in lines, clear of its buttons (to $((${1:-0} + ${2:-0})), they begin at ${4:-?}, ${3:-?} high)"
    # shellcheck disable=SC2046
    set -- $(app_tree vergence-passwords | grep 'label "Password" \[secret\]' | sed -E 's/.* at ([0-9]+),([0-9]+) ([0-9]+)x([0-9]+).*/\1 \3 \4/') $(app_tree vergence-passwords | grep 'button "Hide"' | sed -E 's/.* at ([0-9]+),.*/\1/')
    check "$(yes_if "[ $((${1:-0} + ${2:-0})) -le ${4:-0} ] && [ ${3:-0} -gt 40 ]")" "a long password shown: likewise (to $((${1:-0} + ${2:-0})), Hide begins at ${4:-?}, ${3:-?} high)"
    spstop -f "$TARGET/examples/passwords-stand-in"
}
