#!/usr/bin/env bash
# Preflight that publishes nothing, shared by the simulated version bump and real tag workflow.
set -euo pipefail

tag="${1:?expected a framework release tag}"
if [[ ! "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "Expected a vX.Y.Z release tag, got $tag" >&2
  exit 1
fi

cargo metadata --locked --no-deps --format-version 1 |
  jq -e --arg version "${tag#v}" '
    [.packages[] | select(.publish != [])] |
    (map(.name) | sort) == [
      "distributed", "distributed_cli", "distributed_domain_support",
      "distributed_game", "distributed_game_macros", "distributed_leaderboard", "distributed_macros"
    ] and all(.version == $version)' >/dev/null || {
      echo "Expected exactly the seven framework crates at $tag" >&2
      exit 1
    }

# npm versions are stamped from the tag in the release checkout. Verify their
# identities and lockfile roots before running either package's build scripts.
check_npm_member() {
  local dir="$1" name="$2"
  jq -es --arg name "$name" --arg dir "$dir" '
    .[0] as $manifest | .[1] as $lock |
    $manifest.name == $name and $manifest.private != true and
    $manifest.repository.directory == $dir and
    $manifest.repository.url == "git+https://github.com/hops-ops/distributed.git" and
    ([$lock, $lock.packages[""]] | all(.name == $name and .version == $manifest.version))
  ' "$dir/package.json" "$dir/package-lock.json" >/dev/null || {
    echo "Unexpected npm package identity or lockfile for $name in $dir" >&2
    exit 1
  }
}
check_npm_member js @hops-ops/distributed
check_npm_member domains/sdk @hops-ops/distributed-domain-sdk

# crates.io refuses a crate over 10 MiB and a version it has had before, even a
# yanked one. It says so only after the crates before that one are published, and
# a dry run lets both pass.
if ! rehearsal=$(cargo publish --workspace --locked --dry-run --no-verify 2>&1); then
  echo "$rehearsal" >&2
  exit 1
fi
if grep "already exists on crates.io" <<< "$rehearsal" >&2; then
  echo "$tag was used before: release the next version instead" >&2
  exit 1
fi
packed="$(cargo metadata --locked --no-deps --format-version 1 | jq -r .target_directory)/package"
crate=$(find "$packed" -name "distributed-${tag#v}.crate")
[[ -n "$crate" ]] || { echo "No packed crate of $tag in $packed" >&2; exit 1; }
large=$(find "$packed" -name "*-${tag#v}.crate" -size +10485760c -exec ls -l {} +)
if [[ -n "$large" ]]; then
  echo "Too large for crates.io, which takes 10485760 bytes. Exclude files in its Cargo.toml:" >&2
  echo "$large" >&2
  exit 1
fi
