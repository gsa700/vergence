# Title bar milestone 3: a viewer's tools in its bar row (bus v67), the
# toolkit's parts example (vparts --bar-tools): ten of the toolbar's icons
# beside the title in three groups and one at the far end, Next unavailable,
# Fit and Crop toggles. Each is laid out, the groups set apart; each that can
# be pressed is heard by the program ("Pressed: …"), Next is not; a toggle
# pressed shows on. Pictures: tools.png (both toggles off), tools-on.png
# (Fit and Crop on).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/examples/vparts --bar-tools" >/dev/null
    i=0; while ! vctl windows | grep -q '"vparts"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    p=$(vctl windows | grep '"vparts"' | head -1 | cut -d' ' -f1)
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    pressed() { vctl tree "$p" | grep -oE 'label "Pressed: [^"]*' | sed 's/.*Pressed: //'; }
    vctl bar "$p" > "$OUT/bar.txt"
    # mid <k>: tool k's middle; box <k>: its x y w h.
    mid() { awk -v k="$1" '$1 == "tool" && $2 == k { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }' "$OUT/bar.txt"; }
    box() { awk -v k="$1" '$1 == "tool" && $2 == k { printf "%d %d %d %d\n", $3, $4, $5, $6 }' "$OUT/bar.txt"; }
    vctl pointer 1900 1060 >/dev/null
    sleep 0.4

    n=$(grep -c '^tool ' "$OUT/bar.txt")
    check "$(yes_if "[ $n -eq 10 ]")" "all ten tools laid out in the row ($n)"
    # The space before tool k (from the end of k-1).
    before() { awk -v k="$1" '$1 == "tool" && $2 == k - 1 { e = $3 + $5 } $1 == "tool" && $2 == k { s = $3 } END { printf "%d\n", s - e }' "$OUT/bar.txt"; }
    in=$(before 1) g1=$(before 2) g2=$(before 6)
    check "$(yes_if "[ $g1 -ge $((in + 8)) ] && [ $g2 -ge $((in + 8)) ]")" "the groups are set apart ($in within, $g1 and $g2 between)"

    shot MEM-1 tools >/dev/null
    heard=""
    for k in 0 1 2 3 5 6 7 9; do
        set -- $(mid $k) 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4
        heard="$heard $(pressed | tr ' ' '-')"
    done
    # Next (tool 1) cannot be used: the program heard Previous again in its place.
    check "$(yes_if "[ '$heard' = ' button-21 button-21 button-23 button-24 button-26 button-27 button-28 button-30' ]")" "each tool that can be used is heard, Next is not ($heard)"

    # The toggles: pressed, they show on.
    for k in 4 8; do
        set -- $(mid $k) 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4
    done
    vctl pointer 1900 1060 >/dev/null
    sleep 0.6
    shot MEM-1 tools-on >/dev/null
    set -- $(box 4); fit=$(region "$OUT/tools.png" "$OUT/tools-on.png" $(($1 + 4)) $(($2 + 4)) $(($3 - 8)) $(($4 - 8)))
    set -- $(box 8); crop=$(region "$OUT/tools.png" "$OUT/tools-on.png" $(($1 + 4)) $(($2 + 4)) $(($3 - 8)) $(($4 - 8)))
    set -- $(box 3); still=$(region "$OUT/tools.png" "$OUT/tools-on.png" $(($1 + 4)) $(($2 + 4)) $(($3 - 8)) $(($4 - 8)))
    check "$(yes_if "awk 'BEGIN { exit !($fit > 30 && $crop > 30 && $still < 2) }'")" "Fit and Crop show on ($fit, $crop), Zoom in unchanged ($still)"

    pid=$(vctl windows | grep '"vparts"' | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
}
