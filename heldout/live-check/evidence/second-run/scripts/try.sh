W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
export DOCKER_HOST=unix://$HOME/.orbstack/run/docker.sock
B=$W/target/b-head/release/subject
target/t.sh try-dear100 $B --timing 20 --attack dear --weight 100 --body 200000 --keeper no; cat target/timing/try-dear100.log
target/t.sh try-dear30pg $B --timing 20 --attack dear --weight 30 --body 20000 --keeper no --database postgres --container live-heldout-pg-a8752c3d; cat target/timing/try-dear30pg.log
target/t.sh try-pending $B --timing 200 --attack pending --happenings denied,elsewhere,hidden
for a in pending; do python3 heldout/live-check/attack.py target/timing/try-$a.jsonl; done; python3 target/rtt.py live-heldout-pg-a8752c3d; tail -3 target/build-release.log; uptime
