#!/bin/sh
# Build the application under test against both versions from the same source,
# and the checker; then run the checker with the arguments given.
# `OLD` names a worktree at the old version.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
old=${OLD:-$root/target/old}
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
if [ -z "${SKIP_BUILD:-}" ]; then
    mkdir -p "$old/heldout/live-check"
    for part in Cargo.toml Cargo.lock spec subject checker; do
        rm -rf "$old/heldout/live-check/$part"
        cp -R "$here/$part" "$old/heldout/live-check/$part"
    done
    (cd "$here" && CARGO_TARGET_DIR="$root/target/heldout" cargo build -q 2>"$root/target/build.log" || { cat "$root/target/build.log"; exit 1; })
    (cd "$old/heldout/live-check" &&
        CARGO_TARGET_DIR="$root/target/heldout-old" cargo build -q -p subject 2>"$root/target/build.log" ||
            { cat "$root/target/build.log"; exit 1; })
fi
cd "$root"
exec "$root/target/heldout/debug/checker" \
    --old "$root/target/heldout-old/debug/subject" \
    --new "${NEW:-$root/target/heldout/debug/subject}" \
    --runs "$root/target/heldout-runs" "$@"
