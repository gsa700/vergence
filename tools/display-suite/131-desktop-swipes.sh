# Gestures milestone 2: the desktop's own swipes, played with vctl gesture.
# Three fingers up opens the Overview and down closes it (down with it
# closed does nothing); three sideways switches windows by order of use as
# Alt+Tab does: a short swipe to the last window used, the switcher shown
# while the fingers are down and stepping with their travel, the window
# chosen on lifting, nothing changed if cancelled, left the other way. Four
# down shows the desktop and four up puts the windows back. Settings'
# switch (Touchpad > Swipes for the desktop: [touchpad] desktop-swipes)
# turns them all off.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    # desktop.toml with [touchpad] desktop-swipes as asked (or none), all
    # else kept; written whole and moved into place (the server reads it as
    # it changes).
    swipes() {
        {
            printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[touchpad]") } !skip'
            [ -n "$1" ] && printf '\n[touchpad]\ndesktop-swipes = %s\n' "$1"
        } > "$cfg.new"
        mv "$cfg.new" "$cfg"
    }
    swipes ""
    # A touchpad seen before, so Settings lists its page (inputs.rs).
    state=$HEADLESS_HOME/.local/state/vergence
    mkdir -p "$state"
    printf 'seen = ["touchpad"]\n' > "$state/inputs.toml"
    chmod 600 "$state/inputs.toml"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    pattern A --size 700 500 || check 0 "window A opens"
    move A 200 150
    pattern B --size 700 500 || check 0 "window B opens"
    move B 300 220
    pattern C --size 700 500 || check 0 "window C opens"
    move C 400 290
    focused() { vctl used | head -1 | sed -E 's/^focused: Some\("(.*)"\)$/\1/'; }
    check "$(yes_if "[ '$(focused)' = C ]")" "C, opened last, has the keyboard ($(focused))"

    # Three up: the Overview; three down: closed; down again: nothing.
    r=$(vctl gesture swipe 3 0 -200); sleep 0.5
    check "$(yes_if "vctl overview | grep -q '^open, 3 windows'")" "three fingers up: the Overview, three windows ($r)"
    shot MEM-1 overview >/dev/null
    r=$(vctl gesture swipe 3 0 200); sleep 0.5
    check "$(yes_if "[ '$(vctl overview)' = closed ]")" "three down: it closes ($r)"
    r=$(vctl gesture swipe 3 0 200); sleep 0.3
    check "$(yes_if "[ '$r' = 'Swipe 3 to no one' ] && [ '$(vctl overview)' = closed ]")" "three down with it closed: nothing ($r)"
    # Short of the way taken: nothing either.
    r=$(vctl gesture swipe 3 30 0); sleep 0.3
    check "$(yes_if "[ '$r' = 'Swipe 3 to no one' ] && [ '$(focused)' = C ]")" "a swipe too short to take a way: nothing ($r)"

    # Three right, short: the last window used (B), as a quick Alt+Tab.
    r=$(vctl gesture swipe 3 60 0); sleep 0.4
    check "$(yes_if "[ '$(focused)' = B ]")" "three right, short: the last window used, B ($(focused); $r)"
    # Longer, the fingers kept down: the switcher, stepped once past the first
    # (B, C, A by use: the first step C, the second A), A chosen on lifting.
    vctl gesture swipe 3 140 0 open >/dev/null; sleep 0.5
    sw=$(vctl switching)
    echo "$sw" > "$OUT/switching.txt"
    check "$(yes_if "echo '$sw' | head -1 | grep -q '^at 2 of 3, shown true' && echo '$sw' | grep -q '^> 2: A'")" "fingers down: the switcher shown, stepped on to A ($(echo "$sw" | head -1 | cut -c1-24))"
    shot MEM-1 switcher >/dev/null
    vctl gesture end >/dev/null; sleep 0.4
    check "$(yes_if "[ '$(focused)' = A ] && [ '$(vctl switching)' = 'not switching' ]")" "lifted: A has the keyboard, the switcher gone ($(focused))"
    # Cancelled: nothing changes.
    vctl gesture swipe 3 60 0 open >/dev/null; sleep 0.3
    vctl gesture end cancel >/dev/null; sleep 0.4
    check "$(yes_if "[ '$(focused)' = A ] && [ '$(vctl switching)' = 'not switching' ]")" "cancelled: the keyboard stays with A ($(focused))"
    # Left: the other way (A, B, C by use: back from A is C).
    vctl gesture swipe 3 -60 0 >/dev/null; sleep 0.4
    check "$(yes_if "[ '$(focused)' = C ]")" "three left: back round the order, C ($(focused))"

    # Four down: the desktop; four up: the windows back.
    r=$(vctl gesture swipe 4 0 200); sleep 0.8
    check "$(yes_if "vctl shelf | grep -q '(3 minimized)'")" "four fingers down: the desktop, the three windows out of the way ($r)"
    shot MEM-1 desktop >/dev/null
    r=$(vctl gesture swipe 4 0 -200); sleep 0.8
    check "$(yes_if "! vctl shelf | grep -q 'minimized)'")" "four up: the windows back ($r)"
    r=$(vctl gesture swipe 4 300 0); sleep 0.3
    check "$(yes_if "[ '$r' = 'Swipe 4 to no one' ]")" "four sideways: nothing ($r)"

    # Settings' switch, off: three up opens nothing.
    vctl spawn "$TARGET/vergence-settings --page touchpad" >/dev/null
    sw_of() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1; }
    node() { vctl find "* > $1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    i=0; while [ -z "$(sw_of)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    i=0; while [ -z "$(node 'switch:Swipes for the desktop')" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "vctl tree | grep -q 'switch \"Swipes for the desktop\" = \"on\"'")" "Settings > Touchpad: Swipes for the desktop, on"
    shot MEM-1 settings >/dev/null
    vctl act "$(sw_of)" "$(node 'switch:Swipes for the desktop')" press >/dev/null; sleep 1.5
    check "$(yes_if "grep -qx 'desktop-swipes = false' '$cfg'")" "turned off: [touchpad] desktop-swipes = false"
    r=$(vctl gesture swipe 3 0 -200); sleep 0.5
    check "$(yes_if "[ '$r' = 'Swipe 3 to no one' ] && [ '$(vctl overview)' = closed ]")" "the switch off: three up opens nothing ($r)"
    vctl act "$(sw_of)" "$(node 'switch:Swipes for the desktop')" press >/dev/null; sleep 1.5
    r=$(vctl gesture swipe 3 0 -200); sleep 0.5
    check "$(yes_if "vctl overview | grep -q '^open'")" "back on: the Overview again ($r)"
    vctl gesture swipe 3 0 200 >/dev/null
    printf '%s\n' "$kept" > "$cfg"
}
