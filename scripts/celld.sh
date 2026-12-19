#!/usr/bin/env bash
# The one celld version this repository is tested against lives in
# `.celld-version` at the repository root. Every Makefile, run.sh and CI job
# reads it through this script. `.celld-sha256` holds the SHA-256 of that
# version's release files; update both together.
#
#   scripts/celld.sh version        print the pinned version (e.g. 0.6.2)
#   scripts/celld.sh check [BIN]    verify BIN (default: $CELLD_BIN, else
#                                   `celld` on PATH) is the pinned version or
#                                   newer; print its absolute path
#   scripts/celld.sh install        download exactly the pinned version from
#                                   its GitHub release, verify its checksum
#                                   and put it in $CELLD_INSTALL_DIR (default
#                                   ~/.local/bin; overwrites that binary)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PINNED="$(tr -d '[:space:]' < "$ROOT/.celld-version")"
INSTALL_HINT="scripts/celld.sh install"

case "${1:-}" in
version)
	echo "$PINNED"
	;;
check)
	bin="${2:-${CELLD_BIN:-}}"
	[[ -n "$bin" ]] || bin="$(command -v celld || true)"
	if [[ -z "$bin" ]] || ! command -v "$bin" >/dev/null 2>&1; then
		echo "celld not found: set CELLD_BIN to a celld $PINNED binary" >&2
		echo "  install: $INSTALL_HINT" >&2
		echo "  (or install elsewhere and point CELLD_BIN at it)" >&2
		exit 1
	fi
	bin="$(command -v "$bin")"
	version="$("$bin" --version 2>/dev/null | sed -n 's/^celld \([0-9][0-9.]*\).*/\1/p' | head -1)"
	if [[ -z "$version" ]] || [[ "$(printf '%s\n%s\n' "$PINNED" "$version" | sort -V | head -1)" != "$PINNED" ]]; then
		echo "$bin is celld ${version:-(unknown version)}; this repository needs celld $PINNED" >&2
		echo "  upgrade: $INSTALL_HINT" >&2
		echo "  or keep the old binary and set CELLD_BIN=/path/to/celld-$PINNED" >&2
		exit 1
	fi
	echo "$bin"
	;;
install)
	case "$(uname -s)-$(uname -m)" in
	Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
	Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-gnu ;;
	Darwin-arm64) target=aarch64-apple-darwin ;;
	*)
		echo "celld $PINNED has no release for $(uname -s) $(uname -m)" >&2
		exit 1
		;;
	esac
	asset="celld-$target.gz"
	expected="$(awk -v a="$asset" '$2 == a { print $1 }' "$ROOT/.celld-sha256")"
	if [[ -z "$expected" ]]; then
		echo ".celld-sha256 has no checksum for $asset" >&2
		exit 1
	fi
	dir="${CELLD_INSTALL_DIR:-$HOME/.local/bin}"
	tmp="$(mktemp -d)"
	trap 'rm -rf "$tmp"' EXIT
	curl -fsSL --retry 3 -o "$tmp/$asset" \
		"https://github.com/denoland/celld/releases/download/v$PINNED/$asset"
	if command -v sha256sum >/dev/null 2>&1; then
		actual="$(sha256sum "$tmp/$asset" | cut -d' ' -f1)"
	else
		actual="$(shasum -a 256 "$tmp/$asset" | cut -d' ' -f1)"
	fi
	if [[ "$actual" != "$expected" ]]; then
		echo "$asset: checksum $actual, expected $expected" >&2
		exit 1
	fi
	gunzip "$tmp/$asset"
	chmod +x "$tmp/celld-$target"
	mkdir -p "$dir"
	mv "$tmp/celld-$target" "$dir/celld"
	"$dir/celld" --version
	;;
*)
	sed -n '2,14p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2
	exit 2
	;;
esac
