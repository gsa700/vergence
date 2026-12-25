# The Media Player's waveform. A sound Hymie plays shows its waveform in all
# the room there is, in place of the line through the file: it fills in while
# it plays, a press on it goes there, a drag too, and the next file of the
# queue has its own. A sound GStreamer plays keeps the plain line. A file
# damaged in its middle is no failed file because its waveform cannot be
# drawn. Sound goes nowhere, at the real rate.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HEADLESS_HOME
    rm -f "$home/.local/state/vergence/player-session" "$home/.local/state/vergence/player-places"
    d=$OUT/sounds; rm -rf "$d"; mkdir -p "$d"
    python3 - "$d" <<'PY' || { check 0 "the test sounds"; return; }
import array, math, random, sys, wave
def make(path, secs, loud):
    random.seed(7)
    rate = 22050
    a = array.array("h")
    for i in range(int(secs * rate)):
        t = i / rate
        v = loud(t / secs) * (0.55 + 0.45 * math.sin(t * 5.1)) * random.uniform(-1, 1)
        a.append(int(v * 32000)); a.append(int(v * 0.6 * 32000))
    w = wave.open(path, "wb"); w.setnchannels(2); w.setsampwidth(2); w.setframerate(rate); w.writeframes(a.tobytes()); w.close()
