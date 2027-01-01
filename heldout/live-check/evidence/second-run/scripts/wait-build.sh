#!/bin/sh
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765
while pgrep -f "$W/target/build.sh" >/dev/null; do sleep 2; done
cd $W/heldout/live-check
CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$W/target/heldout cargo build -p checker 2>&1 | tail -60
