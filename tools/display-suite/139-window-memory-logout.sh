# A logout keeps each window's place (window memory, memory.rs): Terminal's
# two windows closed by the session ending are not closed for good, so the
# server forgets neither token's place, and Terminal keeps both tokens for
# the next session. Before, both were forgotten and every window came back
# at the one last-closed place. A test screen's places are never written,
# so what the server forgot is read from its log. A window the user closes
# is still forgotten (the check is not empty).
scenario() {
    headless "1920x1080 531x299@60" || return 1
    log=$HEADLESS/server.log
    state=$HEADLESS_HOME/.local/state/vergence/terminal-windows
    rm -f "$state"
    terms() { vctl windows | grep -c '"vergence-term"'; }
    wait_terms() { i=0; while [ "$(terms)" != "$1" ] && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done; }
    forgotten() { grep -c 'vergence-term.*closed for good' "$log"; }

    vctl spawn "env SHELL=/bin/sh $TARGET/vergence-term" >/dev/null
    wait_terms 1; sleep 1
    vctl focus "$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.5
    vctl key ctrl+shift+n >/dev/null
    wait_terms 2; sleep 1
    vctl key ctrl+shift+n >/dev/null
    wait_terms 3; sleep 1
    # The third closed by the user: forgotten, and no longer kept.
    vctl focus "$(vctl windows | grep '"vergence-term"' | head -1 | cut -d' ' -f1)" >/dev/null; sleep 0.3
    vctl key ctrl+shift+w >/dev/null
    wait_terms 2
    i=0; while [ "$(forgotten)" -lt 1 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ $(terms) = 2 ] && [ $(forgotten) = 1 ]")" "a window the user closed: its place forgotten ($(terms) left, $(forgotten) forgotten)"
    i=0; while [ "$(grep -c '^window ' "$state" 2>/dev/null)" != 2 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ \"\$(grep -c '^window ' '$state')\" = 2 ]")" "Terminal keeps the two windows left"

    # Log Out: the dialog, Log Out its default.
    vctl action session.exit >/dev/null; sleep 0.5
    vctl key Return >/dev/null
    i=0; while vctl windows >/dev/null 2>&1 && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done
    check "$(yes_if "grep -q 'exit: every app closed' '$log'")" "the logout closed every window"
    check "$(yes_if "[ $(forgotten) = 1 ]")" "the logout forgot no window's place ($(forgotten) forgotten in all)"
    check "$(yes_if "[ \"\$(grep -c '^window ' '$state')\" = 2 ]")" "Terminal kept both windows' tokens for the next session"
}
