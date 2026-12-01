# Navigate with many tabs: more than the sixteen a window once held all open
# and loaded; a tab in back is hidden to its page (no animation frames while
# out of sight, document.hidden), in sight again when brought to the front;
# tabs switched with Ctrl+Tab, Ctrl+Shift+Tab and Ctrl+Page Up, round the
# ends. Skipped where WebKit is not installed.
scenario() {
    if [ -z "${VERGENCE_WEBKIT_LIB:-}" ] && [ ! -e /usr/lib/libWPEWebKit-2.0.so.1 ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    state=$home/.local/state/vergence
    rm -f "$state/navigate-tabs"
    site=$OUT/site
    mkdir -p "$site"
    # The probe: what it has been (visible, hidden), and the animation frames
    # it was given while hidden, in its title.
    cat > "$site/probe.html" <<'EOF'
<!doctype html><title>probe</title>
<body style="margin:0;font:24px sans-serif">probe
<script>
var states = [document.visibilityState], hiddenFrames = 0;
function show() { document.title = "states=" + states.join(",") + " hiddenframes=" + hiddenFrames; }
function frame() { if (document.hidden) hiddenFrames++; requestAnimationFrame(frame); }
requestAnimationFrame(frame);
document.addEventListener("visibilitychange", function () { states.push(document.visibilityState); show(); });
show();
</script>
</body>
EOF
    printf '<!doctype html><title>B</title><p>b</p><script>document.title = "B" + location.search.slice(1);</script>\n' > "$site/b.html"
    urls="file://$site/probe.html"
    n=1; while [ $n -le 19 ]; do urls="$urls file://$site/b.html?$n"; n=$((n + 1)); done

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    nav_title() { nav_line | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    titled_like() { i=0; while ! nav_title | grep -qE "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; nav_title | grep -qE "$1"; }
    titled() { i=0; while [ "$(nav_title)" != "$1" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; [ "$(nav_title)" = "$1" ]; }
    key() { vctl focus "$(nav_line | cut -d' ' -f1)" >/dev/null; sleep 0.2; vctl key "$1" >/dev/null; }
    tabs() { tail -n +2 "$state/navigate-tabs" 2>/dev/null | grep -c .; }

    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser $urls" >/dev/null
    # The last tab in front, as Navigate opens several.
    check "$(yes_if 'titled "B19 — Navigate"')" "twenty tabs, the last in front and loaded ($(nav_title))"
    sleep 1
    key ctrl+Tab
    # Opened in back: hidden from the start, in sight now.
    check "$(yes_if 'titled_like "^states=(visible,)?hidden,visible hiddenframes=0 — Navigate"')" \
        "Ctrl+Tab round the end: the probe, opened in back and hidden, in sight now ($(nav_title))"
    key ctrl+Tab
    check "$(yes_if 'titled "B1 — Navigate"')" "Ctrl+Tab again: the next tab ($(nav_title))"
    sleep 3
    key ctrl+shift+Tab
    check "$(yes_if 'titled_like ",hidden,visible hiddenframes=0 — Navigate"')" \
        "back with Ctrl+Shift+Tab: the probe was hidden while in back, given no frames ($(nav_title))"
    key ctrl+Page_Up
    check "$(yes_if 'titled "B19 — Navigate"')" "Ctrl+Page Up round the end: the last tab ($(nav_title))"
    sleep 6
    check "$(yes_if '[ "$(tabs)" = 20 ]')" "all twenty kept ($(tabs))"
}
