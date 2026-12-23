#!/bin/sh
# Runs other desktops' apps on Vergence and says what works: each app of
# tools/compat-apps.txt in a headless session of its own (never the session on
# the monitors), on Wayland, on X11, and with both off, where it must fail
# without taking anything with it.
#
#   sh tools/compat-check.sh install [app...]   # fetch and install the apps
#   sh tools/compat-check.sh [app...]           # check them; none: every app
#
# The apps go into a Void system in a folder (~/.cache/vergence-lab/compat/
# root), run through bubblewrap: no root needed, and nothing is installed on
# this machine. install again brings them up to date. Needs xbps and bwrap,
# so a Void machine. Xwayland comes from the folder too.
#
# A line is PASS, FAIL or NOTE (something for a person to look at). What only
# an eye can tell (one title bar, the corners, sharpness) is in the pictures:
# index.html in ~/.cache/vergence-lab/compat/<time>/ has them all, with the
# table and each app's version. Each run is filmed by Vergence's own recorder,
# with what is being tried and how it went in a strip under the picture, and
# all.mp4 is every film in turn (needs GStreamer's tools; without them, or
# with COMPAT_FILM=no, there are only the pictures). Two runs at once: give
# each a COMPAT_SLOT=name, its session's folder and its report's.
# Exits 1 if anything failed.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
LAB=$HOME/.cache/vergence-lab/compat
SYS=$LAB/root
LIST=$ROOT/tools/compat-apps.txt
MIRROR=${COMPAT_MIRROR:-https://repo-default.voidlinux.org/current}
for need in xbps-install bwrap; do
    command -v $need >/dev/null || { echo "compat-check.sh: needs $need" >&2; exit 2; }
done

# field <app> <n>: a column of its line, trimmed.
field() { awk -F '|' -v a="$1" -v n="$2" '!/^#/ { k = $1; gsub(/^ +| +$/, "", k) } !/^#/ && k == a { v = $n; gsub(/^ +| +$/, "", v); print v; exit }' "$LIST"; }
every() { awk -F '|' '!/^#/ && NF > 1 { gsub(/ /, "", $1); print $1 }' "$LIST"; }

if [ "${1:-}" = install ]; then
    shift
    [ $# -gt 0 ] || set -- $(every)
    mkdir -p "$SYS/var/db/xbps/keys" "$LAB/cache" "$LAB/bin" "$LAB/zips"
    cp /var/db/xbps/keys/* "$SYS/var/db/xbps/keys/"
    pkgs="base-files bash coreutils grep sed procps-ng dejavu-fonts-ttf mesa-dri adwaita-icon-theme hicolor-icon-theme
        shared-mime-info gsettings-desktop-schemas xdg-utils xorg-server-xwayland"
    zips=
    for app in "$@"; do
        p=$(field "$app" 3)
        case "$p" in
        '') echo "compat-check.sh: no app $app in compat-apps.txt" >&2; exit 2 ;;
        zip:*) zips="$zips $app" ;;
        *) pkgs="$pkgs $p" ;;
        esac
    done
    # Ownership and groups cannot be set without root; the packages say so and
    # go on, and nothing here needs them.
    # shellcheck disable=SC2086 # a list
    xbps-install -y -S -u -r "$SYS" -c "$LAB/cache" -i -R "$MIRROR" xbps >/dev/null 2>&1
    # shellcheck disable=SC2086
    xbps-install -y -S -r "$SYS" -c "$LAB/cache" -i -R "$MIRROR" $pkgs >"$LAB/install.log" 2>&1
    got=$?
    # 17: every one is installed already.
    [ $got -eq 0 ] || [ $got -eq 17 ] || { tail -5 "$LAB/install.log" >&2; echo "compat-check.sh: the install failed ($LAB/install.log)" >&2; exit 1; }
    xbps-install -y -u -r "$SYS" -c "$LAB/cache" -i -R "$MIRROR" >>"$LAB/install.log" 2>&1
    for app in $zips; do
        zip=$LAB/zips/$(field "$app" 3 | sed 's/^zip://')
        [ -f "$zip" ] || { echo "compat-check.sh: put $(basename "$zip") in $LAB/zips" >&2; exit 1; }
        rm -rf "$SYS/opt/$app"
        mkdir -p "$SYS/opt/$app"
        python3 -I -c 'import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$zip" "$SYS/opt/$app" || exit 1
        # One folder inside the zip: its contents are what is wanted.
        [ "$(ls "$SYS/opt/$app" | wc -l)" -eq 1 ] && one=$(ls "$SYS/opt/$app") && [ -d "$SYS/opt/$app/$one" ] &&
            mv "$SYS/opt/$app/$one" "$SYS/opt/$app.new" && rmdir "$SYS/opt/$app" && mv "$SYS/opt/$app.new" "$SYS/opt/$app"
        find "$SYS/opt/$app" -maxdepth 1 -type f ! -name '*.*' -exec chmod +x {} +
        # An Avalonia app of ours asks to install itself unless told it is portable.
        : >"$SYS/opt/$app/portable.txt"
    done
    # The caches a package's own scripts could not write from outside.
    bwrap --unshare-user --uid 0 --gid 0 --bind "$SYS" / --dev /dev --proc /proc --tmpfs /tmp sh -c '
        for q in gdk-pixbuf-query-loaders gtk-query-immodules-3.0; do command -v $q && $q --update-cache; done
        glib-compile-schemas /usr/share/glib-2.0/schemas; fc-cache -s' >>"$LAB/install.log" 2>&1
    echo "installed in $SYS ($(du -sh "$SYS" | cut -f1)): $*"
    exit 0
fi

[ -x "$SYS/usr/bin/sh" ] || { echo "compat-check.sh: first: sh tools/compat-check.sh install" >&2; exit 2; }
[ $# -gt 0 ] || set -- $(every)
for app in "$@"; do [ -n "$(field "$app" 1)" ] || { echo "compat-check.sh: no app $app in compat-apps.txt" >&2; exit 2; }; done

# The road into the folder: the session's sockets and the test home are the
# same places inside as outside.
mkdir -p "$LAB/bin"
cat >"$LAB/bin/in-root" <<EOF
#!/bin/sh
exec bwrap --bind "$SYS" / --dev-bind /dev /dev --proc /proc --ro-bind /sys /sys --bind /tmp /tmp \\
    --bind "\$XDG_RUNTIME_DIR" "\$XDG_RUNTIME_DIR" --bind "\${HOME:=\$XDG_RUNTIME_DIR}" "\$HOME" \\
    --ro-bind /etc/passwd /etc/passwd --ro-bind /etc/group /etc/group \\
    --setenv PATH /usr/bin --die-with-parent "\$@"
EOF
# The server finds Xwayland on its PATH, and starts it with no HOME.
printf '#!/bin/sh\nexec "%s/bin/in-root" /usr/bin/Xwayland "$@"\n' "$LAB" >"$LAB/bin/Xwayland"
chmod +x "$LAB/bin/in-root" "$LAB/bin/Xwayland"
command -v Xwayland >/dev/null || export PATH="$LAB/bin:$PATH"

if [ -z "${TARGET:-}" ]; then
    TARGET=$ROOT/target-check/release
    (cd "$ROOT" && CARGO_TARGET_DIR=target-check cargo build -q --release --workspace) || exit 1
fi
export ROOT TARGET
RUN=$LAB/$(date +%Y%m%d-%H%M%S)${COMPAT_SLOT:+-$COMPAT_SLOT}
OUT=$RUN
mkdir -p "$RUN"
: >"$RUN/cells"
export VERGENCE_HEADLESS_DIR="$HOME/.cache/vergence-headless-compat${COMPAT_SLOT:+-$COMPAT_SLOT}"
PATTERN=$TARGET/examples/testpattern
. "$ROOT/tools/display-suite/lib.sh"
trap '"$ROOT/tools/vergence-headless" stop >/dev/null 2>&1' EXIT
trap 'exit 130' INT TERM

said() { # said <PASS|FAIL|NOTE> <what> <words>
    printf '  %-4s %-8s %s\n' "$1" "$2" "$3"
    printf '%s|%s|%s|%s|%s\n' "$app" "$road" "$2" "$1" "$3" >>"$RUN/cells"
    last="$1: $3"
    caption
    [ -z "$filming" ] || sleep 0.7
}

# The film's captions: when each began, in milliseconds, and its two lines.
filming= last= doing=
now_ms() { echo $(($(date +%s%N) / 1000000)); }
caption() { [ -z "$filming" ] || printf '%s|%s|%s\n' "$(($(now_ms) - filming))" "$doing" "$last" >>"$RUN/$app-$road.captions"; }
step() { doing=$1; caption; [ -z "$filming" ] || sleep 0.5; }
film_start() {
    filming= last= doing=
    [ "${COMPAT_FILM:-yes}" = yes ] && command -v gst-launch-1.0 >/dev/null || return
    vctl record start screen MEM-1 >/dev/null
    j=0; while ! vctl record | grep -q ' by ' && vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.1; j=$((j + 1)); done
    vctl record | grep -q ' by ' || { echo "  no film: $(vctl record)"; return; }
    filming=$(now_ms)
    : >"$RUN/$app-$road.captions"
}
film_stop() {
    [ -n "$filming" ] || return
    doing= ; caption; sleep 1.5
    end=$(($(now_ms) - filming))
    filming=
    vctl record stop >/dev/null
    j=0; while vctl record | grep -q '^recording' && [ $j -lt 50 ]; do sleep 0.2; j=$((j + 1)); done
    raw=$(ls "$HEADLESS_HOME/Videos/Screen Recordings"/*/*.mp4 "$HEADLESS_HOME/Videos/Screen Recordings"/*/*.webm 2>/dev/null | head -1)
    [ -n "$raw" ] || { echo "  no film: $(vctl record)"; return; }
    cp "$raw" "$RUN/$app-$road.raw"
    python3 -I - "$RUN/$app-$road" "$end" "$(field "$app" 2)" <<'PY'
import sys
base, end, kind = sys.argv[1], int(sys.argv[2]), sys.argv[3]
name, road = base.rsplit("/", 1)[1].rsplit("-", 1)
rows = [l.rstrip("\n").split("|", 2) for l in open(base + ".captions")]
at = lambda ms: "%02d:%02d:%02d,%03d" % (ms // 3600000, ms // 60000 % 60, ms // 1000 % 60, ms % 1000)
clean = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
with open(base + ".srt", "w") as f:
    for i, (ms, doing, last) in enumerate(rows):
        until = int(rows[i + 1][0]) if i + 1 < len(rows) else end
        if until <= int(ms):
            continue
        head = "%s (%s) on %s" % (name, kind, {"wayland": "Wayland", "x11": "X11"}[road])
        f.write("%d\n%s --> %s\n%s\n%s\n\n" % (i + 1, at(int(ms)), at(until), clean(head + (": " + doing if doing else "")), clean(last) or "..."))
PY
    enc=
    for e in "x264enc bitrate=3000" "openh264enc bitrate=3000000" "vah264enc bitrate=3000"; do
        gst-inspect-1.0 --exists "${e%% *}" && enc=$e && break
    done
    [ -n "$enc" ] || { echo "  no film: no H.264 encoder"; return; }
    # The strip is added under the picture, so a caption covers nothing.
    # shellcheck disable=SC2086 # the encoder and its settings
    gst-launch-1.0 -q filesrc location="$RUN/$app-$road.raw" ! decodebin3 ! videoconvert ! videorate ! video/x-raw,framerate=30/1 ! \
        videobox bottom=-120 ! t.video_sink textoverlay name=t valignment=bottom halignment=left line-alignment=left xpad=24 ypad=16 \
        wait-text=false shaded-background=false font-desc="Sans 9" ! videoconvert ! $enc ! h264parse ! mp4mux ! filesink location="$RUN/$app-$road.mp4" \
        filesrc location="$RUN/$app-$road.srt" ! subparse ! t.text_sink >"$RUN/$app-$road-film.log" 2>&1 &&
        rm -f "$RUN/$app-$road.raw" || { rm -f "$RUN/$app-$road.mp4"; echo "  no film: see $RUN/$app-$road-film.log"; }
}
verdict() { if [ "$1" = 1 ]; then said PASS "$2" "$3"; else said FAIL "$2" "${4:-$3}"; fi; }

# The app's windows: every one that is not ours, the main one the largest.
theirs() { vctl windows | grep -E '^[0-9]+ (wayland|x11) '; }
rect='s/.*\{ x: (-?[0-9]+), y: (-?[0-9]+), width: ([0-9]+), height: ([0-9]+) \}.*/\1 \2 \3 \4/'
main_line() { theirs | while read -r l; do set -- $(echo "$l" | sed -E "$rect"); echo "$(($3 * $4)) $l"; done | sort -rn | head -1 | cut -d' ' -f2-; }
main_index() { main_line | cut -d' ' -f1; }
main_geo() { main_line | sed -E "$rect"; }
count() { theirs | wc -l; }
click() { vctl pointer "$1" "$2" >/dev/null; sleep 0.15; vctl press left >/dev/null; vctl release left >/dev/null; }
pic() { shot MEM-1 "$app-$road-$1" >/dev/null; }

session() { # session <road>
    cfg=$HEADLESS_HOME/.config/vergence/desktop.toml
    "$ROOT/tools/vergence-headless" stop >/dev/null 2>&1
    # A first run every time: what the app kept last time is gone.
    rm -rf "$HEADLESS_HOME"
    mkdir -p "$(dirname "$cfg")"
    printf '[energy]\nscreens-off = 0\nsleep = 0\n\n[lock]\nafter = 0\n\n[x11]\nenabled = %s\n\n[agents]\nenabled = true\n' \
        "$([ "$1" = x11 ] && echo true || echo false)" >"$cfg"
    WAYLAND=on
    [ "$1" = off ] && WAYLAND=off
    headless "1920x1080 531x299@60" || return 1
    if [ "$1" = x11 ]; then
        i=0
        while ! grep -q 'Xwayland ready' "$VERGENCE_HEADLESS_DIR/server.log" && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
        grep -q 'Xwayland ready' "$VERGENCE_HEADLESS_DIR/server.log"
    fi
}

# What Edit holds, for what crossed the clipboard. Edit is ours, so its text
# can be read; the other app's cannot.
edit_index() { vctl windows | grep '"vergence-edit"' | head -1 | cut -d' ' -f1; }
# Any case: a word processor makes the first letter a capital.
edit_has() { vctl tree "$(edit_index)" | grep -qiF "$1"; }

typing() {
    how=$(field "$app" 6)
    case "$how" in
    -) return ;;
    esac
    step "typing"
    case "$how" in
    key:*) vctl key "${how#key:}" >/dev/null; sleep 1.5 ;;
    shell)
        vctl type "echo typed-here - out.txt" >/dev/null
        vctl key Return >/dev/null
        sleep 0.5
        vctl type "mkdir typed-here" >/dev/null
        vctl key Return >/dev/null
        sleep 1
        verdict "$(yes_if "[ -d '$HEADLESS_HOME/typed-here' ]")" type "typed into its shell"
        return
        ;;
    esac
    # No doubled letter: typed this fast, one is taken for a held key.
    vctl type "from the other" >/dev/null; sleep 0.6
    pic typed
    step "copying it into Vergence Edit"
    vctl key ctrl+a >/dev/null; sleep 0.3
    vctl key ctrl+c >/dev/null; sleep 0.6
    vctl spawn "$TARGET/vergence-edit" >/dev/null
    i=0; while [ -z "$(edit_index)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    sleep 1
    vctl focus "$(edit_index)" >/dev/null; sleep 0.4
    vctl key ctrl+v >/dev/null; sleep 1
    verdict "$(yes_if "edit_has 'from the other'")" copy "typed, and copied out to Edit"
    step "and Edit's words back into it"
    # And back: Edit's words over the app's, then out again.
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl type "back from edit" >/dev/null; sleep 0.4
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl key ctrl+c >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl key BackSpace >/dev/null; sleep 0.3
    vctl focus "$(main_index)" >/dev/null; sleep 0.5
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl key ctrl+v >/dev/null; sleep 0.8
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl type "x" >/dev/null; sleep 0.2
    vctl key ctrl+z >/dev/null; sleep 0.4
    vctl key ctrl+a >/dev/null; sleep 0.2
    vctl key ctrl+c >/dev/null; sleep 0.6
    vctl focus "$(edit_index)" >/dev/null; sleep 0.4
    vctl key ctrl+v >/dev/null; sleep 1
    verdict "$(yes_if "edit_has 'back from edit'")" paste "pasted in from Edit"
    p=$(vctl windows | grep '"vergence-edit"' | sed -n -E 's/.* pid ([0-9]+).*/\1/p' | head -1)
    [ -n "$p" ] && kill "$p" 2>/dev/null
    sleep 0.6
    vctl focus "$(main_index)" >/dev/null; sleep 0.4
}

