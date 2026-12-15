# Editor milestone 3, step 4: recent files. Edit adds every file it opens
# to the desktop's recent files (newest first; the state file the Open
# dialog and Files read). Settings > Privacy > Recent Files' switch turned
# off forgets them and keeps nothing more: a file opened after is not
# added, and the switch reads off. The profile is left as found.
scenario() {
    d=$OUT/files
    rm -rf "$d"
    mkdir -p "$d"
    for f in one two three four; do echo "$f" > "$d/$f.txt"; done
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    [ -f "$cfg" ] && sed -i '/^recent-files = /d' "$cfg"
    kept=$(cat "$cfg" 2>/dev/null)
    state=$HEADLESS_HOME/.local/state/vergence/file-dialog
    rm -f "$state"
    headless "1920x1080 531x299@60" || { check 0 headless; return; }
    for f in one two three; do
        vctl spawn "$TARGET/vergence-edit $d/$f.txt" >/dev/null; sleep 1.5
    done
    got=$(grep '^file' "$state" 2>/dev/null | cut -f2 | xargs -n1 basename 2>/dev/null | tr '\n' ' ')
    check "$(yes_if "[ \"$got\" = 'three.txt two.txt one.txt ' ]")" "Edit adds what it opens, newest first ($got)"
    vctl spawn "$TARGET/vergence-settings --page recentfiles" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-settings"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    check "$(yes_if "vctl tree | grep -q '3 files are kept'")" "Settings says how many are kept"
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    n=$(vctl find "* > switch:Remember recently used files" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$w" "$n" press >/dev/null; sleep 1.5
    rm -f "$SHOTS/window-$w.png"; vctl picture "$w" >/dev/null
    i=0; while [ ! -s "$SHOTS/window-$w.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 0.3; cp "$SHOTS/window-$w.png" "$OUT/settings-recent-off.png" 2>/dev/null
    check "$(yes_if "! grep -q '^file' \"$state\"")" "off: what was kept is forgotten"
    check "$(yes_if "grep -q 'recent-files = false' \"$cfg\"")" "off: written to desktop.toml"
    vctl spawn "$TARGET/vergence-edit $d/four.txt" >/dev/null; sleep 1.5
    check "$(yes_if "! grep -q '^file' \"$state\"")" "off: a file opened after is not added"
    for p in $(spgrep vergence-edit) $(spgrep -f vergence-settings); do kill "$p" 2>/dev/null; done
    sleep 0.5
    printf '%s\n' "$kept" > "$cfg"
}
