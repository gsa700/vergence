# Edit and a copy of unsaved work that cannot be read at the next start: the
# window says which document's it was and where the copy is now, until that is
# dismissed, and the copy stays there.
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
    state=$HEADLESS_HOME/.local/state/vergence/edit
    d=$OUT/documents
    rm -rf "$d" "$state"; mkdir -p "$d"
    echo "first words" > "$d/notes.txt"
    vctl spawn "$TARGET/vergence-edit $d/notes.txt" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    vctl focus "$(app_index vergence-edit)" >/dev/null; sleep 0.3
    vctl type "mine-" >/dev/null; sleep 2.5
    f=$(grep -l mine- "$state"/text-* 2>/dev/null | head -1)
    check "$(yes_if "[ -n '$f' ]")" "the change is kept"
    kill -9 $(spgrep -x vergence-edit); wait_for 5 not win_up vergence-edit
    printf 'mine-\377 damaged' > "$f"
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    told() { says vergence-edit 'The unsaved changes in “notes.txt” could not be read back'; }
    aside=$state/unread-1-$(basename "$f")
    check "$(yes_if "told")" "the window says what could not be read"
    check "$(yes_if "says vergence-edit 'unread-1-text-'")" "and where it is"
    check "$(yes_if "grep -aq damaged '$aside'")" "it is there"
    shot MEM-1 unread >/dev/null
    scheme dark; shot MEM-1 unread-dark >/dev/null
    w=$(app_index vergence-edit)
    n=$(vctl tree "$w" | sed -n 's/^[> ]*#\([0-9]*\) button "OK".*/\1/p' | head -1)
    vctl act "$w" "$n" press >/dev/null
    check "$(yes_if "wait_for 5 not told")" "dismissed, it goes"
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl type "again-" >/dev/null; sleep 2.5
    check "$(yes_if "grep -aq damaged '$aside'")" "and what was put aside stays"
    kill -9 $(spgrep -x vergence-edit); wait_for 5 not win_up vergence-edit

    # A copy with no list to say whose it is (ended before the first one).
    scheme light
    rm -rf "$state"; mkdir -p "$state"; echo "no list yet" > "$state/text-1-0"
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1.5
    check "$(yes_if "says vergence-edit 'Unsaved work from last time could not be brought back'")" "a copy no list names is said as well"
    check "$(yes_if "grep -q 'no list yet' '$state/unread-1-text-1-0'")" "and is there"
    shot MEM-1 unread-no-list >/dev/null
    kill -9 $(spgrep -x vergence-edit)
    printf '%s\n' "$before" > "$HEADLESS_HOME/.config/vergence/desktop.toml"
}
