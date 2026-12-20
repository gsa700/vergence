# A link to a file is a download. WebKit makes a download by itself only of
# what a site marks as an attachment; a plain link to an archive or a disk
# image (most of the web's downloads) is a response it cannot show, and was
# left at that: nothing happened. Each kind opened as an address: the file
# lands in Downloads whole, under the name in its address, and is in the
# list; a page it can show (text) is still shown, not saved.
scenario() {
    site=$OUT/site; rm -rf "$site"; mkdir -p "$site"
    cat > "$site/serve.py" <<'EOF'
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
KINDS = {
    '/vp-marked.zip': ('application/zip', 'vp-marked.zip'),
    '/vp-plain.zip': ('application/zip', None),
    '/vp-octet.bin': ('application/octet-stream', None),
    '/vp-image.iso': ('application/x-iso9660-image', None),
    '/vp-archive.tar.gz': ('application/gzip', None),
    '/vp-words.txt': ('text/plain', None),
}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass
    def do_GET(self):
        if self.path in KINDS:
            kind, name = KINDS[self.path]
            body = b'z' * 50000
        else:
            kind, name, body = 'text/html', None, b'<!doctype html><title>Files</title>files'
        self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        if name:
            self.send_header('Content-Disposition', 'attachment; filename="%s"' % name)
        self.end_headers()
        self.wfile.write(body)
ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), H).serve_forever()
EOF
    port=$(free_port)
    python3 -I "$site/serve.py" "$port" > "$OUT/site.log" 2>&1 &
    site_pid=$!
    headless "1920x1080 531x299@60" || { check 0 "headless session"; kill $site_pid 2>/dev/null; return; }
    dl=$HEADLESS_HOME/Downloads
    list=$OUT/downloads-list
    rm -f "$dl"/vp-*
    vctl spawn "env VERGENCE_WEB_LINGER=1 VERGENCE_WEB_DOWNLOADS=$list $TARGET/vergence-browser http://127.0.0.1:$port/" > /dev/null
    wait_for 15 win_up vergence-browser || { check 0 "Navigate"; kill $site_pid 2>/dev/null; return; }
    sleep 1.5
    whole() { [ "$(stat -c %s "$dl/$1" 2>/dev/null)" = 50000 ]; }
    for f in vp-marked.zip vp-plain.zip vp-octet.bin vp-image.iso vp-archive.tar.gz; do
        # Handed to the running Navigate: a tab of its own, as a link opened in one.
        vctl spawn "$TARGET/vergence-browser http://127.0.0.1:$port/$f" > /dev/null
        wait_for 8 whole "$f"
        wait_for 3 grep -q "^done .*/$f" "$list"
        check "$(yes_if "whole '$f' && grep -q \"^done .*/$f\" '$list'")" "$f: saved to Downloads whole, and in the list"
    done
    # What can be shown is shown.
    vctl spawn "$TARGET/vergence-browser http://127.0.0.1:$port/vp-words.txt" > /dev/null
    sleep 2.5
    check "$(yes_if "[ ! -e '$dl/vp-words.txt' ]")" "a page WebKit can show (plain text) is shown, not saved"
    pid=$(vctl windows | grep '"vergence-browser"' | head -1 | sed -E 's/.* pid ([0-9]+).*/\1/')
    case "$pid" in *[!0-9]* | '') ;; *) kill "$pid" 2>/dev/null ;; esac
    rm -f "$dl"/vp-*
    kill $site_pid 2>/dev/null
}
