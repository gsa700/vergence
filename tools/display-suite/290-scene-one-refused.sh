# A scene the GPU renderer refuses (a shape in the corners of three rounded
# clips) is drawn by the processor alone: every other window's scenes stay on
# the GPU, and so do the ones that come after it.
on_gpu() { vctl scenes | sed -nE 's/.*: ([0-9]+) on the GPU, ([0-9]+) on the CPU.*/\1/p'; }
on_cpu() { vctl scenes | sed -nE 's/.*: ([0-9]+) on the GPU, ([0-9]+) on the CPU.*/\2/p'; }

scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    pattern First --size 400 300 || { check 0 "the test pattern"; return; }
    if [ "$(on_gpu)" = 0 ]; then
        echo "  .. no GPU renderer here: skipped"
        return
    fi
    pattern Refused --size 400 300 --clips || { check 0 "the pattern with three clips"; return; }
    check "$(yes_if "[ '$(on_cpu)' -ge 1 ]")" "the refused scene drawn on the CPU: $(on_cpu)"
    move Refused 700 200
    before=$(on_gpu)
    pattern After --size 400 300 || { check 0 "a window after it"; return; }
    vctl scenes | sed 's/^/  .. /'
    check "$(yes_if "[ '$(on_gpu)' -gt '$before' ]")" "a window opened after it is drawn on the GPU ($before, then $(on_gpu))"
    # Its picture is whole: the server's is the one its app draws itself.
    keep=$PATTERN
    PATTERN="env VERGENCE_UI_PIXELS=1 $PATTERN"
    pattern Own --size 400 300 --clips || check 0 "the same pattern drawn by its app"
    PATTERN=$keep
    r=$("$HARNESS" same "$(picture Refused refused)" "$(picture Own own)" | head -1)
    check "$(yes_if "echo '$r' | grep -q '^PASS'")" "its picture as its app draws it: $(echo "$r" | cut -c1-80)"
    check "$(yes_if "vctl scenes | grep -q ' 0 switched to pixels'")" "no window switched to pixels"
}
