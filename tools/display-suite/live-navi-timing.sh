# LIVE, by hand (not in a full run): where the time goes between
# asking Navigate for a page and the page showing. Dave's most-visited
# public sites (from his trails on kepler; signed-in and private ones left
# out), each typed in the address bar twice: a first visit, then a return
# visit. The web service's trace (VERGENCE_WEB_DEBUG=1: requests, load
# steps, frames, the page's own Navigation and Paint Timing) is kept with
# the moment of each Enter, for tools/lab/navi-timing.py to read.
SITES="slashdot.org phoronix.com techpowerup.com github.com reddit.com duckduckgo.com youtube.com quantamagazine.org 9to5linux.com servethehome.com phys.org linuxinsider.com"
scenario() {
    if ! getent hosts slashdot.org >/dev/null 2>&1; then
        echo "  .. skipped: no internet"
        return
    fi
    home=$HOME/.cache/vergence-headless/home
    # A first visit is a first visit: no cache or site data from earlier runs.
    rm -rf "$home/.local/share/vergence/web" "$home/.cache/vergence/web" "$home/.cache/wpe" "$home/.local/share/wpe"
    state=$home/.local/state/vergence
    mkdir -p "$state"
    printf 'bookmarks-bar off\n' >"$state/navigate-prefs"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "sh -c 'VERGENCE_WEB_DEBUG=1 VERGENCE_WEB_LINGER=3 exec $TARGET/vergence-browser about:blank >$OUT/web.out 2>$OUT/web.err'" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-browser"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    w=$(vctl windows | grep '"vergence-browser"' | head -1 | cut -d' ' -f1)
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    vctl focus "$w" >/dev/null
    : >"$OUT/marks.txt"
    n=0
    for pass in first again; do
        for site in $SITES; do
            # The address set as typed, focused, then Enter (what a person does).
            w=$(vctl windows | grep '"vergence-browser"' | head -1 | cut -d' ' -f1)
            node=$(vctl tree "$w" | grep -F 'field "Address"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
            # Ctrl+L takes the keyboard back from the page (the server sends it
            # as Navigate's command), then the address, as typed.
            vctl key ctrl+l >/dev/null; sleep 0.3
            vctl act "$w" "$node" set "https://$site/" >/dev/null; sleep 0.2
            before=$(grep -c 'load committed' "$OUT/web.err")
            echo "$pass $site $(date +%s.%N)" >>"$OUT/marks.txt"
            vctl key Return >/dev/null
            # Until the page commits (or 30 s), then 9 s on it: its timing is read
            # 8 s after committing (some pages' loads never end, slashdot's in
            # Firefox too).
            i=0; while [ "$(grep -c 'load committed' "$OUT/web.err")" -le "$before" ] && [ $i -lt 150 ]; do sleep 0.2; i=$((i + 1)); done
            sleep 9
            n=$((n + 1))
            # A page not even committing means the harness is wrong: stop, not 24 timeouts.
            if [ "$(grep -c 'load committed' "$OUT/web.err")" -le "$before" ]; then
                vctl tree "$w" >"$OUT/tree-stuck.txt"
                check 0 "page $n ($site) committed (see tree-stuck.txt)"
                [ -n "$pid" ] && kill "$pid" 2>/dev/null
                return
            fi
        done
        picture "$(vctl windows | grep -o '"[^"]*— Navigate"' | head -1 | tr -d '"')" "$pass" >/dev/null
    done
    loads=$(grep -c 'load committed' "$OUT/web.err")
    timings=$(grep -c 'NAVTIMING {' "$OUT/web.err")
    echo "  .. $n pages asked, $loads loads finished, $timings timings"
    check "$(yes_if "[ $loads -ge $n ]")" "every page committed"
    check "$(yes_if "[ $timings -ge $((n / 2)) ]")" "the pages' own timing read"
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 1
}
