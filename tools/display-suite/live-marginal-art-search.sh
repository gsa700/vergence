# Marginal's art picker finding the release by search (marginal milestone 1,
# step 5), LIVE: asks musicbrainz.org and coverartarchive.org, so it is run by
# hand, by name (`run.sh live-marginal-art-search`): unnumbered, the full run
# never takes it; skipped without the internet. Ride the Lightning's 8
# tracks with no MusicBrainz ids and no art: Find art searches MusicBrainz,
# finds the release, and offers "Also take its MusicBrainz IDs" (ticked);
# Add to Pending takes the cover and the release and group ids of all 8
# files; Write saves them; Undo gives back every byte.
scenario() {
    if ! getent hosts coverartarchive.org >/dev/null 2>&1; then
        echo "  .. skipped: no internet"
        return
    fi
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
folder = os.path.join(out, "Metallica", "1984 - Ride the Lightning")
os.makedirs(folder)
titles = ["Fight Fire With Fire", "Ride the Lightning", "For Whom the Bell Tolls", "Fade to Black",
          "Trapped Under Ice", "Escape", "Creeping Death", "The Call of Ktulu"]
for n, title in enumerate(titles, 1):
    tags = [("ARTIST", "Metallica"), ("ALBUMARTIST", "Metallica"), ("ALBUM", "Ride the Lightning"), ("TITLE", title),
            ("TRACKNUMBER", n), ("DATE", 1984)]
    open(os.path.join(folder, f"{n:02d} {title}.flac"), "wb").write(flac(tags))
PY
    cp -a "$music" "$OUT/music-before"
    album="$music/Metallica/1984 - Ride the Lightning"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "$TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    main() { vctl windows | grep '"Ride the Lightning — Marginal"' | head -1 | cut -d' ' -f1; }
    picker() { vctl windows | grep '"Find art — ' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$($1); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$2")" press >/dev/null; sleep "${3:-0.6}"; }
    i=0; while [ -z "$(main)" ] || ! vctl tree "$(main)" | grep -q '1 album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done

    press main 'button "Find art"' 1.5
    i=0; while [ -z "$(picker)" ] && [ $i -lt 20 ]; do sleep 0.3; i=$((i + 1)); done
    check "$(yes_if "[ -n '$(picker)' ]")" "Find art opens its window"
    # The archive answers in seconds: its release, then other editions.
    i=0; while ! vctl tree "$(picker)" | grep -q 'from the Cover Art Archive'; do sleep 1; i=$((i + 1)); [ $i -gt 90 ] && break; done
    vctl tree "$(picker)" > "$OUT/tree-archive.txt"
    grep -o 'Archive: [^"]*' "$OUT/tree-archive.txt" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "grep -q 'pictures* from the Cover Art Archive' '$OUT/tree-archive.txt'")" "the archive answered"
    check "$(yes_if "grep -q 'best match' '$OUT/tree-archive.txt'")" "the release found by search (best match)"
    grep -o 'Also take its MusicBrainz IDs ([^)]*)' "$OUT/tree-archive.txt" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "grep 'Also take its MusicBrainz IDs' '$OUT/tree-archive.txt' | grep -q '\"on\"'")" "Also take its MusicBrainz IDs: offered, ticked"
    # The release's front is chosen (the album has no art of its own) and downloaded.
    i=0; while ! vctl tree "$(picker)" | grep -q 'The picture as it will be saved: size'; do sleep 1; i=$((i + 1)); [ $i -gt 60 ] && break; done
    vctl tree "$(picker)" > "$OUT/tree-picked.txt"
    check "$(yes_if "grep -q 'The picture as it will be saved: size' '$OUT/tree-picked.txt'")" "its front downloaded and made"
    picture "$(vctl windows | grep -o '"Find art — [^"]*"' | head -1 | tr -d '"')" archive >/dev/null
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written by the picker"

    grep -o 'Add [0-9]* changes* to Pending' "$OUT/tree-picked.txt" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "grep -q 'Add 17 changes to Pending' '$OUT/tree-picked.txt'")" "the cover, and release and group ids for 8 files"
    press picker 'Add 17 changes to Pending' 1.2
    press main 'Write the pending changes' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "head -c 3 '$album/cover.jpg' | od -An -tx1 | grep -q 'ff d8 ff'")" "Write: cover.jpg saved, a JPEG from the archive"
    n=$(grep -l 'MUSICBRAINZ_ALBUMID=' "$album"/*.flac | wc -l); g=$(grep -l 'MUSICBRAINZ_RELEASEGROUPID=' "$album"/*.flac | wc -l)
    echo "  .. release ids in $n files, group ids in $g"
    check "$(yes_if "[ $n -eq 8 ] && [ $g -eq 8 ]")" "the ids written to all 8 files"
    picture "Ride the Lightning — Marginal" written >/dev/null
    press main 'Undo the last write' 0.3
    i=0; while ! vctl tree "$(main)" | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "Undo: every byte back, cover.jpg removed"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
