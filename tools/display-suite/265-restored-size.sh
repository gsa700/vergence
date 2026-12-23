# A window put back from maximized keeps the size it went back to: a screen's
# scale change and back leaves it as it was, restored or maximized meanwhile.
# Its picture arrives after the server asked for the size, so what is
# remembered must be what was asked, not what still shows (plain-window.py
# follows: a Wayland program with its own frame). restored.png.
scenario() {
    command -v python3 >/dev/null || { echo "  ok   skipped: no python3 on this machine"; return 0; }
    WAYLAND=on
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "sh -c 'exec python3 $ROOT/tools/display-suite/plain-window.py follows >$OUT/follows.log 2>&1'" >/dev/null
    i=0; while [ -z "$(win_line plain-follows)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    pid=$(win_line plain-follows | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') check 0 "the window opened ($(tail -1 "$OUT/follows.log"))"; return ;; esac
    sleep 0.5
    first=$(win_geo plain-follows)
    through_scale() { vctl scale MEM-1 1.25 >/dev/null; sleep 1; vctl scale reset >/dev/null; sleep 1; }
    kill -USR1 "$pid"; sleep 0.8
    set -- $(win_geo plain-follows)
    check "$(yes_if "[ '${3:-0}' -eq 1920 ]")" "maximized ($*)"
    kill -USR2 "$pid"; sleep 0.8
    now=$(win_geo plain-follows)
    check "$(yes_if "[ '$first' = '$now' ]")" "put back to $first ($now)"
    through_scale
    now=$(win_geo plain-follows)
    check "$(yes_if "[ '$first' = '$now' ]")" "the same after 125% and back ($now)"
    kill -USR1 "$pid"; sleep 0.8
    through_scale
    set -- $(win_geo plain-follows)
    check "$(yes_if "[ '${3:-0}' -eq 1920 ]")" "maximized, it stays so through 125% and back ($*)"
    kill -USR2 "$pid"; sleep 0.8
    now=$(win_geo plain-follows)
    check "$(yes_if "[ '$first' = '$now' ]")" "and still goes back to $first ($now)"
    shot MEM-1 restored >/dev/null
    kill "$pid" 2>/dev/null
}
