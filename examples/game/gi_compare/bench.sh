#!/usr/bin/env bash
# One-command benchmark for a machine with a real GPU, including a MacBook.
# Writes results/bench.json. Software adapters are recorded and labelled.
set -euo pipefail
cd "$(dirname "$0")"

if [[ ! -f web/pkg/gi_compare.js ]]; then
	./build.sh
fi

port="${GI_COMPARE_PORT:-8765}"
python3 -m http.server "$port" --directory web >/tmp/gi-compare-http.log 2>&1 &
server=$!
trap 'kill "$server"' EXIT
sleep 0.4

chrome="${GI_COMPARE_CHROME:-}"
if [[ -z "$chrome" ]]; then
	for candidate in google-chrome google-chrome-stable chromium chromium-browser "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"; do
		if command -v "$candidate" >/dev/null 2>&1 || [[ -x "$candidate" ]]; then
			chrome="$candidate"
			break
		fi
	done
fi
if [[ -z "$chrome" ]]; then
	echo "No Chrome/Chromium found. Set GI_COMPARE_CHROME." >&2
	exit 1
fi

node ./bench.mjs "http://127.0.0.1:${port}/" "$chrome" results/bench.json
echo "Wrote results/bench.json"
