# A copy of files under way through the Remote window (remote files milestone 1,
# step 4): a line over the picture says how far it is, with Stop; closing the
# window asks first; stopped, nothing half copied is left. The connections for
# files are slowed, or there would be nothing to stop. The two sessions are
# remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
FILES_LINK="5 20"
scenario() {
    pair stop-test || return
    there=$base/there back=$base/back
    mkdir -p "$back"
    on_far "mkdir -p '$there'; echo words >'$there/a.txt'; head -c 30000000 /dev/urandom >'$there/big'"
    # What has come so far has a hidden name.
    part() { find "$back" -name big -size +500k | grep -q '/\.'; }

    viewer
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v 0.5
    check "$(yes_if "until_ 10 carrying")" "a copy from there is under way"
    sleep 2; go vergence-remote-viewer; vctl pointer 5 5 >/dev/null; sleep 0.6
    shot MEM-1 going >/dev/null
    check "$(yes_if "until_ 5 part")" "and part of it has come"

    # The window asks before it closes on it.
    { click_bar "button Close"; sleep 0.6; }
    check "$(yes_if "until_ 5 \"near tree | grep -q 'Stop and close?'\"")" "closing the window asks first"
    shot MEM-1 asks >/dev/null
    key Return
    check "$(yes_if "carrying && [ -n \"\$(index near vergence-remote-viewer)\" ]")" "Return keeps it going"

    # Stop is at the line's right end; the rest of the line does nothing.
    go vergence-remote-viewer
    set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/')
    x=$(($1 + $3 / 2)) y=$(($2 + 38)) end_=$(($1 + $3 / 2 + 260))
    while carrying && [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "until_ 3 '! carrying'")" "Stop on the line stops it"
    shot MEM-1 stopped >/dev/null
    check "$(yes_if "until_ 5 \"near tree | grep -q 'Not everything was copied'\"")" "and FileView says that not everything came"
    check "$(yes_if "[ ! -e '$back/big' ] && [ -z \"\$(find '$back' -mindepth 1 -name '.*')\" ]")" "nothing half copied is left"
    check "$(yes_if "[ -n \"\$(index near vergence-remote-viewer)\" ]")" "the window goes on"

    # Again, and closed with it.
    rm -rf "$back"/*
    go vergence-files; key ctrl+v 0.5
    until_ 10 carrying; sleep 1
    { click_bar "button Close"; sleep 0.6; }
    until_ 5 near_says "'Stop and close'"
    sleep 0.5; press_button "Stop and Close"
    check "$(yes_if "until_ 8 '! carrying' && [ -z \"\$(index near vergence-remote-viewer)\" ]")" "Stop and Close ends both"
    check "$(yes_if "[ ! -e '$back/big' ] && [ -z \"\$(find '$back' -mindepth 1 -name '.*')\" ]")" "and leaves nothing half copied"
    pair_ends
}
