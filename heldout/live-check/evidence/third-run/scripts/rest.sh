#!/bin/sh
# rest.sh <pid of chain.sh>: what comes after the attacks, one after another
W=$(git rev-parse --show-toplevel); cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
o=target/evidence/third; pg="--database postgres --container heldout-live-check-3"; new="--new target/bin/subject-new"
while kill -0 $1 2>/dev/null; do sleep 5; done
say() { echo "$1 $(date +%H:%M:%S) load $(uptime | sed 's/.*averages*: //')"; }
say "latency begins"
sh $o/latency.sh sqlite; sh $o/latency.sh pg
say "tells begins"
target/bin/checker-h --timing 6 --attack tells --keeper no --writer second $new --runs target/runs/t1 > $o/tells-sqlite-second.txt 2>&1 </dev/null
cp target/runs/t1/*/trials.jsonl $o/tells-sqlite-second.jsonl; rm -rf target/runs/t1
target/bin/checker-h --timing 6 --attack tells --keeper no --writer second $new $pg --runs target/runs/t2 > $o/tells-postgres-second.txt 2>&1 </dev/null
cp target/runs/t2/*/trials.jsonl $o/tells-postgres-second.jsonl; rm -rf target/runs/t2
say "wakes begins"
target/bin/checker-h --wakes yes $new $pg --seeds 40 --commits 120 --runs target/runs/w-pg > $o/wakes-postgres.txt 2>&1 </dev/null
target/bin/checker-h --wakes yes --projected yes $new --seeds 20 --commits 80 --runs target/runs/w-proj > $o/wakes-projected.txt 2>&1 </dev/null
say "campaign begins"
sh $o/campaign.sh sqlite > $o/campaign-sqlite.log 2>&1; say "campaign on sqlite done"
sh $o/campaign.sh pg > $o/campaign-pg.log 2>&1; say "campaign on postgres done"
sh $o/faults.sh > $o/faults.log 2>&1; say "faults done"
