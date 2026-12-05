# 108: Admission checks charge's net flow

From: the planning of [body ticket 13](../../body/issues/13-gut-absorbs-a-meal.md)

Spec: section 4 of the [solver contract](../../../docs/architecture/solver-contract.md), on admission, and `recheck` in `crates/ng-contract/src/admission.rs`, whose check of each conserved total's net flow reads "Every conserved total but charge"

Type: task

Status: open

Blocked by: none

Blocks: none

**What it holds.** Admission's final check reads every conserved total's net flow over the cycle but charge's, so the admitted fluids keep an excess of sodium plus potassium over chloride that filtration carries to the urine. The excess is a few last bits, far under the move at which the ring Newton's stall rule stops; that it is rounding is inferred, not measured. Across four admissions of two bodies, main's whole body and the one body ticket 13 builds, the excess left charge's margin, its allowance over the worst window's charge, at 5.5 to 33 on a steady pass and at 2.6 and 5.4 on a fasting pass, set by the admission's path. Every value is synthetic, and each figure is one run.

A milestone risk until built.

The two candidate fixes, neither built:

- the final check holds charge's net flow to the certificate's closure allowance
- admission clears the excess

- [ ] One fix is built, one of the two or another, and the PR says which and why
- [ ] Run: charge's margin on the steady whole body, before and after the fix, at more than one admission

**Non-goals:** a drift bound for charge or a certified pass that skips charge, since each loosens the gate, and a change inside body ticket 13's PRs.
