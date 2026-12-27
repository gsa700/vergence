# Two sessions for the scenarios of copied files (342 and on): one here with
# Vergence Remote's window in it, and the one with no monitors that the window
# shows. A scenario reads this file, then calls `pair`.
#
#   FAR_HOST=box   the far session on another computer, over a real SSH: its
#                  programs in the same folder there ($TARGET), what the test
#                  makes there in the same $base. Empty: on this one.
#   FAR_LINK=...   it is on this one, but reached by ssh with these options and
#                  host (shared-link.sh sets it).
#   PICTURE_TAP=1  the picture's times there in $base/tap.log (picture-tap.py).
#   FAR_BIN=dir    its programs from there: an older version.
#   VIEWER_BIN=dir the Remote window's program from there: likewise.
#   FAR_DESK=1     it is one with a desk, which can be locked (here in memory).
#   FILES_LINK="MBIT MS"   the files' connections as over such a link.
#   FAR_ICONS=1    its desktop has icons (a window of FileView's more there).

# What arrives is never writable by others: nor is what a test compares it with.
umask 022
# A command where the far session is (a line for sh).
on_far() {
    set -- "umask 022; $1"
    if [ -n "${FAR_HOST:-}" ]; then printf '%s\n' "$1" | /usr/bin/ssh -o BatchMode=yes "$FAR_HOST" sh -s; else sh -c "$1"; fi
}
far() { on_far "VCTL_SOCKET='$mrun/vergence-control' '$ROOT/tools/vctl' $*"; }
near() { vctl "$@"; }
stop_far() { on_far "[ ! -e '$base/stop.sh' ] || sh '$base/stop.sh'"; }

pair() { # pair <folder's name>
    base=$HEADLESS/$1
    mrun=$base/${FAR_DESK:+desk/}run
    stop_far
    rm -rf "$base"
    [ -z "${FAR_HOST:-}" ] || on_far "rm -rf '$base'; mkdir -p '$base'"
    mkdir -p "$base/home/.config/vergence" "$base/sshrun" "$base/bin"
    cat >"$base/session.sh" <<EOF
#!/bin/sh
# hands --monitorless) to vergence-session
echo \$\$ >"$base/session.pid"
exec "$ROOT/tools/vergence-session" "\$@"
EOF
    cat >"$base/stop.sh" <<EOF
[ ! -d "$base/desk" ] || VERGENCE_HEADLESS_DIR="$base/desk" "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
g=\$(cat "$base/session.pid" 2>/dev/null) || exit 0
[ -n "\$g" ] || exit 0
ours() { pgrep -g "\$g" >/dev/null 2>&1; }
ours && kill -- "-\$g" 2>/dev/null
i=0; while ours && [ \$i -lt 30 ]; do sleep 0.2; i=\$((i + 1)); done
ours && kill -9 -- "-\$g" 2>/dev/null
rm -f "$base/session.pid"
EOF
    printf '[remote]\nenabled = true\n\n[x11]\nenabled = false\n' >"$base/home/.config/vergence/desktop.toml"
    [ -n "${FAR_ICONS:-}" ] || printf '\n[desktop]\nicons = false\n' >>"$base/home/.config/vergence/desktop.toml"
    bin=${FAR_BIN:-$TARGET} login=$base/sshrun
    if [ -n "${FAR_DESK:-}" ]; then
        login=$mrun
        mkdir -p "$base/desk/home/.config/vergence"
        cp "$base/home/.config/vergence/desktop.toml" "$base/desk/home/.config/vergence/"
    fi
    # vergence-remote there, in an environment as a login's own.
    cat >"$base/far.sh" <<EOF
#!/bin/sh
tap=
case "${PICTURE_TAP:-} \$*" in
1*--clipboard*) tap="python3 $ROOT/tools/display-suite/picture-tap.py $base/tap.log" ;;
esac
exec env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET XDG_RUNTIME_DIR="$login" HOME="$base/home" \\
    VERGENCE_MONITORLESS_DIR="$mrun" VERGENCE_REMOTE_LOCAL=allow \\
    VERGENCE_SESSION="$base/session.sh" VERGENCE_SERVER="$bin/vergence-server" \\
    VERGENCE_DEFAULTS=none VERGENCE_CONTROL=1 VERGENCE_SOUND_OFF=pace PATH="$bin:/usr/local/bin:/usr/bin:/bin" \\
    \$tap "$bin/vergence-remote" "\$@"
EOF
    log=$base/ssh.log
    : >"$log"
    # ssh [option...] -- HOST vergence-remote [option...], each noted with its
    # process; to another computer with the options it was given.
    cat >"$base/bin/ssh" <<EOF
