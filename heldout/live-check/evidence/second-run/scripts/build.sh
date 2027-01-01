#!/bin/sh
# builds the application against a worktree: build.sh <worktree> <name>
set -eu
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765
here=$W/heldout/live-check
export CARGO_BUILD_JOBS=4
mkdir -p "$1/heldout/live-check"
if [ "$1" != "$W" ]; then
for part in Cargo.toml Cargo.lock spec subject checker; do
  rm -rf "$1/heldout/live-check/$part"; cp -R "$here/$part" "$1/heldout/live-check/$part"
done; fi
cd "$1/heldout/live-check"
CARGO_TARGET_DIR="$W/target/$2" cargo build -p subject 2>&1 | tail -3
