# Files copied on one computer and pasted on the other (remote files milestone
# 1, step 3): both ways through the Remote window, on a connection of their
# own that ends with the copy; a cut leaves the originals. The two sessions here
# see the same folders, each used by one of them only. The far session as 338's.
scenario() {
    base=$HEADLESS/carry-test
    mrun=$base/run
    mhome=$base/home
    pidfile=$base/session.pid
    ours() { [ -s "$pidfile" ] && pgrep -g "$(cat "$pidfile")" >/dev/null 2>&1; }
    stop_it() {
        if ours; then
            kill -- "-$(cat "$pidfile")" 2>/dev/null
            i=0; while ours && [ $i -lt 30 ]; do sleep 0.2; i=$((i + 1)); done
            ours && kill -9 -- "-$(cat "$pidfile")" 2>/dev/null
        fi
        rm -f "$pidfile"
    }
    stop_it
    rm -rf "$base"
    mkdir -p "$mhome/.config/vergence" "$base/sshrun" "$base/bin"
    printf '#!/bin/sh\n# hands --monitorless) to vergence-session\necho $$ > "%s"\nexec "%s" "$@"\n' \
        "$pidfile" "$ROOT/tools/vergence-session" > "$base/session.sh"
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' > "$mhome/.config/vergence/desktop.toml"
    # ssh ... -- HOST vergence-remote [--desktop=WxH]: that command, here, in
    # an environment as a login's own.
    cat > "$base/bin/ssh" <<EOF
#!/bin/sh
while [ "\$1" != -- ]; do shift; done
shift 3
exec env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \\
    VERGENCE_MONITORLESS_DIR="$mrun" VERGENCE_REMOTE_LOCAL=allow \\
    VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \\
    VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" "$TARGET/vergence-remote" "\$@"
EOF
    chmod 755 "$base/session.sh" "$base/bin/ssh"
    far() { VCTL_SOCKET=$mrun/vergence-control vctl "$@"; }
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    # A program by its process id, for the test to end just that one.
    printf '#!/bin/sh\necho $$ >"$1"; shift\nexec "$@"\n' >"$base/as.sh"
    chmod 755 "$base/as.sh"
    end() { [ -s "$base/$1.pid" ] && kill "$(cat "$base/$1.pid")" 2>/dev/null; rm -f "$base/$1.pid"; sleep 0.5; }
    kept=$HEADLESS_HOME/.config/vergence
    mkdir -p "$kept"
    echo far >"$kept/remote-machines"
    rm -f "$kept/remote-clipboard"
    near() { vctl "$@"; }
    index() { "$1" windows | grep "\"$2\"" | head -1 | cut -d' ' -f1; }
    there() { i=0; while ! [ -n "$(index "$1" "$2")" ] && [ $i -lt 80 ]; do sleep 0.25; i=$((i + 1)); done; }
    viewer() {
        vctl spawn "env PATH=$base/bin:$PATH $base/as.sh $base/viewer.pid $TARGET/vergence-remote-viewer ${1:-far}" >/dev/null
        there near vergence-remote-viewer
    }
    # To a window here (through the viewer, to the one there).
    go() { near focus "$(index near "$1")" >/dev/null; sleep 0.5; }
    # until SECONDS COMMAND: whether it came true in time.
    until_() { n=$(($1 * 10)); shift; while [ $n -gt 0 ]; do eval "$*" >/dev/null 2>&1 && return 0; sleep 0.1; n=$((n - 1)); done; return 1; }
    log=$base/ssh.log
    # Each connection's process, and what it was for.
    sed -i 's|^exec env|echo "$$ $*" >>"'"$log"'"\n&|' "$base/bin/ssh"
    here=$base/here there=$base/there back=$base/back
    mkdir -p "$here/folder/inner" "$there" "$back"
    echo words >"$here/note.txt"
    echo odd >"$here/folder/a name, with é.txt"
    ln -s inner/big "$here/folder/link"
    head -c 30000000 /dev/urandom >"$here/folder/inner/big"
    chmod 750 "$here/folder/inner/big"
    key() { near key "$1" >/dev/null; sleep "${2:-0.8}"; }
    # A FileView here or there on a folder, with the keyboard.
    show_here() { vctl spawn "$TARGET/vergence-files $1" >/dev/null; there near vergence-files; sleep 1; go vergence-files; }
    show_there() {
        far spawn "$TARGET/vergence-files $1" >/dev/null; there far vergence-files; sleep 1
        go vergence-remote-viewer; far focus "$(index far vergence-files)" >/dev/null; sleep 0.5
    }

    viewer
    i=0; while ! far windows >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    sleep 1

    # From here to there.
    carrying() { for p in $(sed -n "s/ .*--files.*//p" "$log"); do kill -0 "$p" 2>/dev/null && return 0; done; return 1; }
    show_here "$here"; key ctrl+a 0.4; key ctrl+c
    show_there "$there"; key ctrl+v
    check "$(yes_if "until_ 20 \"diff -r --no-dereference '$here' '$there'\"")" "files copied here arrive there whole: folders, links and odd names"
    check "$(yes_if "[ \"\$(stat -c %a '$there/folder/inner/big')\" = 750 ] && [ \"\$(stat -c %Y '$there/note.txt')\" = \"\$(stat -c %Y '$here/note.txt')\" ]")" "with their permissions and times"
    check "$(yes_if "grep -q -- --files '$log'")" "on a connection of their own"
    shot MEM-1 there >/dev/null

    # And back, cut there: they are copied, and a word says so.
    go vergence-remote-viewer; key ctrl+a 0.6; key ctrl+x 1
    show_here "$back"; key ctrl+v
    check "$(yes_if "until_ 20 \"diff -r --no-dereference '$here' '$back'\"")" "and arrive here whole"
    check "$(yes_if "until_ 5 \"near tree | grep -q 'copied, not moved'\"")" "a cut leaves the originals, and says so"
    check "$(yes_if "[ -e '$there/note.txt' ]")" "which are still there"
    check "$(yes_if "[ -z \"\$(find '$there' '$back' -name '.*' -mindepth 1)\" ]")" "nothing hidden is left behind"
    shot MEM-1 back >/dev/null

    check "$(yes_if "until_ 5 '! carrying'")" "and each connection ends with its copy"
    end viewer; rm -f "$kept/remote-machines"
    stop_it
}
