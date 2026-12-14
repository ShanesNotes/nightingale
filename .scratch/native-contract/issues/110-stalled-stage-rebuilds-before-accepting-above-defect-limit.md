# 110: A stalled stage on a reused Jacobian rebuilds before accepting above the defect limit

From: an audit of `Stages::leg` in `crates/ng-solver/src/lib.rs` (lines 806 to 816) against [native-contract 100](100-the-body-moves-after-admission-what-moves-and-why.md) and nightingale#292

Spec: `crates/ng-solver/src/lib.rs` (`Stages::leg` and `DEFECT_LIMIT`), `crates/ng-record/src/record.rs` (stage defect acceptance), and [solver contract](../../../docs/architecture/solver-contract.md), section 3

Type: task

Status: resolved

Blocked by: none

Blocks: none

**Why.** In `Stages::leg` (`crates/ng-solver/src/lib.rs`, lines 806 to 816), a Newton iteration computes `stalled = iteration > 0 && !(size < 0.5 * last)`. Line 810 then checks `if size <= tolerance && (stalled || defect <= DEFECT_LIMIT)` and returns `Ok(evaluation)` before line 813's `if rebuild && stalled`, which refreshes a reused Jacobian (`!built_here`). Because `stalled` short-circuits `defect <= DEFECT_LIMIT` (`0.5`) and fires ahead of the stale-Jacobian rebuild branch, a correction inside `tolerance` that failed to halve on a reused linearization is accepted without evaluating `DEFECT_LIMIT` and without rebuilding the Jacobian.

The record bounds stage defect externally at `1.0` (`crates/ng-solver/src/lib.rs`, line 33), so this path cannot publish a stage the record refuses, while it can accept stages between `0.5` and `1.0` on a stale Jacobian and runs opposite to nightingale#292's rule for admission. Whether and how much this acceptance contributes to [native-contract 100](100-the-body-moves-after-admission-what-moves-and-why.md)'s post-admission salt drift is unmeasured and must be measured before tuning renal loops in [body ticket 17](../../body/issues/17-volume-hormones.md).

- [x] Measure on main's whole body (held-breath and tidal passes) how often `!built_here && stalled && size <= tolerance && defect > DEFECT_LIMIT` fires, and record the before/after solve counts and sodium/chloride drift slopes on [native-contract 100](100-the-body-moves-after-admission-what-moves-and-why.md). Main `bd5f6a3b` to 600 simulated seconds, the slice and the whole body, tidal and held: it fires 0 times. No `Ok` return is stalled and no stage rebuilds, so the fix takes main's branch at every stage of those runs, and the counts and slopes after are main's. Both are on native-contract 100.
- [x] Reorder `Stages::leg` so `!built_here && stalled` rebuilds the Jacobian before any convergence return, and no stage returns `Ok` with `defect > DEFECT_LIMIT`. Both: the rebuild runs before any convergence return, and the return asks for the defect check on every stage. `git log -S` finds the `stalled ||` clause in the core's first landing with no reason given, and no test of the tree needs it.
- [x] Add a fixture test in `crates/ng-solver` or `crates/ng-validate` that exercises `!built_here && stalled` with `size <= tolerance` and `0.5 < defect <= 1.0`, proving the stale linearization is rebuilt rather than accepted. `a_stage_stalled_on_a_reused_linearization_rebuilds_it_before_any_return` in `crates/ng-solver/src/lib.rs`: one algebraic row, `gain (x - 1)^3 + (x - 1)`, from a guess 1e-4 off its root. At gain 5e11 main accepts the stage with defect 0.907, 5.6 tolerances from the root, and the fix rebuilds and refuses it. A second test, `a_stage_over_its_defect_limit_is_never_accepted`, holds the defect check on a stalled return.
- [x] Add a mutant row under `tools/gate/mutants.d/` that restores `stalled || defect <= DEFECT_LIMIT` ahead of `rebuild && stalled`, caught by the new test. Two rows in `tools/gate/mutants.d/nc110.toml`: `stalled-stage-returns-before-its-rebuild` puts the return back ahead of the rebuild and the first test catches it; `stage-over-its-defect-limit-returns-when-stalled` puts `stalled ||` back and the second catches it.
- [x] Refresh any slice or whole-body pin that moves, with one sentence explaining why. None moves: the seals stay slice `b599f03a1e9c9015` and body `2c5e35f56a7987eb`.

Resolved by nightingale#300.
