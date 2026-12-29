# Rules held by checks

Each rule here has a check that fails when the rule breaks. Load this when a `tools/verify` step fails or before changing a check.

| Rule | Held by |
|---|---|
| Docs hygiene and the line caps. In the foundation, native-contract, body and research efforts and in `docs/architecture/` and `docs/atlas/`: body ticket 01 is cited by row ID, never by line number (in the crates and the gate's tables too), a ticket holds no pull request report, a wayfinder map no status note, and no Markdown file's count of lines over 2,000 characters rises | `tools/verify.d/10-docs.sh`, whose probe refuses each form of line citation |
| The sketch and its compile-fail doctests | `tools/verify.d/20-sketch.sh` |
| The census, for each assembly: the slice's mapped and listed unmapped arrows keep their counts, the whole body accounts for every arrow field by field with each held field's one holder, an end of its arrow, and reason, and the crate's rows match the coupling map's arrows | the const checks in `crates/ng-contract/src/catalog.rs` with `crates/ng-contract/tests/census.rs`, and `docs/architecture/solver-contract-sketch/evidence/census-check.py` from `20-sketch.sh`, which counts both |
| Speciation's readers: one row for each reader and set, each quantity wired by a body ticket or held by its reader with a reason, the crate's rows match the coupling map's table, and compile refuses a read no row wires | the const checks in `crates/ng-contract/src/catalog.rs` with `crates/ng-contract/tests/census.rs` and `src/speciated.rs`, and `census-check.py` from `20-sketch.sh` |
| Read grants: the crate's projected fields and effect readers match the coupling map's table row by row, each naming the body ticket that builds its reading law, and compiling a body refuses a read of a store's temperature that no grant allows at its place, and an effect read by a card the effect readers' table lists off that card's row | `census-check.py` from `20-sketch.sh`, and `check_granted` in `crates/ng-contract/src/compile.rs` with the refusal tests in `src/publication.rs` and `src/sweat.rs` |
| Each compile-fail test fails with the error code it declares, in the crates and the sketch | `tools/gate/gate.py codes`, from `10-rust.sh` and `20-sketch.sh` |
| The pinned toolchain | `tools/verify.d/01-toolchain.sh` |
| Crate names and allowed dependencies come from the contract's crate table. No crate from outside the workspace enters the physiology closure, no crate names a host service outside a `tests/` file whose bytes hash to its `host_allow` entry in `tools/gate/paths.toml`, and no crate has a build script, an include, a feature or its own clippy config | `tools/verify.d/05-seam.sh`, and `10-rust.sh` checks that its scan read every doctest |
| No unsafe code, host libm, hash order, wall clock or sockets, through the workspace lints and `clippy.toml` | `tools/verify.d/10-rust.sh`, whose bans probe proves each entry and that every stable float method is banned or exact |
| No bare `f64` across a crate boundary | `tools/verify.d/15-f64.sh` |
| A comparison of ledger values fails closed on a NaN: `Compensated` has only `at_most` | the compile-fail doctest in `crates/ng-contract/src/lib.rs` |
| A core's floor is a `NonZeroU64`, so no door refuses a zero one | the compile-fail doctest in `crates/ng-contract/src/lib.rs` |
| A seal or digest names every field it holds: one it leaves out with `name: _` has a `seal_skip` entry and its reason in `tools/gate/paths.toml`, and `..` hides none | `tools/verify.d/05-seam.sh` (`seam.seal`), whose probe replays the layout's skipped `judged` |
| A test that once missed a mistake keeps seeing it: each row under `tools/gate/mutants.d/` still applies, and a change to a row's code or test replays the row | `tools/verify.d/40-mutants.sh` |
| Each row of §7's must-fail table has an entry in `tools/gate/must-fail.toml` naming the tests of its gate, through mutant rows each test must fail under, or its compile_fail doctests | `tools/verify.d/05-seam.sh` (`seam.must-fail`), with the mutants replayed by `40-mutants.sh` and the doctests' codes by `gate.py codes` |
| Records in `data/` hold closed fields and capped text, tier rules and locators; an anchor names a method and window and rests on no inference; a derivation recomputes with dimensions; each identity closes | `tools/verify.d/30-data.sh`, whose probes refuse a record built to break each rule |
| Comments | a comment audit matching `AGENTS.md`'s Comments rule (`tools/gate/gate.py` `comments-only` for comment-only PRs) |
