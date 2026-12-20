# 33: The whole body's tests hold more

Type: task
Status: open
Blocked by: none

**Why.** These are debts in the strength of the whole body's tests, not in the body's model. [Ticket 06](06-whole-body-on-holds.md) resolved once the body marked its veins, so the first loops (tickets 08, 13, 17 and 22) start from there. The debts close before pass 1 is checked, so [ticket 24](24-the-synthetic-day.md) waits on this ticket.

**What to build:** the three tests ticket 06 left owed, and the low notes the independent check of nightingale#164 left open.

- [ ] A core built to break each replay gate runs on the body's case. Today every such core runs on a fixture case (`TwoReservoirs` in `tests/replay.rs`, `ChanceCase` in `tests/chance.rs`), and none runs on the slice. The seven gates on the body are held by the honest pass and its counted evidence alone: pace, resume, late admission, rewind, extra evaluation, step policy and non-perturbation. The independent check of nightingale#164 ran two gate rows at body cost: the honest pass catches a broken resume of the observer (`observer-checkpoint-drops-held`, `Diverged { gate: Resume }` in 251.8 s), and cannot see the late-admission gate's own refusals removed (`withheld-start-unchecked` survives in 319.2 s), which `TwoReservoirs` holds. Low: no test pins the case's bolus length (`ends` one second after its stamp); the check's mutant of it to two seconds survived
- [ ] A keep-back line is tied to its law module. `KEEP_BACKS` mirrors each route's `keeps_back` lines, and an inert line keeps back a species that neither end of its route holds, so deleting Starling's `keeps_back::<Ammonium>` passes every test. Tying the two needs an accessor in the law crates that lists each route's keep-back lines
- [x] The mutant rows `body-trace-pinned` and `body-held-pool-guess` land. [Foundation 14](../../foundation/issues/14-slow-mutant-rows-run-long-tests.md) already carries them in its boxes, with a row that names its own budget. `body-trace-pinned` moves the afferent filter's start guess, so the admitted start and the pins move. `body-held-pool-guess` moves the held-pool assertion's guess while the packet's start does not, so that assertion fails by itself. Each runs the body's run test, one body admission plus a rebuild. On ryzen at a load of 8 to 10 on 12 threads, `tools/mutate.py --only` caught them in 248 and 270 s, and inside nightingale#160's proof they took 278 and 281 s, against a row's 420 s. A body admission took 396 s on the beelink at a load of 34.6, so on a loaded beelink a row would pass 420 s and read UNCLEAR. Both landed in `tools/gate/mutants.d/f14-body-checks.toml` with `budget = 1000` in nightingale#260 (`5e32e4e`, caught in `108 s` and `114 s` on `beelink` via `tools/mutate.py --only`, `134 s` baseline)

From the independent check of nightingale#164, its second round, in its own words:

- [x] The refusal's test pins its edge and not its reach. One more call in `slice.rs`'s test would close all three: an input at the fence followed by one at the anchor, expecting `EventBeforeFence`
- [x] The refused id is unpinned. The test's `..` could name it
- [x] The fixture does not read the case's end. `assembly_fence.rs` could assert `case.end() > fence`, as `arena_body.rs:1058` does on the slice
- [x] Tickets 06 and 56 and the row's name write "the anchor" for the anchor moment. The glossary's Anchor is a target a quantity must meet

From the independent check of nightingale#192: three of the heart's work's choices are caught fast only by the body's pin, because the staged harness starts in systole and has no diastole leg.

- [x] The work memory's fall in diastole (`cv.work-speed` toward zero), which the run's rest check sees and no staged test does
- [x] The packet's oxygen for each unit of energy, `mt.oxygen-per-energy`, which the run's rest check sees and no staged test does
- [x] The paying bed's basal value, the stated 8 less the work's oxygen, which no staged test sees. The check did not try it against the run's tests

From the independent check of nightingale#194: two choices are held only by the body's pin or by one bound.

- [ ] The one-unit fixture states inspired carbon dioxide at 0, so a law that left carbon dioxide out of nitrogen gas's rest passes every fixture test, and only the body's model hash holds it. The check reasoned this and did not run it
- [x] Each bed's inflow keeps its resistance at rest within 4 ulp, and at the pulmonary and the peritubular bed, whose debt share is 0, only the debt bound sees a debt

From the check of nightingale#214's fix round: the pin of the drive scale's order of operations holds one state.

- [x] The awake scale's order of the arms is held where both wrong orders show. `crates/ng-validate/tests/chemoreflex.rs` pins the scale's bits at one state of the acidity packet, 3.025 s. It sees the arms added to each other first, which moves 456 of the packet's 6,004 states and is the row `drive-scale-groups-its-arms`. It does not see the central arm taken first, `(rest - falling) + rising`, which moves 901 states, not 3.025 s, and passes every fixture test. 209 states are moved by both orders, the first at 3.002 s, whose bits are `3ff02a0e1d330da6`, and the next at 3.004 s. A pin at 3.002 s, or of the packet's whole awake trace, holds main's order against both. On the saturation packet no order moves a bit (with body 38's depth split, the pin sits at 3.003 s, bits `3ff02b274e8e7dba`)
- [ ] A test checks every `Ticket(N, _)` entry in `crates/ng-validate/src/body/table.rs` against `.scratch/body/issues/` (or an explicit open-ticket list) so no hold continues to name a ticket after that ticket closes, catching orphaned rows such as the three `Ticket(9, FL)` interstitial fuel holds

From the checks of nightingale#302:

- [x] A mutant row ungates chloride's row alone. `gut-chloride-lumen-ungated` and `gut-chloride-plasma-ungated` in `tools/gate/mutants.d/body-13b.toml` patch `salt_gate` in `crates/ng-gastrointestinal/src/lib.rs`, which the sodium, potassium and chloride rows share, so each ungates all three. The check's row that ungated chloride's alone was caught by two tests in `crates/ng-validate/tests/gut_laws.rs`, and no mutant row holds it
- [x] A test of the gut's laws refuses a zero half or width. `gi.chloride-half`, `gi.drag-width` and `gi.glucose-carrier-sodium-half` are each declared `positive()`, and each loosened to `nonnegative()` passes every test in `crates/ng-validate/tests/gut_laws.rs` and was caught by `the_whole_body_holds_its_rows_columns_and_digests`
- [ ] A test names the standing intake's length. `STANDING_INTAKE_EXPONENT` in `crates/ng-validate/src/body/mod.rs` is private, so `the_body_anchors_sleep_the_room_the_clock_and_the_standing_intake_from_that_time` accepts any one exponent from 0 to 31 whose events give the anchored digest. Exponent 19 passed it and was caught by the seal pin of `the_whole_body_admits_runs_its_first_minute_and_holds_its_pins`
- [ ] The water bolus's flow asserts read the bolus. In `a_water_bolus_dilutes_the_blood_and_leaves_its_gases_where_they_were` in `crates/ng-validate/tests/body_run.rs`, the resistance ratio's and the flow's asserts are identities of the coronary viscosity law, the second equal to the first since the flow clause left, so both pass with no bolus. Only the arterial and hematocrit asserts tell the bolus apart

Body 33a (nightingale#310) closed eleven of these boxes and pinned the bolus's length that the first box names. Body 33b, after body 14, carries the six still open.

**Non-goals:** any change to the body's model, its packet or its pins. A row budget, which foundation 14 owns.
