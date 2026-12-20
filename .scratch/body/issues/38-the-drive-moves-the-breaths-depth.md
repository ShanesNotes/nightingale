# 38: The drive moves the breath's depth as well as its rate

Type: task
Status: resolved
Blocked by: 11, ../../research/issues/23-how-the-drive-splits-into-rate-and-depth.md, ../../native-contract/issues/87-a-firing-sets-a-memory-to-a-kernels-value.md

**Why.** The developer reviewer ruled the standard: the body's breathing control moves the breath's depth and its rate together. So rate alone is a step. [Ticket 11](11-breathing-is-controlled.md) closes the gas loop on the breath's rate. Ruled at planning, a model default open to the developer reviewer: depth lands before [ticket 28](28-two-synthetic-days.md)'s 48-hour run, through [ticket 24](24-the-synthetic-day.md), which waits on this ticket.

**What to build:** The nervous card's drive scale moves the breath's depth as well as its rate, in the split [research 23](../../research/issues/23-how-the-drive-splits-into-rate-and-depth.md) cites, on the whole body. Ticket 11's parts stay as they are: 11b is the rate and 11c is sleep. [Native-contract 87](../../native-contract/issues/87-a-firing-sets-a-memory-to-a-kernels-value.md)'s form, a firing at each breath edge that sets the pump drive's peak from the drive scale so the breath's depth follows, is the first candidate for the build. Ticket 11's plan saw the drive scale on depth move the admitted rest, and both valve closings with it: if the build moves the rest, [native-contract 86](../../native-contract/issues/86-admission-reaches-a-moved-rest.md) is the fix.

The boxes, each with what shows it:

- [x] Tests: depth and rate each follow the drive in the split research 23 cites, on a fixture, at stated points of the drive scale
- [x] Run: on the fixture, a 10% rise in carbon dioxide production moves carbon dioxide's pressure by what the built loop's gain predicts, with depth and rate sharing the drive. The closed form comes from the forms, as 11b's does, and the PR prints 11b's figure beside it. No box here asks for a smaller change than rate alone gives: ticket 11 raised rate's gain to give the same loop, and the size of the whole loop is research 22's
- [x] Every link of the loop moves its reader the right way, each judged where ticket 11 judges it: on the body against the held run, and the central arm's sign on the fixture. Depth and rate are two links here, and each moves with the drive. On the body both runs are read over one span of time, each reading a mean over the whole breaths that end inside it, and the PR shows that two neighbouring spans do not flip a sign
- [x] A body with both gains zero keeps the drive scale at its rest's bits, so neither its rate nor its depth answers the gases. It has its own admission, as in ticket 11, and it is the held run the link box judges against
- [x] The certificate passes on the body under [native-contract 85](../../native-contract/issues/85-the-certificates-windows-end-on-breath-edges.md)'s windows between breath edges, and the body's trace is updated
- [x] Cost: unknowns and rows before and after, and user instructions a simulated second against [ticket 26](26-cost-budget.md)'s budget, on the body's bench at the PR's base and its head. Ticket 11's plan measured depth on a continuous path as adding 238.2 M instructions a simulated second against rate's 41.2 M, as native-contract 87 quotes it, because the path from the gases to the pump's pressure joins the solver's largest dense block. Native-contract 87's form is the first candidate for paying less. After ticket 11's three PRs about 32 M of the gas loop's share is left, by ticket 26's running total. If the prototype cannot bring depth inside the budget, the budget's owner records an exception with its reason in this ticket, under ticket 26's rule. Depth is not dropped
- [x] One body run of an hour, outside the suite, as evidence in the PR, with each breathing conserved quantity's amount kept at every breath edge as 11b's hour run keeps it. The PR says what the run shows: carbon dioxide's rise in each ten minutes, whether it has settled by the hour, and whether the drive scale swings
- [x] The pins that move, and why for each: the model hash, the packet, the admitted seal, the first second and the first minute, as each one moves
- [x] From [ticket 11](11-breathing-is-controlled.md): the lining's loss follows the controlled breath, its depth as well as its rate. Today the lining reads the alveolar ventilation the breath is fitted to, a packet parameter, so the loss stays at the fitted breath's when the controller moves the breath. Ticket 11's candidate was the drive's scale wired beside the mixing share on arrow 86, which a site law can read where it cannot read a body memory. 11b measured it as its own commit, kept out of its PR: with the drive scale beside the mixing share on arrow 86 and read by the lining's law, the head's 4,079.8 M rose to 4,279.1 M, +199.3 M at the same steps and solves, and the largest block grew from 651 to 659 rows, since the read joins eight rows to it, the same cause as 10d's first figure. The lining is also a rest law, so the held run's admission moved off the controlled run's. The loss needs a read that joins no block, which [native-contract 89](../../native-contract/issues/89-the-eliminations-order-inside-its-largest-block.md)'s order or a firing that sets a memory ([native-contract 87](../../native-contract/issues/87-a-firing-sets-a-memory-to-a-kernels-value.md)) may give (inferred). Once this ticket moves depth, a read of the rate alone would leave the loss off the breath, so the box sits here. The gas's water share at its vapour limit is not this box, and [ticket 12](12-heat-balance.md) owns holding it there, by its box from ticket 10: native-contract 89 records the gap and leaves the change to a later ticket
- [x] From [ticket 11](11-breathing-is-controlled.md): the sleep law takes its better-conditioned form, each arm's gain times `1 - L s`. It is exact awake, so the awake bits stay, and the sleeping pins move here once, with depth's. Today's form, the gain less the gain times `L s`, loses the share it keeps when `1 - L` is within rounding of zero. The sleep law's test below fails at main: with a central gain of `48 / f64::EPSILON` and a gain's fall of `1 - f64::EPSILON` the drive scale is 2.47365 at 3.01 s against its form's 2.10524, with 0.10247 allowed. The body's synthetic fall is 0.4, research 22 has cited none yet, and the failure is shown at the fall and gain the test states. The test passes after the change, and the asleep scale's bits are pinned then
- [x] From [native-contract 100](../../native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md): at the admitted drive, the tidal breath's net exchange of each gas over whole breaths, at the admitted composition, equals the exchange with the breath held at rest within a stated tolerance. That exchange includes a smoothed bulk flow. Measured so far, with the drive scale's mean at 1.03125 over the span and the composition moving inside it: from 5.006 to 300.761 s after admission the body exhales 69.105 carbon dioxide a second net, against 72.006 with the breath held at rest over its own span, 5.006 to 300.765 s (4.03% less), and takes up 95.151 oxygen against 96.002 (0.89% less). Every value is synthetic

