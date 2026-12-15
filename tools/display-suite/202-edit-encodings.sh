# Editor milestone 2, step 4: other encodings in Edit. A Windows-1252 file
# opens editable, said not to be UTF-8, its encoding in the status line;
# typed into and saved, it is still Windows-1252 (its é is one byte, 0xE9).
# A UTF-16 LE file (by its mark) opens as UTF-16 LE and is saved as it was:
# the mark and two bytes a character. The window is pictured.
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    printf 'caf\351 cr\350me\n' > "$d/western.txt"
    printf '\377\376h\000i\000\n\000' > "$d/wide.txt"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $d/western.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    vctl tree > "$OUT/western.tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'is not UTF-8' \"$OUT/western.tree.txt\"")" "the guess is said"
    check "$(yes_if "grep -q 'Western (Windows-1252)' \"$OUT/western.tree.txt\"")" "the status line names it"
    check "$(yes_if "grep -q 'café crème' \"$OUT/western.tree.txt\"")" "its text read right"
    picture "western.txt" "western" >/dev/null
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.5
    vctl key ctrl+End >/dev/null
    vctl type "ok" >/dev/null; sleep 0.3
    vctl key ctrl+s >/dev/null; sleep 1
    got=$(od -An -tx1 "$d/western.txt" | tr -d ' \n')
    check "$(yes_if "[ \"$got\" = 636166e9206372e86d650a6f6b ]")" "saved in Windows-1252 still ($got)"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null; sleep 0.5
    vctl spawn "$TARGET/vergence-edit $d/wide.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    check "$(yes_if "says vergence-edit 'UTF-16 LE'")" "UTF-16 by its mark"
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.5
    vctl key ctrl+End >/dev/null
    vctl type "a" >/dev/null; sleep 0.3
    vctl key ctrl+s >/dev/null; sleep 1
    got=$(od -An -tx1 "$d/wide.txt" | tr -d ' \n')
    check "$(yes_if "[ \"$got\" = fffe680069000a006100 ]")" "saved as UTF-16 LE, its mark kept ($got)"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null
}
