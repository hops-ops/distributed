#!/bin/sh
# every planted fault on the same seeds, and none as the control
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
mkdir -p target/faults; S=$(date +%s)000000; echo "seed from $S"
for f in none lost-tick nested-without-policy short-difference leave-wakes-nobody no-gate share-without-binds deaf-to-others; do
  for k in "normal 3" "tiny 4 --size tiny" "projected 3 --projected yes"; do set -- $k; n=$1; c=$2; shift 2
    LIVE_FAULT=$f target/bin/checker4 --old target/bin/old-debug --new target/bin/faulty-debug --runs target/heldout-runs --quiet 450 --commits 30 --seed $S --seeds $c "$@" > target/faults/$f-$n.log 2>&1
  done
done; echo "faults done $(date)"
