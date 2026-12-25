# Files chosen by pulling a box over them: in FileView's list (from the
# ground, or from the part of a row past its name), its icon view, and on the
# desktop. A row pulled by its name is still a file being moved, and a click
# on the desktop's bare ground still moves the windows aside.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    src=$HEADLESS_HOME/boxes
    rm -rf "$desk" "$src"; mkdir -p "$desk" "$src/a-folder"
    for n in alpha beta delta gamma; do echo "$n" > "$desk/$n.txt"; done
    i=0; while [ $i -lt 60 ]; do echo x > "$src/file-$(printf %02d $i).txt"; i=$((i + 1)); done
    # Its own [files] and [desktop], in place of any an earlier scenario left.
    { printf '%s\n' "$kept" | awk '/^\[(files|desktop)\]$/ { off = 1; next } /^\[/ { off = 0 } !off'
      printf '\n[desktop]\nvolumes = false\n\n[files]\nview = "list"\n'; } > "$cfg"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1.5
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    ox=$1; oy=$2
    go() { vctl pointer "$1" "$2" >/dev/null; sleep 0.15; }
    down() { vctl press left >/dev/null; sleep 0.1; }
    up() { vctl release left >/dev/null; sleep "${1:-0.5}"; }
    # The box from one point to another, held there.
    pull() { go "$1" "$2"; down; go $((($1 + $3) / 2)) $((($2 + $4) / 2)); go "$3" "$4"; sleep 0.3; }
    win() { app_index vergence-files; }
    # Where something of the window's is on the screen: x y w h. (The tree's
    # places count from the bar's top, 36 above the window's.)
    place() {
        set -- "$1" $(app_geo vergence-files)
        vctl tree "$(win)" | grep -F "$1" | head -1 \
            | sed -E 's/.* at (-?[0-9]+)[0-9.]*,(-?[0-9]+)[0-9.]* ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/' \
            | awk -v x="$2" -v y="$3" '{ print $1 + x, $2 + y - 36, $3, $4 }'
    }
    chosen() { vctl tree "$(win)" | sed -n '/scroll area "Folder"/,$p' | grep -E 'button "file-[0-9]+\.txt"' | grep -cE 'selected|chosen'; }
    on() { vctl tree "$(win)" | grep -F "button \"$1\"" | grep -qE 'selected|chosen'; }

    # The list: from past a row's name, down three rows more.
    vctl spawn "$TARGET/vergence-files $src" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    vctl move "$(win)" $((ox + 500)) $((oy + 60)) >/dev/null; sleep 0.5
    vctl focus "$(win)" >/dev/null; sleep 0.3
    set -- $(place 'button "file-02.txt"'); x=$1; y=$2; w=$3; h=$4
    pull $((x + w * 2 / 5)) $((y + h / 2)) $((x + w * 3 / 5)) $((y + h * 7 / 2 + 3))
    check "$(yes_if "[ $(chosen) = 4 ] && on file-02.txt && on file-05.txt")" "a box from past a name chooses the rows it touches ($(chosen))"
    shot MEM-1 list >/dev/null
    up
    check "$(yes_if "[ $(chosen) = 4 ]")" "let go, they stay chosen ($(chosen))"
    # Escape: what was chosen before the box.
    pull $((x + w * 2 / 5)) $((y + h * 13 / 2)) $((x + w * 3 / 5)) $((y + h * 17 / 2))
    vctl key Escape >/dev/null; sleep 0.4
    check "$(yes_if "[ $(chosen) = 4 ] && on file-02.txt")" "Escape gives the box up ($(chosen))"
    up
    # Shift: added to them.
    vctl hold shift >/dev/null
    pull $((x + w * 2 / 5)) $((y + h * 13 / 2 + 6)) $((x + w * 3 / 5)) $((y + h * 15 / 2 + 6)); up
    vctl let-go shift >/dev/null
    check "$(yes_if "[ $(chosen) = 6 ] && on file-02.txt")" "Shift adds what the box touches ($(chosen))"
    # Held at the foot: the list scrolls and the choice grows. (From the row
    # before, which is not chosen: a chosen row is pulled by any part.)
    set -- $(place 'scroll area "Folder"'); fy=$2; fh=$4
    pull $((x + w * 2 / 5)) $((y - h / 2)) $((x + w * 3 / 5)) $((fy + fh - 3)); sleep 2.5
    shot MEM-1 scrolled >/dev/null
    check "$(yes_if "on file-59.txt && on file-01.txt && [ $(chosen) = 59 ]")" "held at the foot it scrolls to the end ($(chosen))"
    up
    # Moved by its name, onto the folder.
    vctl wheel -100 >/dev/null; sleep 0.6
    go $((x + w * 2 / 5)) $((y + h * 5 / 2)); down; up
    check "$(yes_if "[ $(chosen) = 1 ]")" "a click past a name is still a click ($(chosen))"
    set -- $(place 'button "a-folder"'); tx=$(($1 + 60)); ty=$(($2 + $4 / 2))
    set -- $(place 'button "file-01.txt"')
    pull $(($1 + 50)) $(($2 + $4 / 2)) $tx $ty; up 1.2
    check "$(yes_if "[ -e '$src/a-folder/file-01.txt' ] && [ ! -e '$src/file-01.txt' ]")" "pulled by its name, a file is still moved"

    # The icon view: from between two marks.
    vctl key ctrl+2 >/dev/null; sleep 0.8
    set -- $(place 'button "file-02.txt"'); x=$1; y=$2; h=$4
    pull $((x - 3)) $((y + 1)) $((x + 206 + 30)) $((y + h + 40))
    n=$(chosen)
    check "$(yes_if "[ $n = 6 ] && on file-02.txt")" "in the icon view, two rows of three ($n)"
    shot MEM-1 icons >/dev/null
    up
    # A click on the ground lets go of them.
    go $((x - 3)) $((y - 2)); down; up
    check "$(yes_if "[ $(chosen) = 0 ]")" "a click on the bare ground lets go of them ($(chosen))"

    # The desktop: down the first column Home 0, Trash 1, alpha 2, beta 3,
    # delta 4, gamma 5. From the right of beta up over alpha.
    was=$(app_geo vergence-files)
    pull $((ox + 420)) $((oy + 12 + 350)) $((ox + 60)) $((oy + 12 + 250))
    shot MEM-1 desktop >/dev/null
    up
    vctl key Delete >/dev/null; sleep 0.8
    check "$(yes_if "[ ! -e '$desk/alpha.txt' ] && [ ! -e '$desk/beta.txt' ] && [ -e '$desk/delta.txt' ] && [ -e '$desk/gamma.txt' ]")" "on the desktop, the box's icons are chosen ($(ls "$desk" | tr '\n' ' '))"
    vctl key ctrl+z >/dev/null; sleep 0.8
    check "$(yes_if "[ '$was' = '$(app_geo vergence-files)' ]")" "the box moved no window aside"
    # A plain click there still does.
    go $((ox + 420)) $((oy + 362)); down; up 1.5
    shot MEM-1 aside >/dev/null
    check "$(yes_if "[ '$was' != '$(app_geo vergence-files)' ]")" "a plain click there still moves the windows aside ($was; $(app_geo vergence-files))"
    down; up 1
    printf '%s\n' "$kept" > "$cfg"
    rm -rf "$desk" "$src"
}
