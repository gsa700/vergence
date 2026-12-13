# A trackpad's pinch reaches an outside app (gestures milestone 1, step 2):
# Firefox, a Wayland window, is given it by the pointer-gestures protocol
# and zooms its page about the pointer, as on other desktops. A page with a
# black square in its middle; pinched out to twice its size there with
# `vctl gesture`, the square is about twice as wide. Its own profile, made
# here, with nothing of the person's. Skipped where Firefox is not installed.
# Pictures: before.png, after.png.
scenario() {
    command -v firefox >/dev/null || { echo "  skip: no firefox here"; check 1 "skipped: no firefox"; return; }
    # Firefox is a Wayland program: the layer on for it (lib.sh has it off).
    WAYLAND=on
    mkdir -p "$OUT/profile"
    cat > "$OUT/profile/user.js" <<'PREFS'
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("trailhead.firstrun.didSeeAboutWelcome", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("app.update.enabled", false);
user_pref("apz.gtk.touchpad_pinch.enabled", true);
user_pref("widget.wayland.vsync.enabled", true);
PREFS
    cat > "$OUT/page.html" <<'PAGE'
<!doctype html><title>pinch</title>
<style>html,body{margin:0;height:100%;background:#fff}
#sq{position:fixed;left:calc(50% - 50px);top:calc(50% - 50px);width:100px;height:100px;background:#000}</style>
<div id="sq"></div>
PAGE
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env MOZ_ENABLE_WAYLAND=1 firefox --no-remote --new-instance --profile $OUT/profile file://$OUT/page.html" >/dev/null
    i=0; while ! vctl windows | grep -qi 'firefox'; do sleep 0.5; i=$((i + 1)); [ $i -gt 60 ] && break; done
    sleep 6
    vctl windows | grep -i firefox > "$OUT/windows.txt"
    check "$(yes_if "[ -s $OUT/windows.txt ]")" "Firefox opened ($(cut -c1-80 $OUT/windows.txt | head -1))"
    # The square's width on the screen, and its middle: the black run across
    # the screen's darkest row through the page.
    measure() {
        python3 -I - "$ROOT/tools/display-suite" "$1" <<'PY'
import sys
sys.path.insert(0, sys.argv[1]); import region
w, h, bpp, rows = pic = region.read(sys.argv[2])
best = (0, 0, 0)
for y in range(200, h - 100, 4):
    run = start = 0
    for x in range(w):
        p = rows[y][x * bpp:x * bpp + 3]
        if max(p) < 8:
            if run == 0:
                start = x
            run += 1
            if run > best[0]:
                best = (run, start + run // 2, y)
        else:
            run = 0
print(*best)
PY
    }
    f=$(shot MEM-1 before); sleep 2
    set -- $(measure "$f")
    w0=$1; cx=$2; cy=$3
    check "$(yes_if "[ ${w0:-0} -ge 90 ] && [ ${w0:-0} -le 110 ]")" "the page's square before: $w0 wide, its middle at $cx,$cy"
    vctl pointer "$cx" "$cy" >/dev/null; sleep 0.5
    r=$(vctl gesture pinch 2 20)
    check "$(yes_if "echo '$r' | grep -q '^Pinch 2 to a Wayland window'")" "the pinch goes to Firefox's window ($r)"
    sleep 2
    f=$(shot MEM-1 after); sleep 2
    set -- $(measure "$f")
    check "$(yes_if "[ ${1:-0} -ge 170 ] && [ ${1:-0} -le 230 ]")" "pinched out to twice: the square about twice as wide ($1, was $w0)"
    pid=$(vctl windows | grep -i firefox | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    sleep 1
}
