# Title bar milestone 2: the program's name in its bar with plain words
# beside it (Middle::Named), the toolkit's parts example (vparts
# --bar-named). As views: a press on each is heard by the program as a tab's
# is, with nothing of a tab about them (no close, no +), and dragging one
# moves nothing. As steps: a press is heard by nobody, and takes hold of the
# window like the rest of the bar. The note at the far end stands clear of
# both. With the window's controls on the left and on the right, light and
# dark: views-<side>.png, steps-<side>.png, views-dark.png, steps-dark.png.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    st=$home/.config/vergence/settings.toml
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$st" 2>/dev/null)
    look=$(cat "$cfg" 2>/dev/null)
    side() {
        {
            printf '%s\n' "$kept" | grep -v DecorationLayout | awk -v l="$1" '
                { print } $0 == "[settings]" { print "\"Gtk/DecorationLayout\" = \"" l "\""; done = 1 }
                END { if (!done) print "\n[settings]\n\"Gtk/DecorationLayout\" = \"" l "\"" }'
        } > "$st"
        sleep 2.5
    }
    open() {
        vctl spawn "$TARGET/examples/vparts --bar-named $1" >/dev/null
        i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 1.5
        p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
        vctl bar "$p" > "$OUT/bar-$1-$2.txt"
        shot MEM-1 "$1-$2" >/dev/null
    }
    shut() {
        pid=$(vctl windows | grep '"vparts"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 1
    }
    # part <name>: its middle on the screen, from vctl bar.
    part() { vctl bar "$p" | awk -v n="$1" '{ k = $1 " " $2 } k == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }'; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.5; }
    place() { vctl windows | grep '"vparts"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/'; }
    drag() { # drag <x> <y>: from there, 120 points right and down
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null
        for d in 30 60 90 120; do vctl pointer $(($1 + d)) $(($2 + d)) >/dev/null; sleep 0.1; done
        vctl release left >/dev/null
        sleep 0.6
    }
    # clear <file> <word>: the name, the words and the note in order, none over another.
    clear() {
        awk -v w="$2" '$1 == "title" { at = $2 + $4; n++ }
            $1 == w { if ($3 < at) bad = 1; at = $3 + $5; n++ }
            $1 == "note" { if ($2 < at + 16) bad = 1; n++ }
            END { print (n == 5 && !bad) ? 1 : 0 }' "$1"
    }

    # style <light|dark>: the desktop's, in desktop.toml.
    style() {
        printf '%s\n' "$look" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$1" >> "$cfg"
        sleep 2.5
    }

    style light
    for s in left right; do
        if [ $s = left ]; then side "close,minimize,maximize:"; else side ":minimize,maximize,close"; fi
        open views "$s"
        check "$(clear "$OUT/bar-views-$s.txt" tab)" "controls $s: the name, three views and the note, none over another"
        check "$(yes_if "! grep -qE '^(plus|close|step) ' '$OUT/bar-views-$s.txt'")" "controls $s: no +, no close: not documents' tabs"
        heard=""
        for k in 2 1 0; do
            set -- $(part "tab $k") 0 0
            click "$1" "$2"
            heard="$heard $(pressed | tr ' ' '-')"
        done
        check "$(yes_if "[ '$heard' = ' tab-3 tab-2 tab-1' ]")" "controls $s: each view chosen is heard ($heard)"
        was=$(place)
        set -- $(part "tab 1") 0 0
        drag "$1" "$2"
        check "$(yes_if "[ '$(pressed)' = 'tab 2' ] && [ '$(place)' = '$was' ]")" "controls $s: a view pulled is chosen, and nothing moves"
        shut

        open steps "$s"
        check "$(clear "$OUT/bar-steps-$s.txt" step)" "controls $s: the name, three steps and the note, none over another"
        set -- $(part "step 0") 0 0
        click "$1" "$2"
        check "$(yes_if "[ '$(pressed)' = 'nothing' ] && ! grep -q '^tab ' '$OUT/bar-steps-$s.txt'")" "controls $s: a step pressed is heard by nobody ($(pressed))"
        set -- $(place)
        x=$1 y=$2
        set -- $(part "step 2") 0 0
        drag "$1" "$2"
        set -- $(place)
        check "$(yes_if "[ '$1' -eq $((x + 120)) ] && [ '$2' -eq $((y + 120)) ]")" "controls $s: pulled by a step, the window moves ($x,$y to $1,$2)"
        shut
    done

    style dark
    side "close,minimize,maximize:"
    open views dark
    shut
    open steps dark
    shut
    check "$(yes_if "[ -s '$OUT/views-dark.png' ] && [ -s '$OUT/steps-dark.png' ]")" "dark: both pictured"
    printf '%s\n' "$look" > "$cfg"
    printf '%s\n' "$kept" > "$st"
}
