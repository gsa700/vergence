# Marginal's Lyrics tab (marginal milestone 1, step 5): an album of three
# 12-second silent FLACs, the first with plain lyrics in its tag. The tab
# lists each track's lyrics; Plain and Synced show the same words; Tap to time
# plays the track (paced, no sound) and each Space stamps the next line, so
# the three lines get rising times; Use puts the timed lines in a .lrc beside
# the track, in Pending (the tag already holds the words, so it is not
# changed); Write saves both with
# the audio untouched; Undo gives back every byte and removes the .lrc.
# Offline: Look up says MusicBrainz was not asked; Find lyrics for the album
# says LRCLIB could not be asked, and nothing goes to Pending. Only the scenario's own copies are written.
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
    album="$music/Lark Choir/2001 - Sung Lines"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "env VERGENCE_MARGINAL_NO_NETWORK=1 VERGENCE_SOUND_OFF=pace $TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    main() { vctl windows | grep '"Sung Lines — Marginal"' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$(main); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$1")" press >/dev/null; sleep "${2:-0.6}"; }
    tree() { vctl tree "$(main)"; }
    # bar_tab <n> [wait]: the bar's page tab n (0 Tags & art, 1 Lyrics),
    # pressed where the server drew it.
    bar_tab() {
        wait=${2:-0.8}
        set -- $(vctl bar "$(main)" | awk -v n="$1" '$1 == "tab" && $2 == n { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }') 0 0
        vctl pointer "$1" "$2" >/dev/null
        sleep 0.2
        vctl press left >/dev/null
        vctl release left >/dev/null
        sleep "$wait"
    }
    i=0; while [ -z "$(main)" ] || ! tree | grep -q '1 album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done

    # Offline, Look up says MusicBrainz was not asked; Cancel closes it.
    press 'button "Look up on MusicBrainz"' 1.5
    look=$(vctl windows | grep '"Look up — ' | head -1 | cut -d' ' -f1)
    check "$(yes_if "[ -n '$look' ] && vctl tree '$look' | grep -q 'Status: MusicBrainz: not asked'")" "Look up offline: says MusicBrainz was not asked"
    [ -n "$look" ] && vctl act "$look" "$(node_in "$look" 'button "Cancel"')" press >/dev/null; sleep 0.6
    check "$(yes_if "! vctl windows | grep -q '\"Look up — '")" "Cancel closes it"
    bar_tab 1 1
    tree > "$OUT/tree-lyrics.txt"
    check "$(yes_if "grep -q 'Lyrics editor' '$OUT/tree-lyrics.txt'")" "the Lyrics tab opens with its editor"
    check "$(yes_if "grep -q 'Track 1: Morning, lyrics plain' '$OUT/tree-lyrics.txt'")" "track 1 listed with plain lyrics"
    check "$(yes_if "grep -q 'Track 2: Noon, lyrics none' '$OUT/tree-lyrics.txt'")" "track 2 with none"
    check "$(yes_if "grep -q 'First line here' '$OUT/tree-lyrics.txt'")" "the editor holds track 1's words"
    picture "Sung Lines — Marginal" lyrics >/dev/null

    # Tap to time: the track plays; each Space stamps the next line.
    press 'button "Tap to time"' 0.3
    w=$(main); vctl focus "$w" >/dev/null; sleep 0.8
    for n in 1 2 3; do vctl key space >/dev/null; sleep 0.9; done
    sleep 0.3
    tree > "$OUT/tree-tapped.txt"
    grep -oE '\[00:[0-9]{2}\.[0-9]{2}\] [A-Za-z ]+line here' "$OUT/tree-tapped.txt" | head -3 | sed 's/^/  .. /'
    times=$(grep -oE '\[00:[0-9]{2}\.[0-9]{2}\] (First|Second|Third)' "$OUT/tree-tapped.txt" | head -3 | cut -c2-9 | tr '\n' ' ')
    check "$(yes_if "[ \"$(echo $times | wc -w)\" = 3 ]")" "Tap to time: all three lines stamped ($times)"
    check "$(yes_if "[ \"$(echo $times | tr ' ' '\n' | sort -c 2>&1)\" = '' ] && [ \"$(echo $times | tr ' ' '\n' | sort -u | wc -l)\" = 3 ]")" "the times rise line by line"
    picture "Sung Lines — Marginal" tapped >/dev/null

    press 'button "Plain"' 0.5
    tree > "$OUT/tree-plain.txt"
    check "$(yes_if "grep -q 'The words alone' '$OUT/tree-plain.txt' && ! grep -q '\[00:' '$OUT/tree-plain.txt'")" "Plain: the words alone, read-only"
    press 'button "Synced"' 0.5

    press 'button "Use for this track"' 0.8
    tree > "$OUT/tree-used.txt"
    check "$(yes_if "grep -q 'Pending: 1 change in 1 file' '$OUT/tree-used.txt'")" "Use: a .lrc in Pending, the tag (same words) left"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written by Use"

    # Offline: the album's search says so, and nothing more is pending.
    press 'button "Find lyrics for the album"' 2
    tree > "$OUT/tree-find.txt"
    check "$(yes_if "grep -q \"couldn't be asked\" '$OUT/tree-find.txt'")" "offline: LRCLIB could not be asked, said so"
    check "$(yes_if "grep -q 'Pending: 1 change in 1 file' '$OUT/tree-find.txt'")" "and nothing else pending"

    # Nothing is written from the Lyrics tab: it sends you to Tags & art to look first.
    check "$(yes_if "! grep -q 'Write the pending changes' '$OUT/tree-find.txt'")" "no Write on the Lyrics tab"
    picture "Sung Lines — Marginal" pending >/dev/null
    press 'button "Review the pending changes on Tags & art"' 0.8
    check "$(yes_if "tree | grep -q 'Write the pending changes'")" "Review: Tags & art, its Pending and Write"
    press 'button "Write the pending changes"' 0.3
    i=0; while ! tree | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "tree | grep -q 'Outcome: Written.'")" "Write: done"
    lrc="$album/01 Morning.lrc"
    timed=$(grep -cE '^\[00:[0-9]{2}\.[0-9]{2}\] (First|Second|Third) line here$' "$lrc" 2>/dev/null)
    check "$(yes_if "[ '$timed' = 3 ]")" "Write: the .lrc holds the three timed lines"
    python3 - "$album/01 Morning.flac" "$OUT/music-before/Lark Choir/2001 - Sung Lines/01 Morning.flac" > "$OUT/tag.txt" <<'PY'