The sleep law's test, from the break-it pass on nightingale#214, for `crates/ng-validate/tests/chemoreflex.rs`. It copies its setup from `awake_the_wake_drive_and_the_gains_fall_leave_every_bit_of_the_drive_scale`:

```rust
/// Item 2: "With the input at one, the rest falls by `W`, and each arm's gain falls by the share `L`.
/// Each holds on its own: with no deviation at either sensor the scale is `rest - W`, and with `W` at zero
/// each arm is `(1 - L)` times its awake value."
#[test]
fn sleep_keeps_the_stated_share_of_the_central_gain() -> Result<(), InitializationFailure> {
    let unit = Case {
        gains: [48.0 / f64::EPSILON, 0.0],
        steps: Steps {
            saturation: 0.01,
            acidity: 0.01,
            ..STILL
        },
        sleep: Sleeping {
            wake: 0.0,
            fall: 1.0 - f64::EPSILON,
            ..ASLEEP
        },
        ..SENSED
    };
    let core = ng_solver::Core::new(SECOND / 100);
    let samples = trace(unit, &core)?;
    let (_, after) = either_side(&samples, unit.opens);
    let expected = scale_form(unit, &after);
    let tolerance = core.resolution().scales().at(after.scale, 1.0) + 1e-12;
    assert!(
        (after.scale - expected).abs() <= tolerance,
        "at {} s the drive scale is {}, its form {expected}, tolerance {tolerance}",
        after.at,
        after.scale
    );
    Ok(())
}
```

**Non-goals:** sleep, which is 11c, but for the form its law takes (the box from ticket 11); the gains' sourced values, which are [research 22](../../research/issues/22-the-chemoreflex-gains-awake-and-asleep.md)'s; and periodic breathing.

## Parameters with no source

Every value is synthetic. The split between depth and rate, and what bounds depth as the drive rises, are research 23's. The gains, and the cited steady change in arterial carbon dioxide that sizes the whole loop, are research 22's. This ticket judges nothing against that figure, and binding the gains waits on research 22.

## Answer

The breathing controller splits the drive scale between rate and depth through `D_2(C) = (a_V + sqrt(a_V^2 + 4 (b_V - a_V) C)) / 2`, `R(C) = smooth_max(1, C / D_2(C), w_V)`, and `D(C) = C / R(C)` (`ns.breath-split-bend`, `ns.breath-split-intercept`, `ns.breath-split-width`, and `ns.unit`). At each breath edge a firing latches `ns.drive-peak` times `D(C)` into `latched drive peak`, keeping the solver's largest dense block unchanged at 822 rows. A continuous memory follows `ventilation_scale` on arrow 86 (which now carries two fields, `mixing_share` and `ventilation_scale`, bringing the catalog to 19 wired fields) so the lung lining's water loss scales with depth and rate together. Asleep, each chemoreflex arm multiplies its gain by `1 - L s` rather than subtracting `gain * L * s`, keeping the stated share of the central gain at the extreme test point (`sleep_keeps_the_stated_share_of_the_central_gain` passes; the awake order pin moves from `3.002 s` to `3.003 s`, bits `0x3ff0_2b27_4e8e_7dba`).

