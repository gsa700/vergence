# Vergence Remote in the whole screen: the far desktop has all of it, the bar
# left out. The far desktop's own title bars lie where that bar would come, so
# their buttons get their presses (a window there closed at the screen's top
# left closes there, not this one); the bar comes once the pointer rests at
# the very top, goes again, and leaves the whole screen. Ctrl+Alt, which gives
# the keyboard back, shows it until a click gives it over again. No Lock among
# its buttons for a session with no monitors, which has no desk to lock.
# The two sessions are remote-pair.sh's.
# Pictures: windowed.png, whole.png, whole-bar.png.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    pair whole-test || return
    tools() { near bar "$(index near vergence-remote-viewer)" | grep -c '^tool '; }
    hidden() { near bar "$(index near vergence-remote-viewer)" | grep -qx hidden; }
    geo() { near windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'; }
    room() { far screen | sed -nE 's/^MEM-1 .* ([0-9]+x[0-9]+) pt at .*/\1/p'; }
    top() { near pointer "${1:-960}" 0 >/dev/null; sleep "${2:-0.9}"; }
    away() { near pointer 960 700 >/dev/null; sleep "${1:-1.2}"; }
    viewer
    far spawn "'$bin/vergence-files' /usr/share" >/dev/null; there far vergence-files; sleep 1
    before=$(geo)
    shot MEM-1 windowed >/dev/null
    check "$(yes_if "[ $(tools) = 3 ]")" "no monitors there: sound, clipboard and whole screen, no Lock ($(tools) buttons)"

    go vergence-remote-viewer
    click_bar "tool 2"; away 2.5
    check "$(yes_if "[ '$(geo)' = '0 0 1920 1080' ]")" "it has the whole screen ($(geo))"
    check "$(yes_if "[ '$(room)' = 1920x1080 ]")" "and so has the far desktop ($(room))"
    check "$(yes_if hidden)" "its bar is left out"

    # A window there with its title bar at the screen's top.
    far move "$(index far vergence-files)" 120 36 >/dev/null; sleep 1.2
    shot MEM-1 whole >/dev/null
    near pointer 960 12 >/dev/null; sleep 1
    check "$(yes_if hidden)" "the pointer near the top, on the far window's bar: no bar comes"
    # shellcheck disable=SC2046 # its x and y
    set -- $(far bar "$(index far vergence-files)" | sed -n 's/^button Close //p' | awk '{ printf "%d %d", $1 + $3 / 2, $2 + $4 / 2 }') 0 99
    check "$(yes_if "[ $2 -lt 40 ]")" "Close of the window there is under where the bar would be ($1 $2)"
    # At once at the edge, as a pointer thrown there is.
    near pointer "$1" 0 >/dev/null; sleep 0.1
    click "$1" "$2"
    check "$(yes_if "until_ 5 '[ -z \"\$(index far vergence-files)\" ]' && [ -n '$(index near vergence-remote-viewer)' ]")" "pressed, that window closes, and this one stays"

    # A button held up there is a drag inside: no bar.
    near pointer 960 400 >/dev/null; near press left >/dev/null
    top; check "$(yes_if hidden)" "a drag to the top edge: no bar comes"
    near release left >/dev/null; away

    top
    shot MEM-1 whole-bar >/dev/null
    check "$(yes_if "! hidden")" "the pointer rests at the very top: the bar comes"
    away
    check "$(yes_if hidden)" "the pointer away: it goes"
    near key ctrl+Alt >/dev/null; sleep 1.2
    check "$(yes_if "! hidden")" "Ctrl+Alt gives the keyboard back: the bar is there, the pointer away from it"
    click 960 700; sleep 1.2
    check "$(yes_if hidden)" "a click gives it to the far computer again: the bar goes"

    top; click_bar "button LeaveWholeScreen"; sleep 1.5
    check "$(yes_if "[ '$(geo)' = '$before' ] && ! hidden")" "Leave whole screen: back in its place, with its bar ($(geo))"
    click_bar "tool 2"; away 2
    top; click_bar "tool 2"; sleep 1.5
    check "$(yes_if "[ '$(geo)' = '$before' ] && ! hidden")" "and by its own button, after going again ($(geo))"
    pair_ends
}
