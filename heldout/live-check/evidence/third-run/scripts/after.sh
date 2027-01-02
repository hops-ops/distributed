#!/bin/sh
# after.sh: what plan.sh left open
W=$(cd "$(dirname "$0")" && git rev-parse --show-toplevel); cd $W
o=target/evidence/third; e=heldout/live-check/evidence/third-run; py=target/venv/bin/python; : > $e/latency-again.txt
# The first time the two versions did not run these at the same moments, so their slowest answers do not compare.
for round in 1 2 3; do
  for v in old new; do
    target/bin/checker-k --new target/bin/subject-$v --timing 150 --happenings nothing --delays 0 --rest 160,310 --cases new-claimed,new-mixed,new-remark,new-member,new-tagging \
      --runs target/runs/again-$v-$round > $o/again-$v-$round.log 2>&1 </dev/null &
  done; wait
done
for v in old new; do cat target/runs/again-$v-*/*/trials.jsonl > $o/latency/again-$v.jsonl; done; rm -rf target/runs/again-*
$py heldout/live-check/latency.py --answered old=$o/latency/again-old.jsonl new=$o/latency/again-new.jsonl > $e/latency-again.txt
target/bin/checker-k --timing 20 --attack tells --cases "13 nested" --keeper no --new target/bin/subject-new --runs target/runs/nested > $e/tells-13-nested.txt 2>&1 </dev/null; rm -rf target/runs/nested
# The fault in the differences needs rows that are changed in place, which only these seeds have.
S=$(date +%s)000000
for f in none short-difference; do
  LIVE_FAULT=$f target/bin/checker-k --old target/bin/subject-old --new target/bin/subject-faulty --runs target/runs/faults --quiet 450 --commits 30 --seed $S --seeds 6 --projected yes --open yes > $o/faults/$f-open.log 2>&1 </dev/null
  rm -rf target/runs/faults
done
echo "after done $(date)"
