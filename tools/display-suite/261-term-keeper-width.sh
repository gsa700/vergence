# A program wider than 80 columns runs in Terminal while the server restarts:
# Terminal comes back to it at the size it had. The program is never told
# another size, and the lines it drew before are whole, not broken at the
# width of a new terminal. (A test session keeps no window's place, so the
# window comes back at its first size: 83 columns.)
scenario() {
    screen="1920x1080 531x299@60"
    headless "$screen" || return 1
    home=$HEADLESS_HOME
    state=$home/.local/state/vergence/terminal-windows
    rm -f "$state" "$OUT/sizes.txt"
    # A stand-in for the session launcher, as in 87-term-keeper.
    mkdir -p "$home/vg-width"
    printf '%s\n' 'trap "kill \$!; exit" TERM' 'sleep 600 &' 'wait' > "$home/vg-width/vergence-session"
    sh "$home/vg-width/vergence-session" &
    session=$!
    # vgwide: a line as wide as the terminal, then its size whenever it changes.
    rc=$home/vg-width-rc
    cat > "$rc" <<EOF
PS1='$ '
vgwide() {
    clear
    set -- \$(stty size)
    printf 'a%*sz\n' \$((\$2 - 2)) '' | tr ' ' '='
    was=
    while :; do
        now=\$(stty size)
        [ "\$now" = "\$was" ] || echo "\$now" >> "$OUT/sizes.txt"
        was=\$now
    done
}
EOF
    term="env VERGENCE_SESSION_PID=$session SHELL=/bin/sh ENV=$rc $TARGET/vergence-term"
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
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    kept_size() { sed -n 's/^size //p' "$state" 2>/dev/null | head -1; }

    open_term
    vctl type vgwide >/dev/null; vctl key Return >/dev/null; sleep 1.5
    size=$(awk 'END { print $2, $1 }' "$OUT/sizes.txt" 2>/dev/null)
    check "$(yes_if "[ -n '$size' ] && [ '${size% *}' -gt 80 ] && [ '$(kept_size)' = '$size' ]")" "a wide program runs, its size kept ($size; $(kept_size))"
    shot MEM-1 before >/dev/null; sleep 2
    sock=$(dirname "$VCTL_SOCKET")/vergence-term-keeper-$session.sock

    tp=$(term_pid)
    vctl restart >/dev/null 2>&1
    i=0; while alive "$tp" && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    headless "$screen" || return 1
    i=0; while [ ! -S "$sock" ] && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done
    open_term
    sleep 1
    shot MEM-1 after >/dev/null; sleep 2
    vctl tree > "$OUT/tree.txt" 2>/dev/null
    sizes=$(tr '\n' ';' < "$OUT/sizes.txt")
    check "$(yes_if "[ $(grep -c . "$OUT/sizes.txt") = 1 ]")" "the program was told no other size ($sizes)"
    n=$((${size% *} - 2))
    check "$(yes_if "grep -qE 'a={$n}z' '$OUT/tree.txt'")" "the line it drew before is whole"

    # Made wider, the size to come back to follows.
    before=$(kept_size)
    # Its right edge, in the resize band just outside the window, pulled out.
    vctl move "$t" 100 100 >/dev/null; sleep 0.5
    set -- $(vctl windows | grep '"vergence-term"' | head -1 |
        sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
    ex=$(($1 + $3 + 3)) ey=$(($2 + $4 / 2))
    vctl pointer "$ex" "$ey" >/dev/null; sleep 0.2
    vctl press left >/dev/null
    for d in 150 300 450 600; do vctl pointer $((ex + d)) "$ey" >/dev/null; sleep 0.15; done
    vctl release left >/dev/null
    sleep 2
    after=$(kept_size)
    check "$(yes_if "[ -n '$after' ] && [ '$after' != '$before' ]")" "the new size is kept ($before, then $after)"

    kill "$session"; wait "$session" 2>/dev/null
    i=0; while [ -S "$sock" ] && [ $i -lt 40 ]; do sleep 0.2; i=$((i + 1)); done
    tp=$(term_pid)
    alive "$tp" && kill "$tp"
    rm -f "$state" "$rc"
    rm -rf "$home/vg-width"
}
