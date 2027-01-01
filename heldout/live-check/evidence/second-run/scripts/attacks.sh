#!/bin/sh
# attacks.sh <sqlite|pg|gw>: every attack in one setting, one after another
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
H=target/bin/head-release; where=$1
case $where in
  sqlite) at=""; dear="--weight 40 --body 200000"; yoke="--weight 80 --body 200000";;
  gw) at="--via gateway"; dear="--weight 40 --body 200000"; yoke="--weight 80 --body 200000";;
  pg) at="--database postgres --container live-heldout-pg-a8752c3d"; dear="--weight 30 --body 20000"; yoke="--weight 60 --body 20000";;
esac
t() { name=$1; shift; target/t4.sh a-$name-$where $H "$@" $at; }
t edge1 --timing 1200 --attack edge --cases paged
t edge2 --timing 900 --attack edge --cases paged --writer second
t many2 --timing 300 --attack many --cases paged --reads 32 --writer second --keeper no
t many1 --timing 300 --attack many --cases paged --reads 32 --keeper no
t pending --timing 800 --attack pending --happenings elsewhere,denied,hidden --rest 60,210
t pending2 --timing 400 --attack pending --happenings elsewhere,denied,hidden --rest 60,210 --writer second
t dear --timing 450 --attack dear $dear --keeper no
t yoke --timing 240 --attack yoke --reads 16 $yoke --rest 160,310 --keeper no
echo "$where done $(date)"
