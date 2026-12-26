#!/usr/bin/env bash
# Prepare the one-time npm registration archive. No tags, uploads or credentials.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
revision=$(git rev-parse HEAD)
version="0.0.0-bootstrap.$revision"
output=$(mktemp -d "${TMPDIR:-/tmp}/distributed-sdk.XXXXXXXX")
source_dir="$output/source"
trap 'rm -rf "$source_dir"' EXIT
mkdir "$source_dir"
git archive "$revision" domains/sdk js/ui/src | tar -xf - -C "$source_dir"
cd "$source_dir/domains/sdk"
npm ci --no-audit --no-fund
npm version "$version" --no-git-tag-version
npm run quality
npm pack --pack-destination "$output"
cd "$output"
archive="hops-ops-distributed-domain-sdk-$version.tgz"
tar -xzOf "$archive" package/package.json |
  jq -e --arg version "$version" '
    .name == "@hops-ops/distributed-domain-sdk" and
    .version == $version and .private != true and
    .repository.url == "git+https://github.com/hops-ops/distributed.git" and
    .repository.directory == "domains/sdk"' >/dev/null
shasum -a 256 "$archive" > SHA256SUMS
echo "Registration rehearsal from $revision in $output"
cat SHA256SUMS
tar -xzOf "$archive" package/package.json |
  jq -e '.license | type == "string" and length > 0 and . != "UNLICENSED"' >/dev/null || {
    echo "Rehearsal only. The SDK license still requires maintainer approval." >&2
    exit 1
  }