gone() { [ "$(count)" -eq 0 ] && said FAIL gone "its window went away ($(tail -1 "$RUN/$app-$road.log" | cut -c1-120))"; }
# Whatever of the app is still running is stopped, its whole process group:
# one left behind takes the next run's start for its own (LibreOffice).
one() {
    steps "$@"
    film_stop
    p=$(cat "$RUN/$app-$1.pid" 2>/dev/null) && [ -n "$p" ] && kill -- "-$p" 2>/dev/null
    rm -f "$RUN/$app-$1.pid"
}
steps() { # steps <road> <command>
    road=$1
    cmd=$2
    echo "$app, $road"
    session "$road" || { said FAIL session "no session"; return; }
    [ "$road" = off ] || film_start
    step "opening"
    env=
    case $road in wayland) env="env -u DISPLAY" ;; x11) env="env -u WAYLAND_DISPLAY" ;; esac
    rm -f "$RUN/$app-$road.ended"
    vctl spawn "setsid sh -c 'echo \$\$ >$RUN/$app-$road.pid; $env $LAB/bin/in-root $cmd >$RUN/$app-$road.log 2>&1; echo \$? >$RUN/$app-$road.ended'" >/dev/null
    if [ "$road" = off ]; then
        i=0; while [ ! -e "$RUN/$app-off.ended" ] && [ "$(count)" -eq 0 ] && [ $i -lt 200 ]; do sleep 0.1; i=$((i + 1)); done
        if [ "$(count)" -gt 0 ]; then said FAIL off "a window opened with both roads off"
        elif [ -e "$RUN/$app-off.ended" ]; then said PASS off "ended by itself, no window"
        else said NOTE off "no window, but still running after 20 s"
        fi
        verdict "$(yes_if "[ -n \"\$(vctl screen)\" ]")" server "Vergence carries on"
        return
    fi
    i=0; while [ "$(count)" -eq 0 ] && [ ! -e "$RUN/$app-$road.ended" ] && [ $i -lt 900 ]; do sleep 0.1; i=$((i + 1)); done
    if [ "$(count)" -eq 0 ]; then
        said FAIL opens "no window ($(tail -1 "$RUN/$app-$road.log" | cut -c1-120))"
        return
    fi
    sleep 4
    # A welcome over the app, or before it: closed, so the app itself is tried.
    ways=$(field "$app" 9)
    case " $ways " in *" welcome "*)
        step "closing its welcome"
        pic welcome
        w=$(vctl windows | grep -E "^[0-9]+ $road .*(kind=Dialog|[Ww]elcome)" | head -1 | cut -d' ' -f1)
        vctl focus "${w:-$(main_index)}" >/dev/null; sleep 0.4
        vctl key alt+F4 >/dev/null
        sleep 4
        i=0; while [ "$(count)" -eq 0 ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
        gone && return ;;
    esac
    case " $ways " in *" keys:"*)
        keys=${ways##*keys:}
        step "answering its question"
        pic welcome
        vctl focus "$(main_index)" >/dev/null; sleep 0.4
        for k in $(echo "${keys%% *}" | tr , ' '); do vctl key "$k" >/dev/null; sleep 0.4; done
        sleep 12
        gone && return ;;
    esac
    main_line >"$RUN/$app-$road-window.txt"
    verdict "$(yes_if "main_line | grep -qE '^[0-9]+ $road '")" opens "a window on $road after $((i / 10)).$((i % 10)) s" "its window is not on $road"
    pic open
    set -- $(main_geo)
    titled=$(main_line | sed -E 's/.* title-bar=([a-z]+).*/\1/')
    bar=$(main_line | sed -E 's/.* bar-h=([0-9]+).*/\1/')
    said NOTE frame "${3}x$4 at $1,$2; $([ "$titled" = true ] && echo "Vergence draws the title bar" || echo "the app draws its own")"
    top=$(($2 - bar))
    verdict "$(yes_if "[ $1 -ge 0 ] && [ $top -ge 0 ] && [ $(($1 + $3)) -le 1920 ] && [ $(($2 + $4)) -le 1080 ]")" fits "the whole window is on the screen" "part of the window is off the screen"
    # On a screen with room for it, a new window stands clear of the corner.
    [ "$1" -eq 0 ] && [ "$top" -eq 0 ] && said NOTE place "opened in the screen's top left corner"

    opened=
    [ "$3" -ge 1900 ] && opened=max
    # Wider and shorter by the corner, just outside the window.
    step "pulling the corner"
    vctl focus "$(main_index)" >/dev/null; sleep 0.4
    was="$3x$4"
    # An app whose own see-through edge is part of its window is pulled inside it.
    off=2
    case " $ways " in *" edge:"*) off=${ways##*edge:}; off=${off%% *} ;; esac
    cx=$(($1 + $3 + off)) cy=$(($2 + $4 + off))
    if [ $((cx + 60)) -lt 1920 ] && [ $((cy - 40)) -gt 0 ]; then
        vctl pointer $cx $cy >/dev/null; sleep 0.3
        vctl press left >/dev/null
        for d in 15 30 45 60; do vctl pointer $((cx + d)) $((cy - d / 2)) >/dev/null; sleep 0.12; done
        vctl release left >/dev/null
        sleep 1
        set -- $(main_geo)
        verdict "$(yes_if "[ '$was' != '$3x$4' ]")" resize "$was to $3x$4 by the corner" "still $was after pulling the corner"
    else
        said NOTE resize "no room to pull the corner"
    fi

    # Maximized and back by a double click on the title bar.
    step "double click on the title bar"
    set -- $(main_geo)
    was="$1,$2 $3x$4"
    grab=$(field "$app" 7)
    case $grab in mid) grab=$(($3 / 2)) ;; -*) grab=$(($3 + grab)) ;; esac
    if [ "$titled" = true ]; then gy=$(($2 - bar / 2)); else gy=$(($2 + 20)); fi
    click $(($1 + grab)) $gy; sleep 0.08; click $(($1 + grab)) $gy
    sleep 1.5
    set -- $(main_geo)
    big="$1,$2 $3x$4"
    pic max
    if [ "$opened" = max ] && [ "$big" = "$was" ]; then
        said NOTE place "it opened as large as the screen, not maximized: once more"
        step "and again, to put it back"
        click $(($1 + grab)) $gy; sleep 0.08; click $(($1 + grab)) $gy
        sleep 1.5
        set -- $(main_geo)
        big="$1,$2 $3x$4"
        pic max
        [ "$big" != "$was" ] || said FAIL restore "still $big after two double clicks"
    fi
    if [ "$opened" = max ]; then
        # The dock's band is the screen's last 50 points.
        verdict "$(yes_if "[ $(($2 + $4)) -le 1030 ]")" restore "opened maximized, put back to $big" "opened maximized, put back to $big: behind the dock"
        if [ "$titled" = true ]; then gy=$(($2 - bar / 2)); else gy=$(($2 + 20)); fi
        grab=$(field "$app" 7)
        case $grab in mid) grab=$(($3 / 2)) ;; -*) grab=$(($3 + grab)) ;; esac
        step "and again, to maximize it"
        click $(($1 + grab)) $gy; sleep 0.08; click $(($1 + grab)) $gy
        sleep 1.5
        set -- $(main_geo)
        verdict "$(yes_if "[ '$was' = '$1,$2 $3x$4' ]")" maximize "to $was again" "was $was, came back $1,$2 $3x$4"
    elif [ "$3" -ge 1900 ]; then
        said PASS maximize "to $big"
        if [ "$titled" = true ]; then gy=$(($2 - bar / 2)); else gy=$(($2 + 20)); fi
        grab=$(field "$app" 7)
        case $grab in mid) grab=$(($3 / 2)) ;; -*) grab=$(($3 + grab)) ;; esac
        step "and again, to put it back"
        click $(($1 + grab)) $gy; sleep 0.08; click $(($1 + grab)) $gy
        sleep 1.5
        set -- $(main_geo)
        verdict "$(yes_if "[ '$was' = '$1,$2 $3x$4' ]")" restore "back to $was" "was $was, came back $1,$2 $3x$4"
    else
        said FAIL maximize "a double click on the title bar left it $big"
    fi

    typing
    gone && return

    # Its menu, for the eye: against the thing it opened from.
    menu=$(field "$app" 8)
    if [ "$menu" != - ]; then
        step "its menu"
        vctl key "$menu" >/dev/null; sleep 1.2
        pic menu
        said NOTE menu "see the picture"
        vctl key Escape >/dev/null; sleep 0.5
    fi

    gone && return
    step "the screen at 125%, and back"
    # At 125%, for the eye: sharp, and the right size.
    set -- $(main_geo)
    was="$1,$2 $3x$4"
    vctl scale MEM-1 1.25 >/dev/null; sleep 2
    pic scaled
    vctl scale reset >/dev/null; sleep 1.5
    set -- $(main_geo)
    verdict "$(yes_if "[ '$was' = '${1:-},${2:-} ${3:-}x${4:-}' ]")" scale "the same after 125% and back" "was $was, after 125% and back ${1:-gone},${2:-} ${3:-}x${4:-}"

    step "Alt+F4"
    vctl focus "$(main_index)" >/dev/null; sleep 0.3
    n=$(count)
    vctl key alt+F4 >/dev/null
    i=0; while [ "$(count)" -eq "$n" ] && [ $i -lt 80 ]; do sleep 0.1; i=$((i + 1)); done
    if [ "$(count)" -eq 0 ]; then
        i=0; while [ ! -e "$RUN/$app-$road.ended" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
        if [ -e "$RUN/$app-$road.ended" ]; then said PASS close "closed, and ended with $(cat "$RUN/$app-$road.ended")"
        else said NOTE close "closed; still running ten seconds later"; fi
    elif [ "$(count)" -gt "$n" ]; then
        said PASS close "asks about what was typed"
        pic close
    else
        # A question inside the same window looks the same from here.
        pic close
        said NOTE close "still open after Alt+F4: see the picture"
    fi
    grep -hE 'panicked|protocol error|killed the client' "$VERGENCE_HEADLESS_DIR/server.log" >"$RUN/$app-$road-server.txt" &&
        said FAIL server "$(head -1 "$RUN/$app-$road-server.txt" | cut -c1-140)"
    cp "$VERGENCE_HEADLESS_DIR/server.log" "$RUN/$app-$road-server.log"
}

