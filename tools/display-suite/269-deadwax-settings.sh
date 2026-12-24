# Deadwax's Settings window: Library, Filing, Drive, Keys, On this desktop.
# Light and dark, at 1920x1080 scale 1 and at 1.25 (1536x864 points). The
# 1.25 is chosen (`vctl scale`). The program is the normal build, so a
# machine with a drive names it from sysfs. Nothing here opens a drive,
# and no switch is moved (that would write the headless desktop.toml).
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=""
    style() {
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$1" >> "$cfg"
        sleep 2.5
    }
    shut() {
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.6
    }
    open() {
        rm -f "$home/.local/state/vergence/settings-windows.toml"
        vctl spawn "$TARGET/vergence-deadwax" >/dev/null
        i=0
        while [ -z "$(win_line Deadwax)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1.5
        vctl focus "$(win_index Deadwax)" >/dev/null
        sleep 0.3
        vctl key ctrl+, >/dev/null
        i=0
        while [ -z "$(win_line 'Deadwax Settings')" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1.2
    }
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    page() {
        p=$(win_index 'Deadwax Settings')
        n=$(node "$p" "button \"page: $1\"")
        [ -n "$n" ] || return 1
        vctl act "$p" "$n" press >/dev/null
        sleep 0.6
    }
    tree_of() {
        tree=$OUT/tree-settings-$1-$2-x$3.txt
        vctl tree "$(win_index 'Deadwax Settings')" > "$tree"
    }
    has() { grep -qF "$1" "$tree"; }
    absent() {
        has 'Also embed' && return 1
        has 'Fetch the back cover' && return 1
        has 'Look up lyrics' && return 1
        has 'Measure from the disc' && return 1
        has 'Look for a newer release' && return 1
        has 'Deadwax on GitHub' && return 1
        has 'page: Updates' && return 1
        has 'page: About' && return 1
        has 'page: Accessibility' && return 1
        has 'back.jpg' && return 1
        has 'back cover' && return 1
        return 0
    }
    words() {
        look=$1
        slug=$2
        tag=$3
        check "$(yes_if "has 'button \"page: Library\"' && has 'button \"page: Filing\"' && has 'button \"page: Drive\"' && has 'button \"page: Keys\"' && has 'button \"page: On this desktop\"'")" \
            "$look x$tag settings: five pages"
        check "$(yes_if "absent")" "$look x$tag settings: no row whose work is not built ($slug)"
        case "$slug" in
        library)
            check "$(yes_if "has 'Where the music goes' && has 'Choose folder…' && has 'Use my Music folder' && has 'Finish the new album for the library' && { has 'Looking in that folder' || has 'That folder does not exist yet' || has 'artist folders there now'; } && { ! has 'Looking in that folder' || ! has 'That folder does not exist yet'; }")" \
                "$look x$tag settings: the library page"
            ;;
        filing)
            check "$(yes_if "has 'Album folder' && has 'Artist / 1976 - Album' && has 'Track files' && has 'Artist - 01 - Title.flac' && has 'Thin Lizzy/1976 - Jailbreak' && has 'For new rips only' && has 'Write ReplayGain tags' && has '.cue sheet' && has '.m3u playlist' && has 'always written'")" \
                "$look x$tag settings: the filing page"
            ;;
        drive)
            check "$(yes_if "has 'This drive' && has 'Read offset' && has 'Once, when AccurateRip' && has 'Always twice' && has 'Open the tray' && has 'Either way, the rip log'")" \
                "$look x$tag settings: the drive page"
            check "$(yes_if "! has 'Measure'")" "$look x$tag settings: no Measure button"
            ;;
        keys)
            check "$(yes_if "has 'The main window' && has 'Ctrl+,' && has 'F1' && has 'Windows and dialogs' && has Esc && has 'Close Settings' && has 'Tab and Shift+Tab' && ! has 'Ctrl+R' && ! has 'Ctrl+E' && ! has Preferences && ! has 'release link'")" \
                "$look x$tag settings: the keys page"
            ;;
        desktop)
            check "$(yes_if "has Style && has 'Title bar' && has Opacity && has 'Window places' && has 'Forget…' && has 'for every app'")" \
                "$look x$tag settings: on this desktop"
            ;;
        esac
    }
    fits() {
        look=$1
        tag=$2
        geo=$(win_geo Deadwax)
        scr=$(screen_geo MEM-1)
        set -- $geo $scr
        if [ $# -ne 8 ]; then
            check 0 "$look x$tag settings: no geometry ($geo) ($scr)"
            return
        fi
        bar=$(win_field Deadwax bar-h)
        case "$bar" in '' | *[!0-9]*) bar=0 ;; esac
        gap=$(($6 + $8 - ($2 + $4)))
        top=$(($2 - bar))
        check "$(yes_if "inside Deadwax MEM-1 && [ $3 -ge 1100 ] && [ $3 -le 1444 ] && [ $4 -ge 640 ] && [ $4 -le 1044 ] && [ $gap -ge 36 ] && [ $top -ge 0 ]")" \
            "$look x$tag settings: main ${3}x$4 at $1,$2, bar $bar, ${gap}pt clear, title at $top"
        check "$(yes_if "inside 'Deadwax Settings' MEM-1")" "$look x$tag settings: the settings window is on the screen"
        pid=$(win_line Deadwax | sed -E 's/.* pid ([0-9]+).*/\1/')
        held=0
        case "$pid" in
        *[!0-9]* | '') held=1 ;;
        *) ls -l /proc/"$pid"/fd 2>/dev/null | grep -qE '/dev/sr|/dev/sg|/dev/cdrom' && held=1 ;;
        esac
        check "$(yes_if "[ $held -eq 0 ]")" "$look x$tag settings: the drive is not open"
    }
    # Settings is closed. F1 in the main window opens it at Keys, and F1
    # again turns an open window there instead of opening a second one.
    keys_from_closed() {
        rm -f "$home/.local/state/vergence/settings-windows.toml"
        vctl spawn "$TARGET/vergence-deadwax" >/dev/null
        i=0
        while [ -z "$(win_line Deadwax)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1.2
        vctl focus "$(win_index Deadwax)" >/dev/null
        sleep 0.3
        vctl key F1 >/dev/null
        i=0
        while [ -z "$(win_line 'Deadwax Settings')" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1.0
        n=$(vctl windows | grep -c 'Deadwax Settings' || true)
        tree_of light f1 1
        check "$(yes_if "[ '$n' -eq 1 ] && grep -F 'button \"page: Keys\"' '$tree' | grep -q selected && has 'The main window' && has 'This page.' && ! has 'Ctrl+R' && ! has 'Ctrl+E' && ! has Preferences && ! has 'release link'")" \
            "light x1 keys: F1 opens one Settings at Keys"
        if ! page Drive; then
            check 0 "light x1 keys: Drive page"
            shut
            return
        fi
        vctl focus "$(win_index Deadwax)" >/dev/null
        sleep 0.3
        vctl key F1 >/dev/null
        sleep 1.0
        n=$(vctl windows | grep -c 'Deadwax Settings' || true)
        tree_of light f1-again 1
        check "$(yes_if "[ '$n' -eq 1 ] && grep -F 'button \"page: Keys\"' '$tree' | grep -q selected && has 'This page.'")" \
            "light x1 keys: F1 turns Drive to Keys"
        shut
    }

    for scale in 1 1.25; do
        headless "1920x1080 531x299@60" || { check 0 "headless session (x$scale)"; continue; }
        [ -n "$kept" ] || kept=$(cat "$cfg" 2>/dev/null)
        if [ "$scale" = 1.25 ]; then
            vctl scale MEM-1 1.25 > "$OUT/scale-1.25.txt" 2>&1
            sleep 1.5
        fi
        got=$(screen_scale MEM-1)
        set -- $(screen_geo MEM-1)
        check "$(yes_if "near '$got' '$scale' 0.01")" "x$scale: screen scale $got"
        if [ "$scale" = 1 ]; then
            check "$(yes_if "[ '$3' -eq 1920 ] && [ '$4' -eq 1080 ]")" "x$scale: ${3}x$4 points"
        else
            check "$(yes_if "[ '$3' -ge 1530 ] && [ '$3' -le 1542 ] && [ '$4' -ge 858 ] && [ '$4' -le 870 ]")" "x$scale: ${3}x$4 points"
        fi
        tag=$(echo "$scale" | tr . -)
        for look in light dark; do
            style "$look"
            open
            if [ -z "$(win_line Deadwax)" ] || [ -z "$(win_line 'Deadwax Settings')" ]; then
                check 0 "$look x$scale settings: the window opened"
                shut
                continue
            fi
            check 1 "$look x$scale settings: the window opened"
            fits "$look" "$tag"
            for name in Library Filing Drive Keys "On this desktop"; do
                case "$name" in
                Library) slug=library ;;
                Filing) slug=filing ;;
                Drive) slug=drive ;;
                Keys) slug=keys ;;
                *) slug=desktop ;;
                esac
                if ! page "$name"; then
                    check 0 "$look x$tag settings: $name page"
                    continue
                fi
                tree_of "$look" "$slug" "$tag"
                check "$(yes_if "grep -F 'button \"page: $name\"' '$tree' | grep -q selected")" \
                    "$look x$tag settings: $name chosen"
                words "$look" "$slug" "$tag"
                shot MEM-1 "settings-$slug-$look-x$tag" >/dev/null
                picture "Deadwax Settings" "window-settings-$slug-$look-x$tag" >/dev/null
                check "$(yes_if "[ -s '$OUT/settings-$slug-$look-x$tag.png' ] && [ -s '$OUT/window-settings-$slug-$look-x$tag.png' ]")" \
                    "$look x$tag settings: $name pictured"
            done
            shut
            if [ "$scale" = 1 ] && [ "$look" = light ]; then
                keys_from_closed
            fi
        done
        vctl scale reset >/dev/null 2>&1
    done
    [ -n "$kept" ] && printf '%s\n' "$kept" > "$cfg"
    rm -f "$home/.local/state/vergence/settings-windows.toml"
}
