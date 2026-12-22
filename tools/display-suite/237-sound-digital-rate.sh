# Settings > Sound: a digital output's own rate. A receiver on S/PDIF that
# plays only at its own rate needs what reaches it at that rate exactly; the
# output's "Rate" says which (Follow the source unless chosen), kept in
# desktop.toml [sound] rates for the session's sound server to give the
# output. Here a sound server of the scenario's own (its own folders, no
# card of the machine's opened) with one stand-in digital output: the row is
# there for it, a rate chosen is kept, and Follow the source takes it away.
scenario() {
    for p in pipewire wireplumber pipewire-pulse pactl; do
        command -v $p > /dev/null || { echo "  ok   skipped: no $p on this machine"; return 0; }
    done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    # Its folder short and in the runtime directory: a socket's path is at
    # most about a hundred characters.
    snd=${XDG_RUNTIME_DIR:-/tmp}/vg-sound-$$
    rm -rf "$snd"; mkdir -p "$snd/run" "$snd/cfg/wireplumber/wireplumber.conf.d"; chmod 700 "$snd" "$snd/run"
    cat > "$snd/cfg/wireplumber/wireplumber.conf.d/10-no-devices.conf" <<EOF
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
  }
}
EOF
    # exec: the number kept is the program's own, for stop to end it by.
    own() { exec env -u DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR="$snd/run" XDG_CONFIG_HOME="$snd/cfg" XDG_STATE_HOME="$snd/state" "$@"; }
    own pipewire > "$OUT/pipewire.log" 2>&1 & pw=$!
    sleep 1
    own wireplumber > "$OUT/wireplumber.log" 2>&1 & wp=$!
    own pipewire-pulse > "$OUT/pulse.log" 2>&1 & pp=$!
    stop() { kill $pp $wp 2>/dev/null; sleep 0.3; kill $pw 2>/dev/null; sleep 0.3; rm -rf "$snd"; printf '%s\n' "$kept" > "$cfg"; }
    wait_for 10 test -S "$snd/run/pulse/native" || { check 0 "the scenario's own sound server"; stop; return; }
    sleep 2
    optical=alsa_output.standin.iec958-stereo
    export PULSE_SERVER="unix:$snd/run/pulse/native"
    # Asked until it answers: the server takes a moment after its socket is there.
    i=0; while ! pactl info > /dev/null 2>&1 && [ $i -lt 25 ]; do sleep 0.2; i=$((i + 1)); done
    pactl load-module module-null-sink sink_name=$optical sink_properties=device.description=Optical > "$OUT/pactl.log" 2>&1
    pactl set-default-sink $optical >> "$OUT/pactl.log" 2>&1
    sleep 0.5
    sinks=$(pactl list short sinks 2>> "$OUT/pactl.log" | cut -f2 | tr '\n' ' ')
    unset PULSE_SERVER
    echo "  .. the scenario's sound server has: $sinks" >&2
    [ "$sinks" = "$optical " ] || { check 0 "the scenario's sound server has the stand-in output alone ($sinks)"; stop; return; }
    w_of() { vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1; }
    vctl spawn "env PULSE_SERVER=unix:$snd/run/pulse/native $TARGET/vergence-settings --page sound" > /dev/null
    wait_for 10 eval '[ -n "$(w_of)" ]'
    sleep 2.5
    w=$(w_of)
    pid=$(vctl windows | grep '"vergence-settings"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    tree() { vctl tree "$w"; }
    rate() { tree | grep -E 'choice "[^"]* rate"' | head -1; }
    node() { rate | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    echo "  .. $(rate | sed -E 's/^ *//' | cut -c1-110)" >&2
    check "$(yes_if "rate | grep -q 'Follow the source'")" "a digital output has a Rate, Follow the source unless chosen"
    shot MEM-1 follow > /dev/null
    vctl act "$w" "$(node)" choose "96 kHz" > /dev/null
    wait_for 5 grep -qF "$optical=96000" "$cfg"
    check "$(yes_if "grep -E '^rates *=' '$cfg' | grep -qF '\"$optical=96000\"'")" "a rate chosen is kept for the session's sound server ($(grep -E '^rates *=' "$cfg" | cut -c1-70))"
    sleep 0.5
    check "$(yes_if "rate | grep -q '96 kHz'")" "and shown as chosen"
    shot MEM-1 fixed > /dev/null
    vctl act "$w" "$(node)" choose "Follow the source" > /dev/null
    wait_for 5 not grep -qE '^rates *=' "$cfg"
    check "$(yes_if "not grep -qE '^rates *=' '$cfg'")" "Follow the source takes it away"
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    stop
}
