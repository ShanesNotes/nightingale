# 77: A landmark read on a set seals its tag and not its set

Spec: `crates/ng-contract/src/law.rs` (`Seal for Where`)

Type: task

Status: resolved

Blocked by: none

**Why.** A seal names every field it holds: `AGENTS.md` states the rule and `tools/verify.d/05-seam.sh` holds it. `Where::MarkOn(_, landmark)` writes its tag and its landmark and drops its set, so two reads that differ in the set alone would seal the same. [Native-contract 75](75-an-edges-law-reads-a-beds-field.md) had the same fault in the read it added, and fixed it there after a review found it. This arm was on main before it, and the gate does not see a field dropped by `_` in a tuple pattern.

- [x] Whether two programs can differ in that set alone: built if they can, and the reason if they cannot
- [x] The arm seals its set, or `tools/gate/paths.toml` registers it as left out with its reason
- [x] `seam.seal` sees a field dropped by `_` in a tuple pattern, with a probe that replays this arm
- [x] Each pin that moves has its sentence

## Comments

### Box 1: Two public-API compiled bodies can differ solely in `Where::MarkOn`'s set

Constructed in `crates/ng-contract/tests/model_hash.rs` (`a_landmark_reads_set_changes_the_model_hash_when_the_body_is_otherwise_identical`): on a single-bed vascular loop where the one `CapillaryBed` serves `Tissue::Skin` and holds `Landmark::CarotidSinus`, declaring `cv.site_field::<CapillaryBed, Dimensionless>("probe", ...)` vs `cv.site_field::<Beds<Skin>, Dimensionless>("probe", ...)` and reading it via `k.at_landmark(Landmark::CarotidSinus, &field)` compiles two bodies with identical `rows()`, `columns()`, `instances()`, `sparsity()`, and `conserved_basis().digest()`, differing solely in `Where::MarkOn(Sites::Class(Class::CapillaryBed), CarotidSinus)` vs `Where::MarkOn(Sites::Tissue(Tissue::Skin), CarotidSinus)` inside `programs()`. Before this fix both compiled to the exact same `ModelHash` (`e268be14...`).

### Box 2 and Box 3: Implementation and `seam.seal` upgrade

- `crates/ng-contract/src/law.rs` (`Seal for Where`): splits `Where::MarkOn(sites, landmark)` onto distinct tag `8` (`out.number(8); sites.seal(out); out.number(landmark as u64);`), keeping `Where::Mark(landmark)` on tag `5`. Covered by `edge_read::a_landmark_reads_seal_names_its_set_and_separates_it_from_a_bare_mark`, `model_hash::a_landmark_reads_set_changes_the_model_hash_when_the_body_is_otherwise_identical`, and two mutants in `tools/gate/mutants.d/nc77-markon-seal.toml`.
- `tools/gate/gate.py` (`seam.seal`): `seal_holes` detects `_` (as `Variant.<idx>`) and `..` in tuple enum and tuple struct patterns (handling `&`, `mut`, `ref`, nested patterns, and or-patterns); `seal_scopes` skips `#[test]` functions; `Rule` supports multiple probes, adding a second probe on `seam.seal` that replays `Where::MarkOn(_, landmark)` on `crates/ng-contract/src/law.rs`, plus 8 new tuple-pattern cases in `SEAL_CASES`. Extracting `guard_digest` in `crates/ng-contract/src/compile.rs` removes the obsolete `compile::bind` `seal_skip` from `tools/gate/paths.toml`, and folding `timed` into `match window` in `crates/ng-contract/src/lens.rs` removes the duplicate `if let Window::Time(_)` check without changing any sealed byte.

### Box 4: Pin-move inventory (zero numerical values move)

Only `ModelHash` and downstream ledger seals (`Origin` -> `RecordHash`) of assemblies containing `Kernel::at_landmark` move; `ConservedBasis`, `ParameterPacket` (`named` / `SMOKE_PACKET`), row/column/nonzero counts, and all numerical trace lines are unchanged bit for bit:

