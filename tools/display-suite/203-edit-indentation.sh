# Editor milestone 3, step 2: the status line's indentation menu. A file
# indented with tabs is converted to spaces (Tab width: 4), saved, and its
# bytes checked: only the indentation changed; then converted back to tabs.
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    printf 'def f():\n\tif x:\n\t\treturn 1  \n' > "$d/tabs.py"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $d/tabs.py" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(app_index vergence-edit)
    vctl focus "$w" >/dev/null; sleep 0.5
    w=$(app_index vergence-edit)
    menu() {
        n=$(vctl tree | grep -m1 '"Indentation"' | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$w" "$n" set "$1" >/dev/null; sleep 0.5
    }
    menu "Tab width 4"
    menu "Convert to spaces"
    vctl key ctrl+s >/dev/null; sleep 1
    got=$(cat "$d/tabs.py")
    want=$(printf 'def f():\n    if x:\n        return 1  ')
    check "$(yes_if "[ \"$got\" = \"$want\" ]")" "tabs to spaces, only the indentation"
    # Tab now inserts spaces too.
    vctl key ctrl+Home >/dev/null; vctl key Tab >/dev/null; sleep 0.3
    vctl key ctrl+s >/dev/null; sleep 1
    check "$(yes_if "head -1 \"$d/tabs.py\" | grep -qx '    def f():'")" "Tab now inserts spaces"
    menu "Convert to tabs"
    vctl key ctrl+s >/dev/null; sleep 1
    got=$(cat "$d/tabs.py")
    want=$(printf '\tdef f():\n\tif x:\n\t\treturn 1  ')
    check "$(yes_if "[ \"$got\" = \"$want\" ]")" "and back to tabs"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null
}
