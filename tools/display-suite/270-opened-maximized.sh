# A window that opens maximized goes back to a place it can be used in: clear
# of the dock, wholly on the screen and smaller than it was. One program asks
# before its first picture, so it has no size of its own yet; the other opens
# larger than the screen and asks right after (plain-window.py filled, large).
# filled.png, large.png.
scenario() {
    command -v python3 >/dev/null || { echo "  ok   skipped: no python3 on this machine"; return 0; }
    WAYLAND=on
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    for how in filled large; do
        vctl spawn "sh -c 'exec python3 $ROOT/tools/display-suite/plain-window.py $how >$OUT/$how.log 2>&1'" >/dev/null
        i=0; while [ -z "$(win_line plain-$how)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
        pid=$(win_line plain-$how | sed -E 's/.* pid ([0-9]+).*/\1/')
        case "$pid" in *[!0-9]* | '') check 0 "$how: the window opened ($(tail -1 "$OUT/$how.log"))"; continue ;; esac
        sleep 1
        full=$(win_geo plain-$how)
        set -- $full
        bottom=$((${2:-0} + ${4:-0}))
        check "$(yes_if "[ '${1:-1}' -eq 0 ] && [ '${3:-0}' -eq 1920 ] && [ $bottom -le 1032 ]")" "$how: opens maximized, above the dock ($*)"
        kill -USR2 "$pid"; sleep 1
        set -- $(win_geo plain-$how)
        check "$(yes_if "[ '${1:-0}' -gt 0 ] && [ '${2:-0}' -gt 0 ] && [ $((${1:-0} + ${3:-0})) -lt 1920 ] && [ $((${2:-0} + ${4:-0})) -lt $bottom ] && [ '${3:-0}' -gt 960 ]")" \
            "$how: goes back to most of the screen, clear of its edges ($*)"
        shot MEM-1 $how >/dev/null; sleep 0.5
        kill -USR1 "$pid"; sleep 1
        now=$(win_geo plain-$how)
        check "$(yes_if "[ '$full' = '$now' ]")" "$how: and maximized again ($now)"
        kill "$pid" 2>/dev/null
        sleep 0.5
    done
}
