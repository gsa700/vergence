# Ctrl+F and Ctrl+W where they did nothing: Settings and System Monitor
# each have a search field, and Find puts the keyboard in it; a window with
# no tabs closes with Ctrl+W (Settings, System Monitor, Force Quit, Marginal, AlbumWall).
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    in_field() { vctl focused | grep -qF "field \"$1\""; }
    pid_of() { vctl windows | grep "\"$1\"" | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    one() { # one <program> <its name> <search field, or "">
        vctl spawn "$TARGET/$1" >/dev/null
        wait_for 10 win_up "$1"; sleep 2
        pid=$(pid_of "$1")
        vctl focus "$(first "$1")" >/dev/null; sleep 0.3
        if [ -n "$3" ]; then
            vctl key ctrl+f >/dev/null
            check "$(yes_if "wait_for 5 in_field '$3'")" "$2: Ctrl+F goes to $3"
        fi
        vctl key ctrl+w >/dev/null
        check "$(yes_if "wait_for 8 not win_up $1")" "$2: Ctrl+W closes the window"
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.5
    }
    one vergence-settings Settings "Search settings"
    one vergence-hw "System Monitor" "Search processes"
    one vergence-quit "Force Quit" ""
    one vergence-marginal Marginal ""
    one vergence-albumwall AlbumWall ""
}
