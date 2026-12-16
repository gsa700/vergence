# Told of changes (APP-5, vergence_ui::watch): Edit and FileView watch the
# file or folder they show instead of looking every two seconds, so a change
# made elsewhere shows at once (within 1.5 s here), and left alone they wake
# for nothing.
scenario() {
    d=$OUT/files
    mkdir -p "$d"
    printf 'first words\n' > "$d/notes.txt"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    gave_up() { cat /proc/"$1"/task/*/status 2>/dev/null | awk '/^voluntary_ctxt_switches/ { n += $2 } END { print n + 0 }'; }
    calc() { # the keyboard elsewhere, the pointer away: as app-check leaves an app
        vctl spawn "$TARGET/vergence-calc" >/dev/null; sleep 1.5
        vctl focus "$(vctl windows | grep '"vergence-calc"' | head -1 | cut -d' ' -f1)" >/dev/null
        vctl pointer 5 5 >/dev/null
    }
    calc
    # Edit: the file rewritten elsewhere, the way an editor saves (a new file renamed over it).
    vctl spawn "$TARGET/vergence-edit $d/notes.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    a=$(gave_up "$pid"); sleep 5; b=$(gave_up "$pid")
    check "$(yes_if "[ $((b - a)) -le 1 ]")" "Edit left alone: at rest ($((b - a)) wakes in 5 s)"
    printf 'second words\n' > "$d/.notes.new"; mv "$d/.notes.new" "$d/notes.txt"
    sleep 1.5
    vctl tree > "$OUT/edit.tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'second words' \"$OUT/edit.tree.txt\"")" "Edit: the file changed elsewhere, read again at once"
    kill "$pid" 2>/dev/null; sleep 0.5
    # FileView: a file made in the folder shown.
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-files $d" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-files"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2.5
    pid=$(vctl windows | grep '"vergence-files"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    a=$(gave_up "$pid"); sleep 5; b=$(gave_up "$pid")
    check "$(yes_if "[ $((b - a)) -le 1 ]")" "FileView left alone: at rest ($((b - a)) wakes in 5 s)"
    : > "$d/arrived.txt"
    sleep 1.5
    vctl tree > "$OUT/files.tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'arrived.txt' \"$OUT/files.tree.txt\"")" "FileView: a file made in the folder shows at once"
    kill "$pid" 2>/dev/null
}
