#!/usr/bin/env bash
# Run the production preflight with disposable manifests and no network.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/framework-release-members.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"
mkdir -p domains/sdk
cat > npm <<'MOCK'
#!/usr/bin/env bash
set -eu
[[ "$1" == view && "$3" == name && "$4" == --registry=https://registry.npmjs.org ]]
echo "$2" >> lookups
if [[ "$2" == "@hops-ops/distributed-domain-sdk" ]]; then
  case "$REGISTRATION" in
    absent) exit 1 ;;
    wrong) echo "@other/sdk"; exit 0 ;;
  esac
fi
echo "$2"
MOCK
chmod +x npm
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
REGISTRATION=wrong refuse 'unexpected name'
: > lookups
enabled=$(bash "$script")
test "$enabled" = $'packages=["distributed","distributed-domain-sdk"]\nextensions=["distributed_game","distributed_leaderboard","domains/support/rust"]'
test "$(cat lookups)" = $'@hops-ops/distributed\n@hops-ops/distributed-domain-sdk'
