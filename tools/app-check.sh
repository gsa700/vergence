#!/bin/sh
# Checks apps against docs/app-spec.md by running them: each app alone in a
# headless session of its own (tools/vergence-headless, never the session on
# the monitors), one line a rule with its number.
#
#   sh tools/app-check.sh [-j N] [app...]   # e.g. vergence-calc; none: every app
#
# The rules checked so far (the others are still a person's to look at):
#   APP-1   the window comes back where it was
#   APP-5   idle is idle (wakeups in ten seconds left alone)
#   APP-8   its commands' keys are keys, each its own; Ctrl+, opens the app's
#           settings (where it has any)
#   APP-10  every control has a name (none empty; names used twice are listed)
#   APP-20  what the app keeps is the person's alone (files it made: 0600;
#           and, at the end, everything kept in the test home)
#   APP-22  a desktop entry and an icon that name each other
#   APP-23  a scenario in the display suite
# and, read from the code (tools/app-check-source.py, run first): APP-13,
# 15, 17, 20, 27, 28, 30, 31 and 32; its exceptions, each with its reason, are in
# tools/app-check-allow.txt.
#
# A line is PASS, FAIL or NOTE (something to look at that is not a failure by
# itself: a name used twice may be two buttons that do the same thing). Ends
# with a table; exits 1 if any rule failed. Logs go to
# ~/.cache/vergence-lab/app-check/<time>/.
#
# -j N (or VERGENCE_CHECK_JOBS): N apps at once, each worker's sessions in a
# folder of its own (~/.cache/vergence-headless-cK, VERGENCE_HEADLESS_DIR),
# so it can run beside the display suite, whose workers use -wK. With one
# (the default), the apps one by one in ~/.cache/vergence-headless, which
# no other headless test may use meanwhile.
#
# TARGET names where the programs are, if not target-check/release (built
# there otherwise: the server and every app).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
JOBS=${VERGENCE_CHECK_JOBS:-1}
if [ "${1:-}" = -j ]; then
    JOBS=${2:?usage: app-check.sh [-j N] [app...]}
    shift 2
