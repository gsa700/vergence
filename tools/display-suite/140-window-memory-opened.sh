# Windows a program opens from another go back where they were (window
# memory, memory.rs): Terminal opens its second window from its first, so
# the server is told the first is its parent, and such a window used to get
# no memory until its style came (a dialog may be one): placed fresh,
# centered at the default size, whatever its token remembered. One that keeps
# a token is no dialog: remembered at once. Two windows moved apart,
# Terminal ended (not closed by the user: its tokens stay), started again:
# both come back where they were. In one session: a test screen's places
# live only in the server's memory.
scenario() {
    headless "1920x1080 531x299@60" || return 1
    state=$HEADLESS_HOME/.local/state/vergence/terminal-windows
    rm -f "$state"
    terms() { vctl windows | grep -c '"vergence-term"'; }
    wait_terms() { i=0; while [ "$(terms)" != "$1" ] && [ $i -lt 75 ]; do sleep 0.2; i=$((i + 1)); done; }
    # Each Terminal window's place and size, sorted: "x y w h" lines.
    places() {
        vctl windows | grep '"vergence-term"' \
            | sed -E 's/.*x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+).*/\1 \2 \3 \4/' | sort
    }
    index_of() { vctl windows | grep '"vergence-term"' | sed -n "${1}p" | cut -d' ' -f1; }

    vctl spawn "env SHELL=/bin/sh $TARGET/vergence-term" >/dev/null
    wait_terms 1; sleep 1
    vctl focus "$(index_of 1)" >/dev/null; sleep 0.5
    vctl key ctrl+shift+n >/dev/null
    wait_terms 2; sleep 1
    # Apart, each somewhere neither would start.
    # (A move changes the stacking order: the other is found by its place.)
    vctl move "$(index_of 1)" 140 160 >/dev/null; sleep 0.5
    other=$(vctl windows | grep '"vergence-term"' | grep -v 'x: 140, y: 160' | head -1 | cut -d' ' -f1)
    vctl move "$other" 1020 420 >/dev/null; sleep 0.5
    before=$(places)
    i=0; while [ "$(grep -c '^window ' "$state" 2>/dev/null)" != 2 ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    check "$(yes_if "[ \"\$(grep -c '^window ' '$state')\" = 2 ]")" "Terminal keeps both windows' tokens"

    # Ended, not closed by the user: its windows' tokens and places stay.
    spkill -x vergence-term
    wait_terms 0
    vctl spawn "env SHELL=/bin/sh $TARGET/vergence-term" >/dev/null
    wait_terms 2; sleep 1.5
    after=$(places)
    echo "  before: $(echo "$before" | tr '\n' ';')"
    echo "  after:  $(echo "$after" | tr '\n' ';')"
    check "$(yes_if "[ \"$(terms)\" = 2 ] && [ \"$before\" = \"$after\" ]")" "both windows came back where they were, the second (opened from the first) too"
}
