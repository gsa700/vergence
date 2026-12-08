#!/bin/sh
# Runs vergence-wireguard's tunnel tests for real: two WireGuard interfaces
# made, keyed and brought up by our own netlink code, shaking hands through
# the kernel, then taken down.
#
#   sh tools/linux/wireguard-check.sh
#
# No root: the tests run in a user and network namespace of their own
# (unshare -Urn), where they may change "the network" and the machine's real
# one is not even seen. Needs unshare (util-linux), unprivileged user
# namespaces and the kernel's wireguard module; `ip` only to show the rules
# in one check, which is left out without it.
#
# The three tests share one namespace, so they run one at a time. Plain
# `cargo test` builds them and each says it was skipped.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
command -v unshare >/dev/null || { echo "wireguard-check: unshare is not installed" >&2; exit 2; }
cd "$root"
# Built outside the namespace, as the person; only the test program runs inside.
bin=$(cargo test -q -p vergence-wireguard --test tunnel --no-run --message-format=json 2>/dev/null |
    sed -n 's/.*"executable":"\([^"]*tunnel-[^"]*\)".*/\1/p' | tail -1)
[ -x "$bin" ] || { echo "wireguard-check: the test program was not built" >&2; cargo test -q -p vergence-wireguard --test tunnel --no-run; exit 2; }
exec unshare -Urn env VERGENCE_WIREGUARD_TEST_NAMESPACE=1 "$bin" --test-threads=1
