# Every app's About shows the app's icon, large, at the left of its name: the
# same picture the dock has, found by the app's id. In light and dark, at
# scale 1 and 2. With no icon installed the window is as it was, no hole in it.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    # The checkout's icons, in the throwaway home: a machine with no Vergence
    # installed has none.
    hicolor=$home/.local/share/icons/hicolor
    had=$([ -e "$hicolor" ] && echo 1 || echo 0)
    mkdir -p "$hicolor/scalable/apps"
    [ -e "$hicolor/index.theme" ] || printf '[Icon Theme]\nName=Hicolor\nDirectories=scalable/apps\n\n[scalable/apps]\nSize=64\nMinSize=8\nMaxSize=512\nType=Scalable\n' > "$hicolor/index.theme"
    cp "$ROOT"/data/icons/vergence-*.svg "$hicolor/scalable/apps/"
    mkdir -p "$OUT/music"
    # Each app: <program>|<name in its About>|<what it opens with>.
    apps="vergence-albumwall|AlbumWall for Vergence|
vergence-browser|Navigate|about:blank
vergence-calc|Calculator|
vergence-closeup|Close-Up|
vergence-disks|Disks|
vergence-edit|Edit|
vergence-hw|System Monitor|
vergence-marginal|Marginal for Vergence|$OUT/music
vergence-player|Media Player|
vergence-reader|Reader|
vergence-term|Terminal|"
    about_index() { vctl windows | grep "\"About $1\"" | head -1 | cut -d' ' -f1; }
    about_up() { [ -n "$(about_index "$1")" ]; }
    icon_line() { vctl tree "$(about_index "$1")" | grep "picture \"$1 icon\""; }
    pid_of() { vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    stop() { p=$(pid_of "$1"); case "$p" in *[!0-9]* | '') ;; *) kill "$p" 2>/dev/null ;; esac; wait_for 5 not win_up "$1"; }
    # The app's menu, by its button: About is the line above Quit, the last.
    open_about() { # open_about <program> <name>
        n=$(app_index "$1")
        vctl focus "$n" > /dev/null; sleep 0.4
        set -- "$1" "$2" $(vctl bar "$(app_index "$1")" | awk '/^button AppMenu / { printf "%d %d", $3 + $5 / 2, $4 + $6 / 2 }')
        [ $# = 4 ] || return 1
        vctl pointer "$3" "$4" > /dev/null; sleep 0.2
        vctl press left > /dev/null; vctl release left > /dev/null; sleep 0.5
        vctl key End > /dev/null; sleep 0.1
        vctl key Up > /dev/null; sleep 0.1
        vctl key Return > /dev/null
        wait_for 6 about_up "$2"
    }
    # The window's own picture, by its number.
    pictured() { # pictured <name> <file>
        n=$(about_index "$1")
        rm -f "$SHOTS/window-$n.png"
        vctl picture "$n" > /dev/null
        wait_for 8 test -s "$SHOTS/window-$n.png"; sleep 0.3
        cp "$SHOTS/window-$n.png" "$OUT/$2.png" 2> /dev/null
    }
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin VERGENCE_SOUND_OFF=pace"

    kept=$(cat "$cfg" 2> /dev/null)
    for look in "light 1920x1080 531x299@60:1" "dark 3840x2160 600x340@60:2"; do
        style=${look%% *}
        spec=${look#* }
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
        headless "${spec%:*}" || { check 0 "headless session ($style)"; continue; }
        while IFS='|' read -r app name with; do
            vctl spawn "$run $TARGET/$app $with" > /dev/null
            wait_for 15 win_up "$app" || { check 0 "$style: $name opened"; continue; }
            sleep 1.5
            open_about "$app" "$name"
            check "$(yes_if 'about_up "$name"')" "$style: $name's About opens"
            wait_for 5 icon_line "$name" > /dev/null
            check "$(yes_if '[ -n "$(icon_line "$name")" ]')" "$style: it shows $name's icon"
            pictured "$name" "$style-$app"
            vctl tree "$(about_index "$name")" > "$OUT/$style-$app.tree.txt" 2>&1
            # As tall as its words: Close whole, over the window's margin.
            foot=$(vctl windows | grep "\"About $name\"" | sed -E 's/.*height: ([0-9]+).*/\1/')
            close=$(sed -n '/"About /,$p' "$OUT/$style-$app.tree.txt" | sed -nE 's/.*button "Close" at [0-9]+,([0-9]+) [0-9]+x([0-9]+).*/\1 \2/p' | tail -1)
            check "$(yes_if '[ -n "$close" ] && [ $((${close% *} + ${close#* } + 16)) -le "${foot:-0}" ]')" "$style: all of $name's About shows (Close at ${close:-?}, ${foot:-?} tall)"
            stop "$app"
        done <<EOF
$apps
EOF
    done

    # No icon anywhere: no picture, and the window no wider for it.
    vctl spawn "env XDG_DATA_HOME=/nowhere XDG_DATA_DIRS=/nowhere $TARGET/vergence-calc" > /dev/null
    wait_for 10 win_up vergence-calc; sleep 1.5
    open_about vergence-calc Calculator
    sleep 1
    pictured Calculator no-icon
    check "$(yes_if 'about_up Calculator && [ -z "$(icon_line Calculator)" ]')" "with no icon installed, About opens without one"
    wide=$(vctl windows | grep '"About Calculator"' | sed -E 's/.*width: ([0-9]+).*/\1/')
    check "$(yes_if '[ "${wide:-999}" -lt 480 ]')" "and keeps no place for it (${wide:-?} points wide)"
    stop vergence-calc

    # Settings, About: Vergence's own mark.
    vctl spawn "$TARGET/vergence-settings --page about" > /dev/null
    wait_for 10 win_up vergence-settings; sleep 2
    check "$(yes_if 'win_up vergence-settings')" "Settings opens at About"
    n=$(app_index vergence-settings)
    rm -f "$SHOTS/window-$n.png"; vctl picture "$n" > /dev/null
    wait_for 8 test -s "$SHOTS/window-$n.png"; sleep 0.3
    cp "$SHOTS/window-$n.png" "$OUT/settings-about.png" 2> /dev/null
    stop vergence-settings

    printf '%s\n' "$kept" > "$cfg"
    if [ "$had" = 0 ]; then rm -rf "$hicolor"; else rm -f "$hicolor"/scalable/apps/vergence-*.svg; fi
}
