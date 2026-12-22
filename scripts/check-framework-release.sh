#!/usr/bin/env bash
# Read-only preflight, shared by the simulated version bump and real tag workflow.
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
