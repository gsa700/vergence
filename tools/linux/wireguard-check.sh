#!/bin/sh
# Runs the VPN tests that need a network of their own, for real: two WireGuard
# interfaces made, keyed and brought up by our own netlink code, shaking
# hands through the kernel (vergence-wireguard); and vdm's side of one, kept,
# turned on until its server answers, listed and removed (vergence-dm).
#
#   sh tools/linux/wireguard-check.sh
#
# No root: the tests run in a user and network namespace of their own
# (unshare -Urn), where they may change "the network" and the machine's real
# one is not even seen. Needs unshare (util-linux), unprivileged user
# namespaces and the kernel's wireguard module; `ip` only to show the rules
# in one check, which is left out without it.
#
# The tests of one program share a namespace, so they run one at a time.
# Plain `cargo test` builds them and each says it was skipped.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
command -v unshare >/dev/null || { echo "wireguard-check: unshare is not installed" >&2; exit 2; }
cd "$root"
# Built outside the namespaces, as the person; only the test programs run inside.
built() { # <package> <test>: the test program's path
    cargo test -q -p "$1" --test "$2" --no-run --message-format=json 2>/dev/null |
        sed -n "s/.*\"executable\":\"\([^\"]*$2-[^\"]*\)\".*/\1/p" | tail -1
}
tunnel=$(built vergence-wireguard tunnel)
kept=$(built vergence-dm vpn)
if [ ! -x "$tunnel" ] || [ ! -x "$kept" ]; then
    echo "wireguard-check: the test programs were not built" >&2
    cargo test -q -p vergence-wireguard -p vergence-dm --no-run
    exit 2
fi
echo "vergence-wireguard: tunnels through the kernel"
unshare -Urn env VERGENCE_WIREGUARD_TEST_NAMESPACE=1 "$tunnel" --test-threads=1
# vdm's side keeps a tunnel's settings in its state folder: an empty one of the
# test's own is mounted there (a mount namespace too), so the real one is
# neither read nor written.
state=/var/lib/vdm
[ -d "$state" ] || state=/var/lib
echo "vergence-dm: a VPN kept, turned on, listed and removed"
unshare -Urnm sh -c "mount -t tmpfs tmpfs $state && exec env VERGENCE_WIREGUARD_TEST_NAMESPACE=1 \"$kept\" --test-threads=1"
