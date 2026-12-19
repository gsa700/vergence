# Reader's keys as every app's: Ctrl+0 is the actual size (0 alone the fit
# to the width), R and Shift+R turn the pages as in Close-Up (Ctrl+R and
# Ctrl+L are other apps' reload and place field), Ctrl+F finds and Escape
# lets go of it, Ctrl+W closes the document.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/reader-places" "$HEADLESS_HOME/.local/state/vergence/reader-session"
    doc=$ROOT/docs/Vergence-Whitepaper.pdf
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $doc" >/dev/null
    wait_for 10 win_up vergence-reader; sleep 2.5
    vctl focus "$(vctl windows | grep '"vergence-reader"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    pages() { vctl find "* > drawing:Pages" | sed -E 's/.*= "([^"]*)".*/\1/'; }
    says() { pages | grep -q "$1"; }
    finding() { vctl tree | grep -q 'field "Find"'; }
    check "$(yes_if 'wait_for 8 says "(width)"')" "Reader opens fitted to the width: $(pages)"
    vctl key ctrl+0 >/dev/null
    check "$(yes_if 'wait_for 5 says ", 100%$"')" "Ctrl+0: the actual size ($(pages))"
    vctl key 0 >/dev/null
    check "$(yes_if 'wait_for 5 says "(width)"')" "0: the fit to the width again"
    vctl key r >/dev/null
    check "$(yes_if 'wait_for 5 says "turned 90"')" "R turns right ($(pages))"
    vctl key shift+r >/dev/null
    check "$(yes_if 'wait_for 5 not says turned')" "Shift+R turns back left"
    vctl key ctrl+r >/dev/null; sleep 0.8
    check "$(yes_if '! says turned')" "Ctrl+R turns nothing"
    vctl key ctrl+f >/dev/null
    check "$(yes_if 'wait_for 5 finding')" "Ctrl+F: the Find field"
    vctl key Escape >/dev/null
    check "$(yes_if 'wait_for 5 not finding')" "Escape lets go of it"
    vctl key ctrl+w >/dev/null
    check "$(yes_if 'wait_for 8 not win_up vergence-reader')" "Ctrl+W closes the document, and its window with it"
    pid=$(vctl windows | grep '"vergence-reader"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
