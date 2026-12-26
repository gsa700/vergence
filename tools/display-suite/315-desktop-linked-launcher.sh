# A launcher that can be run starts from the desktop without a question; one
# that is only a link by that name to a program never does (an archive could
# bring both, the program keeping its execute bit): it asks. A link to a
# launcher allowed already starts it.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    rm -rf "$desk" "$OUT/box"; mkdir -p "$desk" "$OUT/box"
    launcher() { # launcher <file> <what it makes>
        printf '[Desktop Entry]\nType=Application\nName=%s\nExec=touch %s/%s\n' "$2" "$OUT" "$2" > "$1"
        chmod 755 "$1"
        rm -f "$OUT/$2"
    }
    launcher "$OUT/box/payload" by-payload
    launcher "$OUT/box/allowed.desktop" by-link
    launcher "$desk/c.desktop" by-itself
    ln -s "$OUT/box/payload" "$desk/a.desktop"
    ln -s "$OUT/box/allowed.desktop" "$desk/b.desktop"
    # No drives' icons (this machine's own would move the rest).
    if grep -qx '\[desktop\]' "$cfg" 2>/dev/null; then sed -i 's/^\[desktop\]$/[desktop]\nvolumes = false/' "$cfg"
    else printf '\n[desktop]\nvolumes = false\n' >> "$cfg"; fi
    headless "1920x1080 531x299@60" || { check 0 "headless session"; printf '%s\n' "$kept" > "$cfg"; return; }
    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; printf '%s\n' "$kept" > "$cfg"; return; }
    sleep 1.5
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    ox=$1; oy=$2
    # Down the first column: Home 0, Trash 1, then a, b and c.
    open_icon() {
        vctl pointer $((ox + 60)) $((oy + 12 + $1 * 100 + 30)) >/dev/null; sleep 0.2
        for n in 1 2; do vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.1; done
    }
    dialogs() { vctl windows | grep '"vergence-desktop"' | grep -vc '"Desktop"'; }
    shot MEM-1 icons >/dev/null

    open_icon 4
    check "$(yes_if "wait_for 5 test -e '$OUT/by-itself'")" "a launcher that can be run starts"
    open_icon 3
    check "$(yes_if "wait_for 5 test -e '$OUT/by-link'")" "and so does a link to one"
    check "$(yes_if "[ $(dialogs) = 0 ]")" "neither with a question"
    open_icon 2; sleep 1.5
    shot MEM-1 asked >/dev/null
    check "$(yes_if "[ $(dialogs) = 1 ] && vctl tree | grep -qF 'Allow “by-payload” to start “touch”'")" "a link to a program asks"
    check "$(yes_if "[ ! -e '$OUT/by-payload' ]")" "and has not started it"
    vctl key Escape >/dev/null; sleep 0.8
    check "$(yes_if "[ $(dialogs) = 0 ] && [ ! -e '$OUT/by-payload' ]")" "Escape: not started"
    printf '%s\n' "$kept" > "$cfg"
    rm -rf "$desk" "$OUT/box"
}
