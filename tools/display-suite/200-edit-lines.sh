# Editor milestone 2, step 1: line commands by their keys in Edit. Alt+Down
# moves the caret's line, Ctrl+Shift+D copies it below, Ctrl+Shift+K deletes
# it, Ctrl+J joins it with the next; Ctrl+Z takes one back at a time. Saved
# with Ctrl+S, the file says what happened. (Sort, Remove duplicates and
# Trim are menu-only: their unit tests are in vergence-widgets' textarea.rs.)
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    printf 'alpha\nbravo\ncharlie\n    delta\n' > "$d/lines.txt"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $d/lines.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.5
    saved() { vctl key ctrl+s >/dev/null; sleep 1; cat "$d/lines.txt"; }
    # The caret starts on alpha.
    vctl key alt+Down >/dev/null; sleep 0.3
    got=$(saved)
    check "$(yes_if "[ \"$got\" = \"$(printf 'bravo\nalpha\ncharlie\n    delta')\" ]")" "Alt+Down moves the line down"
    vctl key ctrl+shift+d >/dev/null; sleep 0.3
    got=$(saved)
    check "$(yes_if "[ \"$got\" = \"$(printf 'bravo\nalpha\nalpha\ncharlie\n    delta')\" ]")" "Ctrl+Shift+D copies it below"
    vctl key ctrl+shift+k >/dev/null; sleep 0.3
    vctl key ctrl+shift+k >/dev/null; sleep 0.3
    got=$(saved)
    check "$(yes_if "[ \"$got\" = \"$(printf 'bravo\nalpha\n    delta')\" ]")" "Ctrl+Shift+K deletes lines"
    # The caret is on delta (the line below the two deleted): up to alpha.
    vctl key Up >/dev/null; sleep 0.2
    vctl key ctrl+j >/dev/null; sleep 0.3
    got=$(saved)
    check "$(yes_if "[ \"$got\" = \"$(printf 'bravo\nalpha delta')\" ]")" "Ctrl+J joins, the indent dropped"
    for k in 1 2 3 4 5; do vctl key ctrl+z >/dev/null; sleep 0.2; done
    # (Saving between commands breaks no undo step: five commands, five undos.)
    got=$(saved)
    check "$(yes_if "[ \"$got\" = \"$(printf 'alpha\nbravo\ncharlie\n    delta')\" ]")" "five undos put it back, one command each"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null
}
