#!/bin/sh
# A place where the disk goes wrong, made without root (hostile input
# milestone 1, B1): a command run in a user and mount namespace of its own,
# where three folders misbehave for real, and only for it:
#
#   sh tools/fault-place.sh DIR -- command [arg...]
#   sh tools/fault-place.sh --check
#
#   DIR/full      a tmpfs of FAULT_FULL_SIZE (default 1m): the write that
#                 does not fit fails with ENOSPC, as on a full disk
#   DIR/readonly  the folder as it was, read-only: writes fail with EROFS
#   DIR/gone      a tmpfs with the folder's files copied in; `echo unplug >
#                 DIR/control` unmounts it while the command runs (a drive
#                 pulled: its folder empty, new opens fail); `echo plug`
#                 puts an empty one back
#
#   DIR/stick     only with FAULT_STICK=NAME: a USB stick of that name and of
#                 FAULT_STICK_SIZE (default 4m), as far as Vergence can tell.
#                 It is a tmpfs mounted where sticks are, from a device named as
#                 a memory card, in a /dev that has everything the real one has.
#                 A link to it; it cannot be ejected
#
# Put the files the command needs in DIR/readonly and DIR/gone before. The
# command runs as you (your uid inside), sees the rest of the machine as it
# is, and nothing outside the namespace sees the mounts. Its exit status is
# this script's. A read error in the middle of a file, a hung network mount
# and a slow disk are vergence-faults' (crates/vergence-faults), loaded into
# the command with LD_PRELOAD; the two go together.
#
# Needs unshare (util-linux 2.38 or later for --map-user) and unprivileged
# user namespaces, as tools/linux/wireguard-check.sh does. Linux only for
# now (FreeBSD has no user namespaces; not tested there).
set -u

if [ "${1:-}" = --check ]; then
    d=$(mktemp -d "${TMPDIR:-/tmp}/fault-place-check.XXXXXX")
    mkdir -p "$d/readonly" "$d/gone"
    echo kept > "$d/readonly/old.txt"
    echo song > "$d/gone/song.flac"
    out=$(FAULT_FULL_SIZE=64k sh "$0" "$d" -- sh -c '
        id -u
        dd if=/dev/zero of="$0/full/f" bs=16k count=8 2>&1 | grep -c "No space left" || true
        cat "$0/readonly/old.txt"
        (echo x > "$0/readonly/new.txt") 2>&1 | grep -c "Read-only" || true
        cat "$0/gone/song.flac"
        echo unplug > "$0/control"; sleep 0.5
        ls "$0/gone" | wc -l
    ' "$d" 2>&1)
    rc=$?
    want="$(id -u)
1
kept
1
song
0"
    # Nothing of it seen outside.
    outside=$(ls "$d/full" | wc -l)
    rm -rf "$d"
    if [ $rc -eq 0 ] && [ "$out" = "$want" ] && [ "$outside" -eq 0 ]; then
        echo "fault-place: check passed"
        exit 0
    fi
    echo "fault-place: check FAILED (exit $rc; outside full/ has $outside)"
    printf 'got:\n%s\nwanted:\n%s\n' "$out" "$want"
    exit 1
fi

dir=${1:?usage: fault-place.sh DIR -- command [arg...] | --check}
shift
[ "${1:-}" = -- ] && shift
[ $# -gt 0 ] || { echo "fault-place: no command" >&2; exit 2; }
command -v unshare >/dev/null || { echo "fault-place: no unshare" >&2; exit 2; }
mkdir -p "$dir/full" "$dir/readonly" "$dir/gone"
dir=$(cd "$dir" && pwd)
rm -f "$dir/control"
mkfifo "$dir/control"

# Root inside a namespace of our own makes the mounts; then the command runs
# in a namespace inside that one, mapped back to our own uid and gid.
exec unshare -Urm --propagation private sh -c '
    dir=$1 uid=$2 gid=$3 size=$4
    shift 4
    mount -t tmpfs -o "size=$size" fault-full "$dir/full" || exit 3
    mount --bind "$dir/readonly" "$dir/readonly" && mount -o remount,bind,ro "$dir/readonly" || exit 3
    keep=$(mktemp -d) && cp -a "$dir/gone/." "$keep/" || exit 3
    mount -t tmpfs fault-gone "$dir/gone" && cp -a "$keep/." "$dir/gone/" && rm -rf "$keep" || exit 3
    if [ -n "${FAULT_STICK:-}" ]; then
        for at in /run/media /media /mnt; do [ -d "$at" ] && break; done
        mount -t tmpfs fault-media "$at" && mkdir "$at/$FAULT_STICK" && dev=$(mktemp -d) &&
            mount -t tmpfs -o mode=755 fault-dev "$dev" || exit 3
        for f in /dev/*; do
            if [ -L "$f" ]; then cp -P "$f" "$dev/"
            elif [ -d "$f" ]; then mkdir "$dev/${f##*/}" && mount --rbind "$f" "$dev/${f##*/}"
            else : >"$dev/${f##*/}" && mount --bind "$f" "$dev/${f##*/}"
            fi || exit 3
        done
        : >"$dev/mmcblk77p1"
        mount --move "$dev" /dev && rmdir "$dev"
        mount -t tmpfs -o "size=${FAULT_STICK_SIZE:-4m}" /dev/mmcblk77p1 "$at/$FAULT_STICK" || exit 3
        ln -sfn "$at/$FAULT_STICK" "$dir/stick"
    fi
    # Asked through the FIFO while the command runs.
    (
        while read -r what < "$dir/control"; do
            case $what in
            # The drive gone: its folder left as an empty mount point
            # (an empty, read-only tmpfs over the files it came from).
            unplug) umount -l "$dir/gone" && mount -t tmpfs -o ro,size=4k fault-pulled "$dir/gone" ;;
            # Back in, empty.
            plug) umount -l "$dir/gone" && mount -t tmpfs fault-gone "$dir/gone" ;;
            stop) break ;;
            esac
        done
    ) &
    listener=$!
    unshare -U --map-user="$uid" --map-group="$gid" -- "$@"
    rc=$?
    echo stop > "$dir/control" &
    wait "$listener" 2>/dev/null
    exit $rc
' fault-place "$dir" "$(id -u)" "$(id -g)" "${FAULT_FULL_SIZE:-1m}" "$@"
