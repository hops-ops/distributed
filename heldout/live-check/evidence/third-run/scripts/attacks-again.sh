#!/bin/sh
# attacks-again.sh <file with lines: label trials args...>: each attack in turn, alone. One that the
# server ends early begins again for the trials that are missing, up to 6 times. Each is judged at once.
W=$(git rev-parse --show-toplevel)
cd $W; export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
out=target/evidence/third/attacks; mkdir -p $out; said=heldout/live-check/evidence/third-run/attacks.txt
while read -r label trials rest; do
  [ -z "$label" ] && continue
  [ -e $out/$label.done ] && continue
  echo "$label begins $(date +%H:%M:%S) $(uptime | sed 's/.*averages*: //')"
  case "$rest" in *postgres*) sh $W/heldout/live-check/evidence/third-run/scripts/ready.sh 600 40;; esac
  touch $out/$label.jsonl; try=0; perpair=$trials; : > $out/$label.log
  while [ $try -lt 6 ]; do
    try=$((try + 1)); rm -rf target/runs/at-$label
    target/bin/checker-k --timing $perpair --keeper no --rest 110,210 --new target/bin/subject-new \
      --container heldout-live-check-3 --worker $W/tests/gateway-worker --runs target/runs/at-$label $rest >> $out/$label.log 2>&1 </dev/null
    status=$?
    cat target/runs/at-$label/*/trials.jsonl >> $out/$label.jsonl 2>/dev/null
    rm -rf target/runs/at-$label
    [ $status = 0 ] && break
    case "$rest" in *--attack*) perpair=$((trials - $(wc -l < $out/$label.jsonl))); [ $perpair -lt 20 ] && break;; esac
  done
  touch $out/$label.done
  echo "$label ended with $status after $try, $(wc -l < $out/$label.jsonl) trials: $(tail -1 $out/$label.log | cut -c1-200)"
  case "$rest" in
    *"--attack many"*) target/venv/bin/python heldout/live-check/guess.py $label=$out/$label.jsonl >> $said 2>&1;;
    *) target/venv/bin/python $W/heldout/live-check/evidence/third-run/scripts/side.py $label=$out/$label.jsonl >> $said 2>&1;;
  esac
done < "$1"
