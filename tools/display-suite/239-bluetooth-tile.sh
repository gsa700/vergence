# The dock's Bluetooth tile. With a radio it is there, Off or On; on, the
# paired devices are asked of the helper and its card lists them, each with
# what a press does now: Connect brings one up (the tile names the one that
# is connected, with its battery on the card), Disconnect lets it go. The
# card's switch keeps the radio's setting. Stand-ins for the kernel's radio
# files and for the helper (bluetooth-standin.py): no real radio is touched.
scenario() {
    cfg_of() { echo "$HEADLESS_HOME/.config/vergence/desktop.toml"; }
    bt=/tmp/vg-bt-$$
    rm -rf "$bt"; mkdir -p "$bt/rfkill/rfkill0"
    printf 'bluetooth\n' > "$bt/rfkill/rfkill0/type"
    printf '1\n' > "$bt/rfkill/rfkill0/soft"
    printf '0\n' > "$bt/rfkill/rfkill0/hard"
    python3 -I "$ROOT/tools/display-suite/bluetooth-standin.py" "$bt/helper" > "$OUT/standin.log" 2>&1 &
    standin=$!
    done_() { kill $standin 2>/dev/null; rm -rf "$bt"; [ -n "$cfg" ] && printf '%s\n' "$kept" > "$cfg"; }
    VERGENCE_BLUETOOTH_RFKILL=$bt/rfkill VERGENCE_BLUETOOTH_SOCKET=$bt/helper
    export VERGENCE_BLUETOOTH_RFKILL VERGENCE_BLUETOOTH_SOCKET
    headless "1920x1080 531x299@60"; up=$?
    unset VERGENCE_BLUETOOTH_RFKILL VERGENCE_BLUETOOTH_SOCKET
    [ $up = 0 ] || { check 0 "headless session"; cfg=; done_; return; }
    cfg=$(cfg_of)
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    # The network table is in the file already, as in a person's who has
    # set anything in it: the switch changes a table that is there.
    grep -q '^\[network\]' "$cfg" 2>/dev/null || printf '\n[network]\nbluetooth = "off"\n' >> "$cfg"
    line() { vctl tiles | grep '^bluetooth '; }
    says() { line | grep -q "$1"; }
    wait_for 10 says '"Off" "Bluetooth"'
    check "$(yes_if "says '\"Off\" \"Bluetooth\"'")" "a radio that is off: the tile says Off ($(line | cut -c1-60))"
    check "$(yes_if "says 'named \\[\"Bluetooth\"\\]'")" "its card has the radio's switch alone"

    # The radio comes on: its devices are asked for without the card.
    printf '0\n' > "$bt/rfkill/rfkill0/soft"
    wait_for 15 says 'rows 2'
    check "$(yes_if "says '\"On\" \"Bluetooth\"' && says 'rows 2'")" "on: the tile says On, and the paired devices are known ($(line | cut -c1-50))"
    check "$(yes_if "says 'Connect MX Master' && says 'Connect WH-1000XM4'")" "the card has a Connect for each ($(line | sed -E 's/.*named //' | cut -c1-80))"

    # The card, found by the pointer along the dock.
    set -- 0
    for x in 880 900 920 940 960 980 1000 1020 1040 1060 1080 1100; do
        vctl pointer $x 1055 > /dev/null; sleep 0.9
        if vctl tiles | grep -q '^card: bluetooth'; then set -- $x; break; fi
    done
    check "$(yes_if "[ '$1' != 0 ]")" "the pointer resting on the tile opens its card (at $1)"
    sleep 0.5
    shot MEM-1 card > /dev/null

    # Connect: the helper is asked, and the tile names what is connected.
    vctl tile-action bluetooth "dev:/org/bluez/hci0/dev_AA_BB_CC_00_11_22" > /dev/null
    wait_for 10 says '"On" "WH-1000XM4"'
    check "$(yes_if "says '\"On\" \"WH-1000XM4\"' && grep -q '^connect WH-1000XM4' '$OUT/standin.log'")" "Connect: asked of the helper, and the tile names the one connected"
    check "$(yes_if "says 'Disconnect WH-1000XM4'")" "its button is Disconnect now"
    sleep 0.5
    shot MEM-1 connected > /dev/null
    vctl tile-action bluetooth "dev:/org/bluez/hci0/dev_AA_BB_CC_00_11_22" > /dev/null
    wait_for 10 says '"On" "Bluetooth"'
    check "$(yes_if "says '\"On\" \"Bluetooth\"' && grep -q '^disconnect WH-1000XM4' '$OUT/standin.log'")" "Disconnect lets it go"
    vctl pointer 400 400 > /dev/null; sleep 0.6

    # The switch keeps the setting (the radio itself is turned from it, by root).
    vctl tile-action bluetooth power 0 > /dev/null
    wait_for 5 grep -q 'bluetooth = "off"' "$cfg"
    check "$(yes_if "[ \"\$(grep -c '^\\[network\\]' \"$cfg\")\" = 1 ] && ! grep -qx 'network' \"$cfg\"")" "the switch is kept in the settings' network table, under its header"
    wait_for 5 grep -q '^bluetooth = "off"' "$cfg"
    check "$(yes_if "grep -q '^bluetooth = \"off\"' '$cfg'")" "the card's switch keeps the radio's setting ($(grep '^bluetooth' "$cfg"))"

    # The radio gone off: Off again, its devices with it.
    printf '1\n' > "$bt/rfkill/rfkill0/soft"
    wait_for 10 says '"Off" "Bluetooth"'
    check "$(yes_if "says '\"Off\" \"Bluetooth\"' && says 'rows 0'")" "the radio off: Off, and no devices"
    done_
}
