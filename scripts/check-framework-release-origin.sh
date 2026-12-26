#!/usr/bin/env bash
# VNext tags either a main commit or a generated version-stamping child.
set -euo pipefail

tag="${1:?expected a framework release tag}"
main_ref="${2:?expected the main branch ref}"
if [[ ! "$tag" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  echo "Expected a vX.Y.Z release tag, got $tag" >&2
  exit 1
fi
cd "$(git rev-parse --show-toplevel)"
commit=$(git rev-parse --verify "refs/tags/$tag^{commit}")
main=$(git rev-parse --verify --end-of-options "$main_ref^{commit}")
if git merge-base --is-ancestor "$commit" "$main"; then
  exit 0
fi

read -r -a parents <<< "$(git show -s --format=%P "$commit")"
if [[ ${#parents[@]} -ne 1 ]] || ! git merge-base --is-ancestor "${parents[0]}" "$main"; then
  echo "Release tag must be on main or have a single parent on main" >&2
  exit 1
fi
parent=${parents[0]}

# VNext updates the workspace version and its published path dependencies,
# regenerates Cargo.lock, and writes release notes. It must not add source
# or workflow changes to the tag-only commit.
if ! git diff --quiet "$parent" "$commit" -- . \
  ':(exclude)Cargo.toml' ':(exclude)Cargo.lock' ':(exclude)CHANGELOG.md'; then
  echo "Release tag contains changes outside version-stamping files" >&2
  exit 1
fi
if ! diff -q \
  <(git show "$parent:Cargo.toml" | sed -E "s/^version = \"[0-9]+\.[0-9]+\.[0-9]+\"$/version = \"${tag#v}\"/") \
  <(git show "$commit:Cargo.toml") >/dev/null; then
  echo "Release manifest differs from the expected version stamp" >&2
  exit 1
fi
