# The clipboard shared with a far computer (remote clipboard milestone 1):
# text and pictures copied on one and pasted on the other, byte for byte, both
# ways, by the toolkit's programs and Wayland's; nothing taken while the
# person is in another window, nothing too large, nothing with sharing off or
# with an older host, and nothing left behind. The far session as 335's.
scenario() {
    base=$HEADLESS/clip-test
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
# ("again": the session the viewer is in, by another name.)
if [ "\$2" = again ]; then shift 3; exec "$TARGET/vergence-remote" "\$@"; fi
shift 3
exec env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET XDG_RUNTIME_DIR="$base/sshrun" HOME="$mhome" \\
    VERGENCE_MONITORLESS_DIR="$mrun" VERGENCE_REMOTE_LOCAL=allow \\
    VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$TARGET/vergence-server" \\
    VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 PATH="$TARGET:$PATH" "$TARGET/vergence-remote" "\$@"
EOF
    chmod 755 "$base/session.sh" "$base/bin/ssh"
    far() { VCTL_SOCKET=$mrun/vergence-control vctl "$@"; }
    WAYLAND=on
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return; }
    command -v python3 >/dev/null || { echo "  .. skipped: python3 is not installed"; return; }
    a=$base/here b=$base/there w=$base/wayland
    mkdir -p "$a" "$b" "$w"
    # Pictures as large as a screen's, and not to be made smaller; text with
    # more than ASCII in it.
    python3 - "$a" "$b" "$w" <<'E'
import os, sys
for d in sys.argv[1:]:
    open(d + '/copy.png', 'wb').write(b'\x89PNG\r\n\x1a\n' + os.urandom(9000000))
    open(d + '/copy.txt', 'w', encoding='utf-8').write(''.join(f'{d} line {i}: café 日本\n' for i in range(4000)))
