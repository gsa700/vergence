#!/bin/bash
# The lab's: copy this working tree (committed or not) from the machine that
# holds the git copy to a dev box, at ~/src/vergence, for building and
# testing there (CLAUDE.md has the lab's machines).
#
# rsync sends only what changed and deletes files removed here, but never
# touches build output on the box (target/, target-check/, the size-box
# binaries, .NET bin/obj): excluded paths are left alone by --delete.
# The Void templates' -devel subpackage symlinks are skipped: macOS's
# openrsync makes them but then fails setting their permissions (exit 23),
# and a dev box builds from the checkout, never from packaging/.
#
# A box whose ~/src/vergence is a git checkout of its own is refused: work
# done there would be overwritten or deleted without a word. Machines that
# hold a checkout exchange work through the remote (a branch for work not
# yet tested, main for what passed). SYNC_OVER_CHECKOUT=1 syncs anyway, when
# the person at that machine asked for it.
#
# Usage: tools/lab/sync.sh host
set -euo pipefail
host=${1:?usage: tools/lab/sync.sh host}
here=$(cd "$(dirname "$0")/../.." && pwd)
kind=$(ssh -o BatchMode=yes "$host" 'mkdir -p ~/src/vergence; test -e ~/src/vergence/.git && echo checkout || echo copy')
if [ "$kind" = checkout ] && [ "${SYNC_OVER_CHECKOUT:-}" != 1 ]; then
    echo "$host:~/src/vergence is a git checkout of its own: not synced (push a branch and pull it there;" >&2
    echo "SYNC_OVER_CHECKOUT=1 to overwrite it, only when asked)" >&2
    exit 1
fi
# .git as a folder (a checkout) or a file (a worktree's, pointing at a
# checkout on this machine: on the box it would make the copy look like a
# checkout, and the next sync refuse).
#
# Files are compared by content (--checksum) and sent without their times:
# one that changed takes the box's time now, so cargo there rebuilds it. With
# kepler's times kept, a branch's change older than the box's last build of
# that crate looked built already (a stale vergence-seat, 2026-12-12). An
# rsync without --checksum (an old openrsync) copies as before, times kept.
how=(-a)
if rsync --help 2>&1 | grep -q -- '--checksum'; then
    how=(-rlpD --checksum)
fi
rsync "${how[@]}" --delete \
    --exclude .git --exclude target/ --exclude /target-check/ --exclude /dist/ --exclude .DS_Store \
    --exclude tools/lab/sizebox/bin/ \
    --exclude '/packaging/void/srcpkgs/*-devel' \
    --exclude tools/lab/sizebox/avalonia/bin/ --exclude tools/lab/sizebox/avalonia/obj/ \
    "$here"/ "$host":src/vergence/
echo "synced $here -> $host:~/src/vergence"
