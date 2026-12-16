#!/bin/sh
# The lab's: the fuzz tests' long run (tools/fuzz-long.sh) on a dev box from
# the machine that holds the git copy (hostile input milestone 1, step 4):
#
#   tools/lab/fuzz-long.sh <host> [-n ITERS] [-H HELPER_ITERS] [-t MINUTES] [crate...]
#
# Syncs the tree to <host> (tools/lab/sync.sh) and runs it there, detached:
# it takes hours, and an ssh that drops must not end it. Prints where its
# summary will be; `ssh <host> cat <that>` when it is done (the summary's
# last line says so). On your own machine, run tools/fuzz-long.sh directly.
set -u
here=$(cd "$(dirname "$0")" && pwd)
host=${1:?usage: fuzz-long.sh <host> [-n ITERS] [-H HELPER_ITERS] [-t MINUTES] [crate...]}
shift
"$here/sync.sh" "$host" >/dev/null || exit 2
# shellcheck disable=SC2029 # the arguments are meant for the far side
ssh "$host" "mkdir -p ~/.cache/vergence-lab/fuzz-long && nohup sh src/vergence/tools/fuzz-long.sh $* > ~/.cache/vergence-lab/fuzz-long/last.log 2>&1 < /dev/null & echo \"$host: started; progress in ~/.cache/vergence-lab/fuzz-long/last.log\""
