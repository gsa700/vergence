# Sleep, Restart and Shut Down in the log out dialog while something is done to a
# drive: refused at once, with why, and every app stays open. vdm's refusal alone
# would come after the apps had closed. Once the work has ended, whatever it left
# behind, Restart closes the apps as ever. VERGENCE_DRIVE_WORK is the file read in
# place of vdm's, and such a session never asks vdm for anything.
scenario() {
    # One that does not know the setting would put this computer to sleep.
    grep -aq VERGENCE_DRIVE_WORK "$TARGET/vergence-server" || { check 0 "the server can be tried out"; return; }
    work=$OUT/drive-work
    sleep 300 &
    works=$!
    # A process's start, as /proc says it: the 20th after the name.
    said() { echo "$1 $works $(sed 's/.*) //' /proc/$works/stat | cut -d' ' -f20)" >"$work"; }
    said erase
    export VERGENCE_DRIVE_WORK=$work
    headless "1920x1080 531x299@60" || { check 0 "headless session"; unset VERGENCE_DRIVE_WORK; kill $works; return; }
    unset VERGENCE_DRIVE_WORK
    log=$HEADLESS/server.log
    vctl spawn "env SHELL=/bin/sh $TARGET/vergence-term" >/dev/null
    wait_for 10 win_up vergence-term || { check 0 "a window opened"; kill $works; return; }
    refused() { grep -c "session: not now: $1" "$log"; }
    vctl action session.exit >/dev/null; sleep 0.5
    # Log Out has the keyboard: the next one round is Sleep.
    n=0
    for b in Sleep Restart "Shut Down"; do
        n=$((n + 1))
        vctl key Tab >/dev/null; vctl key Return >/dev/null; sleep 0.3
        check "$(yes_if "[ $(refused 'A drive is being erased') = $n ]")" "$b is refused while a drive is erased"
    done
    vctl shot >/dev/null 2>&1; sleep 0.5
    said install
    vctl key Return >/dev/null; sleep 0.3
    check "$(yes_if "[ $(refused 'Vergence is being installed') = 1 ]")" "and while Vergence is installed"
    check "$(yes_if "win_up vergence-term && ! grep -q 'apps asked to close' '$log'")" "no app was asked to close"
    # The work ends, and its line stays behind.
    kill $works; wait $works 2>/dev/null
    vctl key shift+Tab >/dev/null; vctl key Return >/dev/null
    i=0; while vctl windows >/dev/null 2>&1 && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "grep -q 'session: restart, the apps asked to close first' '$log' && grep -q 'restart: only tried out' '$log'")" "then Restart goes on"
}
