# A far computer that means harm (remote files milestone 1, step 7): it is told
# of no files before its picture is seen, its long name does not push Stop out
# of the window, and files stopped are not given again however often it asks,
# until something is copied anew. The far computer is hostile-host.py.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    command -v python3 >/dev/null || { echo "  .. skipped: python3 is not installed"; return; }
    pair hostile-test || return
    here=$base/here evil=$base/evil
    mkdir -p "$here" "$evil"
    head -c 30000000 /dev/urandom >"$here/secret"
    printf '#!/bin/sh\nexec python3 "%s" "%s" "$1"\n' "$ROOT/tools/display-suite/hostile-host.py" "$evil" >"$base/far.sh"
    count() { grep -c -- --files "$log"; }

    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    : >"$evil/ask"
    vctl spawn "env PATH=$base/bin:$PATH $base/as.sh $base/viewer.pid $TARGET/vergence-remote-viewer far" >/dev/null
    there near vergence-remote-viewer; go vergence-remote-viewer; sleep 3
    check "$(yes_if "grep -q -- --clipboard '$log' && [ ! -e '$evil/heard' ] && [ $(count) = 0 ]")" "a computer that shows no picture is told of no files"
    shot MEM-1 unseen >/dev/null

    : >"$evil/picture"
    check "$(yes_if "until_ 5 carrying")" "with its picture seen it may ask for them"
    sleep 1; shot MEM-1 taking >/dev/null

    # Its name fills the line; Stop is in the window all the same.
    set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/')
    x=$(($1 + $3 / 2)) y=$(($2 + 38)) end_=$(($1 + $3 - 4))
    while carrying && [ "$x" -lt "$end_" ]; do click "$x" "$y"; x=$((x + 20)); done
    check "$(yes_if "until_ 3 '! carrying'")" "one press of Stop ends every copy of them"
    many=$(count) asked=$(wc -l <"$evil/asked"); sleep 3
    check "$(yes_if "[ $(count) = $many ] && [ $(wc -l <"$evil/asked") -gt $((asked + 5)) ]")" "asked for again and again, they are not given"
    shot MEM-1 refused >/dev/null

    go vergence-files; key ctrl+c; go vergence-remote-viewer
    check "$(yes_if "until_ 5 carrying && [ $(count) -gt $many ]")" "copied again they may be had"
    end viewer
    check "$(yes_if "until_ 5 '! carrying'")" "and with the window gone it has nothing more"
    pair_ends
}
