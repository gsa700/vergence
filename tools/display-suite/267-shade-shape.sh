# A window a dialog blocks is dimmed by its own shape when it draws its own
# frame: what is see-through round it (a shadow's margin, round corners) is
# left as it was, instead of a dark box (plain-window.py asks). before.png,
# blocked.png.
scenario() {
    command -v python3 >/dev/null || { echo "  ok   skipped: no python3 on this machine"; return 0; }
    WAYLAND=on
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    here=$ROOT/tools/display-suite
    bright() { python3 "$here/region.py" "$OUT/$1.png" - "$2" "$3" "$4" "$5"; }
    vctl spawn "sh -c 'exec python3 $here/plain-window.py asks >$OUT/asks.log 2>&1'" >/dev/null
    i=0; while [ -z "$(win_line plain-asks)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    pid=$(win_line plain-asks | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') check 0 "the window opened ($(tail -1 "$OUT/asks.log"))"; return ;; esac
    sleep 1
    shot MEM-1 before >/dev/null
    set -- $(win_geo plain-asks)
    kill -USR1 "$pid"
    i=0; while [ -z "$(win_line plain-dialog)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "[ -n '$(win_line plain-dialog)' ]")" "its dialog opened ($(tail -1 "$OUT/asks.log"))"
    sleep 1
    shot MEM-1 blocked >/dev/null
    a=$(bright before $(($1 + 20)) $(($2 + 20)) 40 20) b=$(bright blocked $(($1 + 20)) $(($2 + 20)) 40 20)
    check "$(yes_if "! near $a $b 20")" "the window is dimmed ($a to $b)"
    a=$(bright before $(($1 - 25)) $(($2 + 50)) 20 80) b=$(bright blocked $(($1 - 25)) $(($2 + 50)) 20 80)
    check "$(yes_if "near $a $b 0.5")" "its see-through margin is not ($a, $b)"
    a=$(bright before "$1" "$2" 2 2) b=$(bright blocked "$1" "$2" 2 2)
    check "$(yes_if "near $a $b 0.5")" "nor the corner it rounds off ($a, $b)"
    kill "$pid" 2>/dev/null
}
