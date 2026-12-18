# No Wayland milestone 1, step 4: the Dock tells another desktop's program
# from ours. A program on the Wayland layer (Firefox here) has a badge on
# its icon, W for Wayland (X for X11); ours has none. The marks under the
# icons are round for every window, hollow when minimized; resting on the
# icon, the picker's tile says "Wayland" before the window's title.
# Skipped where Firefox is not installed.
# Pictures: dock.png, dock-minimized.png, picker.png.
scenario() {
    command -v firefox >/dev/null || { echo "  skip: no firefox here"; check 1 "skipped: no firefox"; return; }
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
PREFS
    printf '<!doctype html><title>Page</title><body style="background:#fff">Another desktop</body>\n' > "$OUT/page.html"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # Ours: two windows of one program, one minimized.
    pattern A --size 700 450 || check 0 "window A opens"
    pattern B --size 600 400 || check 0 "window B opens"
    move B 760 120
    vctl minimize "$(win_index B)" >/dev/null
    vctl spawn "env MOZ_ENABLE_WAYLAND=1 firefox --no-remote --new-instance --profile $OUT/profile file://$OUT/page.html" >/dev/null
    i=0; while ! vctl windows | grep -qi 'firefox'; do sleep 0.5; i=$((i + 1)); [ $i -gt 60 ] && break; done
    sleep 5
    check "$(yes_if "vctl windows | grep -qi firefox")" "Firefox opened"
    # Brought forward (it opened behind, so its mark was the long one that
    # asks to be seen): its badge says W; ours have none.
    vctl focus "$(vctl windows | grep -i firefox | head -1 | cut -d' ' -f1)" >/dev/null; sleep 1
    vctl shelf > "$OUT/shelf.txt"
    check "$(yes_if "grep -i firefox '$OUT/shelf.txt' | grep -q ' badge W'")" "Firefox's icon has the W badge"
    check "$(yes_if "! grep -i 'pattern' '$OUT/shelf.txt' | grep -q ' badge '")" "ours has none"
    shot MEM-1 dock >/dev/null; sleep 2
    # Minimized: a hollow mark, the badge still on the icon.
    vctl minimize "$(vctl windows | grep -i firefox | head -1 | cut -d' ' -f1)" >/dev/null; sleep 1
    check "$(yes_if "vctl shelf | grep -i firefox | grep -q '1 minimized'")" "Firefox minimized"
    shot MEM-1 dock-minimized >/dev/null; sleep 2
    # Resting on Firefox's icon: its tile says Wayland.
    at=$(grep -i 'firefox' "$OUT/shelf.txt" | grep ' at ' | head -1 | sed -E 's/.* at ([0-9]+),([0-9]+).*/\1 \2/')
    set -- $at
    vctl pointer $(( ${1:-0} + 24 )) $(( ${2:-0} + 24 )) >/dev/null; sleep 1.5
    pk=$(vctl picker)
    echo "$pk" > "$OUT/picker.txt"
    check "$(yes_if "echo '$pk' | grep -q '^0 .* Wayland\$'")" "Firefox's tile in the picker says Wayland ($(echo "$pk" | sed -n 2p))"
    shot MEM-1 picker >/dev/null; sleep 2
    # Ours: no kind said.
    at=$(grep -i '"A"\|pattern' "$OUT/shelf.txt" | grep ' at ' | head -1 | sed -E 's/.* at ([0-9]+),([0-9]+).*/\1 \2/')
    set -- $at
    vctl pointer $(( ${1:-0} + 24 )) $(( ${2:-0} + 24 )) >/dev/null; sleep 1.5
    pk=$(vctl picker)
    check "$(yes_if "echo '$pk' | grep -q ' native\$' && ! echo '$pk' | grep -q 'Wayland'")" "our windows' tiles say nothing of Wayland ($(echo "$pk" | sed -n 2p))"
    vctl pointer 960 400 >/dev/null
    pid=$(vctl windows | grep -i firefox | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" ;; esac
    sleep 1
}