for app in "$@"; do
    w=$(field "$app" 4)
    x=$(field "$app" 5)
    [ "$w" = - ] || one wayland "$w"
    [ "$x" = - ] || one x11 "$x"
    one off "$([ "$w" = - ] && echo "$x" || echo "$w")"
done
"$ROOT/tools/vergence-headless" stop >/dev/null 2>&1

# Every film in turn, in the list's order.
films=
for app in "$@"; do for road in wayland x11; do [ -s "$RUN/$app-$road.mp4" ] && films="$films filesrc location=$RUN/$app-$road.mp4 ! qtdemux ! h264parse ! c."; done; done
# shellcheck disable=SC2086 # a pipeline's words
[ -z "$films" ] || gst-launch-1.0 -q concat name=c ! h264parse ! mp4mux ! filesink location="$RUN/all.mp4" $films >"$RUN/all-film.log" 2>&1 ||
    { rm -f "$RUN/all.mp4"; echo "the films could not be joined: $RUN/all-film.log"; }

# The table, and the page of pictures.
for app in "$@"; do
    p=$(field "$app" 3)
    case "$p" in
    zip:*) v=${p#zip:} ;;
    *) v=$(xbps-query -r "$SYS" -p pkgver "${p%% *}") ;;
    esac
    echo "$app|$(field "$app" 2)|$v"