make(sys.argv[1] + "/01 Quiet then loud.wav", 90, lambda f: 0.15 + 0.8 * f)
make(sys.argv[1] + "/02 Short.wav", 4, lambda f: 0.9 - 0.8 * f)
PY
    cp "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$d/03 Cover.flac"
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    win() { vctl windows | grep '"vergence-player"' | head -1 | cut -d' ' -f1; }
    tree() { vctl tree "$(win)"; }
    shown() { i=0; while ! tree | grep -q "$1" && [ $i -lt "${2:-80}" ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # The time played, in whole seconds.
    at() { tree | sed -nE 's/.*slider "Position" = "([0-9]+).*/\1/p' | head -1; }

    vctl spawn "$run $TARGET/vergence-player '$d/01 Quiet then loud.wav'" >/dev/null
    wait_for 12 win_up vergence-player || { check 0 "the player opened"; return; }
    check "$(yes_if "shown 'Waveform\"' 60")" "a sound opened: its waveform, whole a moment later while it plays"
    a=$(at)
    check "$(yes_if "[ ${a:-99} -le 8 ]")" "(at ${a}s of 90)"
    check "$(yes_if "[ $(tree | grep -c 'slider \"Position\"') = 1 ]")" "one position, the waveform: no line under it"
    # Its place on the screen, for the pointer.
    vctl windows > "$OUT/windows.txt"; tree > "$OUT/tree.txt"
    set -- $(win_geo "01 Quiet then loud.wav")
    p=$(sed -nE 's/.*slider "Position".* at (-?[0-9.]+),(-?[0-9.]+) ([0-9.]+)x([0-9.]+).*/\1 \2 \3 \4/p' "$OUT/tree.txt" | head -1)
    echo "  .. the window at $*, the waveform at $p"
    check "$(yes_if "[ ${p##* } -gt 200 ]")" "with no cover it has the room (its height)"
    # to <part>: the pointer on the waveform there.
    wx=$1; wy=$2
    to() { vctl pointer $(echo "$p" | awk -v f="$1" -v x="$wx" -v y="$wy" '{ printf "%d %d", x + $1 + 8 + ($3 - 16) * f, y + $2 + $4 / 2 }') >/dev/null; sleep 0.3; }
    vctl key space >/dev/null; sleep 0.5
    to 0.5; vctl press left >/dev/null; sleep 0.2; vctl release left >/dev/null; sleep 0.8
    a=$(at)
    check "$(yes_if "[ ${a:-0} -ge 44 ] && [ ${a:-0} -le 46 ]")" "pressed in its middle: there (${a}s of 90)"
    shot MEM-1 middle >/dev/null
    vctl press left >/dev/null; sleep 0.2; to 0.6; to 0.75; vctl release left >/dev/null; sleep 0.8
    a=$(at)
    check "$(yes_if "[ ${a:-0} -ge 66 ] && [ ${a:-0} -le 69 ]")" "dragged on to three quarters: there (${a}s)"
    vctl key Left >/dev/null; sleep 0.8
    b=$(at)
    check "$(yes_if "[ ${b:-0} -ge $((a - 11)) ] && [ ${b:-0} -le $((a - 9)) ]")" "Left goes ten seconds back, as before (${b}s)"

    vctl spawn "$run $TARGET/vergence-player '$d/02 Short.wav' '$d/03 Cover.flac'" >/dev/null
    check "$(yes_if "shown 'label \"02 Short.wav\"' 60 && shown 'Waveform\"' 30")" "a short one, with another after it"
    shot MEM-1 short >/dev/null
    check "$(yes_if "shown 'label \"Test Tone\"' 90 && shown 'Cover art' 30 && shown 'Waveform\"' 30")" "the next, without a gap: its title, its cover and a waveform of its own"
    size=$(tree | sed -nE 's/.*picture "Cover art" at -?[0-9.]+,-?[0-9.]+ ([0-9]+)x([0-9]+).*/\1 \2/p' | head -1)
    set -- $size; check "$(yes_if "[ ${1:-0} -ge 900 ] && [ ${2:-0} -ge 600 ]")" "the cover is behind the whole window ($size)"
    shot MEM-1 cover >/dev/null

    # On a screen scaled to 167%, a light window behind: the player is one
    # sheet. Its parts each had a ground of their own, and what is behind
    # showed as a line where two of them met inside a pixel.
    vctl scale MEM-1 1.6666666667 >/dev/null; sleep 1.5
    vctl spawn "$run $TARGET/vergence-files $d" >/dev/null
    wait_for 12 win_up vergence-files; sleep 1.5
    vctl move "$(app_index vergence-files)" 100 60 >/dev/null; sleep 0.5
    vctl spawn "$run $TARGET/vergence-player '$d/01 Quiet then loud.wav'" >/dev/null
    shown 'label "01 Quiet then loud.wav"' 60; sleep 1
    vctl focus "$(win)" >/dev/null; sleep 0.3
    for at in "101 37" "120 41"; do
        vctl move "$(win)" $at >/dev/null; sleep 1
        set -- $(win_geo "01 Quiet then loud.wav")
        foot=$(tree | sed -nE 's/.*slider "Position".* at -?[0-9.]+,(-?[0-9.]+) [0-9.]+x([0-9.]+).*/\1 \2/p' | awk '{ print $1 + $2 }')
        pic=$(shot MEM-1 "sheet-$1")
        worst=$(python3 - "$ROOT/tools/display-suite" "$pic" "$1" "$2" "$4" "$foot" <<'PY'
import sys
sys.dont_write_bytecode = True
sys.path.insert(0, sys.argv[1])
import region
got = region.read(sys.argv[2])
w, h, bpp, rows = got[0], got[1], got[2], got[3]
x, y, tall, foot = map(float, sys.argv[3:7])
s = 5 / 3
col = int((x + 240) * s) * bpp
# (The tree counts from the title bar's top, the window from under it.)
ys = range(int((y - 36 + foot + 2) * s), int((y + tall - 6) * s))
px = [tuple(rows[r][col:col + 3]) for r in ys if r < h]
mid = sorted(px)[len(px) // 2]
print(max(max(abs(a - b) for a, b in zip(p, mid)) for p in px) if px else 999)
PY
)
        check "$(yes_if "[ ${worst:-999} -le 2 ]")" "at $1,$2: nothing behind shows through between its parts (off by ${worst:-?} of 255)"
    done
    kill "$(vctl windows | grep '"vergence-files"' | head -1 | sed -n -E 's/.* pid ([0-9]+).*/\1/p')" 2>/dev/null
    vctl scale MEM-1 1 >/dev/null; sleep 1

    # Damaged past its start.
    python3 - "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$d/04 Damaged.flac" <<'PY'
import sys
b = bytearray(open(sys.argv[1], "rb").read())
for i in range(len(b) * 3 // 4, len(b) * 3 // 4 + 400): b[i] ^= 0x5a
open(sys.argv[2], "wb").write(b)
PY
    vctl spawn "$run $TARGET/vergence-player '$d/04 Damaged.flac'" >/dev/null
    sleep 0.6; tree > "$OUT/damaged.txt"
    check "$(yes_if "! grep -q 'cannot be played' '$OUT/damaged.txt'")" "a file damaged further on: opened, not refused"
    # At rest nothing but the waveform reads that far: the preview, not
    # playing by itself, shows the sound without an error.
    mkdir -p "$home/.config/vergence" "$OUT/damaged"; mv "$d/04 Damaged.flac" "$OUT/damaged/"
    # (The home is the next scenario's too: put back after.)
    cfg=$home/.config/vergence/desktop.toml
    cp "$cfg" "$OUT/desktop.toml.before" 2>/dev/null || : > "$OUT/desktop.toml.before"
    if grep -q '^\[files\]' "$cfg"; then sed -i '/^preview-autoplay/d; /^\[files\]/a preview-autoplay = false' "$cfg"
    else printf '\n[files]\npreview-autoplay = false\n' >> "$cfg"; fi
    vctl spawn "$run $TARGET/vergence-files $OUT/damaged" >/dev/null
    wait_for 12 win_up vergence-files; sleep 1.5
    w=$(app_index vergence-files)
    vctl act "$w" "$(vctl tree "$w" | grep -F '04 Damaged.flac' | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null; sleep 0.4
    vctl focus "$w" >/dev/null; vctl key space >/dev/null; sleep 2
    vctl tree "$(vctl windows | grep 'kind=Dialog' | grep '"vergence-files"' | head -1 | cut -d' ' -f1)" | awk '/^window / { on = index($0, "04 Damaged.flac") > 0 } on' > "$OUT/resting.txt"
    cp "$OUT/desktop.toml.before" "$cfg"
    check "$(yes_if "grep -q 'button \"Play\"' '$OUT/resting.txt' && ! grep -q 'reserved subframe' '$OUT/resting.txt'")" "previewed at rest: its waveform missing is no error"
    shot MEM-1 resting >/dev/null
    kill "$(vctl windows | grep '"vergence-player"' | head -1 | sed -n -E 's/.* pid ([0-9]+).*/\1/p')" 2>/dev/null
    sleep 0.3
}
