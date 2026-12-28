# A desktop of a size chosen, drawn with the pixels of Remote Viewer's window:
# the same room in it whatever the window's size. The two sessions are
# remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair looks-test || return
    echo "far 1280x720" >"$kept/remote-desktops"; rm -f "$kept/remote-light"
    viewer
    room() { far screen | sed -nE 's/^MEM-1 .* ([0-9]+x[0-9]+ pt) at .* scale ([0-9.]+).*/\1 \2/p'; }
    wide() { near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*width: ([0-9]+).*/\1/'; }
    check "$(yes_if "grep -q -- '--desktop=1280x720 --sharp' '$log'")" "asked for as its room"
    far spawn "'$bin/vergence-files' /usr/share" >/dev/null; there far vergence-files; sleep 1
    r=$(room); w=$(wide); shot MEM-1 before >/dev/null
    check "$(yes_if "[ '${r% *}' = '1280x720 pt' ]")" "the room chosen, in a window $w wide ($r)"
    go vergence-remote-viewer
    click_bar "button Maximize"; sleep 2.5
    s=$(room); v=$(wide); shot MEM-1 after >/dev/null
    check "$(yes_if "[ $v -gt $w ] && [ '${s% *}' = '1280x720 pt' ] && [ '${s#* pt }' != '${r#* pt }' ]")" "the same in one $v wide, drawn larger ($s)"
    rm -f "$kept/remote-desktops"
    pair_ends
}
