# 77: A landmark read on a set seals its tag and not its set

Spec: `crates/ng-contract/src/law.rs` (`Seal for Where`)

Type: task

Status: open

Blocked by: none

**Why.** A seal names every field it holds: `AGENTS.md` states the rule and `tools/verify.d/05-seam.sh` holds it. `Where::MarkOn(_, landmark)` writes its tag and its landmark and drops its set, so two reads that differ in the set alone would seal the same. [Native-contract 75](75-an-edges-law-reads-a-beds-field.md) had the same fault in the read it added, and fixed it there after a review found it. This arm was on main before it, and the gate does not see a field dropped by `_` in a tuple pattern.

- [x] Whether two programs can differ in that set alone: built if they can, and the reason if they cannot
- [x] The arm seals its set, or `tools/gate/paths.toml` registers it as left out with its reason
- [x] `seam.seal` sees a field dropped by `_` in a tuple pattern, with a probe that replays this arm
- [ ] Each pin that moves has its sentence

## Comments

### Box 1: Two public-API compiled bodies can differ solely in `Where::MarkOn`'s set

Constructed in `crates/ng-contract/tests/model_hash.rs` (`a_landmark_reads_set_changes_the_model_hash_when_the_body_is_otherwise_identical`): on a single-bed vascular loop where the one `CapillaryBed` serves `Tissue::Skin` and holds `Landmark::CarotidSinus`, declaring `cv.site_field::<CapillaryBed, Dimensionless>("probe", ...)` vs `cv.site_field::<Beds<Skin>, Dimensionless>("probe", ...)` and reading it via `k.at_landmark(Landmark::CarotidSinus, &field)` compiles two bodies with identical `rows()`, `columns()`, `instances()`, `sparsity()`, and `conserved_basis().digest()`, differing solely in `Where::MarkOn(Sites::Class(Class::CapillaryBed), CarotidSinus)` vs `Where::MarkOn(Sites::Tissue(Tissue::Skin), CarotidSinus)` inside `programs()`. Before this fix both compiled to the exact same `ModelHash` (`e268be14...`).

### Box 2 and Box 3: Implementation and `seam.seal` upgrade

- `crates/ng-contract/src/law.rs` (`Seal for Where`): splits `Where::MarkOn(sites, landmark)` onto distinct tag `8` (`out.number(8); sites.seal(out); out.number(landmark as u64);`), keeping `Where::Mark(landmark)` on tag `5`. Covered by `edge_read::a_landmark_reads_seal_names_its_set_and_separates_it_from_a_bare_mark`, `model_hash::a_landmark_reads_set_changes_the_model_hash_when_the_body_is_otherwise_identical`, and two mutants in `tools/gate/mutants.d/nc77-markon-seal.toml`.
- `tools/gate/gate.py` (`seam.seal`): `seal_holes` detects `_` (as `Variant.<idx>`) and `..` in tuple enum and tuple struct patterns (handling `&`, `mut`, `ref`, nested patterns, and or-patterns); `seal_scopes` skips `#[test]` functions; `Rule` supports multiple probes, adding a second probe on `seam.seal` that replays `Where::MarkOn(_, landmark)` on `crates/ng-contract/src/law.rs`, plus 8 new tuple-pattern cases in `SEAL_CASES`. Extracting `guard_digest` in `crates/ng-contract/src/compile.rs` removes the obsolete `compile::bind` `seal_skip` from `tools/gate/paths.toml`, and folding `timed` into `match window` in `crates/ng-contract/src/lens.rs` removes the duplicate `if let Window::Time(_)` check without changing any sealed byte.

### Box 4: Pin-move inventory (zero numerical values move; awaiting post-body-12b merge window for body/GP pin files)

Only `ModelHash` and downstream ledger seals (`Origin` -> `RecordHash`) of assemblies containing `Kernel::at_landmark` move; `ConservedBasis`, `ParameterPacket` (`named` / `SMOKE_PACKET`), row/column/nonzero counts, and all numerical trace lines are unchanged bit for bit:

- `crates/ng-validate/tests/trace.rs` (updated on `feat/nc77-markon-seal`; 4/4 passing with all 30 numerical trace lines unchanged):
  - `trace.rs:113` slice `model_hash`: `07ff0687d1f7f3e8b0583d7fc6aacde48f92a34e4e01cb4b779cf9412718a2e8` -> `50049577ff508d5f51e0a03f764a09108db57bb27699cb1c44bf4f00c04c804e` (sealing `Where::MarkOn`'s set and tag `8` changes the slice's `ModelHash`).
  - `trace.rs:126` reference 1 s `sealed`: `da7ad6b3adde19bfa6822997099d47d39cf23171093d48d6bee20f466eafceba` -> `e55ac1f080d52cb179f0e51370b6c97c2dcc2e105fffb8cb9c7755c90124b693` (ledger chain follows the slice's new `ModelHash`; all 10 trace rows stay identical).
  - `trace.rs:145` `ng_solver` 1 s `sealed`: `1a3daf2b7e51928122bd7fab2cb0c60d1336de56567662051bc8f2027d21ec5d` -> `0fcc648e41065a18774ae0fb26b073753541693f710bfc286f4f26e56c36cd0e` (ledger chain follows the slice's new `ModelHash`; `named` and all 10 trace rows stay identical).
  - `trace.rs:164` doubled-core 1 s `sealed`: `44e280948139edf433051c0b5439d5afdb4419f7ce4f6bf9670ec32f438b43c1` -> `3712d3f46dc1ba7aa239b7737896a4d9d2cae2694a0ad0be99a5c9d5a02a73f2` (ledger chain follows the slice's new `ModelHash`; `named` and all 10 trace rows stay identical).
- `tools/generative-physiology/driver/src/smoke.rs` (deferred to merge window; `SMOKE_PACKET` at line 11 and `SMOKE_HEAD_NS` at line 13 do not move):
  - `smoke.rs:12` `SMOKE_SEAL`: `1a3daf2b7e51928122bd7fab2cb0c60d1336de56567662051bc8f2027d21ec5d` -> `0fcc648e41065a18774ae0fb26b073753541693f710bfc286f4f26e56c36cd0e` (identical to `trace.rs:145`).
- `crates/ng-validate/tests/body.rs` (deferred to post-body-12b merge window; counts, conserved basis and stated packet do not move):
  - `body.rs:928` whole-body `model hash`: `7079446c2128f12b9537b0a2f64601666589a8a5e8594560b0fe16d72a042b4f` -> `99885346cbb09351d188b46dc9eb5dbef3a19123c11859e09750a2a7cb883a9c` (sealing `Where::MarkOn`'s set and tag `8` changes the whole body's `ModelHash`).
- `crates/ng-validate/tests/body_run.rs` (deferred to post-body-12b merge window; `PACKET`, steps, and all numerical expect blocks do not move):
  - `body_run.rs:16` `ADMITTED_SEAL` (currently `4322785c8b6ddf2fe2f9f7c0767ac1431635c32151b1c4c1c9ac8ff42d38b0fc`) and `body_run.rs:2361` 1 s `seal` (currently `5ffd1f552d7d25261e552ae40a57259457e289d53bfdf962c808c3554e3a803a`) move once with the whole body's new `ModelHash` (exact new values to be recorded during the post-body-12b pin-moving merge).
- Verified unmoved: `arena_certificate` (9/9), `keep_back` (3/3), `operators` (3/3), `prior_shape` (9/9), `reference_count` (7/7), `ng-contract --lib` (255/255), `ng-contract --test model_hash` (7/7).
