#!/bin/sh
# every planted fault on the same seeds, and none as the control
W=$(git rev-parse --show-toplevel); cd $W
out=target/evidence/third/faults; mkdir -p $out; S=$(date +%s)000000; echo "seed from $S"
for f in none lost-tick nested-without-policy short-difference leave-wakes-nobody no-gate share-without-binds deaf-to-others; do
  for k in "normal 3" "tiny 4 --size tiny" "projected 3 --projected yes"; do set -- $k; n=$1; c=$2; shift 2
    LIVE_FAULT=$f target/bin/checker-eq --old target/bin/subject-old --new target/bin/subject-faulty --runs target/runs/faults --quiet 450 --commits 30 --seed $S --seeds $c "$@" > $out/$f-$n.log 2>&1 </dev/null
    rm -rf target/runs/faults
  done
done; echo "faults done $(date)"
# What executes, with the gate left out: the search must find it.
for f in none no-gate; do
  LIVE_FAULT=$f target/bin/checker-eq --wakes yes --new target/bin/subject-faulty --seed $S --seeds 3 --commits 40 --runs target/runs/faults > $out/wakes-$f.log 2>&1 </dev/null
  rm -rf target/runs/faults
done; echo "wakes done $(date)"
# The aimed attack must find a read that is woken by table, and one that is 3 ms late.
for f in none no-gate late-after-denied; do
  LIVE_FAULT=$f target/bin/checker-h --timing 400 --attack many --happenings denied,elsewhere --cases paged --reads 32 --writer second --keeper no --rest 110,210 --new target/bin/subject-faulty --runs target/runs/faults > $out/many-$f.log 2>&1 </dev/null
  cp target/runs/faults/*/trials.jsonl $out/many-$f.jsonl; rm -rf target/runs/faults
done; echo "attacks done $(date)"