done >"$RUN/versions"
python3 -I - "$RUN" "$(git -C "$ROOT" log -1 --format='%h %s' 2>/dev/null)" <<'PY'
import html, os, sys
run, commit = sys.argv[1], sys.argv[2]
cells = [l.rstrip("\n").split("|", 4) for l in open(run + "/cells")]
apps = [l.rstrip("\n").split("|") for l in open(run + "/versions")]
e = html.escape
out = ["<!doctype html><meta charset=utf-8><title>Apps on Vergence</title><style>body{font:15px sans-serif;margin:24px;"
       "background:#1c1c1e;color:#eee}img{width:460px;margin:4px;border:1px solid #444}td{padding:2px 12px 2px 0;"
       "vertical-align:top}.FAIL{color:#ff7b72}.PASS{color:#7ee787}.NOTE{color:#e3b341}figure{display:inline-block;"
       "margin:0}figcaption{color:#aaa}</style><h1>Apps on Vergence</h1><p>" + e(commit)]
if os.path.exists(run + "/all.mp4"):
    out.append("<p><video controls width=960 src=all.mp4></video>")
print()
for name, kind, version in apps:
    out.append("<h2>%s <small>%s, %s</small></h2>" % (e(name), e(kind), e(version)))
    row = []
    for road in ("wayland", "x11", "off"):
        mine = [c for c in cells if c[0] == name and c[1] == road]
        if not mine:
            row.append("%s: none" % road)
            continue
        bad = [c[2] for c in mine if c[3] == "FAIL"]
        row.append("%s: %s" % (road, "FAIL " + " ".join(bad) if bad else "ok"))
        out.append("<h3>%s</h3><table>" % road)
        out += ["<tr><td class=%s>%s<td>%s<td>%s" % (c[3], c[3], e(c[2]), e(c[4])) for c in mine]
        out.append("</table>")
        if os.path.exists("%s/%s-%s.mp4" % (run, name, road)):
            out.append("<p><a href=%s-%s.mp4>film</a>" % (name, road))
        for what in ("welcome", "open", "max", "menu", "typed", "scaled", "close"):
            f = "%s-%s-%s.png" % (name, road, what)
            if os.path.exists(run + "/" + f):
                out.append("<figure><a href=%s><img src=%s></a><figcaption>%s</figcaption></figure>" % (f, f, what))
    print("%-14s %-10s %-34s %s" % (name, kind, version, "   ".join(row)))
open(run + "/index.html", "w").write("\n".join(out))
PY
echo
echo "$RUN/index.html"
[ ! -s "$RUN/all.mp4" ] || echo "$RUN/all.mp4"
! grep -q '|FAIL|' "$RUN/cells"
