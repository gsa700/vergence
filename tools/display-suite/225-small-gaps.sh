# Small gaps of the keyboard audit. Escape lets go of a search (Settings,
# System Monitor); Ctrl+F reaches File Viewer's search, and Space and
# Backspace there are the field's, not Preview and Up a folder; Reader goes
# round its documents with Ctrl+Tab.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    val() { vctl tree | grep -F "field \"$1\"" | head -1 | sed -E 's/.* = "([^"]*)".*/\1/'; }
    is() { [ "$(val "$1")" = "$2" ]; }
    pids() { vctl windows | grep "\"$1\"" | sed -E 's/.* pid ([0-9]+).*/\1/' | sort -u; }
    stop() { for pid in $(pids "$1"); do case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac; done; sleep 0.5; }
    search() { # search <program> <its name> <field>
        vctl spawn "$TARGET/$1" >/dev/null
        wait_for 10 win_up "$1"; sleep 2
        vctl focus "$(first "$1")" >/dev/null; sleep 0.3
        vctl key ctrl+f >/dev/null; sleep 0.5
        vctl type "mou" >/dev/null
        check "$(yes_if "wait_for 5 is '$3' mou")" "$2: Ctrl+F, and what is typed is searched for ($(val "$3"))"
        vctl key Escape >/dev/null
        check "$(yes_if "wait_for 5 is '$3' ''")" "$2: Escape lets go of the search"
        stop "$1"
    }
    search vergence-settings Settings "Search settings"
    search vergence-hw "System Monitor" "Search processes"

    d=$OUT/gaps; rm -rf "$d"; mkdir -p "$d/inner"; : > "$d/a b.txt"
    vctl spawn "$TARGET/vergence-files $d" >/dev/null
    wait_for 10 win_up vergence-files; sleep 1.5
    vctl focus "$(first vergence-files)" >/dev/null; sleep 0.3
    vctl key ctrl+f >/dev/null; sleep 0.5
    vctl type "a" >/dev/null; vctl key space >/dev/null; vctl type "b" >/dev/null
    check "$(yes_if "wait_for 5 is Search 'a b'")" "File Viewer: Ctrl+F, and Space is typed into the search ($(val Search))"
    vctl key BackSpace >/dev/null
    check "$(yes_if "wait_for 5 is Search 'a '")" "Backspace rubs out there ($(val Search))"
    check "$(yes_if "vctl tree | grep -qF '\"a b.txt\"'")" "and the folder is still the one shown"
    stop vergence-files

    rm -f "$HEADLESS_HOME/.local/state/vergence/reader-places" "$HEADLESS_HOME/.local/state/vergence/reader-session"
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-reader $ROOT/docs/Vergence-Whitepaper.pdf $ROOT/docs/Vergence-17-Days.pdf" >/dev/null
    wait_for 10 win_up vergence-reader; sleep 3
    vctl focus "$(first vergence-reader)" >/dev/null; sleep 0.3
    pages() { vctl find "* > drawing:Pages" | sed -E 's/.*= "([^"]*)".*/\1/' | sed -E 's/,.*//'; }
    one=$(pages)
    vctl key ctrl+Tab >/dev/null; sleep 1.5
    two=$(pages)
    check "$(yes_if "[ -n '$one' ] && [ -n '$two' ] && [ '$one' != '$two' ]")" "Reader: Ctrl+Tab goes to the other document ($one, then $two)"
    vctl key ctrl+shift+Tab >/dev/null; sleep 1.5
    check "$(yes_if "[ \"\$(pages)\" = '$one' ]")" "and Ctrl+Shift+Tab back ($(pages))"
    stop vergence-reader
}
