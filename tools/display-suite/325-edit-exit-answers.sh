# Edit and unsaved work at a logout: what the person answers is what the next
# session shows. Two files changed, a third not; the logout's questions are
# answered Don't save for one and Save for the other: the next session's Edit
# has all three back with nothing marked as changed, the text thrown away
# gone. Then Edit ended from outside with a change not saved and its file
# written by another program before the next start: Edit brings the change
# back and says that the file changed on disk, instead of saving over it
# unsaid.
scenario() {
    screen="1920x1080 531x299@60"
    headless "$screen" || { check 0 "headless session"; return; }
    log=$HEADLESS/server.log
    state=$HEADLESS_HOME/.local/state/vergence/edit
    d=$OUT/documents
    rm -rf "$d" "$state"; mkdir -p "$d"
    for n in dropped saved clean; do echo "$n first words" > "$d/$n.txt"; done
    edit() { vctl spawn "$TARGET/vergence-edit $*" >/dev/null; wait_for 10 win_up vergence-edit; sleep 1; }
    front() { vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.3; }
    asks() { vctl tree | grep -q "changes to “$1”"; }
    # answer <file> <button>: presses it in the question about the file.
    answer() {
        wait_for 5 asks "$1"
        q=$(vctl windows | grep '"Save changes' | head -1 | cut -d' ' -f1)
        n=$(vctl find "* > button:$2" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
        vctl act "$q" "$n" press >/dev/null
    }

    # The last file opened is in front; the one before it is the other to change.
    edit "$d/clean.txt $d/dropped.txt $d/saved.txt"
    front
    vctl type "kept-" >/dev/null; sleep 0.3
    vctl key ctrl+Page_Up >/dev/null; sleep 0.5
    vctl type "unwanted-" >/dev/null; sleep 2
    check "$(yes_if "[ \"\$(cat '$state'/text-* | grep -c 'first words')\" = 2 ]")" "both changes are kept while they are unsaved: $(cat "$state"/text-* 2>/dev/null | tr '\n' '|')"

    vctl action session.exit >/dev/null; sleep 0.5
    vctl key Return >/dev/null
    answer dropped.txt "Don't save"
    answer saved.txt Save
    i=0; while vctl windows >/dev/null 2>&1 && [ $i -lt 60 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "grep -q 'exit: every app closed' '$log'")" "answered, the logout went on"
    check "$(yes_if "[ \"\$(cat '$d/saved.txt')\" = 'kept-saved first words' ]")" "Save: written ($(cat "$d/saved.txt"))"
    check "$(yes_if "[ \"\$(cat '$d/dropped.txt')\" = 'dropped first words' ]")" "Don't save: the file as it was"
    check "$(yes_if "[ \"\$(grep -c '^tab ' '$state/session')\" = 3 ] && ! ls '$state'/text-* >/dev/null 2>&1")" "the window is kept with its three files and no unsaved text"

    headless "$screen" || { check 0 "the next session"; return; }
    edit
    app_tree vergence-edit > "$OUT/next.tree.txt"
    check "$(yes_if "grep -q 'first words' '$OUT/next.tree.txt' && ! grep -q 'unwanted' '$OUT/next.tree.txt'")" "the next session has the files, the text thrown away gone"
    check "$(yes_if "! vctl windows | grep '\"vergence-edit\"' | grep -q '•'")" "nothing is marked as changed"

    # A change not saved, Edit ended from outside, the file written since.
    front
    vctl type "mine-" >/dev/null; sleep 2
    f=$(grep -l 'mine' "$state"/text-* 2>/dev/null | head -1)
    check "$(yes_if "[ -n '$f' ]")" "the new change is kept"
    kill -9 $(spgrep -x vergence-edit); wait_for 5 not win_up vergence-edit
    for n in dropped saved clean; do echo "$n newer, from elsewhere" > "$d/$n.txt"; done
    edit
    app_tree vergence-edit > "$OUT/newer.tree.txt"
    check "$(yes_if "grep -q 'mine' '$OUT/newer.tree.txt'")" "ended from outside, the change comes back"
    check "$(yes_if "says vergence-edit 'changed on disk'")" "and Edit says the file changed on disk since"
    shot MEM-1 edit-newer >/dev/null
    kill -9 $(spgrep -x vergence-edit)
}
