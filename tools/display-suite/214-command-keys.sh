# A command's keys work by being in the window's command table: a key no
# control used arrives as the command, once. Calculator's Ctrl+N (it checks
# no keys for its commands itself) opens one more window, not two, and
# System Monitor's Ctrl+2, which no code of its own ever answered, changes
# the page. Ctrl+W closes a window that has no tabs.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    count() { vctl windows | grep -c "\"$1\""; }
    is() { [ "$(count "$1")" = "$2" ]; }
    first() { vctl windows | grep "\"$1\"" | head -1 | cut -d' ' -f1; }
    vctl spawn "$TARGET/vergence-calc" >/dev/null
    wait_for 10 win_up vergence-calc; sleep 1.5
    vctl focus "$(first vergence-calc)" >/dev/null; sleep 0.3
    vctl key ctrl+n >/dev/null
    check "$(yes_if 'wait_for 8 is vergence-calc 2')" "Ctrl+N opens a Calculator window ($(count vergence-calc) now)"
    sleep 1.5
    check "$(yes_if 'is vergence-calc 2')" "and only one"
    # Close window is Ctrl+W in a window with no tabs: the one with the
    # keyboard goes, the other stays.
    vctl key ctrl+w >/dev/null
    check "$(yes_if 'wait_for 8 is vergence-calc 1')" "Ctrl+W closes that window ($(count vergence-calc) left)"
    for pid in $(vctl windows | grep '"vergence-calc"' | sed -E 's/.* pid ([0-9]+).*/\1/'); do
        case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    done
    sleep 0.5
    vctl spawn "$TARGET/vergence-hw" >/dev/null
    wait_for 10 win_up vergence-hw; sleep 2
    w=$(first vergence-hw)
    vctl focus "$w" >/dev/null; sleep 0.3
    before=$(vctl tree "$w" | grep -cE 'button|label')
    b1=$(vctl tree "$w" | grep -E 'selected|chosen' | head -3)
    vctl key ctrl+2 >/dev/null; sleep 1.5
    b2=$(vctl tree "$w" | grep -E 'selected|chosen' | head -3)
    check "$(yes_if "[ -n \"\$b2\" ] && [ \"\$b1\" != \"\$b2\" ]")" "System Monitor: Ctrl+2 goes to its second page"
    pid=$(vctl windows | grep '"vergence-hw"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
}
