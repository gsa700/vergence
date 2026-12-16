# Partly LIVE, by hand: (1) JavaScript speed: a
# benchmark page in Navigate as it is and with JavaScriptCore's JIT off
# (JSC_useJIT=0): alike means the JIT is not running. (2) WebKit's web
# processes as Navigate goes from site to site: a new one per site or not.
# tools/lab/navi-timing-firefox.py --bench runs the page in Firefox.
SITES="slashdot.org phoronix.com github.com reddit.com phys.org duckduckgo.com"
nav_window() { vctl windows | grep '"vergence-browser"' | head -1 | cut -d' ' -f1; }
nav_title() { vctl windows | grep '"vergence-browser"' | head -1 | grep -o '"[^"]*— Navigate"' | tr -d '"'; }
procs() { # the session's WPE web processes: pid, start (s since boot), memory
    for p in $(pgrep -u "$(id -u)" -x WPEWebProcess); do
        echo "$p $(cut -d' ' -f22 /proc/$p/stat) $(grep VmRSS /proc/$p/status | tr -s ' ' | cut -d' ' -f2)kB $(readlink /proc/$p/exe)"
    done
}
bench() { # bench <label> <env>
    vctl spawn "sh -c '$2 VERGENCE_WEB_LINGER=3 exec $TARGET/vergence-browser file://$OUT/bench.html 2>$OUT/web-$1.err'" >/dev/null
    i=0; while ! nav_title | grep -q '^BENCH' && [ $i -lt 600 ]; do sleep 0.2; i=$((i + 1)); done
    r=$(nav_title | sed 's/ — Navigate//')
    echo "$1 $r" >>"$OUT/bench.txt"
    echo "  .. $1: $r (total fib num obj sort json regex, ms)"
    procs >"$OUT/procs-$1.txt"
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    i=0; while vctl windows | grep -q '"vergence-browser"' && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    sleep 3
}
scenario() {
    cp "$ROOT/tools/display-suite/bench.html" "$OUT/bench.html"
    : >"$OUT/bench.txt"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    bench jit ""
    bench nojit "JSC_useJIT=0"
    bench jit2 ""
    check "$(yes_if "grep -q '^jit BENCH' $OUT/bench.txt && grep -q '^nojit BENCH' $OUT/bench.txt")" "the benchmark ran both ways"
    if ! getent hosts slashdot.org >/dev/null 2>&1; then echo "  .. sites skipped: no internet"; return; fi
    vctl spawn "sh -c 'VERGENCE_WEB_LINGER=3 exec $TARGET/vergence-browser about:blank 2>$OUT/web-sites.err'" >/dev/null
    i=0; while [ -z "$(nav_window)" ] && [ $i -lt 50 ]; do sleep 0.2; i=$((i + 1)); done
    sleep 2
    w=$(nav_window); vctl focus "$w" >/dev/null
    { echo "== about:blank"; procs; } >"$OUT/procs-sites.txt"
    for site in $SITES; do
        w=$(nav_window)
        node=$(vctl tree "$w" | grep -F 'field "Address"' | grep -oE '#[0-9]+' | head -1 | tr -d '#')
        vctl key ctrl+l >/dev/null; sleep 0.3
        vctl act "$w" "$node" set "https://$site/" >/dev/null; sleep 0.2
        vctl key Return >/dev/null
        sleep 6
        { echo "== $site ($(nav_title))"; procs; } >>"$OUT/procs-sites.txt"
    done
    cat "$OUT/procs-sites.txt" | sed 's/^/  .. /'
    check "$(yes_if "[ \$(grep -c '^==' $OUT/procs-sites.txt) -eq 7 ]")" "the processes recorded at every site"
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    [ -n "$pid" ] && kill "$pid" 2>/dev/null
    sleep 1
}
