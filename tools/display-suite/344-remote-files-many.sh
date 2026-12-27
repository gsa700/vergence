# Many small files and hard names through the Remote window (remote files
# milestone 1, step 5): thousands of files each way, names of every byte a name
# can have, links; what cannot go is said and the rest arrives; a name that is
# taken is asked about, and undo takes a paste back. The two sessions are
# remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair many-test || return
    here=$base/here there=$base/there back=$base/back
    mkdir -p "$here/tree/empty folder" "$here/tree/.hidden" "$back"
    on_far "mkdir -p '$there'"
    python3 - "$here/tree" <<'EOF'
import os, sys
top = os.fsencode(sys.argv[1])
for d in range(30):
    p = top + b"/%02d" % d
    os.mkdir(p)
    for f in range(100):
        with open(p + b"/%03d.txt" % f, "wb") as out:
            out.write(b"%d %d\n" % (d, f) * (f * 7 % 50))
odd = [b"-rf", b" ends in a space ", b"two\nlines", b"quote ' \" `x` $HOME *", b"back\\slash", b"not utf-8 \xff\xfe", b"n" * 255, b"...", b"\x01\x1b[31m"]
for n in odd:
    with open(top + b"/" + n, "wb") as out:
        out.write(n)
os.symlink(b"00/001.txt", top + b"/a link")
os.symlink(b"nowhere", top + b"/a link to nothing")
os.chmod(top + b"/00/002.txt", 0o600)
os.utime(top + b"/00/003.txt", (1, 1))
EOF
    want=$(sums "$here")
    viewer
    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    show_there "$there"; key ctrl+v
    check "$(yes_if "until_ 60 '[ \"\$(far_sums \"$there\")\" = \"$want\" ]'")" "3,000 small files and odd names arrive there whole"
    go vergence-remote-viewer; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 60 '[ \"\$(sums \"$back\")\" = \"$want\" ]'")" "and come back whole"
    check "$(yes_if "until_ 5 '! carrying' && clean '$back' && far_clean '$there'")" "nothing hidden is left behind"

    # A file nobody may read and a link out of the folder: named, the rest comes.
    on_far "rm -rf '$there'/*; mkdir '$there/some'; cd '$there/some'; echo a >a; echo z >z; echo no >m; chmod 0 m; ln -s /etc/hostname out"
    rm -rf "${back:?}"/*
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 10 near_says \"'was not all copied'\"")" "what cannot be copied is said"
    check "$(yes_if "[ \"\$(ls '$back/some' | tr '\n' ' ')\" = 'a z ' ]")" "and the rest is there ($(ls "$back/some" | tr '\n' ' '))"
    shot MEM-1 left >/dev/null

    # Names that are taken.
    on_far "rm -rf '$there'/*; echo new >'$there/note.txt'; echo other >'$there/other.txt'"
    fresh() { rm -rf "${back:?}"/*; echo old >"$back/note.txt"; }
    held() { for f in "$back"/*; do printf '%s=%s ' "$(basename "$f")" "$(cat "$f")"; done; }
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    fresh; show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 10 near_says \"'note.txt” is already here'\"")" "a name that is taken is asked about"
    check "$(yes_if "[ \"\$(held)\" = 'note.txt=old ' ]")" "before anything is written"
    shot MEM-1 taken >/dev/null
    press_button Skip
    check "$(yes_if "until_ 8 '[ \"\$(held)\" = \"note.txt=old other.txt=other \" ]'")" "Skip: the other one alone ($(held))"
    fresh; sleep 1; key ctrl+v 1; press_button "Keep both"
    check "$(yes_if "until_ 8 '[ \$(ls \"$back\" | wc -l) = 3 ]' && grep -qx old '$back/note.txt'")" "Keep both: a name of its own ($(held))"
    fresh; sleep 1; key ctrl+v 1; press_button Replace
    check "$(yes_if "until_ 8 '[ \"\$(held)\" = \"note.txt=new other.txt=other \" ]'")" "Replace: the new one ($(held))"
    sleep 1; go vergence-files; key ctrl+z
    check "$(yes_if "until_ 8 '[ \"\$(held)\" = \"note.txt=old \" ]'")" "and undo brings the old one back ($(held))"
    pair_ends
}
