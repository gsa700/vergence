# Recording milestone 2, step 3: where the helper's encoder takes buffers
# from the graphics chip, the pictures go to it in a ring of buffers in
# graphics memory, copied there on the GPU: nothing read back and nothing
# copied by the processor on the server's thread. `vctl record` says which
# way they go ("the pictures through graphics memory", or "shared memory"
# and why not the other). Through the ring: well under a millisecond each
# on the server's thread, and the file shows the screen (a picture decoded
# from it has the window, not black or scrambled: the buffers' layout was
# understood). Without GStreamer's encoders: skipped. Pictures: frame.png.
scenario() {
    headless "2560x1440 531x299@60" || { check 0 "headless session"; return; }
    sleep 2
    rm -rf "$HEADLESS_HOME/Videos"
    pattern Moving --rich --size 900 600 >/dev/null || { check 0 "the test pattern"; return; }
    vctl record start screen MEM-1 >/dev/null
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 30 ]; do sleep 0.2; j=$((j + 1)); done
    if vctl record | grep -q "failed: this system has no"; then
        echo "  .. no encoder here: skipped"
        return
    fi
    sleep 0.5
    wi=$(win_index Moving)
    end=$(( $(date +%s) + 3 )); i=0
    while [ "$(date +%s)" -lt $end ]; do
        i=$((i + 1))
        if [ $((i % 2)) = 0 ]; then vctl move "$wi" 100 100 >/dev/null; else vctl move "$wi" 1200 600 >/dev/null; fi
        [ $((i % 40)) = 0 ] && vctl record | head -1 >> "$OUT/status.txt"
    done
    status=$(tail -1 "$OUT/status.txt")
    way=$(echo "$status" | sed -nE 's/.*the pictures through ([^,]*(\([^)]*\))?).*/\1/p')
    echo "  .. through $way"
    check "$(yes_if "[ -n '$way' ]")" "vctl record says which way the pictures go"
    vctl record stop >/dev/null
    j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    file=$(find "$HEADLESS_HOME/Videos" -name '*.mp4' -o -name '*.webm' | head -1)
    check "$(yes_if "[ -s '$file' ]")" "the file is kept"
    case "$way" in
    "graphics memory")
        ms=$(echo "$status" | sed -nE 's/.*\(([0-9.]+) ms each.*/\1/p')
        check "$(yes_if "awk 'BEGIN { exit !(${ms:-99} < 1.0) }'")" "through the ring: under a millisecond a picture on the server's thread (${ms:-?} ms)"
        # A picture from the middle of the file: the window's magenta frame
        # in it (a scrambled or black picture has none).
        gst-launch-1.0 -q filesrc location="$file" ! decodebin ! videoconvert ! videoscale ! \
            video/x-raw,format=RGB,width=640,height=360 ! videorate ! video/x-raw,framerate=1/1 ! \
            pngenc ! multifilesink location="$OUT/frame-%d.png" >/dev/null 2>&1
        cp "$OUT/frame-1.png" "$OUT/frame.png" 2>/dev/null
        gst-launch-1.0 -q filesrc location="$file" ! decodebin ! videoconvert ! videoscale ! \
            video/x-raw,format=RGB,width=640,height=360 ! videorate ! video/x-raw,framerate=1/1 ! \
            filesink location="$OUT/frames.rgb" >/dev/null 2>&1
        magenta=$(python3 -I -c '
import sys
d = open(sys.argv[1], "rb").read()
print(sum(1 for i in range(0, len(d) - 2, 3) if d[i] > 150 and d[i + 1] < 90 and d[i + 2] > 150))
' "$OUT/frames.rgb" 2>/dev/null)
        check "$(yes_if "[ '${magenta:-0}' -gt 200 ]")" "the file shows the screen: the window's frame in it (${magenta:-0} magenta pixels)"
        ;;
    "shared memory ("*)
        check 1 "shared memory, said why: ${way#shared memory }"
        ;;
    *)
        check 0 "a way with no reason ($way)"
        ;;
    esac
}
