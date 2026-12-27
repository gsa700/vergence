# How much the picture suffers while files go beside it (remote files milestone
# 1, step 6): a window is dragged on the far screen, alone, then with a large
# file coming, one going, and many small ones each way. For each: the frames a
# second, how long one takes there and back (half of them, 95 of 100), the
# longest time without one, and how fast the files went. Not in the full run;
# over a slow link:
#
#   sh tools/display-suite/shared-link.sh 20 30 DIR -- \
#       env MBIT=20 sh tools/display-suite/run.sh long-348
#
# MBIT sizes the files, for each to take some fifteen seconds. The two
# sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
PICTURE_TAP=1
scenario() {
    pair measure-test || return
    here=$base/here there=$base/there back=$base/back to=$base/to
    size=$((${MBIT:-1000} * 1000000 / 8 * 15)); [ $size -lt 5000000000 ] || size=5000000000
    # A hundred folders of so many: ten thousand files, fewer on a slow link.
    many=100; [ "${MBIT:-1000}" -ge 20 ] || many=25
    small='i=0; while [ $i -lt 100 ]; do mkdir "$d/$i"; j=0; while [ $j -lt '"$many"' ]; do head -c 2000 /dev/urandom >"$d/$i/$j"; j=$((j + 1)); done; i=$((i + 1)); done'
    mkdir -p "$here/large" "$here/small" "$back"
    head -c $size /dev/urandom >"$here/large/file"
    d=$here/small; eval "$small"
    on_far "mkdir -p '$there/large' '$there/small' '$to'; head -c $size /dev/urandom >'$there/large/file'; d='$there/small'; $small"
    now() { on_far "date +%s.%N"; }
    # The window there, dragged back and forth for as long as the file is there.
    drag() {
        on_far "touch '$base/drag'; (n=0; while [ -e '$base/drag' ]; do VCTL_SOCKET='$mrun/vergence-control' sh '$ROOT/tools/vctl' move $(index far vergence-files) \$((40 + n % 40 * 5)) \$((30 + n % 20)); n=\$((n + 1)); sleep 0.01; done) >/dev/null 2>&1 &"
    }
    still() { on_far "rm -f '$base/drag'"; sleep 1; }
    row() { # row WHAT FROM TO SPEED
        printf '%-22s %s %s\n' "$1" "$(on_far "python3 '$ROOT/tools/display-suite/picture-tap.py' --sum '$base/tap.log' $2 $3")" "${4:--}" | tee -a "$OUT/measured.txt"
    }
    # A paste made already, measured once it is well under way (a fast link has
    # the small files over in a second or two) to its end, or for ten seconds.
    lead=2; [ "${MBIT:-1000}" -lt 1000 ] || lead=0.3
    going() { # going WHAT BYTES
        t0=$(date +%s%N); until_ 15 carrying; [ -z "$DRAG" ] || drag; sleep $lead
        a=$(now); until_ 10 '! carrying'; b=$(now)
        until_ 240 '! carrying'; t1=$(date +%s%N)
        [ -z "$DRAG" ] || still
        row "$1" "$a" "$b" "$(awk -v n="$2" -v t=$((t1 - t0)) 'BEGIN { printf "%.1f", n * 8000 / t }')"
    }
    : >"$OUT/measured.txt"
    echo "what, frames/s, ms half, ms 95%, longest gap ms, picture Mbit/s, files Mbit/s"

    viewer
    # Alone, for each of the folders that the window dragged later shows.
    for f in "$there/large" "$there/small" "$to"; do
        show_there "$f"
        drag; sleep 4; a=$(now); sleep 10; b=$(now); still
        row "alone, $(basename "$f")" "$a" "$b"
    done
    for DRAG in 1 ''; do
        w=${DRAG:+dragged}; w=${w:-still}
        for what in large small; do
            [ $what = large ] && bytes=$size || bytes=$((many * 100 * 2000))
            show_there "$there/$what"; key ctrl+a 1; key ctrl+c 1.5
            rm -rf "${back:?}"/*; show_here "$back"; key ctrl+v 0
            going "$what here, $w" $bytes
            show_here "$here/$what"; key ctrl+a 1; key ctrl+c 1.5
            on_far "rm -rf '$to'/*"; show_there "$to"; key ctrl+v 0
            going "$what there, $w" $bytes
        done
    done
    check "$(yes_if "[ \$(wc -l <'$OUT/measured.txt') = 11 ]")" "measured"
    rm -rf "$here" "$back"; on_far "rm -rf '$there' '$to'"
    pair_ends
}
