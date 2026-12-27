# A session with no monitors outlives its viewer, and an update of Vergence
# there: the next viewer is told that it is older than what is installed, can
# have its Log Out dialog, and is connected again to a new session once it has
# ended. Nothing is logged out of without both. The two sessions are
# remote-pair.sh's; the far one's programs are copies, for one to be replaced.
# `OLD_BIN=/usr/bin run.sh 352`: the session's server is an older version's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    FAR_BIN=$HEADLESS/updated-bin
    rm -rf "$FAR_BIN"; mkdir -p "$FAR_BIN"
    for p in "$TARGET"/vergence*; do
        case "$p" in *.d) ;; *) [ ! -f "$p" ] || cp --reflink=auto "$p" "$FAR_BIN/" ;; esac
    done
    newer=$FAR_BIN/newer
    cp "$FAR_BIN/vergence-server" "$newer"; echo newer >>"$newer"
    [ -z "${OLD_BIN:-}" ] || { rm "$FAR_BIN/vergence-server"; cp "$OLD_BIN/vergence-server" "$FAR_BIN/"; }
    pair old-test || return
    said=$base/home/.local/state/vergence/server.log
    dialogs() { grep -c 'session: the log out dialog, asked for' "$said"; }
    server() { pgrep -g "$(cat "$base/session.pid")" -f -- '--monitorless --screen'; }
    connections() { grep -c -- --clipboard "$log"; }
    # The middle of the line over the picture, and along it to the right.
    line() {
        go vergence-remote-viewer
        # shellcheck disable=SC2046 # its x, y and width
        set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/')
        x=$(($1 + $3 / 2)) y=$(($2 + 38)) end_=$(($1 + $3 / 2 + 420))
    }

    viewer
    first=$(server)
    line; while [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "[ -n '$first' ] && [ \"$(dialogs)\" = 0 ]")" "a session as new as what is installed: nothing is said"
    shot MEM-1 current >/dev/null
    end viewer

    # An update: another program in the server's place.
    mv "$newer" "$FAR_BIN/vergence-server"
    viewer
    check "$(yes_if "[ \"$(server)\" = '$first' ]")" "after an update there the same session is joined"
    line; vctl pointer 5 5 >/dev/null; sleep 0.5
    shot MEM-1 older >/dev/null
    while [ "$(dialogs)" = 0 ] && [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "[ \"$(dialogs)\" = 1 ]")" "it is said to be older, and Log Out opens its own dialog"
    sleep 0.5; shot MEM-1 dialog >/dev/null
    key Escape 1.5
    check "$(yes_if "[ \"$(server)\" = '$first' ] && far windows >/dev/null")" "canceled there, it goes on"

    # The dialog again, and Log Out (Return) in it.
    before=$(connections) window=$(cat "$base/viewer.pid")
    n=$(dialogs); x=$((x - 20)); click "$x" "$y"
    check "$(yes_if "until_ 3 '[ \"\$(dialogs)\" -gt $n ]'")" "it can be asked for again"
    sleep 0.5; key Return
    check "$(yes_if "until_ 20 '[ -n \"\$(server)\" ] && [ \"\$(server)\" != \"$first\" ]'")" "logged out of, a new session is started"
    check "$(yes_if "until_ 20 'far windows'")" "which answers"
    check "$(yes_if "kill -0 $window && [ \"$(connections)\" = $((before + 1)) ]")" "in the same window, connected again once"
    check "$(yes_if "! kill -0 $first 2>/dev/null")" "and the old one is gone"
    sleep 2; line; vctl pointer 5 5 >/dev/null; sleep 0.5
    shot MEM-1 again >/dev/null
    while [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "[ \"$(dialogs)\" = 0 ]")" "with nothing more to say"
    # What is typed goes to the new one.
    show_there "$base/home"; key ctrl+w 1
    check "$(yes_if "[ -z \"\$(index far vergence-files)\" ]")" "and the keyboard is its own"
    pair_ends
    rm -rf "$FAR_BIN"
}
