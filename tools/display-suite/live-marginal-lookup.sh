# Marginal's MusicBrainz lookup (marginal milestone 1, step 5), LIVE: asks
# musicbrainz.org, so it is run by hand, by name (`run.sh
# live-marginal-lookup`): unnumbered, the full run never takes it; skipped
# without the internet. An album of silent FLACs at Ride the Lightning's
# track lengths (read from MusicBrainz), tagged with its 1987 US CD release,
# one title in the wrong case and no catalog number or barcode: Look up lists
# that release first ("your files' release"), pairs all 8 files at 100%,
# ticks the changes (not the label); Add puts them in Pending; Write; Undo
# gives back every byte.
scenario() {
    if ! getent hosts musicbrainz.org >/dev/null 2>&1; then
        echo "  .. skipped: no internet"
        return
    fi
    music=$OUT/music
    rm -rf "$music"
    python3 - "$music" <<'PY' || { check 0 "the test library (from MusicBrainz)"; return; }
import json, os, struct, sys, urllib.request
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
RID = "51eb10e0-2b9e-3906-a8f1-db74b346cba5"
req = urllib.request.Request(f"https://musicbrainz.org/ws/2/release/{RID}?inc=recordings&fmt=json",
                             headers={"User-Agent": "Vergence-display-suite/1 ( https://github.com/gsa700/vergence )"})
rel = json.load(urllib.request.urlopen(req, timeout=30))
tracks = rel["media"][0]["tracks"]
folder = os.path.join(out, "Metallica", "1984 - Ride the Lightning")
os.makedirs(folder)
for t in tracks:
    n, title = int(t["position"]), t["title"]
    if n == 2:
        title = title.lower()
    info, frames = silent(t["length"] / 1000.0)
    tags = [("ARTIST", "Metallica"), ("ALBUMARTIST", "Metallica"), ("ALBUM", "Ride the Lightning"), ("TITLE", title),
            ("TRACKNUMBER", n), ("DATE", 1984), ("MUSICBRAINZ_ALBUMID", RID)]
    v = b"suite"
    body = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); body += struct.pack("<I", len(e)) + e
    o = b"fLaC"
    for i, (ty, b) in enumerate([(0, info), (4, body), (1, bytes(4096))]):
        o += bytes([ty | (0x80 if i == 2 else 0)]) + len(b).to_bytes(3, "big") + b
    open(os.path.join(folder, f"{n:02d} {t['title']}.flac"), "wb").write(o + frames)
print(len(tracks))
PY
    cp -a "$music" "$OUT/music-before"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "$TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    main() { vctl windows | grep '"Ride the Lightning — Marginal"' | head -1 | cut -d' ' -f1; }
    look() { vctl windows | grep '"Look up — ' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$($1); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$2")" press >/dev/null; sleep "${3:-0.6}"; }
    i=0; while [ -z "$(main)" ] || ! vctl tree "$(main)" | grep -q '1 album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done

    press main 'button "Look up on MusicBrainz"' 1.5
    i=0; while [ -z "$(look)" ] && [ $i -lt 20 ]; do sleep 0.3; i=$((i + 1)); done
    check "$(yes_if "[ -n '$(look)' ]")" "Look up opens its window"
    i=0; while ! vctl tree "$(look)" | grep -q 'files paired'; do sleep 1; i=$((i + 1)); [ $i -gt 60 ] && break; done
    vctl tree "$(look)" > "$OUT/tree-lookup.txt"
    grep -o 'Status: [^"]*' "$OUT/tree-lookup.txt" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "grep -q \"Release: Ride the Lightning.*your files' release.*fit 100%\" '$OUT/tree-lookup.txt'")" "the files' release first, fit 100%"
    check "$(yes_if "grep -q '8 of 8 files paired' '$OUT/tree-lookup.txt'")" "all 8 files paired"
    check "$(yes_if "grep -q 'label \"title case differs\"' '$OUT/tree-lookup.txt'")" "the lowercased title seen"
    check "$(yes_if "grep -q 'checkbox \"Take Track titles:.*= \"on\"' '$OUT/tree-lookup.txt'")" "Track titles ticked"
    check "$(yes_if "grep -q 'checkbox \"Take Label:.*= \"off\"' '$OUT/tree-lookup.txt'")" "Label not ticked"
    picture "$(vctl windows | grep -o '"Look up — [^"]*"' | head -1 | tr -d '"')" lookup >/dev/null
    add=$(grep -oE 'button "Add [0-9]+ changes? to Pending"' "$OUT/tree-lookup.txt" | head -1 | sed 's/button //')
    echo "  .. $add"
    press look "button $add" 1.2
    check "$(yes_if "vctl tree '$(main)' | grep -q 'Pending'")" "the changes in Pending"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written by the lookup"
    press main 'Write the pending changes' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree '$(main)' | grep -q 'Outcome: Written.'")" "Write: done"
    check "$(yes_if "grep -aq 'TITLE=Creeping Death' \"$music/Metallica/1984 - Ride the Lightning/07 Creeping Death.flac\" && grep -aq 'CATALOGNUMBER=' \"$music/Metallica/1984 - Ride the Lightning/02 Ride the Lightning.flac\" && grep -aq 'TITLE=Ride the Lightning' \"$music/Metallica/1984 - Ride the Lightning/02 Ride the Lightning.flac\"")" "the title fixed, the catalog number added"
    picture "Ride the Lightning — Marginal" written >/dev/null
    press main 'Undo the last write' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "Undo: every byte back"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
