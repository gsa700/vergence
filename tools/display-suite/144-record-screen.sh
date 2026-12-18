# Recording milestone 1, step 2: the server records a screen or a part of it
# through the recording helper. The file goes to ~/Videos/Screen Recordings/
# <date>/, named with the helper's extension once it is whole; the dock has
# a tile while it runs (Stop on it); a still screen sends nothing; the
# recording stops by itself, its file kept, when the screen locks.
# Without GStreamer's encoders the helper says what is missing: skipped.
scenario() {
    headless "1280x800 300x188@60" || { check 0 "headless session"; return; }
    sleep 2
    vids=$HEADLESS_HOME/Videos/"Screen Recordings"
    rm -rf "$HEADLESS_HOME/Videos"
    out=$(vctl record start screen MEM-1)
    echo "  .. $out"
    if echo "$out" | grep -q "not installed"; then
        check 0 "the recording helper is built ($out)"
        return
    fi
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'MEM-1 1280x800'")" "a recording of the whole screen started"
    # The helper trial-encodes before it says Ready.
    j=0
    while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    status=$(vctl record)
    echo "  .. $status"
    if echo "$status" | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    check "$(yes_if "printf '%s\n' \"\$status\" | grep -q ' by '")" "the helper chose an encoder ($status)"
    vctl tiles > "$OUT/tiles.txt"
    check "$(yes_if "grep -q 'Recording the screen' '$OUT/tiles.txt'")" "the dock's tile says it records"
    check "$(yes_if "[ -z \"\$(vctl remote list)\" ] && ! grep -q 'viewing this computer' '$OUT/tiles.txt'")" "it is none of Remote's views"
    check "$(yes_if "ls \"\$vids\"/*/'Screen Recording '*.part >/dev/null 2>&1")" "the file is written beside its place, as .part"
    pattern Recorded || { check 0 "the test pattern"; return; }
    move Recorded 200 120
    sleep 0.6
    move Recorded 500 300
    sleep 1.5
    vctl tile-action recording stop >/dev/null
    j=0
    while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    done_line=$(vctl record)
    echo "  .. $done_line"
    check "$(yes_if "printf '%s\n' \"\$done_line\" | grep -q 'last: saved'")" "Stop on the tile: saved"
    file=$(ls "$vids"/*/'Screen Recording '*.mp4 "$vids"/*/'Screen Recording '*.webm 2>/dev/null | head -1)
    check "$(yes_if "[ -n '$file' ] && [ -s '$file' ] && ! ls \"\$vids\"/*/*.part >/dev/null 2>&1")" "named with its extension, nothing left as .part ($file)"
    check "$(yes_if "[ \"\$(stat -c %a '$file')\" = 600 ] && [ \"\$(stat -c %a \"\$(dirname '$file')\")\" = 700 ]")" "the file 0600, its folder 0700"
    check "$(yes_if "! vctl tiles | grep -q 'Recording the screen'")" "the tile gone"
    if command -v gst-discoverer-1.0 >/dev/null; then
        gst-discoverer-1.0 "$file" > "$OUT/discover.txt" 2>&1
        secs=$(sed -nE 's/^ *Duration: 0:00:0?([0-9]+)\..*/\1/p' "$OUT/discover.txt")
        check "$(yes_if "grep -qi 'width: 1280' '$OUT/discover.txt' && grep -qi 'height: 800' '$OUT/discover.txt' && [ '${secs:-0}' -ge 2 ]")" "a video of 1280x800, about as long as it ran (${secs:-?} s)"
        cp "$OUT/discover.txt" "$OUT/discover-screen.txt"
    fi
    # A part of the screen: its pixels, even sides.
    out=$(vctl record start area 101 51 401 301 sound=both)
    echo "  .. $out"
    check "$(yes_if "printf '%s\n' \"\$out\" | grep -q 'MEM-1 400x300'")" "a part of the screen, with even sides"
    j=0
    while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    check "$(yes_if "vctl record start screen MEM-1 | grep -q 'already recording'")" "one recording at a time"
    check "$(yes_if "! vctl record | grep -q 'without'")" "with sound (the helper's test tones)"
    move Recorded 150 80
    sleep 1
    # Locking stops it, the file kept; nothing of the lock goes in.
    vctl lock now >/dev/null
    j=0
    while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    locked=$(vctl record)
    echo "  .. $locked"
    check "$(yes_if "printf '%s\n' \"\$locked\" | grep -q 'last: saved.*stopped: the screen locked'")" "the lock stopped it, the file kept"
    check "$(yes_if "vctl record start screen MEM-1 | grep -q 'locked'")" "no recording starts while locked"
    vctl lock test-unlock >/dev/null
    if command -v gst-discoverer-1.0 >/dev/null; then
        part=$(ls -t "$vids"/*/'Screen Recording '*.mp4 "$vids"/*/'Screen Recording '*.webm 2>/dev/null | head -1)
        gst-discoverer-1.0 "$part" > "$OUT/discover-part.txt" 2>&1
        check "$(yes_if "grep -qi 'width: 400' '$OUT/discover-part.txt' && grep -qi 'audio' '$OUT/discover-part.txt'")" "the part: 400 wide, with its sound"
    fi
    n=$(ls "$vids"/*/ | grep -cE '\.(mp4|webm)$')
    check "$(yes_if "[ '$n' -eq 2 ]")" "two recordings saved ($n)"
}
