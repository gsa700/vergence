# Files copied on one computer and pasted on the other (remote files milestone
# 1, step 3): both ways through the Remote window, on a connection of their
# own that ends with the copy; a cut leaves the originals. The two sessions
# are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair carry-test || return
    here=$base/here there=$base/there back=$base/back
    mkdir -p "$here/folder/inner" "$back"
    on_far "mkdir -p '$there'"
    echo words >"$here/note.txt"
    echo odd >"$here/folder/a name, with é.txt"
    ln -s inner/big "$here/folder/link"
    head -c 30000000 /dev/urandom >"$here/folder/inner/big"
    chmod 750 "$here/folder/inner/big"
    viewer

    # From here to there.
    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    show_there "$there"; key ctrl+v
    want=$(sums "$here")
    check "$(yes_if "until_ 20 '[ \"\$(far_sums \"$there\")\" = \"$want\" ]'")" "files copied here arrive there whole: folders, links and odd names, permissions and times"
    check "$(yes_if "grep -q -- --files '$log'")" "on a connection of their own"
    shot MEM-1 there >/dev/null

    # And back, cut there: they are copied, and a word says so.
    go vergence-remote-viewer; key ctrl+a 0.6; key ctrl+x 1
    show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 20 '[ \"\$(sums \"$back\")\" = \"$want\" ]'")" "and arrive here whole"
    check "$(yes_if "until_ 5 near_says \"'copied, not moved'\"")" "a cut leaves the originals, and says so"
    check "$(yes_if "[ \"\$(far_sums '$there')\" = \"$want\" ]")" "which are still there"
    check "$(yes_if "clean '$back' && far_clean '$there'")" "nothing hidden is left behind"
    shot MEM-1 back >/dev/null

    check "$(yes_if "until_ 5 '! carrying'")" "and each connection ends with its copy"
    pair_ends
}
