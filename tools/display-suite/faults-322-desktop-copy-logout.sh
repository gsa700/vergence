# A copy going on on the desktop (from a slow disk: vergence-faults) when the
# session is asked to end: its progress window asks, and the session waits.
# Hidden, it goes on and is asked about as before.
# Kept going, the copy goes on; stopped, it leaves nothing half done.
scenario() {
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    desk=$HEADLESS_HOME/Desktop
    src=$HEADLESS_HOME/from
    rm -rf "$desk" "$src"; mkdir -p "$desk" "$src/deck"
    n=0; while [ $n -lt 300 ]; do echo $n > "$src/deck/$n.txt"; n=$((n + 1)); done
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$src/deck/=slow=100 $TARGET/vergence-files --desktop" >/dev/null
    wait_for 10 win_up vergence-desktop || { check 0 "the desktop's icons"; return; }
    sleep 1.5
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    ox=$1; oy=$2
    key() { vctl key "$1" >/dev/null; sleep "${2:-0.6}"; }
    asked() { vctl tree | grep -qF "$1"; }
    all() { ls -A "$desk" 2>/dev/null | tr '\n' ' '; }
    parts() { ls -A "$desk" | grep -c '^\.vergence-part-.*-.*-.*-.*-'; }
    none() { [ "$(parts)" = 0 ]; }
    up() { vctl windows >/dev/null 2>&1; }
    press_button() { # press_button <name>: in the window in front
        set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
        vctl act "$2" "$3" press >/dev/null
    }
    logout() { vctl action session.exit >/dev/null; sleep 0.6; key Return 1.5; }

    vctl spawn "$TARGET/vergence-files $src" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5; vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.4
    key ctrl+a; key ctrl+c
    vctl pointer $((ox + 60)) $((oy + 42)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6
    key ctrl+v 1.5
    check "$(yes_if "wait_for 5 asked 'Copying' && [ $(parts) = 1 ]")" "the copy is going on ($(all))"

    # Put away, it goes on in the dock, and is asked about all the same.
    vctl focus "$(vctl windows | grep 'Copying' | head -1 | cut -d' ' -f1)" >/dev/null 2>&1; key alt+F4 1
    shot MEM-1 hide >/dev/null
    press_button Hide; sleep 1
    shot MEM-1 hidden >/dev/null
    check "$(yes_if "vctl shelf | grep -q '1 minimized' && ! asked 'Stop and close?' && [ $(parts) = 1 ]")" "hidden, the copy goes on ($(vctl shelf | grep files))"

    logout
    shot MEM-1 asked >/dev/null
    check "$(yes_if "wait_for 5 asked 'Stop and close?'")" "the logout asks about it"
    press_button "Keep Going"; sleep 10
    check "$(yes_if "up && [ $(parts) = 1 ]")" "kept going, the session and the copy go on ($(all))"

    logout
    check "$(yes_if "wait_for 5 asked 'Stop and close?'")" "the next logout asks again"
    press_button "Stop and Close"
    check "$(yes_if "wait_for 8 none && [ -z \"\$(ls -A '$desk')\" ]")" "stopped, nothing half done is left ($(all))"
    check "$(yes_if "wait_for 10 not up")" "and the session ends"
    printf '%s\n' "$kept" > "$cfg"; rm -rf "$src" "$desk"
}
