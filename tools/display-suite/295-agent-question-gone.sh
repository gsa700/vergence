# Agents' questions taken down with no answer: nothing that waits on one may
# wait for ever. Two connections of one agent (the same name and program) ask
# for the same app: one question for both. The one that asked goes: the other
# still waits, so the question stays up, and its answer reaches it. A
# Terminal that ends while a question about its tab is up: the request
# waiting on it hears so.
scenario() {
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    mkdir -p "$HEADLESS_HOME/.config/vergence"
    printf '[agents]\nenabled = true\n' > "$HEADLESS_HOME/.config/vergence/desktop.toml"
    rm -f "$HEADLESS_HOME/.local/state/vergence/agents.tsv"
    sleep 1.6
    va() { timeout 25 "$TARGET/vagent" --name Claude "$@" 2>&1; }
    asking() { vctl agents | grep -q "^asking.*$1"; }
    pid_of() { vctl windows | grep "\"$1\"" | head -1 | sed -nE 's/.* pid ([0-9]+) .*/\1/p'; }
    id_of() { va windows | grep "($1)" | head -1 | sed -E 's/^..([0-9]+)\/([0-9]+) .*/\1 \2/'; }

    vctl spawn "$TARGET/vergence-edit" >/dev/null
    wait_for 10 win_up vergence-edit
    sleep 1
    set -- $(id_of vergence-edit)
    EC=${1:-0} EW=${2:-0}
    "$TARGET/vagent" --name Claude tree "$EC" "$EW" > "$OUT/first.txt" 2>&1 &
    first=$!
    check "$(yes_if "wait_for 8 asking '1 requests waiting'")" "the first connection's request asks"
    va tree "$EC" "$EW" > "$OUT/second.txt" &
    second=$!
    check "$(yes_if "wait_for 8 asking '1 questions, 2 requests waiting'")" "the second waits on the same question"
    kill "$first"
    sleep 1
    vctl agents > "$OUT/agents-after.txt"
    check "$(yes_if "grep -q '^asking.*1 questions, 1 requests waiting' '$OUT/agents-after.txt'")" "the first gone: the question stays for the second"
    sleep 1
    vctl agent-answer now >/dev/null
    wait "$second"
    rc=$?
    check "$(yes_if "[ $rc = 0 ] && [ -s '$OUT/second.txt' ]")" "the answer reaches the second (exit $rc)"

    vctl spawn "$TARGET/vergence-term" >/dev/null
    wait_for 10 win_up vergence-term
    sleep 1.5
    term=$(pid_of vergence-term)
    set -- $(id_of vergence-term)
    va tree "${1:-0}" "${2:-0}" > "$OUT/tab.txt" &
    tab=$!
    check "$(yes_if "wait_for 8 asking 'tab '")" "a question about a Terminal's tab"
    [ -n "$term" ] && kill -9 "$term"
    wait "$tab"
    rc=$?
    check "$(yes_if "[ $rc != 0 ] && [ $rc != 124 ] && grep -q 'closed' '$OUT/tab.txt'")" "Terminal gone: the request hears why (exit $rc: $(head -1 "$OUT/tab.txt"))"
    check "$(yes_if "! asking ''")" "nothing is asked any more"
}
