# Terminal's "Keep shells running after logging out" (terminal refinements
# milestone 1, step 5): with the setting on, the keeper Terminal starts is
# the user's (its socket in a private folder in /tmp) and outlives the
# session. Two tabs, a counter running in one, and a third where su waits
# at its password prompt (a process of root's on that terminal); the session
# ends as Log Out ends it (each window told the session is ending, then
# closed; the server and its launcher go): Terminal asks nothing, keeps its
# window (its token, its tabs), the first two shells run on, the third is
# hung up; a new session's Terminal comes back to the two. With the setting
# turned off, the next logout ends the keeper and its shells, as without it,
# and the window is kept with its tabs' folders but no shells to attach to.
#
# The user's keeper serves every session of this user that shares its folder
# (lib.sh gives each worker's its own), so the scenario ends with that second
# logout whatever happened before it.
scenario() {
    screen="1920x1080 531x299@60"
    headless "$screen" || return 1
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    state=$home/.local/state/vergence/terminal-windows
    rm -f "$state" "$OUT"/pid-*.txt "$OUT/tick.txt"
    cp "$cfg" "$OUT/desktop.toml.before"
    printf '\n[terminal]\nkeep-after-logout = true\n' >> "$cfg"
    sock=$VERGENCE_TERM_KEEPER_TMPDIR/vergence-term-keeper-$(id -u)/keeper.sock

    # Stand-ins for the session launcher (tools/vergence-session), one a login.
    mkdir -p "$home/vg-logout"
    printf '%s\n' 'trap "kill \$!; exit" TERM' 'sleep 600 &' 'wait' > "$home/vg-logout/vergence-session"
    rc=$home/vg-logout-rc
    printf '%s\n' "PS1='$ '" \
        "vgpid() { echo \$\$ > $OUT/pid-\$1.txt; }" \
        "vgnested() { script -qc su /dev/null; }" \
        "vgtick() { i=0; while :; do echo tick\$i; echo \$i > $OUT/tick.txt; i=\$((i+1)); sleep 0.2; done; }" > "$rc"
    open_term() {
        vctl spawn "env VERGENCE_SESSION_PID=$1 SHELL=/bin/sh ENV=$rc $TARGET/vergence-term" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        t=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
        vctl focus "$t" >/dev/null
        sleep 0.5
    }
    say() { vctl type "$1" >/dev/null; vctl key Return >/dev/null; sleep 0.8; }
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    pid_of() { cat "$OUT/pid-$1.txt" 2>/dev/null; }
    # The keeper this scenario started, by its program, its argument and its
    # folder (another worker's runs the same program).
    keeper_pid() {
        for d in /proc/[0-9]*; do
            [ "$(readlink "$d/exe" 2>/dev/null)" = "$TARGET/vergence-term-keeper" ] || continue
            tr '\0' '\n' < "$d/cmdline" 2>/dev/null | grep -qx -- "--outlive-session" || continue
            tr '\0' '\n' < "$d/environ" 2>/dev/null | grep -qx "VERGENCE_TERM_KEEPER_TMPDIR=$VERGENCE_TERM_KEEPER_TMPDIR" &&
                basename "$d"
        done
    }
    # One an earlier run of this worker's left (it failed before its last
    # logout) ends here; a socket with no keeper behind it is removed.
    kp=$(keeper_pid)
    [ -n "$kp" ] && kill "$kp" && { i=0; while kill -0 "$kp" 2>/dev/null && [ $i -lt 25 ]; do sleep 0.2; i=$((i + 1)); done; }
    rm -f "$sock"
    # A logout as Log Out does it: the dialog (Log Out is its default), each
    # window told the session is ending and asked to close, the server ending
    # once they are gone; then the launcher goes.
    log_out() {
        vctl action session.exit >/dev/null; sleep 0.5
        vctl key Return >/dev/null
        i=0; while vctl windows >/dev/null 2>&1 && [ $i -lt 60 ]; do sleep 0.2; i=$((i + 1)); done
        kill "$1"; wait "$1" 2>/dev/null
        sleep 2
    }
    # The window's persistence token, by which the server puts it back where
    # it was (a test screen's places are never written, so the place itself
    # can't be checked across the server's restart here).
    token_kept() { grep '^window ' "$state" 2>/dev/null | head -1 | cut -d' ' -f2; }

    sh "$home/vg-logout/vergence-session" &
    first=$!
    open_term "$first"
    say "vgpid one"
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgpid two"
    say "vgtick"
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgpid root"
    say "su"
    # A fourth where su waits on a terminal of a program's own inside the
    # shell (script makes one, as mc's subshell does): not on the shell's
    # terminal, but descended from the shell.
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgpid nested"
    say "vgnested"
    one=$(pid_of one); two=$(pid_of two); root=$(pid_of root); nested=$(pid_of nested); kp=$(keeper_pid)
    check "$(yes_if "[ -S '$sock' ] && [ -n '$kp' ]")" "the setting on: the terminal started the user's keeper ($kp)"
    check "$(yes_if "[ -n '$one' ] && [ -n '$two' ] && [ '$one' != '$two' ]")" "two tabs, two shells ($one, $two)"

    tok1=$(token_kept)
    log_out "$first"
    check "$(yes_if "[ -n '$tok1' ] && [ \"\$(token_kept)\" = '$tok1' ]")" "the logout kept Terminal's window ($tok1)"
    a=$(cat "$OUT/tick.txt" 2>/dev/null); sleep 1.5; b=$(cat "$OUT/tick.txt" 2>/dev/null)
    check "$(yes_if "alive '$kp' && [ -S '$sock' ]")" "the keeper outlived the logout"
    check "$(yes_if "alive '$one' && alive '$two' && [ \"\${b:-0}\" -gt \"\${a:-0}\" ]")" "both shells ran on, the counter still counting ($a, then $b)"
    check "$(yes_if "[ -n '$root' ] && ! alive '$root'")" "the shell with su at work was hung up at logout ($root)"
    check "$(yes_if "[ -n '$nested' ] && ! alive '$nested'")" "the shell with su on a terminal of its own (script) was hung up too ($nested)"

    # The next login: its Terminal comes back to the same shells.
    headless "$screen" || return 1
    sh "$home/vg-logout/vergence-session" &
    second=$!
    open_term "$second"
    say "vgpid three"
    check "$(yes_if "[ \"\$(pid_of three)\" = '$one' ]")" "the next login's first tab came back to its shell ($(pid_of three))"
    check "$(yes_if "[ \"\$(token_kept)\" = '$tok1' ]")" "the next login's Terminal presented the same window token"
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    vctl tree > "$OUT/tree.txt" 2>/dev/null
    check "$(yes_if "grep -q 'tick[0-9]' '$OUT/tree.txt'")" "the second tab shows the counter's output"

    # The setting off again: the next logout ends the keeper and its shells.
    # The counter stopped first: with nothing running that would end, the
    # logout asks nothing.
    vctl key ctrl+c >/dev/null; sleep 0.5
    cp "$OUT/desktop.toml.before" "$cfg"
    sleep 2
    log_out "$second"
    i=0; while { alive "$one" || alive "$two" || alive "$kp"; } && [ $i -lt 40 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "! alive '$one' && ! alive '$two' && ! alive '$kp' && [ ! -S '$sock' ]")" "the setting off: the logout ended the keeper and its shells"
    check "$(yes_if "[ -n \"\$(token_kept)\" ] && grep -q '^tab ' '$state' && ! grep -q '^keep ' '$state'")" "the setting off: the window kept, its tabs' folders, no shells to attach to"

    # Whatever failed above: nothing of this scenario's is left running.
    alive "$kp" && kill "$kp"
    for p in "$one" "$two" "$root" "$nested"; do alive "$p" && kill -HUP "$p"; done
    cp "$OUT/desktop.toml.before" "$cfg"
    rm -f "$state" "$rc"
    rm -rf "$home/vg-logout"
}
