# Close-Up milestone 1, step 1: one window, a set of pictures and a place
# in it, pictures only. A picture opened stands for its folder: the status
# line says which of how many, Right and Left go through them and around
# the ends. Started again with another picture, the window there is shows
# it. Started with two pictures, those two are the set, not their folder;
# with a folder, the pictures in it. A picture turned and stepped away from
# asks about its edits first. A text file given to it goes to Text Editor
# and the window stays as it was; with nothing but a text file and no
# window yet, it opens none.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/pictures
    rm -rf "$d"
    mkdir -p "$d/more"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/a.jpg"
    cp "$ROOT/docs/screenshots/overview.jpg" "$d/b.jpg"
    cp "$ROOT/docs/screenshots/reader.jpg" "$d/c.jpg"
    cp "$ROOT/docs/screenshots/dark-tint.jpg" "$d/more/z.jpg"
    printf 'Rack notes\n' > "$d/notes.txt"
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    closeups() { vctl windows | grep -c '"vergence-closeup"'; }
    # tree: the part of `vctl tree` for Close-Up's own window (not a dialog of its).
    tree() { vctl tree | awk '/^window / { on = index($0, "vergence-closeup") > 0 && index($0, "Save changes") == 0 } on'; }
    # shows <name> <place>: the window shows that picture at that place of
    # the set ("2 of 3"), within eight seconds.
    shows() {
        i=0
        while [ $i -lt 80 ]; do
            t=$(tree)
            echo "$t" | grep -q "label \"$1\"" && echo "$t" | grep -q "label \"$2\"" && return 0
            sleep 0.1; i=$((i + 1))
        done
        return 1
    }
    key() { vctl focus "$(win_index vergence-closeup)" >/dev/null; vctl key "$1" >/dev/null; }

    vctl spawn "$run $TARGET/vergence-closeup $d/a.jpg" >/dev/null
    check "$(yes_if "shows a.jpg '1 of 3'")" "a picture opened stands for its folder: a.jpg, 1 of 3"
    tree > "$OUT/tree-first.txt"
    key Right
    check "$(yes_if "shows b.jpg '2 of 3'")" "Right: the next picture of the folder"
    key Right; shows c.jpg '3 of 3'; key Right
    check "$(yes_if "shows a.jpg '1 of 3'")" "and around the end to the first"
    key Left
    check "$(yes_if "shows c.jpg '3 of 3'")" "Left: around the start to the last"

    # Started again: the window there is shows it.
    vctl spawn "$run $TARGET/vergence-closeup $d/b.jpg" >/dev/null
    check "$(yes_if "shows b.jpg '2 of 3' && [ \$(closeups) = 1 ]")" "started again with a picture: the one window shows it ($(closeups) window)"

    # Two pictures: they are the set, not their folders.
    vctl spawn "$run $TARGET/vergence-closeup $d/c.jpg $d/more/z.jpg" >/dev/null
    check "$(yes_if "shows c.jpg '1 of 2' && [ \$(closeups) = 1 ]")" "two pictures opened together are the set: c.jpg, 1 of 2"
    key Right
    check "$(yes_if "shows z.jpg '2 of 2'")" "Right: the other of the two"

    # A folder: the pictures in it.
    vctl spawn "$run $TARGET/vergence-closeup $d" >/dev/null
    check "$(yes_if "shows a.jpg '1 of 3' && [ \$(closeups) = 1 ]")" "a folder opened: its pictures, from the first"

    # Edits are asked about before the picture is left.
    key r; sleep 0.5; key Right; sleep 1.5
    check "$(yes_if "vctl windows | grep -q '\"Save changes?\"' && shows a.jpg '1 of 3'")" "a picture turned, then Right: it asks about the edits and stays"
    q=$(vctl windows | grep '"Save changes?"' | head -1 | cut -d' ' -f1)
    n=$(vctl find "* > button:Don't save" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$q" "$n" press >/dev/null
    check "$(yes_if "shows b.jpg '2 of 3' && ! vctl windows | grep -q '\"Save changes?\"'")" "Don't save: the step is taken"
    key Left
    check "$(yes_if "shows a.jpg '1 of 3' && ! tree | grep -q 'button \"Save'")" "back on it, the picture is as its file has it (nothing to save)"

    # Pictures only: text goes to Text Editor, the window as it was.
    vctl spawn "$run $TARGET/vergence-closeup $d/notes.txt" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "vctl windows | grep -q '\"vergence-edit\"'")" "a text file given to Close-Up opens in Text Editor"
    check "$(yes_if "shows a.jpg '1 of 3' && [ \$(closeups) = 1 ]")" "and Close-Up's window stays as it was"
    picture a.jpg closeup >/dev/null

    # With no window yet and nothing but text: none is opened.
    key ctrl+w
    i=0; while [ "$(closeups)" != 0 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ \$(closeups) = 0 ]")" "Ctrl+W closes the window"
    vctl spawn "$run $TARGET/vergence-closeup $d/notes.txt" >/dev/null; sleep 3
    check "$(yes_if "[ \$(closeups) = 0 ]")" "started with only a text file: no Close-Up window"
}
