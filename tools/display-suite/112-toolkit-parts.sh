# Uniformity milestone 1, step 2: the toolkit's shared parts in one window
# (vergence-widgets' vparts example), in light and dark: chips, key caps,
# monospace labels, the Selected row, the divider both ways, and the ask
# dialog. Checks the parts are there by name and that the dialog asks and
# goes; then Edit's "Save changes?", the dialog's three-answer form, asked
# as a changed tab closes. The pictures are for the before and after.
scenario() {
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    node() { vctl find "* > $1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    for style in light dark; do
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
        headless "1920x1080 531x299@60" || { check 0 "headless session ($style)"; continue; }
        vctl spawn "$TARGET/examples/vparts" >/dev/null
        i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        w=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
        vctl tree > "$OUT/tree-$style.txt"
        check "$(yes_if "grep -q 'Sidebar width' '$OUT/tree-$style.txt' && grep -q 'Height of the details' '$OUT/tree-$style.txt'")" "$style: both dividers, named"
        check "$(yes_if "grep -q 'selected' '$OUT/tree-$style.txt'")" "$style: the Selected row says it is selected"
        picture "Toolkit parts" "parts-$style" >/dev/null
        vctl act "$w" "$(node 'button:Ask')" press >/dev/null; sleep 1.5
        check "$(yes_if "vctl windows | grep -q '\"Discard 3 edits\"'")" "$style: the ask dialog opened, its title the question"
        picture "Discard 3 edits" "ask-$style" >/dev/null
        shot MEM-1 "screen-$style" >/dev/null
        pid=$(vctl windows | grep '"vparts"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.5
        # Edit: a change, then Ctrl+W: the question, by its toolkit title.
        printf 'kept words\n' > "$OUT/notes-$style.txt"
        vctl spawn "$TARGET/vergence-edit $OUT/notes-$style.txt" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        w=$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)
        vctl focus "$w" >/dev/null; sleep 0.5
        vctl type "more" >/dev/null; sleep 0.5
        vctl key ctrl+w >/dev/null; sleep 1.5
        check "$(yes_if "vctl windows | grep -q '\"Save changes\"'")" "$style: Edit asks Save changes with the toolkit's dialog"
        vctl tree > "$OUT/edit-tree-$style.txt"
        check "$(yes_if "grep -q 'button \"Don.t save\"' '$OUT/edit-tree-$style.txt' && grep -q 'button \"Cancel\"' '$OUT/edit-tree-$style.txt' && grep -q 'button \"Save\"' '$OUT/edit-tree-$style.txt'")" "$style: its three answers"
        picture "Save changes" "save-$style" >/dev/null
        vctl key Escape >/dev/null; sleep 1
        check "$(yes_if "! vctl windows | grep -q '\"Save changes\"' && vctl windows | grep -q '\"vergence-edit\"'")" "$style: Escape cancels: the tab stays"
        check "$(yes_if "grep -qx 'kept words' '$OUT/notes-$style.txt'")" "$style: nothing written"
        pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.5
    done
    printf '%s\n' "$kept" > "$cfg"
}
