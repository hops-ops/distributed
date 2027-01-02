#!/bin/sh
# build.sh: the checker, and the application with the new version, the old one and the one with planted faults
set -eu
W=$(git rev-parse --show-toplevel); cd $W
export CARGO_BUILD_JOBS=4 CARGO_PROFILE_RELEASE_DEBUG=0
mkdir -p target/bin
[ -e target/old/Cargo.toml ] || git worktree add --force --detach target/old 13703f12b
[ -e target/faulty/Cargo.toml ] || { git worktree add --force --detach target/faulty 84826d8c7; git -C target/faulty apply $W/heldout/live-check/evidence/third-run/patches/planted-faults-84826d8c7.patch; }
for name in new old faulty; do
  tree=$W/target/$name; [ $name = new ] && tree=$W
  if [ $name != new ]; then
    mkdir -p $tree/heldout/live-check
    for part in Cargo.toml Cargo.lock spec subject checker; do rm -rf $tree/heldout/live-check/$part; cp -R heldout/live-check/$part $tree/heldout/live-check/$part; done
  fi
  (cd $tree/heldout/live-check && CARGO_TARGET_DIR=$W/target/b-$name cargo build --release -p subject 2>&1 | grep -E "^(error|warning: unused)|-->|Finished")
  cp $W/target/b-$name/release/subject target/bin/subject-$name
  [ $name = new ] && { (cd heldout/live-check && CARGO_TARGET_DIR=$W/target/b-new cargo build --release -p checker 2>&1 | grep -E "^error|-->|Finished"); cp target/b-new/release/checker target/bin/checker-k; }
  [ $name = new ] || rm -rf target/b-$name
  echo "$name built $(date)"
done
uv venv -q target/venv && uv pip install -q --python target/venv/bin/python numpy scipy scikit-learn && echo "python ready"
