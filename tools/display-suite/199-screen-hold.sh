# Holds (screen hold milestone 1): a program keeps the screens on, or only
# the machine awake, over D-Bus as on other desktops (ScreenSaver's Inhibit,
# the portal's Inhibit), and the hold ends when it lets go or its connection
# closes. `vctl energy holds` lists them (the idle clock itself runs only on
# real monitors).
scenario() {
    headless "1280x800 300x190@60" || { check 0 "headless session"; return; }
    hold=$TARGET/examples/hold
    holds() { vctl energy holds; }
    # Settings > Energy follows them.
    vctl spawn "$TARGET/vergence-settings --page energy" >/dev/null
    stree() { vctl tree | awk '/^window / { on = index($0, "vergence-settings") > 0 } on'; }
    wait_for 10 sh -c "vctl tree | grep -q 'Nothing now'"
    check "$(yes_if "stree | grep -q 'Nothing now'")" "Settings > Energy: nothing keeps them awake"
    # ScreenSaver, let go by UnInhibit.
    "$hold" screensaver 3 release >"$OUT/ss.txt" 2>&1 &
    wait_for 5 grep -q held "$OUT/ss.txt"
    holds >"$OUT/holds-1.txt"
    check "$(yes_if "grep -q '^screens .*: playing a test video' '$OUT/holds-1.txt'")" "ScreenSaver.Inhibit keeps the screens on"
    wait_for 5 sh -c "vctl tree | grep -q 'Keeping the screens on: playing a test video'"
    check "$(yes_if "stree | grep -q 'Keeping the screens on: playing a test video'")" "Settings > Energy names it, live"
    shot MEM-1 energy-held >/dev/null
    wait_for 6 grep -q released "$OUT/ss.txt"
    check "$(yes_if "[ \"\$(vctl energy holds)\" = 'no holds' ]")" "UnInhibit lets them go"
    wait
    # ScreenSaver, its program gone without letting go.
    "$hold" screensaver 2 >"$OUT/ss2.txt" 2>&1 &
    pid=$!
    wait_for 5 grep -q held "$OUT/ss2.txt"
    check "$(yes_if "vctl energy holds | grep -q '^screens'")" "held again"
    wait "$pid"
    sleep 0.5
    check "$(yes_if "[ \"\$(vctl energy holds)\" = 'no holds' ]")" "a program that leaves without letting go leaves no hold"
    # The portal: suspend holds the machine only; Close lets go.
    "$hold" portal-suspend 3 release >"$OUT/p.txt" 2>&1 &
    wait_for 5 grep -q held "$OUT/p.txt"
    holds >"$OUT/holds-2.txt"
    check "$(yes_if "grep -q '^machine .*: playing test sound' '$OUT/holds-2.txt'")" "the portal's Inhibit (suspend) keeps the machine awake only"
    wait_for 6 grep -q released "$OUT/p.txt"
    check "$(yes_if "[ \"\$(vctl energy holds)\" = 'no holds' ]")" "the Request's Close lets go"
    wait
    "$hold" portal-idle 2 >"$OUT/p2.txt" 2>&1 &
    wait_for 5 grep -q held "$OUT/p2.txt"
    check "$(yes_if "vctl energy holds | grep -q '^screens'")" "the portal's Inhibit (idle) keeps the screens on"
    wait
}
