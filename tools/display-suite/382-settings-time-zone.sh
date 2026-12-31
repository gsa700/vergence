# Settings > Date & Time > Change…: the system's time zones by city, a search
# by city or country, and the way back. None is
# chosen here: that would ask the vdm of the machine the suite runs on.
scenario() {
    [ -f /usr/share/zoneinfo/zone.tab ] || { echo "  skip no zone list"; check 1 "skipped: no zone list"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    vctl spawn "$TARGET/vergence-settings --page 'date & time'" >/dev/null
    tree() { vctl tree; }
    has() { i=0; while ! tree | grep -q "$1" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done; tree | grep -q "$1"; }
    gone() { i=0; while tree | grep -q "$1" && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done; ! tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    check "$(yes_if 'has "button \"Change the time zone\""')" "the page has a button to change the zone"
    wait_for 10 win_up vergence-settings
    w=$(vctl windows | grep '"vergence-settings"' | head -1 | cut -d' ' -f1)
    sleep 0.3
    shot MEM-1 date-time >/dev/null
    for _ in 1 2; do
        vctl act "$w" "$(node 'button "Change the time zone"')" press >/dev/null
        has 'text field "Search time zones"' && break
    done
    check "$(yes_if 'has "text field \"Search time zones\""')" "it opens the list, with a search"
    check "$(yes_if 'has "button \"Abidjan, "')" "the cities in order"
    [ -L /etc/localtime ] && check "$(yes_if 'has "Set to .* now"')" "and which it is set to"
    shot MEM-1 zones >/dev/null
    f=$(node 'text field "Search time zones"')
    vctl act "$w" "$f" set "sweden" >/dev/null
    check "$(yes_if 'has "button \"Stockholm, Sweden"')" "a search by country finds its city"
    check "$(yes_if 'gone "button \"Abidjan, "')" "and nothing else"
    shot MEM-1 zones-found >/dev/null
    vctl act "$w" "$f" set "zzzz" >/dev/null
    check "$(yes_if 'has "No city matches"')" "a search that finds nothing says so"
    vctl act "$w" "$(node 'button "Back to Date & Time"')" press >/dev/null
    check "$(yes_if 'has "button \"Change the time zone\""')" "and back"
}
