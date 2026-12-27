# AlbumWall and Deadwax opened for the first time, on a 1920x1080 screen: one
# size, in the center, with room above and below. (Deadwax's own scenarios
# look at its other screens; nothing here has a disc.) The dock's band is 50
# points at the bottom: the center is that of the room above it.
scenario() {
    rm -f "$HEADLESS_HOME/.config/vergence/server-windows.toml"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    for name in AlbumWall Deadwax; do
        app=$(echo $name | tr AWD awd)
        vctl spawn "$TARGET/vergence-$app" >/dev/null
        i=0; while [ -z "$(win_geo $name)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1.5
        bar=$(win_field $name bar-h)
        set -- $(win_geo $name)
        [ $# -eq 4 ] || { check 0 "$app has a window"; continue; }
        above=$(($2 - ${bar:-0})) below=$((1080 - 50 - $2 - $4))
        check "$(yes_if "[ '$3x$4' = 1444x968 ]")" "$app opens at 1444x968 ($3x$4)"
        check "$(yes_if "[ $1 -eq 238 ] && [ $((above - below)) -le 1 ] && [ $((below - above)) -le 1 ] && [ $above -gt 0 ]")" "$app is in the center ($1 beside, $above above, $below below)"
        shot MEM-1 $app >/dev/null
        pid=$(win_line $name | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.6
    done
}
