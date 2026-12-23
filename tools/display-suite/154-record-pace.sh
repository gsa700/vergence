# Recording milestone 2, step 2: a recording takes its pictures on the
# screen's own frames at the rate chosen in desktop.toml's [recording] rate
# (15, 30, 60 or "screen"; 30 when unset), never more than the screen draws.
# At 15 on a 60 Hz screen with a window dragged without pause, about 15 go
# to the helper each second (not one a frame), and the helper is told 15 so
# the file is at that even rate. "screen" is the screen's own: 60 here.
# Without GStreamer's encoders: skipped.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    mkdir -p "$home/.config/vergence"
    set_rate() {
        kept=$(awk '/^\[/ { skip = ($0 == "[recording]") } !skip' "$cfg" 2>/dev/null)
        printf '%s\n[recording]\nrate = %s\n' "$kept" "$1" > "$cfg.new" && mv "$cfg.new" "$cfg"
    }
    set_rate 15
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    pattern Moving --rich --size 800 500 || { check 0 "the test pattern"; return; }
    out=$(vctl record start screen MEM-1)
    echo "  .. $out"
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    if vctl record | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    check "$(yes_if "vctl record | head -1 | grep -q ' at 15 a second'")" "the setting's rate: 15 a second"
    wi=$(win_index Moving)
    end=$(( $(date +%s) + 4 )); i=0
    while [ "$(date +%s)" -lt $end ]; do
        i=$((i + 1))
        # A new place each time: back and forth between two, the window is
        # often where the last frame had it, and there is no change to take.
        vctl move "$wi" $((100 + i * 37 % 799)) $((100 + i * 23 % 407)) >/dev/null
        [ $((i % 50)) = 0 ] && vctl record | head -1 >> "$OUT/rates.txt"
    done
    status=$(tail -1 "$OUT/rates.txt")
    echo "  .. $(echo "$status" | sed 's/.*s, //')"
    fps=$(echo "$status" | sed -nE 's/.*, ([0-9]+) pictures a second.*/\1/p')
    check "$(yes_if "[ '${fps:-0}' -ge 12 ] && [ '${fps:-99}' -le 17 ]")" "about 15 taken a second while the window moves, not one a frame (${fps:-?})"
    vctl record stop >/dev/null
    j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    file=$(find "$HEADLESS_HOME/Videos" -name '*.mp4' -o -name '*.webm' | head -1)
    check "$(yes_if "[ -s '$file' ]")" "the file is kept"

    # The screen's own: 60 on this screen.
    set_rate '"screen"'
    vctl record start screen MEM-1 >/dev/null
    j=0; while ! vctl record | grep -q ' by ' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    check "$(yes_if "vctl record | head -1 | grep -q ' at 60 a second'")" "the screen's own rate: 60 a second"
    vctl record stop >/dev/null
    j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    set_rate 30
}
