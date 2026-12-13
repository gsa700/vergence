# Terminal's shells outlive a restart of the display server (the keeper,
# vergence-term-keeper): two tabs, a counter running in one; the server
# restarts (`vctl restart`) and Terminal ends with it, but both shells keep
# running. Terminal starts again in the new server and its tabs come back to
# the same shells, the counter's output first. Closing a tab by hand ends its
# shell; the end of the session ends the keeper and the rest.
scenario() {
    screen="1920x1080 531x299@60"
    headless "$screen" || return 1
    home=$HEADLESS_HOME
    state=$home/.local/state/vergence/terminal-windows
    rm -f "$state" "$OUT"/pid-*.txt "$OUT/tick.txt"
    # A stand-in for the session launcher (tools/vergence-session): its pid is
    # the session's, and the keeper ends when it does (it starts only for a
    # program by that name).
    mkdir -p "$home/vg-keeper"
    # It takes its sleep with it when it ends (nothing is killed by name).
    printf '%s\n' 'trap "kill \$!; exit" TERM' 'sleep 600 &' 'wait' > "$home/vg-keeper/vergence-session"
    sh "$home/vg-keeper/vergence-session" &
    session=$!
    # vctl types small letters, digits and a few signs only: the shell's
    # words for the rest, read at its start (sh reads $ENV).
    rc=$home/vg-keeper-rc
    printf '%s\n' "PS1='$ '" \
        "vgpid() { echo \$\$ > $OUT/pid-\$1.txt; }" \
        "vgtick() { i=0; while :; do echo tick\$i; echo \$i > $OUT/tick.txt; i=\$((i+1)); sleep 0.2; done; }" > "$rc"
    term="env VERGENCE_SESSION_PID=$session SHELL=/bin/sh ENV=$rc $TARGET/vergence-term"
    # The terminal of this scenario's session, by its program and environment.
    term_pid() {
        for d in /proc/[0-9]*; do
            [ "$(readlink "$d/exe" 2>/dev/null)" = "$TARGET/vergence-term" ] || continue
            tr '\0' '\n' < "$d/environ" 2>/dev/null | grep -qx "VERGENCE_SESSION_PID=$session" && basename "$d"
        done
    }
    open_term() {
        vctl spawn "$term" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
        vctl focus "$t" >/dev/null
        sleep 0.5
    }
    say() { vctl type "$1" >/dev/null; vctl key Return >/dev/null; sleep 0.8; }
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    pid_of() { cat "$OUT/pid-$1.txt" 2>/dev/null; }

    open_term
    say "vgpid one"
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgpid two"
    say "vgtick"
    sock=$(dirname "$VCTL_SOCKET")/vergence-term-keeper-$session.sock
    # The keeper starts beside the terminal, in its own time under load.
    i=0; while [ ! -S "$sock" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ -S '$sock' ]")" "the terminal started the keeper"
    one=$(pid_of one); two=$(pid_of two)
    check "$(yes_if "[ -n '$one' ] && [ -n '$two' ] && [ '$one' != '$two' ]")" "two tabs, two shells ($one, $two)"

    # The server restarts; nothing starts it again here, so Terminal is gone.
    tp=$(term_pid)
    vctl restart >/dev/null 2>&1
    i=0; while alive "$tp" && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "! alive '$tp'")" "Terminal ended with the server"
    a=$(cat "$OUT/tick.txt" 2>/dev/null); sleep 1.5; b=$(cat "$OUT/tick.txt" 2>/dev/null)
    check "$(yes_if "alive '$one' && alive '$two' && [ \"\${b:-0}\" -gt \"\${a:-0}\" ]")" "both shells ran on without it, the counter still counting ($a, then $b)"

    # A new server (the headless session clears its runtime directory: the
    # keeper makes its socket again), and Terminal comes back.
    headless "$screen" || return 1
    i=0; while [ ! -S "$sock" ] && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "[ -S '$sock' ]")" "the keeper made its socket again"
    open_term
    say "vgpid three"
    check "$(yes_if "[ \"\$(pid_of three)\" = '$one' ]")" "the first tab came back to its shell ($(pid_of three))"
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    vctl tree > "$OUT/tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'tick[0-9]' '$OUT/tree.txt'")" "the second tab shows the counter's output"
    vctl key ctrl+c >/dev/null; sleep 0.5
    say "vgpid four"
    check "$(yes_if "[ \"\$(pid_of four)\" = '$two' ]")" "the second tab came back to its shell ($(pid_of four))"

    # Closed by hand, a tab's shell ends.
    vctl key ctrl+shift+w >/dev/null
    i=0; while alive "$two" && [ $i -lt 30 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "! alive '$two'")" "closing the tab ended its shell"
    check "$(yes_if "alive '$one'")" "the other tab's shell runs on"

    # The session ends: the keeper hangs up the rest and goes.
    kill "$session"; wait "$session" 2>/dev/null
    i=0; while { alive "$one" || [ -S "$sock" ]; } && [ $i -lt 40 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "! alive '$one' && [ ! -S '$sock' ]")" "the end of the session ended the keeper and its shells"

    tp=$(term_pid)
    alive "$tp" && kill "$tp"
    rm -f "$state" "$rc"
    rm -rf "$home/vg-keeper"
}
