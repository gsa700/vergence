# Title bar milestone 1, step 2: a bar the program describes as one row
# (Bar::Row), the toolkit's parts example (vparts --bar-row): back and
# forward before three fixed tabs (no +, no close) or its title, a text
# button and an icon after. Each of its buttons and tabs, pressed where the
# server drew it (vctl bar), is heard by the program ("Pressed: …" in its
# window); the room to grab after the tabs moves the window; all with the
# window's controls on the left and on the right. Pictures of the screen,
# the bar in them: tabs-left.png, tabs-right.png, title-left.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    st=$home/.config/vergence/settings.toml
    kept=$(cat "$st" 2>/dev/null)
    # side <layout>: the window's controls as GTK's decoration layout says,
    # in settings.toml's [settings] (the rest of the file as it was).
    side() {
        {
            printf '%s\n' "$kept" | grep -v DecorationLayout | awk -v l="$1" '
                { print } $0 == "[settings]" { print "\"Gtk/DecorationLayout\" = \"" l "\""; done = 1 }
                END { if (!done) print "\n[settings]\n\"Gtk/DecorationLayout\" = \"" l "\"" }'
        } > "$st"
        sleep 2.5
    }
    open() {
        vctl spawn "$TARGET/examples/vparts --bar-row $1" >/dev/null
        i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 1.5
        p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    }
    # part <name>: its middle on the screen, from vctl bar.
    part() { vctl bar "$p" | awk -v n="$1" '{ k = $1 " " $2 } k == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }'; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.5; }
    place() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }

    for s in left right; do
        if [ $s = left ]; then side "close,minimize,maximize:"; else side ":minimize,maximize,close"; fi
        open tabs
        shot MEM-1 "tabs-$s" >/dev/null
        vctl bar "$p" > "$OUT/bar-tabs-$s.txt"
        heard=""
        for k in 0 1 2 3; do
            set -- $(part "tool $k") 0 0
            click "$1" "$2"
            heard="$heard $(pressed | tr ' ' '-')"
        done
        check "$(yes_if "[ '$heard' = ' button-11 button-12 button-13 button-14' ]")" "controls $s: each of the row's buttons is heard by the program ($heard)"
        set -- $(part "tab 2") 0 0
        click "$1" "$2"
        check "$(yes_if "[ '$(pressed)' = 'tab 3' ]")" "controls $s: a tab chosen is heard ($(pressed))"
        check "$(yes_if "! grep -qE '^(plus|close) ' '$OUT/bar-tabs-$s.txt'")" "controls $s: fixed tabs, no + and no close"
        # The room to grab: between the last tab and the trail's first button.
        tab_end=$(awk '$1 == "tab" && $2 == 2 { printf "%d\n", $3 + $5 }' "$OUT/bar-tabs-$s.txt")
        trail=$(awk '$1 == "tool" && $2 == 2 { printf "%d\n", $3 }' "$OUT/bar-tabs-$s.txt")
        gy=$(awk '$1 == "bar" { printf "%d\n", $3 + $5 / 2 }' "$OUT/bar-tabs-$s.txt")
        gx=$(( (tab_end + trail) / 2 ))
        set -- $(place)
        x=$1 y=$2
        vctl pointer "$gx" "$gy" >/dev/null; sleep 0.2
        vctl press left >/dev/null
        for d in 30 60 90 120; do vctl pointer $((gx + d)) $((gy + d)) >/dev/null; sleep 0.1; done
        vctl release left >/dev/null
        sleep 0.6
        set -- $(place)
        check "$(yes_if "[ $((trail - tab_end)) -ge 32 ] && [ '$1' -eq $((x + 120)) ] && [ '$2' -eq $((y + 120)) ]")" "controls $s: the room after the tabs ($((trail - tab_end)) points) moves the window ($x,$y to $1,$2)"
        case "$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')" in *[!0-9]* | '') ;; *) kill "$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')" ;; esac
        sleep 1
    done

    # The title in the middle: between the lead and the trail.
    side "close,minimize,maximize:"
    open title
    shot MEM-1 title-left >/dev/null
    vctl bar "$p" > "$OUT/bar-title.txt"
    ok=$(awk '$1 == "tool" && $2 == 1 { lead = $3 + $5 } $1 == "tool" && $2 == 2 { trail = $3 } $1 == "title" { tx = $2; tw = $4 }
        END { print (tx >= lead && tx + tw <= trail && tw > 100) ? 1 : 0 }' "$OUT/bar-title.txt")
    check "$ok" "the title stands between the lead and the trail"
    set -- $(part "tool 2") 0 0
    click "$1" "$2"
    check "$(yes_if "[ '$(pressed)' = 'button 13' ]")" "with the title, the trail's text button is heard ($(pressed))"
    printf '%s\n' "$kept" > "$st"
}
