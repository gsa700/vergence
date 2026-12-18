# Shift+Tab goes back: with Shift held the keyboard sends a symbol of its own
# (ISO_Left_Tab), which the toolkit's controls did not take for Tab, so the
# focus never went back.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    win() { vctl windows | grep '"vergence-calc"' | head -1 | cut -d' ' -f1; }
    on() { vctl focused | sed -nE 's/.* button "([^"]*)" \[focused\].*/\1/p' | head -1; }
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1.5
    vctl focus "$(win)" >/dev/null; sleep 0.3
    vctl key Tab >/dev/null; sleep 0.3
    first=$(on)
    vctl key Tab >/dev/null; sleep 0.3
    second=$(on)
    check "$(yes_if "[ -n '$first' ] && [ -n '$second' ] && [ '$first' != '$second' ]")" "Tab goes on ($first, then $second)"
    vctl key shift+Tab >/dev/null; sleep 0.3
    check "$(yes_if "[ \"\$(on)\" = '$first' ]")" "Shift+Tab goes back to $first ($(on))"
    pid=$(vctl windows | grep '"vergence-calc"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
