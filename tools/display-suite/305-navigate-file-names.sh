# Navigate opens a file by its path whatever its name holds: '#', '?' and '%'
# are the address's own marks and are written as %XX. The first starts
# Navigate, the rest are handed to it. Skipped where WebKit is not installed.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    files=$OUT/files
    rm -rf "$files"; mkdir -p "$files"
    printf '<!doctype html><title>number</title>\n' >"$files/Report #3.html"
    printf '<!doctype html><title>question</title>\n' >"$files/what?.html"
    printf '<!doctype html><title>percent</title>\n' >"$files/100%25.html"
    printf '<!doctype html><title>letters</title>\n' >"$files/Été en août.html"
    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    w() { nav_line | cut -d' ' -f1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -F "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    press() { vctl act "$(w)" "$(node "$1")" press >/dev/null; }
    view_shows() { vctl windows | grep '"vergence-web-view"' | grep -q "native \"$1\""; }
    open_file() {
        printf 'export VERGENCE_WEB_LINGER=1\nexec "%s" "%s"\n' "$TARGET/vergence-browser" "$files/$1" >"$OUT/open.sh"
        vctl spawn "sh $OUT/open.sh" >/dev/null
    }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    open_file "Report #3.html"
    check "$(yes_if 'titled "number — Navigate"')" "a file with # in its name ($(nav_title))"
    open_file "what?.html"
    check "$(yes_if 'titled "question — Navigate"')" "one with ? ($(nav_title))"
    open_file "100%25.html"
    check "$(yes_if 'titled "percent — Navigate"')" "one with % and two digits ($(nav_title))"
    open_file "Été en août.html"
    check "$(yes_if 'titled "letters — Navigate"')" "one with spaces and accents ($(nav_title))"
    shot MEM-1 file-names >/dev/null
    # The plain viewer opens them the same way.
    printf 'exec "%s" "%s"\n' "$TARGET/vergence-web-view" "$files/Report #3.html" >"$OUT/open.sh"
    vctl spawn "sh $OUT/open.sh" >/dev/null
    check "$(yes_if 'wait_for 10 view_shows number')" "and one with # in vergence-web-view"
}
