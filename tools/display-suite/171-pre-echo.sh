# Perception milestone 1, step 7: no pre-echo. Moving through pictures in
# Close-Up (next, previous) and pages in Reader (Page Down, Page Up), no
# picture of the window is blank or half-drawn between two whole ones (a
# flash), and nothing already shown moves with nothing to answer (a shift).
# Read from the toolkit's frame log (VERGENCE_FRAME_LOG, vergence-ui
# framelog.rs) by preecho.py; only pictures after the app has settled
# count (its first ones are a start, not a change).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    pe=$ROOT/tools/display-suite/preecho.py
    python3 -I "$pe" --self-test >/dev/null || { check 0 "preecho.py's own test"; return; }
    now() { date +%s%3N; }
    judge() { # judge <log> <what>
        python3 -I "$pe" "$1" --after "$t0" > "$OUT/$2.preecho.txt" 2>&1
        found=$?
        check "$(yes_if "[ $found = 0 ]")" "$2: no flash and no shift ($(tail -1 "$OUT/$2.preecho.txt"))"
        [ $found = 0 ] || sed 's/^/       /' "$OUT/$2.preecho.txt" | head -6
    }

    # Close-Up: four pictures of different sizes, next and previous.
    d=$OUT/pictures; rm -rf "$d"; mkdir -p "$d"
    for p in desktop overview reader dark-tint; do cp "$ROOT/docs/screenshots/$p.jpg" "$d/$p.jpg"; done
    # And a large photo with no smaller picture of its own in it (noise, slow
    # to decode, as a camera's would be, about half a second), between them
    # by name: what Close-Up shows while it decodes is part of the check.
    python3 -I - "$TARGET/vergence-decode" "$d/e-large.jpg" <<'PY'
import os, struct, subprocess, sys
helper, out = sys.argv[1], sys.argv[2]
w, h = 7200, 4800
row = os.urandom(w * 4)
rows = b"".join(row[(y * 4 * 37) % len(row):] + row[:(y * 4 * 37) % len(row)] for y in range(h))
raw = b"VDEC1" + struct.pack("<III", w, h, 1) + struct.pack("<I", 0) + rows
open(out, "wb").write(subprocess.run([helper, "--jpeg=85"], input=raw, capture_output=True, check=True).stdout)
PY
    vctl spawn "env VERGENCE_FRAME_LOG=$OUT/closeup.log $TARGET/vergence-closeup $d/dark-tint.jpg" >/dev/null
    wait_for 10 win_up vergence-closeup; sleep 2
    vctl focus "$(vctl windows | grep '"vergence-closeup"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    t0=$(now)
    for k in Right Right Right Right Right Right Left Left Left; do vctl key $k >/dev/null; sleep 1; done
    judge "$OUT/closeup.log" "Close-Up, next and previous"
    pid=$(vctl windows | grep '"vergence-closeup"' | head -1 | sed -nE 's/.* pid ([0-9]+).*/\1/p')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    sleep 0.5

    # Reader: the whitepaper, page by page down and back.
    rm -f "$HEADLESS_HOME/.local/state/vergence/reader-places" "$HEADLESS_HOME/.local/state/vergence/reader-session"
    cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$OUT/paper.pdf"
    vctl spawn "env VERGENCE_FRAME_LOG=$OUT/reader.log $TARGET/vergence-reader $OUT/paper.pdf" >/dev/null
    wait_for 10 win_up vergence-reader; sleep 3
    vctl focus "$(vctl windows | grep '"vergence-reader"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    t0=$(now)
    for k in Page_Down Page_Down Page_Down Page_Down Page_Down Page_Down Page_Down Page_Down Page_Up Page_Up Page_Up Page_Up; do vctl key $k >/dev/null; sleep 0.6; done
    sleep 1
    judge "$OUT/reader.log" "Reader, page by page"
    pid=$(vctl windows | grep '"vergence-reader"' | head -1 | sed -nE 's/.* pid ([0-9]+).*/\1/p')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
