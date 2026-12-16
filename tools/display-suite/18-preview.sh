# Preview milestone 1, step 7: Space's preview is a window of its own over
# FileView's, shaped for what it shows. A text
# file opens it tall, in the fixed-width font; the arrow keys, pressed in the
# preview, move FileView's selection and the preview follows; a picture
# (the suite's own shot of the screen, 16:9) opens it at its proportions; a
# PDF's page (300 x 200 points) beside the thumbnail strip opens it wide;
# a FLAC (Hymie's helper) opens it with its title, cover and waveform; a
# WAV with its album's Cover.png beside it plays at once (a paced, silent
# output), its waveform drawn whole while it plays; Escape closes it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/files-session"
    mkdir -p "$home/.config/vergence"
    printf '[files]\n' > "$home/.config/vergence/desktop.toml"
    d=$OUT/peek
    rm -rf "$d"
    mkdir -p "$d"
    i=1; while [ $i -le 40 ]; do echo "line $i of a text file shown whole in the preview"; i=$((i + 1)); done > "$d/notes.txt"
    printf 'second text file\n' > "$d/second.txt"
    printf '%%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R>>endobj\n4 0 obj<</Length 27>>stream\n0 0 1 rg 20 20 260 160 re f\nendstream endobj\ntrailer<</Root 1 0 R>>\n%%%%EOF\n' > "$d/page.pdf"
    cp "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$d/tone.flac"
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$d/paper.pdf"
    # Ten seconds of silence as a WAV (8 kHz mono 16-bit), its album's cover
    # beside it as Cover.png (any case, as AlbumWall finds it).
    { printf 'RIFF\044\161\002\000WAVEfmt \020\000\000\000\001\000\001\000\100\037\000\000\200\076\000\000\002\000\020\000data\000\161\002\000'; head -c 160000 /dev/zero; } > "$d/long.wav"
    shot MEM-1 empty >/dev/null
    cp "$SHOTS/MEM-1.png" "$d/screen.png"
    vctl spawn "env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-files $d" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-files"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    # size <title>: the preview window's "width height", or nothing.
    size() { vctl windows | grep "\"$1\" \"vergence-files\"" | grep 'kind=Dialog' | sed -n 's/.*width: \([0-9]*\), height: \([0-9]*\) }).*/\1 \2/p' | head -1; }
    # treeof <title>: the part of `vctl tree` (every native window's tree,
    # one after another) for the window with that title.
    treeof() { vctl tree | awk -v t="\"$1\"" '/^window / { on = index($0, t) > 0 } on'; }
    # unpeek: the preview given the keyboard and Escape, until it is gone
    # (a step's own close; the keys go to the window with the keyboard).
    unpeek() {
        i=0
        while q=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1) && [ -n "$q" ] && [ $i -lt 5 ]; do
            vctl focus "$q" >/dev/null; vctl key Escape >/dev/null; sleep 1; i=$((i + 1))
        done
    }
    # row <name>: the folder's row of that name, never the sidebar's Recent
    # entry of the same name (an earlier scenario in this session may have
    # opened a notes.txt; pressing that one opens it in Edit).
    row() { vctl tree "$w" | awk -v n="button \"$1\"" '/scroll area "Folder"/ { f = 1 } f && index($0, n) { print; exit }' | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    pick() { # pick <name>: a row clicked, FileView given the keyboard, Space
        n=$(row "$1")
        vctl act "$w" "$n" press >/dev/null; sleep 0.4
        vctl focus "$w" >/dev/null; vctl key space >/dev/null
        # Until the preview's window is there (seconds, in a busy suite), then
        # a moment for it to take its shape.
        i=0; while ! vctl windows | grep 'kind=Dialog' | grep -q '"vergence-files"' && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 1
    }
    pick notes.txt
    s=$(size notes.txt)
    check "$(yes_if "[ -n '$s' ] && [ \$(echo $s | cut -d' ' -f2) -gt 400 ]")" "a text file: a preview window of its own, tall for 40 lines ($s)"
    shot MEM-1 text >/dev/null
    # The preview has the keyboard: Down moves FileView's selection, the preview follows.
    p=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    vctl focus "$p" >/dev/null; vctl key Down >/dev/null
    followed() { [ -n "$(size second.txt)" ] && [ -z "$(size notes.txt)" ]; }
    check "$(yes_if "wait_for 5 followed")" "Down in the preview: FileView's next file shown in it"
    vctl key Escape >/dev/null; sleep 1
    check "$(yes_if "! vctl windows | grep 'kind=Dialog' | grep -q '\"vergence-files\"'")" "Escape closes the preview"
    pick screen.png
    s=$(size screen.png)
    check "$(yes_if "[ -n '$s' ] && near \$(echo $s | awk '{ print \$1 / \$2 }') 1.778 0.08")" "a picture: the window at its proportions, 16:9 ($s)"
    shot MEM-1 picture >/dev/null
    unpeek
    pick page.pdf
    s=$(size page.pdf)
    check "$(yes_if "[ -n '$s' ] && [ \$(echo $s | awk '{ print (\$1 > 1.4 * \$2) }') = 1 ]")" "a PDF: its page beside the thumbnails, a wide window for a wide page ($s)"
    check "$(yes_if "vctl tree \$(vctl windows | grep 'kind=Dialog' | grep '\"vergence-files\"' | head -1 | cut -d' ' -f1) | grep -c 'button \"Page [0-9]*\"' | grep -qx 1")" "the page's one thumbnail in the strip"
    shot MEM-1 pdf >/dev/null
    unpeek
    # Many pages: the strip scrolls, and its scroll bar (widened, 11 and
    # an inset of 2 each side) covers no thumbnail.
    pick paper.pdf
    sleep 1.5
    vctl tree "$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)" > "$OUT/tree-paper.txt"
    strip_r=$(sed -nE 's/.*scroll area "Thumbnails".* at (-?[0-9.]+),-?[0-9.]+ ([0-9.]+)x[0-9.]+.*/\1 \2/p' "$OUT/tree-paper.txt" | awk '{ print $1 + $2 }' | head -1)
    thumb_r=$(sed -nE 's/.*button "Page [0-9]+" at (-?[0-9.]+),-?[0-9.]+ ([0-9.]+)x[0-9.]+.*/\1 \2/p' "$OUT/tree-paper.txt" | awk '{ r = $1 + $2; if (r > m) m = r } END { print m }')
    check "$(yes_if "[ -n '$strip_r' ] && [ -n '$thumb_r' ] && awk 'BEGIN { exit !($thumb_r <= $strip_r - 15) }'")" "many pages: every thumbnail ends clear of the strip's scroll bar (thumbnails to $thumb_r, strip to $strip_r)"
    shot MEM-1 pdf-pages >/dev/null
    unpeek
    pick tone.flac
    s=$(size tone.flac)
    p=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    echo "  (the preview is window $p)"
    # Its tags and waveform are read after the window opens.
    tagged() { treeof tone.flac | grep -q 'label "Test Tone"' && treeof tone.flac | grep -q 'Waveform'; }
    wait_for 5 tagged
    treeof tone.flac > "$OUT/sound-tree.txt"
    check "$(yes_if "[ -n '$s' ] && grep -q 'label \"Test Tone\"' '$OUT/sound-tree.txt' && grep -q 'Vergence' '$OUT/sound-tree.txt' && grep -q 'Waveform' '$OUT/sound-tree.txt' && grep -qE 'button \"(Play|Pause)\"' '$OUT/sound-tree.txt'")" "a FLAC: its title and artist, the waveform and Play (Pause while it plays, as it does on opening) ($s)"
    check "$(yes_if "grep -q '0:01 · 44.1 kHz · 16-bit · stereo' '$OUT/sound-tree.txt'")" "its length, rate, depth and channels"
    shot MEM-1 sound >/dev/null
    check "$(yes_if "grep -q 'Cover art' '$OUT/sound-tree.txt' && grep -q 'drawing \"Waveform\"' '$OUT/sound-tree.txt'")" "its cover from the file, its waveform whole"
    unpeek
    cp "$d/screen.png" "$d/Cover.png"
    # The folder changed: FileView lists it again (new rows); pick once it has.
    i=0; while ! vctl tree "$w" | grep -q 'button "Cover.png"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; sleep 0.3
    pick long.wav
    p=$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)
    playing() { treeof long.wav | grep -q 'button "Pause"'; }
    wait_for 5 playing
    treeof long.wav > "$OUT/long-tree.txt"
    check "$(yes_if "grep -q 'button \"Pause\"' '$OUT/long-tree.txt'")" "a sound plays as soon as its preview opens (paced, silent output)"
    check "$(yes_if "grep -q 'drawing \"Waveform\"' '$OUT/long-tree.txt'")" "its waveform drawn whole while it plays"
    check "$(yes_if "grep -q 'Cover art' '$OUT/long-tree.txt'")" "the album's Cover.png beside it as its cover"
    shot MEM-1 playing >/dev/null
    unpeek
}
