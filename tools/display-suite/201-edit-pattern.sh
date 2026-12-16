# Editor milestone 2, step 3: patterns in Edit's find bar. "x.z" looked for as
# text finds only the "x.z" written so; Alt+R makes it a pattern and it finds
# x1z, xyz, X1Z (Match case is off by default) and x.z, not xz; Alt+R again
# and it is text again. The bar is pictured with Pattern on. (Groups, replacing and the reasons a pattern is refused are
# unit-tested: vctl types only letters, digits and a few marks.)
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    printf 'x1z xyz xz\nX1Z and x.z\n' > "$d/find.txt"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $d/find.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.5
    vctl key ctrl+f >/dev/null; sleep 0.5
    vctl type "x.z" >/dev/null; sleep 0.8
    check "$(yes_if "says vergence-edit '\"1 of 1\"|1 found'")" "as text: only the x.z written so"
    vctl key alt+r >/dev/null; sleep 0.8
    vctl tree > "$OUT/pattern.tree.txt" 2>/dev/null
    check "$(yes_if "grep -qE '\"1 of 4\"|4 found' \"$OUT/pattern.tree.txt\"")" "as a pattern: x1z, xyz, X1Z and x.z"
    picture "find.txt" "pattern-on" >/dev/null
    vctl key alt+r >/dev/null; sleep 0.8
    check "$(yes_if "says vergence-edit '\"1 of 1\"|1 found'")" "Alt+R again: text again"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null
}
