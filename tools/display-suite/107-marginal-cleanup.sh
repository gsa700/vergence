# Marginal's clean-ups (marginal milestone 1, step 5): two albums of MP3s
# ripped long ago: ID3v1 leftovers, an Amazon PRIV frame, genres as numbers
# ("17", "(13)"), and on the first album dates in two forms ("2005" beside
# iTunes Match's "2005-08-23T07:00:00Z"). The album page's Clean up card
# offers each; "This album" tidies the dates of one album, "Every album"
# names the genres and takes the junk out of both, and the Pending chip then
# lists the two albums. Write: the ID3v1 tags gone, the genres named, the
# dates one, the audio the same bytes; Undo gives back every byte. Only the
# scenario's own copies are written.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone44.mp3" "$music" <<'PY' || { check 0 "the test library"; return; }
import os, sys
fixture, out = sys.argv[1], sys.argv[2]
d = open(fixture, "rb").read()
def syncsafe(n): return bytes([(n >> 21) & 0x7F, (n >> 14) & 0x7F, (n >> 7) & 0x7F, n & 0x7F])
size = (d[6] << 21) | (d[7] << 14) | (d[8] << 7) | d[9]
audio = d[10 + size:]
if audio[-128:-125] == b"TAG":
    audio = audio[:-128]
open(os.path.join(os.path.dirname(out.rstrip("/")) or ".", "audio.bin"), "wb").write(audio)
def frame(fid, data): return fid + syncsafe(len(data)) + b"\0\0" + data
def text(fid, v): return frame(fid, b"\x03" + v.encode())
def mp3(tags):
    body = b"".join(text(k, v) for k, v in tags) + frame(b"PRIV", b"AmazonID\0" + b"\x01\x02\x03\x04")
    body += bytes(1024)
    v1 = b"TAG" + bytes(125)
    return b"ID3\x04\x00\x00" + syncsafe(len(body)) + body + audio + v1
for album, year, genre, dates in [("Old Rips", "2005", "17", ["2005", "2005-08-23T07:00:00Z", "2005"]),
                                  ("Second Rips", "2007", "(13)", ["2007", "2007"])]:
    folder = os.path.join(out, "Copper Band", f"{year} - {album}")
    os.makedirs(folder)
    for n, date in enumerate(dates, 1):
        tags = [(b"TIT2", f"Song {n}"), (b"TPE1", "Copper Band"), (b"TPE2", "Copper Band"), (b"TALB", album),
                (b"TRCK", str(n)), (b"TDRC", date), (b"TCON", genre)]
        open(os.path.join(folder, f"{n:02d} Song {n}.mp3"), "wb").write(mp3(tags))
PY
    cp -a "$music" "$OUT/music-before"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "env VERGENCE_MARGINAL_NO_NETWORK=1 $TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    pid=$(vctl windows | grep '"vergence-marginal"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    main() { vctl windows | grep '"vergence-marginal"' | head -1 | cut -d' ' -f1; }
    node_in() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { w=$(main); [ -n "$w" ] && vctl act "$w" "$(node_in "$w" "$1")" press >/dev/null; sleep "${2:-0.6}"; }
    tree() { vctl tree "$(main)"; }
    i=0; while ! tree | grep -q '2 albums'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    i=0; while ! tree | grep -q 'Old Rips — Marginal\|Clean up this album'; do sleep 0.3; i=$((i + 1)); [ $i -gt 20 ] && break; done
    # The first album open (Old Rips sorts first).
    tree > "$OUT/tree-card.txt"
    check "$(yes_if "grep -q 'Clean up this album: Junk tags: ID3v1, APE, store leftovers, 6 changes' '$OUT/tree-card.txt'")" "the card offers junk tags: 3 ID3v1 and 3 PRIV"
    check "$(yes_if "grep -q 'Clean up this album: Dates written in different forms, 1 change' '$OUT/tree-card.txt'")" "and the one date in another form"
    check "$(yes_if "grep -q 'Clean up this album: Genres that are numbers (17 is Rock), 3 changes' '$OUT/tree-card.txt'")" "and three numbered genres"
    picture "Old Rips — Marginal" card >/dev/null

    press 'Clean up this album: Dates' 0.6
    check "$(yes_if "tree | grep -q 'Pending: 2 changes to 1 file'")" "This album: the date in Pending, and that MP3's ID3v1 going with it"
    press 'Clean up every album: Genres' 0.6
    press 'Clean up every album: Junk' 0.6
    tree > "$OUT/tree-pending.txt"
    grep -o 'Pending: [0-9]* changes* to [0-9]* files*' "$OUT/tree-pending.txt" | head -1 | sed 's/^/  .. /'
    check "$(yes_if "grep -q 'Pending: 16 changes to 5 files' '$OUT/tree-pending.txt'")" "Every album: genres and junk of both albums in Pending (16 changes)"
    check "$(yes_if "grep -q 'Show the 2 albums with pending changes' '$OUT/tree-pending.txt'")" "the Pending chip lists the two albums"
    check "$(yes_if "grep -q 'Second Rips' '$OUT/tree-pending.txt'")" "Second Rips shown under Pending"
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "nothing written yet"
    picture "Old Rips — Marginal" pending >/dev/null

    press 'button "Write the pending changes"' 0.3
    i=0; while ! tree | grep -q 'Outcome: Written.'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "tree | grep -q 'Outcome: Written.'")" "Write: done"
    python3 - "$music" "$OUT/audio.bin" > "$OUT/after.txt" <<'PY'
import glob, sys
music, audio = sys.argv[1], open(sys.argv[2], "rb").read()
v1 = genres = priv = same = 0; dates = set()
files = sorted(glob.glob(f"{music}/*/*/*.mp3"))
for f in files:
    d = open(f, "rb").read()
    size = (d[6] << 21) | (d[7] << 14) | (d[8] << 7) | d[9]
    tag, rest = d[10:10 + size], d[10 + size:]
    v1 += rest[-128:-125] == b"TAG"
    priv += b"PRIV" in tag
    same += rest == audio
    genres += b"TCON" in tag and (b"\x03Rock" in tag or b"\x03Pop" in tag or b"Rock" in tag or b"Pop" in tag)
    i = tag.find(b"TDRC")
    if "Old Rips" in f and i >= 0:
        n = (tag[i+4] << 21) | (tag[i+5] << 14) | (tag[i+6] << 7) | tag[i+7]
        dates.add(tag[i+11:i+10+n].decode())
print(f"files {len(files)} v1 {v1} priv {priv} named {genres} audio-same {same} old-dates {sorted(dates)}")
PY
    sed 's/^/  .. /' "$OUT/after.txt"
    check "$(yes_if "grep -q 'files 5 v1 0 priv 0 named 5 audio-same 5' '$OUT/after.txt'")" "ID3v1 and PRIV gone, genres named, the audio the same bytes"
    check "$(yes_if "grep -qF \"old-dates ['2005']\" '$OUT/after.txt'")" "Old Rips' dates one form"
    picture "Old Rips — Marginal" written >/dev/null
    press 'Undo the last write' 0.3
    i=0; while ! tree | grep -q 'Outcome: Undone'; do sleep 0.3; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "diff -r '$OUT/music-before' '$music' >/dev/null")" "Undo: every byte back"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 0.5
}
