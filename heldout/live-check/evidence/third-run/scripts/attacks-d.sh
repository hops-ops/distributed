#!/bin/sh
# attacks.sh <file with lines: label trials args...>: each attack in turn, alone
W=$(git rev-parse --show-toplevel)
cd $W; export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
out=target/evidence/third/attacks
while read -r label trials rest; do
  [ -z "$label" ] && continue
  [ -s $out/$label.jsonl ] && continue
  # Nothing of mine beside it.
  while pgrep -f 'bin/checker-(wakes|a|c|eq)' >/dev/null; do sleep 5; done
  echo "$label begins $(date +%H:%M:%S) $(uptime | sed 's/.*averages*: //')"
  rm -rf target/runs/at-$label
  target/bin/checker-j --timing $trials --keeper no --rest 110,210 --new target/bin/subject-new \
    --container heldout-live-check-3 --worker $W/tests/gateway-worker --runs target/runs/at-$label $rest > $out/$label.log 2>&1 </dev/null
  status=$?
  cp target/runs/at-$label/*/trials.jsonl $out/$label.jsonl 2>/dev/null
  rm -rf target/runs/at-$label
  echo "$label ended with $status, $(wc -l < $out/$label.jsonl) trials: $(tail -1 $out/$label.log | cut -c1-200)"
done < "$1"
