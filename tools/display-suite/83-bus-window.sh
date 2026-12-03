# The bus's window of versions (bus version 59): a program built for an older
# bus version keeps working with a newer server (the live half of the
# compatibility test, app packages milestone 1, step 3; the recorded half is
# vergence-protocol's tests/compat.rs). The machine's installed Calculator
# and Terminal (from its package, often built against an older bus than this
# checkout's server) are started in the test session: each connects, the
# server agrees on the version it speaks, and its window opens. Skipped
# where they are not installed.
scenario() {
    [ -x /usr/bin/vergence-calc ] || { echo "  skip no installed vergence-calc"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    log=$HOME/.cache/vergence-headless/server.log
    for app in vergence-calc vergence-term; do
        [ -x "/usr/bin/$app" ] || continue
        vctl spawn "/usr/bin/$app" >/dev/null
        i=0; while ! vctl windows | grep -q "\"$app\""; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
        check "$(yes_if "vctl windows | grep -q '\"$app\"'")" "the installed $app's window opens on this server"
        said=$(grep -o "is \"$app\"[^)]*bus version [0-9]*" "$log" 2>/dev/null | tail -1 | grep -o '[0-9]*$')
        echo "  .. $app and the server speak bus version ${said:-?}"
        check "$(yes_if "[ -n '$said' ]")" "the server agreed a version with $app (${said:-none})"
    done
}
