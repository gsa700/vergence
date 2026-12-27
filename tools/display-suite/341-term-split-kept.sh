# A split tab comes back split after a restart of the display server: a tab of
# three panes (one beside two, the line between pulled off the middle) and a
# plain tab after it. Each pane is on its own shell again, in its place, at its
# size, and the one that had the keys has them. A pane whose shell ended before
# the restart is not there after it, and one closed leaves the file at once.
# The keeper and the stand-in for the session as in 87.
scenario() {
    screen="1920x1080 531x299@60"
    headless "$screen" || return 1
    home=$HEADLESS_HOME
    state=$home/.local/state/vergence/terminal-windows
    rm -f "$state" "$OUT"/pane-*.txt
    mkdir -p "$home/vg-split"
    printf '%s\n' 'trap "kill \$!; exit" TERM' 'sleep 600 &' 'wait' > "$home/vg-split/vergence-session"
    sh "$home/vg-split/vergence-session" &
    session=$!
    rc=$home/vg-split-rc
    printf '%s\n' "PS1='$ '" "vgpane() { echo \$\$ \$(stty size) > $OUT/pane-\$1.txt; }" > "$rc"
    term="env VERGENCE_SESSION_PID=$session SHELL=/bin/sh ENV=$rc $TARGET/vergence-term"
    term_pid() {
        for d in /proc/[0-9]*; do
            [ "$(readlink "$d/exe" 2>/dev/null)" = "$TARGET/vergence-term" ] || continue
            tr '\0' '\n' < "$d/environ" 2>/dev/null | grep -qx "VERGENCE_SESSION_PID=$session" && basename "$d"
        done
    }
    alive() { [ -n "$1" ] && kill -0 "$1" 2>/dev/null; }
    open_term() {
        vctl spawn "$term" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        line=$(vctl windows | grep '"vergence-term"' | head -1)
        vctl focus "${line%% *}" >/dev/null; sleep 0.5
        set -- $(echo "$line" | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
        x=$1 y=$2 wd=$3 ht=$4
    }
    # say WORDS FILE: typed in the pane with the keys, until the file is there.
    say() {
        vctl type "$1" >/dev/null; vctl key Return >/dev/null
        i=0; while [ ! -s "$OUT/pane-$2.txt" ] && [ $i -lt 40 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 0.2
    }
    pane() { cat "$OUT/pane-$1.txt" 2>/dev/null; }
    pid_of() { pane "$1" | cut -d' ' -f1; }
    click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.1; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4; }
    left() { click $((x + 40)) $((y + ht / 2)); }
    top() { click $((x + wd - 60)) $((y + ht / 3)); }
    bottom() { click $((x + wd - 60)) $((y + ht - 40)); }
    restart() {
        sleep 1
        tp=$(term_pid)
        vctl restart >/dev/null 2>&1
        i=0; while alive "$tp" && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
        headless "$screen" || return 1
        sock=$(dirname "$VCTL_SOCKET")/vergence-term-keeper-$session.sock
        i=0; while [ ! -S "$sock" ] && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done
        open_term
    }

    open_term
    vctl key ctrl+shift+r >/dev/null; sleep 1
    vctl key ctrl+shift+d >/dev/null; sleep 1
    check "$(yes_if "[ \$(grep -c '^tab ' '$state') = 3 ] && grep -q '^split 2 side' '$state'")" "three panes in the state file as soon as they are there"
    # The upright line pulled to the right.
    mid=$((x + wd / 2))
    vctl pointer $mid $((y + ht / 3)) >/dev/null; sleep 0.2; vctl press left >/dev/null
    for d in 40 80 120; do vctl pointer $((mid + d)) $((y + ht / 3)) >/dev/null; sleep 0.1; done
    vctl release left >/dev/null; sleep 0.5
    vctl key ctrl+shift+t >/dev/null; sleep 1.5
    say "vgpane four" four
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    left; say "vgpane one" one
    bottom; say "vgpane three" three
    top; say "vgpane two" two
    check "$(yes_if "[ \$(cat '$OUT'/pane-*.txt | cut -d' ' -f1 | sort -u | wc -l) = 4 ]")" "four shells ($(pane one) / $(pane two) / $(pane three) / $(pane four))"

    restart || return 1
    check "$(yes_if "[ \$(vctl windows | grep -c '\"vergence-term\"') = 1 ]")" "one window comes back"
    say "vgpane kept" kept
    check "$(yes_if "[ \"\$(pane kept)\" = '$(pane two)' ]")" "the pane that had the keys has them, on its shell, at its size ($(pane kept))"
    left; say "vgpane left" left
    check "$(yes_if "[ \"\$(pane left)\" = '$(pane one)' ]")" "the left one is where it was ($(pane left))"
    bottom; say "vgpane under" under
    check "$(yes_if "[ \"\$(pane under)\" = '$(pane three)' ]")" "and the bottom one ($(pane under))"
    n=$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)
    rm -f "$SHOTS/window-$n.png"; vctl picture "$n" >/dev/null; sleep 2
    cp "$SHOTS/window-$n.png" "$OUT/split-kept.png" 2>/dev/null
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    say "vgpane plain" plain
    check "$(yes_if "[ \"\$(pane plain)\" = '$(pane four)' ]")" "the plain tab after it too ($(pane plain))"

    # One pane closed, and another's shell ended with the window away.
    vctl key ctrl+Tab >/dev/null; sleep 0.8
    bottom; vctl key ctrl+shift+w >/dev/null; sleep 1
    check "$(yes_if "[ \$(grep -c '^tab ' '$state') = 3 ] && grep -q '^split [01] side [0-9.]* [.] [.]$' '$state'")" "a pane closed is out of the file at once"
    restart || return 1
    rm -f "$OUT/pane-left.txt" "$OUT/pane-kept.txt"
    left; say "vgpane left" left
    top; say "vgpane kept" kept
    check "$(yes_if "[ '$(pid_of left)' = '$(pid_of one)' ] && [ '$(pid_of kept)' = '$(pid_of two)' ]")" "the two left come back side by side"

    tp=$(term_pid)
    kill "$session"; wait "$session" 2>/dev/null
    alive "$tp" && kill "$tp"
    rm -f "$state" "$rc"
    rm -rf "$home/vg-split"
}
