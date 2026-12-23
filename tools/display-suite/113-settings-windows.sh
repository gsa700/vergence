# Uniformity milestone 1, the settings window: today's forms side by side
# before one toolkit part replaces them. AlbumWall's and Navigate's
# windows of pages (each page pictured), the toolkit's one-page prefs
# (Terminal, Edit, Calculator), and Settings itself, in light and dark.
# Checks only that each window opens by its title; the pictures are the
# sheet's.
scenario() {
    home=$HEADLESS_HOME
    cfg=$home/.config/vergence/desktop.toml
    kept=$(cat "$cfg" 2>/dev/null)
    node() { vctl tree "$1" | grep -F "$2" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    line() { vctl windows | grep "\"$1\"" | head -1; }
    wait_for() { i=0; while [ -z "$(line "$1")" ] && [ $i -lt 80 ]; do sleep 0.2; i=$((i + 1)); done; [ -n "$(line "$1")" ]; }
    # Stops only what this scenario started: the window's own pid.
    stop() {
        pid=$(line "$1" | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
        sleep 0.5
    }
    # A window's picture by its line's index (Settings titles its window
    # after the page shown), to $OUT/<name>.png.
    pic() {
        idx=$(line "$1" | cut -d' ' -f1)
        rm -f "$SHOTS/window-$idx.png"
        vctl picture "$idx" >/dev/null
        i=0; while [ ! -s "$SHOTS/window-$idx.png" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
        sleep 0.3
        cp "$SHOTS/window-$idx.png" "$OUT/$2.png"
    }
    # settings <app id> <command> <settings title> <name> [page...]
    settings() {
        id=$1 cmd=$2 title=$3 name=$4
        shift 4
        vctl spawn "$cmd" >/dev/null
        wait_for "$id" || { check 0 "$style: $id opened"; return; }
        sleep 2
        vctl focus "$(line "$id" | cut -d' ' -f1)" >/dev/null; sleep 0.3
        vctl key ctrl+, >/dev/null
        if wait_for "$title"; then
            check 1 "$style: Ctrl+, opens $title"
            sleep 1
            picture "$title" "$name-$style" >/dev/null
            if [ $# -gt 0 ]; then
                tall=$(line "$title" | sed -E 's/.* height: ([0-9]+) \}.*/\1/')
                check "$(yes_if "[ '${tall:-0}' -ge 640 ]")" "$style: $title opens tall enough for its pages ($tall)"
            fi
            for page in "$@"; do
                p=$(line "$title" | cut -d' ' -f1)
                n=$(node "$p" "button \"page: $page\"")
                check "$(yes_if "[ -n '$n' ]")" "$style: $title has a page $page"
                [ -n "$n" ] || continue
                vctl act "$p" "$n" press >/dev/null; sleep 0.8
                check "$(yes_if "vctl tree $p | grep -F 'button \"page: $page\"' | grep -q selected")" \
                    "$style: $title › $page chosen"
                f=$name-$(echo "$page" | tr 'A-Z &' 'a-z--' | tr -s -)-$style
                picture "$title" "$f" >/dev/null
                check "$(yes_if "! cmp -s '$OUT/$f.png' '$OUT/$name-$style.png'")" "$style: $title › $page shown"
            done
            stop "$title"
        else
            check 0 "$style: Ctrl+, opens $title"
        fi
        stop "$id"
    }
    for style in light dark; do
        # Each window opens on the page it was last left on: forgotten, so
        # the first picture is each one's first page.
        rm -f "$home/.local/state/vergence/settings-windows.toml"
        printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' > "$cfg"
        printf '\n[appearance]\ncolor-scheme = "%s"\n' "$style" >> "$cfg"
        headless "1920x1080 531x299@60" || { check 0 "headless session ($style)"; continue; }
        settings vergence-albumwall "env VERGENCE_SOUND_OFF=pace $TARGET/vergence-albumwall" "AlbumWall Settings" albumwall \
            Playback Appearance "Keys and search"
        if [ -n "$WEBKIT_LIB" ]; then
            settings vergence-browser "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser" "Navigate Settings" navigate \
                Sites Pages "Bookmarks & History"
        fi
        settings vergence-marginal "$TARGET/vergence-marginal" "Marginal Settings" marginal Keys
        settings vergence-term "$TARGET/vergence-term" "Terminal Settings" terminal
        settings vergence-edit "$TARGET/vergence-edit" "Edit Settings" edit
        settings vergence-calc "$TARGET/vergence-calc" "Calculator Settings" calc
        vctl spawn "$TARGET/vergence-settings" >/dev/null
        if wait_for vergence-settings; then
            sleep 2
            pic vergence-settings "settings-$style"
            stop vergence-settings
        fi
    done
    printf '%s\n' "$kept" > "$cfg"
    rm -f "$home/.local/state/vergence/settings-windows.toml"
}
