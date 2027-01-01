#!/bin/sh
# t.sh <name> <binary> <options...>: one timing run with a log and trials of its own
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765
cd $W; name=$1; bin=$2; shift 2
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
mkdir -p target/timing
seed=$(python3 -c 'import time; print(int(time.time()*1e6))')
target/heldout/debug/checker --new "$bin" --runs target/heldout-runs --seed $seed "$@" > target/timing/$name.log 2>&1
code=$?
echo "seed $seed exit $code options $*" >> target/timing/$name.log
cp target/heldout-runs/timing-$seed/trials.jsonl target/timing/$name.jsonl 2>/dev/null
[ $code = 0 ] && rm -rf target/heldout-runs/timing-$seed
exit $code
