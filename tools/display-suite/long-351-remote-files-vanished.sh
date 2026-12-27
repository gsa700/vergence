# The viewer's computer gone in the middle of a copy from it (remote files
# milestone 1, step 7): nothing closes the connection, and the far computer
# ends the copy by itself within about a minute. Not in the full run, for
# that minute. By name: `run.sh long-351`. The two sessions are
# remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
FILES_LINK="16 20"
scenario() {
    pair vanished-test || return
    here=$base/here to=$base/to
    mkdir -p "$here"
    echo words >"$here/a.txt"; head -c 60000000 /dev/urandom >"$here/up"
    on_far "mkdir -p '$to'"
    far_part() { [ -n "$(on_far "find '$to' -path '*/.*' -name up -size +300k")" ]; }
    viewer
    show_here "$here"; key ctrl+a 0.6; key ctrl+c 1
    show_there "$to"; key ctrl+v 0.5
    check "$(yes_if "until_ 10 far_part")" "a copy to that computer is under way"
    # Stopped where it stands, with all its connections open.
    p=$(cat "$base/viewer.pid"); kill -STOP "$p"
    t=$(date +%s); until_ 90 far_says "'Not everything was copied'"; t=$(($(date +%s) - t))
    check "$(yes_if "[ $t -ge 40 ] && [ $t -lt 80 ]")" "this one gone silent: the copy ends there after $t s"
    check "$(yes_if "far_clean '$to' && [ \"\$(on_far \"ls '$to'\")\" = a.txt ]")" "what came whole stays, and nothing else"
    kill -CONT "$p"
    pair_ends
}
