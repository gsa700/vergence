# A window across two screens of different scale, most of it on the denser
# one (a 27" 5K at 200% and a 24" 1080p at 100%): its scale is the 5K's,
# and its part on the 1080p screen is the whole of that part, shrunk to the
# screen, not its picture's corner shown at twice the size. Drawn again from
# its scene (the usual way), with those copies off (VERGENCE_SCENES_ALTS=0,
# as when they were too slow: its own picture, shrunk), and drawn by the app
# as pixels. The test pattern's edge lines on the 1080p screen
# (vergence-harness seams --part --blend: lines a pixel wide at 200% are half
# a pixel shrunk, mixed with the body) say where its part is, and that it is
# whole: cut instead of shrunk, its right and bottom lines are missing.
P5K="5120x2880 597x336@60"
P24="1920x1080 531x299@60"

scenario() {
    for how in scene copies-off pixels; do
        [ $how = copies-off ] && export VERGENCE_SCENES_ALTS=0
        headless "$P5K" "$P24" || { check 0 "headless session"; unset VERGENCE_SCENES_ALTS; return; }
        unset VERGENCE_SCENES_ALTS
        if [ $how = pixels ]; then
            keep=$PATTERN; PATTERN="env VERGENCE_UI_PIXELS=1 $PATTERN"
            pattern S --size 600 400 || check 0 "($how) the test pattern opens"
            PATTERN=$keep
        else
            pattern S --size 600 400 || check 0 "($how) the test pattern opens"
        fi
        set -- $(screen_geo MEM-2)
        x2=$1
        # 420 of its 600 points on the 5K, 180 on the 1080p screen.
        move S $((x2 - 420)) 300
        sleep 1.5
        check "$(yes_if "near '$(win_field S scale)' 2 0.0001")" "($how) its scale the 5K's: $(win_field S scale)"
        set -- $(win_geo S)
        p=$(shot MEM-2 part-$how)
        r=$("$HARNESS" seams "$p" --part --blend --scale 1 --window $(($1 - x2)) "$2" "$3" "$4")
        check "$(yes_if "echo \"$r\" | grep -q '^0 of the checks failed'")" "($how) its part on the 1080p screen whole and in place: $(echo "$r" | grep -E '^(FAIL|skip)' | head -3 | tr '\n' ';')"
        [ $how = scene ] && { sc=$(vctl scenes); echo "  $sc"; }
    done
}
