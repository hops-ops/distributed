#!/bin/sh
# campaign.sh <sqlite|pg>: fresh seeds of the new head against the old version
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
where=$1; mkdir -p target/campaign
case $where in
  sqlite) at=""; n="90 6 12 12 6 30 15 8 3";;
  pg) at="--database postgres --container live-heldout-pg-a8752c3d"; n="50 4 12 12 0 13 9 0 0";;
esac
c() { name=$1; seeds=$2; shift 2; [ $seeds = 0 ] && return
  target/bin/checker4 --old target/bin/old-debug --new target/bin/head-debug --runs target/heldout-runs --quiet 450 --commits 30 --seeds $seeds "$@" $at > target/campaign/$where-$name.log 2>&1; }
set -- $n
c normal $1; c large $2 --size large; c slack $3 --size slack; c todo $4 --size todo; c tiny $5 --size tiny
c projected $6 --projected yes; c open $7 --projected yes --open yes; c ptiny $8 --projected yes --size tiny; c plarge $9 --projected yes --size large
echo "$where done $(date)"
