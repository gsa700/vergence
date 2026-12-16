# LIVE, by hand (not in a full run; it needs the internet): Speedometer
# 3.1's two NewsSite suites in Navigate, with Protection off and then on
# with its default lists. NewsSite is where large filter lists showed once:
# every request weighed against them (Protection milestone 3). Its goal: on
# within 10% of off. The score is read from the page by the web service's
# lab hook (VERGENCE_WEB_DEBUG_EVAL: a script of ours run in the page, its
# answer traced as PAGEEVAL); each run's score goes to speedometer.txt.
# ITERATIONS=n for another iteration count (Speedometer's own default: 10).
URL="https://browserbench.org/Speedometer3.1/?suites=NewsSite-Next,NewsSite-Nuxt&startAutomatically&iterationCount=${ITERATIONS:-10}"
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    if ! getent hosts browserbench.org >/dev/null 2>&1; then
        echo "  .. skipped: no internet"
        return
    fi
    home=$HEADLESS_HOME
    mkdir -p "$home/.config/vergence" "$home/.local/state/vergence"
    printf 'bookmarks-bar off\n' >"$home/.local/state/vergence/navigate-prefs"
    # The score once Speedometer shows its summary (it goes to #summary only
# with results; the summary's class is there from the start), else nothing.
    cat >"$OUT/score.js" <<'EOF'
(function () {
    var s = document.getElementById("summary"), n = document.getElementById("result-number");
    if (location.hash !== "#summary" || !s || !n || !n.textContent.trim()) return "";
    var d = document.getElementById("confidence-number");
    return "score " + n.textContent + " " + (d ? d.textContent.replace(/\s+/g, "") : "");
})()
EOF
    : >"$OUT/speedometer.txt"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }

    nav_line() { vctl windows | grep '"vergence-browser"' | head -1; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    has() { # has <pattern> [tenths of a second]
        i=0; while ! tree | grep -q "$1" && [ $i -lt "${2:-100}" ]; do sleep 0.1; i=$((i + 1)); done
        tree | grep -q "$1"
    }

    # run <off|on>: a Navigate of its own with Protection so, then Speedometer.
    run() {
        printf 'protection %s\n' "$1" >"$home/.config/vergence/protection"
        vctl spawn "sh -c 'VERGENCE_WEB_DEBUG=1 VERGENCE_WEB_DEBUG_EVAL=$OUT/score.js VERGENCE_WEB_LINGER=1 exec $TARGET/vergence-browser about:blank >$OUT/web-$1.out 2>$OUT/web-$1.err'" >/dev/null
        i=0; while ! nav_line | grep -q .; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 2
        w=$(nav_line | cut -d' ' -f1)
        vctl focus "$w" >/dev/null
        if [ "$1" = on ]; then
            # Its lists fetched and made into filters (a first time takes a while).
            vctl act "$w" "$(node 'button "Protection"')" press >/dev/null
            check "$(yes_if "has 'Blocking ads and trackers with [0-9,]* filters from' 3000")" "Protection on: its lists in use ($(tree | grep -o 'Blocking ads and trackers with [0-9,]* filters from [0-9]* lists' | head -1))"
            vctl key Escape >/dev/null; sleep 0.5
        fi
        node=$(node 'field "Address"')
        vctl key ctrl+l >/dev/null; sleep 0.3
        vctl act "$w" "$node" set "$URL" >/dev/null; sleep 0.2
        vctl key Return >/dev/null
        # Until the score shows (10 minutes at most).
        i=0; while ! grep -q 'PAGEEVAL score' "$OUT/web-$1.err" && [ $i -lt 3000 ]; do sleep 0.2; i=$((i + 1)); done
        score=$(grep -a 'PAGEEVAL score' "$OUT/web-$1.err" | head -1 | sed -E 's/.*PAGEEVAL score //')
        echo "$1 $score" >>"$OUT/speedometer.txt"
        echo "  .. Protection $1: ${score:-no score}"
        shot MEM-1 "result-$1" >/dev/null
        # This Navigate and its web service gone before the next run: one
        # started meanwhile would hand its page to them (one Navigate a
        # session), with the Protection they were started with.
        spkill -f "$TARGET/vergence-(browser|web)"
        i=0; while spgrep -f "$TARGET/vergence-(browser|web)" >/dev/null && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    }
    run off
    run on
    off=$(awk '$1 == "off" { print $2 }' "$OUT/speedometer.txt")
    on=$(awk '$1 == "on" { print $2 }' "$OUT/speedometer.txt")
    check "$(yes_if "[ -n '$off' ] && [ '$off' != Error ]")" "a score with Protection off ($off)"
    check "$(yes_if "[ -n '$on' ] && [ '$on' != Error ]")" "a score with Protection on ($on)"
    check "$(yes_if "awk -v a='$on' -v b='$off' 'BEGIN { exit !(b > 0 && a >= 0.9 * b) }'")" "on within 10% of off ($on against $off)"
}