fi
# VERGENCE_SUITE_SLOT=name (letters and digits), as in the display suite's
# run.sh: a run beside another on the same machine, each from a checkout of
# its own. Its sessions' folders and its log folder carry the name.
SLOT=${VERGENCE_SUITE_SLOT:-}
case "$SLOT" in *[!A-Za-z0-9]*) echo "app-check.sh: VERGENCE_SUITE_SLOT takes letters and digits" >&2; exit 2 ;; esac
SESSIONS=$HOME/.cache/vergence-headless${SLOT:+-$SLOT}
[ -n "$SLOT" ] && [ -z "${VERGENCE_HEADLESS_DIR:-}" ] && export VERGENCE_HEADLESS_DIR="$SESSIONS"
APPS="vergence-term vergence-browser vergence-edit vergence-calc vergence-closeup vergence-reader vergence-disks
vergence-hw vergence-albumwall vergence-files vergence-settings vergence-remote-viewer vergence-player vergence-passwords"
[ $# -gt 0 ] && APPS="$*"

if [ -z "${TARGET:-}" ]; then
    TARGET=$ROOT/target-check/release
    (cd "$ROOT" && CARGO_TARGET_DIR=target-check cargo build -q --release --workspace) || exit 1
fi
RUN=$HOME/.cache/vergence-lab/app-check/$(date +%Y%m%d-%H%M%S)${SLOT:+-$SLOT}
mkdir -p "$RUN"
: > "$RUN/started"
. "$ROOT/tools/display-suite/lib.sh"
home=$HEADLESS_HOME

# How many wakeups in ten seconds left alone still count as idle: a stray
# one or two, not a timer (one every two seconds is five).
IDLE_MOST=2
# Apps whose window shows live readings (System Monitor's, Disks'):
# reading while seen is what they are for, so they are measured minimized,
# where they must be at rest like any other (scenarios 101 and 102).
LIVE_WHILE_SEEN="vergence-hw vergence-disks"

# said <rule> <PASS|FAIL|NOTE> <words>: the line, and the table's cell.
said() {
    printf '  %-7s %-4s %s\n' "$1" "$2" "$3"
    echo "$app $1 $2" >> "$RUN/$app.cells"
}

app_line() { vctl windows | grep "\"$app\"" | head -1; }
app_pid() { app_line | sed -n -E 's/.* pid ([0-9]+).*/\1/p'; }
app_at() { app_line | sed -n -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/p'; }
opened() { # the app's window is there (within eight seconds)
    i=0
    while [ -z "$(app_line)" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    [ -n "$(app_line)" ]
}
gone_pid() { # the process ended (within five seconds)
    i=0
    while kill -0 "$1" 2>/dev/null && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    ! kill -0 "$1" 2>/dev/null
}
# The times each of the app's threads woke of themselves so far, a line a
# thread ("tid count"). Kept per thread: a thread that ends takes its count
# with it, so a sum over the threads can go down (Settings' page threads
# end, and a sum gave "woke -1 times", counted as idle).
wakeups() {
    for t in /proc/"$1"/task/*; do
        [ -r "$t/status" ] || continue
        echo "${t##*/} $(awk '/^voluntary_ctxt_switches/ { print $2 }' "$t/status" 2>/dev/null)"
    done
}
# woke_between <before> <after>: how many times the threads woke between
# the two (a thread in both: its difference; one that started: all of it;
# one that ended: what it did before ending is not seen, at most a little).
woke_between() {
    awk 'NR == FNR { was[$1] = $2; next } { n += $2 - ($1 in was ? was[$1] : 0) } END { print n + 0 }' "$1" "$2"
}

check_static() {
    entry=$ROOT/data/applications/$app.desktop
    if [ ! -f "$entry" ]; then
        said APP-22 FAIL "no desktop entry (data/applications/$app.desktop)"
    else
        icon=$(sed -n 's/^Icon=//p' "$entry" | head -1)
        prog=$(sed -n 's/^Exec=//p' "$entry" | head -1 | cut -d' ' -f1)
        if [ ! -f "$ROOT/data/icons/$icon.svg" ]; then
            said APP-22 FAIL "its entry names the icon \"$icon\", and data/icons has none"
        elif [ "$(basename "$prog")" != "$app" ]; then
            said APP-22 FAIL "its entry starts \"$prog\", not $app"
        else
            said APP-22 PASS "entry and icon ($icon)"
        fi
    fi
    n=$(grep -l -- "$app" "$ROOT"/tools/display-suite/[0-9]*.sh 2>/dev/null | wc -l)
    if [ "$n" -gt 0 ]; then said APP-23 PASS "$n scenarios start it"; else said APP-23 FAIL "no scenario starts it"; fi
}

check_running() {
    headless "1920x1080 531x299@60" || { said run FAIL "no headless session"; return; }
    marker=$RUN/$app.started
    : > "$marker"
    sleep 1
    vctl spawn "$TARGET/$app" >/dev/null
    if ! opened; then
        said run FAIL "no window within eight seconds"
        return
    fi
    sleep 1.5
    pid=$(app_pid)
    vctl tree > "$RUN/$app.tree" 2>&1

    # APP-10: the app's own window in the tree; what a person works is a
    # control (not a label, a picture, a separator or a place that scrolls).
    awk -v app="($app," '
        BEGIN { m = split("button,checkbox,choice,radio,slider,switch,text field,text area", kinds, ","); for (i = 1; i <= m; i++) control[kinds[i]] }
        /^window / { mine = index($0, app) > 0; next }
        mine && /^ +#[0-9]+ / {
            kind = $0; sub(/^ +#[0-9]+ /, "", kind); sub(/ ".*/, "", kind)
            rest = $0; sub(/^ +#[0-9]+ [a-z ]+"/, "\"", rest); name = rest; sub(/" at .*/, "\"", name)
            if (!(kind in control)) next
            n++
            if (name == "\"\"") empty++
            else seen[kind " " name]++
        }
        END {
            for (k in seen) if (seen[k] > 1) { twice++; list = list (list ? ", " : "") k " x" seen[k] }
            print n + 0, empty + 0, twice + 0
            print list
        }' "$RUN/$app.tree" > "$RUN/$app.names"
    set -- $(head -1 "$RUN/$app.names") 0 0 0
    twice=$(sed -n 2p "$RUN/$app.names" | cut -c1-160)
    if [ "$1" = 0 ]; then
        said APP-10 NOTE "no controls in its window as it opens"
    elif [ "$2" != 0 ]; then
        said APP-10 FAIL "$2 of $1 controls have no name"
    else
        said APP-10 PASS "$1 controls, each named"
    fi
    [ "$3" != 0 ] && said APP-10 NOTE "$3 names used twice: $twice"

    # APP-5: left alone for ten seconds, how often it woke: the pointer
    # away, and the keyboard in another window (a caret blinks in the window
    # that has it, as it should; a quiet app stands by to take it).
    by=vergence-calc
    [ "$app" = "$by" ] && by=vergence-closeup
    vctl spawn "$TARGET/$by" >/dev/null
    i=0
    while ! vctl windows | grep -q "\"$by\"" && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    by_line=$(vctl windows | grep "\"$by\"" | head -1)
    vctl focus "$(echo "$by_line" | cut -d' ' -f1)" >/dev/null
    vctl pointer 5 5 >/dev/null
    live=
    case " $LIVE_WHILE_SEEN " in *" $app "*)
        live=$(app_line | cut -d' ' -f1)
        vctl minimize "$live" >/dev/null ;;
    esac
    sleep 2
    wakeups "$pid" > "$RUN/$app.woke-before"
    sleep 10
    wakeups "$pid" > "$RUN/$app.woke-after"
    [ -n "$live" ] && vctl restore "$live" >/dev/null
    woke=$(woke_between "$RUN/$app.woke-before" "$RUN/$app.woke-after")
    by_pid=$(echo "$by_line" | sed -n -E 's/.* pid ([0-9]+).*/\1/p')
    [ -n "$by_pid" ] && kill "$by_pid" 2>/dev/null && gone_pid "$by_pid"
    # Measured only if the app was there throughout: no pid, or a process
    # gone by the end, is a failure to measure, never a pass.
    if [ -z "$pid" ] || [ ! -s "$RUN/$app.woke-before" ] || ! kill -0 "$pid" 2>/dev/null; then
        said APP-5 FAIL "not measured: the app's process was not there throughout the ten seconds"
    elif [ "$woke" -le "$IDLE_MOST" ]; then
        said APP-5 PASS "woke $woke times in ten seconds left alone${live:+ (minimized: it reads live while seen)}"
    else
        said APP-5 FAIL "woke $woke times in ten seconds left alone (at most $IDLE_MOST)"
    fi

    # APP-8: its command table as a table of keys (vctl commands): each key
    # one a key can be, none answered by two commands. A key written wrong
    # is a shortcut that silently does nothing.
    table=$(vctl commands "$(app_line | cut -d' ' -f1)")
    faults=$(echo "$table" | sed -n 's/^FAULT //p')
    if [ -n "$faults" ]; then
        echo "$faults" | while IFS= read -r f; do said APP-8 FAIL "its keys: $f"; done
    else
        said APP-8 PASS "its keys: $(echo "$table" | grep -c ' keys "[^"]') commands with keys, each a key of its own"
    fi

    # APP-8: Ctrl+, opens a window named for its settings.
    before=$(vctl windows | grep -c '^[0-9]')
    vctl focus "$(app_line | cut -d' ' -f1)" >/dev/null
    sleep 0.3
    vctl key ctrl+, >/dev/null
    sleep 1.2
    settings=$(vctl windows | grep -i 'settings' | grep -v "^[0-9]* native \"[^\"]*\" \"vergence-settings\"" | head -1)
    now=$(vctl windows | grep -c '^[0-9]')
    if [ -n "$settings" ] && [ "$now" -gt "$before" ]; then
        said APP-8 PASS "Ctrl+, opened $(echo "$settings" | sed -E 's/^[0-9]+ native ("[^"]*").*/\1/')"
        spid=$(echo "$settings" | sed -n -E 's/.* pid ([0-9]+).*/\1/p')
        [ -n "$spid" ] && [ "$spid" != "$pid" ] && kill "$spid" 2>/dev/null
    elif [ "$app" = vergence-settings ]; then
        said APP-8 NOTE "it is the settings"
    else
        said APP-8 NOTE "Ctrl+, opened no settings window (none, or not by that key)"
    fi
    vctl key Escape >/dev/null
    sleep 0.3

    # APP-1: moved, ended, started again: where it was put.
    # Moved sideways only: a tall window put lower would not fit above the
    # dock, and the server brings such a window back onto the screen.
    set -- $(app_at) 0 0
    vctl move "$(app_line | cut -d' ' -f1)" 123 "$2" >/dev/null
    sleep 1
    put=$(app_at)
    kill "$pid" 2>/dev/null
    if ! gone_pid "$pid"; then
        said APP-1 NOTE "it did not end when asked to (SIGTERM); not checked"
        kill -9 "$pid" 2>/dev/null
    else
        sleep 1
        vctl spawn "$TARGET/$app" >/dev/null
        if ! opened; then
            said APP-1 FAIL "no window when started again"
        else
            sleep 1
            back=$(app_at)
            if [ "$back" = "$put" ]; then
                said APP-1 PASS "back where it was put ($back)"
            else
                said APP-1 FAIL "put at $put, back at $back"
            fi
            pid=$(app_pid)
            kill "$pid" 2>/dev/null
            gone_pid "$pid" || kill -9 "$pid" 2>/dev/null
        fi
    fi

    # APP-20: what it made in the home folder, anyone else's to read or not.
    # (Paths in the home, so the home's own folder is never what matches.)
    find "$home" -type f -newer "$marker" -perm /077 2>/dev/null \
        | sed "s|^$home/||" \
        | grep -v -e '^\.cache/vergence-lab/' -e '^\.cache/vergence-headless/' -e '^\.cache/mesa' -e '^\.cache/fontconfig' \
        > "$RUN/$app.open-files"
    n=$(wc -l < "$RUN/$app.open-files")
    if [ "$n" = 0 ]; then
        said APP-20 PASS "nothing it made can be read by others"
    else
        said APP-20 FAIL "$n files others can read: $(head -3 "$RUN/$app.open-files" | tr '\n' ' ')"
    fi
    "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
}

: > "$RUN/cells"
# The rules read from the code first: no session, seconds.
echo "the apps' code (tools/app-check-source.py):"
python3 "$ROOT/tools/app-check-source.py" --cells "$RUN/cells" $APPS 2>&1 | tee "$RUN/source.txt" | grep -E ' (FAIL|NOTE) |^==|failed$|matching nothing|^  line'
echo

# One app, its sessions in folder $2: its lines on stdout, its cells in
# $RUN/<app>.cells.
check_app() {
    app=$1
    HEADLESS=$2
    HEADLESS_HOME=$2/home
    home=$HEADLESS_HOME
    VERGENCE_HEADLESS_DIR=$2
    VERGENCE_MONITORLESS_DIR=$2/monitorless
    export VERGENCE_HEADLESS_DIR VERGENCE_MONITORLESS_DIR
    : > "$RUN/$app.cells"
    echo "$app"
    check_static
    if [ -x "$TARGET/$app" ]; then
        check_running 2>&1
    else
        said run FAIL "not built ($TARGET/$app)"
    fi
    "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
}

# A worker: the apps not yet taken (a folder made in $RUN/.claimed takes
# one), each in its own subshell, its lines kept in $RUN/<app>.lines.
worker() {
    for a in $APPS; do
        mkdir "$RUN/.claimed/$a" 2>/dev/null || continue
        (check_app "$a" "$1") > "$RUN/$a.lines" 2>&1
        [ "$JOBS" -gt 1 ] && echo "  ($a checked)" >&2
    done
}

mkdir -p "$RUN/.claimed"
if [ "$JOBS" -le 1 ]; then
    HOMES=$HEADLESS_HOME
    for a in $APPS; do
        mkdir "$RUN/.claimed/$a"
        (check_app "$a" "$HEADLESS") 2>&1 | tee "$RUN/$a.lines"
    done
else
    HOMES=
    k=1
    while [ $k -le "$JOBS" ]; do
        HOMES="$HOMES $SESSIONS-c$k/home"
        worker "$SESSIONS-c$k" &
        k=$((k + 1))
    done
    wait
    for a in $APPS; do cat "$RUN/$a.lines"; done
fi
for a in $APPS; do cat "$RUN/$a.lines"; done > "$RUN/log.txt"
for a in $APPS; do cat "$RUN/$a.cells" 2>/dev/null; done >> "$RUN/cells"

# APP-20 again, over everything Vergence keeps in the test home (an app
# checked above is only seen writing what it wrote while it was checked):
# what others can read, to be traced to its app by its path. Files written
# during this run are to be traced and fixed; older ones were left by an
# earlier run or an older build and are listed apart (a fixed app rewrites
# its file owner-only the next time it saves it).
# (Every worker's home: paths shown in the home, whichever it is.)
: > "$RUN/open-files"
: > "$RUN/open-files-older"
for home in $HOMES; do
    kept="$home/.config/vergence $home/.local/state/vergence $home/.local/share/vergence"
    find $kept -type f -perm /077 -newer "$RUN/started" 2>/dev/null | sed "s|^$home/||" >> "$RUN/open-files"
    find $kept -type f -perm /077 ! -newer "$RUN/started" 2>/dev/null | sed "s|^$home/||" >> "$RUN/open-files-older"
done
sort -u -o "$RUN/open-files" "$RUN/open-files"
sort -u -o "$RUN/open-files-older" "$RUN/open-files-older"
{
    if [ -s "$RUN/open-files" ]; then
        echo
        echo "APP-20, written in the test home during this run, readable by others (trace each to its app):"
        sed 's/^/  /' "$RUN/open-files"
    fi
    if [ -s "$RUN/open-files-older" ]; then
        echo
        echo "APP-20, older files in the test home readable by others (an earlier run or build):"
        sed 's/^/  /' "$RUN/open-files-older"
    fi
} | tee -a "$RUN/log.txt"

# The table: an app a row, a rule a column; the worst a rule got (a NOTE
# beside a PASS shows as "pass*").
echo
awk '
    { cell = $1 SUBSEP $2; apps[$1]; rules[$2]
      if ($3 == "FAIL") got[cell] = "FAIL"
      else if ($3 == "PASS" && got[cell] == "") got[cell] = "pass"
      else if ($3 == "NOTE" && got[cell] == "") got[cell] = "note"
      else if ($3 == "NOTE" && got[cell] == "pass") got[cell] = "pass*"
      else if ($3 == "PASS" && got[cell] == "note") got[cell] = "pass*"
      if ($3 == "FAIL") fails++ }
    END {
        n = split("APP-1 APP-5 APP-8 APP-10 APP-13 APP-15 APP-17 APP-20 APP-22 APP-23 APP-27 APP-28 APP-30 APP-31 APP-32 APP-33 run", order, " ")
        printf "%-24s", "app"
        for (i = 1; i <= n; i++) if (order[i] in rules) printf "%-8s", order[i]
        printf "\n"
        m = split(list, row, " ")
        for (j = 1; j <= m; j++) {
            a = row[j]
            if (!(a in apps)) continue
            printf "%-24s", a
            for (i = 1; i <= n; i++) if (order[i] in rules) printf "%-8s", (got[a SUBSEP order[i]] == "" ? "-" : got[a SUBSEP order[i]])
            printf "\n"
        }
        printf "\n%d failed; the log and each app'"'"'s tree in %s\n", fails + 0, dir
        exit fails > 0
    }' dir="$RUN" list="$(echo $APPS)" "$RUN/cells" > "$RUN/table.txt"
failed=$?
cat "$RUN/table.txt"
cat "$RUN/table.txt" >> "$RUN/log.txt"
exit $failed
