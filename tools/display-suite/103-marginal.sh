# Marginal milestone 1, step 4: Marginal's window on a small library made
# here (three albums of Hymie's tone16.flac with tags written in: one clean
# with a cover, one whose genre differs on a track, one with no album
# artist and no art). The library read and judged; an album's fields with
# the keys they are stored under; an edit goes to Pending, nothing written;
# Write changes the files (the audio untouched); Undo gives back every byte.
# Idle is idle: left alone, the window draws nothing and its threads rest
# (APP-5). Only the scenario's own copies are written.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$music" <<'PY' || { check 0 "the test library"; return; }
import os, struct, sys, zlib
fixture, out = sys.argv[1], sys.argv[2]
d = open(fixture, "rb").read()
blocks, at = [], 4
while True:
    h = d[at]; n = int.from_bytes(d[at+1:at+4], "big")
    blocks.append((h & 0x7F, d[at+4:at+4+n])); at += 4 + n
    if h & 0x80: break
frames = d[at:]
def flac(tags):
    v = b"suite"
    body = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); body += struct.pack("<I", len(e)) + e
    keep = [(t, b) for t, b in blocks if t not in (1, 4, 6)]
    keep.insert(1, (4, body))
    keep.append((1, bytes(4096)))
    o = b"fLaC"
    for i, (t, b) in enumerate(keep):
        o += bytes([t | (0x80 if i == len(keep) - 1 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + frames
def png(path, side, rgb):
    row = b"\0" + bytes(rgb) * side
    def chunk(k, b): return struct.pack(">I", len(b)) + k + b + struct.pack(">I", zlib.crc32(k + b) & 0xffffffff)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 2, 0, 0, 0))
    data += chunk(b"IDAT", zlib.compress(row * side)) + chunk(b"IEND", b"")
    open(path, "wb").write(data)
albums = [("Aqua Group", "Aqua Group", "Blue Lagoon", 1990, (40, 90, 200), ["Pop", "Pop", "Pop"]),
          ("Cobalt", "Cobalt", "Night Sky", 1995, (30, 40, 120), ["Rock", "Rock", "Jazz"]),
          (None, "The Plain", "No Cover", 2000, None, ["", "", ""])]
for aa, artist, album, year, rgb, genres in albums:
    folder = os.path.join(out, artist, f"{year} - {album}")
    os.makedirs(folder)
    for n, (title, genre) in enumerate(zip(["One", "Two", "Three"], genres), 1):
        tags = [("ARTIST", artist), ("ALBUM", album), ("TITLE", title), ("TRACKNUMBER", n), ("DATE", year)]
        if aa: tags.append(("ALBUMARTIST", aa))
        if genre: tags.append(("GENRE", genre))
        open(os.path.join(folder, f"{n:02d} {title}.flac"), "wb").write(flac(tags))
    if rgb:
        # A PNG under the name Marginal looks for; it reads the bytes, not the name.
        png(os.path.join(folder, "cover.jpg"), 600, rgb)
PY
    cp -a "$music" "$OUT/music-before"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "$TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    w=$(vctl windows | grep '"vergence-marginal"' | head -1 | cut -d' ' -f1)
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    tree() { vctl tree "$w"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    i=0; while ! tree | grep -q '3 albums'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    tree > "$OUT/tree-open.txt"
    check "$(yes_if "grep -q '3 albums' '$OUT/tree-open.txt'")" "the library read: 3 albums"
    check "$(yes_if "grep -q '1 clean · 1 fixable · 1 missing' '$OUT/tree-open.txt'")" "judged: 1 clean, 1 fixable, 1 missing"
    check "$(yes_if "grep -q 'button \"Night Sky, genre differs\"' '$OUT/tree-open.txt'")" "a genre that differs on a track is fixable"
    check "$(yes_if "grep -q 'button \"No Cover, 4 missing\"' '$OUT/tree-open.txt'")" "no album artist and no art: missing"

    vctl act "$w" "$(node 'button "Night Sky, genre differs"')" press >/dev/null; sleep 1
    tree > "$OUT/tree-album.txt"
    check "$(yes_if "grep -q 'Album artist: Cobalt' '$OUT/tree-album.txt'")" "the album's fields: Album artist: Cobalt"
    check "$(yes_if "grep -q 'Genre: 2 values: Rock / Jazz' '$OUT/tree-album.txt'")" "a field with two values says so"
    check "$(yes_if "grep -q 'GENRE' '$OUT/tree-album.txt'")" "and the key it is stored under"
    check "$(yes_if "grep -q 'Track 3: Three, genre differs' '$OUT/tree-album.txt'")" "the track it is about, marked"
    sleep 1
    picture "Night Sky — Marginal" album >/dev/null
    vctl act "$w" "$(node 'Track 3: Three')" press >/dev/null; sleep 0.5
    vctl act "$w" "$(node 'button "Raw frames"')" press >/dev/null; sleep 0.8
    check "$(yes_if "tree | grep -q '\"Jazz\"' && tree | grep -q '\"GENRE\"'")" "Raw frames: the chosen file's comments as stored"
    picture "Night Sky — Marginal" raw >/dev/null
    vctl act "$w" "$(node 'button "Fields"')" press >/dev/null; sleep 0.5

    # An edit: Genre for the whole album. It goes to Pending; the files are untouched.
    vctl act "$w" "$(node 'Genre: 2 values')" press >/dev/null; sleep 0.6
    vctl focus "$w" >/dev/null; sleep 0.3
    vctl key ctrl+a >/dev/null; vctl type "rock" >/dev/null; vctl key Return >/dev/null; sleep 0.8
    tree > "$OUT/tree-pending.txt"
    check "$(yes_if "grep -q 'Pending: 3 changes to 3 files' '$OUT/tree-pending.txt'")" "the edit is pending: 3 changes to 3 files"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written before Write"
    picture "Night Sky — Marginal" pending >/dev/null

    vctl act "$w" "$(node 'Write the pending changes')" press >/dev/null
    i=0; while ! tree | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    tree > "$OUT/tree-written.txt"
    check "$(yes_if "grep -q 'Outcome: Written.' '$OUT/tree-written.txt'")" "Write: written"
    f="$music/Cobalt/1995 - Night Sky/03 Three.flac"
    check "$(yes_if "grep -aq 'GENRE=rock' \"$f\"")" "the file holds the new genre"
    check "$(yes_if "grep -q 'Genre: rock' '$OUT/tree-written.txt'")" "read again: Genre: rock across the album"
    check "$(yes_if "grep -q 'Night Sky, clean' '$OUT/tree-written.txt'")" "and the album is clean now"
    # The audio: the same frames after the change (the fixture's frames are its tail).
    a=$(tail -c 20000 "$OUT/music-before/Cobalt/1995 - Night Sky/03 Three.flac" | md5sum)
    b=$(tail -c 20000 "$f" | md5sum)
    check "$(yes_if "[ '$a' = '$b' ]")" "the audio untouched"

    vctl act "$w" "$(node 'Undo the last write')" press >/dev/null
    i=0; while ! tree | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "tree | grep -q 'Outcome: Undone'")" "Undo: undone"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "every file byte for byte as before"

    # Idle is idle (APP-5): no frames drawn, the threads at rest.
    gave_up() { cat /proc/"$1"/task/*/status 2>/dev/null | awk '/^voluntary_ctxt_switches/ { n += $2 } END { print n + 0 }'; }
    scenes() { vctl windows | grep '"vergence-marginal"' | head -1 | sed -nE 's/.*\[scenes ([0-9]+),.*/\1/p'; }
    sleep 2
    s1=$(scenes); g1=$(gave_up "$pid"); sleep 10; s2=$(scenes); g2=$(gave_up "$pid")
    echo "  .. idle: scenes ${s1:-?} then ${s2:-?}; gave up the processor $((g2 - g1)) times in 10 s"
    check "$(yes_if "[ -n '$s1' ] && [ '$s1' = '$s2' ]")" "idle: no frames drawn"
    check "$(yes_if "[ $((g2 - g1)) -le 2 ]")" "idle: its threads rest (at most 2 wakeups in 10 s)"

    # The dark look (APP-17), as Settings writes it: a shot to look at.
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    awk '/^\[/ { skip = ($0 == "[marginal]") } !skip' "$cfg" > "$cfg.new" 2>/dev/null && mv "$cfg.new" "$cfg"
    printf '\n[marginal]\nstyle = "dark"\nbar-style = "dark"\n' >> "$cfg"
    sleep 2
    picture "Night Sky — Marginal" dark >/dev/null
    printf '%s\n' "$kept" > "$cfg"
    sleep 1

    # Settings (Ctrl+,): a window named "Marginal Settings".
    vctl focus "$w" >/dev/null; vctl key ctrl+, >/dev/null; sleep 1.5
    check "$(yes_if "vctl windows | grep -q 'Marginal Settings'")" "Ctrl+, opens Marginal Settings"
    # F1 in the main window turns the open settings window to its Keys page.
    vctl focus "$(win_index "Night Sky — Marginal")" >/dev/null; sleep 0.3; vctl key F1 >/dev/null; sleep 1.5
    p=$(win_index "Marginal Settings")
    check "$(yes_if "vctl tree $p | grep -q 'Look up the album on MusicBrainz'")" "F1 turns it to Keys"
    picture "Marginal Settings" settings-keys >/dev/null
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
