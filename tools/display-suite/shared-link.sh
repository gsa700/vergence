#!/bin/sh
# A command beside a computer that is reached over one slow link, for all of
# its connections together (slow-link.py has a link for each command alone):
#
#   sh tools/display-suite/shared-link.sh MBIT MS DIR -- command [arg...]
#
# Made without root: two network namespaces and a cable between them, MBIT
# megabits a second each way and MS milliseconds there and back, with what
# waits for it in line up to 200 ms (as in a home router), and an ssh server
# at the far end that lets this person in alone. The command runs as you, sees
# the machine's files, and no network but this one. FAR_LINK is in its
# environment: the ssh options, then the host, that reach the far end. DIR is
# for the keys. Needs what tools/fault-place.sh does, and ip, tc and sshd.
set -u
mbit=$1 ms=$2 dir=$3; shift 4
uid=$(id -u) gid=$(id -g)
mkdir -p "$dir"; chmod 700 "$dir"
[ -s "$dir/host" ] || ssh-keygen -q -t ed25519 -N '' -f "$dir/host" || exit 1
[ -s "$dir/key" ] || ssh-keygen -q -t ed25519 -N '' -f "$dir/key" || exit 1
cp "$dir/key.pub" "$dir/allowed"
printf '%s\n' "ListenAddress 10.9.0.2:2222" "HostKey $dir/host" "AuthorizedKeysFile $dir/allowed" "StrictModes no" \
    "UsePAM no" "PidFile none" "PasswordAuthentication no" "KbdInteractiveAuthentication no" >"$dir/sshd_config"
FAR_LINK="-i $dir/key -p 2222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR 10.9.0.2"
export FAR_LINK mbit ms dir uid gid
# shellcheck disable=SC2016 # expanded inside
exec unshare --map-root-user -n sh -c '
    unshare -n sleep infinity & far=$!
    trap "kill $far \$sshd 2>/dev/null" EXIT
    i=0; while [ "$(readlink /proc/$far/ns/net)" = "$(readlink /proc/$$/ns/net)" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i + 1)); done
    there() { nsenter -t $far -n "$@"; }
    # Whole packets, as on a wire: not the 64 KB ones a machine hands itself.
    ip link add name va mtu 1500 gso_max_segs 1 type veth peer name vb mtu 1500 gso_max_segs 1 || exit 1
    ip link set vb netns $far
    ip link set lo up; ip addr add 10.9.0.1/24 dev va; ip link set va up
    there ip link set lo up; there ip addr add 10.9.0.2/24 dev vb; there ip link set vb up
    line=$(awk -v m="$mbit" "BEGIN { n = m * 1e6 * 0.2 / 8 / 1514; print int(n < 30 ? 30 : n) }")
    half=$(awk -v m="$ms" "BEGIN { print m / 2 }")
    # The rate in front, with its line; the distance behind it.
    for at in "" there; do
        dev=va; [ -z "$at" ] || dev=vb
        $at tc qdisc add dev $dev root handle 1: tbf rate "${mbit}mbit" burst "$((mbit * 125 + 3200))" limit "$((line * 1514))" || exit 1
        $at tc qdisc add dev $dev parent 1:1 handle 2: netem delay "${half}ms" limit $((line * 4 + 1000)) || exit 1
    done
    # As this person again, inside.
    as() { unshare --map-user="$uid" --map-group="$gid" "$@"; }
    nsenter -t $far -n unshare --map-user="$uid" --map-group="$gid" "$(command -v sshd)" -D -e -f "$dir/sshd_config" 2>"$dir/sshd.log" &
    sshd=$!
    sleep 0.5
    as "$@"
' shared-link "$@"
