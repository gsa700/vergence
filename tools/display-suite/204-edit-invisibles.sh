# Editor milestone 3, step 3: invisible characters. A file with spaces, a
# tab, trailing spaces and a right-to-left override (U+202E): the override is
# framed in the accent color with the setting off (colored pixels), and with
# View's Show invisible characters on (desktop.toml [editor] invisibles) the
# spaces, tab and line ends are marked too. Both pictured; the text in the
# meaning tree has no marks in it.
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    printf 'two  spaces\tand a tab   \nabc\342\200\256def\n' > "$d/marks.txt"
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    # The profile is shared by every scenario: whatever was left, no setting
    # of ours in it; restored at the end.
    [ -f "$cfg" ] && sed -i '/^invisibles = /d' "$cfg"
    kept=$(cat "$cfg" 2>/dev/null)
    for setting in off on; do
        headless "1920x1080 531x299@60" || { check 0 "headless ($setting)"; return; }
        if [ "$setting" = on ]; then
            # Inside the table if there is one: a second [editor] is no TOML.
            if grep -q '^\[editor\]' "$cfg"; then
                sed -i '/^\[editor\]/a invisibles = true' "$cfg"
            else
                printf '\n[editor]\ninvisibles = true\n' >> "$cfg"
            fi
        fi
        vctl spawn "$TARGET/vergence-edit $d/marks.txt" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2.5
        pic=$(picture "marks.txt" "invisibles-$setting")
        n=$("$HARNESS" colors "$pic" | awk '{print $2}')
        echo "  .. invisibles $setting: ${n:-0} colored pixels"
        check "$(yes_if "[ \"${n:-0}\" -gt 0 ]")" "$setting: the override is framed"
        check "$(yes_if "vctl tree | grep -q 'two  spaces'")" "$setting: the text itself has no marks"
        pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        kill "$pid" 2>/dev/null; sleep 0.5
    done
    printf '%s\n' "$kept" > "$cfg"
    check "$(yes_if "! cmp -s \"$OUT/invisibles-off.png\" \"$OUT/invisibles-on.png\"")" "on: the marks are drawn (the pictures differ)"
}
