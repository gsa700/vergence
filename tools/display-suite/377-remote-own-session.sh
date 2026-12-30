# A session made for a remote viewer, with no desk: its one viewer is the person
# using it, so no tile says that somebody is viewing, until a second one looks
# (21 has the tile at a desk). Its log out dialog has no Lock, and says at once
# that Restart and the others beside it are not done from there, with every app
# still open. The two sessions are remote-pair.sh's.
# Pictures: dialog, restart, both as the viewer has them.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair own-session-test || return
    log=$base/home/.local/state/vergence/server.log
    tile() { far tiles | grep -q 'viewing this computer'; }
    said() { grep -c "$1" "$log"; }
    viewer; sleep 2
    check "$(yes_if "[ \"\$(far remote list | grep -c .)\" = 1 ] && ! tile")" "one viewer: no tile about it"
    second=$(far remote start MEM-1 800x450 Second | grep -oE '[0-9]+$'); sleep 0.5
    far tiles >"$OUT/tiles.txt"
    check "$(yes_if "grep -q 'and 1 more are viewing this computer' '$OUT/tiles.txt'")" "a second one: the tile is there, and names both"
    far remote stop "$second" >/dev/null
    check "$(yes_if "until_ 3 '! tile' && [ \"\$(far remote list | grep -c .)\" = 1 ]")" "gone again: the tile goes too"

    far spawn "$TARGET/vergence-calc" >/dev/null; there far vergence-calc; sleep 1
    far action session.exit >/dev/null; sleep 1
    shot MEM-1 dialog >/dev/null
    # From Log Out round to Sleep, then on to Restart and Shut Down.
    go vergence-remote-viewer; key Tab 0.3; key Tab 0.3; key Return 1
    shot MEM-1 restart >/dev/null
    check "$(yes_if "[ \"\$(said 'session: Restart isn')\" = 1 ]")" "Restart: said that it is not done from there"
    key Tab 0.3; key Return
    check "$(yes_if "[ \"\$(said 'session: Shut Down isn')\" = 1 ]")" "Shut Down likewise"
    sleep 1
    check "$(yes_if "[ -n '$(index far vergence-calc)' ] && ! grep -q 'the apps asked to close' '$log'")" "no app was asked to close"
    # Past Cancel (there is no Lock) to Log Out.
    key Tab 0.3; key Tab 0.3; key Return
    check "$(yes_if "until_ 15 '[ -z \"\$(index near vergence-remote-viewer)\" ]'")" "Log Out goes on as before"
    cp "$log" "$OUT/far-server.log" 2>/dev/null
    pair_ends
}
