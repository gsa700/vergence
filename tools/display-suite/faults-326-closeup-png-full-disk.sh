# Close-Up saving a turned PNG to a full disk: a picture small enough to be
# written in one last piece fails only as the file is finished. It must be
# said in the window all the same, the edit still there, no empty copy left.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    f=$FAULTS/full/small.png
    python3 -I - "$f" <<'EOF'
import struct, sys, zlib
w, h = 64, 40
rows = b"".join(b"\0" + b"".join(bytes((x * 3, y * 5, 90)) for x in range(w)) for y in range(h))
part = lambda k, b: struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b))
open(sys.argv[1], "wb").write(b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))
EOF
    sum=$(sha256sum < "$f")
    dd if=/dev/zero of="$FAULTS/full/filler" bs=4k 2>/dev/null
    vctl spawn "env PATH=$TARGET:/usr/bin:/bin $TARGET/vergence-closeup $f" >/dev/null
    wait_for 10 win_up vergence-closeup; sleep 1
    cu=$(app_index vergence-closeup)
    vctl focus "$cu" >/dev/null
    vctl key r >/dev/null; sleep 1
    copy() { app_tree vergence-closeup | sed -n 's/^ *#\([0-9]*\) button "Save a Copy" .*/\1/p' | head -1; }
    node=$(copy)
    check "$(yes_if "[ -n '$node' ]")" "turned: Save a Copy is offered"
    [ -n "$node" ] && vctl act "$cu" "$node" press >/dev/null
    sleep 2
    app_tree vergence-closeup > "$OUT/closeup.tree.txt"
    check "$(yes_if "says vergence-closeup 'could not be saved'")" "the failure is said in the window"
    check "$(yes_if "[ -n \"\$(copy)\" ]")" "the turn is still there to save"
    check "$(yes_if "[ \"\$(ls '$FAULTS/full')\" = \"\$(printf 'filler\nsmall.png')\" ]")" "no empty copy left: $(ls "$FAULTS/full" | tr '\n' ' ')"
    check "$(yes_if "[ \"\$(sha256sum < '$f')\" = '$sum' ]")" "the original is as it was"
}
