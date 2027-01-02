#!/bin/sh
# plan.sh: everything of the third run that is left, one after another; what each says goes to the evidence
W=$(cd "$(dirname "$0")" && git rev-parse --show-toplevel); cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
o=target/evidence/third; e=heldout/live-check/evidence/third-run; s=$e/scripts; mkdir -p $o/done $e/campaign $e/faults
pg="--database postgres --container heldout-live-check-3"; new="--new target/bin/subject-new"; py=target/venv/bin/python
say() { echo "$1 $(date +%H:%M:%S) load $(uptime | sed 's/.*averages*: //')"; }
# Until the machine is calmer, for 40 minutes at most.
calm() { n=0; while [ $n -lt 80 ] && [ $(uptime | sed 's/.*averages*: //; s/[. ].*//') -gt ${1:-80} ]; do sleep 30; n=$((n + 1)); done; say "calm after $n half minutes"; }
step() { [ -e $o/done/$1 ] && return 1; [ -x target/bin/checker-k ] || { say "no checker"; exit 1; }; say "$1 begins"; return 0; }
over() { touch $o/done/$1; say "$1 ended"; }
tells() { name=$1; shift; target/bin/checker-k --timing 6 --attack tells --keeper no $new "$@" --runs target/runs/$name > $o/$name.txt 2>&1 </dev/null
  sed -E 's/,"query".*/}/' target/runs/$name/*/trials.jsonl > $e/$name.jsonl; rm -rf target/runs/$name; }
judge() { for c in rest new chain own-claimed own-ranked own-paged own-worded own-unindexed; do
    $py heldout/live-check/latency.py --answered $c-old=$o/latency/$c-old-$1.jsonl $c-new=$o/latency/$c-new-$1.jsonl; done > $e/latency-$1.txt 2>&1; }
step latency-sqlite && { calm; sh $s/latency.sh sqlite; judge sqlite; over latency-sqlite; }
step tells-sqlite && { tells tells-sqlite-second --writer second; tells tells-sqlite-one; over tells-sqlite; }
step wakes-projected && { target/bin/checker-k --wakes yes --projected yes $new --seeds 20 --commits 80 --runs target/runs/w > $o/wakes-projected.txt 2>&1 </dev/null
  python3 $s/wakes-total.py $o/wakes-projected.txt > $e/wakes-projected.txt; over wakes-projected; }
step campaign-sqlite && { sh $s/campaign.sh sqlite; cp $o/campaign/sqlite-*.log $e/campaign/; over campaign-sqlite; }
step faults && { sh $s/faults.sh; over faults; }
step attacks-sqlite && { calm; sh $s/attacks-again.sh $s/sqlite.list; over attacks-sqlite; }
step latency-pg && { calm 60; sh $s/latency.sh pg; judge pg; over latency-pg; }
step attacks-pg && { calm 60; sh $s/attacks-again.sh $s/postgres.list; over attacks-pg; }
step tells-pg && { tells tells-postgres-second --writer second $pg; over tells-pg; }
step wakes-pg && { target/bin/checker-k --wakes yes $new $pg --seeds 40 --commits 120 --runs target/runs/w > $o/wakes-postgres.txt 2>&1 </dev/null
  python3 $s/wakes-total.py $o/wakes-postgres.txt > $e/wakes-postgres.txt; over wakes-pg; }
step campaign-pg && { calm; sh $s/campaign.sh pg; cp $o/campaign/pg-*.log $e/campaign/; over campaign-pg; }
say "all done"
