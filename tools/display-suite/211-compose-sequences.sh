# Settings > Keyboard > Show Sequences…: the Compose key's sequences, read
# from this computer's compose table, as typed with the key chosen (Right
# Alt here); a search finds by keys, name or character; a click copies the
# character. Skipped where the machine has no compose table.
scenario() {
    [ -f /usr/share/X11/locale/compose.dir ] || { echo "  skip no compose table"; check 1 "skipped: no compose table"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    sed -i '/^\[keyboard\]/,/^\[/{/^\[keyboard\]/d;/^[a-z-]* = /d}' "$cfg"
    printf '\n[keyboard]\ncompose = "right-alt"\n' >> "$cfg"
    vctl spawn "$TARGET/vergence-settings --page keyboard" >/dev/null
    tree() { vctl tree; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    check "$(yes_if 'has "button \"Show Compose sequences\""')" "Show Sequences… beside the Compose key"
    # Its window's number, once it is among the windows: the tree is there a
    # moment before the window is, and a press sent to no window went nowhere
    # (the sheet that now and then never came).
    wait_for 10 win_up vergence-settings
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    # The server takes the Compose key from desktop.toml a moment after the
    # window shows, and the page is told again then: a press in between
    # can be lost, so wait for it, and press again if the sheet is not up.
    i=0; while ! grep -aq 'keyboard: options "compose:ralt"' "$HEADLESS/server.log" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.3
    # Each press's answer is kept: when the sheet does not come (seen now and
    # then in a full run, never alone), the log says whether the press
    # reached the button, whether Settings still answers, and what it shows.
    said=""
    for _ in 1 2; do
        n=$(node 'button "Show Compose sequences"')
        a=$(vctl act "$w" "$n" press); sleep 0.3
        # What the press was answered with, word for word: one that got no
        # "act N: sent" back was never sent to the window.
        ser=$(echo "$a" | sed -nE 's/^act ([0-9]+):.*/\1/p')
        said="$said [window $w node $n: '$a'$([ -n "$ser" ] && echo "; $(vctl acted "$ser" 2>&1 | head -1)")]"
        i=0; while ! tree | grep -q "Press Right Alt, let go" && [ $i -lt 30 ]; do sleep 0.1; i=$((i + 1)); done
        tree | grep -q "Press Right Alt, let go" && break
    done
    if ! has "Press Right Alt, let go"; then
        echo "  the presses:$said"
        echo "  Settings: $(vctl running 2>&1 | grep -a settings | tr '\t' ' ')"
        echo "  windows: $(vctl windows | grep -a native | cut -c1-70 | tr '\n' '|')"
        echo "  it shows:"; tree | grep -aE 'button|field|label' | head -12 | cut -c1-150
        shot MEM-1 compose-sheet-missing >/dev/null
        check 0 "the sheet says how, with the key chosen"
        return
    fi
    check 1 "the sheet says how, with the key chosen"
    shot MEM-1 compose-sheet >/dev/null
    # The sheet lays out only the rows near the view, and © is far down
    # under Symbols: a search by its keys brings it up.
    f=$(node 'text field "Search Compose sequences"')
    vctl act "$w" "$f" set "o c" >/dev/null
    check "$(yes_if 'has "button \"©: Right Alt, then o c\""')" "a search by keys: © is Right Alt, then o c"
    vctl act "$w" "$f" set "euro" >/dev/null
    check "$(yes_if 'has "button \"€: Right Alt, then"')" "a search by name finds €"
    check "$(yes_if '! tree | grep -q "button \"©: "')" "and nothing else"
    vctl act "$w" "$(node 'button "€: ')" press >/dev/null
    check "$(yes_if 'has "Copied € to the clipboard."')" "a click copies it, and says so"
    check "$(yes_if "vctl clipboard | grep -q 'native client'")" "the clipboard has it"
    vctl act "$w" "$f" set "zzzz" >/dev/null
    check "$(yes_if 'has "No sequence matches."')" "a search that finds nothing says so"
}
