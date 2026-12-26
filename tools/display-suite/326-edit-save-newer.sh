# Edit and a file another program changed: Save asks before it puts its text
# over the newer file. Escape and Return are the safe answer, nothing written;
# Save as… asks for another name; Save anyway saves. At a logout, Save asks
# the same before the logout goes on.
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
    log=$HEADLESS/server.log
    d=$OUT/documents
    rm -rf "$d"; mkdir -p "$d"
    f=$d/notes.txt
    echo "first words" > "$f"
    vctl spawn "$TARGET/vergence-edit $f" >/dev/null
    wait_for 10 win_up vergence-edit; sleep 1
    main() { vctl windows | grep '"vergence-edit"' | grep 'kind=Normal' | head -1 | cut -d' ' -f1; }
    asks() { vctl windows | grep -q '"Save over the newer'; }
    question() { vctl windows | grep "\"$1" | head -1 | cut -d' ' -f1; }
    key() { vctl focus "$1" >/dev/null; sleep 0.3; vctl key "$2" >/dev/null; }
    press() { # press <question's title> <button>
        n=$(vctl tree "$(question "$1")" | sed -n "s/^[> ]*#\\([0-9]*\\) button \"$2\".*/\\1/p" | head -1)
        vctl act "$(question "$1")" "$n" press >/dev/null
    }
    names() { vctl windows | grep -q '"Save as"'; }
    is() { [ "$(cat "$f")" = "$1" ]; }

    vctl focus "$(main)" >/dev/null; sleep 0.3
    vctl type "mine-" >/dev/null; sleep 0.3
    echo "newer, from elsewhere" > "$f"
    key "$(main)" ctrl+s
    check "$(yes_if "wait_for 5 asks")" "Ctrl+S over a newer file asks"
    sleep 0.5
    vctl tree "$(question 'Save over')" > "$OUT/question.tree.txt"
    shot MEM-1 save-newer >/dev/null
    check "$(yes_if "grep -q 'button \"Save anyway\"' '$OUT/question.tree.txt' && grep -q 'button \"Save as…\"' '$OUT/question.tree.txt' && grep -q 'button \"Cancel\"' '$OUT/question.tree.txt'")" "with three answers"
    # The window is 150 high whatever it says.
    check "$(yes_if "sed -n 's/.*button \"Cancel\" at [0-9]*,\([0-9]*\) [0-9]*x\([0-9]*\).*/\1 \2/p' '$OUT/question.tree.txt' | awk '{ n++; if (\$1 + \$2 > 150) bad = 1 } END { exit !(n && !bad) }'")" "its buttons are whole in its window"
    key "$(question 'Save over')" Escape
    check "$(yes_if "wait_for 5 not asks && is 'newer, from elsewhere'")" "Escape: the newer file as it was"
    check "$(yes_if "wait_for 5 says vergence-edit 'changed on disk'")" "and the window says it changed on disk"
    scheme dark
    key "$(main)" ctrl+s; wait_for 5 asks; sleep 0.5
    shot MEM-1 save-newer-dark >/dev/null
    key "$(question 'Save over')" Return
    check "$(yes_if "wait_for 5 not asks && is 'newer, from elsewhere'")" "Return: the same"
    key "$(main)" ctrl+s; wait_for 5 asks; sleep 0.5
    press 'Save over' 'Save as…'
    check "$(yes_if "wait_for 5 names")" "Save as… asks for another name"
    sleep 0.5; key "$(question 'Save as')" Escape; sleep 1
    key "$(main)" ctrl+s; wait_for 5 asks; sleep 0.5
    press 'Save over' 'Save anyway'
    check "$(yes_if "wait_for 5 is 'mine-first words'")" "Save anyway: saved ($(cat "$f"))"

    # At a logout.
    vctl focus "$(main)" >/dev/null; sleep 0.3
    vctl type "last-" >/dev/null; sleep 0.3
    echo "newer again" > "$f"
    vctl action session.exit >/dev/null; sleep 0.5
    vctl key Return >/dev/null
    wait_for 5 eval "vctl windows | grep -q '\"Save changes'"; sleep 0.3
    press 'Save changes' Save
    check "$(yes_if "wait_for 5 asks && is 'newer again'")" "a logout's Save asks too"
    press 'Save over' 'Save anyway'
    i=0; while vctl windows >/dev/null 2>&1 && [ $i -lt 60 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "grep -q 'exit: every app closed' '$log' && is 'mine-last-first words'")" "answered, it is saved and the logout goes on ($(cat "$f"))"
    printf '%s\n' "$before" > "$HEADLESS_HOME/.config/vergence/desktop.toml"
}
