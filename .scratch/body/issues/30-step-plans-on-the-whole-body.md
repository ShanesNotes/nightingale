# 30: The step plans measured on the whole body

Type: prototype
Status: open
Blocked by: 06, 27

**What to build:** The second box of [ticket 27](27-step-plan.md). Ticket 27 measured its plans on the slice only, because [ticket 06](06-whole-body-on-holds.md)'s body did not exist yet. Measure the same plans on ticket 06's body by ticket 27's protocol, and say whether ticket 27's pick still holds there.

- [x] Each plan run on the body: the doubled step (the reference integrator still declares it), the halved step (ticket 27's pick, on `main`), and the two plans ticket 27 set aside on the slice. Those are two-stage Radau IIA (branch `claude/body-27-radau`) and the extrapolated step (branch `claude/body-27-lean`). Each run reports its steps, its wall time for each simulated second, `NumericalHealth::most_refusals` and `shortest_retry_ns`, and passes the replay gates and the accuracy gate
- [x] Why each plan's steps fall where they do: steps a beat by reason (accuracy, cap, landing, retry, growth, after a breakpoint) and solves a step, as ticket 27's Answer reads them on the slice
- [x] The cost of the body's step by part, as [ticket 07](07-what-limits-the-step.md)'s Answer splits the slice's: the core against the record, and a step's fixed cost. [Ticket 26](26-cost-budget.md)'s first box left it here
- [x] Whether the halved step's rule holds on every firing the body adds: a ticket after a breakpoint takes the doubled stages
- [x] Every number carries its machine, its run count and its spread (pstack `benchmark-checklist`)
- [ ] A reference for the body's long-run salt rates, which this ticket owns (a model default). A salt rate that a ticket claims is compared with a reference that is not the plan under test, as section 7 of `docs/architecture/solver-contract.md` judges the slice by its accuracy gate: "A core is never compared with itself." The reference is the contract's `ReferenceIntegrator` (`crates/ng-validate/src/reference.rs`), fully coupled backward Euler on a fixed interval, run on the whole body at three refinements, whose intervals the run declares (the accuracy gate's windows take the longest, a quarter of it and a sixteenth). The cost of one whole-body reference window is measured first. Then each salt rate claimed is compared with the reference for the same window of [native-contract 100](../../native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md)'s part 5 and the same condition, awake or with the breath held, and the box reports the spread across the three refinements as a spread, not as a bound on the reference's distance from the limit. Where the cost or the evidence prevents that judgment, the sign and the size stay open and this box says so. Until this box is ticked, no ticket takes a sign or a size of the salts' long-run rates from native-contract 100's part 5 or from the box below.
  - **Met, awake only,** by the measurements in [What the reference showed](#what-the-reference-showed) below. The reference is the contract's `ReferenceIntegrator` on the whole body at intervals of 1 ms, 250 µs and 62.5 µs, which each pass declares. The cost was measured first, on 30 s pilots. The halved step's awake rates at its three steppings moved together, a1 to a3, are compared with the reference over the same five windows, counted by breath edge, and the spread across the three intervals is reported as a spread. **Not met.** The breath-held condition has no reference pass, so the sign and the size of the held rates stay open. The halved step's awake passes with the aim and the floor moved apart, which the box below quotes, are not compared here. The doubled step, two-stage Radau IIA and the extrapolated step have no rate on the body to compare. Nothing here is shown on today's main, because every pass is from a build of main `e5a05b96` and the solver and record crates changed after it (nightingale#235, nightingale#239 and nightingale#240). No reference pass with the breath held was run, so the held judgment has no reference to rest on, and this box stays open.
  - The rest of [native-contract 100](../../native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md)'s third box, which that ticket left unmet, moves to this box, with the breath held: the law that moves each amount row and flow that does not return to its admitted value, the rows and flows that ticket's part 6 counts but does not list, and whether each amount, flow and memory returns to its admitted value as the span shrinks, judged against the reference at its three refinements with the stepping's share of each route. Part 6, at `d67245e3`, counts 833 amount rows off their admitted values at reset 10 and 1,308 transfers that differ over beat 10 from their admitted cycle's, at a shortest span of 400 µs. It lists 70 of the rows, those that do not fall with the span, five muscle-bed `FL/starling` transfers that fail on beat 10 alone and six memories past tolerance at reset 10, and closes each listed row's balance route by route. No finite run settles the return.
- [ ] Each plan's long-run salt rates on the body: the body's total sodium, chloride and potassium as rates over the five windows of native-contract 100's part 5, awake and with the breath held, at the plan's own stepping and at two finer ones, and whether main's certificate passes each to 700 s. A finer stepping of a plan is its own step aim tightened tenfold, and then tenfold again, with its retry floor held (a model default). All four plans have a step aim: the doubled step here is [ticket 27](27-step-plan.md)'s adaptive baseline, `Core::doubled` in `crates/ng-solver/src/lib.rs`, and not the contract's `ReferenceIntegrator`, which steps a fixed interval and has no aim. For the halved step, the step aim and the floor are also varied apart. The box reports the three rates and the two changes between neighbouring levels as observed changes, never as an error or a bound: three levels can share a bias larger than both changes. It reports the share of steps on the shortest span where the tap can count it, and says where it cannot. Native-contract 100's part 5 has the halved step's figures at three steppings moved together.
  - Native-contract 100's part 5 also has the halved step with the aim and the floor moved apart, from one 1,500 s rate run for each setting of a build of main `e5a05b96`, with the 700 s certificates from separate runs (measured). Over window 5, in 1e-3 a second, sodium awake is +1.52360 at main's stepping, +1.48156 with the floor alone at 25 µs, -0.01298 with the aim alone at a tenth and -0.05102 with both; held, +2.77201, +2.71672, +1.20987 and +1.17288. Chloride and potassium have their own figures there. Main's certificate to 700 s certifies the awake body with the aim alone and with both, and refuses by `Drift` on sodium the awake body with the floor alone and the held body with the aim alone, the floor alone and both. The tap keeps no count of the steps that reached the shortest committed span. *Inferred:* on this body and at these two sizes of change, the aim moves the salts' rates far more than the floor does. Not claimed: a settled rate, a limit or its sign, or anything for another plan.
  - What those passes already give this box for the halved step, awake, with the floor held at 100 µs (measured): three levels of the aim, 0.7, 0.07 and 0.007, over window 5 in 1e-3 a second. Sodium +1.52360, -0.01298 and -0.75480, with changes of 1.53659 and 0.74182 between neighbouring levels; chloride +1.59978, -0.01363 and -0.79254, with changes of 1.61341 and 0.77891; potassium +0.07618, -0.00065 and -0.03774, with changes of 0.07683 and 0.03709. These are observed changes, not an error or a bound. The finest level has no certificate and no count of steps on the shortest span. Held has two levels of the aim.
  - The halved step at main `2d479a95`, awake, with the aim alone tightened tenfold and the floor held, is this box's starting measurement (one pair of runs, measured). At the aim of 0.7 the body's certificate stops the run at 540.654 s on the drift of chloride, and at 0.07 it certifies the run to 700.001 s. The worst ten-second drift over each run, at 0.7 and then 0.07: sodium 8.7401e-3 and 2.7400e-3, chloride 9.0000e-3 and 2.6949e-3, potassium 2.5988e-4 and 5.9404e-5, vasopressin 2.8036e-2 and 2.7808e-2. The aim of 0.07 took 347,566 accepted steps to 700 s against 105,005 to 540.654 s. The pair has no third level, no held run, no rates over part 5's windows and no count of steps on the shortest span. [Native-contract 100](../../native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md)'s Comments hold it.

**Non-goals:** the arena's pick between cores, and any gain bought by dropping a law.

## What the reference showed

The body's packet and every value of the body in this section are synthetic.

**The passes (measured).** Three passes of the contract's `ReferenceIntegrator` on the whole body, awake, each from its own admission to 1,500 s, one run at each of three fixed intervals, 1 ms, 250 µs and 62.5 µs. They ran a build of main `e5a05b96`, the revision of native-contract 100's part 5, with a measurement tap that was never pushed and that leaves `crates/ng-validate/src/reference.rs` unchanged. All three admitted the same 1,464 rows bit for bit, as part 5's awake passes did. Each pass declares its interval, absolute and relative scales of 1e9 and 1, and a floor of 100 µs, and reads the body at every breath edge.

**Steps, refusals and faults (measured).** The passes at 1 ms, 250 µs and 62.5 µs took 1,512,653, 6,010,587 and 24,000,000 steps to 1,500 s. Each reached 1,500 s with exit 0 and no engine fault. The 1 ms pass refused four steps by `GuardInside`, in windows 1, 2, 2 and 4, and refused none of them twice. Its log does not show the step that followed each refusal. The 250 µs and 62.5 µs passes refused none.

**The cost (measured, one run each, on one build worker).** The 30 s pilots ran first. With admission, a pilot took 12.74 s of wall time a simulated second at 1 ms, 26.69 s at 250 µs and 81.81 s at 62.5 µs. Its timed run after admission, the tap's reads and writes included, took 5.16 s, 19.29 s and 74.17 s a simulated second, and its admission 222.0 to 229.2 s. In that timed run a step took about the same wall time at each interval, 195.3, 207.8 and 215.7 steps for each second of the run. The three long passes started together, each in its own job slot, and took 8,405 s, 29,586 s and 113,469 s of wall time. With one run each, no time here has a spread, and no profile names what bounds a step's cost.

**The windows (measured).** Each window runs between the breath edges nearest 5, 300, 600, 900, 1,200 and 1,500 s. In each of the six passes below, those are breath edges 0, 61, 124, 187, 250 and 314, but each pass reaches them at its own times, up to 0.904 s apart. So each row of the salt tables is one window by breath edge, and each pass's figure is over that pass's own window. The window ends of each pass, in s:

| Pass | Breath edge 0 | Breath edge 61 | Breath edge 124 | Breath edge 187 | Breath edge 250 | Breath edge 314 |
|---|---|---|---|---|---|---|
| a1, main's stepping | 5.006 | 300.595 | 601.660 | 900.672 | 1,198.075 | 1,498.935 |
| a2 | 5.006 | 300.574 | 601.666 | 900.728 | 1,198.205 | 1,499.157 |
| a3, the finest | 5.006 | 300.610 | 601.770 | 900.916 | 1,198.493 | 1,499.556 |
| Reference, 1 ms | 5.006 | 300.656 | 601.871 | 901.075 | 1,198.712 | 1,499.839 |
| Reference, 250 µs | 5.006 | 300.637 | 601.840 | 901.035 | 1,198.668 | 1,499.793 |
| Reference, 62.5 µs | 5.006 | 300.632 | 601.831 | 901.024 | 1,198.654 | 1,499.779 |

**Sodium the body keeps, awake, in 1e-3 a second (measured).**

| Window | Reference, 1 ms | 250 µs | 62.5 µs | 1 ms less 250 µs | 250 µs less 62.5 µs | Ratio of the two | a1, main's stepping | a2 | a3, the finest |
|---|---|---|---|---|---|---|---|---|---|
| 1 | -0.08291 | -0.10647 | -0.11255 | +0.02356 | +0.00608 | 3.87 | +0.10117 | -0.02461 | -0.08525 |
| 2 | -0.34934 | -0.45243 | -0.47997 | +0.10310 | +0.02754 | 3.74 | +0.44619 | -0.09937 | -0.36176 |
| 3 | -0.61203 | -0.79850 | -0.84874 | +0.18647 | +0.05024 | 3.71 | +0.80247 | -0.16851 | -0.63690 |
| 4 | -0.78105 | -1.03638 | -1.10499 | +0.25533 | +0.06860 | 3.72 | +1.12918 | -0.18273 | -0.81781 |
| 5 | -0.76914 | -1.07885 | -1.16269 | +0.30971 | +0.08384 | 3.69 | +1.52360 | -0.05102 | -0.81595 |

**Chloride the body keeps, awake, in 1e-3 a second (measured).**

| Window | Reference, 1 ms | 250 µs | 62.5 µs | 1 ms less 250 µs | 250 µs less 62.5 µs | Ratio of the two | a1, main's stepping | a2 | a3, the finest |
|---|---|---|---|---|---|---|---|---|---|
| 1 | -0.08706 | -0.11179 | -0.11818 | +0.02473 | +0.00639 | 3.87 | +0.10623 | -0.02584 | -0.08951 |
| 2 | -0.36680 | -0.47505 | -0.50397 | +0.10825 | +0.02892 | 3.74 | +0.46850 | -0.10433 | -0.37984 |
| 3 | -0.64263 | -0.83842 | -0.89117 | +0.19579 | +0.05275 | 3.71 | +0.84259 | -0.17693 | -0.66874 |
| 4 | -0.82010 | -1.08820 | -1.16023 | +0.26810 | +0.07203 | 3.72 | +1.18564 | -0.19187 | -0.85870 |
| 5 | -0.80760 | -1.13279 | -1.22082 | +0.32519 | +0.08803 | 3.69 | +1.59978 | -0.05358 | -0.85675 |

**Potassium the body keeps, awake, in 1e-3 a second (measured).**

| Window | Reference, 1 ms | 250 µs | 62.5 µs | 1 ms less 250 µs | 250 µs less 62.5 µs | Ratio of the two | a1, main's stepping | a2 | a3, the finest |
|---|---|---|---|---|---|---|---|---|---|
| 1 | -0.00415 | -0.00532 | -0.00563 | +0.00118 | +0.00030 | 3.87 | +0.00506 | -0.00123 | -0.00426 |
| 2 | -0.01747 | -0.02262 | -0.02400 | +0.00515 | +0.00138 | 3.74 | +0.02231 | -0.00497 | -0.01809 |
| 3 | -0.03060 | -0.03992 | -0.04244 | +0.00932 | +0.00251 | 3.71 | +0.04012 | -0.00843 | -0.03184 |
| 4 | -0.03905 | -0.05182 | -0.05525 | +0.01277 | +0.00343 | 3.72 | +0.05646 | -0.00914 | -0.04089 |
| 5 | -0.03846 | -0.05394 | -0.05813 | +0.01549 | +0.00419 | 3.69 | +0.07618 | -0.00255 | -0.04080 |

**What the reference shows.**

- *Measured.* In every window and at every interval the body loses each salt. Its urine carries more than the gut absorbs. Over these windows the feces route carries nothing for each salt, the sweat route carries no sodium and no chloride, and this build has no sweat route for potassium. The loss grows as the interval shrinks, in every window and for each salt.
- *Measured.* Over the five windows, the difference between 1 ms and 250 µs is 3.69 to 3.87 times the one between 250 µs and 62.5 µs. In each window the ratio is the same for the three salts to four decimals.
- *Measured.* Each of the 45 window balances, three salts over five windows in three passes, closes on its routes. The change of the salt's total less the sum of its routes is at most 7.1e-13 a second.
- The two differences are a spread across the three intervals, not a bound on the reference's distance from the limit. Three levels can share a bias larger than both differences, as the box above says of the plans' levels.
- *Inferred.* When the interval falls fourfold, these differences fall 3.69 to 3.87 times and keep one sign, which is what a first-order scheme gives where its leading term dominates. If that holds on to the limit, each salt's rate there is a loss. The passes give no bound that fixes the sign. This section gives no value for the limit and no bound on the distance to it.

### The halved step against the reference, awake

The a1 to a3 columns are [native-contract 100](../../native-contract/issues/100-the-body-moves-after-admission-what-moves-and-why.md)'s part 5 awake passes of the halved step at main's stepping, the middle stepping and the finest, recomputed from their own tables. They match part 5's sodium table to its four decimals. Each difference below is an observed difference between two passes.

- *Measured.* At main's stepping, a1, the halved step keeps each salt in every window, and the reference loses each salt in every window at every interval.
- *Measured.* At the middle stepping, a2, it loses each salt in every window, less than the reference at any interval.
- *Measured.* At the finest stepping, a3, it loses each salt in every window. In every window and for each salt, its loss lies between the reference's at 1 ms and at 250 µs.
- *Measured.* Over window 5, a3 loses 0.81595e-3 sodium a second and the reference at 62.5 µs loses 1.16269e-3, an observed difference of 0.34674e-3 a second. For each salt, a3's window 5 loss is 0.702 of the reference's at 62.5 µs.
- The passes with the aim and the floor moved apart, which the box above quotes, are not in these tables, because none is finer than a3 in the aim or in the floor.
- *Not claimed:* which pass stands nearer the limit, a cause of any difference, anything with the breath held, anything for another plan, or anything on today's main.

## What the four plans measured on the post-body-17 whole body

All measurements in this section ran on `beelink` (AMD Ryzen 7 6800H, 8 cores / 16 threads, 30 GiB RAM, quiet load) against `main` `90b19d4557a7ebfd71d238c9d6e8b78a404f807b` (after `nightingale#333`, body 17 complete). The whole body has 1,522 rows, 1,522 unknowns, 1,805 columns and 12,868 Jacobian nonzeros; the slice has 241 rows, 241 unknowns, 257 columns and 1,580 nonzeros. Raw logs and the unpushed measurement patch are archived under `asrog:~/archive/nightingale-runs/body-30/`.

**Verdict.** Ticket 27's pick still holds on the whole body: keep the **halved step** (ADR 0009, `main`). It beats the doubled step by about 21.5% in wall time and 24.3% in instructions, passes every gate and the breakpoint rule on 100% of post-breakpoint tickets, and stays well ahead of two-stage Radau IIA (`2.20x` slower than halved). The extrapolated step is faster by 7.5% in wall time and 5.6% in instructions, but it fails the slice accuracy gate and is dropped.

**Phase 0 baselines (`tools/bench/run.py` and arena 60 s x 3).**

- `cost slice` (5 repeats, load 0.8): `25.3 ms/s` (spread `4.5%`), `336.1 M` inst/s, `11,614` steps (`193.6/s`), `14,749` solves (`1.270/step`), admission `2.6 s`, seal `b599f03a1e9c9015`.
- `cost body` (3 repeats, load 0.8): `151.3 ms/s` (spread `4.4%`), `2,062.9 M` inst/s, `11,683` steps (`194.7/s`), `14,409` solves (`1.233/step`), admission `51.1 s`, seal `60378f29ce26288b`.
- Arena 60 s x 3: `halved` `151.7 ms/s` (`151.3` to `162.2`, `11,683` steps, `most_refusals=4`, `shortest_retry_ns=395154`, `seal=60378f29ce26288b`); `doubled` `193.4 ms/s` (`193.3` to `205.0`, `11,468` steps, `most_refusals=4`, `shortest_retry_ns=357708`, `seal=f55b5c7dd927c39d`).

**Four-plan paired comparison (60 s, 3 alternating rounds x 3 repeats = 9 runs/plan, `perf stat` on round 1).** First repeat (`r=0`) in each round includes cold warmup, so ranges below span all 9 runs; medians report the middle of the 3 round medians.

| Plan | Inst/s (M) | Med wall ms/s (range) | Core ms/s (%) | Record ms/s (%) | Steps | Solves (per step) | `most_refusals` | `shortest_retry_ns` | Gates (replay / body 60 s / slice acc) | Verdict |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| `halved` (`phase2b`, ADR 0009) | 2,068.1 | 152.07 (151.42 to 158.60) | 88.44 (58.2%) | 63.51 (41.8%) | 11,683 | 14,409 (1.233) | 4 | 395,154 | PASS / PASS / PASS (`0.7028`) | Keep |
| `doubled` (`phase2`) | 2,732.8 | 194.05 (193.13 to 205.82) | 130.89 (67.5%) | 63.15 (32.5%) | 11,468 | 14,303 (1.247) | 4 | 357,708 | PASS / PASS / PASS (`0.7100`) | Drop as default |
| `radau` (`phase2b`, 2-stage IIA + `hold_latches`) | 3,917.1 | 334.69 (334.38 to 341.87) | 280.51 (83.8%) | 54.17 (16.2%) | 8,950 | 13,572 (1.516) | 2 | 1,015,176 | PASS / PASS / PASS (`0.5395`) | Drop on speed |
| `extrapolated` (`phase2`, 1-stage Milne) | 1,951.3 | 140.51 (140.20 to 148.12) | 74.69 (53.2%) | 65.82 (46.7%) | 12,947 | 16,212 (1.252) | 4 | 273,577 | PASS / PASS / **FAIL** | Drop |

- Notes from `phase2` (`halved` vs `doubled` vs `extrapolated`, same build): `halved` round medians were `155.63`, `151.91` and `152.34 ms/s` (`151.64` to `159.03`). All three non-Radau plans admitted in `51.48` to `52.92 s`; `radau` admitted in `51.66` to `51.84 s`. All four had `floor_faults=0` in the passing runs.
- Seals (60 s body): `halved` `60378f29ce26288b` (`run=19004144768af4de`), `doubled` `f55b5c7dd927c39d` (`run=9a5c7edcd8507c35`), `radau` `1d0089d3f2cff749` (`run=63f519208d04afc3`), `extrapolated` `20f43ca7021727ab` (`run=a23222a04d0a7389`).
- **Two-stage Radau IIA latch fix.** The earlier `claude/body-27-radau` branch predated body 38's latched memory rows (`NS::latched drive peak`, row 1291). Unpatched, `radau` faulted with `NoAdmissibleStep` at `24914345733656 ns` (`StageResidual { row: 1291 }`, `floor_faults=1`). Adding `hold_latches` matching `crates/ng-solver/src/lib.rs` cleared the fault cleanly and cut `most_refusals` to 2 with `shortest_retry_ns=1,015,176` and `1e-12` to `1e-10` worst error on smooth slice cases 0 to 5, though the coupled stage solve costs `3.17x` `halved`'s core.
- **Extrapolated failure.** `extrapolated` failed `slice_accuracy` with `BeatOutside` on case 6, column 74 (`RN::reclaim chloride`), `error=9.1736e-5 > distance=8.7690e-5`.

**20 s step-reason traces and breakpoint rule (`phase1b`, `phase2`, `phase2b`).** Reason counts sum accepted and verify-refused proposals (`Ok(_)`) per simulated second (raw counts in parentheses).

| Plan | Steps | Solves (per step) | `accuracy/s` | `cap/s` | `landing/s` | `retry/s` | `growth/s` | `after_bp/s` | Refusals (acc / iter) | `after_bp` doubled / total |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|
| `halved` | 3,892 | 4,800 (1.233) | 123.50 (2,470) | 54.25 (1,085) | 30.60 (612) | 2.60 (52) | 0.00 (0) | 17.65 (353) | 228 (209 / 19) | **529 / 529** (100%) |
| `doubled` | 3,826 | 4,772 (1.247) | 116.90 (2,338) | 55.60 (1,112) | 30.65 (613) | 4.55 (91) | 0.00 (0) | 17.55 (351) | 267 (248 / 19) | 527 / 527 (100%) |
| `radau` | 2,977 | 4,528 (1.521) | 48.95 (979) | 66.95 (1,339) | 28.50 (570) | 20.85 (417) | 0.00 (0) | 39.90 (798) | 425 (407 / 18) | 0 / 952 (own 2-stage scheme) |
| `extrapolated` | 4,320 | 5,411 (1.253) | 136.65 (2,733) | 54.20 (1,084) | 27.50 (550) | 13.20 (264) | 0.00 (0) | 17.20 (344) | 436 (415 / 21) | 563 / 563 (100%) |

On `halved`, every post-breakpoint ticket in the 20 s run (529 of 529, 0 non-doubled) took `StageSet::Doubled`. The breakpoint rule holds on every firing the whole body adds.

**Step cost by part and fixed cost (`halved`, 60 s x 3).**

| Assembly | Rows | Nonzeros | Steps | Med ms/s | Total us/step | Core us/step (%) | Record us/step (%) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `slice` (`phase2`) | 241 | 1,580 | 11,614 | 25.78 | 133.19 | 77.93 (58.5%) | 55.26 (41.5%) |
| `body` (`phase2b`) | 1,522 | 12,868 | 11,683 | 152.07 | 781.0 | 454.2 (58.2%) | 326.2 (41.8%) |

Two-point linear fit over the 1,281 added rows: record `0.2115 us/row/step + 4.29 us/step`, core `0.2937 us/row/step + 7.14 us/step`, total `0.5057 us/row/step + 11.3 us/step`. Even without the core, the record alone (`63.5 ms/s`) is over 6 times the `10 ms/s` real-time target, so future speed work must hit both record and core cost per row.

**Damping comparison (120 s run, cap 10 ms vs 5 ms, final 10 s window, `blood pressure` at `systemic arteries`).**

| Plan | Mode changes/s (10 ms / 5 ms / delta) | Pulse pressure mmHg (10 ms / 5 ms / delta) | Steps (10 ms / 5 ms) |
|---|---:|---:|---:|
| `halved` | 14.000 / 14.000 / +0.000 | 69.292 / 69.291 / +0.002 | 23,351 / 30,734 |
| `doubled` | 14.000 / 14.000 / +0.000 | 69.274 / 69.270 / +0.005 | 22,920 / 30,453 |
| `extrapolated` | 14.100 / 14.100 / +0.000 | 69.027 / 69.058 / -0.031 | 25,864 / 33,102 |
| `radau` | 19.600 / 19.600 / +0.000 | 69.540 / 69.528 / +0.012 | 17,947 / 26,915 |

Notice `radau` records `+5.6` mode changes/s more than the backward Euler plans (`19.600` vs `14.000`) and `+0.25 mmHg` wider pulse pressure (`69.540` vs `69.292`), consistent with the comment below on third-order schemes damping less.

**Phase 3 `ReferenceIntegrator` 30 s pilots on `90b19d4557a7` (1 run each, prep for boxes 6 and 7).** `phase3` used `MemoryStore` for awake 1,000 us and 250 us (peak RSS reached 8.15 GiB at 250 us, which would exceed `beelink`'s 30 GiB RAM across parallel 62.5 us runs). `phase3b` switched to disk-backed `LinkLog` and held peak RSS flat at ~453 MiB.

| Condition | Interval | Store | Adm s | Run s | Wall s / sim s | Steps (steps/wall s) | Peak RSS (KiB) | `dNa` / `dCl` / `dK` (30 s) |
|---|---:|---|---:|---:|---:|---:|---:|---|
| awake | 1,000 us | `MemoryStore` | 51.25 | 89.26 | 2.975 | 30,244 (338.83) | 2,372,644 | +0.000401 / +0.000378 / -0.000022 |
| awake | 250 us | `MemoryStore` | 51.31 | 335.40 | 11.180 | 120,204 (358.39) | 8,154,624 | +0.000388 / +0.000365 / -0.000023 |
| awake | 62.5 us | `LinkLog` | 51.24 | 1,324.22 | 44.141 | 480,000 (362.48) | 453,208 | +0.000386 / +0.000362 / -0.000023 |
| held | 1,000 us | `LinkLog` | 43.96 | 86.91 | 2.897 | 30,243 (348.00) | 453,448 | +0.000411 / +0.000412 / +0.000001 |
| held | 250 us | `LinkLog` | 44.19 | 321.23 | 10.708 | 120,181 (374.12) | 453,724 | +0.000402 / +0.000402 / +0.000000 |
| held | 62.5 us | `LinkLog` | 44.72 | 1,275.55 | 42.518 | 480,000 (376.31) | 453,128 | +0.000398 / +0.000398 / +0.000000 |

Compared with the earlier `e5a05b96` pilots (`74.17 s/sim-s` at 62.5 us), `90b19d4557a7` runs about `1.7x` faster. Linear projection to 1,500 s at 62.5 us is about `18.4 h` awake and `17.7 h` held per pass (the three refinements can run in parallel across three slots with `LinkLog`). Boxes 6 and 7 stay open until those full 1,500 s passes run on today's `main`.

## Comments

From the solver explorations: the plans this ticket compares differ in something none of its boxes reads. A backward Euler step damps an oscillation, the halved step by about `w^2 h / 4` a second and a one-stage step by twice that, with no refusal and inside every gate ([native-contract 91](../../native-contract/issues/91-the-accuracy-gate-holds-no-oscillation.md) has the measurement). [Ticket 27](27-step-plan.md) counted four fewer valve mode changes a beat under the one-stage plan, which is what more damping would do (inferred). So a plan can cost less because it damps more. Each plan's run here could also report, against the same plan at half its cap: the valve mode changes a beat, the pulse pressure, and the largest change in any route's forward or reverse exchange over a beat. Two-stage Radau IIA is third order and damps far less at the same step, so its place in the comparison is not only its cost.
