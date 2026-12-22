# Close-Up saves a picture's edits so that the original is replaced only
# where nothing is lost, and its button says which before it is pressed.
# A JPEG turned: Save turns it in its place by its orientation tag (the file
# itself, a few bytes longer at most, no copy made; decoded again it is
# turned). The same JPEG cropped: Save a Copy makes a JPEG beside it and
# shows that, the original as it was. A JPEG whose tag cannot be set (EXIF
# data without one), turned: Save a Copy too. A PNG turned or cropped: always
# a copy, the original untouched.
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
    check "$(yes_if "has 'Drag its edges or the part itself' && [ -n \"\$(node Crop)\" ]")" "crop mode begins with the middle half marked, and says what to do"
    # The tool again, the part untouched: crop mode off, nothing cropped.
    key c; sleep 0.5
    check "$(yes_if "[ -z \"\$(node Crop)\" ] && has 'label \"$h0 × $w0\"' && [ -z \"\$(node 'Save a Copy')\" ]")" "C again with the part untouched: crop mode off, the picture whole"
    key c; sleep 0.5
    # A drag from inside the part moves it whole: kept with Enter, it is
    # still half the picture each way (a new part from there would be a
    # sliver). Then undone by reading the file again.
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2 + 20)) $(($2 + $4 / 2 + 30)) >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.4
    picture photo.jpg closeup-crop-moved >/dev/null
    key Return; sleep 0.8
    check "$(yes_if "has 'label \"$((h0 / 2)) × $((w0 / 2))\"'")" "the part dragged from inside moved whole: Enter keeps half the picture each way"
    key ctrl+w; sleep 1
    q=$(vctl windows | grep '"Save changes?"' | head -1 | cut -d' ' -f1)
    n=$(vctl find "* > button:Don't save" | head -1 | sed -E 's/.*#([0-9]+).*/\\1/')
    vctl act "$q" "$n" press >/dev/null; sleep 1
    vctl spawn "$run $TARGET/vergence-closeup $d/photo.jpg" >/dev/null
    has "label \"$h0 × $w0\""; sleep 0.5
    set -- $(win_geo photo.jpg)
    key c; sleep 0.5
    picture photo.jpg closeup-crop-begun >/dev/null
    vctl pointer $(($1 + $3 / 2 - 120)) $(($2 + $4 / 2 - 120)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2 + 120)) $(($2 + $4 / 2 + 120)) >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.5
    picture photo.jpg closeup-crop-part >/dev/null
    check "$(yes_if "[ -n \"\$(node Crop)\" ] && has 'Enter crops'")" "a part dragged out: Crop is offered, and how to keep or let go"
    vctl act "$(cu)" "$(node Crop)" press >/dev/null; sleep 0.8
    check "$(yes_if "[ -n \"\$(node 'Save a Copy')\" ]")" "cropped: the button is Save a Copy"
    vctl act "$(cu)" "$(node 'Save a Copy')" press >/dev/null
    i=0; while [ ! -s "$d/photo (edited).jpg" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.8
    kind=$(head -c 3 "$d/photo (edited).jpg" 2>/dev/null | od -An -tx1 | tr -d ' ')
    check "$(yes_if "[ '$kind' = ffd8ff ] && [ \"\$(sha256sum < '$d/photo.jpg')\" = '$sum1' ]")" "a JPEG copy beside it, the original as it was"
    set -- $(dims "$d/photo (edited).jpg" 2>/dev/null) 0 0
    check "$(yes_if "[ $1 -gt 0 ] && [ $1 -lt $h0 ] && has 'label \"photo (edited).jpg\"'")" "the copy is the part kept ($1 × $2), and is what the window shows"
    check "$(yes_if "has 'label \"[12] of 2\"'")" "the copy has joined the set: two pictures now"
    picture "photo (edited).jpg" closeup-saved >/dev/null

    # A part dragged from its lower right corner up to the left, then the
    # bar's Crop tool pressed (C is its key): cropped all the same.
    set -- $(win_geo "photo (edited).jpg"); set -- "$@" $(dims "$d/photo (edited).jpg")
    key c; sleep 0.5
    vctl pointer $(($1 + $3 / 2 + 80)) $(($2 + $4 / 2 + 80)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2)) $(($2 + $4 / 2)) >/dev/null; sleep 0.2
    vctl pointer $(($1 + $3 / 2 - 80)) $(($2 + $4 / 2 - 80)) >/dev/null; sleep 0.2
    vctl release left >/dev/null; sleep 0.5
    key c; sleep 0.8
    check "$(yes_if "! tree | grep -q 'label \"$5 × $6\"' && [ -n \"\$(node 'Save a Copy')\" ] && [ -z \"\$(node Crop)\" ]")" "dragged up and to the left, then C: cropped (it was $5 × $6)"

    # A JPEG whose tag cannot be set: a turn is a copy too, and says so.
    sum2=$(sha256sum < "$d/other/tagless.jpg")
    vctl spawn "$run $TARGET/vergence-closeup $d/other/tagless.jpg" >/dev/null
    # The cropped copy was not saved: leaving it asks, in the button's words.
    i=0; while ! vctl windows | grep -q '"Save changes?"' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    q=$(vctl windows | grep '"Save changes?"' | head -1 | cut -d' ' -f1)
    check "$(yes_if "vctl tree | grep -q 'button \"Save a Copy\"' && vctl tree | grep -q 'Saved as a copy beside it'")" "leaving the unsaved crop asks, and says a copy would be made"
    n=$(vctl find "* > button:Don't save" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$q" "$n" press >/dev/null
    check "$(yes_if "has 'label \"tagless.jpg\"'")" "Don't save: the other picture is shown"
    sleep 0.5
    key r; sleep 1
    check "$(yes_if "[ -n \"\$(node 'Save a Copy')\" ] && [ -z \"\$(node Save)\" ]")" "EXIF data without an orientation, turned: the button is Save a Copy"
    vctl act "$(cu)" "$(node 'Save a Copy')" press >/dev/null
    i=0; while [ ! -s "$d/other/tagless (edited).jpg" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.5
    check "$(yes_if "[ -s '$d/other/tagless (edited).jpg' ] && [ \"\$(sha256sum < '$d/other/tagless.jpg')\" = '$sum2' ]")" "a copy beside it, the original untouched"

    # A PNG: a copy too, turned or cropped, since what is written again has
    # 8 bits a color and one frame. This one has 16 bits a color.
    mkdir -p "$d/png"
    python3 -I - "$d/png/deep.png" <<'EOF'
import struct, sys, zlib
w, h = 640, 400
rows = b"".join(b"\0" + b"".join(struct.pack(">HHH", x * 100, y * 160, 30001) for x in range(w)) for y in range(h))
part = lambda k, b: struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, 2, 0, 0, 0))
    + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))
EOF
    sum3=$(sha256sum < "$d/png/deep.png")
    vctl spawn "$run $TARGET/vergence-closeup $d/png/deep.png" >/dev/null
    check "$(yes_if "has 'label \"640 × 400\"'")" "a PNG with 16 bits a color opened"
    sleep 0.5
    key r; sleep 1
    check "$(yes_if "[ -n \"\$(node 'Save a Copy')\" ] && [ -z \"\$(node Save)\" ]")" "turned: the button is Save a Copy"
    key c; sleep 0.5; key Return; sleep 0.8
    vctl act "$(cu)" "$(node 'Save a Copy')" press >/dev/null
    i=0; while [ ! -s "$d/png/deep (edited).png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.5
    check "$(yes_if "[ \"\$(dims '$d/png/deep (edited).png')\" = '200 320' ]")" "turned and cropped: a copy beside it ($(dims "$d/png/deep (edited).png" 2>/dev/null))"
    check "$(yes_if "[ \"\$(sha256sum < '$d/png/deep.png')\" = '$sum3' ]")" "the PNG itself is as it was"
}
