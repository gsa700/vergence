# From a computer that is being viewed, Remote does not open the one it is viewed
# from: each screen would be in the other without end. It says so, and opens it
# once that one no longer looks. The two sessions are remote-pair.sh's; the way
# back is a second ssh, which reaches the session here.
. "$ROOT/tools/display-suite/remote-pair.sh"
scenario() {
    FAR_DESK=1
    pair loop-test || return
    mkdir -p "$base/back"
    echo me@near.example >"$base/desk/home/.config/vergence/remote-machines"
    cat >"$base/back/ssh" <<EOF
#!/bin/sh
while [ "\$1" != -- ]; do shift; done
shift 3
echo "\$*" >>"$base/back.log"
exec env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET XDG_RUNTIME_DIR="$(dirname "$VCTL_SOCKET")" \\
    HOME="$HEADLESS_HOME" "$TARGET/vergence-remote" "\$@"
EOF
    chmod 755 "$base/back/ssh"
    back() { # a Remote window there, for the computer here
        far spawn "'env PATH=$base/back:$PATH $base/as.sh $base/back.pid $bin/vergence-remote-viewer me@near.example'" >/dev/null
        there far vergence-remote-viewer; sleep 3
    }
    views() { "$1" remote list | grep -c MEM-1; }

    viewer
    check "$(yes_if "[ $(views far) = 1 ]")" "the far computer, viewed from here"
    back
    shot MEM-1 refused >/dev/null
    check "$(yes_if "grep -qE -- '--from=[0-9a-f]{16},[0-9a-f]{16}$' '$base/back.log'")" "a window there says where it is seen from"
    check "$(yes_if "[ $(views near) = 0 ]")" "this computer is not shown in it"
    check "$(yes_if "far windows | grep -q '\"near — Vergence Remote\"'")" "called by its short name, not having said its own"
    check "$(yes_if "grep -q 'where this session is shown: refused' '$HEADLESS/server.log'")" "refused for that"
    end back; end viewer; sleep 1
    check "$(yes_if "[ $(views far) = 0 ]")" "no longer viewed from here"
    back
    check "$(yes_if "[ $(views near) = 1 ]")" "now it opens this computer"
    viewer
    shot MEM-1 other-way >/dev/null
    check "$(yes_if "[ $(views near) = 1 ] && [ $(views far) = 0 ]")" "and then this one does not open that"
    end back
    pair_ends
}