#!/bin/sh
options=
while [ "\$1" != -- ]; do options="\$options \$1"; shift; done
shift 3
echo "\$\$ \$*" >>"$log"
set -- "$base/far.sh" "\$@"
[ -z "${FAR_LINK:-${FAR_HOST:-}}" ] || set -- /usr/bin/ssh \$options ${FAR_LINK:-${FAR_HOST:-}} "\$@"
case "\$*" in
*--files*) exec ${FILES_LINK:+python3 "$ROOT/tools/display-suite/slow-link.py" $FILES_LINK} "\$@" ;;
esac
exec "\$@"
EOF
    # A program by its process id, for the test to end just that one.
    printf '#!/bin/sh\necho $$ >"$1"; shift\nexec "$@"\n' >"$base/as.sh"
    chmod 755 "$base/session.sh" "$base/far.sh" "$base/bin/ssh" "$base/as.sh"
    chmod 700 "$base/sshrun"
    [ -z "${FAR_HOST:-}" ] || rsync -a "$base/" "$FAR_HOST:$base/"
    [ -z "${FAR_DESK:-}" ] || on_far "env -u WAYLAND_DISPLAY -u VERGENCE_BUS -u VCTL_SOCKET VERGENCE_HEADLESS_DIR='$base/desk' VERGENCE_SERVER='$bin/vergence-server' '$ROOT/tools/vergence-headless' start --screen '1920x1080 531x299@60' >/dev/null"
    headless "1920x1080 531x299@60" || { check 0 "headless session"; return 1; }
    kept=$HEADLESS_HOME/.config/vergence
    mkdir -p "$kept"
    echo far >"$kept/remote-machines"
    rm -f "$kept/remote-clipboard"
}
pair_ends() {
    end viewer
    rm -f "$kept/remote-machines" "$kept/remote-clipboard"
    stop_far
}

end() { [ -s "$base/$1.pid" ] && kill "$(cat "$base/$1.pid")" 2>/dev/null; rm -f "$base/$1.pid"; sleep 0.5; }
index() { "$1" windows | grep "\"$2\"" | head -1 | cut -d' ' -f1; }
there() { i=0; while ! [ -n "$(index "$1" "$2")" ] && [ $i -lt 80 ]; do sleep 0.25; i=$((i + 1)); done; }
# The Remote window, and the session behind it.
viewer() {
    vctl spawn "env PATH=$base/bin:$PATH $base/as.sh $base/viewer.pid ${VIEWER_BIN:-$TARGET}/vergence-remote-viewer far" >/dev/null
    there near vergence-remote-viewer
    i=0; while ! far windows >/dev/null 2>&1 && [ $i -lt 100 ]; do sleep 0.25; i=$((i + 1)); done
    sleep 1
}
# To a window here (through the viewer, to the one there).
go() { near focus "$(index near "$1")" >/dev/null; sleep 0.5; }
key() { near key "$1" >/dev/null; sleep "${2:-0.8}"; }
# A FileView here or there on a folder, with the keyboard; one at a time.
show_here() {
    [ -z "$(index near vergence-files)" ] || { go vergence-files; key ctrl+w; }
    vctl spawn "${WITH:-} $TARGET/vergence-files $1" >/dev/null; there near vergence-files; sleep 1; go vergence-files
}
show_there() {
    go vergence-remote-viewer
    [ -z "$(index far vergence-files)" ] || { far focus "$(index far vergence-files)" >/dev/null; sleep 0.4; key ctrl+w; }
    far spawn "'${WITH:-} $bin/vergence-files $1'" >/dev/null; there far vergence-files; sleep 1
    far focus "$(index far vergence-files)" >/dev/null; sleep 0.5
}
# until_ SECONDS COMMAND: whether it came true in time.
until_() {
    n=$(($(date +%s) + $1)); shift
    while :; do eval "$*" >/dev/null 2>&1 && return 0; [ "$(date +%s)" -lt $n ] || return 1; sleep 0.1; done
}
# The process of a files' connection that is open now.
carrier() { for p in $(sed -n 's/ .*--files.*//p' "$log"); do kill -0 "$p" 2>/dev/null && echo "$p" && return 0; done; return 1; }
carrying() { carrier >/dev/null; }
# What a folder holds, as one sum: names, kinds, permissions, times, links, contents.
SUMS='find . -mindepth 1 \( -type f -printf "%P %m %Ts\0" -o -type l -printf "%P -> %l\0" -o -printf "%P %y %m\0" \) | LC_ALL=C sort -z | sha256sum; find . -type f -print0 | LC_ALL=C sort -z | xargs -0r sha256sum | sha256sum'
sums() { (cd "$1" && eval "$SUMS"); }
far_sums() { on_far "cd '$1' && { $SUMS; }"; }
# Nothing under a hidden name of FileView's at a folder's top.
clean() { [ -z "$(find "$1" -mindepth 1 -maxdepth 1 -name '.*')" ]; }
far_clean() { [ -z "$(on_far "find '$1' -mindepth 1 -maxdepth 1 -name '.*'")" ]; }
near_says() { near tree | grep -qE "$1"; }
far_says() { far tree | grep -qE "$1"; }
press_button() {
    set -- "$1" $(vctl tree | awk '/^window / { w = $2; sub(":", "", w) } index($0, "button \"'"$1"'\"") { match($0, /#[0-9]+/); print w, substr($0, RSTART + 1, RLENGTH - 1) }' | tail -1)
    vctl act "$2" "$3" press >/dev/null
}
click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.1; vctl press left >/dev/null; vctl release left >/dev/null; sleep 0.4; }
# A part of the Remote window's bar, by its name in `vctl bar`, clicked.
click_bar() {
    # shellcheck disable=SC2046 # its x and y
    click $(vctl bar "$(index near vergence-remote-viewer)" | sed -n "s/^$1 //p" | awk '{ printf "%d %d", $1 + $3 / 2, $2 + $4 / 2 }')
}
