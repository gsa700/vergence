# Copied files with an older Vergence at the other end (remote files milestone 1,
# step 5): one that knows the shared clipboard but not files is offered none
# and offers none; text still crosses and the connection stays. Not in the full
# run: it wants an older version's programs, there or for the Remote window:
# `FAR_BIN=/usr/bin run.sh long-347`, `VIEWER_BIN=/usr/bin run.sh long-347`.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    [ -n "${FAR_BIN:-}${VIEWER_BIN:-}" ] || { check 0 "FAR_BIN or VIEWER_BIN: an older version's programs"; return; }
    pair older-test || return
    here=$base/here there=$base/there back=$base/back to=$base/to
    mkdir -p "$here" "$back"; echo ours >"$here/ours.txt"
    on_far "mkdir -p '$there' '$to'; echo theirs >'$there/theirs.txt'"
    viewer
    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    show_there "$to"; key ctrl+v 2
    check "$(yes_if "[ -z \"\$(on_far \"ls -A '$to'\")\" ]")" "files copied here are not pasted there"
    check "$(yes_if "far_says 'other computer|another computer'")" "and FileView there says why"
    shot MEM-1 there >/dev/null
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v 2
    check "$(yes_if "[ -z \"\$(ls -A '$back')\" ]")" "nor those copied there here"
    check "$(yes_if "near_says 'other computer|another computer'")" "and FileView here says why"
    shot MEM-1 here >/dev/null
    check "$(yes_if "! grep -q -- --files '$log'")" "no connection for files was opened"
    check "$(yes_if "[ -n \"\$(index near vergence-remote-viewer)\" ] && far remote list | grep -q . && [ \$(grep -c -- --clipboard '$log') = 1 ]")" "and the picture's stayed"
    pair_ends
}
