# The desktop's files are worked with as FileView's are, by the same code: its
# menu and keys, its undo, a copy asked about where the name is taken, long
# work in a small window with Stop (the desktop used to stand still until a
# copy was done). A file cut in FileView and pasted on the desktop, or the
# other way, is moved: the two are programs of their own, and what was cut is
# kept where both can see it.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    trash=$HEADLESS_HOME/.local/share/Trash
    src=$HEADLESS_HOME/from
    rm -rf "$desk" "$trash" "$src"; mkdir -p "$desk/papers" "$src"
    for n in alpha beta delta gamma; do echo "$n" > "$desk/$n.txt"; done
    echo cut > "$src/moved.txt"
    if grep -qx '\[desktop\]' "$cfg" 2>/dev/null; then sed -i 's/^\[desktop\]$/[desktop]\nvolumes = false/' "$cfg"
    else printf '\n[desktop]\nvolumes = false\n' >> "$cfg"; fi
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1.5
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    ox=$1; oy=$2
    # Down the first column: Home 0, Trash 1, alpha 2, beta 3, delta 4,
    # gamma 5, papers 6.
    to() { vctl pointer $((ox + 60)) $((oy + 12 + $1 * 100 + 30)) >/dev/null; sleep 0.2; }
    click() { vctl press left >/dev/null; vctl release left >/dev/null; sleep "${1:-0.6}"; }
    bare() { vctl pointer $((ox + 500)) $((oy + 850)) >/dev/null; sleep 0.2; }
    key() { vctl key "$1" >/dev/null; sleep "${2:-0.8}"; }
    asked() { vctl tree | grep -qF "$1"; }
    has() { [ -e "$desk/$1" ]; }
    list() { ls "$desk" | tr '\n' ' '; }
    dialogs() { vctl windows | grep '"vergence-desktop"' | grep -vc '"Desktop"'; }
    menu() { # menu <lines down>
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
        n=0; while [ $n -lt "$1" ]; do vctl key Down >/dev/null; n=$((n + 1)); done
        vctl key Return >/dev/null; sleep "${2:-1}"
    }
    press_button() { # press_button <name>: in the window in front
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }

    # The menus, to look at, and no two commands on one key.
    to 2; click; vctl press right >/dev/null; vctl release right >/dev/null; sleep 1
    shot MEM-1 file-menu >/dev/null; key Escape 0.4
    bare; vctl press right >/dev/null; vctl release right >/dev/null; sleep 1
    shot MEM-1 ground-menu >/dev/null; key Escape 0.4
    to 2; click
    i=$(vctl windows | grep '"vergence-desktop"' | head -1 | cut -d' ' -f1)
    vctl commands "$i" > "$OUT/commands.txt"
    check "$(yes_if "! grep -q FAULT '$OUT/commands.txt' && grep -q Duplicate '$OUT/commands.txt'")" "its commands' keys are sound"

    # Duplicate, the Trash, and undo of each.
    key ctrl+d
    check "$(yes_if "has 'alpha copy.txt'")" "Ctrl+D duplicates ($(list))"
    key ctrl+z
    check "$(yes_if "! has 'alpha copy.txt' && has alpha.txt")" "Ctrl+Z takes the copy away ($(list))"
    to 3; click; key Delete
    check "$(yes_if "! has beta.txt")" "Delete moves to the Trash"
    key ctrl+z
    check "$(yes_if "has beta.txt")" "Ctrl+Z puts it back"

    # Shift+click: the run between.
    bare; click; to 2; click; vctl hold shift >/dev/null; to 4; click; vctl let-go shift >/dev/null
    shot MEM-1 run >/dev/null
    key Delete
    check "$(yes_if "! has alpha.txt && ! has beta.txt && ! has delta.txt && has gamma.txt")" "Shift+click chooses the run ($(list))"
    key ctrl+z
    check "$(yes_if "has alpha.txt && has beta.txt && has delta.txt")" "one undo brings all three back ($(list))"

    # A new file where the menu was opened, its name ready to type.
    bare; menu 2
    check "$(yes_if "has 'New file.txt' && asked 'New name'")" "a new file is there, its name ready to type"
    vctl type shopping >/dev/null; key Return
    check "$(yes_if "has shopping && ! has 'New file.txt'")" "it takes the name typed ($(list))"
    shot MEM-1 new-file >/dev/null
    key ctrl+z; key ctrl+z
    check "$(yes_if "! has shopping && ! has 'New file.txt'")" "undone: the name, then the file ($(list))"

    # Cut in FileView, pasted here; and back.
    vctl spawn "$TARGET/vergence-files $src" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    vctl move "$(app_index vergence-files)" $((ox + 700)) $((oy + 60)) >/dev/null; sleep 0.5
    vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    key ctrl+a 0.4; key ctrl+x
    to 0; click; key ctrl+v 1.2
    check "$(yes_if "has moved.txt && [ ! -e '$src/moved.txt' ]")" "cut in FileView, pasted on the desktop: moved ($(list))"
    to 2; click; key ctrl+x
    vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4; key ctrl+v 1.2
    check "$(yes_if "! has alpha.txt && [ -e '$src/alpha.txt' ]")" "cut on the desktop, pasted in FileView: moved"

    # A name taken: asked in front, with every way out.
    echo older > "$desk/alpha.txt"; sleep 1.5
    key ctrl+a 0.4; key ctrl+c
    to 0; click; key ctrl+v 1.2
    check "$(yes_if "[ $(dialogs) = 1 ] && asked 'already on the desktop' && asked 'Keep both'")" "a name taken is asked about in front"
    shot MEM-1 clash >/dev/null
    key Return
    check "$(yes_if "[ $(dialogs) = 0 ] && [ \"\$(cat '$desk/alpha.txt')\" = older ] && ! has 'alpha 2.txt'")" "Return is Cancel ($(list))"
    to 0; click; key ctrl+v 1.2; press_button "Keep both"; sleep 1.2
    check "$(yes_if "[ \"\$(cat '$desk/alpha.txt')\" = older ] && [ \"\$(cat '$desk/alpha 2.txt')\" = alpha ]")" "Keep both keeps both ($(list))"
    to 0; click; key ctrl+v 1.2; press_button "Replace"; sleep 1.2
    check "$(yes_if "[ \"\$(cat '$desk/alpha.txt')\" = alpha ]")" "Replace replaces"

    # Something else copied since (in Edit): that is what a paste means now.
    mkdir -p "$HEADLESS_HOME/other"; echo words >"$HEADLESS_HOME/other/note.txt"
    vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    key ctrl+a 0.4; key ctrl+x
    vctl spawn "$TARGET/vergence-edit $HEADLESS_HOME/other/note.txt" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1; vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.4
    key ctrl+a 0.4; key ctrl+c
    vctl spawn "$TARGET/vergence-files $HEADLESS_HOME/other" >/dev/null; sleep 2
    vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    key ctrl+v 1.2
    shot MEM-1 copied-since >/dev/null
    check "$(yes_if "[ -e '$src/alpha.txt' ] && [ ! -e '$HEADLESS_HOME/other/alpha.txt' ] && asked 'there are no files to paste'")" "text copied since the cut: the file stays, and a word says why"

    # Long work: in Transfers, with Cancel, the desktop answering meanwhile.
    rm -f "$desk"/*.txt; head -c 800000000 /dev/urandom > "$desk/big.bin"; sleep 1.5
    to 2; menu 10 1.5
    check "$(yes_if "wait_for 4 asked 'Compressing in Desktop' && asked 'button \"Cancel\"'")" "a long job is in Transfers, with Cancel"
    shot MEM-1 going >/dev/null
    to 3; click
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.6; shot MEM-1 meanwhile >/dev/null; key Escape 0.3
    press_button Cancel; sleep 2
    check "$(yes_if "[ $(dialogs) = 0 ] && ! has big.bin.zip && has big.bin")" "Cancel ends it, nothing left behind ($(dialogs) windows; $(list))"
    printf '%s\n' "$kept" > "$cfg"
    rm -rf "$desk" "$trash" "$src" "$HEADLESS_HOME/other"
}
