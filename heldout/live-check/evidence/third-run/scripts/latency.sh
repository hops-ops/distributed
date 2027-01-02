#!/bin/sh
# latency.sh <sqlite|pg>: the two versions side by side, nothing denied
W=$(git rev-parse --show-toplevel); cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
at=""; [ $1 = pg ] && at="--database postgres --container heldout-live-check-3"
out=target/evidence/third/latency; mkdir -p $out
t() { name=$1; binary=$2; shift 2; [ -s $out/$name.jsonl ] && return; rm -rf target/runs/l-$name
  target/bin/checker-k --new $binary --runs target/runs/l-$name "$@" > $out/$name.log 2>&1 </dev/null
  cp target/runs/l-$name/*/trials.jsonl $out/$name.jsonl; rm -rf target/runs/l-$name; }
K="--happenings nothing --delays 0 --cases claimed,ranked,joined,paged,worded,unindexed,mixed,comment,tagging,parent"
N="--cases new-claimed,new-mixed,new-remark,new-member,new-tagging"
for v in old new; do
  (t rest-$v-$1 target/bin/subject-$v --timing 300 $K --rest 160,310 $at
   t new-$v-$1 target/bin/subject-$v --timing 300 $N --rest 160,310 $at
   t chain-$v-$1 target/bin/subject-$v --timing 200 $K --rest 0,1 $at) &
done; wait
echo "latency $1 done $(date)"
# One read changed without pause: each commit right after the frame of the last.
for c in claimed ranked paged worded unindexed; do
  for v in old new; do t own-$c-$v-$1 target/bin/subject-$v --timing 300 --happenings nothing --delays 0 --cases $c --rest 0,1 $at & done; wait
done
echo "own $1 done $(date)"
