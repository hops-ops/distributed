#!/bin/sh
# the rest of the Postgres campaign: release builds, a database without JIT
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
at="--database postgres --container live-heldout-pg2-a8752c3d"
r() { log=$1; shift; target/bin/checker4 --old target/bin/old-release --new target/bin/head-release --quiet 450 --commits 30 "$@" $at > $log 2>&1; }
for s in 1798794091387984 1798794091387990 1798794091387991; do
  r target/again/$s-nojit.log --runs target/again/nojit --seed $s --seeds 1; done
c() { name=$1; seeds=$2; shift 2; r target/campaign/pg-n$name.log --runs target/heldout-runs --seeds $seeds "$@"; }
c projected 12 --projected yes & c slack 12 --size slack & wait
c open 9 --projected yes --open yes & c todo 12 --size todo & wait
c large 4 --size large
echo "pg3 done $(date)"
