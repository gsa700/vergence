# AlbumWall's right-click menu on albums and tracks (itemmenu.rs): a
# track's menu is Play, then Show in Files, Copy File Path and Edit in
# Marginal…, then Properties… (249-albumwall-properties); Edit in Marginal opens the album's folder in Marginal (its
# library list holds that album, not "No library open"), and Show in Files
# opens FileView on the track's folder. What cannot
# be done (a server's album, Marginal not installed) is greyed with its
# reason: the menu's own unit tests.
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
    kept=$(cat "$cfg" 2>/dev/null)
    awk '/^\[/ { skip = ($0 == "[albumwall]") } !skip' "$cfg" > "$cfg.new" 2>/dev/null && mv "$cfg.new" "$cfg"
    # This build's programs first on PATH: Marginal, FileView and vergence-open.
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall" >/dev/null
    wait_for 10 win_up vergence-albumwall || { check 0 "AlbumWall"; printf '%s\n' "$kept" > "$cfg"; return; }
    w=$(win_index AlbumWall)
    i=0; while ! vctl tree "$w" | grep -q '5 albums · 15 tracks'; do sleep 0.5; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree $w | grep -q '5 albums · 15 tracks'")" "the library read"
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    vctl act "$w" "$(node "$w" 'button "Deep Water, Aqua Group"')" press >/dev/null; sleep 1.5
    check "$(yes_if "vctl tree $w | grep -q 'Three'")" "an album open: its tracks"
    # A thing's place in the window, from its line in the tree (window points,
    # measured from the top of the window's bar, 36 over the window's place).
    # Its middle: x, y and height, and the middle taken in menu().
    at() { vctl tree "$(win_index AlbumWall)" | grep -F "$1" | grep -E ' at -?[0-9.]+,-?[0-9.]+ [0-9.]+x[0-9.]+' | head -1 | sed -E 's/.* at (-?[0-9.]+),(-?[0-9.]+) [0-9.]+x([0-9.]+).*/\1 \2 \3/'; }
    echo "  .. the track Two at $(at 'button "2 Two')" >&2
    # The track's menu opened; then its line reached from the end and chosen.
    menu() {
        geo=$(app_geo vergence-albumwall); spot=$(at "$1"); ups=$2
        x=$(echo "$geo $spot" | awk '{ printf "%d", $1 + $5 + 4 }')
        # The tree's places are 10 points under the window's (measured from a
        # right click that landed on the row above, not FileView's 36).
        y=$(echo "$geo $spot" | awk '{ printf "%d", $2 + $6 - 10 + $7 / 2 }')
        vctl pointer "$x" "$y" >/dev/null; sleep 0.3
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 0.8
        [ "$ups" = look ] && return
        vctl key End >/dev/null; sleep 0.2
        n=0; while [ $n -lt "$ups" ]; do vctl key Up >/dev/null; sleep 0.15; n=$((n + 1)); done
        vctl key Return >/dev/null; sleep 0.8
    }
    # One app's part of every window's tree (vctl tree without a window).
    section() { vctl tree | awk -v app="($1," '/^window /{ on = index($0, app) > 0 } on'; }
    vctl focus "$w" >/dev/null; sleep 0.3
    menu 'button "2 Two' look
    shot MEM-1 track-menu >/dev/null
    check "$(yes_if "grep -q 'right-click menu: 7 lines' '$HEADLESS/server.log'")" "a track's menu: Play, a line, three for its file, a line, Properties"
    vctl key Escape >/dev/null; sleep 0.5
    # Edit in Marginal… is the last line but one.
    menu 'button "2 Two' 1
    wait_for 15 win_up vergence-marginal
    check "$(yes_if "win_up vergence-marginal")" "Edit in Marginal…: Marginal opens"
    sleep 2
    section vergence-marginal | grep -E 'Deep Water|No library|album' | head -5 | sed 's/^/  .. marginal: /' >&2
    check "$(yes_if "section vergence-marginal | grep -q 'Deep Water' && ! section vergence-marginal | grep -q 'No library open'")" "on the album's folder: Deep Water"
    shot MEM-1 marginal >/dev/null
    # Show in Files: three up from the end (the line above Properties counts as none).
    w=$(win_index AlbumWall); vctl focus "$w" >/dev/null; sleep 0.3
    menu 'button "2 Two' 3
    wait_for 15 win_up vergence-files
    section vergence-files | grep -F 'Two.flac' | sed 's/^/  .. files: /' >&2
    check "$(yes_if "section vergence-files | grep -q '\"02 Two.flac\" \[selected\]'")" "Show in Files: FileView on the track's folder, the track chosen"
    shot MEM-1 files >/dev/null
    printf '%s\n' "$kept" > "$cfg"
}
