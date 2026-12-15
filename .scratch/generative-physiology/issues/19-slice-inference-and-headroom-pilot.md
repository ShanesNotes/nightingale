# 19: Slice inference, challenge headroom, and pace-1 latency pilot

Type: prototype
Status: resolved
Blocked by: `.scratch/clinical-workspace/issues/05-the-chart-as-known-at-a-simulated-instant.md`

**Question:** On the four-system slice, can an inference model reading only causal `as_of(t)` observations and chart entries recover the patient's functional challenge headroom (`C`) across hidden `300 s` start histories (`H`) with calibrated error above the teacher's two-step-cap floor, rank informative passive checks and posture maneuvers ahead of a random rule, and meet live pace-1 latency bars on `ryzen` without touching any workspace crate?

This pilot exercises the end-to-end `Belief` seam (`ng.belief/1`), checkpoint continuation sidecar, `2x2` attribution harness, and RTX 4060 Ti CUDA pipeline on the fast slice assembly while the whole body completes [body tickets 13 to 17](../../body/map.md).

## Scope and frozen rules

1. **What is withheld (`H` on the slice).** One known slice packet with drawn `300 s` start histories (`[0, t_0)` posture and intake prefixes, sized from [ticket 04](04-teacher-audit.md)'s measured `631 s` leg-interstitium memory) withheld from the `as_of(t)` chart and monitor snapshot. Per the developer reviewer's ruling under [ticket 04](04-teacher-audit.md) Acceptance Box 3, the slice pilot's posture set is scoped to `{flat, sit, tilt, stand}` (all verified green in the `bd5f6a3b` rerun with `0.616638` pressure-fall floor and `tau = 630.957 s`), leaving instantaneous `head-down -> stand/sit` jumps parked in [native-contract 112](../../native-contract/issues/112-right-atrium-empties-on-head-down-to-stand-jump.md). The posterior is formed over current reduced dynamic state and memories $z_t$ (the Markov summary of `H`).
2. **Checkpoint continuation sidecar.** Extend `gp-driver` checkpoint branching with a host-side sidecar recording `Capture`'s cumulative integrals and `beat_edge` (`tools/generative-physiology/driver/src/capture.rs`, line 463) plus `ObserverCheckpoint`, proving that resumed paired branches match fresh runs bit-for-bit on `edges.npy` and `beats.npy` as well as seals.
3. **Headroom target (`C` primary, `S` attribution, `T` parked) and numerical floor.**
   - Score functional headroom $C_t$ as the engine's paired-branch response vector over `300 s` (`4` stand response features in observable units) from the true checkpoint at $t$.
   - Compute evaluation labels $C_t$ at two solver step caps ($h$ and $h/2$); treat $|C_t(h) - C_t(h/2)|$ as the label's numerical floor and claim no calibration or ranking distinction finer than that floor.
   - Report internal effector and pool margins ($S_t$) beside $C_t$ as an unscored attribution and calibration diagnostic; park failure-threshold distance ($T$) until clinical thresholds enter `data/`.
4. **2x2 attribution matrix and `L14` retrieval baseline.**
   - Cross `{Precomputed Library Retrieval / Particle Filter, Learned Amortized Encoder}` with `{Engine Checkpoint Branches, Decoupled fp64 Stoichiometric Rate Kernel}` (`4` rows), holding out both novel start-history mixtures and off-grid challenge timings where cached lookup cannot interpolate cleanly.
   - Test a closed-loop scripted rule that dispatches the top-ranked `diagnostic_maneuver` through the boundary port against a random-maneuver baseline, keeping `passive_observation` and `diagnostic_maneuver` explicitly tagged in `ng.belief/1` `gain` entries.
5. **Hardware smoke and pace-1 latency bars.**
   - Step-zero CUDA `bf16` training and pinned inference smoke passed on `ryzen` (RTX 4060 Ti, 8 GB: combined `Belief` encoder + CFM `p95 = 36.36 ms`, peak `0.727 GiB` VRAM `<= 6.0 GiB`). Because PyTorch CPU/CUDA `fp64` RK4 (`64 x 3,000` steps) took `2.78–3.30 s` (`> 2.0 s`) with `batch=1 != batch=64`, export only the compact `fp64` stoichiometric RK4 stepper into `gp-driver` alongside `beelink` CPU determinism checks.
   - Measure against live pace-1 bars (`<= 250 ms` p95 belief + EIG update; `<= 2.0 s` p95 64-particle `300 s` `fp64` cone) and enforce bit-for-bit per-particle batch parity (`rollout(p[i], batch=1) == rollout(p, batch=64)[i]`).

- [x] [Ticket 04](04-teacher-audit.md)'s slice audit rerun passes all `{flat, sit, tilt, stand}` runs and informativeness bars at `bd5f6a3b` (`0.616638` pressure-fall floor, `tau = 630.957 s`), and developer reviewer ruling scopes this pilot to `{flat, sit, tilt, stand}` while [native-contract 112](../../native-contract/issues/112-right-atrium-empties-on-head-down-to-stand-jump.md) is parked
- [x] `gp-driver` checkpoint continuation sidecar proves byte-identical `edges.npy`, `beats.npy`, and seal logs between branched and fresh paired runs (`nightingale#298`)
- [x] `ng.belief/1` Draft-07 JSON schema (`ask`, `belief`, `readout`, `refusal`, with `action_kind: passive_observation | diagnostic_maneuver` on `gain`) validated in `selftest.py` with `L1`, `L3`, `L4`, `L5`, `L10`, and `L11` checks (`nightingale#298`, expanded for full pilot messages)
- [x] Frozen slice pilot runs all 4 rows of the `2x2` matrix plus the closed-loop scripted-maneuver family, reporting SBC, TARP, two-step-cap floor margins, and `ryzen` / `beelink` p95 latencies

## Answer

With [clinical-workspace 05](../../clinical-workspace/issues/05-the-chart-as-known-at-a-simulated-instant.md) (`nightingale#297`) and the slice pilot (`nightingale#299`, `67e37419`) merged, all 32 `{flat, sit, tilt, stand}` histories (`20 train`, `6 heldout_novel_history`, `6 heldout_offgrid_timing`) ran with zero faults on `gp-driver` (`cap-ms 10`, plus `cap-ms 5` on all 12 held-out histories for two-step-cap floor $|C_t(h) - C_t(h/2)|$). Raw captures and trained artifacts live outside git under `/home/ark/lanes/logs/ng-generative-physiology/gp19-pilot/`.

- **Inputs & verification artifacts:**
  - `dataset.json` (`1,210,442` bytes): sha256 `e9d44b9ea42600b12ef052172857ed33fbae267ebb4b447ebe385ed045f5adad`
  - `trained_artifact.json`: sha256 `dac09ceeab582a92980d3cba438625ba33405e1f8eb9e68ed44cbf69a249a9ae`
  - `pilot_report.json`: sha256 `7c14d1fd21a705f817fdba43be5da3a039e0ab02ceb3b37f84f6becb0f2bd262`
  - `L3` observation-seed bit-invariance kernel digest: `f24a02d771f617b32698e3e09dabe31450130ffda75f17b7635cfb6fdd67730d`
  - `ng.belief/1` validation: `36/36` held-out messages (`ask`, `belief`, `readout`, with raw un-clamped particle support diagnostics and train-calibrated live belief floors) and `artifact_manifest` (`claim_level: direction_only`, noting independent outside physiological checks remain an unmet prerequisite beyond synthetic teacher calibration).
  - Ablation note: Rows 3 and 4 operate as pool-initialized RK4 ablations (`m_300 = 0` prior to the `5 s` control pre-step, carrying only the 6 physical slice water pools + conserved `rest_of_body` pool through unbroken `270 s` `fp64` `gp-driver rollout`).

### `2x2` attribution matrix, SBC, and TARP (`12` held-out histories, `64` particles)

| Row | `novel` MAE | `novel` RMSE | `offgrid` MAE | `offgrid` RMSE | All MAE | All RMSE | SBC KS (mean) | TARP `50%` / `90%` |
|---|---|---|---|---|---|---|---|---|
| 1. Retrieval x Engine Branch | `0.1669` | `0.4315` | `0.1903` | `0.3860` | `0.1786` | `0.4094` | `0.271-0.347` (`0.449-0.506`) | `50.0%` / `75.0%` |
| 2. Belief Flow x Direct | `0.2006` | `0.3904` | `0.3078` | `0.6176` | `0.2542` | `0.5167` | `0.155-0.379` (`0.459-0.692`) | `50.0%` / `75.0%` |
| 3. Retrieval x `fp64` RK4 | `0.1626` | `0.3324` | `0.6030` | `1.3295` | `0.3828` | `0.9690` | `0.242-0.301` (`0.499-0.573`) | `41.7%` / `91.7%` |
| 4. Belief Flow x `fp64` RK4 | `0.1586` | `0.3559` | `0.6187` | `1.3662` | `0.3887` | `0.9983` | `0.278-0.400` (`0.446-0.649`) | `41.7%` / `91.7%` |

### Two-step-cap floor margins (`all_heldout` MAE vs $|C_t(h) - C_t(h/2)|$)

- `rate_rise`: teacher signal-to-floor SNR `71.3x` (floor `0.0096` Hz); Row 1 MAE `0.0195` (`2.04x` floor), Row 2 `0.0407` (`4.27x`), Row 3 `0.0961` (`10.06x`), Row 4 `0.0952` (`9.97x`).
- `pressure_fall`: teacher signal-to-floor SNR `18.1x` (floor `0.3724` mmHg); Row 1 MAE `0.5864` (`1.57x` floor), Row 2 `0.4561` (`1.22x`), Row 3 `1.3166` (`3.54x`), Row 4 `1.2982` (`3.49x`; on `novel` split `1.73x` floor at `0.4900` mmHg).
- `late_rate`: teacher SNR `149.4x` (floor `0.0028` Hz); Row 1 `0.0083` (`2.94x`), Row 2 `0.0406` (`14.40x`), Row 3 `0.0180` (`6.38x`), Row 4 `0.0192` (`6.81x`).
- `late_pressure`: teacher SNR `26.2x` (floor `0.0531` mmHg); Row 1 `0.1002` (`1.89x`), Row 2 `0.4792` (`9.03x`), Row 3 `0.1005` (`1.89x`), Row 4 `0.1421` (`2.68x`).

### Unscored internal state (`S_t`) & closed-loop EIG

- Unscored `S_t` held-out MAE / RMSE (`Row 2` Belief): `leg_interstitium_water` `3.267 / 3.848` mL, `leg_veins_water` `4.461 / 10.293` mL, `central_veins_water` `0.722 / 1.687` mL, `sympathetic_traffic` `0.346 / 0.447`, `arterial_pressure` `0.693 / 1.647` mmHg.
- Closed-loop EIG vs baselines (`all_heldout` MAE / RMSE, shared case/action seeded measurements): `passive_observation` `0.2542 / 0.5167`, `random_maneuver` `0.2481 / 0.5155`, `eig_selected` `0.2486 / 0.5194` (both active diagnostic policies reduced MAE vs `passive_observation` at `N = 20` training cases; larger multi-posture libraries enter `GP 20`).

### Pace-1 hardware latency & numerical closure

- `ryzen` RTX 4060 Ti (`1,098,258` Belief params, `bf16` autocast / `fp32` master weights): peak VRAM `54.575 MiB` (`<= 6.0 GiB`), `p50` belief + EIG `59.890 ms`, `p95 = 64.997 ms` (`<= 250 ms`).
- `beelink` Rust `fp64` RK4 (`64` particles x `300 s`, `25` repeats): `p50 = 56.377 ms`, `p95 = 63.671 ms` (`<= 2,000 ms`), `batch_bit_parity: true`, `max_ledger_ratio: 0.0`, `total_halvings: 0`, `total_excursions: 0`.
