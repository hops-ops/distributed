#!/usr/bin/env bash
# Run the production preflight with disposable manifests and no network.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/framework-release-members.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"
mkdir -p domains/sdk
cat > curl <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$1" == -fsS && "$6" == https://registry.npmjs.org/@hops-ops%2F* ]]
package="@hops-ops/${6##*%2F}"
echo "$package" >> lookups
if [[ "$package" == "@hops-ops/distributed-domain-sdk" ]]; then
  case "$REGISTRATION" in
    absent) exit 1 ;;
    malformed) echo '{'; exit 0 ;;
    empty) echo '{"name":"@hops-ops/distributed-domain-sdk","versions":{}}'; exit 0 ;;
    wrong) package="@other/sdk" ;;
  esac
  printf '{"name":"%s","dist-tags":{"bootstrap":"0.0.0-bootstrap.abc"},"versions":{"0.0.0-bootstrap.abc":{}}}\n' "$package"
else
  printf '{"name":"%s","dist-tags":{"latest":"5.3.1"},"versions":{"5.3.1":{}}}\n' "$package"
fi
MOCK
chmod +x curl
export PATH="$fixture:$PATH"
export REGISTRATION=present
unset RELEASE_DOMAINS
default=$(bash "$script")
test "$default" = $'packages=["distributed"]\nextensions=["distributed_game","distributed_leaderboard"]'
test "$(cat lookups)" = '@hops-ops/distributed'
test "$(RELEASE_DOMAINS=false bash "$script")" = "$default"

refuse() {
  if bash "$script" >matrix 2>diagnostic; then
    echo "Unexpected release approval for $1" >&2
    exit 1
  fi
  test ! -s matrix
  grep -Fq "$1" diagnostic
}
export RELEASE_DOMAINS=invalid
refuse 'Expected RELEASE_DOMAIN_SUPPORT'
export RELEASE_DOMAINS=true
echo '{"license":"UNLICENSED"}' > domains/sdk/package.json
refuse 'redistribution terms'
echo '{"license":"MIT"}' > domains/sdk/package.json
REGISTRATION=absent refuse 'Unable to verify'
REGISTRATION=malformed refuse 'Unable to verify'
REGISTRATION=empty refuse 'Unable to verify'
REGISTRATION=wrong refuse 'unexpected name'
: > lookups
enabled=$(bash "$script")
test "$enabled" = $'packages=["distributed","distributed-domain-sdk"]\nextensions=["distributed_game","distributed_leaderboard","domains/support/rust"]'
test "$(cat lookups)" = $'@hops-ops/distributed\n@hops-ops/distributed-domain-sdk'
