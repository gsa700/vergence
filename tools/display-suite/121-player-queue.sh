# Media player milestone 1, the queue: a folder opened in the player is its
# sound files queued by name, listed at the window's side; they play one
# after another by themselves (through Hymie, without a gap). Previous goes
# to the file before; a file pressed in the list plays, with its title and
# cover; started again with --queue, the one player adds the file after the
# others. Sound goes nowhere, at the real rate.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    home=$HOME/.cache/vergence-headless/home
    rm -f "$home/.local/state/vergence/player-session" "$home/.local/state/vergence/player-places"
    d=$OUT/album
    rm -rf "$d"
    mkdir -p "$d"
    cp "$ROOT/crates/vergence-hymie/fixtures/tone16.flac" "$d/01.flac"
    cp "$ROOT/crates/vergence-hymie/fixtures/tone44.mp3" "$d/02.mp3"
    # Ten seconds of silence as a WAV (8 kHz mono 16-bit).
    { printf 'RIFF\044\161\002\000WAVEfmt \020\000\000\000\001\000\001\000\100\037\000\000\200\076\000\000\002\000\020\000data\000\161\002\000'; head -c 160000 /dev/zero; } > "$d/03.wav"
    cp "$ROOT/crates/vergence-hymie/fixtures/tone24.flac" "$OUT/extra.flac"
    run="env VERGENCE_SOUND_OFF=pace PATH=$TARGET:/usr/local/bin:/usr/bin:/bin"
    # The player's part of `vctl tree`.
    tree() { vctl tree | awk '/^window / { on = index($0, "vergence-player") > 0 } on'; }
    # shown <pattern> [tenths]: the player's tree shows it.
    shown() { i=0; while ! tree | grep -q "$1" && [ $i -lt "${2:-80}" ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    # press <button's name>
    press() {
        w=$(vctl windows | grep '"vergence-player"' | head -1 | cut -d' ' -f1)
        n=$(vctl tree "$w" | grep "button \"$1\"" | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl act "$w" "$n" press >/dev/null
    }

    vctl spawn "$run $TARGET/vergence-player $d" >/dev/null
    shown 'button "Play 03.wav"'
    check "$(yes_if "[ \$(tree | grep -c 'button \"Play 0[123]\\.') = 3 ]")" "a folder opened: its three sound files queued, by name"
    check "$(yes_if "shown 'button \"Play 03.wav\" \\[selected\\]' 120 && tree | grep -q 'button \"Pause\"'")" "they play one after another by themselves: the third, after the first two"
    shot MEM-1 queue >/dev/null
    press Previous
    check "$(yes_if "shown 'button \"Play 02.mp3\" \\[selected\\]' 40")" "Previous: the file before plays"
    press "Play 01.flac"
    check "$(yes_if "shown 'button \"Play 01.flac\" \\[selected\\]' 40 && shown 'label \"Test Tone\"' 40")" "a file pressed in the list plays, under its own title"
    check "$(yes_if "shown 'Cover art' 40")" "with its cover"
    vctl spawn "$run $TARGET/vergence-player --queue $OUT/extra.flac" >/dev/null
    check "$(yes_if "shown 'button \"Play extra.flac\"' 60 && [ \$(tree | grep -c 'button \"Play [0-9a-z]*\\.') = 4 ] && [ \$(vctl windows | grep -c '\"vergence-player\"') = 1 ]")" "started again with --queue: the file goes after the others, in the one player"
    check "$(yes_if "! tree | grep -q 'button \"Play extra.flac\" \\[selected\\]' || shown 'button \"Play 03.wav\"' 1")" "what was playing went on"
    kill "$(vctl windows | grep '"vergence-player"' | head -1 | sed -n -E 's/.* pid ([0-9]+).*/\1/p')" 2>/dev/null
    sleep 0.5
}
