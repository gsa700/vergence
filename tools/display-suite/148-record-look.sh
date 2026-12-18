# The look of recording's and screen sharing's parts drawn by the server,
# for APP-17's light, dark and every scale (docs/app-spec.md; the app check
# reaches only apps): Super+Shift+5's bar in Record screen (Timer, Sound,
# Pointer, Record) and Record part, its Stop bar while recording, the dock
# while recording, and the question a program sharing the screen asks; in
# light and dark, at 1, 1.5 and 2. Pictures for a person to look at; the
# checks say only that each part was there to be pictured.
CAST=$ROOT/target-check/release/examples/portal-cast
choices() { mkdir -p "$HEADLESS_HOME/.local/state/vergence"; printf '%b' "$1" > "$HEADLESS_HOME/.local/state/vergence/screenshots"; }

scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    for style in light dark; do
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
        headless "2560x1600 600x375@60" || { check 0 "headless session ($style)"; continue; }
        sleep 2
        rm -rf "$HEADLESS_HOME/Videos" "$HEADLESS_HOME/.local/state/vergence/screencast-programs"
        pattern "Look-$style" || { check 0 "the test pattern"; continue; }
        for s in 1 1.5 2; do
            vctl scale MEM-1 $s >/dev/null; sleep 1
            choices "mode = record-screen\npointer = true\nsound = both\n"
            vctl key super+shift+5 >/dev/null; sleep 0.6
            shot MEM-1 "bar-record-$style-$s" >/dev/null
            vctl key Escape >/dev/null; sleep 0.3
            choices "mode = record-part\npointer = false\nsound = none\n"
            vctl key super+shift+5 >/dev/null; sleep 0.6
            shot MEM-1 "bar-part-$style-$s" >/dev/null
            vctl key Escape >/dev/null; sleep 0.3
            out=$(vctl record start screen MEM-1)
            j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
            vctl key super+shift+5 >/dev/null; sleep 0.6
            shot MEM-1 "bar-stop-$style-$s" >/dev/null
            vctl key Escape >/dev/null; sleep 0.3
            shot MEM-1 "recording-$style-$s" >/dev/null
            vctl record stop >/dev/null
            j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
            check "$(yes_if "printf '%s\n' \"\$out\" | grep -q '^recording'")" "$style at $s: the bars and the recording pictured"
            "$CAST" 5 > "$OUT/cast-$style-$s.txt" 2>&1 &
            c=$!
            j=0; while ! vctl portal-answer | grep -q ScreenCast && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
            sleep 0.4
            shot MEM-1 "share-question-$style-$s" >/dev/null
            check "$(yes_if "vctl portal-answer | grep -q ScreenCast")" "$style at $s: the sharing question pictured"
            # Allowed once (Don't allow would keep it from asking again a while).
            sleep 0.7
            vctl portal-answer once >/dev/null
            wait $c
        done
        vctl scale reset >/dev/null
    done
    printf '%s\n' "$kept" > "$cfg"
}
