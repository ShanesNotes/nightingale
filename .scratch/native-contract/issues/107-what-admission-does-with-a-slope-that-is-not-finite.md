# 107: What admission does with a slope that is not finite

From: a break-it pass on main `1baa5270`, after nightingale#257. Its three tests build their own fixtures with `ng_contract`'s builders and call admission. None reads [body ticket 12](../../body/issues/12-heat-balance.md)'s laws

Spec: section 1 of the [solver contract](../../../docs/architecture/solver-contract.md), line 126: "A slope that is not finite names the law of the read it belongs to." It is the contract's one line on such a slope. It sits beside the rule for a refused step, not in section 4 on admission. The code is `linearize`, `admit` and `check_rank` in `crates/ng-contract/src/admission.rs`

Type: task

Status: open

Blocked by: none

Blocks: none

**Why.** The first milestone, SRS invariant I19, judges a run "for 48 simulated hours from admission". `InitializationSystem::admit` "is the only constructor of `InitialRevision`" (solver contract, section 4, line 344). On main, `admit` admits a workspace whose Jacobian holds -inf and NaN (test 1). It refuses two others under names that do not say a slope is not finite (tests 2 and 3). The contract does not say which of these admission should do.

**What states the rule, on main `1baa5270`.**

- Each test quotes the comment above `self.check_ring_rank(workspace)` in `crates/ng-contract/src/admission.rs`, lines 1734 to 1736: "The whole bordered ring is factored, and a law with no slope here is refused, not passed over." The comment's first sentence is about a free level. The crate uses "no slope" twice more for a slope of zero: "zero with no slope where that site is outside" (`crates/ng-contract/src/law.rs`, line 1501) and "it touches zero with no slope" (`admission.rs`, line 2069). Where the crate means a slope that is not finite, it says "no finite slope" (the test below). So the comment may ask admission to refuse a slope of zero, which `NoRank` names, and not a slope that is not finite.
- A value has a rule. [Native-contract 08](08-admission-with-anchor-statistics.md), line 76: "a law with no value there is `InitializationFailure::Undefined`". The doc of `Undefined` (`admission.rs`, line 2056) reads "A law a workspace leaves without a value, such as a divisor at zero." In tests 1 and 3 every residual is exactly zero, and in test 2 `evaluate` returns with no failure.
- A slope at admission has two tests on main, and the rule is stated only in their code.
  - `a_start_with_no_finite_slope_is_refused_at_its_law` (`crates/ng-validate/tests/transaction.rs`, lines 906 to 909) came with native-contract 28, in nightingale#91. Its doc reads: "A start whose rows all hold but whose law has no finite slope there gives admission no matrix to read rank from, so it is refused at that law, not admitted with its rank unread." It calls `admit_fixture` on a law that takes the logarithm near zero (`EdgeLaw::TakesTheLogNearZero`, starts of 1.0 and 1e-320), and asks for `Undefined` naming `CV`'s `circulation`.
  - `a_nonfinite_jacobian_on_an_unsolved_ring_names_undefined_not_fit_unread` (`crates/ng-validate/tests/admission.rs`, line 3746) came with nightingale#258. On an unsolved workspace it asks `linearize` and `admit` for `Undefined` naming `drain_a`, with the message "expected Undefined from non-finite Jacobian, not a fallback diagnostic". The mutant row `admission-undefined-jacobian-falls-into-rank-fallback` (`tools/gate/mutants.d/s11-admission-mask.toml`) holds it.
- Section 4 of the solver contract, its section 7 table, `tools/gate/must-fail.toml`, the files under `docs/adr/` and the resolved native-contract tickets hold no line on what admission does with a slope that is not finite, or which failure names it.

**The three tests.** They are patches outside the repo, so each is told here in enough detail to write again. Every packet value is synthetic. Each comes with `NOTE`, `"synthetic"`, in `admission.rs`, or `SYNTHETIC`, `"bench: synthetic"`, in `paying.rs`, and each fitted entry names an anchor that comes with `NOTE`. Each test uses extreme values: water at 1e-200 or 1e-310, and a pump work of 1e156 beside a `mt.test-oxygen-half` of 1e-153. In tests 1 and 2, the Jacobian `linearize` returns holds entries that are not finite in binary64. No body the repo admits is known to reach such a value: [native-contract 83](83-the-elimination-factors-the-pattern-the-body-has.md) counted 33,700 factorizations over admission and the body's first minute, and none met a value that was not finite.

