# 06: Time-scrubber debrief and labeled belief display

Type: task
Status: open
Blocked by: 05, `.scratch/generative-physiology/issues/19-slice-inference-and-headroom-pilot.md`

**Why.** Once `Chart.readModel(now)` holds strict `as_of(now)` causal isolation ([ticket 05](05-the-chart-as-known-at-a-simulated-instant.md)) and the slice pilot produces calibrated `ng.yin-yang/1` belief artifacts ([generative-physiology 19](../../generative-physiology/issues/19-slice-inference-and-headroom-pilot.md)), replay debrief and assisted-HUD experiments need a read-only view in `clinical-workspace/` that scrubs across simulated time `t` and displays a `Belief` without merging the four kinds of fact (`State`, `Observation`, `Chart`, and `Belief`; SRS rule 1 and `GLOSSARY.md`).

- [ ] Add an `as_of(t)` scrubber control for recorded replay / debrief that drives `readModel(t)` and the monitor strip to the same simulated instant `t`
- [ ] Render an optional, read-only `Belief` panel consuming `ng.yin-yang/1` JSON (`belief`, `readout`, `refusal`) that displays the artifact's provenance badge (`untested`, `approximate`, or `validated`), functional challenge-response (`C`) headroom cones, unscored controller-margin (`S`) attribution, and ranked next checks split between `passive_observation` and `diagnostic_maneuver`
- [ ] Keep `Belief` strictly read-only and visually distinct from bedside `Observation` channels, clinician `Chart` entries, and debrief-only engine `State` overlays; live learner or agent exposure during an active encounter stays behind [generative-physiology 16](../../generative-physiology/issues/16-architecture-foundations.md) section 10, human gate 6
- [ ] Verify headless UI and text-tree separation with `tools/verify.d/50-workspace.sh` and the `verify-clinical-workspace` skill
