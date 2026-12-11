# Uniformity milestone 1, step 2: the toolkit's shared parts in one window
# (vergence-widgets' vparts example), in light and dark: chips, key caps,
# monospace labels, the Selected row, the divider both ways, and the ask
# dialog. Checks the parts are there by name and that the dialog asks and
# goes; the pictures are for the before and after.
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
    done
    printf '%s\n' "$kept" > "$cfg"
}
