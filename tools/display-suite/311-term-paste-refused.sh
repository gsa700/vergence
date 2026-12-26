# Pastes into a program that reads nothing, until no more fits: the one that
# does not is said, in a dialog, and none before it. 15 MB each, from Edit.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HEADLESS_HOME
    text=$home/vg-refused.txt
    awk 'BEGIN { for (i = 0; i < 300000; i++) print "a line of fifty characters, to be pasted many times" }' > "$text"
    index() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    opened() { i=0; while [ -z "$(index "$1")" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done; sleep 2; }
    terms() { vctl windows | grep -c '"vergence-term"'; }
    vctl spawn "$TARGET/vergence-edit $text" >/dev/null
    opened vergence-edit; sleep 2
    vctl focus "$(index vergence-edit)" >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; sleep 1; vctl key ctrl+c >/dev/null; sleep 2
    check "$(yes_if "vctl clipboard | grep -q 'native client'")" "the text is on the clipboard"
    vctl spawn "$TARGET/vergence-term -e sleep 600" >/dev/null
    opened vergence-term
    vctl focus "$(index vergence-term)" >/dev/null; sleep 0.5
    for n in 1 2 3; do vctl key ctrl+v >/dev/null; sleep 3; done
    check "$(yes_if "[ $(terms) -eq 1 ]")" "three pastes wait, and nothing is said"
    vctl key ctrl+v >/dev/null
    i=0; while [ "$(terms)" -lt 2 ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    sleep 1
    vctl tree > "$OUT/tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'The program is not reading, so the paste was not typed.' '$OUT/tree.txt'")" "a fourth does not fit, and that is said"
    shot MEM-1 refused >/dev/null
    rm -f "$text"
}
