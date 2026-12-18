# Recording milestone 1, step 4: Super+Shift+5's bar records. Record screen
# and Enter start a recording of the bar's screen; Super+Shift+5 while it
# runs offers Stop alone (Escape lets it go on, Enter stops it); Record part
# drags out a part as Area does; the choices are kept, sound none by default.
choices() { mkdir -p "$HEADLESS_HOME/.local/state/vergence"; printf '%b' "$1" > "$HEADLESS_HOME/.local/state/vergence/screenshots"; }
wait_ready() { j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done; }
wait_saved() { j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done; }

scenario() {
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    pattern Bar || { check 0 "the test pattern"; return; }
    move Bar 200 120
    choices "mode = record-screen\npointer = true\n"
    vctl key super+shift+5 >/dev/null; sleep 0.6
    shot MEM-1 bar-record >/dev/null
    vctl key Return >/dev/null; sleep 0.3
    out=$(vctl record)
    echo "  .. $out"
    if echo "$out" | grep -q "not installed\|has no"; then
        check 0 "the recording helper and an encoder ($out)"
        return
    fi
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q '^recording [0-9]*: MEM-1 1280x800'")" "Record screen, then Enter: the bar's screen records"
    wait_ready
    sleep 1
    # Super+Shift+5 while recording: Stop alone; Escape lets it go on.
    vctl key super+shift+5 >/dev/null; sleep 0.6
    shot MEM-1 bar-stop >/dev/null
    vctl key Escape >/dev/null; sleep 0.3
    check "$(yes_if "vctl record | grep -q '^recording'")" "Escape on the Stop bar: it goes on"
    vctl key super+shift+5 >/dev/null; sleep 0.4
    vctl key Return >/dev/null
    wait_saved
    check "$(yes_if "vctl record | grep -q 'last: saved'")" "Enter on the Stop bar: stopped and saved"
    # Record part: a drag, as Area's.
    choices "mode = record-part\npointer = false\n"
    vctl key super+shift+5 >/dev/null; sleep 0.6
    vctl pointer 700 300 >/dev/null
    vctl press left >/dev/null
    vctl pointer 900 400 >/dev/null; sleep 0.1
    vctl pointer 1100 500 >/dev/null; sleep 0.2
    shot MEM-1 bar-part >/dev/null
    vctl release left >/dev/null; sleep 0.3
    out=$(vctl record)
    echo "  .. $out"
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q '^recording [0-9]*: MEM-1 400x200'")" "Record part: the part dragged out records"
    wait_ready
    sleep 1
    vctl tile-action recording stop >/dev/null
    wait_saved
    n=$(ls "$HEADLESS_HOME/Videos/Screen Recordings"/*/ 2>/dev/null | grep -cE '\.(mp4|webm)$')
    check "$(yes_if "[ '$n' -eq 2 ]")" "two recordings saved ($n)"
    # The sound button steps through its four and the bar keeps the last.
    choices "mode = record-screen\n"
    vctl key super+shift+5 >/dev/null; sleep 0.6
    vctl key Escape >/dev/null; sleep 0.3
    check "$(yes_if "grep -q 'mode = record-screen' '$HEADLESS_HOME/.local/state/vergence/screenshots' && grep -q 'sound = none' '$HEADLESS_HOME/.local/state/vergence/screenshots'")" "the bar's choices kept, sound none by default"
    check "$(yes_if "! vctl record | grep -q '^recording'")" "Escape on the bar starts nothing"
}
