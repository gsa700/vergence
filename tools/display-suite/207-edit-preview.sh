# Editor milestone 4, step 3: Edit's Markdown preview. A Markdown file
# opened, the preview turned on from the status line: drawn beside the
# text. Typed words show in it a moment later. Its links, followed the way
# an agent does (Choose): one to a heading moves the caret there, one to a
# file beside it opens that file, one to a web address asks first (and
# Cancel opens nothing). Kept across a restart. Then (step 4) a table, a
# task list, a picture beside the file (read in the decoder) and one from
# the web (never loaded), pictured.
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    cat > "$d/notes.md" <<'EOF'
# Preview notes

Links: [the other file](other.md), [the later section](#later-section)
and [the site](https://example.com/vergence).

- one
- two

## Later section

The end.
EOF
    printf '# Other\n\nAnother file.\n' > "$d/other.md"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    vctl spawn "$TARGET/vergence-edit $d/notes.md" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(app_index vergence-edit)
    id_of() { vctl tree | grep -F "$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'; }
    vctl tree > "$OUT/tree-off.txt"
    check "$(yes_if "grep -q 'button \"Markdown preview\"' '$OUT/tree-off.txt' && ! grep -q 'scroll area \"Preview\"' '$OUT/tree-off.txt'")" "a Markdown file: the status line offers the preview, off"
    vctl act "$w" "$(id_of 'button "Markdown preview"')" press >/dev/null; sleep 1
    vctl tree > "$OUT/tree-on.txt"
    check "$(yes_if "grep -q 'scroll area \"Preview\"' '$OUT/tree-on.txt' && grep -q 'heading \"Preview notes\" = \"level 1\"' '$OUT/tree-on.txt'")" "the preview is drawn beside the text"
    check "$(yes_if "grep -q 'Preview width' '$OUT/tree-on.txt'")" "with the divider between them"
    picture "notes.md" "preview" >/dev/null
    # Typed at the end: in the preview a moment later.
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl key ctrl+End >/dev/null; sleep 0.2
    vctl key Return >/dev/null; vctl key Return >/dev/null
    vctl type "typed words here" >/dev/null; sleep 1
    check "$(yes_if "vctl tree | grep -q 'text \"typed words here\"'")" "typing shows in the preview"
    links=$(id_of 'text "Links: the other file')
    vctl act "$w" "$links" choose "the later section" >/dev/null; sleep 1
    check "$(yes_if "vctl tree | grep -q 'Line 9, Column 1'")" "a link to a heading moves the caret to it"
    vctl act "$w" "$links" choose "the site" >/dev/null; sleep 1
    vctl tree > "$OUT/tree-ask.txt"
    check "$(yes_if "grep -q 'Open “https://example.com/vergence”' '$OUT/tree-ask.txt'")" "a web address is asked about first"
    picture "notes.md •" "ask" >/dev/null
    vctl act "$w" "$(id_of 'button "Cancel"')" press >/dev/null; sleep 0.5
    check "$(yes_if "! vctl tree | grep -q 'Open “https://example.com'")" "Cancel: not opened"
    vctl act "$w" "$links" choose "the other file" >/dev/null; sleep 1
    check "$(yes_if "vctl windows | grep -q '\"other.md'")" "a link to a file beside it opens that file"
    # Back to notes.md (saved, so the restart reads it from disk), kept, restarted.
    vctl key ctrl+Page_Up >/dev/null; sleep 0.3
    vctl key ctrl+s >/dev/null; sleep 2
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null; sleep 1
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-edit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    vctl tree > "$OUT/tree-again.txt"
    check "$(yes_if "grep -q 'scroll area \"Preview\"' '$OUT/tree-again.txt'")" "the preview is still on after a restart"
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null; sleep 1
    # Step 4: tables, task lists, pictures.
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/shot.jpg"
    cat > "$d/more.md" <<'EOF'
# More

| Part | Kind | Count |
|:-----|:----:|------:|
| reader | crate | 1 |
| *view* | toolkit | 2 |

- [x] parse it
- [ ] draw it

![a local picture](shot.jpg)

![a remote picture](https://example.com/logo.png)
EOF
    vctl spawn "$TARGET/vergence-edit $d/more.md" >/dev/null
    i=0; while ! vctl windows | grep -q '"more.md'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(app_index vergence-edit)
    vctl tree > "$OUT/tree-more.txt"
    if ! grep -q 'scroll area "Preview"' "$OUT/tree-more.txt"; then
        vctl act "$w" "$(id_of 'button "Markdown preview"')" press >/dev/null
    fi
    sleep 3
    vctl tree > "$OUT/tree-more.txt"
    check "$(yes_if "grep -q 'text \"Part\"' '$OUT/tree-more.txt' && grep -q 'text \"toolkit\"' '$OUT/tree-more.txt'")" "a table's cells"
    check "$(yes_if "grep -q 'drawing \"Done\"' '$OUT/tree-more.txt' && grep -q 'drawing \"Not done\"' '$OUT/tree-more.txt'")" "task boxes, ticked and not"
    check "$(yes_if "grep -q 'picture \"a local picture\"' '$OUT/tree-more.txt'")" "a picture beside the file is shown"
    check "$(yes_if "grep -q 'from the web: not loaded' '$OUT/tree-more.txt'")" "a picture from the web is not loaded, and says so"
    picture "more.md" "more" >/dev/null
    pid=$(vctl windows | grep '"vergence-edit"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    kill "$pid" 2>/dev/null
}
