# 37: The heart's work is summed where the heart works

Type: task
Status: resolved
Blocked by: 09

**Why.** [Ticket 09](09-tissues-respire.md)'s last PR emits the heart's work on coupling arrow 78 from a contractile store that sums every blood site's wall, 21 sites, though only two contract. That one wide row and its memory cost 166.8 M instructions a simulated second at a fixed landing count, about 103 M of it in factoring, against a plan of 18 M. Confining metabolism's read of the work to the heart's beds had already given back about 100 M.

- [x] The store's row holds only the sites whose walls contract, by a class the contract can name and never by a site a law names: say what the contract must gain, if anything
- [x] Whether the veins' term in the store contributes at rest, by a measure
- [x] The cost line before and after, by the instructions a solve, with a profile by symbol if more than 25 M is left
- [x] Each pin that moves has its sentence

## Answer

- **Contract addition:** `crates/ng-contract/src/anatomy.rs` adds the `Sites::Contracting` site set (seal discriminant `(10, 0)`, optional anatomy block `u64::MAX - 4` emitted only when non-empty so unmarked maps keep their digests unchanged), marker `pub enum Contracting {}`, `AnatomyBuilder::contracting(&mut self, segment: &Site<VesselSegment>)`, and defect `AnatomyDefect::ContractingOffVascularNetwork`. `crates/ng-validate/src/body/anatomy.rs` marks `right_ventricle` and `left_ventricle`, and `Walls::myocardial_work` in `crates/ng-cardiovascular/src/walls/stroke_work.rs` sums `contractile store` over `Contracting` using `Walls::stored_stretched` without collapse terms.
- **Veins' and passive sites' contribution at rest:** structurally and numerically exact `0.0`. In `crates/ng-validate/src/body/packet.rs`, `cv.active-elastance` is `0.0` on every `Blood` site except `right ventricle` (`0.75`) and `left ventricle` (`3.0`), and the body test `the_contractile_store_sums_only_the_contracting_ventricles` asserts zero `cv.collapse-share` reads and exactly those two sites on `contractile store`.
- **Cost before and after (`beelink`, quiet, `tools/bench/run.py cost body`, 3 repeats, 60 s):**
  - Before (`main`, `2371ec09dfa8`): `2,062.9 M` inst/s (`8.590 M` inst/solve over `14,409` solves and `11,683` steps), `151.4 ms/s`, `12,868` Jacobian nonzeros, admission `51.0 s`, seal `60378f29ce26288b`.
  - After (`feat/body-37-contracting-store`): `2,041.2 M` inst/s (`8.500 M` inst/solve over `14,409` solves and `11,683` steps), `148.1 ms/s`, `12,826` Jacobian nonzeros (`-42`), admission `50.9 s`, seal `68aa4a78763d6418`.
  - Delta: `-21.7 M` inst/s (`-90.4 k` inst/solve, `-1.05%`, `-3.3 ms/s`). This ticket was opened when `cost body` was `5,960 M` before sparse fill-reducing elimination ordering and evaluator work; today's delta recovers more than twice `body 17`'s `+9.4 M` budget overshoot and leaves under `25 M` on the store, so no symbol profile is needed.
- **Moved pins (one sentence each):**
  - `crates/ng-validate/tests/body.rs` (`the_whole_body_holds_its_rows_columns_and_digests`): `jacobian nonzeros` dropped `12,868` to `12,826` (`-42`) and `model hash` moved because `contractile store` dropped 19 passive sites and the map gained its `Contracting` block (`conserved basis` and `stated packet` unchanged).
  - `crates/ng-validate/tests/body_run.rs` (`PACKET`, `ADMITTED_SEAL`, and first-second `seal`): moved with the new `model hash` while `steps` (`198`) and starting viscosity ratio (`1.001421913`) stayed identical.
  - `crates/ng-validate/tests/body_run.rs` (three `expect!` rounding pins in `the_held_body_matches_admission_and_the_awake_loop_drives_ventilation`, `the_sleeping_branch_wakes_and_holds_the_reference_runs_pins`, and `over_admissions_cycle_each_tissue_heat_stores_transfers_net_within_its_tolerance`): shifted only at floating-point summation order (`1e-10` to `1e-9` scale) after dropping 19 zero-valued terms from `contractile store`.