1. `a_solved_ring_with_an_infinite_parameter_slope_is_refused_as_undefined_not_admitted`, in `crates/ng-validate/tests/admission.rs`.
   - Fixture: the one `a_nonfinite_jacobian_on_an_unsolved_ring_names_undefined_not_fit_unread` builds. Two vessel segments, `alpha` and `beta`, sit in one tissue site, each with an out-of-body water boundary. `drain_a` moves `bd.rate_k` times the natural logarithm of alpha's water over `bd.ref`. `drain_b` relaxes beta's water to `bd.target` at `bd.speed_b`. The packet is periodic over one interval.
   - Change: the fit moves from `bd.target` to `bd.ref`. `bd.ref` is calibrated with a guess of 1e-200 on a synthetic anchor of alpha's water, a cycle mean of 1e-200, and the lens reads alpha. Alpha starts at 1e-200. `bd.target` is a synthetic 1.0, and beta starts at 1.0.
   - Asserts: every residual `evaluate` returns on the workspace is exactly zero. Then `linearize` and `admit` both return `Undefined` naming `Boundary`'s `drain_a`.
   - Main: every residual is zero. `linearize` returns a Jacobian with two entries that are not finite, -inf and NaN, and `admit` admits the workspace. The test prints `(None, None)` for the two failures. Its name calls the -inf a parameter's slope, and what it prints shows only the two values.
2. `a_paid_pump_ring_whose_burn_energy_jacobian_entry_overflows_refuses_undefined`, in `crates/ng-validate/tests/paying.rs`.
   - Fixture: the paid pump of [native-contract 101](101-the-pumps-work-is-paid-by-a-beds-fuel.md), `pump_built` with the burn raised by the pump's work, and the values of `pump_packet`.
   - Change: `PumpVariant { work: [1e156, 0.0], raised: true }`, so bed one's pump work is 1e156 and bed two's is 0. `mt.test-oxygen-half` is 1e-153, each bed's cell oxygen starts at 0, and `mt.test-demand`, `bench.glucose-supply` and `bench.oxygen-supply` are 0. The packet is periodic over one interval of one second, held to `ErrorScales::uniform` of 1e-9 and 1e-10. `initialization` is called at time zero with no boundary event and no lens.
   - Asserts: `evaluate` returns with no failure. Then `linearize` and `admit` both return `Undefined` naming `MT`'s `cell burn`.
   - Main: `evaluate` returns. `linearize` returns a Jacobian with four entries that are not finite, -inf three times and +inf once. `admit` refuses with `NoRank { row: RowId { index: 7 }, stage: Some(0) }`. The test's name calls them the burn's energy entries, and what it prints shows only the four values.
3. `a_solved_ring_with_a_nonfinite_jacobian_and_zero_fit_guess_names_undefined_not_fit_unread`, in `crates/ng-validate/tests/admission.rs`.
   - Fixture: test 1's.
   - Change: `bd.ref` is a synthetic 1e-310, and alpha still starts at 1e-310. Beta starts at 0, and beta's anchor, which `bd.target` is fitted on, is a cycle mean of 0. The fit's guess stays 0.
   - Asserts: every residual is exactly zero. `linearize` returns `Undefined` naming `drain_a`, and `admit` returns the same.
   - Main: every residual is zero, and `linearize` returns `Undefined` naming `drain_a`. `admit` refuses with `Admission(FitUnread { key: "bd.target", binding: Body })`.

**What each failure shows, and no more.** Test 1 is an admission: main admits a workspace whose Jacobian holds -inf and NaN, with no failure. Tests 2 and 3 are refused, under `NoRank` and `FitUnread`, where each test asks for `Undefined`. Whether `NoRank` or `FitUnread` is itself wrong there is for this ticket's builder to decide against the rule the first box states. This ticket does not rule it.

**Which merge each failure first shows on.** Each test ran alone, by its name, at the first parent of nightingale#258 (`18cc25fd`) and the first parent of nightingale#259 (`562bd0a6`).

- Tests 1 and 3 fail at both parents with the values main gives. At `18cc25fd` the patch's context is absent, since it is the end of the test nightingale#258 added. There each test's lines were added unchanged at the end of the file. So their failures were there before nightingale#258, and this ticket names no merge for them.
- Test 2 does not compile at either parent: `PumpVariant` and `pump_built` came with nightingale#259. At nightingale#259's merge, `5decd013`, it builds and fails with the values main gives.

**Rules.**

- [ ] Section 4 of the solver contract states what admission does with a law whose slope is not finite on a workspace, solved or not, and which failure names it. Today only code states it: the doc of `a_start_with_no_finite_slope_is_refused_at_its_law`, and the comment above `check_ring_rank`, which may speak of a slope of zero
- [ ] Test 1 is in `crates/ng-validate/tests/admission.rs` and passes, as written or as the contract's rule restates it
- [ ] Test 2 is in `crates/ng-validate/tests/paying.rs` and passes, as written or as the contract's rule restates it
- [ ] Test 3 is in `crates/ng-validate/tests/admission.rs` and passes, as written or as the contract's rule restates it
- [ ] Each case the fix makes admission refuse has one mutant row under `tools/gate/mutants.d/`, caught by the test that shows it

**Non-goals:** a change to what admission admits from a workspace whose values and slopes are all finite, and a move of any pin of the slice or the whole body.
