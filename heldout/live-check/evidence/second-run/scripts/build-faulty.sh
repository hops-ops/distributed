#!/bin/sh
set -eu
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765
mkdir -p $W/target/faulty/heldout/live-check
for part in Cargo.toml Cargo.lock spec subject checker; do rm -rf $W/target/faulty/heldout/live-check/$part; cp -R $W/heldout/live-check/$part $W/target/faulty/heldout/live-check/$part; done
cd $W/target/faulty/heldout/live-check; export CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$W/target/b-faulty CARGO_PROFILE_RELEASE_DEBUG=0
cargo build -p subject 2>&1 | grep -E "^error|-->|Finished" ; cargo build --release -p subject 2>&1 | grep -E "^error|-->|Finished"
cp $W/target/b-faulty/debug/subject $W/target/bin/faulty-debug; cp $W/target/b-faulty/release/subject $W/target/bin/faulty-release
