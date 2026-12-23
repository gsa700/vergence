# Marginal's columns and its close (marginal resume, steps 3 and 4): an
# album of three silent FLACs. The library list's divider, pulled 80 points
# to the right, moves with the pointer and its width is kept in the session
# file; the art column's, pulled 60 to the left, grows it. After a restart
# both come back as they were left (the page, now narrow, leaves Tags, Art
# and Lyrics out of its table so the titles keep their room), and the Lyrics tab's tracks divider is
# there too. An edit in Pending, then the window's Close: the toolkit's
# question "Discard 3 pending changes?"; Keep editing leaves the window and
# its Pending; Close again and Discard closes it, with nothing written.
# Only the scenario's own copies are touched.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$music" <<'PY' || { check 0 "the test library"; return; }
import os, struct, sys
out = sys.argv[1]
import struct, sys
def crc8(b):
    c = 0
    for x in b:
        c ^= x
        for _ in range(8):
            c = ((c << 1) ^ 0x07) & 0xFF if c & 0x80 else (c << 1) & 0xFF
    return c
def crc16(b):
    c = 0
    for x in b:
        c ^= x << 8
        for _ in range(8):
            c = ((c << 1) ^ 0x8005) & 0xFFFF if c & 0x8000 else (c << 1) & 0xFFFF
    return c
def utf8num(n):
    if n < 0x80: return bytes([n])
    if n < 0x800: return bytes([0xC0 | n >> 6, 0x80 | n & 0x3F])
    return bytes([0xE0 | n >> 12, 0x80 | (n >> 6) & 0x3F, 0x80 | n & 0x3F])
def silent(seconds, rate=44100, block=4096):
    total = int(seconds * rate)
    frames = b""
    n = 0; left = total
    while left > 0:
        size = min(block, left)
        if size == block:
            hdr = bytes([0xFF, 0xF8, 0xC9, 0x08]) + utf8num(n)
        else:  # the last, shorter: its size in 16 bits after the number
            hdr = bytes([0xFF, 0xF8, 0x79, 0x08]) + utf8num(n) + struct.pack(">H", size - 1)
        hdr += bytes([crc8(hdr)])
        f = hdr + b"\x00\x00\x00"  # a constant subframe of 0
        frames += f + struct.pack(">H", crc16(f))
        n += 1; left -= size
    v = (rate << 44) | (0 << 41) | (15 << 36) | total
    info = struct.pack(">HH", block, block) + b"\0\0\0" + b"\0\0\0" + v.to_bytes(8, "big") + bytes(16)
    return info, frames
