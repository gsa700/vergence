# Settings > Wallpaper: the grid of pictures stands in the middle of the page,
# the room left over shared by both sides, and a last line that is short keeps
# to the columns. Told by where the meaning tree says each picture's button is.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-settings" > /dev/null
    wait_for 10 win_up vergence-settings || { check 0 "Settings opened"; return; }
    sleep 1.5
    i=$(app_index vergence-settings)
    n=$(vctl tree "$i" | grep -F 'button "Wallpaper"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$i" "$n" press > /dev/null
    wait_for 10 says vergence-settings 'scroll area "Wallpaper"'
    sleep 2
    vctl tree "$(app_index vergence-settings)" > "$OUT/tree.txt"
    # The page (its scrolled place) and the pictures' buttons (each holds a picture).
    set -- $(awk '
        /scroll area "Wallpaper"/ { split($(NF - 1), p, ","); split($NF, s, "x"); px = p[1]; pw = s[1] }
        /^      #[0-9]+ picture / { if (b != "") { split(b, q, " "); split(q[1], p, ","); split(q[2], s, "x")
            x = p[1] + 0; r = x + s[1]; if (n == 0 || x < lo) lo = x; if (r > hi) hi = r; cols[x] = 1; n++ } }
        { b = $(NF - 1) " " $NF }
        END { c = 0; for (k in cols) c++; print n + 0, c, lo - px, px + pw - hi }' "$OUT/tree.txt")
    count=$1 columns=$2 left=$3 right=$4
    echo "  .. $count pictures in $columns columns, $left pt to the left, $right pt to the right" >&2
    check "$(yes_if "[ '$count' -ge 4 ] && [ '$columns' -ge 2 ]")" "the page shows its pictures in columns ($count in $columns)"
    check "$(yes_if "near '$left' '$right' 2")" "the grid is in the middle of the page ($left pt left, $right pt right)"
    # Each picture stands at one of the columns' places: a short last line set in
    # the middle by itself would stand between them and count as more columns.
    across=$(( (count + columns - 1) / columns ))
    check "$(yes_if "[ $((across * columns)) -ge '$count' ] && [ $(((across - 1) * columns)) -lt '$count' ]")" "every line keeps to the same $columns columns ($across lines)"
    idx=$(app_index vergence-settings)
    rm -f "$SHOTS/window-$idx.png"
    vctl picture "$idx" > /dev/null
    wait_for 8 test -s "$SHOTS/window-$idx.png"
    sleep 0.3
    cp "$SHOTS/window-$idx.png" "$OUT/wallpaper.png"
}
