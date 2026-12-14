# 19: Slice inference, challenge headroom, and pace-1 latency pilot

Type: prototype
Status: open
Blocked by: `.scratch/clinical-workspace/issues/05-the-chart-as-known-at-a-simulated-instant.md`

**Question:** On the four-system slice, can an inference model reading only causal `as_of(t)` observations and chart entries recover the patient's functional challenge headroom (`C`) across hidden `300 s` start histories (`H`) with calibrated error above the teacher's two-step-cap floor, rank informative passive checks and posture maneuvers ahead of a random rule, and meet live pace-1 latency bars on `ryzen` without touching any workspace crate?

This pilot exercises the end-to-end `Belief` seam (`ng.yin-yang/1`), checkpoint continuation sidecar, `2x2` attribution harness, and RTX 4060 Ti CUDA pipeline on the fast slice assembly while the whole body completes [body tickets 13 to 17](../../body/map.md).

## Scope and frozen rules

1. **What is withheld (`H` on the slice).** One known slice packet with drawn `300 s` start histories (`[0, t_0)` posture and intake prefixes, sized from [ticket 04](04-teacher-audit.md)'s measured `631 s` leg-interstitium memory) withheld from the `as_of(t)` chart and monitor snapshot. Per the developer reviewer's ruling under [ticket 04](04-teacher-audit.md) Acceptance Box 3, the slice pilot's posture set is scoped to `{flat, sit, tilt, stand}` (all verified green in the `bd5f6a3b` rerun with `0.616638` pressure-fall floor and `tau = 630.957 s`), leaving instantaneous `head-down -> stand/sit` jumps parked in [native-contract 112](../../native-contract/issues/112-right-atrium-empties-on-head-down-to-stand-jump.md). The posterior is formed over current reduced dynamic state and memories $z_t$ (the Markov summary of `H`).
2. **Checkpoint continuation sidecar.** Extend `gp-driver` checkpoint branching with a host-side sidecar recording `Capture`'s cumulative integrals and `beat_edge` (`tools/generative-physiology/driver/src/capture.rs`, line 463) plus `ObserverCheckpoint`, proving that resumed paired branches match fresh runs bit-for-bit on `edges.npy` and `beats.npy` as well as seals.
3. **Headroom target (`C` primary, `S` attribution, `T` parked) and numerical floor.**
   - Score functional headroom $C_t$ as the engine's paired-branch response vector over `300 s` (`4` stand response features in observable units) from the true checkpoint at $t$.
   - Compute evaluation labels $C_t$ at two solver step caps ($h$ and $h/2$); treat $|C_t(h) - C_t(h/2)|$ as the label's numerical floor and claim no calibration or ranking distinction finer than that floor.
   - Report internal effector and pool margins ($S_t$) beside $C_t$ as an unscored attribution and calibration diagnostic; park failure-threshold distance ($T$) until clinical thresholds enter `data/`.
4. **2x2 attribution matrix and `L14` retrieval baseline.**
   - Cross `{Precomputed Library Retrieval / Particle Filter, Learned Amortized Encoder}` with `{Engine Checkpoint Branches, Decoupled fp64 Stoichiometric Rate Kernel}` (`4` rows), holding out both novel start-history mixtures and off-grid challenge timings where cached lookup cannot interpolate cleanly.
   - Test a closed-loop scripted rule that dispatches the top-ranked `diagnostic_maneuver` through the boundary port against a random-maneuver baseline, keeping `passive_observation` and `diagnostic_maneuver` explicitly tagged in `ng.yin-yang/1` `gain` entries.
5. **Hardware smoke and pace-1 latency bars.**
   - Step-zero CUDA `bf16` training and pinned inference smoke passed on `ryzen` (RTX 4060 Ti, 8 GB: combined `Yin` encoder + CFM `p95 = 36.36 ms`, peak `0.727 GiB` VRAM `<= 6.0 GiB`). Because PyTorch CPU/CUDA `fp64` RK4 (`64 x 3,000` steps) took `2.78–3.30 s` (`> 2.0 s`) with `batch=1 != batch=64`, export only the compact `fp64` stoichiometric RK4 stepper into `gp-driver` alongside `beelink` CPU determinism checks.
   - Measure against live pace-1 bars (`<= 250 ms` p95 belief + EIG update; `<= 2.0 s` p95 64-particle `300 s` `fp64` cone) and enforce bit-for-bit per-particle batch parity (`rollout(p[i], batch=1) == rollout(p, batch=64)[i]`).

- [x] [Ticket 04](04-teacher-audit.md)'s slice audit rerun passes all `{flat, sit, tilt, stand}` runs and informativeness bars at `bd5f6a3b` (`0.616638` pressure-fall floor, `tau = 630.957 s`), and developer reviewer ruling scopes this pilot to `{flat, sit, tilt, stand}` while [native-contract 112](../../native-contract/issues/112-right-atrium-empties-on-head-down-to-stand-jump.md) is parked
- [ ] `gp-driver` checkpoint continuation sidecar proves byte-identical `edges.npy`, `beats.npy`, and seal logs between branched and fresh paired runs
- [ ] `ng.yin-yang/1` Draft-07 JSON schema (`ask`, `belief`, `readout`, `refusal`, with `action_kind: passive_observation | diagnostic_maneuver` on `gain`) validated in `selftest.py` with `L1`, `L3`, `L4`, `L5`, `L10`, and `L11` checks
- [ ] Frozen slice pilot runs all 4 rows of the `2x2` matrix plus the closed-loop scripted-maneuver family, reporting SBC, TARP, two-step-cap floor margins, and `ryzen` / `beelink` p95 latencies