info, frames = silent(12)
def flac(tags):
    v = b"suite"
    body = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); body += struct.pack("<I", len(e)) + e
    o = b"fLaC"
    for i, (t, b) in enumerate([(0, info), (4, body), (1, bytes(4096))]):
        o += bytes([t | (0x80 if i == 2 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + frames
folder = os.path.join(out, "Lark Choir", "2001 - Sung Lines")
os.makedirs(folder)
for n, title in enumerate(["Morning", "Noon", "Night"], 1):
    tags = [("ARTIST", "Lark Choir"), ("ALBUMARTIST", "Lark Choir"), ("ALBUM", "Sung Lines"), ("TITLE", title),
            ("TRACKNUMBER", n), ("DATE", 2001)]
    if n == 1:
        tags.append(("LYRICS", "First line here\nSecond line here\nThird line here"))
    open(os.path.join(folder, f"{n:02d} {title}.flac"), "wb").write(flac(tags))
PY
    cp -a "$music" "$OUT/music-before"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    kept=$home/.local/state/vergence/marginal/session
    rm -rf "$home/.local/state/vergence/marginal"
    start() {
        vctl spawn "env VERGENCE_MARGINAL_NO_NETWORK=1 VERGENCE_SOUND_OFF=pace $TARGET/vergence-marginal $music" >/dev/null
        i=0; while [ -z "$(main)" ] || ! tree | grep -q '1 album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
        sleep 0.5
    }
    main() { vctl windows | grep '"Sung Lines — Marginal"' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$(main); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$1")" press >/dev/null; sleep "${2:-0.6}"; }
    tree() { vctl tree "$(main)"; }
    # The window's corner on the screen: its bar's, where the tree's places start.
    origin() { vctl bar "$(main)" | awk '$1 == "bar" { print $2, $3 }'; }
    # x <name>: where a part of the window starts across, in the window.
    x_of() { tree | grep -F "\"$1\"" | head -1 | sed -E 's/.* at (-?[0-9]+),.*/\1/'; }
    # pull <divider> <points>: pressed on its middle, moved in steps, let go.
    pull() {
        set -- "$1" "$2" $(origin) $(tree | grep -F "drawing \"$1\"" | head -1 | sed -E 's/.* at (-?[0-9]+),(-?[0-9]+) ([0-9]+)x([0-9]+).*/\1 \2 \3 \4/')
        px=$(($3 + $5 + $7 / 2)) py=$(($4 + $6 + $8 / 2))
        vctl pointer "$px" "$py" >/dev/null; sleep 0.2
        vctl press left >/dev/null; sleep 0.1
        k=1; while [ $k -le 4 ]; do vctl pointer $((px + $2 * k / 4)) "$py" >/dev/null; sleep 0.1; k=$((k + 1)); done
        vctl release left >/dev/null; sleep 0.6
    }
    click_bar() { # click_bar <part> <n>
        set -- $(vctl bar "$(main)" | awk -v a="$1" -v b="$2" '$1 == a && $2 == b { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }') 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 1
    }
    ask() { vctl windows | grep '"Discard 3 pending changes"' | head -1 | cut -d' ' -f1; }

    start
    side0=$(x_of "Library width") art0=$(x_of "Art column width")
    pull "Library width" 80
    pull "Art column width" -60
    side1=$(x_of "Library width") art1=$(x_of "Art column width")
    tree > "$OUT/tree-pulled.txt"
    check "$(yes_if "[ $((side1 - side0)) = 80 ]")" "the library's line follows the pointer (${side0} -> ${side1})"
    check "$(yes_if "[ $((art1 - art0)) = -60 ]")" "the art column's line too (${art0} -> ${art1})"
    check "$(yes_if "grep -qx 'side_width=350' '$kept' && grep -qx 'art_width=400' '$kept'")" "both widths kept as the pulling ended"
    check "$(yes_if "! grep -q 'label \"Tags\"' '$OUT/tree-pulled.txt' && grep -q 'Track 1: Morning' '$OUT/tree-pulled.txt'")" "a narrow page: the table leaves out Tags, Art and Lyrics, the titles kept"
    picture "Sung Lines — Marginal" pulled >/dev/null

    kill "$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')" 2>/dev/null
    i=0; while vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 25 ] && break; done
    start
    check "$(yes_if "[ '$(x_of "Library width")' = '$side1' ] && [ '$(x_of "Art column width")' = '$art1' ]")" "after a restart, both columns as they were left"
    shot MEM-1 screen-tags >/dev/null
    click_bar tab 1
    shot MEM-1 screen-lyrics >/dev/null
    check "$(yes_if "tree | grep -q 'drawing \"Tracks width\"'")" "the bar's Lyrics tab opens Lyrics, its tracks divider there"
    click_bar tab 0
    check "$(yes_if "tree | grep -q 'drawing \"Art column width\"'")" "and Tags & art comes back"

    # An edit in Pending, then Close: the toolkit's question.
    w=$(main)
    vctl act "$w" "$(node_in "$w" 'Genre: —')" press >/dev/null; sleep 0.6
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl key ctrl+a >/dev/null; vctl type "folk" >/dev/null; vctl key Return >/dev/null; sleep 0.8
    check "$(yes_if "tree | grep -q 'Pending: 3 changes to 3 files'")" "an edit pending: 3 changes to 3 files"
    click_bar button Close
    q=$(ask)
    [ -n "$q" ] && vctl tree "$q" > "$OUT/tree-ask.txt"
    check "$(yes_if "[ -n '$q' ] && grep -q 'button \"Keep editing\"' '$OUT/tree-ask.txt' && grep -q 'button \"Discard\"' '$OUT/tree-ask.txt'")" "Close asks: Discard 3 pending changes? (Discard, Keep editing)"
    [ -n "$q" ] && picture "Discard 3 pending changes" ask >/dev/null
    [ -n "$q" ] && vctl act "$q" "$(node_in "$q" 'button "Keep editing"')" press >/dev/null; sleep 0.8
    check "$(yes_if "[ -z '$(ask)' ] && [ -n '$(main)' ] && tree | grep -q 'Pending: 3 changes to 3 files'")" "Keep editing: the window and its Pending stay"
    click_bar button Close
    q=$(ask)
    [ -n "$q" ] && vctl act "$q" "$(node_in "$q" 'button "Discard"')" press >/dev/null
    i=0; while vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 25 ] && break; done
    check "$(yes_if "! vctl windows | grep -q '\"vergence-marginal\"'")" "Discard: the window closes"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written"
}
