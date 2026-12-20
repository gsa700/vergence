# Navigate look milestone 2, step 4: pages in the dark style. With the
# desktop dark, Navigate tells the web service, and a site that has a dark
# version (prefers-color-scheme: dark) shows it; "Dark pages when Navigate
# is dark" turned off in Settings > Pages, the same page is light at once,
# and the choice kept; on again, dark. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    web=$ROOT/tools/display-suite/web
    state=$HEADLESS_HOME/.local/state/vergence
    prefs=$state/navigate-prefs
    mkdir -p "$state"
    rm -f "$state/navigate-tabs" "$prefs"
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    printf '%s\n' "$kept" | awk '/^\[/ { skip = ($0 == "[appearance]") } !skip' >"$cfg"
    printf '\n[appearance]\ncolor-scheme = "dark"\n' >>"$cfg"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    avg() { python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$1'), $2, $3, $4, $5)
print(sum(round(sum(p[i] for p in px) / max(1, len(px))) for i in range(3)))"; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; printf '%s\n' "$kept" >"$cfg"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=3 $TARGET/vergence-browser $web/dark-scheme.html" >/dev/null
    check "$(yes_if 'titled "dark scheme — Navigate"')" "Navigate opens the page ($(nav_title))"
    set -- $(nav_line | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    x=$1 y=$2 w=$3 h=$4
    # The page at the window's bottom left, clear of the settings window.
    page() { avg "$1" $((x + 30)) $((y + h - 30)) 8 8; }
    sleep 1.5
    p=$(page "$(shot MEM-1 dark)")
    check "$(yes_if "[ $p -lt 150 ]")" "the desktop dark: the site's dark version (sum $p)"

    vctl key ctrl+, >/dev/null
    i=0; while ! vctl windows | grep -q '"Navigate Settings"' && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Pages"')" press >/dev/null
    check "$(yes_if 'has "switch \"Dark pages\".*on"')" "Settings > Pages: Dark pages, on by default"
    shot MEM-1 settings >/dev/null
    vctl act "$sw" "$(node 'switch "Dark pages"')" press >/dev/null
    i=0; while ! grep -q '^page-style light' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "grep -q '^page-style light' '$prefs'")" "turned off, and kept"
    sleep 1
    p=$(page "$(shot MEM-1 light)")
    check "$(yes_if "[ $p -gt 600 ]")" "off: the same page light, at once (sum $p)"
    vctl act "$sw" "$(node 'switch "Dark pages"')" press >/dev/null
    i=0; while grep -q '^page-style' "$prefs" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1
    p=$(page "$(shot MEM-1 dark-again)")
    check "$(yes_if "[ $p -lt 150 ]")" "on again: dark (sum $p)"

    pid=$(nav_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    printf '%s\n' "$kept" >"$cfg"
}
