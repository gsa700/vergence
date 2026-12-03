# The bus's window of versions (bus version 59): a program built for an older
# bus version keeps working with a newer server. The machine's installed
# Calculator (from its package, often built against an older bus than this
# checkout's server) is started in the test session: it connects, the
# server agrees on the version it speaks, and its window opens. Skipped
# where no Calculator is installed.
scenario() {
    calc=/usr/bin/vergence-calc
    [ -x "$calc" ] || { echo "  skip no installed vergence-calc"; return; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    log=$HOME/.cache/vergence-headless/server.log
    vctl spawn "$calc" >/dev/null
    i=0; while ! vctl windows | grep -q '"vergence-calc"'; do sleep 0.2; i=$((i + 1)); [ $i -gt 50 ] && break; done
    check "$(yes_if "vctl windows | grep -q '\"vergence-calc\"'")" "the installed Calculator's window opens on this server"
    said=$(grep -o 'is "vergence-calc"[^)]*bus version [0-9]*' "$log" 2>/dev/null | tail -1 | grep -o '[0-9]*$')
    echo "  .. it and the server speak bus version ${said:-?}"
    check "$(yes_if "[ -n '$said' ]")" "the server agreed a version with it (${said:-none})"
}
