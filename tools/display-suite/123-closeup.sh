# Close-Up milestone 1, step 1: one window, a set of pictures and a place
# in it, pictures only. A picture opened stands for its folder: the status
# line says which of how many, Right and Left go through them and around
# the ends. Started again with another picture, the window there is shows
# it. Started with two pictures, those two are the set, not their folder;
# with a folder, the pictures in it. A picture turned and stepped away from
# asks about its edits first. A text file given to it goes to Text Editor
# and the window stays as it was; with nothing but a text file and no
# window yet, it opens none. Closed by the person it keeps nothing; what a
# session's end kept (the pictures open, the one shown) comes back when it
# is started with nothing to show.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    state=$HOME/.cache/vergence-headless/home/.local/state/vergence/closeup-session
    rm -f "$state"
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
    check "$(yes_if "! tree | grep -q '\"Thumbnails\"'")" "a picture opened alone: no strip of thumbnails"
    # Its tools are its title bar's, drawn by the server, not a toolbar in the window.
    vctl bar "$(win_index a.jpg)" > "$OUT/bar.txt"
    check "$(yes_if "[ \$(grep -c '^tool ' '$OUT/bar.txt') = 12 ] && ! tree | grep -q 'button \"Zoom in\"'")" "the twelve tools are in the title bar, none in the window"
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
    # Opened as several, they have a strip of thumbnails along the foot:
    # the one shown marked, one pressed shown.
    thumb() { tree | sed -n "s/^ *#\\([0-9]*\\) button \"$1\" .*/\\1/p" | head -1; }
    check "$(yes_if "tree | grep -q '\"Thumbnails\"' && [ -n \"\$(thumb c.jpg)\" ] && [ -n \"\$(thumb z.jpg)\" ]")" "opened as several: a strip with a thumbnail of each"
    sleep 1.5
    picture c.jpg closeup-strip >/dev/null
    # The Thumbnails tool of the bar (the first of the three at its end) turns the strip off and on.
    press_thumbs() { set -- $(vctl bar "$(win_index c.jpg)" | awk '$1 == "tool" && $2 == 9 { printf "%d %d", $3 + $5 / 2, $4 + $6 / 2 }'); vctl pointer "$1" "$2" >/dev/null; sleep 0.2; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6; }
    press_thumbs
    off=$(yes_if "! tree | grep -q '\"Thumbnails\"'")
    press_thumbs
    check "$(yes_if "[ $off = 1 ] && tree | grep -q '\"Thumbnails\"'")" "the bar's Thumbnails tool: the strip goes ($off), and comes back"
    vctl act "$(win_index c.jpg)" "$(thumb z.jpg)" press >/dev/null
    check "$(yes_if "shows z.jpg '2 of 2'")" "a thumbnail pressed: that picture"
    key Left; shows c.jpg '1 of 2'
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

    # Arrows over the picture's sides come with the pointer and go once it
    # has rested, unless it rests on them.
    set -- $(win_geo a.jpg)
    node() { tree | sed -n "s/^ *#\\([0-9]*\\) button \"$1\" .*/\\1/p" | head -1; }
    check "$(yes_if "[ -z \"\$(node Next)\" ]")" "no arrows over the picture while the pointer is elsewhere"
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.8
    check "$(yes_if "[ -n \"\$(node Next)\" ] && [ -n \"\$(node Previous)\" ]")" "the pointer on the picture: an arrow at each side"
    picture a.jpg closeup-arrows >/dev/null
    shot MEM-1 closeup-window >/dev/null
    vctl act "$(win_index a.jpg)" "$(node Next)" press >/dev/null
    check "$(yes_if "shows b.jpg '2 of 3'")" "the arrow pressed: the next picture"
    sleep 4.2
    check "$(yes_if "[ -z \"\$(node Next)\" ]")" "the pointer at rest: the arrows go"
    vctl pointer $(($1 + $3 - 30)) $(($2 + $4 / 2)) >/dev/null; sleep 4.2
    check "$(yes_if "[ -n \"\$(node Next)\" ]")" "the pointer resting on an arrow: they stay"

    # F: the picture has the whole screen, alone; Escape: back in its window.
    key f; sleep 1.5
    check "$(yes_if "[ \"\$(win_geo b.jpg | cut -d' ' -f3,4)\" = '1920 1080' ] && ! tree | grep -q 'button \"Open…\"' && ! tree | grep -q 'label \"2 of 3\"'")" "F: the whole screen, the toolbar and the status line gone"
    # Nothing floats over the picture there: the tools are the bar's, left
    # out until the pointer is at the head of the screen.
    barred() { vctl bar "$(win_index b.jpg)" | grep -qx hidden && echo no || echo yes; }
    vctl pointer 960 500 >/dev/null; sleep 1.5
    away=$(barred)
    vctl pointer 960 10 >/dev/null; sleep 0.8
    check "$(yes_if "[ $away = no ] && [ \$(barred) = yes ] && vctl bar \$(win_index b.jpg) | grep -q '^tool 10 ' && ! tree | grep -q Zoom")" "the pointer at the head: the bar and its tools come back, nothing floats"
    shot MEM-1 closeup-whole-screen >/dev/null
    vctl pointer 960 500 >/dev/null; sleep 4.4
    check "$(yes_if "! tree | grep -q ' button '")" "the pointer at rest: the picture alone"
    shot MEM-1 closeup-whole-screen-alone >/dev/null
    key Right
    check "$(yes_if "i=0; while ! vctl windows | grep -q '\"c.jpg\"' && [ \$i -lt 50 ]; do sleep 0.1; i=\$((i + 1)); done; vctl windows | grep -q '\"c.jpg\"' && ! tree | grep -q ' button '")" "Right steps on there, and brings nothing over the picture"
    key Escape; sleep 1.5
    check "$(yes_if "[ \"\$(win_geo c.jpg | cut -d' ' -f3)\" = $3 ] && shows c.jpg '3 of 3'")" "Escape: back in its window"
    key Home
    check "$(yes_if "shows a.jpg '1 of 3'")" "Home: the first picture"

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

    # What a session's end kept comes back; a window the person closed kept nothing.
    check "$(yes_if "[ ! -s '$state' ]")" "closed by the person: nothing kept for the next start"
    mkdir -p "$(dirname "$state")"
    printf 'shown %s\nfile %s\nfile %s\n' "$d/more/z.jpg" "$d/c.jpg" "$d/more/z.jpg" > "$state"
    vctl spawn "$run $TARGET/vergence-closeup" >/dev/null
    check "$(yes_if "shows z.jpg '2 of 2'")" "started with nothing to show: the set a session's end kept, at its place"
}
