# Terminal's split panes and the line between them, the toolkit's divider
# drawn on the terminal's own surface: Ctrl+Shift+R splits side by side;
# the line pulled to the right widens the left pane; a double-click on it
# puts the halves back even. The left pane runs a loop that writes its
# width into the title (the window's title is the active pane's), so the
# widths are read, not guessed from pixels. Pictures: split.png (even, the
# grip in the middle of the line) and split-pulled.png.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    home=$HOME/.cache/vergence-headless/home
    loop=$home/vg-cols.sh
    printf '%s\n' 'while :; do printf "\033]0;cols %s\007" "$(stty size | cut -d" " -f2)"; sleep 0.2; done' > "$loop"
    vctl spawn "$TARGET/vergence-term -e sh $loop" >/dev/null
    term_line() { vctl windows | grep '"vergence-term"' | head -1; }
    cols() { term_line | sed -n -E 's/.*"cols ([0-9]+)".*/\1/p'; }
    wait_cols() { # wait_cols <test on $c>: until the title's width passes it
        i=0
        while [ $i -lt 40 ]; do
            c=$(cols)
            [ -n "$c" ] && eval "$1" && return 0
            sleep 0.2; i=$((i + 1))
        done
        return 1
    }
    shoot() { # shoot <name>: the terminal's window (its title changes, so by its index)
        n=$(term_line | cut -d' ' -f1)
        rm -f "$SHOTS/window-$n.png"
        vctl picture "$n" >/dev/null
        i=0; while [ ! -s "$SHOTS/window-$n.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 0.3
        cp "$SHOTS/window-$n.png" "$OUT/$1.png" 2>/dev/null
    }
    wait_cols '[ "$c" -gt 0 ]'
    whole=$(cols)
    check "$(yes_if "[ -n '$whole' ]")" "the loop's width in the title (cols $whole)"
    [ -n "$whole" ] || { rm -f "$loop"; return; }
    t=$(term_line | cut -d' ' -f1)
    set -- $(term_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 wd=$3 ht=$4
    vctl focus "$t" >/dev/null; sleep 0.3
    vctl key ctrl+shift+r >/dev/null; sleep 1
    # The new pane takes the keys; a click on the left one makes it active
    # again, and its width the title's.
    vctl pointer $((x + 40)) $((y + ht / 2)) >/dev/null
    vctl press left >/dev/null; vctl release left >/dev/null
    wait_cols "[ \$c -lt $whole ]"
    half=$(cols)
    check "$(yes_if "[ '$half' -lt '$whole' ] && [ '$half' -gt $((whole / 3)) ]")" "split side by side: the left pane $half of $whole"
    sleep 0.5
    shoot split
    # The line is in the middle of the room: pulled 200 points right.
    mid=$((x + wd / 2))
    vctl pointer "$mid" $((y + ht / 2)) >/dev/null; sleep 0.2
    vctl press left >/dev/null
    for d in 50 100 150 200; do vctl pointer $((mid + d)) $((y + ht / 2)) >/dev/null; sleep 0.1; done
    vctl release left >/dev/null
    wait_cols "[ \$c -gt $half ]"
    wide=$(cols)
    check "$(yes_if "[ '$wide' -gt '$half' ]")" "the line pulled right: the left pane $wide"
    sleep 0.5
    shoot split-pulled
    # A double-click on the line: even halves again.
    vctl pointer $((mid + 200)) $((y + ht / 2)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.1
    vctl press left >/dev/null; vctl release left >/dev/null
    wait_cols "[ \$c -eq $half ]"
    check "$(yes_if "[ '$(cols)' = '$half' ]")" "a double-click on the line: even halves again ($(cols))"
    check "$(yes_if "[ -s '$OUT/split.png' ] && [ -s '$OUT/split-pulled.png' ]")" "both pictured"
    vctl key ctrl+shift+w >/dev/null 2>&1
    rm -f "$loop"
}
