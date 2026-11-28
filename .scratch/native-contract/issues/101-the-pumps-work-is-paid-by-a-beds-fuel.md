# 101: The pump's work is paid by a bed's fuel

From: [body ticket 17](../../body/issues/17-volume-hormones.md)'s plan, its fork on cell water and the pump

Type: task

Status: resolved

Blocked by: none

Blocks: [body ticket 17](../../body/issues/17-volume-hormones.md)'s PR for cell water and the pump, and so [body ticket 15](../../body/issues/15-insulin-and-glucagon.md), whose insulin factor multiplies that pump

**Why.** The whole body compiles no pump column yet. The route the contract offers for the cells' pumps would end at the exterior receipt `chemical energy` (`FluidsPorts::pump_work` in `crates/ng-contract/src/scope.rs`, the pumps' heat family in `crates/ng-contract/src/compile.rs`). Two whole-body tests that stand refuse any column that ends at that receipt: the assembly test in `crates/ng-validate/tests/body.rs` and the run test in `crates/ng-validate/tests/body_run.rs`. [Body ticket 09](../../body/issues/09-tissues-respire.md)'s third box forbids such a column, and its note extends the rule to the cells' pumps. So the route from the receipt cannot carry body ticket 17's pump, and the pump's work must be paid by fuel burned at its bed.

Paying it so needs a new `Work` variant and route family in the contract crate, which is a new interface. So this ticket opens with a design round.

- [x] A design round picks the form: FL's pump crossing beside MT's burn in cells, at research 14's `e_ATP J_p / 2`, or another that keeps each reaction in one space (`ReactionInTwoSpaces`), and records what it adds to the contract
- [x] The contract crate carries the new `Work` variant and its route family, with a compile-fail test for each type rule it adds
- [x] A fixture shows a pump's work paid from its bed's fuel with no column ending at `chemical energy`, and the assembly and run tests above still hold

**Non-goals:** the pump's law and cell water themselves (body ticket 17), and insulin's factor on the pump (body ticket 15).

## Answer

- **Design shape (Shape A):** Keeps FL's `Wall::Cell` ion crossings strictly in FL and MT's `Space::Cells` fuel burns (with `.energy_into(Space::Thermal)`) strictly in MT (`ReactionInTwoSpaces` intact), adds zero new `Space` variants, zero new `Amount` ODE rows and zero unsourced dissipation parameters (rejecting a dedicated per-bed `Space::PumpWork` store that would add +11 ODE rows, +22 columns and +11 unsourced dissipation rates).
- **Contract surface (`crates/ng-contract/src/{scope.rs,scope/metabolism.rs,law.rs,failure.rs,compile.rs}`):**
  - `Work::Pumps` and `Schema::pay_pumps()` (refusing `Schema::pay_work(Work::Pumps, single_bed)` with `PerBedWorkTakesNoBed` and duplicate calls with `WorkPaidTwice`; sealing under conditional tag `u64::MAX - 2` only when `true`, leaving every unpaid schema's `ModelHash` and pins untouched).
  - `HeatRoute::PaidPumps` (`MissingPool::Refuse`), issued only via `FluidsPorts::paid_pump_work` (`PaidPumpWork<'b>::post`), compiling at every `CapillaryBed` to a lifted per-bed algebraic row `FL.paid pump work` (`Rate<Energy>`) and a single transfer column `bed(Thermal) -> root(Thermal)` with `receipt: None` (structurally `from != to`, zero `chemical energy` receipt). Refuses unpaid schemas (`UnpaidWork`), both pump routes together (`PumpWorkTwice`), beds missing thermal energy (`PayerHoldsNoHeat`), and missing core thermal stores (`PaidWorkHasNoStore`).
  - `MetabolismPorts::pump_work()` (`BedPumpWork<'b>::at_bed`) lets MT read each bed's `FL.paid pump work` (`Rate<Energy>`) inside a `CapillaryBed` kernel for dynamic oxygen demand (supporting body 17 and body 15's insulin factor). `check_granted` refuses any other card or non-bed place (`UnwiredRead`), kept, discarded, in an explicit field or in a guard.
- **Verification:** Nine compile-fail doctests (`E0599`/`E0308`) verified by `gate.py codes`, contract unit and integration tests in `scope.rs`, `compile.rs` and `tests/routes.rs`, a two-bed conservation/dynamic-read/depletion fixture in `crates/ng-validate/tests/paying.rs` (zero `chemical energy` receipt, certified across all elements, charge and energy), ten mutant rows in `tools/gate/mutants.d/nc101-pump-work.toml`, and `docs/architecture/solver-contract.md` §1/§7 + `tools/gate/must-fail.toml` wired.
