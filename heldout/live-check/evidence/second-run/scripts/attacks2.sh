#!/bin/sh
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
H=target/bin/head-release
t() { name=$1; shift; target/t4.sh b-$name-sqlite $H "$@" --keeper no; }
t many2 --timing 300 --attack many --cases paged --reads 32 --writer second
t many1 --timing 300 --attack many --cases paged --reads 32
t many2-8 --timing 200 --attack many --cases paged --reads 8 --writer second
t many1-100 --timing 200 --attack many --cases paged --reads 100
t dear --timing 300 --attack dear --weight 200 --body 200000
echo "sqlite2 done $(date)"
