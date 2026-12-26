# Edit ended from outside (a crash) with unsaved work in two windows, and
# again right after its next start, before the second window has long been
# open: both windows' work is still there. A file saved just before the end
# comes back as saved. A linked file written where it is kept is noticed, also
# once the link leads to another.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HEADLESS_HOME/.local/state/vergence/edit
    d=$OUT/documents
    rm -rf "$d" "$state"; mkdir -p "$d/kept"
    echo "saved words" > "$d/saved.txt"
    echo "linked words" > "$d/kept/real.txt"
    ln -s kept/real.txt "$d/linked.txt"
    ids() { vctl windows | grep '"vergence-edit"' | grep 'kind=Normal' | cut -d' ' -f1; }
    count() { [ "$(ids | wc -l)" = "$1" ]; }
    # Kept: in a text the list names (the list is written after the texts).
    kept() {
        for t in $(grep -l "$1" "$state"/text-* 2>/dev/null); do
            grep -q "$(basename "$t")" "$state/session" && return 0
        done
        return 1
    }
    all() { for n in $(ids); do vctl tree "$n"; done; }
    stop() { kill -9 $(spgrep -x vergence-edit); wait_for 5 count 0; }
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 count 1; sleep 1
    one=$(ids)
    vctl focus "$one" >/dev/null; sleep 0.3
    vctl type "work-in-one" >/dev/null
    wait_for 5 kept work-in-one
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 count 2; sleep 1
    two=$(ids | grep -vx "$one")
    vctl focus "$two" >/dev/null; sleep 0.3
    vctl type "work-in-two" >/dev/null
    check "$(yes_if "wait_for 5 kept work-in-two && kept work-in-one")" "both windows' work is kept"
    stop
    # Ended again as soon as a window is there, three times over.
    for turn in 1 2 3; do
        vctl spawn "$TARGET/vergence-edit" >/dev/null
        wait_for 10 win_up vergence-edit
        stop
        check "$(yes_if "kept work-in-one && kept work-in-two")" "ended while starting ($turn): both still kept"
    done
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    check "$(yes_if "wait_for 10 count 2")" "both windows come back"
    sleep 1; all > "$OUT/back.tree.txt"
    check "$(yes_if "grep -q work-in-one '$OUT/back.tree.txt' && grep -q work-in-two '$OUT/back.tree.txt'")" "each with its work"
    stop; rm -rf "$state"

    # Saved, and ended at once.
    vctl spawn "$TARGET/vergence-edit $d/saved.txt" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    vctl focus "$(ids)" >/dev/null; sleep 0.3
    vctl type "mine-" >/dev/null
    wait_for 5 kept mine-
    vctl key ctrl+s >/dev/null
    wait_for 5 grep -q mine- "$d/saved.txt"
    stop
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    check "$(yes_if "all | grep -q 'mine-saved words' && ! vctl windows | grep '\"vergence-edit\"' | grep -q '•'")" "a file just saved comes back as saved"
    stop; rm -rf "$state"

    # The file behind a link changed by another program.
    vctl spawn "$TARGET/vergence-edit $d/linked.txt" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    echo "written elsewhere" > "$d/kept/real.txt"
    check "$(yes_if "wait_for 5 eval 'all | grep -q \"written elsewhere\"'")" "a linked file changed where it is kept is read again"
    # The link pointed at another file, and that one changed.
    echo "another file" > "$d/kept/other.txt"
    ln -sfn kept/other.txt "$d/linked.txt"
    check "$(yes_if "wait_for 5 eval 'all | grep -q \"another file\"'")" "the link pointed at another file: that one is read"
    sleep 0.5; echo "changed there too" > "$d/kept/other.txt"
    check "$(yes_if "wait_for 5 eval 'all | grep -q \"changed there too\"'")" "and a change to it is noticed as well"
    kill -9 $(spgrep -x vergence-edit)
}
