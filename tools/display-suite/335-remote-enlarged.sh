# Remote Viewer enlarging the picture (a desktop of a size chosen, in a larger
# window): no lines where the picture's tiles meet. The viewer here reaches a
# session with no monitors through a stand-in for ssh, and one flat color
# fills the middle of its window: every pixel there must be that color. The
# session as 333's: a throwaway HOME, stopped by its process group.
scenario() {
    base=$HEADLESS/enlarged-test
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
    sizes=$HEADLESS_HOME/.config/vergence/remote-desktops
    # A size that puts the tiles' edges between the window's pixels.
    echo "far 900x520" > "$sizes"
    # Light: enlarged here.
    light=$HEADLESS_HOME/.config/vergence/remote-light
    echo "far on" > "$light"
    vctl spawn "env PATH=$base/bin:$PATH $TARGET/vergence-remote-viewer far" >/dev/null
    i=0; while ! far screen 2>/dev/null | grep -q '^MEM-1' && [ $i -lt 80 ]; do sleep 0.25; i=$((i + 1)); done
    check "$(yes_if "far screen | grep -q '^MEM-1 .* 900x520 pt'")" "the far desktop at the size chosen"
    far spawn "$PATTERN --title Flat --size 860 440" >/dev/null
    i=0; while ! far windows | grep -q '"Flat"' && [ $i -lt 40 ]; do sleep 0.25; i=$((i + 1)); done
    sleep 2
    set -- $(vctl windows | grep '"vergence-remote-viewer"' | head -1 | sed -E 's/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/') 0 0 0 0
    echo "  .. the viewer's window: $1,$2 $3x$4"
    check "$(yes_if "[ $3 -gt 1000 ]")" "a window larger than the desktop"
    pic=$(shot MEM-1 enlarged)
    # The middle of the picture, across the tiles' edges both ways.
    r=$(python3 -c "
import sys; sys.path.insert(0, '$ROOT/tools/display-suite'); import region
px = region.region(region.read('$pic'), $1 + $3 * 3 // 20, $2 + $4 * 7 // 20, $3 * 14 // 20, $4 * 8 // 20)
print(len(px), max(max(p[i] for p in px) - min(p[i] for p in px) for i in range(3)), *px[0][:3])")
    echo "  .. pixels, the most any differ, the color: $r"
    set -- $r 0 999 0 0 0
    check "$(yes_if "[ $1 -gt 100000 ] && [ $3 -gt $(($4 + 60)) ]")" "the far window's flat color in the middle of it"
    check "$(yes_if "[ $2 -le 2 ]")" "no lines in it where tiles meet"
    rm -f "$sizes" "$light"
    stop_it
}
