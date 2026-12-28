# A colorimeter plugged in: a card offers to calibrate where no screen has
# been, and opens the screen's page in Settings; with one calibrated it offers
# to check, and says what was found, under Do Not Disturb too. A screen just
# turned on is said to be warming up. Nothing is measured before a press; none
# is offered while a meter is being unlocked, and the card goes with the meter.
# The meter is a folder that looks like one plugged in, and the measuring is
# played by a script that says what vergence-calibrate says.
# Pictures: calibrate.png, check.png, held.png, moved.png.
scenario() {
    color=$HEADLESS_HOME/.config/vergence/color
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    rm -rf "$color" "$OUT/bin" "$OUT/hid"
    mkdir -p "$OUT/bin" "$OUT/hid"
    # The server finds its programs in its own folder: the script among them.
    for p in "$TARGET"/vergence-*; do
        [ -x "$p" ] && [ -f "$p" ] && ln -s "$p" "$OUT/bin/"
    done
    rm -f "$OUT/bin/vergence-calibrate"
    cat >"$OUT/bin/vergence-calibrate" <<EOF
#!/bin/sh
echo "\$@" >>"$OUT/asked.txt"
echo "words for people"
echo "@finding"
cat "$OUT/answer.txt"
EOF
    chmod +x "$OUT/bin/vergence-calibrate"
    : >"$OUT/asked.txt"
    built=$TARGET
    TARGET=$OUT/bin VERGENCE_HIDRAW=$OUT/hid
    export VERGENCE_HIDRAW
    headless "1280x1000 339x265@60"
    up=$?
    TARGET=$built
    unset VERGENCE_HIDRAW
    [ $up = 0 ] || { check 0 "headless session"; return; }
    plug() {
        mkdir -p "$OUT/hid/hidraw7/device"
        echo "HID_ID=0003:00000765:00005020" >"$OUT/hid/hidraw7/device/uevent"
    }
    pull() { rm -rf "$OUT/hid/hidraw7"; }
    noted() { vctl notes | grep -q "$1"; }
    quiet() { ! noted 'olorimeter'; }
    # The first button of the only card: at its left, above its lower edge.
    press_card() {
        # shellcheck disable=SC2046 # x, y, width, height
        set -- $(vctl notes | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
        vctl pointer $(($1 + 38)) $(($2 + $4 - 28)) >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null
    }
    sleep 3
    check "$(yes_if quiet)" "with no meter, no card"

    plug
    wait_for 8 noted 'Colorimeter plugged in'
    check "$(yes_if "noted 'Colorimeter plugged in'")" "plugged in, a card says so"
    check "$(yes_if "noted 'calibrate.*Calibrate'")" "no screen calibrated: it offers to"
    check "$(yes_if "noted 'on for less than a minute in this session'")" "and says the screen is still warming up"
    shot MEM-1 calibrate >/dev/null
    pull
    wait_for 8 quiet
    check "$(yes_if quiet)" "pulled out, the card goes"
    plug
    wait_for 8 noted 'Colorimeter plugged in'
    press_card
    wait_for 10 says vergence-settings 'Not calibrated|colorimeter is plugged in'
    check "$(yes_if "says vergence-settings 'colorimeter is plugged in'")" "Calibrate opens the screen's page"
    # The page asks the server for it, so it comes a moment later.
    wait_for 5 says vergence-settings 'let it warm up for another'
    check "$(yes_if "says vergence-settings 'let it warm up for another'")" "which says it is warming up too"
    check "$(yes_if "[ ! -s '$OUT/asked.txt' ]")" "nothing is measured by that"
    pull

    # Calibrated: the profile kept by its identity, as Settings tells it.
    w=$(app_index vergence-settings)
    n=$(vctl find "* > button:Open Advanced" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$w" "$n" press >/dev/null
    wait_for 5 says vergence-settings 'from its EDID'
    id=$(app_tree vergence-settings | grep -oE '[0-9a-f]{16} \(from its EDID' | head -1 | cut -d' ' -f1)
    check "$(yes_if "[ -n '$id' ]")" "its identity ($id)"
    mkdir -p "$color"
    echo profile >"$color/$id.icc"
    printf 'when 1798000000\nlight white LED\nwhite 119.3\nblack 0.11\nbrightness 35\nafter 0.27 1.31\ndrift 1798480000 124.7 119.3 0.3 0.7 same\n' >"$color/$id.facts"
    wait_for 6 says vergence-settings 'Quick check, December'
    check "$(yes_if "says vergence-settings '125 nits, 5% brighter than it was'")" "an open page shows what a check left, by itself"
    pid=$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac

    printf '\n[notifications]\ndo-not-disturb = true\n' >>"$cfg"
    printf '@on MEM-1\n@drift held Its colors have held: off by 0.3 on average and 0.7 at worst from when it was calibrated. White is 125 nits, 5%% brighter than it was.\n@done\n' >"$OUT/answer.txt"
    sleep 3
    plug
    wait_for 8 noted 'Colorimeter plugged in'
    check "$(yes_if "noted 'check.*Check'")" "one calibrated: it offers to check"
    check "$(yes_if "[ ! -s '$OUT/asked.txt' ]")" "not before it is pressed"
    shot MEM-1 check >/dev/null
    press_card
    wait_for 8 noted 'is as it was calibrated'
    check "$(yes_if "grep -qx -- 'drift --told' '$OUT/asked.txt'")" "Check checks ($(cat "$OUT/asked.txt"))"
    check "$(yes_if "noted 'is as it was calibrated.*5% brighter'")" "and its answer is a card, Do Not Disturb or not"
    check "$(yes_if "! noted 'Calibrate'")" "with nothing to press where it held"
    shot MEM-1 held >/dev/null
    pull; sleep 3

    printf '@on MEM-1\n@drift moved Its colors have moved: off by 1.6 on average and 3.1 at worst from when it was calibrated. White is 96 nits, 20%% dimmer than it was.\n@done\n' >"$OUT/answer.txt"
    plug
    wait_for 8 noted 'Colorimeter plugged in'
    press_card
    wait_for 8 noted 'has changed since'
    check "$(yes_if "noted 'has changed since it was calibrated.*Calibrate'")" "moved: it offers to calibrate"
    shot MEM-1 moved >/dev/null
    pull; sleep 3

    printf '@failed Escape was pressed\n' >"$OUT/answer.txt"
    : >"$OUT/asked.txt"
    plug
    wait_for 8 noted 'Colorimeter plugged in'
    press_card
    wait_for 5 grep -q drift "$OUT/asked.txt"
    sleep 1
    check "$(yes_if "grep -q drift '$OUT/asked.txt' && ! noted 'not checked'")" "stopped with Escape, it says nothing"
    pull; sleep 3

    # The program that unlocks a meter takes it off the system for a moment.
    "$TARGET/vergence-calibrate" show MEM-1 80c041 >"$OUT/said.txt" 2>&1 &
    pid=$!
    wait_for 5 grep -q shown "$OUT/said.txt"
    plug; sleep 4
    check "$(yes_if "grep -q shown '$OUT/said.txt' && quiet")" "none while a program is measuring"
    kill $pid; wait $pid 2>/dev/null
    pull
    rm -rf "$color"
    sed -i '/^\[notifications\]/,/^do-not-disturb/d' "$cfg"
}
