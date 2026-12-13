# Close-Up saves a picture's edits so that the original is replaced only
# where nothing is lost, and its button says which before it is pressed.
# A JPEG turned: Save turns it in its place by its orientation tag (the file
# itself, a few bytes longer at most, no copy made; decoded again it is
# turned). The same JPEG cropped: Save a Copy makes a JPEG beside it and
# shows that, the original as it was. A JPEG whose tag cannot be set (EXIF
# data without one), turned: Save a Copy too.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    d=$OUT/pictures
    rm -rf "$d"; mkdir -p "$d/other"
    helper=$TARGET/vergence-decode
    # A JPEG with no EXIF data, made of the helper's own encoder (through a
    # pipe: the helper may write no file); and one as a camera's app left it,
    # EXIF data without an orientation.
    "$helper" < "$ROOT/docs/screenshots/desktop.jpg" | "$helper" --jpeg=90 | cat > "$d/photo.jpg"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/other/tagless.jpg"
    size0=$(wc -c < "$d/photo.jpg")
    # dims <file>: its width and height as the decoder gives them.
    dims() { "$helper" < "$1" | od -An -tu4 -j5 -N8 | tr -s ' ' | sed 's/^ //'; }
    set -- $(dims "$d/photo.jpg"); w0=$1; h0=$2
    run="env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    tree() { vctl tree | awk '/^window / { on = index($0, "vergence-closeup") > 0 } on'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | sed -n "s/^ *#\\([0-9]*\\) button \"$1\" .*/\\1/p" | head -1; }
    # Close-Up's window, by its app (its title changes with the picture).
    cu() { vctl windows | grep '"vergence-closeup"' | head -1 | cut -d' ' -f1; }
    key() { vctl focus "$(cu)" >/dev/null; vctl key "$1" >/dev/null; }

    vctl spawn "$run $TARGET/vergence-closeup $d/photo.jpg" >/dev/null
    check "$(yes_if "has 'label \"$w0 × $h0\"'")" "a JPEG opened ($w0 × $h0)"

    # Turned: Save, in its place.
    key r; sleep 1
    check "$(yes_if "has 'label \"$h0 × $w0\"' && [ -n \"\$(node Save)\" ] && [ -z \"\$(node 'Save a Copy')\" ]")" "turned: the button is Save, not a copy"
    vctl act "$(cu)" "$(node Save)" press >/dev/null; sleep 1.5
    size1=$(wc -c < "$d/photo.jpg")
    check "$(yes_if "[ \$(ls '$d' | wc -l) = 2 ] && [ $size1 -gt $size0 ] && [ $size1 -le $((size0 + 36)) ]")" "saved in its place: no copy, the file $((size1 - size0)) bytes longer"
    check "$(yes_if "[ \"\$(dims '$d/photo.jpg')\" = '$h0 $w0' ]")" "read again, the file is turned ($(dims "$d/photo.jpg"))"
    check "$(yes_if "[ -z \"\$(node Save)\" ] && has 'label \"photo.jpg\"'")" "nothing left to save, the same file shown"
    sum1=$(sha256sum < "$d/photo.jpg")

    # Cropped: Save a Copy, a JPEG beside it.
    set -- $(win_geo photo.jpg)
    key c; sleep 0.5
    vctl pointer $(($1 + $3 / 2 - 120)) $(($2 + $4 / 2 - 120)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2 + 120)) $(($2 + $4 / 2 + 120)) >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.5
    check "$(yes_if "[ -n \"\$(node Crop)\" ]")" "a part dragged out: Crop is offered"
    vctl act "$(cu)" "$(node Crop)" press >/dev/null; sleep 0.8
    check "$(yes_if "[ -n \"\$(node 'Save a Copy')\" ]")" "cropped: the button is Save a Copy"
    vctl act "$(cu)" "$(node 'Save a Copy')" press >/dev/null
    i=0; while [ ! -s "$d/photo (edited).jpg" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.8
    kind=$(head -c 3 "$d/photo (edited).jpg" 2>/dev/null | od -An -tx1 | tr -d ' ')
    check "$(yes_if "[ '$kind' = ffd8ff ] && [ \"\$(sha256sum < '$d/photo.jpg')\" = '$sum1' ]")" "a JPEG copy beside it, the original as it was"
    set -- $(dims "$d/photo (edited).jpg" 2>/dev/null) 0 0
    check "$(yes_if "[ $1 -gt 0 ] && [ $1 -lt $h0 ] && has 'label \"photo (edited).jpg\"'")" "the copy is the part kept ($1 × $2), and is what the window shows"
    picture "photo (edited).jpg" closeup-saved >/dev/null

    # A JPEG whose tag cannot be set: a turn is a copy too, and says so.
    sum2=$(sha256sum < "$d/other/tagless.jpg")
    vctl spawn "$run $TARGET/vergence-closeup $d/other/tagless.jpg" >/dev/null
    has 'label "tagless.jpg"'; sleep 0.5
    key r; sleep 1
    check "$(yes_if "[ -n \"\$(node 'Save a Copy')\" ] && [ -z \"\$(node Save)\" ]")" "EXIF data without an orientation, turned: the button is Save a Copy"
    vctl act "$(cu)" "$(node 'Save a Copy')" press >/dev/null
    i=0; while [ ! -s "$d/other/tagless (edited).jpg" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.5
    check "$(yes_if "[ -s '$d/other/tagless (edited).jpg' ] && [ \"\$(sha256sum < '$d/other/tagless.jpg')\" = '$sum2' ]")" "a copy beside it, the original untouched"
}
