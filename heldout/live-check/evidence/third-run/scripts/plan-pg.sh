#!/bin/sh
# plan-pg.sh: the part of the third run on PostgreSQL; what each says goes to the evidence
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
# The seeds in rounds, as nobody knows how long the database gets its share of the processor.
round() { step $1 && { SEEDS="$2" sh $s/campaign.sh pg; cp $o/campaign/pg-*.log $e/campaign/; over $1; }; }
round round-1 "3 3 0 2 2 0 2 2 2 0 0"
round round-2 "8 9 1 5 5 0 4 4 4 0 0"
# A statement that waits for a starved processor ends the read after 5 s, and the attack with it.
export STATEMENT_TIMEOUT_S=60
step latency-pg && { sh $s/ready.sh 600 40; sh $s/latency.sh pg; judge pg; over latency-pg; }
step tells-pg && { sh $s/ready.sh 600 40; tells tells-postgres-second --writer second $pg; over tells-pg; }
step attacks-pg && { sh $s/attacks-again.sh $s/postgres.list; over attacks-pg; }
step wakes-pg && { sh $s/ready.sh 1000 40; target/bin/checker-k --wakes yes --quiet 1000 $new $pg --seeds ${WAKES:-10} --commits 120 --runs target/runs/w > $o/wakes-postgres.txt 2>&1 </dev/null
  python3 $s/wakes-total.py $o/wakes-postgres.txt > $e/wakes-postgres.txt; over wakes-pg; }
round round-3 "16 18 2 9 9 0 6 6 7 0 0"
round round-4 "25 30 4 14 14 0 8 8 10 0 0"
say "all done"
