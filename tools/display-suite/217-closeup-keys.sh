# Close-Up's keys as every app's: F11 gives the picture the whole screen
# (F does too) and Ctrl+0 is the actual size (0 alone is the fit).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/closeup-session"
    d=$OUT/pictures; rm -rf "$d"; mkdir -p "$d"
    cp "$ROOT/docs/screenshots/desktop.jpg" "$d/a.jpg"
    key() { vctl focus "$(win_index vergence-closeup)" >/dev/null; vctl key "$1" >/dev/null; }
    whole() { [ "$(win_geo a.jpg | cut -d' ' -f3,4)" = '1920 1080' ]; }
    pct() { vctl tree | grep -oE 'label "[0-9]+%"' | head -1 | grep -oE '[0-9]+'; }
    is_pct() { [ "$(pct)" = "$1" ]; }
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-closeup $d/a.jpg" >/dev/null
    wait_for 10 win_up vergence-closeup; sleep 2
    check "$(yes_if '! whole')" "the picture opens in a window"
    key F11
    check "$(yes_if 'wait_for 5 whole')" "F11: the whole screen"
    key Escape
    check "$(yes_if 'wait_for 5 not whole')" "Escape: back in its window"
    # Fitted, the status line gives no percent; at a size of its own it does.
    fitted() { [ -z "$(pct)" ]; }
    check "$(yes_if 'fitted')" "it opens fitted to the window"
    key ctrl+0
    check "$(yes_if 'wait_for 5 is_pct 100')" "Ctrl+0: the actual size ($(pct)%)"
    key 0
    check "$(yes_if 'wait_for 5 fitted')" "0: the fit again"
    pid=$(vctl windows | grep '"vergence-closeup"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
