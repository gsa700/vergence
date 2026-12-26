# Settings > Mouse > Smooth scrolling, in Reader: off, a notch of the wheel
# moves the pages at once; on, over several frames, and to the very same
# place, the picture then the same (but for the rounding of its steps, a
# level of a color at most). The thumbnails too. Once it is over Reader draws
# nothing more.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    st=$HEADLESS_HOME/.local/state/vergence
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    mkdir -p "$(dirname "$cfg")"
    kept=$(cat "$cfg" 2>/dev/null)
    d=$OUT/f; rm -rf "$d"; mkdir -p "$d"; cp "$ROOT/docs/Vergence-Whitepaper.pdf" "$d/paper.pdf"
    frames() { grep -ac '^frame ' "$OUT/reader.log"; }
    for how in off on; do
        rm -f "$st/reader-places" "$st/reader-session"
        printf '%s\n' "$kept" | grep -v '^smooth-scroll' >"$cfg"
        [ $how = on ] && printf '\n[mouse]\nsmooth-scroll = true\n' >>"$cfg"
        sleep 2
        vctl spawn "sh -c 'VERGENCE_UI_FRAMES=1 exec $TARGET/vergence-reader $d/paper.pdf >$OUT/reader.log 2>&1'" >/dev/null
        wait_for 10 win_up vergence-reader || { check 0 "Reader ($how)"; break; }
        sleep 2.5
        vctl focus "$(vctl windows | grep '"vergence-reader"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
        set -- $(app_geo vergence-reader) 0 0 0 0
        x=$1 y=$2 w=$3 h=$4
        vctl pointer $((x + w * 2 / 3)) $((y + h / 2)) >/dev/null; sleep 1
        a=$(frames); vctl wheel 1 >/dev/null; sleep 0.8; b=$(frames)
        eval "notch_$how=$((b - a))"
        vctl wheel 1 >/dev/null; vctl wheel 3 >/dev/null; sleep 1.5
        cp "$(shot MEM-1 "pages-$how")" "$OUT/p-$how.png"
        # S: the sidebar, its thumbnails.
        vctl key s >/dev/null; sleep 1.5
        vctl pointer $((x + 60)) $((y + h / 2)) >/dev/null; sleep 1
        a=$(frames); vctl wheel 2 >/dev/null; sleep 0.8; b=$(frames)
        eval "thumbs_$how=$((b - a))"
        sleep 0.7
        cp "$(shot MEM-1 "thumbs-$how")" "$OUT/t-$how.png"
        a=$(frames); sleep 2; b=$(frames)
        eval "still_$how=$((b - a))"
        spstop -f "$TARGET/vergence-reader( |$)"; sleep 0.5
    done
    printf '%s\n' "$kept" >"$cfg"
    same() { python3 -I -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
a, b = (region.region(region.read(p), $x + 4, $y + 90, $w - 8, $h - 130) for p in ('$1', '$2'))
print(sum(max(abs(i - j) for i, j in zip(p, q)) > 2 for p, q in zip(a, b)))"; }
    pd=$(same "$OUT/p-off.png" "$OUT/p-on.png"); td=$(same "$OUT/t-off.png" "$OUT/t-on.png")
    check "$(yes_if "[ ${notch_off:-9} -le 2 ] && [ ${notch_on:-0} -ge 4 ]")" "a notch moves the pages over several frames (${notch_on:-?}; off: ${notch_off:-?})"
    check "$(yes_if "[ '$pd' = 0 ]")" "and to the same place (${pd:-?} pixels differ)"
    check "$(yes_if "[ ${thumbs_off:-9} -le 2 ] && [ ${thumbs_on:-0} -ge 4 ]")" "the thumbnails glide too (${thumbs_on:-?} frames; off: ${thumbs_off:-?})"
    check "$(yes_if "[ '$td' = 0 ]")" "to the same place (${td:-?} pixels differ)"
    check "$(yes_if "[ '${still_on:-9}' -le 1 ]")" "nothing drawn once it is over (${still_on:-?} frames in 2 s)"
}
