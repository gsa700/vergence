# Navigate's downloads: one button in the toolbar that is the indicator and
# the way in. Not there until the first download; its arrow fills as a
# download comes and is full when one has finished unlooked at; its panel
# lists each download with the one thing to do with it now (Cancel, Show in
# Files, Try Again) and the Downloads folder at its foot. Closing the tab a
# download began in does not stop it. One that ends with Navigate not in
# front is told by a notification. The list is the web service's, one for
# every Navigate window: a download begun in a second window shows in the
# first, goes on when the second closes, and is canceled from the first.
# With the last window closed it goes on in Transfers, where it is canceled or
# its file found once it is there. The list is history: kept for the next
# start, and gone with Clear History (never the files).
scenario() {
    site=$OUT/site
    rm -rf "$site"; mkdir -p "$site"
    cat > "$site/serve.py" <<'EOF'
import sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
SIZE = 3_000_000
PAGE = (b'<!doctype html><html><head><title>Downloads Page</title></head><body style="margin:0">'
        b'<a href="/vg-quick.zip" style="display:block;width:600px;height:150px;font-size:50px">quick</a>'
        b'<a href="/vg-slow.bin" style="display:block;width:600px;height:150px;font-size:50px">slow</a>'
        b'</body></html>')
class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def head(self, kind, size, name=None):
        self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(size))
        if name:
            self.send_header('Content-Disposition', 'attachment; filename="%s"' % name)
        self.end_headers()
    def do_GET(self):
        try:
            if self.path.startswith('/vg-quick'):
                self.head('application/zip', 20000, 'vg-quick.zip')
                self.wfile.write(b'q' * 20000)
            elif self.path.startswith('/vg-long'):
                # Long enough to be asked about twice before it ends.
                self.head('application/octet-stream', SIZE, 'vg-long.bin')
                for _ in range(300):
                    self.wfile.write(b'l' * (SIZE // 300))
                    self.wfile.flush()
                    time.sleep(0.1)
            elif self.path.startswith('/vg-twice'):
                # Breaks off halfway the first time; whole the second.
                H.twice = getattr(H, 'twice', 0) + 1
                self.head('application/octet-stream', SIZE, 'vg-twice.bin')
                for i in range(40):
                    if i == 20 and H.twice == 1:
                        self.close_connection = True
                        return
                    self.wfile.write(b't' * (SIZE // 40))
                    self.wfile.flush()
                    time.sleep(0.2)
            elif self.path.startswith('/vg-slow'):
                # About eight seconds, so it is seen coming (and under the
                # ten after which its end is told even with Navigate in front).
                self.head('application/octet-stream', SIZE, 'vg-slow.bin')
                for _ in range(80):
                    self.wfile.write(b's' * (SIZE // 80))
                    self.wfile.flush()
                    time.sleep(0.1)
            else:
                self.head('text/html', len(PAGE))
                self.wfile.write(PAGE)
        except OSError:
            pass
ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
EOF
    port=$(free_port)
    python3 -I "$site/serve.py" "$port" > "$OUT/site.log" 2>&1 &
    site_pid=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid 2>/dev/null; return; }
    state=$HEADLESS_HOME/.local/state/vergence
    dl=$HEADLESS_HOME/Downloads
    # The list in a file of this scenario's own (VERGENCE_WEB_DOWNLOADS): in
    # the home folder the scenarios share, every other Navigate would show
    # these downloads' button while this one runs.
    kept=$OUT/downloads-list
    rm -rf "$state/navigate-tabs" "$state/navigate-tabs.states"
    rm -f "$kept"
    rm -f "$dl"/vg-quick*.zip "$dl"/vg-slow*.bin "$dl"/vg-long*.bin "$dl"/vg-twice*.bin
    nav() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"' | head -1 | cut -d' ' -f1; }
    nav_pid() { vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/'; }
    titled() { vctl windows | grep '"vergence-browser"' | grep -q "\"$1 — Navigate\""; }
    end() {
        pid=$(nav_pid)
        case "$pid" in *[!0-9]* | '') ;; *) kill -9 "$pid" 2>/dev/null ;; esac
        wait_for 10 not win_up vergence-browser
        wait_for 20 not spgrep -x vergence-web
        sleep 0.5
    }
    start() { vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=$kept $TARGET/vergence-browser $1" > /dev/null; wait_for 15 win_up vergence-browser; }
    tree() { vctl tree | sed -n '/vergence-browser/,$p'; }
    has() { tree | grep -q "$1"; }
    node() { tree | grep -E "$1" | grep -oE '#[0-9]+' | head -1 | tr -d '#'; }
    # What the button says of itself (nothing: no button).
    button() { tree | grep -E 'button "Downloads"' | head -1; }
    says() { button | grep -q "$1"; }
    # The links fill the page's top left, each 600 by 150, under the toolbar.
    click() { # click <quick|slow>
        set -- $(app_geo vergence-browser) "$1"
        case "$5" in quick) y=75 ;; *) y=225 ;; esac
        vctl pointer $(($1 + 200)) $(($2 + 48 + y)) > /dev/null; sleep 0.3
        vctl press left > /dev/null; vctl release left > /dev/null
    }
    press() { vctl act "$(nav)" "$(node "$1")" press > /dev/null; }

    start "http://127.0.0.1:$port/"
    wait_for 15 titled "Downloads Page"
    sleep 0.5
    check "$(yes_if "[ -z \"\$(button)\" ]")" "before any download the toolbar has no downloads button"
    shot MEM-1 before > /dev/null

    # A quick one: the button appears, full (finished, not looked at).
    click quick
    wait_for 10 says finished
    check "$(yes_if "says finished")" "a download: the button appears, and says it finished ($(button | sed -E 's/^ *//'))"
    check "$(yes_if "[ \"\$(stat -c %s '$dl/vg-quick.zip' 2>/dev/null)\" = 20000 ]")" "the file is in Downloads, whole"
    check "$(yes_if "not has 'Saving'")" "the tab's note says nothing of it: the button does"
    sleep 0.4
    shot MEM-1 full > /dev/null

    # A slow one: the arrow fills as it comes.
    click slow
    wait_for 10 says 'downloading [1-9]'
    first=$(button | grep -oE 'downloading [0-9]+' | grep -oE '[0-9]+')
    sleep 1.2
    later=$(button | grep -oE 'downloading [0-9]+' | grep -oE '[0-9]+')
    shot MEM-1 filling > /dev/null
    echo "  .. the level: $first% then $later%" >&2
    check "$(yes_if "[ -n '$first' ] && [ -n '$later' ] && [ '$later' -gt '$first' ]")" "a slow one: the button says how far it is, and it rises ($first% then $later%)"

    # The panel: its row says how much has come, and Cancel stops it.
    press 'button "Downloads"'
    wait_for 5 has 'button "Open Downloads Folder"'
    row() { tree | grep -E "button \"$1\"" | head -1; }
    check "$(yes_if "row vg-slow.bin | grep -qE '[KM]B of 3.0 MB'")" "the panel: the row says how much has come of how much ($(row vg-slow.bin | grep -oE '= \"[^\"]*\"'))"
    check "$(yes_if "has 'button \"Cancel: vg-slow.bin\"' && has 'button \"Show in FileView: vg-quick.zip\"' && has 'button \"Open Downloads Folder\"'")" "each row has the one thing to do now: Cancel while it comes, Show in FileView once saved; the folder at the foot"
    shot MEM-1 panel-coming > /dev/null
    press 'button "Cancel: vg-slow.bin"'
    wait_for 8 eval "row vg-slow.bin | grep -q Canceled"
    check "$(yes_if "row vg-slow.bin | grep -q Canceled && has 'button \"Try Again: vg-slow.bin\"'")" "Cancel stops it: the row says Canceled and offers Try Again"
    check "$(yes_if "[ ! -e '$dl/vg-slow.bin' ]")" "and no half of a file is left in Downloads"

    # Try Again, to its end with the panel open: looked at, so nothing new to say.
    press 'button "Try Again: vg-slow.bin"'
    wait_for 5 has 'button "Cancel: vg-slow.bin"'
    wait_for 15 has 'button "Show in FileView: vg-slow.bin"'
    check "$(yes_if "row vg-slow.bin | grep -qE '3.0 MB · Today' && [ \"\$(stat -c %s '$dl/vg-slow.bin' 2>/dev/null)\" = 3000000 ]")" "Try Again fetches it: the row says its size and when ($(row vg-slow.bin | grep -oE '= \"[^\"]*\"')), the file whole"
    check "$(yes_if "[ \"\$(tree | grep -cE 'button \"(Cancel|Show in FileView|Try Again): vg-slow')\" = 1 ]")" "in one row, not two"
    shot MEM-1 panel-done > /dev/null
    vctl key Escape > /dev/null; sleep 0.4
    check "$(yes_if "not has 'Open Downloads Folder' && [ -n \"\$(button)\" ] && not says finished")" "Escape closes the panel; the button stays, with nothing new to say"

    # The tab closed while its download comes, and Navigate not in front
    # when it ends: it comes whole all the same, and a notification says so.
    click slow
    wait_for 10 says 'downloading'
    vctl focus "$(app_index vergence-browser)" > /dev/null; sleep 0.3
    vctl key ctrl+t > /dev/null; sleep 0.6
    vctl key ctrl+shift+Tab > /dev/null; sleep 0.4
    vctl key ctrl+w > /dev/null; sleep 0.6
    tabs=$(vctl bar "$(nav)" | grep -c '^tab ')
    check "$(yes_if "[ '$tabs' = 1 ] && not has 'web view \"Downloads Page'")" "the tab it began in is closed ($tabs left)"
    vctl spawn "$TARGET/vergence-calc" > /dev/null; wait_for 10 win_up vergence-calc
    second=$(ls "$dl" | grep -E '^vg-slow.+\.bin$' | head -1)
    wait_for 15 says finished
    check "$(yes_if "[ -n '$second' ] && [ \"\$(stat -c %s \"$dl/$second\" 2>/dev/null)\" = 3000000 ]")" "its download came whole all the same ($second)"
    sleep 0.6
    vctl notes > "$OUT/notes.txt"
    check "$(yes_if "grep -q 'Download finished' '$OUT/notes.txt'")" "ended with Navigate not in front: a notification says so"
    shot MEM-1 notified > /dev/null
    # Looked at, so there is nothing new to say of it later.
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key ctrl+j > /dev/null
    wait_for 5 has 'button "Open Downloads Folder"'
    vctl key Escape > /dev/null; sleep 0.4

    # One list for every window. A second window begins a download (its
    # address is one): the first window's button says so.
    first=$(nav)
    wins() { vctl windows | grep '"vergence-browser"' | grep -v '"Navigate Settings"'; }
    in_first() { vctl tree "$first" | grep -E 'button "Downloads"' | head -1; }
    vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=$kept $TARGET/vergence-browser --new-window http://127.0.0.1:$port/vg-slow.bin" > /dev/null
    wait_for 15 eval '[ "$(wins | wc -l)" = 2 ]'
    other=$(wins | cut -d' ' -f1 | grep -vx "$first" | head -1)
    other_pid=$(wins | grep "^$other " | sed -E 's/.* pid ([0-9]+).*/\1/')
    wait_for 10 eval 'in_first | grep -q downloading'
    check "$(yes_if "in_first | grep -q downloading")" "a download begun in a second window shows in the first's button ($(in_first | sed -E 's/^ *//'))"
    # The second window ended from outside: its download goes on.
    case "$other_pid" in *[!0-9]* | '') ;; *) kill -9 "$other_pid" 2>/dev/null ;; esac
    wait_for 10 eval '[ "$(wins | wc -l)" = 1 ]'
    sleep 0.8
    one=$(in_first | grep -oE 'downloading [0-9]+' | grep -oE '[0-9]+')
    sleep 1.2
    two=$(in_first | grep -oE 'downloading [0-9]+' | grep -oE '[0-9]+')
    echo "  .. after the second window closed: $one% then $two%" >&2
    check "$(yes_if "[ -n '$one' ] && [ -n '$two' ] && [ '$two' -gt '$one' ]")" "the second window closed: its download goes on, seen from the first ($one% then $two%)"
    # And any window can stop it.
    vctl focus "$first" > /dev/null; sleep 0.3
    press 'button "Downloads"'
    wait_for 5 has 'button "Open Downloads Folder"'
    press 'button "Cancel: vg-slow'
    wait_for 8 has 'button "Try Again: vg-slow'
    check "$(yes_if "has 'button \"Try Again: vg-slow' && not has 'button \"Cancel: '")" "and is canceled from the first: any window can"
    vctl key Escape > /dev/null; sleep 0.4

    # Kept for the next start, the person's alone; the button is not there
    # until asked for (Ctrl+J) or there is something new to say.
    check "$(yes_if "[ \"\$(grep -c '^done ' '$kept')\" = 3 ] && [ \"\$(grep -c '^canceled ' '$kept')\" = 1 ] && [ \"\$(stat -c %a '$kept')\" = 600 ]")" "the list is kept by the web service, the person's alone ($(grep -c . "$kept" 2>/dev/null) lines)"
    end
    start "http://127.0.0.1:$port/"
    wait_for 15 titled "Downloads Page"
    sleep 0.5
    check "$(yes_if "[ -z \"\$(button)\" ]")" "started again: no button until there is something to say"
    vctl focus "$(app_index vergence-browser)" > /dev/null; sleep 0.3
    vctl key ctrl+j > /dev/null
    wait_for 5 has 'button "Open Downloads Folder"'
    check "$(yes_if "has 'button \"Show in FileView: vg-quick.zip\"' && has 'button \"Show in FileView: vg-slow.bin\"'")" "Ctrl+J opens the panel: the last session's downloads are in it"
    shot MEM-1 kept > /dev/null
    vctl key Escape > /dev/null; sleep 0.3

    # The panel leads to the window with the whole session's.
    vctl key ctrl+j > /dev/null
    wait_for 5 has 'button "Show All Transfers"'
    press 'button "Show All Transfers"'
    check "$(yes_if "wait_for 8 win_up vergence-transfers")" "the panel's Show All Transfers opens Transfers"
    lists() { app_tree vergence-transfers | grep -q "$1"; }
    does() { # does <button>: the last of that name in Transfers
        set -- "$1" "$(app_index vergence-transfers)"
        vctl act "$2" "$(vctl tree "$2" | grep -E "button \"$1\"" | tail -1 | grep -oE '#[0-9]+' | head -1 | tr -d '#')" press > /dev/null
    }
    check "$(yes_if "wait_for 5 lists 'vg-slow.bin' && lists 'From 127.0.0.1 to Downloads'")" "what was downloaded is there, and where from"
    shot MEM-1 transfers > /dev/null

    # The last window closed with one coming: it goes on, and nothing is
    # asked. (The download is an address handed to the running Navigate: a tab
    # of its own, closed again, which does not stop it.)
    vctl spawn "$TARGET/vergence-browser http://127.0.0.1:$port/vg-long.bin" > /dev/null
    wait_for 10 says 'downloading'
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key ctrl+w > /dev/null; sleep 0.6
    check "$(yes_if "[ \"\$(vctl bar \"\$(nav)\" | grep -c '^tab ')\" = 1 ] && says downloading")" "its tab closed: the download goes on"
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key ctrl+w > /dev/null
    check "$(yes_if "wait_for 5 not win_up vergence-browser")" "the last window closes with a download coming, and asks nothing"
    far() { app_tree vergence-transfers | grep -oE '[0-9.]+ (KB |MB )?of 3.0 MB' | tail -1; }
    one=$(far); sleep 3; two=$(far)
    check "$(yes_if "[ -n '$two' ] && [ '$one' != '$two' ]")" "it goes on in Transfers ($one, then $two)"
    shot MEM-1 alone > /dev/null
    does Cancel
    wait_for 20 not spgrep -x vergence-web
    check "$(yes_if "head -1 '$kept' | grep -q '^canceled ' && ! ls '$dl'/vg-long* >/dev/null 2>&1")" "canceled there: it is stopped, and nothing of it is left ($(ls "$dl" | tr '\n' ' '))"

    # One left to end by itself, with no Navigate to say so.
    start "http://127.0.0.1:$port/vg-slow.bin"
    wait_for 10 says 'downloading'
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key ctrl+w > /dev/null
    wait_for 5 not win_up vergence-browser
    before=$(vctl notes | grep -c 'Download finished')
    check "$(yes_if "wait_for 20 eval '[ \"\$(vctl notes | grep -c \"Download finished\")\" -gt $before ]'")" "one that ends with Navigate closed is told by a notification"
    wait_for 20 not spgrep -x vergence-web
    check "$(yes_if "head -1 '$kept' | grep -q '^done ' && lists 'button \"Show in FileView\"' && ! lists 'button \"Open\".*vg-slow'")" "its file is found from Transfers, with the web service gone"

    # One the site breaks off, tried again from Transfers.
    start "http://127.0.0.1:$port/vg-twice.bin"
    wait_for 10 says 'downloading'
    vctl focus "$(nav)" > /dev/null; sleep 0.3
    vctl key ctrl+w > /dev/null
    wait_for 5 not win_up vergence-browser
    check "$(yes_if "wait_for 15 lists 'button \"Try Again\"' && vctl notes | grep -q 'vg-twice.bin” was not downloaded'")" "one the site broke off can be tried again, and is told by a notification"
    vctl focus "$(app_index vergence-transfers)" > /dev/null; sleep 0.4
    shot MEM-1 broken > /dev/null
    does "Try Again"
    check "$(yes_if "wait_for 8 lists 'button \"Cancel\"' && not lists 'button \"Try Again\"'")" "it comes again, with Navigate closed"
    wait_for 20 not spgrep -x vergence-web
    check "$(yes_if "[ \"\$(stat -c %s '$dl/vg-twice.bin')\" = 3000000 ] && [ \"\$(grep -c 'vg-twice.bin' '$kept')\" = 1 ] && head -1 '$kept' | grep -q '^done '")" "this time whole, in one row of Navigate's list too"

    # The service ended in the middle of one: the list says so.
    start "http://127.0.0.1:$port/vg-long.bin"
    wait_for 10 says 'downloading'
    for p in $(spgrep -x vergence-web); do kill -9 "$p"; done
    end
    check "$(yes_if "head -1 '$kept' | grep -q '^failed .*It was cut off before it finished'")" "the web service ended in the middle of one: the list says it was cut off"
    check "$(yes_if "wait_for 5 lists 'Navigate ended before it was done'")" "and so does Transfers"
    vctl close "$(app_index vergence-transfers)" > /dev/null 2>&1
    start "http://127.0.0.1:$port/"
    wait_for 15 titled "Downloads Page"
    vctl focus "$(app_index vergence-browser)" > /dev/null; sleep 0.3
    wait_for 5 says failed
    check "$(yes_if "says failed")" "at the next start the button says one failed ($(button | sed -E 's/^ *//'))"

    # Clear History, everything: the list goes with it, the files stay.
    vctl key ctrl+, > /dev/null
    wait_for 8 win_up "Navigate Settings"
    sw=$(vctl windows | grep '"Navigate Settings"' | head -1 | cut -d' ' -f1)
    vctl act "$sw" "$(node 'button "page: Bookmarks & History"')" press > /dev/null; sleep 0.6
    vctl act "$sw" "$(node 'button "Clear History"')" reveal > /dev/null; sleep 0.3
    vctl act "$sw" "$(node 'button "Clear History"')" press > /dev/null; sleep 0.5
    vctl act "$sw" "$(node 'choice "Clear how far back"')" choose Everything > /dev/null; sleep 0.5
    wait_for 5 has 'the list of downloads'
    check "$(yes_if "has 'the list of downloads'")" "the Clear dialog says the list of downloads goes too, and not the files"
    vctl act "$sw" "$(node 'button "Clear History now"')" press > /dev/null
    wait_for 10 eval "[ ! -s '$kept' ]"
    check "$(yes_if "[ ! -s '$kept' ]")" "Clear History: the kept list is empty"
    vctl focus "$(nav)" > /dev/null 2>&1; sleep 0.3
    check "$(yes_if "[ -e '$dl/vg-quick.zip' ] && [ -e '$dl/vg-slow.bin' ]")" "and the files are where they were"
    end
    rm -f "$dl"/vg-quick*.zip "$dl"/vg-slow*.bin "$dl"/vg-long*.bin
    kill $site_pid 2>/dev/null
}
