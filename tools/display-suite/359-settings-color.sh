# Settings, a screen's page, Color: not calibrated; a colorimeter plugged in;
# calibrating, how far it is, and stopped; done, how true it is, the report;
# the switch, remembered; removed again. The meter is a folder that looks like
# one plugged in, and the measuring is played by a script that says what
# vergence-calibrate says; what removes is the program itself.
scenario() {
    headless "1280x1400 339x371@60" || { check 0 "headless session"; return; }
    color=$HEADLESS_HOME/.config/vergence/color
    own=$HEADLESS_HOME/.config/vergence/displays.toml
    rm -rf "$color" "$own" "$OUT/bin" "$OUT/hid"
    mkdir -p "$OUT/bin" "$OUT/hid"
    cat >"$OUT/bin/vergence-calibrate" <<EOF
#!/bin/sh
echo "\$@" >>"$OUT/asked.txt"
case "\$*" in *remove*) exec "$TARGET/vergence-calibrate" "\$@" ;; esac
echo "words for people"
echo "@finding"
echo "@measuring 60 119"
if [ ! -e "$OUT/finish" ]; then
    cat >/dev/null
    echo "@failed stopped"
    exit 1
fi
mkdir -p "$color"
echo profile >"$color/\$(cat "$OUT/id").icc"
printf 'when 1798000000\nlight white LED\nwhite 119.3\nblack 0.11\napart 0.0003\nbefore 1.19 2.92\nbrightness 35\nafter 0.27 1.31\n' >"$color/\$(cat "$OUT/id").facts"
echo "@brightness 45"
echo "@done"
EOF
    chmod +x "$OUT/bin/vergence-calibrate"
    : >"$OUT/asked.txt"
    rm -f "$OUT/finish"
    vctl spawn "env VERGENCE_HIDRAW=$OUT/hid PATH=$OUT/bin:$PATH $TARGET/vergence-settings --page screens" >/dev/null
    wait_for 10 says vergence-settings 'Not calibrated'
    check "$(yes_if "says vergence-settings 'Not calibrated'")" "a screen that was never calibrated says so"
    check "$(yes_if "! says vergence-settings 'button.*Calibrate'")" "with no colorimeter there is nothing to press"
    # The identity it is kept by, as Settings itself tells it.
    press() { # press <kind:name>
        w=$(app_index vergence-settings)
        n=$(vctl find "* > $1" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null
    }
    # The page may be drawn anew between finding the button and pressing it, as
    # what the server says of the screen comes in: pressed again if it stayed shut.
    for _ in 1 2 3 4; do
        press "button:Open Advanced"
        wait_for 3 says vergence-settings 'from its EDID' && break
    done
    app_tree vergence-settings | grep -oE '[0-9a-f]{16} \(from its EDID' | head -1 | cut -d' ' -f1 >"$OUT/id"
    check "$(yes_if "[ -s '$OUT/id' ]")" "its identity ($(cat "$OUT/id"))"
    press "button:Close Advanced"

    mkdir -p "$OUT/hid/hidraw7/device"
    echo "HID_ID=0003:00000765:00005020" >"$OUT/hid/hidraw7/device/uevent"
    wait_for 8 says vergence-settings 'colorimeter is plugged in'
    check "$(yes_if "says vergence-settings 'colorimeter is plugged in'")" "one plugged in is noticed"
    shot MEM-1 meter >/dev/null

    press "button:Calibrate"
    wait_for 5 says vergence-settings '60 of 119'
    check "$(yes_if "says vergence-settings 'Measuring colors: 60 of 119'")" "how far it is"
    check "$(yes_if "grep -qx -- '--told screen=MEM-1' '$OUT/asked.txt'")" "asked for this screen ($(cat "$OUT/asked.txt"))"
    shot MEM-1 running >/dev/null
    press "button:Stop"
    wait_for 5 says vergence-settings 'Stopped'
    check "$(yes_if "says vergence-settings 'Stopped'")" "Stop ends it"

    : >"$OUT/finish"
    press "button:Calibrate"
    wait_for 5 says vergence-settings 'Very close'
    check "$(yes_if "says vergence-settings 'off by 0.3 on average and 1.3 at worst'")" "how true its colors are"
    check "$(yes_if "says vergence-settings 'Calibrated December [0-9]+, 2026'")" "and since when"
    press "button:Open Calibration report"
    wait_for 5 says vergence-settings 'Contrast'
    check "$(yes_if "says vergence-settings '1085 to 1'")" "the report"
    shot MEM-1 calibrated >/dev/null

    # The level it was calibrated at, and back to it (there is no monitor here
    # to turn: the page shows what was asked).
    check "$(yes_if "says vergence-settings '45%, calibrated at 35%'")" "off the brightness it was calibrated at, both are said"
    press "button:Brightness as calibrated"
    wait_for 5 says vergence-settings '35%, as calibrated'
    check "$(yes_if "says vergence-settings '35%, as calibrated'")" "one press goes back to it"

    n=$(vctl find "* > choice:Kind of light" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$(app_index vergence-settings)" "$n" choose "Quantum dots" >/dev/null
    wait_for 5 grep -q 'light = "dots"' "$own"
    check "$(yes_if "grep -q 'light = \"dots\"' '$own'")" "the kind of light is kept"
    press "switch:Correct colors"
    wait_for 5 grep -q 'correct-colors = false' "$own"
    check "$(yes_if "grep -q 'correct-colors = false' '$own'")" "switched off, it is remembered"
    press "switch:Correct colors"
    gone() { ! grep -q correct-colors "$own"; }
    wait_for 5 gone
    check "$(yes_if gone)" "and on again"

    press "button:Remove…"
    wait_for 5 says vergence-settings 'calibration\?'
    shot MEM-1 ask >/dev/null
    check "$(yes_if "[ -e '$color/$(cat "$OUT/id").icc' ]")" "nothing is removed before the answer"
    n=$(vctl find "* > button:Remove" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
    vctl act "$(vctl windows | grep 'calibration' | head -1 | cut -d' ' -f1)" "$n" press >/dev/null
    left() { [ -z "$(ls "$color")" ]; }
    wait_for 8 left
    check "$(yes_if left)" "removed: nothing of it is left ($(ls "$color"))"
    silent() { ! says vergence-settings 'Very close'; }
    wait_for 8 silent
    check "$(yes_if "silent && says vergence-settings 'colorimeter is plugged in'")" "and the page says no more of it"
    shot MEM-1 removed >/dev/null
    pid=$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    rm -rf "$color" "$own"
}
