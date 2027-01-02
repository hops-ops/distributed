#!/usr/bin/env bash
# The workerd version this repository is tested against lives in
# `.workerd-version` at the repository root. Every Makefile, run.sh and CI job
# that starts workerd reads it through this script.
#
#   scripts/workerd.sh version        print the pinned version
#   scripts/workerd.sh check [BIN]    verify BIN (default: $WORKERD_BIN, else
#                                     `workerd` on PATH) matches the pin; print
#                                     its absolute path
#   scripts/workerd.sh install        npm-install exactly the pinned version
#                                     into $WORKERD_INSTALL_DIR (default
#                                     ~/.local; binary at <dir>/bin/workerd)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PINNED="$(tr -d '[:space:]' < "$ROOT/.workerd-version")"
INSTALL_HINT="scripts/workerd.sh install"

case "${1:-}" in
version)
	echo "$PINNED"
	;;
check)
	bin="${2:-${WORKERD_BIN:-}}"
	[[ -n "$bin" ]] || bin="$(command -v workerd || true)"
	if [[ -z "$bin" ]] || ! command -v "$bin" >/dev/null 2>&1; then
		echo "workerd not found: set WORKERD_BIN to a workerd $PINNED binary" >&2
		echo "  install: $INSTALL_HINT" >&2
		exit 1
	fi
	bin="$(command -v "$bin")"
	# npm package 1.YYYYMMDD.N; `workerd --version` prints `workerd YYYY-MM-DD`.
	ymd="${PINNED#1.}"
	ymd="${ymd%%.*}"
	want="${ymd:0:4}-${ymd:4:2}-${ymd:6:2}"
	version="$("$bin" --version 2>/dev/null | sed -n 's/^workerd \([0-9][0-9-]*\).*/\1/p' | head -1)"
	if [[ "$version" != "$want" && "$version" != "$PINNED" ]]; then
		echo "$bin is workerd ${version:-(unknown version)}; this repository needs workerd $PINNED ($want)" >&2
		echo "  upgrade: $INSTALL_HINT" >&2
		exit 1
	fi
	echo "$bin"
	;;
install)
	command -v npm >/dev/null || { echo "npm is required to install workerd $PINNED" >&2; exit 1; }
	dir="${WORKERD_INSTALL_DIR:-$HOME/.local}"
	mkdir -p "$dir"
	npm install --prefix "$dir" --no-audit --no-fund "workerd@$PINNED"
	"$dir/node_modules/.bin/workerd" --version
	;;
*)
	echo "usage: scripts/workerd.sh version|check [BIN]|install" >&2
	exit 1
	;;
esac
