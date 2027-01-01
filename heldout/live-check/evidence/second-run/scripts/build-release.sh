#!/bin/sh
# release builds of the application for timing, and debug builds for the rest
set -eu
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765
here=$W/heldout/live-check
export CARGO_BUILD_JOBS=4
for pair in head:$W/target/head old:$W/target/old c3:$W; do
  name=${pair%%:*}; tree=${pair#*:}
  if [ "$tree" != "$W" ]; then
    for part in Cargo.toml Cargo.lock spec subject checker; do
      rm -rf "$tree/heldout/live-check/$part"; cp -R "$here/$part" "$tree/heldout/live-check/$part"
    done
  fi
  cd "$tree/heldout/live-check"
  CARGO_TARGET_DIR="$W/target/b-$name" cargo build -p subject 2>&1 | tail -2
  CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_TARGET_DIR="$W/target/b-$name" cargo build --release -p subject 2>&1 | tail -2
  echo "$name done $(date)"
done
