# AlbumWall's meters: a click on them moves round the four styles, the VU
# pair, the LED bars, the 31-band analyzer and the blue output meters,
# each written to desktop.toml as Settings writes it (the VU, the default,
# by taking the key away) and named for a screen reader. The style's name
# shows a moment as it changes. Played on a paced, silent output, so each
# moves: a shot of the window in each style, and of a name showing.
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
albums = [("Aqua Group", "Blue Lagoon", 1990, 600, (40, 90, 200)),
          ("Aqua Group", "Deep Water", 1992, 600, (20, 120, 160)),
          ("Cobalt", "Night Sky", 1995, 600, (30, 40, 120)),
          ("Cobalt", "Red Desert", 1997, 200, (190, 60, 40)),
          ("The Plain", "No Cover", 2000, 0, None)]
for artist, album, year, side, rgb in albums:
    folder = os.path.join(out, artist, f"{year} - {album}")
    os.makedirs(folder)
    for n, title in enumerate(["One", "Two", "Three"], 1):
        open(os.path.join(folder, f"{n:02d} {title}.flac"), "wb").write(flac([
            ("ALBUMARTIST", artist), ("ARTIST", artist), ("ALBUM", album), ("TITLE", title),
            ("TRACKNUMBER", n), ("DATE", year)]))
    if rgb:
        png(os.path.join(folder, "cover.png"), side, rgb)
PY
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    mkdir -p "$home/.config/vergence/albumwall"
    printf '# AlbumWall for Vergence: its libraries\ncurrent\t0\nfolder\tSuite Music\t%s\n' "$music" \
        > "$home/.config/vergence/albumwall/libraries"
    rm -f "$home/.config/vergence/albumwall/session"
    # The next album when one ends, so music plays throughout (the tracks are
    # 1.5 s); any [albumwall] table an earlier run left taken out first, and
    # the file put back at the end.
    kept=$(cat "$cfg" 2>/dev/null)
    awk '/^\[/ { skip = ($0 == "[albumwall]") } !skip' "$cfg" > "$cfg.new" 2>/dev/null && mv "$cfg.new" "$cfg"
    printf '\n[albumwall]\nafter-album = "next"\n' >> "$cfg"
    vctl spawn "env VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall" >/dev/null
    i=0; while ! vctl windows | grep -q '"AlbumWall" "vergence-albumwall"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    w=$(win_index AlbumWall)
    i=0; while ! vctl tree "$w" | grep -q '5 albums · 15 tracks'; do sleep 0.5; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree $w | grep -q '5 albums · 15 tracks'")" "the library read"
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    vctl act "$w" "$(node "$w" 'button "Blue Lagoon, Aqua Group"')" press >/dev/null; sleep 1.5
    vctl act "$w" "$(node "$w" 'button "Play Blue Lagoon"')" press >/dev/null; sleep 1.5
    check "$(yes_if "vctl tree $w | grep -q 'button \"Pause\"'")" "playing: the play bar"
    check "$(yes_if "vctl tree $w | grep -q 'button \"Meters: VU. Click to change their style\"'")" "the VU meters first"
    picture AlbumWall meters-vu >/dev/null
    # style key spoken: a click, then what desktop.toml and the tree say.
    for step in 'led:LED bars' 'rta:31-band analyzer' 'output:output meters'; do
        key=${step%%:*}; spoken=${step#*:}
        vctl act "$w" "$(node "$w" 'button "Meters:')" press >/dev/null
        if [ "$key" = led ]; then
            sleep 0.3
            picture AlbumWall meters-flash >/dev/null
        fi
        sleep 1.6
        check "$(yes_if "grep -q 'meter = \"$key\"' '$cfg'")" "a click: $spoken, in desktop.toml"
        check "$(yes_if "vctl tree $w | grep -q 'button \"Meters: $spoken. Click to change their style\"'")" "named: $spoken"
        picture AlbumWall "meters-$key" >/dev/null
    done
    vctl act "$w" "$(node "$w" 'button "Meters:')" press >/dev/null; sleep 0.8
    check "$(yes_if "! grep -q '^meter = ' '$cfg' && vctl tree $w | grep -q 'button \"Meters: VU.'")" "and round to the VU: the key taken away"
    printf '%s\n' "$kept" > "$cfg"
}
