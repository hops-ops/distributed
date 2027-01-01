#!/bin/sh
# the timing trials on the scratch copy, each fault on the cases it should show in
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
F=target/bin/faulty-release
LIVE_FAULT=debounces target/t4.sh f-debounces $F --timing 40 --cases paged,worded,unindexed --rest 160,310
LIVE_FAULT=counts-every-execution target/t4.sh f-counts $F --timing 150 --cases mixed,comment,tagging,parent --rest 60,210
LIVE_FAULT=guesses target/t4.sh f-guesses $F --timing 40 --cases mixed,comment,membership,tagging,parent --rest 160,310
LIVE_FAULT=late-after-denied target/t4.sh f-late $F --timing 150 --cases mixed,comment,paged --rest 60,210
target/t4.sh f-none $F --timing 40 --cases mixed,comment,paged --rest 160,310
echo "faults done $(date)"
