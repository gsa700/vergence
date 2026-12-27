# A session with no monitors is a person's as one at a desk is: its desktop has
# icons and a menu, and takes files copied on the viewer's computer. The two
# sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
FAR_ICONS=1
scenario() {
    pair icons-test || return
    here=$base/here
    mkdir -p "$here"; echo words >"$here/note.txt"
    on_far "mkdir -p '$base/home/Desktop'; echo there >'$base/home/Desktop/there.txt'"
    viewer
    said=$base/home/.local/state/vergence/server.log
    check "$(yes_if "until_ 10 \"on_far \\\"grep -q 'desktop: its window at' '$said'\\\"\"")" "it has a desktop"
    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    go vergence-remote-viewer
    # The pointer in the picture's upper middle: the desktop's own menu.
    # shellcheck disable=SC2046 # its x, y and width
    set -- $(near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+).*/\1 \2 \3/')
    click $(($1 + $3 / 2)) $(($2 + 300))
    key ctrl+v
    check "$(yes_if "until_ 10 \"on_far \\\"[ -f '$base/home/Desktop/note.txt' ]\\\"\"")" "files copied here are pasted on it"
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 1
    shot MEM-1 menu >/dev/null
    key Escape
    pair_ends
}
