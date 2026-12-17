# AGENTS: working in the Nightingale repo

The team contract is `~/memory/AGENTS.md`. This file adds what is specific here. Every session loads it, so it stays an index of rules and pointers. The docs in this repo carry no dates and no progress notes. Where the work stands is in the vault's project master, and the tickets are in `.scratch/`.

## What this repo is

The native Rust engine for one simulated patient. Read `docs/srs.md` first: it binds, and every lower doc yields to it. `docs/adr/` holds the decision records, one series from 0001. `docs/architecture/solver-contract.md` is the design the crates build against, `docs/atlas/` maps the 13 systems, `GLOSSARY.md` defines the words, and `docs/governance.md` says what may enter the repo. Pulse-era work lives in nightingale-pulse: read it only at the commit [0001](docs/adr/0001-native-engine-repo.md) names, cite its records as pulse 000N with a permalink, and never depend on it to build or run. `clinical-workspace/` is a TypeScript prototype of the clinical workspace that replays one recorded run, and it never builds or runs the engine.

## Lines of work

| Line | Start at | Tickets |
|---|---|---|
| The engine, to the first milestone (SRS invariant I19) | `docs/srs.md`, then `docs/architecture/solver-contract.md` | `.scratch/foundation/map.md` is the route, `.scratch/native-contract/issues/` holds the crate tickets, and `.scratch/body/map.md` plans the 13 systems |
| The reference man's sourced numbers | `data/`, held by `tools/verify.d/30-data.sh` | `.scratch/research/map.md` |
| The clinical workspace prototype | `clinical-workspace/` and the `verify-clinical-workspace` skill | `.scratch/clinical-workspace/map.md` |
| Generative physiology, a learned model that the engine teaches | `tools/generative-physiology/` | `.scratch/generative-physiology/map.md` |
| The evidence library, an index of the literature | Its store is outside the repo | `.scratch/evidence-library/map.md` |

## Rules

- **Load justification.** Every artifact must justify why an agent loads it, and a file no agent needs is removed. The caps on this file (60 lines) and the README (40) apply that rule.
- **Speak the glossary.** Use `GLOSSARY.md`'s words. Its _Avoid_ lines name the words not to use. A new or renamed term lands in the glossary in the same PR. State, chart entries and observations are different kinds of fact and never merge (SRS rule 1).
- **Nonclinical first.** Test values are obviously synthetic. Clinical values enter only in a reviewed packet or healthy-range set, and cited, clinically reviewed literature with a stated tier attests each one. The one exception is a labeled inference record that names the search that found no source: it may fill a parameter or a number of the patient's day, adjust a sourced healthy range or within-subject variation by a sourced shift, or set the within-subject variation of an amount no method can measure from its sourced flows, and it never sets an anchor (records 0003 and 0004). People review the software, in the role of developer reviewer, and a licensed clinician may review and sign off clinical content (SRS rules 12 and 16).
- **Human gates are exact-scope.** A release is a `ready-for-human` ticket, routed around, never faked. Anchor attestation and source admission are citation checks.
- **Comments.** Only a non-obvious why or a cited physiological source or anchor. Run pstack `/no-comments` on code PRs.
- **Types.** Physical quantities are dimensioned types, never a bare `f64` across a crate boundary. Systems never own amounts, and illegal states are unrepresentable. Each type rule has a compile-fail test.
- **Behavior.** Only checks drawn from anchors and requirements judge physiology, never a previous run's output. An expect-test trace on a synthetic fixture pins each physiology slice to show change, not correctness: it fails until the PR updates it and explains the change.
- **Held by checks, not prose.** Each rule in this table has a check that fails when the rule breaks.

