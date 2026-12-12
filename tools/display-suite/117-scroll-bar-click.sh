# A press on a scroll bar's track, as Settings › Mouse chooses (Click in a
# scroll bar to: Jump to the spot clicked / Move one page), told by where the
# meaning tree says the view is ("scroll:N%", what a screen reader hears):
# Edit's text area and Terminal's scrollback, each with each choice, the
# choice changed while they are open.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/terminal-windows"
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    choose() {
        printf '%s\n\n[terminal]\nblink = false\n\n[mouse]\nscroll-bar-click = "%s"\n' "$kept" "$1" > "$cfg"
        # The server looks at the files each second, then tells every program.
        sleep 3
    }
    geo() { vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    # where <window> <role>: how far in its view is, in percent ("" if not said).
    where() { vctl tree "$1" | grep -E "#[0-9]+ $2 " | grep -oE 'scroll:[0-9]+%' | head -1 | tr -dc 0-9; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.3; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6; }
    choose jump

    # Edit: 400 lines, the view at the top.
    seq 1 400 > "$OUT/long.txt"
    vctl spawn "$TARGET/vergence-edit $OUT/long.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    e=$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)
    set -- $(geo vergence-edit)
    ex=$1 ey=$2 ew=$3 eh=$4
    a=$(where "$e" 'text area')
    check "$(yes_if "[ '$a' = 0 ]")" "Edit's text area says where its view is (scroll:${a}%)"
    # Near the track's bottom: Jump goes almost to the end.
    click $((ex + ew - 4)) $((ey + eh - 60))
    b=$(where "$e" 'text area')
    check "$(yes_if "[ -n '$b' ] && [ '$b' -ge 80 ]")" "Jump: a press low on Edit's track goes there (scroll:${b}%)"
    click $((ex + ew - 4)) $((ey + 70))
    c=$(where "$e" 'text area')
    choose page
    click $((ex + ew - 4)) $((ey + eh - 60))
    d=$(where "$e" 'text area')
    echo "  .. Edit: top $c%, a page on $d%" >&2
    check "$(yes_if "[ -n '$d' ] && [ '$d' -gt '$c' ] && [ '$d' -le $((c + 25)) ]")" "Move one page: the same press moves Edit's view one page ($c% to $d%)"

    # Terminal: three hundred lines, the view on the live screen (the end).
    choose jump
    vctl spawn "$TARGET/vergence-term" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    vctl focus "$t" >/dev/null; sleep 0.3
    vctl type "seq 1 300" >/dev/null; vctl key Return >/dev/null; sleep 1
    t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    set -- $(geo vergence-term)
    tx=$1 ty=$2 tw=$3 th=$4
    a=$(where "$t" 'terminal')
    check "$(yes_if "[ '$a' = 100 ]")" "Terminal's pane says where its view is (scroll:${a}%)"
    click $((tx + tw - 4)) $((ty + th / 3))
    b=$(where "$t" 'terminal')
    check "$(yes_if "[ -n '$b' ] && near '$b' 33 15")" "Jump: a press a third down Terminal's track goes there (scroll:${b}%)"
    click $((tx + tw - 4)) $((ty + th - 20))
    c=$(where "$t" 'terminal')
    choose page
    click $((tx + tw - 4)) $((ty + th / 3))
    d=$(where "$t" 'terminal')
    echo "  .. Terminal: end $c%, a page back $d%" >&2
    check "$(yes_if "[ -n '$d' ] && [ '$d' -lt '$c' ] && [ '$d' -ge $((c - 40)) ]")" "Move one page: the same press moves Terminal's view one page back ($c% to $d%)"
    shot MEM-1 end >/dev/null
    printf '%s\n' "$kept" > "$cfg"
}
