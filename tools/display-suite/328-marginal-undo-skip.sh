# Marginal's Undo and a file changed since the write: two writes, then one
# file of the second changed by another program. Undo takes back the rest of
# that write, leaves the changed file and asks: Escape changes nothing and
# the same is asked at the next Undo; Skip changes no file either, and the
# Undo after it takes back the write before. Then the same with a file gone.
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
    # scheme <light|dark>: the desktop's look from now on (as it was, at the end:
    # the profile is the next scenario's too).
    before=$(cat "$HEADLESS_HOME/.config/vergence/desktop.toml")
    scheme() {
        sed -i '/^\[appearance\]/,/^color-scheme/d' "$HEADLESS_HOME/.config/vergence/desktop.toml"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$1" >> "$HEADLESS_HOME/.config/vergence/desktop.toml"
        sleep 1.2
    }
    scheme light
    home=$HEADLESS_HOME
    rm -rf "$home/.local/state/vergence/marginal"
    vctl spawn "$TARGET/vergence-marginal $music" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-marginal"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    w=$(vctl windows | grep '"vergence-marginal"' | head -1 | cut -d' ' -f1)
    main() { vctl windows | grep '"vergence-marginal"' | grep 'kind=Normal' | head -1 | cut -d' ' -f1; }
    tree() { vctl tree "$(main)"; }
    has() { tree | grep -qF "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(main)" "$(node "$1")" press >/dev/null; }
    question() { vctl windows | grep '"Skip “' | head -1 | cut -d' ' -f1; }
    asks() { [ -n "$(question)" ]; }
    wait_for 15 has '3 albums'
    # genre <album's button> <its Genre field> <the new one>: written.
    genre() {
        press "button \"$1"; sleep 1
        press "Genre: $2"; sleep 0.6
        vctl focus "$(main)" >/dev/null; sleep 0.3
        vctl key ctrl+a >/dev/null; vctl type "$3" >/dev/null; vctl key Return >/dev/null; sleep 0.8
        press 'Write the pending changes'
        wait_for 12 has "Genre: $3"
        sleep 0.8
    }
    genre 'Blue Lagoon' Pop funk
    genre 'Night Sky' '2 values' polka
    f="$music/Cobalt/1995 - Night Sky/03 Three.flac"
    check "$(yes_if "grep -aq 'GENRE=polka' \"\$f\" && grep -aq 'GENRE=funk' \"\$music/Aqua Group/1990 - Blue Lagoon/01 One.flac\"")" "two writes made"
    # Its audio changed since: the last bytes of the file.
    printf 'zz' | dd of="$f" bs=1 seek=$(($(wc -c < "$f") - 2)) conv=notrunc 2>/dev/null
    sum=$(sha256sum < "$f")

    press 'Undo the last write'
    check "$(yes_if "wait_for 10 asks")" "Undo leaves the changed file and asks"
    sleep 0.6
    vctl tree "$(question)" > "$OUT/question.tree.txt"
    shot MEM-1 undo-skip >/dev/null
    check "$(yes_if "grep -q 'Skip “03 Three.flac” in “1995 - Night Sky”?' '$OUT/question.tree.txt'")" "it says which file"
    check "$(yes_if "[ \"\$(diff -rq '$OUT/music-before' '$music' | grep -c 'Night Sky')\" = 1 ]")" "the rest of that write is undone"
    # The window is 150 high whatever it says.
    check "$(yes_if "sed -n 's/.*button \"Cancel\" at [0-9]*,\([0-9]*\) [0-9]*x\([0-9]*\).*/\1 \2/p' '$OUT/question.tree.txt' | awk '{ n++; if (\$1 + \$2 > 150) bad = 1 } END { exit !(n && !bad) }'")" "its buttons are whole in its window"
    find "$music" -type f -exec sha256sum {} + | sort > "$OUT/asked.sums"
    same() { find "$music" -type f -exec sha256sum {} + | sort | cmp -s - "$OUT/asked.sums"; }
    vctl focus "$(question)" >/dev/null; sleep 0.3; vctl key Escape >/dev/null
    check "$(yes_if "wait_for 5 not asks && same")" "Escape: no file changed"
    scheme dark; press 'Undo the last write'
    check "$(yes_if "wait_for 10 asks")" "the next Undo asks the same"
    sleep 0.6; shot MEM-1 undo-skip-dark >/dev/null
    n=$(vctl tree "$(question)" | sed -n 's/^[> ]*#\([0-9]*\) button "Skip".*/\1/p' | head -1)
    vctl act "$(question)" "$n" press >/dev/null
    check "$(yes_if "wait_for 10 has 'Now Undo goes on to the older write'")" "Skip: said, with what Undo does now"
    shot MEM-1 undo-skipped >/dev/null
    check "$(yes_if "same")" "and no file changed"
    sleep 0.8; press 'Undo the last write'
    check "$(yes_if "wait_for 10 has 'Outcome: Undone'")" "Undo takes back the write before"
    check "$(yes_if "diff -r '$OUT/music-before/Aqua Group' '$music/Aqua Group' >/dev/null")" "every file of it as it was"
    check "$(yes_if "[ \"\$(sha256sum < \"\$f\")\" = '$sum' ]")" "the skipped file as the other program left it"

    # A file of the newest write gone.
    scheme light
    genre 'Blue Lagoon' Pop funk
    genre 'Night Sky' '2 values' swing
    mv "$f" "$OUT/three.flac"
    press 'Undo the last write'
    check "$(yes_if "wait_for 10 asks")" "a file gone: Undo asks as well"
    sleep 0.6; vctl tree "$(question)" > "$OUT/gone.tree.txt"
    shot MEM-1 undo-gone >/dev/null
    check "$(yes_if "grep -q 'It is gone: moved, deleted, or its drive is out' '$OUT/gone.tree.txt'")" "it says the file is gone"
    n=$(vctl tree "$(question)" | sed -n 's/^[> ]*#\([0-9]*\) button "Skip".*/\1/p' | head -1)
    vctl act "$(question)" "$n" press >/dev/null
    check "$(yes_if "wait_for 10 has 'is gone. Now Undo goes on to the older write'")" "Skip: said"
    sleep 0.8; press 'Undo the last write'
    check "$(yes_if "wait_for 10 has 'Outcome: Undone' && diff -r '$OUT/music-before/Aqua Group' '$music/Aqua Group' >/dev/null && [ ! -e \"\$f\" ]")" "Undo takes back the write before, and makes nothing where the file was"
    spkill -x vergence-margin
    printf '%s\n' "$before" > "$HEADLESS_HOME/.config/vergence/desktop.toml"
}
