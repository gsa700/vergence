# Terminal's shortcuts come through the same matcher as every app's, from
# its command table: the text size with Ctrl and =, - and 0 (the first pane
# runs a loop that writes its width into the title, so a bigger text is
# fewer columns), a new tab with Ctrl+Shift+T, and round the tabs with
# Ctrl+Tab and Ctrl+Shift+Tab.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    loop=$HEADLESS_HOME/vg-cols.sh
    printf '%s\n' 'while :; do printf "\033]0;cols %s\007" "$(stty size | cut -d" " -f2)"; sleep 0.2; done' > "$loop"
    vctl spawn "$TARGET/vergence-term -e sh $loop" >/dev/null
    term_line() { vctl windows | grep '"vergence-term"' | head -1; }
    cols() { term_line | sed -n -E 's/.*"cols ([0-9]+)".*/\1/p'; }
    wait_cols() { # wait_cols <test on $c>: until the title's width passes it
        i=0
        while [ $i -lt 40 ]; do
            c=$(cols)
            [ -n "$c" ] && eval "$1" && return 0
            sleep 0.2; i=$((i + 1))
        done
        return 1
    }
    no_cols() { [ -z "$(cols)" ]; }
    wait_cols '[ "$c" -gt 0 ]'
    whole=$(cols)
    check "$(yes_if "[ -n '$whole' ]")" "the loop's width in the title (cols $whole)"
    [ -n "$whole" ] || { rm -f "$loop"; return; }
    vctl focus "$(term_line | cut -d' ' -f1)" >/dev/null; sleep 0.3
    # The window keeps to whole cells as the size changes, so the widths are
    # compared with each other, not with the first.
    vctl key ctrl+= >/dev/null
    check "$(yes_if "wait_cols '[ \"\$c\" -lt $whole ]'")" "Ctrl+= makes the text bigger ($(cols) columns)"
    big=$(cols)
    vctl key ctrl+0 >/dev/null
    check "$(yes_if "wait_cols '[ \"\$c\" -gt $big ]'")" "Ctrl+0 puts the size back ($(cols))"
    usual=$(cols)
    vctl key ctrl+- >/dev/null
    check "$(yes_if "wait_cols '[ \"\$c\" -gt $usual ]'")" "Ctrl+- makes it smaller ($(cols) columns)"
    vctl key ctrl+0 >/dev/null; sleep 0.5
    # A second tab: the title is its shell's, not the loop's.
    vctl key ctrl+shift+t >/dev/null
    check "$(yes_if 'wait_for 8 no_cols')" "Ctrl+Shift+T opens a tab"
    vctl key ctrl+Tab >/dev/null
    check "$(yes_if "wait_cols '[ \"\$c\" -gt 0 ]'")" "Ctrl+Tab goes round to the first tab"
    vctl key ctrl+shift+Tab >/dev/null
    check "$(yes_if 'wait_for 8 no_cols')" "Ctrl+Shift+Tab goes back to the second"
    pid=$(term_line | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    rm -f "$loop"
}
