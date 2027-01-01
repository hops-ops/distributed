#!/bin/sh
# wait, then say how the campaigns go
W=/Users/patrickleet/dev/hops-ops/hops/distributed/.claude/worktrees/agent-a8752c3d46d915765; cd $W
touch target/.progress; sleep ${1:-175}
python3 target/totals2.py | grep seeds | grep all; grep -hE "^seed.*(FAILS|could not)" target/campaign/*.log target/again/*release.log | grep -vE "13879(49|56|73|84|90|91) FAILS" | cut -c1-120; grep -h " holds" target/again/*release.log | cut -c1-60; uptime
