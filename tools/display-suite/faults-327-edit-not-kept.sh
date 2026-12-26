# Edit with no room for its copies of unsaved work: after a few seconds the
# window says so, and why; with room again it goes away by itself, nothing
# typed. A disk full for a moment only is not said.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # scheme <light|dark>: the desktop's look from now on (as it was, at the end:
    # the profile is the next scenario's too).
    before=$(cat "$HEADLESS_HOME/.config/vergence/desktop.toml")
    scheme() {
        sed -i '/^\[appearance\]/,/^color-scheme/d' "$HEADLESS_HOME/.config/vergence/desktop.toml"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$1" >> "$HEADLESS_HOME/.config/vergence/desktop.toml"
        sleep 1.2
    }
    scheme light
    state=$FAULTS/full/state
    vctl spawn "env XDG_STATE_HOME=$state $TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    vctl focus "$(app_index vergence-edit)" >/dev/null
    told() { says vergence-edit 'cannot keep a copy of the unsaved changes in “Untitled”'; }
    kept() { cat "$state"/vergence/edit/text-* 2>/dev/null | grep -q "$1"; }
    fill() { dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null; }
    vctl type "one" >/dev/null
    wait_for 5 kept one
    fill
    vctl type "two" >/dev/null; sleep 1.8
    rm -f "$FAULTS/full/filler"
    check "$(yes_if "wait_for 6 kept two")" "a disk full for a moment: kept at the next try, nothing typed"
    check "$(yes_if "not told")" "and nothing said"
    fill
    vctl type "three" >/dev/null
    check "$(yes_if "wait_for 10 told")" "full for longer: the window says so"
    check "$(yes_if "says vergence-edit 'The disk is full'")" "and why"
    sleep 0.5; shot MEM-1 not-kept >/dev/null
    scheme dark; shot MEM-1 not-kept-dark >/dev/null
    check "$(yes_if "kept two")" "the copy from before is still there"
    rm -f "$FAULTS/full/filler"
    check "$(yes_if "wait_for 8 not told")" "room again: it goes away by itself"
    check "$(yes_if "kept three")" "and what was typed is kept"
    kill -9 $(spgrep -x vergence-edit)
    printf '%s\n' "$before" > "$HEADLESS_HOME/.config/vergence/desktop.toml"
}
