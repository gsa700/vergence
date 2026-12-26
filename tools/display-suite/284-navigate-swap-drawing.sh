# Navigate: a page still drawing goes to another site and is come back to, over
# and over. Its last frame is often not finished when the other site's page
# takes its place: that must neither stop it for good nor end the web service
# (a check of WebKit's own). Skipped where WebKit or python3 is missing.
scenario() {
    if [ -z "$WEBKIT_LIB" ]; then
        echo "  skip WebKit is not installed (the wpewebkit package)"
        return
    fi
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    rm -f "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    site=$OUT/site; mkdir -p "$site"
    cat >"$site/a.html" <<'EOF'
<!doctype html><title>round 0 kept 0</title><body style="margin:0"><canvas id=c width=1800 height=900></canvas><script>
const g=c.getContext("2d");let n=0,r=0,kept=0,left=false;
addEventListener("pageshow",e=>{if(e.persisted)kept++;r++;n=0;left=false;document.title="round "+r+" kept "+kept});
function f(){n++;for(let i=0;i<400;i++){g.fillStyle="hsl("+((n+i)%360)+" 80% 50%)";g.fillRect((i*37+n*5)%1800,(i*91)%900,300,200)}
if(n>=40+Math.random()*20&&!left){left=true;location.href="http://127.0.0.1:"+location.port+"/b.html"}requestAnimationFrame(f)}
requestAnimationFrame(f)</script>
EOF
    cat >"$site/b.html" <<'EOF'
<!doctype html><title>b</title><body><p id=p>b</p><script>let n=0;function f(){p.textContent=++n;if(n==30)history.back();else requestAnimationFrame(f)}addEventListener("pageshow",()=>{n=0;requestAnimationFrame(f)})</script>
EOF
    port=$(free_port)
    python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$site" >"$OUT/http.log" 2>&1 &
    srv=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $srv 2>/dev/null; return; }
    vctl spawn "env VERGENCE_WEB_LINGER=2 $TARGET/vergence-browser http://localhost:$port/a.html" >/dev/null
    sleep 5
    first=$(spgrep -x vergence-web | head -1); last=; still=0; i=0
    while [ $i -lt 20 ]; do
        sleep 2; now=$(vctl windows | grep '"vergence-browser"' | head -1 | cut -c1-60)
        case "$now" in *round*) if [ "$now" = "$last" ]; then still=$((still+1)); else still=0; fi; last=$now;; esac
        [ $still -ge 5 ] && break
        i=$((i + 1))
    done
    n=$(echo "$last" | sed -nE 's/.*kept ([0-9]+).*/\1/p')
    check "$(yes_if '[ $still -lt 5 ] && [ "${n:-0}" -ge 5 ]')" "the page keeps coming back alive ($n times)"
    check "$(yes_if '[ -n "$first" ] && [ "$(spgrep -x vergence-web | head -1)" = "$first" ]')" "and the web service is the one it began with"
    kill $srv 2>/dev/null
}