| Rule | Held by |
|---|---|
| Docs hygiene and the line caps. In the foundation, native-contract, body and research efforts and in `docs/architecture/` and `docs/atlas/`: body ticket 01 is cited by row ID, never by line number (in the crates and the gate's tables too), a ticket holds no pull request report, a wayfinder map no status note, and no Markdown file's count of lines over 2,000 characters rises | `tools/verify.d/10-docs.sh`, whose probe refuses each form of line citation |
| The sketch and its compile-fail doctests | `tools/verify.d/20-sketch.sh` |
| The census, for each assembly: the slice's mapped and listed unmapped arrows keep their counts, the whole body accounts for every arrow field by field with each held field's one holder, an end of its arrow, and reason, and the crate's rows match the coupling map's arrows | the const checks in `crates/ng-contract/src/catalog.rs` with `crates/ng-contract/tests/census.rs`, and `docs/architecture/solver-contract-sketch/evidence/census-check.py` from `20-sketch.sh`, which counts both |
| Speciation's readers: one row for each reader and set, each quantity wired by a body ticket or held by its reader with a reason, the crate's rows match the coupling map's table, and compile refuses a read no row wires | the const checks in `crates/ng-contract/src/catalog.rs` with `crates/ng-contract/tests/census.rs` and `src/speciated.rs`, and `census-check.py` from `20-sketch.sh` |
| Read grants: the crate's projected fields and effect readers match the coupling map's table row by row, each naming the body ticket that builds its reading law, and compiling a body refuses a read of a store's temperature that no grant allows at its place, and an effect read by a card the effect readers' table lists off that card's row | `census-check.py` from `20-sketch.sh`, and `check_granted` in `crates/ng-contract/src/compile.rs` with the refusal tests in `src/publication.rs` and `src/sweat.rs` |
| Each compile-fail test fails with the error code it declares, in the crates and the sketch | `tools/gate/gate.py codes`, from `10-rust.sh` and `20-sketch.sh` |
| The pinned toolchain | `tools/verify.d/01-toolchain.sh` |
| Crate names and allowed dependencies come from the contract's crate table. No crate from outside the workspace enters the physiology closure, no crate names a host service but the one call that a test's `host_allow` entry in `tools/gate/paths.toml` lets that file make, written whole outside every attribute, `macro_rules!` body and bracket opened right after a `!` in a file whose names, numbers and punctuation are ASCII, and no crate has a build script, an include, a feature or its own clippy config | `tools/verify.d/05-seam.sh`, and `10-rust.sh` checks that its scan read every doctest |
| No unsafe code, host libm, hash order, wall clock or sockets, through the workspace lints and `clippy.toml` | `tools/verify.d/10-rust.sh`, whose bans probe proves each entry and that every stable float method is banned or exact |
| No bare `f64` across a crate boundary | `tools/verify.d/15-f64.sh` |
| A comparison of ledger values fails closed on a NaN: `Compensated` has only `at_most` | the compile-fail doctest in `crates/ng-contract/src/lib.rs` |
| A core's floor is a `NonZeroU64`, so no door refuses a zero one | the compile-fail doctest in `crates/ng-contract/src/lib.rs` |
| A seal or digest names every field it holds: one it leaves out with `name: _` has a `seal_skip` entry and its reason in `tools/gate/paths.toml`, and `..` hides none | `tools/verify.d/05-seam.sh` (`seam.seal`), whose probe replays the layout's skipped `judged` |
| A test that once missed a mistake keeps seeing it: each row under `tools/gate/mutants.d/` still applies, and a change to a row's code or test replays the row | `tools/verify.d/40-mutants.sh` |
| Each row of §7's must-fail table has an entry in `tools/gate/must-fail.toml` naming the tests of its gate, through mutant rows each test must fail under, or its compile_fail doctests | `tools/verify.d/05-seam.sh` (`seam.must-fail`), with the mutants replayed by `40-mutants.sh` and the doctests' codes by `gate.py codes` |
| Records in `data/` hold closed fields and capped text, tier rules and locators; an anchor names a method and window and rests on no inference; a derivation recomputes with dimensions; each identity closes | `tools/verify.d/30-data.sh`, whose probes refuse a record built to break each rule |
| Comments | the `/no-comments` report |

## Verify and merge

Run the `verify-nightingale` skill on the PR's current head. Its proof block must show `full_proof: yes`. A docs-only PR is one whose proof block shows `gate_scope: docs-only`, because every changed path is under `docs/`, is a root Markdown file or is a Markdown file under `.scratch/`. It merges on that proof plus `MERGEABLE`, and reviews on it are informational. A code PR also needs a `/no-comments` report and no open review thread; a local `codex review` on Omarchy is one advisory pass on the head to be merged, and a finding holds the PR only when it comes with a failing test, a repro, a checker counterexample or a quoted line plus the source text it contradicts; the author fixes or rebuts each finding in one line, the merger decides, and review does not rerun. A PR that changes clinical content or sourced data also needs a source check against the cited source. Codex is never requested through GitHub. The skill's `ensure-prereqs.sh` turns on a pre-push hook that runs `tools/verify --changed`, and that run is never proof. A push voids the proof. Machine-state reruns `tools/verify` on the candidate merge. The developer reviewer reviews any PR as they see fit.

## Tracker and handoff

Tickets are local Markdown in `.scratch/`, and `docs/agents/issue-tracker.md` says how to read them and how to list the frontier. Write `nightingale-pulse#N` or `nightingale#N`, never a bare `#N`. A handoff goes in the PR and in `vault-log`: paths changed, commands run with results, synthetic or clinical status, evidence hashes and the next step.

## Agent skills

Issue tracker, triage labels and domain docs: `docs/agents/`. The verify skills: `.agents/skills/verify-nightingale/` proves a change for merge, and `.agents/skills/verify-clinical-workspace/` drives the workspace prototype.
