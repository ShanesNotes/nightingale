#!/usr/bin/env bash
# monitor.tla is the TLA+ model of the bedside monitor's link, monitor-view.ts names its states and arrows,
# and monitor.mmd is the chart TLC's state graph gives. Needs Node 22.18 or later and the pstack statechart
# skill's scripts/statechart command, which runs TLC (installed with mise on its first run). REPORTS, when
# set, keeps the TLC report there:
#   STATECHART=<skill dir>/scripts/statechart bash docs/statecharts/regenerate.sh
set -euo pipefail
cd "$(dirname "$0")"
: "${STATECHART:?set STATECHART to scripts/statechart in the statechart skill}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if "$STATECHART" monitor.tla --config monitor.cfg --view monitor-view.ts --out "$work/monitor" > /dev/null; then
  status=holds
else
  status=breaks
fi
if [[ -n ${REPORTS:-} ]]; then
  mkdir -p "$REPORTS"
  cp "$work/monitor/report.md" "$REPORTS/monitor.md"
fi

[[ $status == holds ]] || { echo "monitor: a rule breaks" >&2; exit 1; }
cp "$work/monitor/chart.mmd" monitor.mmd
echo "monitor: every rule holds"
