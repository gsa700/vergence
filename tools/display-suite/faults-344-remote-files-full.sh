# Copied files from another computer onto a disk with no room for them (remote
# files milestone 1, step 5): too little free is said before anything is
# written; a disk that fills up on the way keeps what came whole and nothing
# half copied, here and there. The two sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair full-test || return
    here=$base/here there=$base/there back=$base/back to=$base/to small=$FAULTS/full
    mkdir -p "$here" "$back"
    echo words >"$here/a.txt"; head -c 8000000 /dev/urandom >"$here/big"
    on_far "mkdir -p '$there' '$to'; echo words >'$there/a.txt'; head -c 8000000 /dev/urandom >'$there/big'"
    # A disk that has room at first, and is full 3 MB later.
    filling="env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$back=full@3000000"
    far_filling="env LD_PRELOAD=$FAULTLIB VERGENCE_FAULTS=$to=full@3000000"

    viewer
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$small"; key ctrl+v
    check "$(yes_if "until_ 10 near_says \"'There is not enough room'\"")" "too little room is said"
    check "$(yes_if "[ -z \"\$(ls -A '$small')\" ]")" "and nothing is written"
    shot MEM-1 room >/dev/null

    WITH=$filling; show_here "$back"; WITH=; key ctrl+v
    check "$(yes_if "until_ 15 near_says \"'The disk is full'\"")" "a disk that fills up is said"
    check "$(yes_if "until_ 5 clean '$back' && [ \"\$(ls '$back')\" = a.txt ]")" "what came whole stays, and nothing else ($(ls -A "$back" | tr '\n' ' '))"
    check "$(yes_if "until_ 5 '! carrying'")" "and the connection ends"

    show_here "$here"; key ctrl+a 0.6; key ctrl+c 1
    WITH=$far_filling; show_there "$to"; WITH=; key ctrl+v
    check "$(yes_if "until_ 15 far_says \"'The disk is full'\"")" "the same there"
    check "$(yes_if "until_ 5 far_clean '$to' && [ \"\$(on_far \"ls '$to'\")\" = a.txt ]")" "with what came whole ($(on_far "ls -A '$to'" | tr '\n' ' '))"
    check "$(yes_if "until_ 5 '! carrying'")" "and the connection ends"
    shot MEM-1 full >/dev/null
    pair_ends
}
