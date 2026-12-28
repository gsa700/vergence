# The desktop size chosen beside a computer in Remote Viewer's list: from its
# list by the mouse, written to a file of its own, there again the next time,
# and gone with the computer.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence
    mkdir -p "$cfg"
    printf 'localhost\nfar-one\n' > "$cfg/remote-machines"
    printf 'far-one 1111x777\nnonsense\n' > "$cfg/remote-desktops"
    list() { vctl spawn "$TARGET/vergence-remote-viewer" >/dev/null; wait_for 10 sh -c "VCTL_SOCKET=$VCTL_SOCKET sh $ROOT/tools/vctl windows | grep -q '\"Vergence Remote\"'"; sleep 1
        w=$(vctl windows | grep '"Vergence Remote"' | head -1 | cut -d' ' -f1); vctl tree "$w" > "$OUT/$1.txt"; }
    list before
    check "$(yes_if "grep -q 'Desktop size on localhost\" = \"Follow the window\"' '$OUT/before.txt'")" "none chosen: the window's"
    check "$(yes_if "grep -q 'Desktop size on far-one\" = \"Looks like 1111 × 777\"' '$OUT/before.txt'")" "one written by hand is shown"
    set -- $(win_geo "Vergence Remote")
    at=$(sed -nE 's/.*Desktop size on localhost.* at ([0-9]+),([0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/p' "$OUT/before.txt")
    wx=$1 wy=$2; set -- $at
    vctl pointer $((wx + $1 + $3 / 2)) $((wy + $2 + $4 / 2)) >/dev/null; sleep 0.3
    vctl press left >/dev/null; sleep 0.1; vctl release left >/dev/null; sleep 0.6
    shot MEM-1 open >/dev/null
    vctl key Down >/dev/null; vctl key Down >/dev/null; vctl key Down >/dev/null; sleep 0.2; vctl key Return >/dev/null; sleep 0.6
    vctl tree "$w" > "$OUT/chosen.txt"; shot MEM-1 chosen >/dev/null
    check "$(yes_if "grep -q '^localhost 1920x1080$' '$cfg/remote-desktops'")" "1920 × 1080 chosen and saved ($(tr '\n' ',' < "$cfg/remote-desktops"))"
    check "$(yes_if "grep -q '^far-one 1111x777$' '$cfg/remote-desktops'")" "the other computer's kept"
    spkill -f vergence-remote-viewer; sleep 1
    list again
    check "$(yes_if "grep -q 'Desktop size on localhost\" = \"Looks like 1920 × 1080\"' '$OUT/again.txt'")" "there again the next time"
    check "$(yes_if "grep -q 'Picture of localhost\" = \"Sharp\"' '$OUT/again.txt'")" "its picture sharp, as nobody chose"
    set -- $(win_geo "Vergence Remote") $(sed -nE 's/.*Picture of localhost.* at ([0-9]+),([0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/p' "$OUT/again.txt")
    vctl pointer $(($1 + $5 + $7 / 2)) $(($2 + $6 + $8 / 2)) >/dev/null; sleep 0.3
    vctl press left >/dev/null; sleep 0.1; vctl release left >/dev/null; sleep 0.6
    vctl key Down >/dev/null; sleep 0.2; vctl key Return >/dev/null; sleep 0.6
    shot MEM-1 light >/dev/null
    check "$(yes_if "grep -q '^localhost on$' '$cfg/remote-light'")" "light chosen and saved"
    n=$(sed -nE 's/.*#([0-9]+) button "Remove localhost".*/\1/p' "$OUT/again.txt")
    vctl act "$w" "$n" press >/dev/null; sleep 0.6
    check "$(yes_if "! grep -q localhost '$cfg/remote-desktops' '$cfg/remote-machines' '$cfg/remote-light'")" "the computer removed, its size with it"
    spkill -f vergence-remote-viewer; rm -f "$cfg/remote-desktops" "$cfg/remote-machines" "$cfg/remote-light"
}
