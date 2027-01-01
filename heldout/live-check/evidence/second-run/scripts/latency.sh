#!/bin/sh
# latency.sh <sqlite|pg>: three versions side by side, nothing denied
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
at=""; [ $1 = pg ] && at="--database postgres --container live-heldout-pg-a8752c3d"
K="--happenings nothing --delays 0 --cases claimed,ranked,joined,paged,worded,unindexed,mixed,comment,tagging,parent"
N="--cases new-claimed,new-mixed,new-remark,new-member,new-tagging"
for v in old c3 head; do
  (target/t4.sh l-rest-$v-$1 target/bin/$v-release --timing 400 $K --rest 160,310 $at
   target/t4.sh l-new-$v-$1 target/bin/$v-release --timing 400 $N --rest 160,310 $at
   target/t4.sh l-chain-$v-$1 target/bin/$v-release --timing 200 $K --rest 0,1 $at) &
done; wait
echo "latency $1 done $(date)"
for v in old c3 head; do target/t4.sh l-own-$v-$1 target/bin/$v-release --timing 300 --happenings nothing --delays 0 --cases paged --rest 0,1 $at & done; wait
echo "own $1 done $(date)"