- **Fixture gain (box 2).** Starting from production `20.0` (initial pressure `62.758049`), a 10% rise in carbon dioxide production raises pressure by `2.383223` against the closed form `2.382115` (relative error `4.652e-4`, inside `2e-3`; linear prediction `2.449015`, loop gain `1.479301`, rate-only form `2.681975`). Asleep, the shift measures `6.210219` against `6.223135` (relative error `2.075e-3`, inside `3e-3`).
- **Loop links (box 3).** On whole breaths inside `40..60 s` (3 controlled breaths, 3 held) and both neighbouring starts (`35..60 s` and `45..60 s`), every link moves the right way: central deviation against held, peripheral deviation, drive scale (`1.001297` at `40..60 s`; `1.000814` from `35 s`; `1.001623` from `45 s`), breath length matching `period / R(C)` with `D(C) > 1`, ventilation (`2313.48` vs `2293.43`), alveolar CO2 (`28.7352` vs `28.7743`), and arterial CO2 on both whole breaths and the clock-span robustness check.
- **Held run and tidal match (boxes 4 and 11).** With both gains zero, `drive scale` and `latched drive peak` hold their rest bits across all `11,669` samples (admission plus accepted steps) with `R(1) = D(1) = 1`, and admission matches the controlled body (`0.285427683 s` and `0.283646491 s`). After the analytic pump refit (accounting for smoothed bulk exchange), five held breaths (`30..55.01 s`) match the rest-only breath (`5..60 s`) at `10 ms` within `2%` for CO2/O2 and `0.5%` for H2O (`-1.444%` CO2, `-1.348%` O2, `+0.074%` H2O).
- **Shape, pins and certificate (boxes 5 and 8).** Assembly moves from `1,489` to `1,493` rows (`+1` algebraic, `+3` memory), `1,668` columns, `11,356` to `11,365` nonzeros, `352` to `356` blocks, largest block `822` unchanged, `870` to `874` parameter slots, and `320` conserved combinations (`conserved basis` unchanged at `baa7671b...`). `model hash` moves to `2940206c...`, `stated packet` to `3d3de0ed...`, `PACKET` to `ca20d7a1...`, and `ADMITTED_SEAL` to `f9a40d2c...`; valve closings stay unchanged. `RULE` and `HEAT_SHARE` re-size 21 figures (12 tightened, 9 loosened), the lung water late-share check anchors to the waking peak (`0.1828 <= 0.5`), cooling ends at `100 s` so breath 17 completes inside the window, and `body_gut` counts portal water storage. `admission::recheck` checks row and fitted-parameter admissibility before firing setters so invalid rows fail at the offending row rather than an unresolved valve guard.
- **Cost (box 6).** Back-to-back over three repeats of the first minute: `1,832.0 M` instructions a simulated second at base (`b30c3354`, `11,684` steps, `14,429` solves) to `1,833.5 M` at head (`11,677` steps, `14,407` solves), **`+1.5 M` (`+0.08%`)**, leaving about `30.5 M` of the gas loop's share.
- **One-hour breath-edge run (box 7).** `crates/ng-validate/tests/body_breath_hour.rs` (ignored, `KeepsNothing`) completed `3,600 s` in `626.10 s` with `699,528` accepted steps, `41,047` refused, `718` breaths (`719` edge snapshots retained across all `19` conserved combinations of the seven breathing books, including payer and liver hydrogen), period `5.0000..5.0001 s`, drive scale `0.996208..1.015601`, and alveolar CO2 `29.5656..29.9082` with continuous boundary-to-boundary ten-minute changes covering all `718` breath intervals: `+0.3126, -0.0206, +0.0055, +0.0159, -0.0033, -0.0203`. After the first ten minutes, each ten-minute change remains inside `0.021`, with small ongoing variation in the drive scale and alveolar CO2.
- **Follow-up contract notes.** `ng-contract::Admissible` expresses single-parameter intervals only, so the cross-parameter relation `ns.breath-split-bend > ns.breath-split-intercept` and fixed literal `ns.unit == 1.0` are recorded as open contract expressiveness notes (the whole-body packet binds `1.5 > 0.0` and `1.0`).
