# FileView with its opacity below 100: the frame around the files is glass
# (what is behind it shows, blurred, less of it the higher Frost), the files
# keep a solid page, and the title bar stays as it is over a solid window:
# neither the opacity nor the frost reaches it, and the light page's color
# does not wash the dark bar out. The settings are taken by the open window.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    d=$OUT/folder; rm -rf "$d"; mkdir -p "$d"; echo notes > "$d/notes.txt"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    kept=$(cat "$cfg")
    # Without a [files] of its own (one run before this may have left one): a
    # second makes the file one that is not used.
    rest=$(printf '%s\n' "$kept" | awk '/^\[/ { on = $0 == "[files]" } !on')
    pattern P --size 1300 800 || { check 0 "the pattern"; return; }
    move P 100 100
    look() { # look <opacity> <frost> <name>
        printf '%s\n\n[files]\nopacity = %s\nfrost = %s\n' "$rest" "$1" "$2" > "$cfg"
        sleep 2
        shot MEM-1 "$3" > /dev/null
    }
    printf '%s\n\n[files]\nopacity = 1\n' "$rest" > "$cfg"
    vctl spawn "$TARGET/vergence-files $d" > /dev/null
    wait_for 12 win_up vergence-files || { check 0 "FileView opened"; return; }
    vctl move "$(app_index vergence-files)" 200 220 > /dev/null; sleep 1
    vctl focus "$(app_index vergence-files)" > /dev/null; sleep 1
    look 1 0 solid
    look 0.3 0 clear
    look 0.3 1 milky
    vctl windows > "$OUT/windows.txt"
    set -- $(grep '"vergence-files"' "$OUT/windows.txt" | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.* bar-h=([0-9]+).*/\1 \2 \3 \4 \5/')
    # The bar between the tabs and the app's button; the foot between its
    # words; the page below the one file.
    bar="$(($1 + $3 * 6 / 10)) $(($2 - $5 + 6)) 150 $(($5 - 14))"
    foot="$(($1 + $3 / 2 - 100)) $(($2 + $4 - 16)) 200 10"
    page="$(($1 + $3 / 2)) $(($2 + $4 - 140)) 200 80"
    light() { "$HARNESS" colors "$OUT/$1.png" $2 | awk '{print $6}'; }
    b1=$(light solid "$bar"); b2=$(light clear "$bar"); b3=$(light milky "$bar")
    f1=$(light solid "$foot"); f2=$(light clear "$foot"); f3=$(light milky "$foot")
    p1=$(light solid "$page"); p2=$(light clear "$page"); p3=$(light milky "$page")
    echo "  .. solid, clear, milky: bar $b1 $b2 $b3; foot $f1 $f2 $f3; page $p1 $p2 $p3"
    check "$(yes_if "near '$b2' '$b1' 1.5 && near '$b3' '$b1' 1.5")" "the title bar is the same over glass as over a solid window"
    check "$(yes_if "near '$p2' '$p1' 1 && near '$p3' '$p1' 1")" "the files' page stays solid"
    check "$(yes_if "! near '$f2' '$f1' 8")" "the foot is glass: what is behind shows"
    check "$(yes_if "near '$f3' '$f1' 3")" "all frost: nothing behind shows"
    printf '%s\n' "$kept" > "$cfg"
}
