# Files copied on one computer and pasted on the other (remote files
# milestone 1, steps 1 and 3): the file there crosses itself. A path there is
# not the file of the same path here, which was once copied in its place, or
# moved after a cut here, without a word. The two sessions here see the same
# folder, as two computers with the same names in their home folders seem to.
# The far session as 338's.
scenario() {
    base=$HEADLESS/files-test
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
    src=$base/src dst=$base/dst desk=$HEADLESS_HOME/Desktop
    mkdir -p "$src" "$dst" "$desk"; rm -f "$desk/note.txt"; echo words >"$src/note.txt"
    # How many connections for files there were.
    sed -i 's|^exec env|echo "$*" >>"'"$base/ssh.log"'"\n&|' "$base/bin/ssh"
    fetched() { grep -c -- --files "$base/ssh.log"; }
    key() { near key "$1" >/dev/null; sleep "${2:-0.8}"; }

    vctl spawn "$TARGET/vergence-files --desktop" >/dev/null; there near vergence-desktop
    vctl spawn "$TARGET/vergence-files $src" >/dev/null; there near vergence-files; sleep 1
    viewer
    i=0; while ! far windows >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    far spawn "$TARGET/vergence-files $src" >/dev/null; there far vergence-files; sleep 1

    # Cut here; the file of the same path copied there; pasted here.
    go vergence-files; key ctrl+a 0.4; key ctrl+x
    go vergence-remote-viewer; far focus "$(index far vergence-files)" >/dev/null; sleep 0.5
    key ctrl+a 0.6; key ctrl+c 1
    check "$(yes_if "near clipboard | grep -q 'native client'")" "a file copied there is on the clipboard here"
    vctl spawn "$TARGET/vergence-files $dst" >/dev/null; sleep 1.5
    go vergence-files; key ctrl+v 1.5
    shot MEM-1 window >/dev/null
    check "$(yes_if "[ -e '$src/note.txt' ]")" "pasted in FileView here: the file of that name here stays where it is"
    check "$(yes_if "until_ 10 \"[ -e '$dst/note.txt' ]\" && [ \"\$(fetched)\" = 1 ]")" "and the one there is fetched"

    # And on the desktop.
    set -- $(vctl windows | grep '"vergence-desktop"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width.*/\1 \2/')
    vctl pointer $(($1 + 60)) $(($2 + 42)) >/dev/null; sleep 0.2
    vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.6
    key ctrl+v 1.5
    shot MEM-1 desktop >/dev/null
    check "$(yes_if "until_ 10 \"[ -e '$desk/note.txt' ]\" && [ \"\$(fetched)\" = 2 ]")" "pasted on the desktop here: the one there is fetched too"
    rm -f "$dst/note.txt"

    # Copied here again, it is this computer's.
    go vergence-files; key ctrl+w 0.8; key ctrl+a 0.4; key ctrl+c
    vctl spawn "$TARGET/vergence-files $dst" >/dev/null; sleep 1.5
    go vergence-files; key ctrl+v 1.5
    check "$(yes_if "[ -e '$dst/note.txt' ] && [ -e '$src/note.txt' ]")" "copied here, it is pasted as ever"
    end viewer; rm -f "$kept/remote-machines" "$desk/note.txt"
    stop_it
}
