# 87: A firing sets a memory to a kernel's value

Spec: [solver contract](../../../docs/architecture/solver-contract.md), section 1, and `crates/ng-contract/src/law.rs` (`Guard::resetting`)

Type: prototype

Status: resolved

Blocked by: none

Blocks: ../../body/issues/38-the-drive-moves-the-breaths-depth.md

**Why.** This ticket is on the first milestone's route (SRS invariant I19). The developer reviewer ruled the standard: the body's breathing control moves the breath's depth and its rate together. So rate alone is a step. [Body ticket 11](../../body/issues/11-breathing-is-controlled.md) controls the breath's rate, and [body ticket 38](../../body/issues/38-the-drive-moves-the-breaths-depth.md) builds depth on the whole body before the 48-hour run, held to ticket 26's budget or to an exception its rule records. This ticket asks for the form that would let the controller move the breath's depth at rate's price, which body 38 tries first. Body 11's plan measured depth as the stronger lever: on the body's first minute it removed twice what rate did of the open loop's rise in alveolar carbon dioxide. Depth on a continuous path costs 238.2 M instructions a simulated second against rate's 41.2 M, because the path from the gases to the pump's pressure joins the solver's largest dense block. `Guard::resetting` sets a memory only to zero today. If a firing at each breath edge could set the pump drive's peak from the drive scale, the breath's depth would follow and cost what rate does (inferred, not built). That is a new interface and new state in a firing, so it gets a design round.

- [x] The form: how a law states that a firing sets a memory to a kernel's value, and what compile refuses, such as a kernel that reads the memory it sets or a set into a held or non-memory slot
- [x] What the run's identity covers: the set values are part of the record a replay compares, and a checkpoint taken at a firing resumes to the same bits
- [x] Depth's cost on the whole body under this form, beside rate's, from the same bench in one job
- [x] A compile-fail test for the misuse the form refuses, with the error code it declares

**Non-goals:** how the drive splits into rate and depth, which [research 23](../../research/issues/23-how-the-drive-splits-into-rate-and-depth.md) asks, and moving the body onto depth, which is [body 38](../../body/issues/38-the-drive-moves-the-breaths-depth.md)'s work.

## Answer

[ADR 0012](../../../docs/adr/0012-a-firing-latches-a-memory-from-a-kernel.md) chooses `LatchedSlot` (opt3). A firing samples the kernel at the step end and the latch holds its bits until the next write.

In the full synthetic assembly, the largest solver block had the same 684 rows in the rate-only base and all three prototypes (493 amount rows, 182 algebraic rows and 9 memory rows). The compiled elimination plan's structural count for factorization across all blocks was 41,576 MACs in each case. The paired totals in million instructions per simulated second were base 1,837.8, opt1 1,838.0, opt2 1,838.3, opt3 1,837.0 and base-end 1,837.8. With two breath setters the measured change in compact-link storage was +32.00 B/step and +439,417 B/min (+0.05698%) over the simulated minute.