import struct, sys
def parts(p):
    d = open(p, "rb").read(); at = 4; tags = {}
    while True:
        h = d[at]; n = int.from_bytes(d[at+1:at+4], "big"); b = d[at+4:at+4+n]
        if h & 0x7F == 4:
            vl = struct.unpack("<I", b[:4])[0]; k = 4 + vl; c = struct.unpack("<I", b[k:k+4])[0]; k += 4
            for _ in range(c):
                l = struct.unpack("<I", b[k:k+4])[0]; e = b[k+4:k+4+l].decode(); k += 4 + l
                key, _, val = e.partition("="); tags[key.upper()] = val
        at += 4 + n
        if h & 0x80: return tags, d[at:]
new, old = parts(sys.argv[1]), parts(sys.argv[2])
print("lyrics:", repr(new[0].get("LYRICS")))
print("audio same:", new[1] == old[1])
PY
    cat "$OUT/tag.txt" | sed 's/^/  .. /'
    check "$(yes_if "grep -qF \"lyrics: 'First line here\\nSecond line here\\nThird line here'\" '$OUT/tag.txt'")" "the tag holds the words without times"
    check "$(yes_if "grep -q 'audio same: True' '$OUT/tag.txt'")" "the audio untouched"
    picture "Sung Lines — Marginal" written >/dev/null

    press 'button "Undo the last write"' 0.3
    i=0; while ! tree | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "tree | grep -q 'Outcome: Undone'")" "Undo: done"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "Undo: every byte back, the .lrc removed"

    # Where lyrics are written is kept between runs (as the Avalonia Marginal kept it).
    bar_tab 1 0.8
    press 'checkbox "Times in the tag"' 0.6
    kept="$home/.local/state/vergence/marginal/session"
    check "$(yes_if "grep -q 'lyrics_times_in_tag=true' '$kept'")" "the choice kept as it changes"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    i=0; while vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 25 ] && break; done
    vctl spawn "env VERGENCE_MARGINAL_NO_NETWORK=1 VERGENCE_SOUND_OFF=pace $TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    i=0; while ! tree | grep -q 'Lyrics'; do sleep 0.3; i=$((i + 1)); [ $i -gt 30 ] && break; done
    bar_tab 1 0.8
    tree | grep -F "Times in the tag" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "tree | grep -F 'checkbox \"Times in the tag\"' | grep -q '\"on\"'")" "and still ticked after a restart"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
