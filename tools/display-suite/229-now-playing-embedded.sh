# Now Playing shows a cover that is kept inside the music files (no cover
# file beside them, as most MP3 and AAC albums are): AlbumWall and Media
# Player each write the picture they show to a file of the person's alone in
# the runtime directory and name it on the bus (mpris:artUrl), and the dock's
# card shows it.
scenario() {
    command -v dbus-send >/dev/null || { echo "  ok   skipped: no dbus-send on this machine"; return 0; }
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
# The cover (40 x 40, blue), inside each track as its front cover.
def chunk(t, b): return struct.pack(">I", len(b)) + t + b + struct.pack(">I", zlib.crc32(t + b) & 0xffffffff)
row = b"\x00" + b"\x20\x40\xc0" * 40
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 40, 40, 8, 2, 0, 0, 0))
png += chunk(b"IDAT", zlib.compress(row * 40)) + chunk(b"IEND", b"")
mime = b"image/png"
picture = struct.pack(">I", 3) + struct.pack(">I", len(mime)) + mime + struct.pack(">I", 0)
picture += struct.pack(">IIII", 40, 40, 24, 0) + struct.pack(">I", len(png)) + png
def flac(tags):
    v = b"suite"
    body = struct.pack("<I", len(v)) + v + struct.pack("<I", len(tags))
    for k, val in tags:
        e = f"{k}={val}".encode(); body += struct.pack("<I", len(e)) + e
    keep = [(t, b) for t, b in blocks if t not in (1, 4, 6)]
    keep.insert(1, (4, body))
    keep.append((6, picture))
    o = b"fLaC"
    for i, (t, b) in enumerate(keep):
        o += bytes([t | (0x80 if i == len(keep) - 1 else 0)]) + len(b).to_bytes(3, "big") + b
    return o + frames
folder = os.path.join(out, "Artist 000", "1970 - Album 000")
os.makedirs(folder)
for n in (1, 2):
    open(os.path.join(folder, f"{n:02d}.flac"), "wb").write(flac([
        ("ALBUMARTIST", "Artist 000"), ("ARTIST", "Artist 000"), ("ALBUM", "Album 000"), ("TITLE", f"Track {n}"),
        ("TRACKNUMBER", n)]))
PY
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    mkdir -p "$home/.config/vergence/albumwall"
    printf '# AlbumWall for Vergence: its libraries\ncurrent\t0\nfolder\tNow\t%s\n' "$music" \
        > "$home/.config/vergence/albumwall/libraries"
    rm -f "$home/.config/vergence/albumwall/session"
    awk '/^\[/ { skip = ($0 == "[albumwall]") } !skip' "$cfg" > "$cfg.new" 2>/dev/null && mv "$cfg.new" "$cfg"
    np() { vctl tiles | grep '^nowplaying '; }
    # art <player's bus name>: the file its mpris:artUrl names.
    art() {
        dbus-send --session --print-reply --dest="$1" /org/mpris/MediaPlayer2 org.freedesktop.DBus.Properties.Get \
            string:org.mpris.MediaPlayer2.Player string:Metadata 2>&1 | grep -A1 'mpris:artUrl' | grep -oE '"file://[^"]*"' | tr -d '"' | sed 's|^file://||'
    }
    # private <file> <player>: the cover's file is the player's own, in the
    # session's runtime directory (where its control socket is), and readable
    # by the person alone.
    private() {
        case "$1" in "$(dirname "$VCTL_SOCKET")"/vergence-art-"$2"-*.png) ;; *) return 1 ;; esac
        [ "$(stat -c %a "$1" 2>/dev/null)" = 600 ]
    }
    # Stops only what this scenario started: the window's own pid.
    stop() {
        pid=$(vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    }

    vctl spawn "env VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall" >/dev/null
    wait_for 12 win_up vergence-albumwall || { check 0 "AlbumWall opened"; return; }
    w=$(app_index vergence-albumwall)
    i=0; while ! vctl tree "$w" | grep -qE '1 albums? · 2 tracks'; do sleep 0.3; i=$((i + 1)); [ $i -gt 60 ] && break; done
    check "$(yes_if "vctl tree $w | grep -qE '1 albums? · 2 tracks'")" "the library read: an album with its cover inside the tracks"
    press() { vctl act "$w" "$(vctl tree "$w" | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null; }
    press 'button "Album 000, Artist 000"'
    i=0; while ! vctl tree "$w" | grep -q 'button "1 Track 1'; do sleep 0.2; i=$((i + 1)); [ $i -gt 25 ] && break; done
    press 'button "1 Track 1'
    i=0; while ! np | grep -q 'picture [0-9]'; do sleep 0.2; i=$((i + 1)); [ $i -gt 40 ] && break; done
    echo "  .. $(np)" >&2
    check "$(yes_if "np | grep -q 'icon \"vergence-albumwall\"' && np | grep -q 'picture 40x40'")" "AlbumWall: the cover inside the tracks on the Now Playing card"
    f=$(art org.mpris.MediaPlayer2.albumwall)
    echo "  .. AlbumWall names $f" >&2
    check "$(yes_if "private '$f' albumwall")" "named as a file of the person's alone in the session's runtime directory"
    shot MEM-1 albumwall >/dev/null
    stop vergence-albumwall
    i=0; while [ -n "$(np)" ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 40 ] && break; done

    vctl spawn "env VERGENCE_SOUND_OFF=pace $TARGET/vergence-player $music/Artist\ 000/1970\ -\ Album\ 000/01.flac" >/dev/null
    wait_for 12 win_up vergence-player || { check 0 "Media Player opened"; return; }
    sleep 1
    dbus-send --session --dest=org.mpris.MediaPlayer2.vergenceplayer /org/mpris/MediaPlayer2 org.mpris.MediaPlayer2.Player.Play >/dev/null 2>&1
    i=0; while ! np | grep -q 'picture [0-9]'; do sleep 0.2; i=$((i + 1)); [ $i -gt 40 ] && break; done
    echo "  .. $(np)" >&2
    check "$(yes_if "np | grep -q 'icon \"vergence-player\"' && np | grep -q 'picture 40x40'")" "Media Player: the file's cover on the Now Playing card"
    g=$(art org.mpris.MediaPlayer2.vergenceplayer)
    echo "  .. Media Player names $g" >&2
    check "$(yes_if "private '$g' vergenceplayer")" "named as a file of the person's alone in the session's runtime directory"
    shot MEM-1 player >/dev/null
    stop vergence-player
}
