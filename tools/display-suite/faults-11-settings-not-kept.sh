# An app's settings window that cannot keep a change (hostile input
# milestone 1, APP-30): desktop.toml's folder read-only, a switch flipped in
# Edit's settings window; the window says "Not kept" and why (the toolkit's
# settings window, prefs::tell), and keeps answering. Every app's settings
# window is the toolkit's, so Edit stands for them all.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfgdir=$HEADLESS_HOME/.config/vergence
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit
    vctl focus "$(vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    vctl key ctrl+, >/dev/null
    wait_for 10 win_up "Edit Settings"
    p=$(vctl windows | grep '"Edit Settings"' | head -1 | cut -d' ' -f1)
    n=$(vctl tree "$p" | sed -n 's/^ *#\([0-9]*\) switch "Wrap lines".*/\1/p' | head -1)
    check "$(yes_if "[ -n '$p' ] && [ -n '$n' ]")" "Edit's settings window, with its Wrap lines switch"
    # The folder made read-only only now: the session wrote what it needed.
    # Given back at the end whatever happens: later scenarios share this home.
    chmod 0555 "$cfgdir"
    [ -n "$n" ] && vctl act "$p" "$n" press >/dev/null
    sleep 1
    app_tree vergence-edit > "$OUT/edit.tree.txt"
    chmod 0755 "$cfgdir"
    check "$(yes_if "grep -q 'Not done' '$OUT/edit.tree.txt' && grep -q 'Not kept' '$OUT/edit.tree.txt'")" "the settings window says the change was not kept, and why"
    check "$(yes_if "responds vergence-edit")" "Edit keeps answering"
}
