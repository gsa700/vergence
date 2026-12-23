# AlbumWall's Properties (propwin.rs), from the right-click menu's last
# line: an album's (Album, Sleeve, and Rip from a ripper's log beside it),
# then a track's in the same window (Track, Tags read from the file,
# Lyrics from the .lrc beside it), and the arrow to the next track keeping
# the tab. One window: the track's fills the album's.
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
            ("TRACKNUMBER", n), ("DATE", year), ("REPLAYGAIN_ALBUM_GAIN", "-6.20 dB")]))
    if rgb:
        png(os.path.join(folder, "cover.png"), side, rgb)
PY
    # A ripper's log and a song's lyrics beside Deep Water's tracks.
    dw="$music/Aqua Group/1992 - Deep Water"
    printf 'Log created by: whipper 0.10.0\nAccurateRip summary: All tracks accurately ripped\nHealth status: No errors occurred\n' > "$dw/rip.log"
    printf '[00:00.50]Down in the deep water\n[00:01.00]Where the blue goes on\n' > "$dw/02 Two.lrc"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    mkdir -p "$home/.config/vergence/albumwall"
    printf '# AlbumWall for Vergence: its libraries\ncurrent\t0\nfolder\tSuite Music\t%s\n' "$music" \
        > "$home/.config/vergence/albumwall/libraries"
    rm -f "$home/.config/vergence/albumwall/session" "$home/.local/state/vergence/windows" 2>/dev/null
    kept=$(cat "$cfg" 2>/dev/null)
    awk '/^\[/ { skip = ($0 == "[albumwall]") } !skip' "$cfg" > "$cfg.new" 2>/dev/null && mv "$cfg.new" "$cfg"
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall" >/dev/null
    wait_for 10 win_up vergence-albumwall || { check 0 "AlbumWall"; printf '%s\n' "$kept" > "$cfg"; return; }
    w=$(win_index AlbumWall)
    i=0; while ! vctl tree "$w" | grep -q '5 albums · 15 tracks'; do sleep 0.5; i=$((i + 1)); [ $i -gt 40 ] && break; done
    check "$(yes_if "vctl tree $w | grep -q '5 albums · 15 tracks'")" "the library read"
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # One window's part of every window's tree, by its title.
    titled() { vctl tree | awk -v t="\"$1\"" '/^window /{ on = index($0, t) > 0 } on'; }
    # Its middle: x, y and height, and the middle taken in menu().
    at() { vctl tree "$(win_index AlbumWall)" | grep -F "$1" | grep -E ' at -?[0-9.]+,-?[0-9.]+ [0-9.]+x[0-9.]+' | head -1 | sed -E 's/.* at (-?[0-9.]+),(-?[0-9.]+) [0-9.]+x([0-9.]+).*/\1 \2 \3/'; }
    # The track's menu opened; then its line reached from the end and chosen.
    menu() {
        # By its title: with Properties open, AlbumWall has two windows.
        geo=$(win_geo AlbumWall); spot=$(at "$1"); ups=$2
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
    # The album: Properties is the menu's last line.
    menu 'button "Deep Water, Aqua Group"' 0
    wait_for 10 win_up "Deep Water Properties"
    check "$(yes_if "win_up 'Deep Water Properties'")" "an album's Properties opens"
    sleep 1
    p=$(win_index "Deep Water Properties")
    titled "Deep Water Properties" | grep -E 'label|button' | head -30 | sed 's/^/  .. album: /' >&2
    check "$(yes_if "titled 'Deep Water Properties' | grep -q 'label \"Aqua Group\"' && titled 'Deep Water Properties' | grep -q 'label \"1992\"'")" "Album: who made it, its year"
    shot MEM-1 album >/dev/null
    vctl act "$p" "$(node "$p" 'button "Rip"')" press >/dev/null; sleep 0.8
    check "$(yes_if "titled 'Deep Water Properties' | grep -q 'All tracks accurately ripped'")" "Rip: the log's AccurateRip summary"
    vctl act "$p" "$(node "$p" 'button "Sleeve"')" press >/dev/null; sleep 1.5
    check "$(yes_if "titled 'Deep Water Properties' | grep -q 'cover.png'")" "Sleeve: the front's file"
    shot MEM-1 sleeve >/dev/null
    # The track: the same window, filled again.
    w=$(win_index AlbumWall)
    vctl act "$w" "$(node "$w" 'button "Deep Water, Aqua Group"')" press >/dev/null; sleep 1.5
    vctl focus "$w" >/dev/null; sleep 0.3
    menu 'button "2 Two' 0
    sleep 1.5
    check "$(yes_if "win_up 'Two Properties' && ! win_up 'Deep Water Properties'")" "a track's Properties fills the same window"
    check "$(yes_if "grep -q 'activate: \"Two Properties\" forward' '$HEADLESS/server.log'")" "and comes to the front"
    p=$(win_index "Two Properties")
    vctl act "$p" "$(node "$p" 'button "Tags"')" press >/dev/null; sleep 1
    titled "Two Properties" | grep -E 'label' | head -20 | sed 's/^/  .. tags: /' >&2
    shot MEM-1 tags >/dev/null
    check "$(yes_if "titled 'Two Properties' | grep -q 'label \"TITLE\"' && titled 'Two Properties' | grep -q 'label \"Two\"'")" "Tags: read from the file (TITLE = Two)"
    vctl act "$p" "$(node "$p" 'button "Lyrics"')" press >/dev/null; sleep 1
    check "$(yes_if "titled 'Two Properties' | grep -q 'Down in the deep water'")" "Lyrics: the .lrc beside it, without its times"
    shot MEM-1 lyrics >/dev/null
    # The keys for the arrows: to the next track and back.
    vctl focus "$(win_index "Two Properties")" >/dev/null; sleep 0.3
    vctl key alt+Right >/dev/null; sleep 1
    check "$(yes_if "win_up 'Three Properties'")" "Alt+Right: the next track"
    vctl key alt+Left >/dev/null; sleep 1
    check "$(yes_if "win_up 'Two Properties'")" "Alt+Left: back"
    p=$(win_index "Two Properties")
    vctl act "$p" "$(node "$p" 'button "Next track"')" press >/dev/null; sleep 1.2
    check "$(yes_if "win_up 'Three Properties' && titled 'Three Properties' | grep -q '3 of 3'")" "the next track: Three, 3 of 3"
    check "$(yes_if "titled 'Three Properties' | grep -q 'label \"None.\"'")" "on the Lyrics tab still: Three has none"
    printf '%s\n' "$kept" > "$cfg"
}
