# A sound file damaged part way: the Media Player plays up to the damage, says
# where it stopped and why, and still offers Play, the line through the file
# and the ten-second steps, so what is past the damage can be heard. A file
# that never opened offers none of them. Sound goes nowhere, at the real rate.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/player-session" "$home/.local/state/vergence/player-places"
    d=$OUT/sounds; rm -rf "$d"; mkdir -p "$d"
    # A FLAC of forty seconds, its samples stored as they are, one frame at
    # three seconds damaged; and one damaged from its first byte on.
    python3 - "$d" <<'PY' || { check 0 "the test sounds"; return; }
import math, struct, sys
def crc(data, poly, bits):
    c, top, mask = 0, 1 << (bits - 1), (1 << bits) - 1
    for b in data:
        c ^= b << (bits - 8)
        for _ in range(8): c = ((c << 1) ^ poly if c & top else c << 1) & mask
    return c
rate, size, n = 8000, 4000, 80
info = struct.pack(">HH", size, size) + bytes(6) + ((rate << 44) | (15 << 36) | (size * n)).to_bytes(8, "big") + bytes(16)
out = bytearray(b"fLaC" + bytes([0x80, 0, 0, 34]) + info)
for i in range(n):
    # Blocks of a size said in two bytes, 8 kHz, mono, 16 bits.
    head = bytes([0xFF, 0xF8, 0x74, 0x08, i]) + struct.pack(">H", size - 1)
    head += bytes([crc(head, 0x07, 8)])
    body = b"\x02" + b"".join(struct.pack(">h", int(9000 * math.sin((i * size + j) * 0.3))) for j in range(size))
    frame = bytearray(head + body)
    frame += struct.pack(">H", crc(frame, 0x8005, 16))
    if i == 6: frame[2000] ^= 0x55
    out += frame
open(sys.argv[1] + "/01 Scratched.flac", "wb").write(out)
open(sys.argv[1] + "/02 Not a sound.flac", "wb").write(b"fLaC" + b"\x5a" * 5000)
PY
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    win() { vctl windows | grep '"vergence-player"' | head -1 | cut -d' ' -f1; }
    tree() { vctl tree "$(win)"; }
    shown() { i=0; while ! tree | grep -q "$1" && [ $i -lt "$2" ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    at() { tree | sed -nE 's/.*slider "Position" = "([0-9]+).*/\1/p' | head -1; }

    vctl spawn "$run $TARGET/vergence-player '$d/01 Scratched.flac'" >/dev/null
    wait_for 12 win_up vergence-player || { check 0 "the player opened"; return; }
    check "$(yes_if "shown 'stopped at 0:0[23]' 100")" "it plays up to the damage and says where it stopped"
    tree > "$OUT/stopped.txt"; shot MEM-1 stopped >/dev/null
    check "$(yes_if "! grep -q 'cannot be played' '$OUT/stopped.txt'")" "not called a file that cannot be played"
    check "$(yes_if "grep -q 'slider \"Position\"' '$OUT/stopped.txt'")" "the line through the file is there"
    for b in Play "Back ten seconds" "Forward ten seconds"; do
        check "$(yes_if "grep -q 'button \"$b\" at' '$OUT/stopped.txt'")" "$b is offered"
    done
    vctl focus "$(win)" >/dev/null; sleep 0.3
    vctl key Right >/dev/null; sleep 1
    a=$(at); tree > "$OUT/past.txt"
    check "$(yes_if "[ ${a:-0} -ge 12 ] && [ ${a:-0} -le 13 ]")" "Right goes ten seconds on, past the damage (at ${a}s)"
    check "$(yes_if "! grep -q 'stopped at' '$OUT/past.txt'")" "and the trouble is over"
    vctl act "$(win)" "$(grep 'button "Play"' "$OUT/past.txt" | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null; sleep 2.5
    b=$(at); tree > "$OUT/playing.txt"; shot MEM-1 playing >/dev/null
    check "$(yes_if "[ ${b:-0} -gt ${a:-0} ] && grep -q 'button \"Pause\"' '$OUT/playing.txt'")" "Play goes on from there (${b}s)"

    vctl spawn "$run $TARGET/vergence-player '$d/02 Not a sound.flac'" >/dev/null
    check "$(yes_if "shown 'cannot be played' 100")" "a file that never opened cannot be played"
    tree > "$OUT/never.txt"; shot MEM-1 never >/dev/null
    check "$(yes_if "! grep -q 'slider \"Position\"' '$OUT/never.txt'")" "and has no line to seek on"
    check "$(yes_if "grep -q 'button \"Play\" \[off\]' '$OUT/never.txt'")" "nor Play"
    kill "$(vctl windows | grep '"vergence-player"' | head -1 | sed -n -E 's/.* pid ([0-9]+).*/\1/p')" 2>/dev/null
    sleep 0.3
}
