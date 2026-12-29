#!/usr/bin/env bash
# Serve the comparison page. Build first with ./build.sh.
set -euo pipefail
cd "$(dirname "$0")/web"
port="${GI_COMPARE_PORT:-8765}"
echo "Open http://127.0.0.1:${port}/"
python3 -m http.server "$port"
