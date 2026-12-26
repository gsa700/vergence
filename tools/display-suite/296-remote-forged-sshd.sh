# Vergence Remote lets in unasked only what the system's sshd started. A
# program of the same user that calls itself sshd, with an SSH_CONNECTION of
# its own, is a program here like any other: asked about at the desk, and it
# sees nothing until then.
scenario() {
    # The suite's own way in for local viewers, off: this is about the question.
    export VERGENCE_REMOTE_LOCAL=
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    run=$(dirname "$VCTL_SOCKET")
    log=$HEADLESS_HOME/.local/state/vergence/server.log
    [ -e "$log" ] || log=$(find "$HEADLESS" -name 'server.log' | head -1)
    cp /bin/sh "$HEADLESS_HOME/sshd"
    sleep 1.5
    # Left by its parent (the subshell ends at once), so a suite run over SSH
    # does not lend it the real sshd above it.
    (
        {
            env XDG_RUNTIME_DIR="$run" SSH_CONNECTION="192.0.2.5 1 192.0.2.6 22" \
                "$TARGET/vergence-remote-probe" --size 1280x720 --frames 1 --seconds 5 --name Forged \
                -- "$HEADLESS_HOME/sshd" -c "$TARGET/vergence-remote; :"
            echo done
        } > "$OUT/forged.txt" 2>&1 &
    )
    wait_for 15 grep -q '^done' "$OUT/forged.txt"
    sed 's/^/  .. /' "$OUT/forged.txt"
    grep 'remote: connection' "$log" > "$OUT/server-remote.txt"
    check "$(yes_if "grep -q 'not through SSH: to be asked' '$OUT/server-remote.txt'")" "a program posing as sshd is asked about"
    check "$(yes_if "! grep -q '192.0.2.5' '$OUT/server-remote.txt'")" "the address it made up is not shown"
    check "$(yes_if "! grep -q 'probe: 1 frame' '$OUT/forged.txt'")" "it got no picture"
    rm -f "$HEADLESS_HOME/sshd"
}
