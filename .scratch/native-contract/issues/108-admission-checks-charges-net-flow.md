# 108: Admission checks charge's net flow

From: the planning of [body ticket 13](../../body/issues/13-gut-absorbs-a-meal.md)

Spec: section 4 of the [solver contract](../../../docs/architecture/solver-contract.md), on admission, and `recheck` in `crates/ng-contract/src/admission.rs`, whose check of each conserved total's net flow reads "Every conserved total but charge"

Type: task

Status: resolved

Blocked by: none

Blocks: none

**What it holds.** Admission's final check reads every conserved total's net flow over the cycle but charge's, so the admitted fluids keep an excess of sodium plus potassium over chloride that filtration carries to the urine. The excess is a few last bits, far under the move at which the ring Newton's stall rule stops; that it is rounding is inferred, not measured. Across four admissions of two bodies, main's whole body and the one body ticket 13 builds, the excess left charge's margin, its allowance over the worst window's charge, at 5.5 to 33 on a steady pass and at 2.6 and 5.4 on a fasting pass, set by the admission's path. Every value is synthetic, and each figure is one run.

A milestone risk until built.

The two candidate fixes, neither built:

- the final check holds charge's net flow to the certificate's closure allowance
- admission clears the excess

- [x] One fix is built, one of the two or another, and the PR says which and why
- [x] Run: charge's margin on the steady whole body, before and after the fix, at more than one admission

**Non-goals:** a drift bound for charge or a certified pass that skips charge, since each loosens the gate, and a change inside body ticket 13's PRs.

## Answer

Every value is synthetic.

**The fix.** The first candidate, in nightingale#307. Admission's `recheck` in `crates/ng-contract/src/admission.rs` holds charge's net boundary flow over the admitted cycle to `CLOSURE_RELATIVE` times the cycle's gross charge exchange, the charge its boundary flows carry in and out. The gross is summed in the same pass as the net, over the same columns and stage weights. The allowance has no size term and no last-place term, and a net or gross that is not finite fails the check. Admission then fails with `NetBoundaryFlow` naming charge. Every other combination keeps its allowance at its total. `CLOSURE_RELATIVE` (1e-12, `crates/ng-contract/src/quantity.rs`) is one contract value, and the validation crate's certificate policies read it in place of their own copies.

**Why this one.** The certificate holds charge's drift over each window to its closure allowance, because charge has no drift bound of its own (record 0004, and `QuantityPolicy` in `crates/ng-validate/src/certificate.rs`). Holding charge at its total, as every other combination is held, admits the salt pool of `a_cycle_whose_ions_each_hold_and_carry_charge_past_its_closure_is_refused_with_charge` (`crates/ng-validate/tests/admission.rs`), whose charge nets 2e-10 over the cycle against 1e-12 of its gross of 4. The mutant row `nc108-charge-held-to-its-total` shows that. Clearing the excess was not built, because the excess is set by the admission's path (above), so no one start state clears it (inferred).

**The run.** A probe, not committed, admits the whole body twice: from the default packet, and from `body_packet_with_the_drive_scale_held` with `rate` at `body_breath().rate`, 0.2, the breath rate the default packet states too. It runs each first minute on a boundary port of `WholeBody::anchored` at the anchor moment, which states the patient awake, the room conditions, the clock and the standing intake, and certifies it on 10 s windows, ten cycles each. It ran before the fix, on main, and after it. The margin is the allowance of charge's worst drift window, `CLOSURE_RELATIVE` times that window's gross charge exchange, over that drift. The certificate reports its last-place term only on the worst closure's window, which in both runs starts under 0.1 s after the anchor moment and is not the drift window. The term there is about 2e-22, and a term that size on the drift window would leave the margin's printed digits unchanged (inferred: no run reports the term on the drift window).

| Admission | Charge's worst drift, before and after | Its window, s after the anchor moment | The window's gross charge exchange | Allowance | Margin |
|---|---|---|---|---|---|
| Default packet | 2.377095e-13 | 17.792 to 27.792 | 41.99950 | 4.199950e-11 | 176.7 |
| Drive scale held | 5.758061e-12 | 37.159 to 47.159 | 41.99900 | 4.199900e-11 | 7.29 |

Before and after print the same figures, which the probe reads from each value's high word. The check fails an admission and moves no admitted value, so a margin can differ only where admission fails, which the salt pool test shows. The two admissions' margins differ about 24 times. The two packets differ only in `ns.central-gain` and `ns.peripheral-gain`, which the held packet sets to zero. A start the check admits carries at most `CLOSURE_RELATIVE` of the cycle's gross charge a cycle, so a steady window whose gross is the cycle's times its count of cycles keeps a margin of at least about 1, and a pass that exchanges less charge a cycle than the admitted cycle has proportionally less (inferred).
