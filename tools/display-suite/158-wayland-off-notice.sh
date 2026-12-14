# With Wayland applications off (the suite's default, lib.sh), a program of
# another desktop asked for from the Dock, the launcher or an open (here
# vergence-open --with) is not started, and a card says why: "<Name> needs
# Wayland applications", with Open Settings (Settings > Windows). Asked for
# again, the one card is replaced, not stacked. A program that wants a
# terminal still starts (in our Terminal: ours). Turned on in the settings
# ([wayland] enabled = true), the card goes and the program starts.
# Picture: notice.png.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    apps=$home/.local/share/applications
    mkdir -p "$apps"
    rm -f "$OUT/other-started" "$OUT/term-started"
    # Another desktop's program (by its Exec: not one of ours), and a
    # terminal program. Each leaves a file when it runs.
    printf '[Desktop Entry]\nType=Application\nName=Other Thing\nExec=sh -c "touch %s/other-started"\n' "$OUT" > "$apps/other-thing.desktop"
    printf '[Desktop Entry]\nType=Application\nName=Term Thing\nTerminal=true\nExec=sh -c "touch %s/term-started"\n' "$OUT" > "$apps/term-thing.desktop"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 1
    card() { vctl notes | grep -c '"Other Thing needs Wayland applications"'; }

    vctl spawn "vergence-open --with other-thing /etc/hostname" >/dev/null
    i=0; while [ "$(card)" = 0 ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    vctl notes > "$OUT/notes-off.txt"
    check "$(yes_if "[ \"\$(card)\" = 1 ]")" "Wayland off: a card says Other Thing needs Wayland applications"
    check "$(yes_if "grep 'Other Thing needs' '$OUT/notes-off.txt' | grep -q 'Open Settings'")" "with Open Settings"
    sleep 1
    check "$(yes_if "[ ! -e '$OUT/other-started' ]")" "and the program was not started"
    shot MEM-1 notice >/dev/null

    vctl spawn "vergence-open --with other-thing /etc/hostname" >/dev/null
    sleep 1
    check "$(yes_if "[ \"\$(card)\" = 1 ]")" "asked again: still one card"

    vctl spawn "vergence-open --with term-thing /etc/hostname" >/dev/null
    i=0; while [ ! -e "$OUT/term-started" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "[ -e '$OUT/term-started' ]")" "a terminal program still starts (in our Terminal)"
    check "$(yes_if "! vctl notes | grep -q 'Term Thing needs'")" "and no card for it"

    sed -i '/^\[wayland\]/,/^enabled/d' "$cfg"
    printf '\n[wayland]\nenabled = true\n' >> "$cfg"
    i=0; while [ "$(card)" != 0 ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "[ \"\$(card)\" = 0 ]")" "turned on: the card goes"
    vctl spawn "vergence-open --with other-thing /etc/hostname" >/dev/null
    i=0; while [ ! -e "$OUT/other-started" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "[ -e '$OUT/other-started' ]")" "and the program starts"
    rm -f "$apps/other-thing.desktop" "$apps/term-thing.desktop"
}
