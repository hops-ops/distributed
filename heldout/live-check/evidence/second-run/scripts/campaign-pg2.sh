#!/bin/sh
# the rest of the Postgres campaign, with release builds; first the seeds again that met a timeout
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
at="--database postgres --container live-heldout-pg-a8752c3d"
r() { log=$1; shift; target/bin/checker4 --old target/bin/old-release --new target/bin/head-release --quiet 450 --commits 30 "$@" $at > $log 2>&1; }
for s in 1798794091387949 1798794091387956 1798794091387973 1798794091387984 1798794091387990; do
  r target/again/${s#1798794091387}-release.log --runs target/again/runs --seed $s --seeds 1; done
c() { name=$1; seeds=$2; shift 2; r target/campaign/pg-r$name.log --runs target/heldout-runs --seeds $seeds "$@"; }
c projected 13 --projected yes; c open 9 --projected yes --open yes; c slack 12 --size slack; c todo 12 --size todo; c large 4 --size large
echo "pg2 done $(date)"
