#!/bin/sh
# until.sh <file> <lines>: wait until the file has more lines, for 165 seconds at most
n=0
while [ "$(wc -l < "$1")" -le "$2" ] && [ $n -lt 165 ]; do sleep 1; n=$((n + 1)); done
tail -2 "$1" | cut -c1-120; wc -l < "$1"; date +%H:%M
