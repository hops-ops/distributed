#!/bin/sh
# the first timing campaign: three settings of the new head side by side, and the version before it as a control
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
H=target/bin/head-release; PG="--database postgres --container live-heldout-pg-a8752c3d"
T="--rest 60,210 --cases paged,worded,unindexed"
O="--rest 60,210 --cases claimed,mixed,comment,membership,tagging,parent,hidden"
target/t.sh tick-sqlite $H --timing 400 $T &
target/t.sh tick-pg $H --timing 400 $T $PG &
target/t.sh tick-gw $H --timing 400 $T --via gateway &
(target/t.sh once-sqlite $H --timing 150 $O; target/t.sh query-sqlite $H --timing 150 $T --probes query) &
(target/t.sh once-pg $H --timing 150 $O $PG; target/t.sh query-pg $H --timing 150 $T --probes query $PG) &
(target/t.sh once-gw $H --timing 150 $O --via gateway; target/t.sh query-gw $H --timing 150 $T --probes query --via gateway) &
target/t.sh control-sqlite target/bin/c3-release --timing 50 --rest 160,310 &
wait; date
