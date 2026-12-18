# System Monitor: every page reached by its name (the tabs), each page's own picture taken, and the page shown said in
# the meaning tree. The pictures are what a change to the layout is judged
# by: look at them.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-hw" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-hw"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    check "$(yes_if "vctl windows | grep -q '\"vergence-hw\"'")" "System Monitor opens"
    # A few readings, so the charts have something in them.
    sleep 4
    w=$(win_index "System Monitor")
    check "$(yes_if "[ -n '$w' ]")" "its window is found by its title"
    # vctl find says "nothing at ..." when nothing is there.
    found() { vctl find "$1" | grep -q . && ! vctl find "$1" | grep -q '^nothing at'; }
    press() { n=$(vctl find "* > button:$1" | head -1 | sed -E 's/.*#([0-9]+).*/\1/'); [ -n "$n" ] && vctl act "$w" "$n" press >/dev/null; sleep 1.5; }
    picture "System Monitor" opened >/dev/null
    for page in Processors Memory Storage Network Graphics; do
        press "$page"
        check "$(yes_if "found '* > scroll area:$page'")" "the $page page shows when its name is pressed"
        picture "System Monitor" "page-$page" >/dev/null
    done
    # The process list: under the graphs on the resource pages, alone on
    # All processes; none on Network (no per-process network count).
    press Processors
    check "$(yes_if "found '* > scroll area:Processes'")" "Processors shows the process list"
    check "$(yes_if "found '* > button:Sort by % CPU'")" "the list can be sorted by CPU"
    press "All processes"
    check "$(yes_if "found '* > scroll area:Processes'")" "All processes shows the list"
    picture "System Monitor" page-All >/dev/null
    press "Tree view"
    picture "System Monitor" page-All-tree >/dev/null
    press "Tree view"
    # A process chosen, its details beside the list: this window's own.
    press "vergence-hw"
    press "Process details"
    # The list is the machine's, sorted by use and read again every moment: on
    # a busy machine (a build, another run of the suite) the row can move as
    # it is pressed and nothing is chosen. Pressed once more then.
    vctl tree | grep -q 'Threads (' || press "vergence-hw"
    check "$(yes_if "found '* > scroll area:Process details'")" "the details pane opens"
    check "$(yes_if "vctl tree | grep -q 'Threads ('")" "it lists the chosen process's threads"
    picture "System Monitor" page-All-details >/dev/null
    # Ending a process of the person's own: one this test started (a copy
    # of sleep by a name of its own), found by searching, asked about,
    # ended; stopped by its pid afterwards whatever happened.
    # Its name is this run's own (hwtarget, or hwNAMEtarget in a run with
    # VERGENCE_SUITE_SLOT, neither inside the other): the process list is the
    # machine's, so a run of the suite beside this one shows here too, and
    # the search must find this run's alone.
    tname=hw${VERGENCE_SUITE_SLOT:-}target
    target=$OUT/$tname
    cp "$(command -v sleep)" "$target"
    "$target" 600 &
    tpid=$!
    sleep 2.5
    n=$(vctl find "* > text field:Search processes" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$w" "$n" set "$tname" >/dev/null
    sleep 2
    press "$tname"
    press "Quit process"
    check "$(yes_if "found '* > button:Cancel'")" "Quit asks first"
    picture "System Monitor" page-All-asking >/dev/null
    press Quit
    sleep 1
    check "$(yes_if "! kill -0 $tpid 2>/dev/null")" "the process ends when the question is answered"
    kill "$tpid" 2>/dev/null
    wait "$tpid" 2>/dev/null
    # The same from a row's right-click menu, without the pane: the row is
    # chosen and the server shows the app's menu where the click was.
    "$target" 600 &
    tpid=$!
    sleep 2.5
    vctl act "$w" "$n" set "$tname" >/dev/null
    sleep 2
    press "Process details"
    check "$(yes_if "! found '* > scroll area:Process details'")" "the pane closed before the right click"
    at=$(vctl find "* > button:$tname" | head -1 | sed -E 's/.* at ([0-9-]+),([0-9-]+) ([0-9]+)x([0-9]+) .*/\1 \2 \3 \4/')
    set -- $at
    vctl pointer $(( $1 + $3 / 3 )) $(( $2 + $4 / 2 )) >/dev/null; sleep 0.3
    vctl press right >/dev/null; vctl release right >/dev/null; sleep 1.2
    shot MEM-1 row-menu >/dev/null
    # The menu is the server's (not in the app's tree): its log says so.
    check "$(yes_if "grep -q 'right-click menu: 11 lines' '$HEADLESS/server.log'")" "a row's right click opens its menu (11 lines)"
    # Its first line, Quit, just below and right of the click: asked in the
    # pane, which opens for it; answered, the process ends.
    vctl pointer $(( $1 + $3 / 3 + 40 )) $(( $2 + $4 / 2 + 20 )) >/dev/null; sleep 0.3
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 1.2
    check "$(yes_if "found '* > scroll area:Process details' && found '* > button:Cancel'")" "Quit from the menu: the pane opens and asks"
    press Quit
    sleep 1
    check "$(yes_if "! kill -0 $tpid 2>/dev/null")" "the process ends when the question is answered"
    kill "$tpid" 2>/dev/null
    wait "$tpid" 2>/dev/null
    vctl act "$w" "$n" set "" >/dev/null
    press "Process details"
    press Network
    check "$(yes_if "! found '* > scroll area:Processes'")" "Network shows no process list"
    # Force Quit's All Processes… opens System Monitor on All processes.
    vctl spawn "env PATH=$TARGET:/usr/local/bin:/usr/bin:/bin $TARGET/vergence-quit" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-quit"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 1.5
    q=$(vctl windows | grep '"vergence-quit"' | head -1 | cut -d' ' -f1)
    n=$(vctl find "Force Quit > button:All processes" | head -1 | sed -E 's/.*#([0-9]+).*/\1/')
    vctl act "$q" "$n" press >/dev/null
    i=0; while [ "$(vctl windows | grep -c '"System Monitor"')" -lt 2 ]; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    sleep 2
    check "$(yes_if "[ \$(vctl windows | grep -c '\"System Monitor\"') -ge 2 ] && vctl tree | grep -q 'button \"All processes\" = \"marked\"'")" "Force Quit's All Processes opens System Monitor on All processes"
    # The whole screen, for the window with its bar.
    press Processors
    vctl pointer 2 2 >/dev/null; sleep 1
    shot MEM-1 screen >/dev/null
    win_geo "System Monitor" > "$OUT/window-geometry.txt"
}
