# Terminal's desktop notifications (terminal refinements milestone 1): a
# program asks for one (OSC 9, as Claude Code does) in a tab that isn't in
# front, and a notification card shows, from Terminal, with its text; the
# same from the tab in front shows nothing (you're looking at it); a burst of
# them from a program shows one (at most one a tab every few seconds).
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    rc=$home/vg-notify-rc
    # vctl types small letters, digits and a few signs: the shell's own words
    # for the rest, read at its start (sh reads $ENV).
    printf '%s\n' "PS1='$ '" \
        "vgnote() { sleep 2; printf '\\033]9;%s\\007' \"\$1\"; }" \
        "vgburst() { sleep 2; for i in 1 2 3 4 5 6; do printf '\\033]9;burst %s\\007' \$i; done; }" > "$rc"
    vctl spawn "env SHELL=/bin/sh ENV=$rc $TARGET/vergence-term" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    vctl focus "$t" >/dev/null
    sleep 0.5
    cards() { vctl notes | grep -c 'vergence-term' ; }
    say() { vctl type "$1" >/dev/null; vctl key Return >/dev/null; }

    # A second tab asks for one, then the first tab is brought to the front
    # before it comes: the second tab isn't being looked at.
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgnote elsewhere"
    vctl key ctrl+Tab >/dev/null
    sleep 3.5
    vctl notes > "$OUT/notes-elsewhere.txt"
    check "$(yes_if "grep -q 'elsewhere' '$OUT/notes-elsewhere.txt'")" "a tab not in front: its notification shows"
    check "$(yes_if "grep -q 'vergence-term' '$OUT/notes-elsewhere.txt'")" "the card is Terminal's"

    # The tab in front of the focused window asks: nothing shows.
    say "vgnote infront"
    sleep 3.5
    vctl notes > "$OUT/notes-infront.txt"
    check "$(yes_if "! grep -q 'infront' '$OUT/notes-infront.txt'")" "the tab in front: no notification"

    # A burst from the second tab, out of sight: one card, not six.
    vctl key ctrl+Tab >/dev/null; sleep 0.5
    sleep 5.5
    say "vgburst"
    vctl key ctrl+Tab >/dev/null
    sleep 3.5
    vctl notes > "$OUT/notes-burst.txt"
    n=$(grep -c 'burst' "$OUT/notes-burst.txt")
    check "$(yes_if "[ '$n' = 1 ]")" "a burst of six shows one card ($n)"

    rm -f "$rc"
}
