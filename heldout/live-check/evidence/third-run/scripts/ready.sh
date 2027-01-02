#!/bin/sh
# ready.sh [ms] [tries]: wait until PostgreSQL in its container is not starved. It counts a million numbers in
# some 100 ms; while it takes longer than the given time, the virtual machine of the containers gets no processor
# from a busy host (its "steal" is above 80%), and what runs there ends in timeouts of both versions alike.
# Ends with 1 if that stays so.
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
gauge() { docker exec heldout-live-check-3 sh -c 'psql -U postgres -At -c "\timing on" -c "select count(*) from generate_series(1,1000000)"' 2>/dev/null | sed -n 's/^Time: \([0-9]*\).*/\1/p'; }
n=0; good=0
while [ $good -lt 3 ]; do
  n=$((n + 1)); [ $n -gt ${2:-400} ] && { echo "starved still, $(date +%H:%M)"; exit 1; }
  g=$(gauge)
  if [ "${g:-9999}" -le ${1:-400} ]; then good=$((good + 1)); sleep 2; else good=0; sleep 20; fi
done
echo "ready: $g ms after $n tries, $(date +%H:%M), load $(uptime | sed 's/.*averages*: //')"
