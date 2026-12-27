# Copies of files that something comes between (remote files milestone 1, step
# 5): that computer locks and the copy goes on, though a new one is not to be
# had; sharing turned off, the files' connection lost, or the picture's, and
# it ends: what came whole stays, nothing half copied does. The files'
# connections are slowed. The two sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
FILES_LINK="16 20"
FAR_DESK=1
scenario() {
    pair cut-test || return
    here=$base/here there=$base/there back=$base/back to=$base/to
    mkdir -p "$here" "$back"
    head -c 12000000 /dev/urandom >"$here/up"
    on_far "mkdir -p '$there' '$to'; echo words >'$there/a.txt'; head -c 12000000 /dev/urandom >'$there/big'"
    down=$(far_sums "$there") up=$(sums "$here")
    # Under way here: some of the large one has come, under a hidden name.
    part() { find "$back" -name big -size +300k | grep -q '/\.'; }
    far_part() { [ -n "$(on_far "find '$to' -path '*/.*' -name up -size +300k")" ]; }
    # The copy ended early: said, the small one kept, no trace of the large.
    ended() {
        check "$(yes_if "until_ 10 '! carrying'")" "$1: the copy ends"
        check "$(yes_if "until_ 10 near_says \"'Not everything was copied'\"")" "$1: FileView says so"
        check "$(yes_if "until_ 5 clean '$back' && [ \"\$(ls '$back')\" = a.txt ]")" "$1: what came whole stays, and nothing else ($(ls -A "$back" | tr '\n' ' '))"
    }
    again() { rm -rf "${back:?}"/*; go vergence-files; key ctrl+v 0.5; until_ 10 part; }

    viewer
    # Locked there in the middle, on the way here.
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"; key ctrl+v 0.5
    until_ 10 part
    far lock now >/dev/null; sleep 0.5
    check "$(yes_if "carrying && far lock | grep -qx locked")" "that computer locks in the middle of a copy"
    check "$(yes_if "until_ 25 '[ \"\$(sums \"$back\")\" = \"$down\" ]'")" "which goes on to its end"
    rm -rf "${back:?}"/*; n=$(wc -l <"$log")
    go vergence-files; key ctrl+v 2
    check "$(yes_if "[ -z \"\$(ls -A '$back')\" ] && [ $(wc -l <"$log") = $n ]")" "while it is locked nothing new is given"
    far lock test-unlock >/dev/null; sleep 1

    # And on the way there.
    show_here "$here"; key ctrl+a 0.6; key ctrl+c 1
    show_there "$to"; key ctrl+v 0.5
    until_ 10 far_part
    far lock now >/dev/null; sleep 0.5
    check "$(yes_if "carrying && far lock | grep -qx locked")" "it locks in the middle of a copy to it"
    check "$(yes_if "until_ 25 '[ \"\$(far_sums \"$to\")\" = \"$up\" ]'")" "which goes on to its end too"
    far lock test-unlock >/dev/null; sleep 1

    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    show_here "$back"
    # The files' own connection lost.
    again; p=$(carrier) && kill "$p"
    ended "connection lost"
    check "$(yes_if "[ -n \"\$(index near vergence-remote-viewer)\" ] && far remote list | grep -q .")" "the picture's connection goes on"
    shot MEM-1 lost >/dev/null

    # The other computer gone without a word: ssh gives it about a minute. (Only
    # where there is an ssh.)
    if [ -n "${FAR_HOST:-}" ]; then
        again
        held=$(on_far "p=\$(pgrep -n -f '^$TARGET/vergence-remote --files'); while [ \"\$(cat /proc/\$p/comm)\" != sshd-session ] && [ \"\$(cat /proc/\$p/comm)\" != sshd ]; do p=\$(sed -n 's/^PPid:[^0-9]*//p' /proc/\$p/status); [ \$p -gt 1 ] || exit; done; kill -STOP \$p && echo \$p")
        t=$(date +%s); until_ 90 '! carrying'; t=$(($(date +%s) - t))
        check "$(yes_if "[ -n '$held' ] && [ $t -ge 20 ] && [ $t -lt 80 ]")" "that computer gone silent: noticed after $t s"
        ended "gone silent"
        [ -z "$held" ] || on_far "kill -CONT $held"
    fi

    # Sharing turned off.
    again; click_bar "tool 1"
    ended "sharing off"
    click_bar "tool 1"; sleep 1

    # The picture's connection lost, and the files' with it.
    show_there "$there"; key ctrl+a 0.6; key ctrl+c 1
    again; p=$(grep -- --clipboard "$log" | tail -1 | cut -d' ' -f1); kill "$p"
    ended "picture's connection lost"
    shot MEM-1 over >/dev/null
    pair_ends
}
