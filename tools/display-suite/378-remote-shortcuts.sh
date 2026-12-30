# A shortcut to a computer of Vergence Remote's: put on the desktop from the
# list, by its menu and by dragging it; opened from the desktop and from FileView
# it goes straight to that computer, and to its window when that is open already.
# One to a computer that is not on the list asks first. The file names a place
# and no command. FileView opens a page's shortcut too, and not its text.
# Pictures: menu, icons, asked.
scenario() {
    home=$HEADLESS_HOME cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$home/Desktop list=$home/.config/vergence/remote-machines apps=$home/.local/share/applications
    rm -rf "$desk"; mkdir -p "$desk" "$home/.config/vergence" "$apps"
    printf 'localhost\nuser@station.invalid\n' >"$list"
    sed "s|^Exec=vergence|Exec=$TARGET/vergence|" "$ROOT/data/applications/vergence-remote-viewer.desktop" >"$apps/vergence-remote-viewer.desktop"
    if grep -qx '\[desktop\]' "$cfg" 2>/dev/null; then sed -i 's/^\[desktop\]$/[desktop]\nvolumes = false/' "$cfg"
    else printf '\n[desktop]\nvolumes = false\n' >>"$cfg"; fi
    back() { printf '%s\n' "$kept" >"$cfg"; rm -rf "$desk" "$list" "$apps/vergence-remote-viewer.desktop"; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; back; return; }
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; back; return; }
    vctl spawn "$TARGET/vergence-remote-viewer" >/dev/null
    wait_for 10 win_up vergence-remote-viewer; sleep 1.5
    # shellcheck disable=SC2046 # its place
    set -- $(app_geo vergence-desktop); ox=$1 oy=$2
    lists() { vctl windows | grep '"vergence-remote-viewer"' | grep '"Vergence Remote"' | head -1; }
    # Where a part of the list is on the screen: its middle.
    place() {
        # shellcheck disable=SC2046
        set -- $(vctl tree "$(lists | cut -d' ' -f1)" | grep -F "$1" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/') $(lists | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2/')
        echo "$(($5 + $1 + $3 / 2)) $(($6 + $2 + $4 / 2))"
    }
    sessions() { vctl windows | grep '"vergence-remote-viewer"' | grep -c '— Vergence Remote'; }
    one() { [ "$(sessions)" = 1 ]; }
    said() { vctl tree | grep -qF -- "$1"; }

    # By the menu: its second line.
    vctl pointer $(place 'Open user@station.invalid') >/dev/null; sleep 0.3
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
    shot MEM-1 menu >/dev/null
    vctl key Down >/dev/null; vctl key Down >/dev/null; vctl key Return >/dev/null; sleep 1
    printf '[Desktop Entry]\nType=Link\nName=station\nURL=vergence-remote:user@station.invalid\nIcon=vergence-remote-viewer\n' >"$OUT/wanted"
    check "$(yes_if "cmp -s '$OUT/wanted' '$desk/station.desktop'")" "Add to Desktop: a file with its name and place, and no command"
    check "$(yes_if "said '“station” is on the desktop now.'")" "and the list says so"

    # By dragging: to where it is let go.
    set -- $(place 'Open localhost') $((ox + 260)) $((oy + 560))
    vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; sleep 0.1
    vctl pointer $(($1 + 6)) $(($2 + 6)) >/dev/null; sleep 0.1; vctl pointer $(($1 + 12)) $(($2 + 12)) >/dev/null; sleep 0.3
    vctl pointer "$3" "$4" >/dev/null; sleep 0.3; vctl pointer $(($3 + 1)) "$4" >/dev/null; sleep 0.3
    vctl release left >/dev/null; sleep 1.5
    check "$(yes_if "grep -qx 'URL=vergence-remote:localhost' '$desk/localhost.desktop' && [ $(sessions) = 0 ]")" "dragged there: likewise, and not opened"
    vctl focus "$(lists | cut -d' ' -f1)" >/dev/null; sleep 0.3
    shot MEM-1 icons >/dev/null

    open_there() { vctl pointer "$1" "$2" >/dev/null; sleep 0.2; for n in 1 2; do vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.1; done; }
    open_there $((ox + 260)) $((oy + 550)); wait_for 10 one; sleep 2
    check "$(yes_if "one && vctl remote list | grep -qE 'frames [1-9]'")" "opened from the desktop: the computer, with no question"
    first=$(vctl windows | grep '— Vergence Remote' | sed -E 's/.* pid ([0-9]+).*/\1/')
    shot MEM-1 opened >/dev/null
    vctl focus "$(lists | cut -d' ' -f1)" >/dev/null; sleep 0.5
    open_there $((ox + 260)) $((oy + 550)); sleep 2.5
    # (In the order they lie, the front one last.)
    front() { vctl windows | tail -1 | grep '— Vergence Remote' | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    check "$(yes_if "one && [ '$(front)' = '$first' ]")" "opened again: the same window, in front"
    drawn() { vctl remote list | grep -qE 'frames [1-9]'; }
    for p in $(pgrep -P "$first"); do kill "$p"; done
    wait_for 8 not drawn
    open_there $((ox + 260)) $((oy + 550))
    check "$(yes_if "wait_for 10 drawn && one")" "and once its connection has ended: connected again there"

    # From the list and by name: likewise.
    vctl act "$(lists | cut -d' ' -f1)" "$(vctl tree "$(lists | cut -d' ' -f1)" | grep -F 'button "Open localhost"' | sed -E 's/.*#([0-9]+).*/\1/')" press >/dev/null; sleep 1.5
    check "$(yes_if one)" "from the list too"
    env XDG_RUNTIME_DIR="$(dirname "$VCTL_SOCKET")" "$TARGET/vergence-remote-viewer" localhost >"$OUT/by-name.txt" 2>&1
    check "$(yes_if "one && grep -q 'is open already' '$OUT/by-name.txt'")" "and by its name"
    kill "$first"; i=0; while kill -0 "$first" 2>/dev/null && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
    spstop -f "$TARGET/vergence-remote-viewer"

    # Not on the list: asked about, whatever it calls itself.
    printf '[Desktop Entry]\nType=Link\nName=localhost\nURL=vergence-remote:user@stranger.invalid\n' >"$desk/localhost.desktop"
    sleep 2.5
    open_there $((ox + 260)) $((oy + 550)); wait_for 8 said 'Connect to user@stranger.invalid?'; sleep 0.8
    shot MEM-1 asked >/dev/null
    check "$(yes_if "said 'Connect to user@stranger.invalid?' && [ $(sessions) = 0 ]")" "one that is not on the list asks, by its real name"
    vctl key Return >/dev/null; sleep 1
    check "$(yes_if "[ $(sessions) = 0 ] && ! win_up vergence-remote-viewer")" "Return: not connected"
    open_there $((ox + 260)) $((oy + 550)); wait_for 8 said 'Connect to user@stranger.invalid?'; sleep 0.5
    w=$(app_index vergence-remote-viewer)
    vctl act "$w" "$(vctl tree "$w" | grep -F 'button "Connect"' | sed -E 's/.*#([0-9]+).*/\1/')" press >/dev/null
    check "$(yes_if "wait_for 8 one && ! said 'Connect to user@stranger.invalid?'")" "Connect: its window, and the question gone"
    spstop -f "$TARGET/vergence-remote-viewer"

    # In FileView: a computer's opens, and a page's.
    printf '[Desktop Entry]\nType=Link\nName=a page\nURL=file://%s/page.html\n' "$OUT" >"$desk/page.desktop"
    echo '<!doctype html><title>The page itself</title>Here.' >"$OUT/page.html"
    vctl spawn "$TARGET/vergence-files $desk" >/dev/null; wait_for 8 win_up vergence-files; sleep 1.5
    row() { # row <file>: a double click on it (its places count from its tabs)
        w=$(app_index vergence-files)
        # shellcheck disable=SC2046
        set -- $(app_geo vergence-files) $(vctl tree "$w" | grep -F "$1" | grep -v field | tail -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
        open_there $(($1 + $5 + $7 / 2)) $(($2 + $6 + $8 / 2 - 36))
    }
    vctl tree "$(app_index vergence-files)" >"$OUT/files.txt"
    row station.desktop; wait_for 8 one; sleep 0.5
    shot MEM-1 fileview >/dev/null
    check "$(yes_if "one && ! win_up vergence-edit")" "FileView opens a computer's shortcut, and not its text"
    spstop -f "$TARGET/vergence-remote-viewer"
    if [ -n "$WEBKIT_LIB" ]; then
        sleep 1; row page.desktop
        page() { vctl windows | grep '"vergence-browser"' | grep -q 'The page itself'; }
        check "$(yes_if "wait_for 15 page && ! win_up vergence-edit")" "and a page's"
        spstop -f "$TARGET/vergence-browser"
    fi
    spstop -f "$TARGET/vergence-files"
    back
}
