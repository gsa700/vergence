# A paste into a program that reads nothing, one the system takes whole and one
# much too long for it: Terminal goes on working (another tab takes a command),
# the interrupt key ends the program, and its shell takes the next command and
# none of the paste. The text is copied from Edit.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HEADLESS_HOME
    rc=$home/vg-unread-rc
    rm -f "$OUT"/ran-*.txt "$OUT/left.txt"
    # vctl types small letters, digits and a few signs only.
    printf '%s\n' "PS1='$ '" \
        "vgran() { echo ran > $OUT/ran-\$1.txt; }" \
        "vgleft() { echo left >> $OUT/left.txt; }" > "$rc"
    index() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    opened() { i=0; while [ -z "$(index "$1")" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done; sleep 2; }
    # Waits for a file: a machine under load takes its time.
    came() { i=0; while [ ! -s "$1" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; [ -s "$1" ]; }
    say() { vctl type "$1" >/dev/null; vctl key Return >/dev/null; }
    # $1 lines of 9 bytes on the clipboard, from an Edit that goes on running
    # (it holds them) until the next.
    copied() {
        [ -n "$editor" ] && { kill "$editor" 2>/dev/null; sleep 1; }
        awk -v n="$1" 'BEGIN { for (i = 0; i < n; i++) print "vgleft x" }' > "$home/vg-unread-$1.txt"
        vctl spawn "$TARGET/vergence-edit $home/vg-unread-$1.txt" >/dev/null
        opened vergence-edit
        editor=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        vctl focus "$(index vergence-edit)" >/dev/null; sleep 0.5
        vctl key ctrl+a >/dev/null; sleep 0.3; vctl key ctrl+c >/dev/null; sleep 1
        check "$(yes_if "vctl clipboard | grep -q 'native client'")" "$1 lines are on the clipboard"
        vctl focus "$(index vergence-term)" >/dev/null; sleep 0.5
    }
    editor=
    vctl spawn "env SHELL=/bin/sh ENV=$rc $TARGET/vergence-term" >/dev/null
    opened vergence-term
    vctl focus "$(index vergence-term)" >/dev/null; sleep 0.5
    say "vgran one"
    check "$(yes_if "came '$OUT/ran-one.txt'")" "the shell takes a command"

    # 8,000 bytes: the system takes them all, and looks at no key behind them.
    copied 889
    say "sleep 600"; sleep 0.8
    vctl key ctrl+v >/dev/null; sleep 1
    vctl key ctrl+c >/dev/null; sleep 1
    say "vgran short"
    check "$(yes_if "came '$OUT/ran-short.txt'")" "after 8,000 bytes the interrupt key ends the program, and its shell takes a command"

    # 270 KB: several times what the system takes.
    copied 30000
    say "sleep 600"; sleep 0.8
    vctl key ctrl+v >/dev/null; sleep 1.5
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgran two"
    check "$(yes_if "came '$OUT/ran-two.txt'")" "with the paste waiting, another tab takes a command"
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    vctl key ctrl+c >/dev/null; sleep 1
    say "vgran three"
    check "$(yes_if "came '$OUT/ran-three.txt'")" "after 270 KB the interrupt key ends the program, and its shell takes a command"
    left=$(wc -l < "$OUT/left.txt" 2>/dev/null || echo 0)
    check "$(yes_if "[ $left -eq 0 ]")" "no line of either paste ran ($left did)"
    rm -f "$rc" "$home"/vg-unread-*.txt
}
