# 112: The slice's right atrium empties after an instantaneous head-down to stand or sit jump

Spec: `crates/ng-cardiovascular/src/walls.rs` (`Walls::stressed`), `crates/ng-cardiovascular/src/valves.rs`, `tools/generative-physiology/spec/audit-v1.txt`, and [native-contract 42](42-veins-collapse-branch.md)

Type: research

Status: open

Blocked by: none

Blocks: [generative-physiology 04](../../generative-physiology/issues/04-teacher-audit.md)

**Seat Freeze Rule `M`:** [native-contract 110](110-stalled-stage-rebuilds-before-accepting-above-defect-limit.md) and [native-contract 100](100-the-body-moves-after-admission-what-moves-and-why.md) are resolved. The whole-body salt drift they did not settle is [body 17](../../body/issues/17-volume-hormones.md)'s and [body 30](../../body/issues/30-step-plans-on-the-whole-body.md)'s.

**Question:** Why does `amount/right atrium/Lumen/Water` drain to empty ~1.8 to 2.1 s after an instantaneous transition from `head-down` (`trunk -0.2`, `legs horizontal`) to `stand` (`trunk 1.0`, `legs standing`) or `sit` (`trunk 1.0`, `legs seated`), and how does that split between chamber wall collapse vs. instantaneous `+1.2` posture step jumps?

[Generative ticket 04](../../generative-physiology/issues/04-teacher-audit.md)'s teacher audit reran on `beelink` from `bd5f6a3bbeffcbe90430ab8e2c7ba1403b1189b2` (with [native-contract 42](42-veins-collapse-branch.md) landed). `B1` to `B6` now survive the entire `head-down` interval (`480 s -> 510 s` on `B1`/`B2`/`B4`/`B5`/`B6`, `480 s -> 540 s` on `B3`) with leg-vein water holding near `380.2 mL` before the jump and `450–458 mL` at the fault, proving ticket 42 resolved [native-contract 33](33-leg-veins-empty-head-down.md). All six runs then fault `1.77–2.13 s` after the instantaneous `head-down -> stand/sit` step jump with `NoAdmissibleStep` and `TrialDomain { source: SourceId { index: 250 } }`:

| Run | Post-`head-down` jump | Fault at (s) | Accepted steps | Last edge `right atrium` water (mL) | Last edge `leg veins` water (mL) | Last edge `central veins` water (mL) |
|---|---|---|---|---|---|---|
| `B1` (`B4`, `B5`, `B6`) | `stand` at `510 s` | `512.125` (`512.124831`) | `108,379` | `0.000887` (was `50.2427` at `509.726 s`) | `458.0053` | `262.8244` |
| `B2` | `sit` at `510 s` | `512.090` (`512.090157`) | `108,367` | `0.003179` | `450.7175` | `259.6970` |
| `B3` | `stand` at `540 s` | `541.770` (`541.769667`) | `113,682` | `0.001285` | `451.5297` | `245.8110` |

Two diagnostic dimensions should be separated cleanly once this ticket is unparked:

1. **Heart chambers vs. veins below `V_u` (`cv.collapse-share`).** [Native-contract 42](42-veins-collapse-branch.md) marked `Veins` (`leg veins`, `splanchnic veins`, `central veins`) with `cv.collapse-share = 0.05`. Cardiac chambers (`right atrium`) keep `cv.collapse-share = 0`, leaving the stressed-volume floor flat at zero below `V_u`, so rapid venous return withdrawal on sudden upright pooling drains the right atrium until upwind flow transfer divides by zero water (`TrialDomain { source: SourceId { index: 250 } }`).
2. **Instantaneous step jump vs. ramped transition.** `tools/generative-physiology/spec/audit-v1.txt` transitions `B1`–`B6` into `stand`/`sit` at `510 s` (`540 s` in `B3`) as an instantaneous `+1.2` trunk-sine step (`-0.2 -> 1.0` in `0 s`), whereas `B1`'s earlier `420–430 s` `sit` transition is a `10 s` ramp (`21` events). Comparing a ramped `head-down -> stand/sit` transition against chamber wall behavior will establish whether the drain is an unphysiological instantaneous jump artifact, a missing atrial collapse/floor law, or both.

- [ ] Trace `right atrium` pressure, stressed volume, venous return inflows, tricuspid outflow, and gravity heads across `[509 s, fault]` on `B1`/`B2`/`B3` and against a `10 s` ramped `head-down -> stand` transition
- [ ] Determine whether clinical literature supports a sub-`V_u` collapse/suction stiffness floor for cardiac chambers vs. keeping `audit-v1.txt` / Stage-1 posture maneuvers ramped or bounded in instantaneous $\Delta\sin\theta$
- [ ] Verify that whichever fix or maneuver bound is chosen resolves `B1`–`B6` cleanly without perturbing existing whole-body admissions or salt-drift closure
