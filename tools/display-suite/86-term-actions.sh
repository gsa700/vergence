# A thing's actions on Terminal's right-click menu (actions.rs): a process
# named in the output (`pid=`) heads the menu with a process's lines, Quit
# asks first and ends it when answered; a folder named in the output offers
# New Tab Here, and the new tab's shell starts there. Each thing is the
# first word of the first row, where the click is aimed.
scenario() {
    home=$HOME/.cache/vergence-headless/home
    cfg=$home/.config/vergence/desktop.toml
    log=$HOME/.cache/vergence-headless/server.log
    found() { vctl find "$1" | grep -q . && ! vctl find "$1" | grep -q '^nothing at'; }
    # A terminal showing one line; the window's place in $wx $wy.
    show() {
        headless "1920x1080 531x299@60" || return 1
        kept=$(cat "$cfg" 2>/dev/null)
        printf '\n[terminal]\nblink = false\n' >> "$cfg"
        page=$home/vg-actions.sh
        # The line is printed once the window has its size, so it wraps
        # where the terminal's width is, as output does in use.
        printf "sleep 1.5\nprintf '%%s\\\\n' '%s'\nsleep 120\n" "$1" > "$page"
        vctl spawn "$TARGET/vergence-term -e sh $page" >/dev/null
        i=0; while ! vctl windows | grep -q '"vergence-term"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        sleep 3.5
        set -- $(vctl windows | grep '"vergence-term"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/')
        wx=$1; wy=$2
    }
    # A right click on the first word of the first row; then a left click on
    # the menu's line $1 (the thing's name is line 0, never chosen).
    choose() {
        vctl pointer $((wx + 30)) $((wy + 12)) >/dev/null; sleep 0.3
        vctl press right >/dev/null; vctl release right >/dev/null; sleep 1.2
        shot MEM-1 "menu-$2" >/dev/null
        vctl pointer $((wx + 70)) $((wy + 12 + 6 + $1 * 28 + 14)) >/dev/null; sleep 0.3
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 1.2
    }

    # A process of the person's own: one this test started (a copy of sleep
    # by a name of its own), stopped by its pid afterwards whatever happened.
    target=$OUT/acttarget
    cp "$(command -v sleep)" "$target"
    "$target" 600 &
    tpid=$!
    show "pid=$tpid acttarget" || { check 0 "headless session"; kill "$tpid" 2>/dev/null; return; }
    choose 1 process
    # The menu is the server's: its log says how many lines. The thing's
    # name, a process's ten lines and a line between, then the terminal's eleven.
    check "$(yes_if "grep -q 'right-click menu: 23 lines' '$log'")" "a process in the output heads the menu with its lines (23 lines)"
    check "$(yes_if "found 'Quit? > button:Cancel'")" "Quit from the menu asks first"
    check "$(yes_if "vctl tree | grep -q 'acttarget.*process $tpid'")" "the question names the process and its number"
    picture "Quit?" asking >/dev/null
    check "$(yes_if "kill -0 $tpid 2>/dev/null")" "nothing ends before the answer"
    q=$(win_index "Quit?")
    n=$(vctl find "Quit? > button:Quit" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    [ -n "$n" ] && vctl act "$q" "$n" press >/dev/null
    sleep 1
    check "$(yes_if "! kill -0 $tpid 2>/dev/null")" "the process ends when the question is answered"
    kill "$tpid" 2>/dev/null
    wait "$tpid" 2>/dev/null
    printf '%s\n' "$kept" > "$cfg"

    # A folder that is there: one of the scenario's own, its path longer
    # than the terminal is wide (found across the rows it wraps onto).
    deep=$OUT/a-folder-with-a-name-long-enough-to-wrap-onto-a-second-row-of-the-terminal
    mkdir -p "$deep"
    show "$deep is where" || { check 0 "headless session"; return; }
    choose 2 folder
    # Its name, Open in Files, New Tab Here, Copy Path (no prompt here: a
    # program is running, so nothing offers to type cd), a line, the eleven.
    check "$(yes_if "grep -q 'right-click menu: 16 lines' '$log'")" "a folder in the output heads the menu with its lines (16 lines)"
    sleep 1.5
    check "$(yes_if "vctl tree | grep -q 'cwd:$deep'")" "New Tab Here opens a tab whose shell is in that folder"
    rm -f "$page"
    printf '%s\n' "$kept" > "$cfg"
}
