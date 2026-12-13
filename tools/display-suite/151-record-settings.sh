# Recording milestone 1, step 7: Settings > Screen Capture has
# a Recording group: the format (Best available, Most compatible), with
# what it becomes on this computer as the recording helper says
# (vergence-record --which, on a thread: "checking" first), and where
# recordings go. A choice is written to desktop.toml's [recording], which
# the server reads at each start.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    mkdir -p "$home/.config/vergence"
    kept=$(awk '/^\[/ { skip = ($0 == "[recording]") } !skip' "$cfg" 2>/dev/null)
    printf '%s\n' "$kept" > "$cfg.new" && mv "$cfg.new" "$cfg"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-settings --page screenshots" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-settings"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 60 ] && break; done
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    tree() { vctl tree "$w" 2>/dev/null; }
    # The helper's answer: "Here: ..." other than checking, within 20 s.
    i=0
    while [ $i -lt 100 ]; do
        tree > "$OUT/tree.txt"
        grep -q 'Here: ' "$OUT/tree.txt" && ! grep -q 'Here: checking' "$OUT/tree.txt" && break
        sleep 0.2; i=$((i + 1))
    done
    check "$(yes_if "grep -q 'Screen Capture' '$OUT/tree.txt' && grep -q 'Recording format' '$OUT/tree.txt' && grep -q 'Save recordings to' '$OUT/tree.txt'")" "the page has a Recording group: format and folder"
    here=$(grep -o 'Here: [^"]*' "$OUT/tree.txt" | head -1)
    check "$(yes_if "echo '$here' | grep -qE 'Here: (HEVC|VP9|H.264) (on the graphics chip|in software) \\(\\.(mp4|webm)\\)\\.|Here: no encoder found'")" "it says what the format becomes here ($here)"
    shot MEM-1 recording-settings >/dev/null
    n=$(vctl find "* > choice:Recording format" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" choose "Most compatible" >/dev/null
    sleep 1
    check "$(yes_if "awk '/^\\[recording\\]/ { on = 1; next } /^\\[/ { on = 0 } on' '$cfg' | grep -q 'formats = \"compatible\"'")" "Most compatible is written to [recording]"
    tree > "$OUT/tree-compatible.txt"
    here2=$(grep -o 'Here: [^"]*' "$OUT/tree-compatible.txt" | head -1)
    check "$(yes_if "echo '$here2' | grep -qE 'Here: H.264 |Here: no encoder found'")" "and the line says H.264 then ($here2)"
    pid=$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    printf '%s\n' "$kept" > "$cfg.new" && mv "$cfg.new" "$cfg"
}
