# The screens' settings are kept in a file of their own. A [displays] table
# written into desktop.toml (an older file's, or one put there by hand) is
# moved to displays.toml beside it by the display server, and desktop.toml is
# left without it; the other settings stay where they were.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    own=$HEADLESS_HOME/.config/vergence/displays.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    rm -f "$own"
    printf '\n[displays]\nprimary = "no-such-screen"\n\n[[displays.screen]]\nid = "no-such-screen"\nlabel = "A screen"\n' >> "$cfg"
    wait_for 10 test -s "$own"
    check "$(yes_if "grep -q '^primary = \"no-such-screen\"' '$own' && grep -q '^\\[\\[screen\\]\\]' '$own'")" "the screens' settings are moved to their own file ($(head -1 "$own" 2>/dev/null))"
    # Taken out only once the new file is whole: a moment later.
    left_out() { ! grep -q displays "$cfg"; }
    wait_for 10 left_out
    check "$(yes_if "! grep -q 'displays' '$cfg'")" "and desktop.toml is left without them"
    check "$(yes_if "grep -q '^\\[remote\\]' '$cfg' && grep -q '^\\[wayland\\]' '$cfg'")" "the other settings stay in desktop.toml"
    # The session goes on as it was: a window still opens.
    vctl spawn "$TARGET/vergence-calc" > /dev/null
    wait_for 10 win_up vergence-calc
    check "$(yes_if "win_up vergence-calc")" "and the session goes on"
    pid=$(vctl windows | grep '"vergence-calc"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    rm -f "$own" "$(dirname "$cfg")/.displays.toml.good"
    printf '%s\n' "$kept" > "$cfg"
}
