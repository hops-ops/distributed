#!/usr/bin/env bash
# Keep npm and Rust domain prerequisites on the same framework release.
# Print the matrix only after every selected package passes preflight.
set -euo pipefail

packages='["distributed"]'
extensions='["distributed_game","distributed_leaderboard"]'
case "${RELEASE_DOMAINS:-}" in
  ""|false) ;;
  true)
    jq -e '.license | type == "string" and length > 0 and . != "UNLICENSED"' domains/sdk/package.json >/dev/null || {
      echo "Confirm domain SDK redistribution terms before enabling RELEASE_DOMAIN_SUPPORT" >&2
      exit 1
    }
    packages='["distributed","distributed-domain-sdk"]'
    extensions='["distributed_game","distributed_leaderboard","domains/support/rust"]'
    ;;
  *) echo "Expected RELEASE_DOMAIN_SUPPORT to be true, false or unset" >&2; exit 1 ;;
esac
for name in $(jq -r '.[]' <<< "$packages"); do
  package="@hops-ops/$name"
  # Registration may have only a bootstrap tag. A bare npm view resolves latest.
  registered=$(curl -fsS --max-time 30 --retry 2 "https://registry.npmjs.org/@hops-ops%2F$name" |
    jq -er 'select(.versions | type == "object" and length > 0) | .name | strings') || {
    echo "Unable to verify $package on npm. Check registration before tagging." >&2
    exit 1
  }
  if [[ "$registered" != "$package" ]]; then
    echo "Registry returned an unexpected name for $package" >&2
    exit 1
  fi
done
echo "packages=$packages"
echo "extensions=$extensions"