E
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
    wayland() { "$1" spawn "$base/as.sh $base/wayland.pid python3 $ROOT/tools/display-suite/wayland-clip.py $w" >/dev/null; there "$1" wayland-clip; }
    # To a window here (through the viewer, to the one there).
    go() { near focus "$(index near "$1")" >/dev/null; sleep 0.5; }
    # until SECONDS COMMAND: whether it came true in time.
    until_() { n=$(($1 * 10)); shift; while [ $n -gt 0 ]; do eval "$*" >/dev/null 2>&1 && return 0; sleep 0.1; n=$((n - 1)); done; return 1; }
    has() { grep -q "$2" "$1/kinds"; }
    # paste KEY FILE FROM-FOLDER INTO-FOLDER: pasted there now, and the same.
    paste() {
        rm -f "$4/pasted.$2"
        near key "$1" >/dev/null
        until_ 10 "[ -f '$4/pasted.$2' ]" && cmp -s "$3/copy.$2" "$4/pasted.$2" && echo 1 || echo 0
    }
    empty() { rm -f "$2/pasted.txt"; "$1" key v >/dev/null; until_ 8 "[ -f '$2/pasted.txt' ]" && ! [ -s "$2/pasted.txt" ] && echo 1 || echo 0; }
    vctl spawn "$TARGET/examples/clip $a" >/dev/null
    there near clip
    go clip; near key t >/dev/null; sleep 0.5
    viewer
    i=0; while ! far windows >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    far spawn "$TARGET/examples/clip $b" >/dev/null
    # Nobody there asked for it, so the desktop keeps the keyboard.
    there far clip; far focus "$(index far clip)" >/dev/null
    go vergence-remote-viewer
    check "$(yes_if "until_ 5 has '$b' text/plain")" "text copied here before connecting is on the clipboard there"
    check "$(paste v txt "$a" "$b")" "and is pasted there, byte for byte"
    near key i >/dev/null
    check "$(yes_if "until_ 5 has '$a' image/png")" "a picture copied there is on the clipboard here"
    check "$(yes_if "far clipboard | grep -q 'native client'")" "and is not said back"
    go clip
    check "$(paste p png "$b" "$a")" "and is pasted here (9 MB), byte for byte"
    near key i >/dev/null; sleep 0.3
    go vergence-remote-viewer; until_ 5 "far clipboard | grep -q remote"
    check "$(paste p png "$a" "$b")" "a picture from here there"
    near key t >/dev/null; until_ 5 "! has '$a' image/png"; sleep 0.5
    go clip
    check "$(paste v txt "$b" "$a")" "text from there here"

    # The person is here: what a program there copies is not taken, and it
    # cannot have what is here.
    near key t >/dev/null; sleep 0.5
    far key i >/dev/null; sleep 1
    check "$(yes_if "has '$a' text/plain && ! has '$a' image/png")" "a copy made there while the person is in a window here is not taken"
    near key t >/dev/null; sleep 0.5
    go vergence-remote-viewer; until_ 5 "far clipboard | grep -q remote"
    go clip
    check "$(empty far "$b")" "nor is what was copied here given to it then"

    # Wayland's programs, at either end.
    wayland far
    go vergence-remote-viewer; far focus "$(index far wayland-clip)" >/dev/null; sleep 0.7
    check "$(paste v txt "$a" "$w")" "a Wayland program there pastes what was copied here"
    near key i >/dev/null; until_ 5 has "$a" image/png
    go clip
    check "$(paste p png "$w" "$a")" "and what it copies is pasted here"
    end wayland
    wayland near
    go wayland-clip; near key t >/dev/null; sleep 0.5
    go vergence-remote-viewer; far focus "$(index far clip)" >/dev/null; sleep 0.7
    check "$(paste v txt "$w" "$b")" "a Wayland program here copies for there"
    near key i >/dev/null; until_ 5 has "$a" image/png
    go wayland-clip
    check "$(paste p png "$b" "$w")" "and pastes what was copied there"
    end wayland

    # Too large: nothing is pasted, and the person is told.
    mv "$a/copy.txt" "$a/keep.txt"
    head -c 17000000 /dev/zero | tr '\0' x >"$a/copy.txt"
    go clip; near key t >/dev/null; sleep 0.5
    go vergence-remote-viewer; until_ 5 has "$b" text/plain
    check "$(empty near "$b")" "17 MB of text is not pasted at all"
    shot MEM-1 too-large >/dev/null
    mv "$a/keep.txt" "$a/copy.txt"

    # The bar's switch, kept for this computer.
    press_share() {
        set -- $(vctl bar "$(index near vergence-remote-viewer)" | awk '$1 == "tool" && $2 == 1 { printf "%d %d\n", $3 + $5 / 2, $4 + $6 / 2 }') 0 0
        vctl pointer "$1" "$2" >/dev/null; sleep 0.2
        vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.8
    }
    press_share
    shot MEM-1 unshared >/dev/null
    check "$(yes_if "grep -qx 'far off' '$kept/remote-clipboard' && ! has '$b' text/plain")" "Unshare Clipboard: what was copied here is gone from there, and that is kept"
    go vergence-remote-viewer; near key i >/dev/null; sleep 0.8
    check "$(yes_if "has '$b' image/png && ! has '$a' image/png")" "a copy there stays there"
    press_share
    check "$(yes_if "grep -qx 'far on' '$kept/remote-clipboard' && until_ 5 has '$b' text/plain")" "Share Clipboard: shared again"

    # A secret stays on its own computer, and what was there before goes.
    go clip; near key t >/dev/null; sleep 0.3
    go vergence-remote-viewer; until_ 5 has "$b" text/plain; was=$?
    go clip; near key s >/dev/null; until_ 5 has "$a" passwordManagerHint; both=$?
    go vergence-remote-viewer; sleep 1
    check "$(yes_if "[ $was$both = 00 ] && ! has '$b' text/plain && ! has '$b' passwordManagerHint")" "a secret copied here is not named there"
    check "$(empty near "$b")" "nor pasted there"
    near key t >/dev/null; until_ 5 has "$a" x-vergence-copy; until_ 5 "! has '$a' passwordManagerHint"; was=$?
    near key s >/dev/null; until_ 5 has "$b" passwordManagerHint; both=$?; sleep 1
    check "$(yes_if "[ $was$both = 00 ] && ! has '$a' text/plain && ! has '$a' passwordManagerHint")" "and one copied there is not named here"

    # The connection over: neither keeps what was the other's.
    go vergence-remote-viewer; near key i >/dev/null; until_ 5 has "$a" image/png
    end viewer
    check "$(yes_if "until_ 6 '! has \"$a\" image/png'")" "the connection over, what was copied there is gone from here"
    go clip; near key t >/dev/null; sleep 0.3
    viewer; go vergence-remote-viewer; until_ 8 has "$b" text/plain; was=$?
    end viewer
    check "$(yes_if "[ $was = 0 ] && until_ 6 '! has \"$b\" text/plain'")" "and what was copied here is gone from there"

    # This very session under another name is not opened in itself, and its one
    # clipboard stays as it is.
    echo again >"$kept/remote-machines"
    go clip; near key t >/dev/null; sleep 0.3
    viewer again; sleep 3; go vergence-remote-viewer; sleep 1
    cp "$a/kinds" "$OUT/kinds-1"; sleep 1; cp "$a/kinds" "$OUT/kinds-2"; shot MEM-1 itself >/dev/null
    check "$(yes_if "! near remote list | grep -q MEM-1 && grep -q '^x-vergence-copy/' '$OUT/kinds-1' && cmp -s '$OUT/kinds-1' '$OUT/kinds-2' && near clipboard | grep -q 'native client'")" "this same session is not opened in itself, and its clipboard is left alone"
    go clip
    check "$(paste v txt "$a" "$a")" "and it is pasted as ever"
    end viewer

    # A computer that is not on the list: not shared until asked.
    : >"$kept/remote-machines"; rm -f "$kept/remote-clipboard"
    viewer; sleep 3; go vergence-remote-viewer; sleep 1
    check "$(yes_if "far remote list | grep -q . && ! has '$b' text/plain")" "with a computer that is not on the list nothing is shared"
    end viewer
    # A host from before knows no such option.
    echo far >"$kept/remote-machines"
    sed -i 's/^shift 3$/shift 3; [ "$1" != --clipboard ] || shift/' "$base/bin/ssh"
    viewer; sleep 3; go vergence-remote-viewer; sleep 1
    check "$(yes_if "far remote list | grep -q . && ! has '$b' text/plain")" "an older host: connected, and nothing shared"
    press_share
    shot MEM-1 older >/dev/null
    check "$(yes_if "[ ! -s '$kept/remote-clipboard' ]")" "Share Clipboard there says why it cannot be, and keeps nothing (older.png)"
    end viewer
    rm -f "$kept/remote-machines" "$kept/remote-clipboard"
    stop_it
}
