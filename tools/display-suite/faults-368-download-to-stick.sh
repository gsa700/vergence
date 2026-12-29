# A download to a USB drive (vergence-faults' stick, slow, as the person's
# Downloads folder): kept on the computer while it comes, then copied to the
# drive, waiting for its turn if something else writes there; done only when
# the drive has it; canceled, it leaves nothing; the drive pulled out in the
# middle of it, that is said, and the download is on the computer instead.
scenario() {
    command -v python3 >/dev/null || { echo "  skip no python3"; return; }
    cat > "$OUT/serve.py" <<'EOF'
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
SIZE = 12_000_000
class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def do_GET(self):
        self.send_response(200)
        self.send_header('Content-Type', 'application/zip')
        self.send_header('Content-Length', str(SIZE))
        self.end_headers()
        try:
            self.wfile.write(bytes(range(250)) * (SIZE // 250))
        except OSError:
            pass
HTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
EOF
    port=$(free_port)
    python3 -I "$OUT/serve.py" "$port" >"$OUT/site.log" 2>&1 &
    site=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site 2>/dev/null; return; }
    usb=$FAULTS/gone
    dl=$HEADLESS_HOME/Downloads
    coming=$HEADLESS_HOME/.local/share/vergence/web/coming
    disk=$FAULTS/usb/sdz
    src=$HEADLESS_HOME/from
    kept=$OUT/downloads-list
    mkdir -p "$disk" "$src/deck"; echo 1 > "$disk/removable"
    n=100; while [ $n -lt 160 ]; do echo $n > "$src/deck/$n.txt"; n=$((n + 1)); done
    # The person's Downloads is on the drive, and put back after.
    [ -e "$dl" ] && mv "$dl" "$dl.before"
    ln -s "$usb" "$dl"
    rm -f "$HEADLESS_HOME"/vg-*.zip "$kept"
    rm -rf "$HEADLESS_HOME/.local/state/vergence/navigate-tabs"
    printf '#!/bin/sh\nLD_PRELOAD=%s VERGENCE_FAULTS="%s=slow=500,gone:%s;%s=stick:%s,gone:%s;%s=slow=120" VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=%s exec "$@"\n' \
        "$FAULTLIB" "$dl" "$FAULTS/pulled" "$usb" "$disk" "$FAULTS/pulled" "$src/deck" "$kept" > "$OUT/on-stick.sh"
    chmod +x "$OUT/on-stick.sh"
    get() { vctl spawn "$OUT/on-stick.sh $TARGET/vergence-browser http://127.0.0.1:$port/$1" >/dev/null; }
    lists() { says vergence-transfers "$1"; }
    none_coming() { [ -z "$(all "$coming")" ]; }
    all() { ls -A "$1" 2>/dev/null | tr '\n' ' '; }
    whole() { [ "$(stat -c %s "$1" 2>/dev/null)" = 12000000 ]; }
    does() {
        set -- "$1" "$(app_index vergence-transfers)"
        vctl act "$2" "$(vctl tree "$2" | grep -E "button \"$1\"" | tail -1 | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press >/dev/null
    }
    vctl spawn "$TARGET/vergence-transfers" >/dev/null
    wait_for 8 win_up vergence-transfers

    get vg-one.zip
    check "$(yes_if "wait_for 20 lists 'Copying to'")" "what has come is copied to the drive"
    vctl tree > "$OUT/copying.tree.txt"
    check "$(yes_if "wait_for 5 test -e '$usb/vg-one.zip.part' && not none_coming && [ ! -e '$usb/vg-one.zip' ]")" "from the computer, under another name until it is whole ($(all "$usb"))"
    vctl focus "$(app_index vergence-transfers)" >/dev/null; sleep 0.4
    shot MEM-1 copying >/dev/null
    check "$(yes_if "wait_for 30 whole '$usb/vg-one.zip' && wait_for 5 lists 'button \"Open\"'")" "then it is there, and can be opened ($(all "$usb"))"
    check "$(yes_if "wait_for 5 none_coming")" "and nothing of it is left on the computer"

    # Something else writes to the drive: it waits.
    vctl spawn "$OUT/on-stick.sh $TARGET/vergence-files $src" >/dev/null; wait_for 8 win_up vergence-files; sleep 1.2
    key() { vctl focus "$(app_index vergence-files)" >/dev/null; sleep 0.3; vctl key "$1" >/dev/null; sleep "${2:-0.5}"; }
    key ctrl+a; key ctrl+c
    vctl spawn "$OUT/on-stick.sh $TARGET/vergence-files $usb" >/dev/null; sleep 2
    vctl key ctrl+v >/dev/null
    check "$(yes_if "wait_for 8 lists 'Copying from from to'")" "a copy to the drive is going"
    get vg-two.zip
    check "$(yes_if "wait_for 20 lists 'Waiting for' && [ ! -e '$usb/vg-two.zip.part' ]")" "a download waits for its turn there ($(all "$usb"))"
    vctl focus "$(app_index vergence-transfers)" >/dev/null; sleep 0.4
    shot MEM-1 waiting >/dev/null
    check "$(yes_if "wait_for 40 whole '$usb/vg-two.zip' && [ \"\$(ls '$usb/deck' | wc -l)\" = 60 ]")" "and is put there after it ($(all "$usb"))"

    get vg-three.zip
    wait_for 20 test -e "$usb/vg-three.zip.part"
    does Cancel
    check "$(yes_if "wait_for 8 test ! -e '$usb/vg-three.zip.part' && [ ! -e '$usb/vg-three.zip' ] && wait_for 5 none_coming")" "canceled, it leaves nothing on either ($(all "$usb"))"

    get vg-four.zip
    wait_for 20 test -e "$usb/vg-four.zip.part"; sleep 1
    rm -r "$disk"; unplug
    check "$(yes_if "wait_for 12 lists 'pulled out too early.*vg-four.zip.* is in Home instead'")" "the drive pulled out: it is said, and where the download is"
    check "$(yes_if "whole '$HEADLESS_HOME/vg-four.zip'")" "it is there, whole"
    vctl tree > "$OUT/pulled.tree.txt"; vctl notes > "$OUT/notes.txt"
    check "$(yes_if "grep -q 'was pulled out too early' '$OUT/notes.txt' && ! grep -q 'was not downloaded' '$OUT/notes.txt'")" "said once, by a notification"
    vctl focus "$(app_index vergence-transfers)" >/dev/null; sleep 0.4
    shot MEM-1 pulled >/dev/null

    rm -f "$dl"; [ -e "$dl.before" ] && mv "$dl.before" "$dl"
    rm -rf "$src" "$HEADLESS_HOME"/vg-*.zip
    kill $site 2>/dev/null
}