- `crates/ng-validate/tests/trace.rs` (4/4 passing with all 30 numerical trace lines unchanged):
  - `trace.rs:113` slice `model_hash`: `07ff0687d1f7f3e8b0583d7fc6aacde48f92a34e4e01cb4b779cf9412718a2e8` -> `50049577ff508d5f51e0a03f764a09108db57bb27699cb1c44bf4f00c04c804e` (sealing `Where::MarkOn`'s set and tag `8` changes the slice's `ModelHash`).
  - `trace.rs:126` reference 1 s `sealed`: `da7ad6b3adde19bfa6822997099d47d39cf23171093d48d6bee20f466eafceba` -> `e55ac1f080d52cb179f0e51370b6c97c2dcc2e105fffb8cb9c7755c90124b693` (ledger chain follows the slice's new `ModelHash`; all 10 trace rows stay identical).
  - `trace.rs:145` `ng_solver` 1 s `sealed`: `1a3daf2b7e51928122bd7fab2cb0c60d1336de56567662051bc8f2027d21ec5d` -> `0fcc648e41065a18774ae0fb26b073753541693f710bfc286f4f26e56c36cd0e` (ledger chain follows the slice's new `ModelHash`; `named` and all 10 trace rows stay identical).
  - `trace.rs:164` doubled-core 1 s `sealed`: `44e280948139edf433051c0b5439d5afdb4419f7ce4f6bf9670ec32f438b43c1` -> `3712d3f46dc1ba7aa239b7737896a4d9d2cae2694a0ad0be99a5c9d5a02a73f2` (ledger chain follows the slice's new `ModelHash`; `named` and all 10 trace rows stay identical).
- `tools/generative-physiology/driver/src/smoke.rs` (`SMOKE_PACKET` at line 11 and `SMOKE_HEAD_NS` at line 13 do not move):
  - `smoke.rs:12` `SMOKE_SEAL`: `1a3daf2b7e51928122bd7fab2cb0c60d1336de56567662051bc8f2027d21ec5d` -> `0fcc648e41065a18774ae0fb26b073753541693f710bfc286f4f26e56c36cd0e` (identical to `trace.rs:145`).
- `crates/ng-validate/tests/body.rs` (counts, conserved basis, and stated packet do not move):
  - `body.rs:982` whole-body `model hash`: `1921a8f674b67c89940285032e62867bea5fcbaf1e04d915470be7fd87f08a0f` -> `0e1f7e2f8ec4dc5707065538c02397f1dadc8d00d14fa2ff5ac5dbe9b75ddc0a` (sealing `Where::MarkOn`'s set and tag `8` changes the whole body's `ModelHash` without moving counts or conserved basis).
- `crates/ng-validate/tests/body_run.rs` (`PACKET`, steps, and all numerical expect blocks do not move):
  - `body_run.rs:21` `ADMITTED_SEAL`: `efcaba5efec11c5d059d858703f6b683ea4b2345a8c115e1a2f83503d1285862` -> `ebe7a7fe7328a98269e32e0b824f1c3ac15b6ce9c16b015820a8dda362a4c5cb` (whole-body admitted record seal follows the whole body's new `ModelHash`).
  - `body_run.rs:2115` 1 s `seal`: `67a2e9a0ae1c5768744addcc51eefd2a6aede0b36547870b920a8f4f6b038b77` -> `ecd847eb4f2a433880672c748f62d4896a99b20ea94bb5fde00f732cf8a26dfc` (1 s run record seal follows the whole body's new `ModelHash`; `packet`, `steps`, and `viscosity` stay identical).
- Verified unmoved: `arena_body` (10/10), `body_policy` (9/9), `operators`, `prior_shape`, `replay` (84/84), `history_trim` (27/27), `ng-contract --lib` (257/257), and `ng-contract --test model_hash`.
