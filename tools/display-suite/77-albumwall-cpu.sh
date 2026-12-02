# AlbumWall's cost while music plays: the meters' needles move thirty times a
# second and the playing mark breathes, and neither should build and lay out
# the whole window each time (they cost 40% of a core that way). An album of
# twelve short tracks played through; AlbumWall's own processor time over
# eight seconds of it.
scenario() {
    music=$OUT/music
    rm -rf "$music"
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$music" <<'PY' || { check 0 "the test library"; return; }
import os, struct, sys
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
    o = b"fLaC"
    for i, (t, b) in enumerate(keep):
        o += bytes([t | (0x80 if i == len(keep) - 1 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + frames
folder = os.path.join(out, "Artist", "1970 - Album")
os.makedirs(folder)
for n in range(1, 13):
    open(os.path.join(folder, f"{n:02d}.flac"), "wb").write(flac([
        ("ALBUMARTIST", "Artist"), ("ARTIST", "Artist"), ("ALBUM", "Album"), ("TITLE", f"Track {n}"),
        ("TRACKNUMBER", n)]))
PY
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    mkdir -p "$home/.config/vergence/albumwall"
    printf '# AlbumWall for Vergence: its libraries\ncurrent\t0\nfolder\tCpu\t%s\n' "$music" \
        > "$home/.config/vergence/albumwall/libraries"
    rm -f "$home/.config/vergence/albumwall/session"
    # Each layout prints the window's meaning tree (VERGENCE_UI_TREE), so the
    # layouts can be counted.
    printf '#!/bin/sh\nexec env VERGENCE_SOUND_OFF=pace VERGENCE_UI_TREE=1 %s/vergence-albumwall 2> %s/trees.txt\n' \
        "$TARGET" "$OUT" > "$OUT/aw.sh"
    chmod +x "$OUT/aw.sh"
    vctl spawn "$OUT/aw.sh" >/dev/null
    i=0; while ! vctl windows | grep -q '"AlbumWall" "vergence-albumwall"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    w=$(win_index AlbumWall)
    i=0; while ! vctl tree "$w" | grep -q '1 album · 12 tracks'; do sleep 0.3; i=$((i + 1)); [ $i -gt 60 ] && break; done
    check "$(yes_if "vctl tree $w | grep -q '1 album · 12 tracks'")" "the library read: 1 album, 12 tracks"
    press() { vctl act "$w" "$(vctl tree "$w" | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null; }
    press 'button "Album, Artist"'
    i=0; while ! vctl tree "$w" | grep -q 'button "1 Track 1'; do sleep 0.2; i=$((i + 1)); [ $i -gt 25 ] && break; done
    # The needles rise from rest as the first track starts (the test tone is
    # steady, so later they hold still): pictured at once and a second on.
    press 'button "1 Track 1'
    one=$(picture AlbumWall meters-1)
    sleep 1
    two=$(picture AlbumWall meters-2)
    sleep 1
    pid=$(pgrep -n -x vergence-albumw)
    ticks() { awk '{print $14 + $15}' "/proc/$pid/stat"; }
    hz=$(getconf CLK_TCK)
    layouts() { grep -c 'button "Pause"' "$OUT/trees.txt"; }
    a=$(ticks); la=$(layouts); sleep 8; b=$(ticks); lb=$(layouts)
    pct=$(( (b - a) * 100 / (8 * hz) ))
    n=$((lb - la))
    echo "cpu $pct% layouts $n in 8 s" > "$OUT/cpu.txt"
    check "$(yes_if "vctl tree $w | grep -q 'button \"Pause\"'")" "still playing as it was measured"
    # The window built and laid out again only for what changes its layout
    # (the player's clock four times a second, a new track): not for each
    # needle and breath step (about 46 a second; 18% of a core here, 40%
    # with a full wall). The processor time is noted, machines differ.
    check "$(yes_if "[ $n -gt 0 ] && [ $n -lt 80 ]")" "the window laid out $n times in 8 s of playing (needles and breath by redrawing alone; ${pct}% of a core)"
    # And the needles moved: the meters compared alone (the play bar's last
    # 230 points, above the status line), not the breathing mark or seek bar.
    set -- $(python3 -c "import struct,sys; d=open(sys.argv[1],'rb').read(); print(*struct.unpack('>II', d[16:24]))" "$one")
    d=$(python3 "$ROOT/tools/display-suite/region.py" "$one" "$two" $(($1 - 240)) $(($2 - 120)) 230 70)
    check "$(yes_if "awk -v d='$d' 'BEGIN { exit !(d > 0.3) }'")" "the needles rose as the music started: the meters drawn differently ($d)"
}
