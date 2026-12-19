# A tab's title changing does not draw every screen again. A program in
# Terminal that turns a mark in its title while it works (a command-line
# agent does, about once a second) had every screen drawn in full at each
# turn: the server answered every bar a program sent that way. A bar's words
# are its own picture, damaged when they change: the title is shown as it
# changes, and no screen is asked drawn in full for it.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    region() { python3 "$ROOT/tools/display-suite/region.py" "$@"; }
    spin=$OUT/spin.sh
    rm -f "$OUT/spin.done"
    cat > "$spin" <<EOF
printf '\033]0;AAAAAAAA quiet\007'
sleep 5
for t in MMMMMMMM WWWWWWWW MMMMMMMM WWWWWWWW MMMMMMMM WWWWWWWW MMMMMMMM WWWWWWWW MMMMMMMM WWWWWWWW; do
    printf '\033]0;%s working\007' "\$t"
    sleep 0.4
done
printf '\033]0;########## done\007'
touch "$OUT/spin.done"
exec sleep 600
EOF
    vctl spawn "$TARGET/vergence-term -e sh $spin" > /dev/null
    wait_for 10 win_up vergence-term || { check 0 "Terminal"; return; }
    title() { vctl windows | grep '"vergence-term"' | head -1 | sed -E 's/^[0-9]+ native "([^"]*)".*/\1/'; }
    count() { vctl redraws | grep -oE '[0-9]+' | head -1; }
    wait_for 5 eval 'title | grep -q quiet'
    # Settled: the window's own first frames are done.
    sleep 1.5
    shot MEM-1 quiet > /dev/null
    before=$(count)
    wait_for 15 test -e "$OUT/spin.done"
    wait_for 5 eval 'title | grep -q done'
    sleep 0.5
    after=$(count)
    shot MEM-1 done > /dev/null
    echo "  .. full redraws: $before before, $after after eleven title changes" >&2
    check "$(yes_if "title | grep -q '########## done'")" "the tab's title follows the program ($(title | cut -c1-60))"
    check "$(yes_if "[ -n '$before' ] && [ '$after' = '$before' ]")" "eleven title changes: no screen was asked drawn in full ($before, then $after)"
    # The bar's strip on screen shows the new title: the 36 points over the
    # window's own place.
    set -- $(app_geo vergence-term)
    diff=$(region "$OUT/quiet.png" "$OUT/done.png" "$1" "$(($2 - 36))" "$3" 36)
    echo "  .. the bar's strip differs by $diff" >&2
    check "$(yes_if "awk 'BEGIN { exit !($diff > 0.2) }'")" "and the title on screen is the new one (the strip differs by $diff)"
}
