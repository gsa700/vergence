# The desktop is a folder: a click on the chosen icon's name renames it in
# place, a new folder comes with its name ready to type, a long name shows
# whole when its icon is chosen or rested on, and Empty Trash asks in a window
# in front of everything, where Return deletes nothing (it was a strip inside
# the desktop's own window, under every other: with the desktop covered,
# nothing seemed to happen). FileView's Trash window asks in the same way.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    trash=$HEADLESS_HOME/.local/share/Trash
    rm -rf "$desk" "$trash"; mkdir -p "$desk" "$trash/files" "$trash/info"
    long="Minutes of the spring meeting about the harbor and the new bridge, second draft.txt"
    : > "$desk/$long"
    : > "$desk/notes.txt"
    printf '[Desktop Entry]\nType=Application\nName=Invoice\nExec=touch %s/started\n' "$OUT" > "$desk/zz-run.desktop"
    # Two names alike but for their ends, which the cut keeps (last in the
    # column: the places below count on it).
    : > "$desk/zzz survey of the harbor and the bridge 2025.pdf"
    : > "$desk/zzz survey of the harbor and the bridge 2026.pdf"
    rm -f "$OUT/started"
    fill() {
        for n in one two three; do
            : > "$trash/files/$n.txt"
            printf '[Trash Info]\nPath=/tmp/%s.txt\nDeletionDate=2026-01-01T00:00:00\n' "$n" > "$trash/info/$n.txt.trashinfo"
        done
    }
    fill
    # No drives' icons (this machine's own would move the rest), under
    # [desktop] if there is one.
    if grep -qx '\[desktop\]' "$cfg" 2>/dev/null; then sed -i 's/^\[desktop\]$/[desktop]\nvolumes = false/' "$cfg"
    else printf '\n[desktop]\nvolumes = false\n' >> "$cfg"; fi
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # A headless session starts no desktop of its own.
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1.5
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    ox=$1; oy=$2
    # The icons down the first column: Home 0, Trash 1, the long name 2,
    # notes 3, the launcher 4.
    to() { vctl pointer $((ox + 60)) $((oy + 12 + $1 * 100 + $2)) >/dev/null; sleep 0.2; }
    click() { vctl press left >/dev/null; vctl release left >/dev/null; sleep "${1:-0.9}"; }
    away() { vctl pointer $((ox + 900)) $((oy + 700)) >/dev/null; sleep 0.2; }
    dialogs() { vctl windows | grep '"vergence-desktop"' | grep -vc '"Desktop"'; }
    asked() { vctl tree | grep -qF "$1"; }
    in_trash() { ls "$trash/files" | wc -l | tr -d ' '; }

    # Names: two lines, cut in the middle of the second; whole on the chosen one; a tip on one that is cut.
    away; shot MEM-1 names >/dev/null
    to 2 70; sleep 1; shot MEM-1 tip >/dev/null
    to 2 30; click; away; shot MEM-1 whole >/dev/null

    # A click on the name of the one chosen, and a pause: a field there. (The
    # bare desktop first: the whole name lies over the icon below it.)
    away; click
    to 3 30; click
    check "$(yes_if "! asked 'New name'")" "a click on an icon only chooses it"
    to 3 70; click 1.2
    check "$(yes_if "asked 'New name'")" "a click on the chosen icon's name makes it a field"
    shot MEM-1 rename >/dev/null
    vctl type renamed >/dev/null; vctl key Return >/dev/null; sleep 0.8
    check "$(yes_if "[ -e '$desk/renamed' ] && [ ! -e '$desk/notes.txt' ]")" "typed and Enter: renamed ($(ls "$desk" | tr '\n' ' '))"
    shot MEM-1 renamed >/dev/null
    # Escape leaves the name; a press elsewhere keeps what was typed.
    vctl key F2 >/dev/null; sleep 0.5; vctl type dropped >/dev/null; vctl key Escape >/dev/null; sleep 0.5
    check "$(yes_if "[ -e '$desk/renamed' ] && [ ! -e '$desk/dropped' ]")" "Escape leaves the name as it was"
    vctl key F2 >/dev/null; sleep 0.5; vctl type kept >/dev/null; to 0 30; click
    check "$(yes_if "[ -e '$desk/kept' ]")" "a press elsewhere keeps the name typed"
    # Home is chosen now, and cannot be renamed.
    to 0 70; click 1.2
    check "$(yes_if "! asked 'New name'")" "Home's name is not a field"

    # New Folder, the desktop menu's first line: there at once, where the menu
    # was opened, its name ready to type.
    menu() { # menu <lines down>
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
        n=0; while [ $n -lt "$1" ]; do vctl key Down >/dev/null; n=$((n + 1)); done
        vctl key Return >/dev/null; sleep 0.9
    }
    vctl pointer $((ox + 500)) $((oy + 350)) >/dev/null; sleep 0.2
    menu 1
    check "$(yes_if "[ -d '$desk/New folder' ] && asked 'New name'")" "a new folder is there, its name ready to type"
    shot MEM-1 new-folder >/dev/null
    vctl type photos >/dev/null; vctl key Return >/dev/null; sleep 0.8
    check "$(yes_if "[ -d '$desk/photos' ] && [ ! -d '$desk/New folder' ]")" "it takes the name typed"

    # A launcher not allowed yet: asked in a window; twice, the same window.
    to 4 30; click 0.1; click 1.5
    check "$(yes_if "[ $(dialogs) = 1 ] && asked 'Allow “Invoice” to start “touch”'")" "a launcher asks in a window of its own"
    shot MEM-1 launcher >/dev/null
    to 4 30; click 0.1; click 1.5
    check "$(yes_if "[ $(dialogs) = 1 ]")" "opened again, the same window ($(dialogs))"
    vctl key Escape >/dev/null; sleep 0.8
    check "$(yes_if "[ $(dialogs) = 0 ] && [ ! -e '$OUT/started' ]")" "Escape: not started"

    # A window over the desktop's middle: Empty Trash asks in front of it.
    vctl spawn "$TARGET/vergence-files $desk" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    # Its own names cut short have the same tip. (The tree's places count from
    # the bar's top, 36 above the window's.)
    set -- $(app_geo vergence-files) $(app_tree vergence-files | grep -F 'button "Minutes' | head -1 | sed -E 's/.* at (-?[0-9]+)[0-9.]*,(-?[0-9]+)[0-9.]* .*/\1 \2/')
    vctl pointer $(($1 + $5 + 120)) $(($2 + $6 - 20)) >/dev/null; sleep 1.2
    shot MEM-1 fileview-tip >/dev/null
    # As icons: one line, cut in its middle too.
    vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    vctl key ctrl+2 >/dev/null; sleep 1; shot MEM-1 fileview-icons >/dev/null
    to 1 30; menu 2
    wait_for 5 asked 'Empty the Trash?'
    sleep 1
    vctl windows > "$OUT/windows.txt"; vctl tree > "$OUT/tree.txt"
    vctl used > "$OUT/used.txt"
    shot MEM-1 empty-trash >/dev/null
    check "$(yes_if "[ $(dialogs) = 1 ] && asked '3 items will be deleted for good'")" "Empty Trash asks in a window of its own, with the count"
    vctl key Return >/dev/null; sleep 1
    check "$(yes_if "[ $(dialogs) = 0 ] && [ $(in_trash) = 3 ]")" "Return is Cancel: nothing deleted ($(in_trash) left)"
    press_button() { # press_button <name>: in the window in front
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }
    to 1 30; menu 2; wait_for 5 asked 'Empty the Trash?'
    press_button "Empty Trash"; sleep 1.5
    check "$(yes_if "[ $(in_trash) = 0 ] && [ $(ls "$trash/info" | wc -l) = 0 ]")" "the Empty Trash button empties it ($(in_trash) left)"

    # The Trash window: the same question over it, and Delete Forever's.
    fill
    vctl spawn "$TARGET/vergence-files --trash" >/dev/null
    wait_for 10 win_up vergence-trash; sleep 1.5
    vctl focus "$(app_index vergence-trash)" >/dev/null; sleep 0.4
    press_button "Empty Trash"; sleep 1
    check "$(yes_if "asked '3 items will be deleted for good'")" "the Trash window asks the same"
    shot MEM-1 trash-window >/dev/null
    vctl key Return >/dev/null; sleep 1
    check "$(yes_if "! asked 'Empty the Trash?' && [ $(in_trash) = 3 ]")" "Return there deletes nothing either ($(in_trash) left)"
    press_button "one.txt"; sleep 0.4; press_button "Delete Forever"; sleep 1
    check "$(yes_if "asked 'Delete “'")" "Delete Forever asks by name"
    shot MEM-1 delete-forever >/dev/null
    press_button "Delete Forever"; sleep 1.5
    check "$(yes_if "[ $(in_trash) = 2 ] && [ $(ls "$trash/info" | wc -l) = 2 ]")" "agreed to: one deleted, its info too ($(in_trash) left)"
    printf '%s\n' "$kept" > "$cfg"
    rm -rf "$desk" "$trash"
}
