# Logging out of a session with no monitors, in Vergence Remote's window, closes
# that window; the next one gets a new session. A session that ends any other
# way leaves the window, which says so. The two sessions are remote-pair.sh's.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair logged-out-test || return
    server() { pgrep -g "$(cat "$base/session.pid" 2>/dev/null)" -f -- '--monitorless --screen'; }
    window() { [ -n "$(index near vergence-remote-viewer)" ]; }
    viewer
    first=$(server) program=$(cat "$base/viewer.pid")
    check "$(yes_if "[ -n '$first' ] && window")" "a session, and the window on it"
    far action session.exit >/dev/null; sleep 0.7
    key Escape 1.5
    check "$(yes_if "window && kill -0 '$first'")" "Log Out canceled: both stay"
    far action session.exit >/dev/null; sleep 0.7
    go vergence-remote-viewer; key Return
    check "$(yes_if "until_ 15 '! window'")" "logged out: the window closes"
    check "$(yes_if "! kill -0 '$first' 2>/dev/null")" "once the session is wholly gone"
    check "$(yes_if "until_ 5 '! kill -0 $program'")" "and its program ends"
    viewer
    second=$(server)
    check "$(yes_if "[ -n '$second' ] && [ '$second' != '$first' ] && window")" "opened again at once: a new session"
    kill -9 "$second"; sleep 3
    check "$(yes_if "window")" "ended without a log out: the window stays"
    shot MEM-1 ended >/dev/null
    pair_ends
}
