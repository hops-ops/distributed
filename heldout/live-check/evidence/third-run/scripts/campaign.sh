#!/bin/sh
# campaign.sh <sqlite|pg>: fresh seeds of the new version against the old one
W=$(git rev-parse --show-toplevel); cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
where=$1; out=target/evidence/third/campaign; mkdir -p $out
case $where in
  sqlite) at=""; quiet=450; n="45 50 6 14 14 6 18 18 16 8 3";;
  pg) at="--database postgres --container heldout-live-check-3"; quiet=1000; n="25 30 4 14 14 0 8 8 10 0 0";;
esac
K="--worker $W/tests/gateway-worker"
c() { name=$1; seeds=$2; shift 2; [ $seeds = 0 ] && return
  [ $where = pg ] && sh $W/heldout/live-check/evidence/third-run/scripts/ready.sh
  target/bin/checker-k --old target/bin/subject-old --new target/bin/subject-new --runs target/runs/c-$where-$name --quiet $quiet --commits 30 --seeds $seeds "$@" $at > $out/$where-$name.log 2>&1 </dev/null
  echo "$where $name: $(tail -1 $out/$where-$name.log) $(date +%H:%M)"; }
set -- $n
c normal $1; c worker $2 $K; c large $3 --size large; c slack $4 --size slack $K; c todo $5 --size todo $K; c tiny $6 --size tiny
c projected $7 --projected yes; c pworker $8 --projected yes $K; c open $9 --projected yes --open yes $K
shift 9
c ptiny $1 --projected yes --size tiny; c plarge $2 --projected yes --size large
echo "$where done $(date)"
