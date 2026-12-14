# 05: The chart as known at a simulated instant

Type: task
Status: resolved
Claimed by: cw05-a
Blocked by: none

**Why.** `Chart.readModel(now)` in `clinical-workspace/src/chart.ts` (line 431) passes no time bound to `CHART_JSON`: `now` only stamps `model.now` and caps `missingSpans`. While the live service clock only advances and refuses future care times, the leak stays latent; as soon as a replay scrubber, an offline evaluation harness, or a clinical agent asks for the chart at an earlier instant `t`, `readModel(t)` leaks future entries, future amendments, future device readings and statements, and future run-end metadata in `tree(model)` (`clinical-workspace/src/tree.ts`, line 215).

To preserve causal evaluation and avoid MIMIC's `charttime`-versus-`storetime` hindsight leak, the cut at `t` must rest strictly on documentation and arrival timestamps (`charted_ns`, `available_ns`, `arrived_ns`), never on retrospective `care_ns` or `collected_ns`.

- [x] Parameterize `readModel(now)`'s query by `$1 = now` (`bigint` nanoseconds): select only entries with at least one `entry_version` where `charted_ns <= $1`, pick the highest `entry_version.number` satisfying `charted_ns <= $1` as current, and build `earlier` strictly from versions with `charted_ns <= $1`
- [x] Filter `device_message` vitals readings by `GREATEST((message->>'available')::bigint, arrived_ns) <= $1` and monitor statements by `GREATEST((message->>'at')::bigint, arrived_ns) <= $1`, recomputing `missingSpans` strictly over `[run.start, min(now, run.end)]`
- [x] Add an encounter-facing projection option to `tree(model, options)` in `clinical-workspace/src/tree.ts` that strips future `run.end` bounds and scenario-identifying headers from `index.txt` so an agent or learner reading at `t` receives zero hindsight cues
- [x] Tests on PGlite: writing a new entry at `20 s`, amending an `8 s` entry at `20 s`, and delivering a delayed device reading or statement at `15 s` leave `await chart.readModel(10_000_000_000n)` and its encounter `tree(...)` byte-identical before and after those later writes
- [x] `tools/verify.d/50-workspace.sh` passes clean

## Answer

Built in nightingale#297.
