# The password prompt when its question goes away under the person's hands: it
# stays and says so, and takes what is still typed. None of it reaches the next
# question or the window behind. And a prompt, a recovery key on it above all, is
# in no picture vctl takes; a remote viewer sees that it is up, and not the key.
differ() { # how many pixels of two pictures are not the same
    python3 - "$ROOT/tools/display-suite" "$1" "$2" <<'E'
import sys
sys.path.insert(0, sys.argv[1])
import region
a, b = (region.read(p) for p in sys.argv[2:4])
bpp = a[2]
print(sum(p[x:x + 3] != q[x:x + 3] for p, q in zip(a[3], b[3]) for x in range(0, len(p), bpp)))
E
}

scenario() {
    command -v python3 >/dev/null || { echo "  .. skipped: python3 is not installed"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit || { check 0 "the editor opened"; return; }
    vctl focus "$(win_index vergence-edit)" >/dev/null; sleep 0.6
    vctl type before >/dev/null
    wrote() { vctl tree | grep -q "$1"; }
    check "$(yes_if "wait_for 4 wrote before")" "the window behind takes what is typed"
    is() { [ "$(vctl prompt)" = "$1" ]; }

    vctl prompt ask 1 Show one >/dev/null; sleep 1
    vctl type first >/dev/null
    check "$(yes_if "is 'asks 1, 5 typed, 0 waits'")" "a password is begun"
    vctl prompt withdraw 1 >/dev/null
    check "$(yes_if "is 'over 1, 0 typed, 0 waits'")" "withdrawn: the prompt stays, and forgets it"
    vctl prompt ask 2 Everything >/dev/null
    vctl type second >/dev/null; sleep 1
    check "$(yes_if "is 'over 1, 0 typed, 1 waits'")" "the next question waits, and has none of it"
    vctl key Return >/dev/null
    check "$(yes_if "is 'asks 2, 0 typed, 0 waits'")" "Enter closes the one, and the next comes up empty"
    vctl type early >/dev/null
    check "$(yes_if "is 'asks 2, 0 typed, 0 waits'")" "and takes nothing in its first moment"
    vctl prompt withdraw 2 >/dev/null; vctl type third >/dev/null
    vctl prompt ask 3 Again >/dev/null; vctl prompt withdraw 3 >/dev/null
    check "$(yes_if "is 'over 2, 0 typed, 0 waits'")" "one withdrawn while it waits never comes"
    vctl key Return >/dev/null; sleep 0.5
    check "$(yes_if "is 'none, 0 typed, 0 waits'")" "and then it is gone"
    vctl type after >/dev/null
    check "$(yes_if "wait_for 4 wrote beforeafter && ! wrote first && ! wrote second && ! wrote third")" "the window behind has its keyboard back, and nothing of the password"
    vctl prompt ask 4 Nobody >/dev/null; vctl prompt withdraw 4 >/dev/null
    check "$(yes_if "is 'over 4, 0 typed, 0 waits' && wait_for 13 is 'none, 0 typed, 0 waits'")" "with nobody typing it goes by itself"

    vctl prompt ask 6 Nobody >/dev/null; vctl prompt left >/dev/null
    check "$(yes_if "is 'over 6, 0 typed, 0 waits'")" "vdm going away ends its question too"
    vctl prompt ask 7 Nobody >/dev/null; vctl prompt left >/dev/null
    check "$(yes_if "is 'over 6, 0 typed, 0 waits'")" "and one that waited for its turn"
    vctl key Return >/dev/null; sleep 0.3

    # Behind the lock: the window has the keyboard again after the unlock.
    vctl focus "$(win_index vergence-edit)" >/dev/null; sleep 0.3
    vctl prompt ask 8 Nobody >/dev/null; vctl prompt withdraw 8 >/dev/null
    vctl lock now >/dev/null; sleep 0.5; vctl lock test-unlock >/dev/null; sleep 0.5
    vctl prompt | grep -q none || vctl key Return >/dev/null
    vctl type lone >/dev/null
    check "$(yes_if "wait_for 4 wrote afterlone")" "locked while it says that it is over: the keyboard comes back"
    vctl prompt ask 9 Nobody >/dev/null; vctl lock now >/dev/null; sleep 0.5
    vctl prompt withdraw 9 >/dev/null
    check "$(yes_if "wait_for 14 is 'none, 0 typed, 0 waits'")" "one that ends behind the lock is gone"
    vctl lock test-unlock >/dev/null; sleep 0.5; vctl type ly >/dev/null
    check "$(yes_if "wait_for 4 wrote afterlonely")" "and the keyboard comes back"

    # What pictures there are of it.
    vctl focus "$(win_index vergence-edit)" >/dev/null
    view=$(vctl remote start MEM-1 1920x1080 Control | sed -E 's/remote view ([0-9]+)/\1/')
    seen() { sleep 0.5; rm -f "$SHOTS/remote-$view.png"; vctl remote check "$view" >/dev/null; wait_for 8 [ -s "$SHOTS/remote-$view.png" ]; sleep 0.3; cp "$SHOTS/remote-$view.png" "$OUT/$1.png"; }
    # Without the caret, which blinks: the desktop has the keyboard.
    vctl minimize "$(win_index vergence-edit)" >/dev/null 2>&1; sleep 1
    shot MEM-1 none >/dev/null
    vctl prompt ask 5 Show >/dev/null; sleep 0.5
    shot MEM-1 asked >/dev/null; seen viewer-asked
    vctl prompt key K7QMX-2XWP4-9RTDC-H4VN8-C6JYW-3GKSA >/dev/null
    shot MEM-1 key >/dev/null; seen viewer-key
    vctl prompt key 22222-22222-22222-22222-22222-22222 >/dev/null; seen viewer-other-key
    a=$(differ "$OUT/none.png" "$OUT/asked.png"); b=$(differ "$OUT/none.png" "$OUT/key.png")
    check "$(yes_if "[ '$a' -lt 3000 ] && [ '$b' -lt 3000 ]")" "the prompt is in no shot ($a and $b pixels differ)"
    a=$(differ "$OUT/viewer-asked.png" "$OUT/viewer-key.png"); b=$(differ "$OUT/viewer-key.png" "$OUT/viewer-other-key.png")
    check "$(yes_if "[ '$a' -gt 3000 ] && [ '$b' -lt 200 ]")" "a viewer sees the page change ($a), and not which key it is ($b)"
    vctl prompt withdraw 5 >/dev/null; vctl key Return >/dev/null
}
