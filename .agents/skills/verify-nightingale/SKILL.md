---
name: verify-nightingale
description: >-
  Run tools/verify, Nightingale's merge gate, and record a proof block before calling a change
  done or asking for a merge. Use for a local verify, for reading a green or red log, and for the
  docs-only proof a docs PR merges on.
---

# Verify Nightingale

Load this skill before claiming a change works or asking for a merge.

## Quick commands

```bash
.agents/skills/verify-nightingale/ensure-prereqs.sh         # once per clone: toolchain + pre-push hook
.agents/skills/verify-nightingale/prove.sh [log]            # merge proof from a clean checkout of PR head
bash tools/verify --changed                                 # fast local check (never proof)
bash tools/verify.d/10-docs.sh                              # standalone docs hygiene check
bash tools/verify.d/30-data.sh                              # standalone data and frontier check
python3 -I tools/mutate.py tools/gate/mutants.d/<f>.toml --check --only <row>
```

Besides the pinned toolchain in `rust-toolchain.toml` and Python 3.11 or newer, `50-workspace` needs Node 24 or newer with npm on the plain `PATH`, and the npm registry for `npm ci`.

`ensure-prereqs.sh` sets `core.hooksPath` to the relative path `tools/gate/hooks`, so each worktree runs its own checkout's hook. It leaves an existing `core.hooksPath` or an active hook in `.git/hooks` alone and says so. `git config --unset core.hooksPath` turns the hook off, and `git push --no-verify` skips it for one push.

`prove.sh` runs `tools/verify`, hashes the whole log and prints a proof block. Paste the block into the PR. Its `commit` line must be the PR head.

## Read the proof block and fail closed

`full_proof: yes` needs `verify_exit: 0`, the final line `verify: OK`, a `gate: mode=merge` plan line, `worktree: clean` and `head_unchanged: yes`. So a block can go in a public PR, it names the log by file name, says only whether a target dir was set, and shows its final line, its reason and the log's last 40 lines with the checkout written as `.`, and the target dir and the home directory, as given and as resolved, as `<target>` and `~`; the hash covers the log as written. The `gate_scope` and `gate_base` lines copy the plan line, and `gate_scope: docs-only` marks the docs-only proof that `AGENTS.md` names. Exit 2 means `tools/verify` passed but the run is not proof; the `reason` line says why.

If a prerequisite is missing, a step exits non-zero, the log cannot be hashed, or the commit differs from the PR head, the claim is not proven. Do not claim green, hide the failing step or rerun only that step and cite it. A later `prove.sh` run on the same head can replace the proof; a push voids it.

## Three runs, one proof

`tools/gate/gate.py` plans each run from the changed paths and `tools/gate/paths.toml`. The runner then runs the steps the plan selects from `tools/verify.d/`, in the order of the step list below: the cheap steps, then `40-mutants`' first part, then `10-rust`, then `40-mutants`' rest, then `50-workspace`. Before it asks for the plan, the runner refuses a step file that its order does not place. A run stops at its first failure, so a red run reports only that one, and a change with two faults needs a second run to show the second. A green run still runs every step the plan selects and every mutant row.

- `tools/verify` is the merge run and the only run that is proof. It diffs the working tree against `git merge-base HEAD origin/main` without fetching, since a stale `origin/main` only gives an older base and a wider run, and covers the crates the change touches, every crate that depends on them and each registered smoke test.
- `tools/verify --changed` is the changed run that the pre-push hook takes. It covers only the crates the change touches, skips the probes that compile, and ends with `verify: OK for changed paths only`, which is not proof.
- `tools/verify --full` is the full run that the nightly takes. It runs every step over every crate, ignored tests included but those a `full_skip` entry of `tools/gate/paths.toml` names, which it skips by whole name, and every mutant baseline. Before its tests, its `10-rust` builds them and checks, from three listings the test harness prints, that the skip leaves out each entry's one ignored test and no other. The merge run's `10-rust` makes the same check after its own tests, with the full run's skip arguments, so a bad entry fails the proof. The merge run skips no test, and `tools/verify --changed` skips none and makes no such check.

`--base REV` sets the base of a merge or changed run.

The engine's speed is in none of these runs, because a wall clock cannot gate a merge. `python3 -I tools/bench/run.py` times the engine on demand, and its header says how to read and compare the numbers.

A ticket's own mutation sweep is in none of them, because its table is written for one change. `python3 -I tools/mutate.py` breaks one rule at a time on a commit and reports whether a test notices, and its header says how to write a table and read the verdicts. A row that once survived a sweep and is caught now belongs in a `.toml` file under `tools/gate/mutants.d/`, which `40-mutants` replays in filename order.

A comment pass proves itself apart from them: `python3 -I tools/gate/gate.py comments-only [--base REV]` passes only when every changed path is a Rust file whose code tokens, and each doctest's tokens and fences, match the base, by default the merge-base with `origin/main`. It reads tokens with `gate.py`'s lexer, which follows rustc where a space or a comment could move a token's edge but is not rustc, and doctests as `05-seam`'s host scan and rustdoc's hidden lines do; `10-rust` refuses a doctest that scan cannot read, and a comment PR still runs the whole gate. A local Codex pass is recorded in its rollout: `python3 -I tools/codex-provenance.py` prints the model and effort each pass ran with, and its header says what it reads and when it fails.

## Red-gate triage

See `docs/agents/checks.md` for the full rule-to-check table. Common failures:

| Failing step | Usual causes and where to look |
|---|---|
| `10-docs` | Em dash, ISO date, `TODO`/`FIXME`/`TBD`, status heading or text, dead relative link or backticked repo path, line cap (`AGENTS.md` 60, `README.md` 40), body 01 line citation instead of row ID, or SRS/Glossary mismatch |
| `05-seam` | Missing crate row in `docs/architecture/solver-contract.md` or `tools/gate/paths.toml`, unlisted `seal_skip` or `host_allow`, `std` host service in a crate, or missing `tools/gate/must-fail.toml` pairing |
| `15-f64` | Bare `f64`/`f32` in public API without a justified `f64_allow` row in `tools/gate/paths.toml` |
| `30-data` | Schema, tier, locator, length cap, closure identity mismatch in `data/`, or unparseable `Blocked by:` / `Data:` line in `.scratch/` |
| `40-mutants` | Mutant patch `NOT APPLIED` (line drifted) or `SURVIVED` (test no longer catches fault); check with `python3 -I tools/mutate.py <table.toml> --check --only <row>` |
| `10-rust` | `rustfmt`, `clippy -D warnings`, banned float/host call in `clippy.toml`, compile-fail error code mismatch (`gate.py codes`), `full_skip` mismatch, or broken `tools/bench` / `tools/generative-physiology/driver` |

## The steps

In run order:

- `01-toolchain.sh`: rustc and cargo match the channel in `rust-toolchain.toml`, rustfmt and clippy answer, rust-src is installed, and python3 is 3.11 or newer.
- `05-seam.sh`: the workspace against the contract's crate table (names, allowed dependencies and the physiology closure), the rules that keep each crate's build and tests inside its own directory, a must-fail probe for every rule, and the plan, scan, comment, sweep and run-order cases. Because no crate's build or tests can read a file outside its own directory, a run may skip the crates a change does not reach, and a docs-only change may skip them all.
- `10-docs.sh`: the docs hygiene rules in `docs/governance.md`.
- `15-f64.sh`: no bare `f64` or `f32` in the public API of a planned crate unless its `paths.toml` row allows the item with a reason, then a probe crate the scan must flag exactly.
- `20-sketch.sh`: the solver-contract sketch built with warnings denied, every doctest, the error code of each compile-fail doctest through the same `gate.py codes`, and the coupling census.
- `30-data.sh`: every rule in `tools/gate/data.py` over `data/` and each `Data:` line in `.scratch/`, then a must-fail probe for every rule on a synthetic base the tool holds, then `tools/frontier`'s selftest, which reads every `Blocked by` shape on a synthetic tracker.
- `40-mutants.sh first`: every row under `tools/gate/mutants.d/` still applies, then, in a merge run with a base, `tools/mutate.py` replays the rows the change adds or edits and the rows whose `path` it changes. The changed run only checks that the rows apply.
- `10-rust.sh`: `cargo fmt`, clippy with warnings denied and the tests over the planned crates. When the plan names a `first` target, the tests run in three calls: the test targets the change adds or edits, then the library tests and the other test targets, then the doctests, so each test binary still runs once. The plan names one only in a merge run with a base whose planned crates each have a library and otherwise only test targets, with tests and doctests on; any other run makes one call. Then three checks: every doctest rustdoc lists must be one `05-seam`'s host scan read, every `compile_fail` doctest must fail with the error code its marker declares (`gate.py codes`, which reruns the doctests in a copy with the markers removed, since stable rustdoc does not check codes), and the bans probe requires clippy to reject a use of every `clippy.toml` entry and every stable `f64` and `f32` method in the toolchain's rust-src to be banned or named exact. Outside the changed run it then compiles `tools/bench`, which sits outside the workspace, so a rename that breaks the bench fails the run. It formats the teacher driver, `tools/generative-physiology/driver`, also outside the workspace, in every run, and outside the changed run lints, tests and compiles it; a full run adds its ignored tests. Every run then runs the generative study's tests on synthetic fixtures (`gp.py selftest`), and a full run adds their pass through a release build of the driver.
- `40-mutants.sh rest`: `tools/mutate.py` replays the run's other rows: in a full or everything run every row the first part did not run, and in a merge run the rest of the rows whose path, crate `Cargo.toml`, or test target's source or test file changed since the base (`--test <bin>` matches its own file, imported local helpers and shared helper subdirs under `tests/`, `--lib` matches its module or `lib.rs` and fails closed to `src/`, `--doc` matches `src/`). Each row runs once; when at least 4 rows run on a reflink-capable filesystem, `tools/mutate.py` builds once in lane 0, clones into `K = min(4, max(1, cpus // 3))` isolated lanes under `target/mutate/lanes/` with bounded `CARGO_BUILD_JOBS`, flushes verdicts in exact table order, and removes the lanes on exit. In a merge run it skips the baseline of each test that `10-rust` passed whole on this commit with the same build settings, from the record `10-rust` writes in `target/gate/`, and builds that test instead, so a tree that does not build in the sweep's extract still stops it. `10-rust` writes the record only when the checkout holds nothing outside its commit but the build outputs a proof's clone holds, no tracked file is marked assume-unchanged or skip-worktree, no Cargo config sits in `target/.cargo`, `target/mutate/.cargo`, `target/mutate/lanes/.cargo` or a lane directory, and no file carries an `export-ignore` or `export-subst` attribute. The sweep drops the record when the checkout holds a changed or untracked file by then, refuses an extract that lacks a tracked path, and runs the baseline of a row caught at build or over its limit. A row's limit is twice its test's baseline time in the same sweep and never under 420 s or the row's own optional `budget`, a baseline's is four times its budget (at least 1,680 s), and each verdict line names the row's limit. A `--release` or doctest baseline, a crate `10-rust` did not test whole and a record from another commit or other settings run the baseline, and so does every baseline in a full run, in the first part and in a hand run of `tools/mutate.py`. Both parts run through `gate.py mutants`. The check that every row applies, and each sweep, stops at its first row in table order that does not apply or is not CAUGHT, and prints that row's verdict and the number of rows the run did not run; a sweep that ends with no verdict prints that it failed.
- `50-workspace.sh`: Node 24 or newer and npm answer, then in `clinical-workspace/` a clean `npm ci` with install scripts off, the type check, the tests (the chart's on PGlite, in-process) and a build of both pages into a temporary directory removed on exit. It times its phases as `time: 50-workspace <phase> <n> s`: install, typecheck, test and build.

A new step is an `NN-name.sh` file in `tools/verify.d/`, named in `tools/gate/paths.toml` and placed in the run order in `tools/verify`; `registration.steps` refuses a step that no run selects, and `tools/verify` refuses one its order does not place. A step times its own phases by appending `time: <step> <phase> <n> s` lines to the file that `$NG_GATE_TIMES` names, as `10-rust.sh` does.

## Read the gate lines

Every log opens with the plan:

    gate: mode=merge scope=affected base=<sha> reason=crates/ng-record/src/lib.rs
    gate: crates=ng-observe ng-record ng-validate smoke=none
    gate: first=none
    gate: steps=01-toolchain 05-seam 10-rust 15-f64

The scope is `docs-only` when every changed path is a regular file under `docs/`, a root Markdown file, a Markdown file under `.scratch/`, or a Markdown file under `.agents/skills/`. It is `everything` when there is no base, nothing changed, or a path runs everything, such as a toolchain, Cargo, gate, `.claude/` or `verify-nightingale` script file or a path no rule names; mutant tables under `tools/gate/mutants.d/*.toml` stay `affected` and select `05-seam`, `10-docs` and `40-mutants`, so `40-mutants first` replays any added or edited rows and `40-mutants rest` replays touched rows without escalating the run to `everything`. Otherwise it is `affected`. The `reason` field says what decided the scope. `first` names the test targets the change adds or edits, and it is `none` outside a merge run with a base, and when a planned crate lacks a library, has a target of another kind, or turns tests or doctests off. Each step prints `== <step>`, `40-mutants` prints `== 40-mutants.sh first` and `== 40-mutants.sh rest`, and a step the plan skips adds `(not selected)`. A failing step ends the log with `verify: <step> failed`. Just before its final line, a run that passes lists the whole seconds each step took as `time: <step> <n> s`, with `40-mutants`' parts as `time: 40-mutants first <n> s` and `time: 40-mutants rest <n> s` ahead of its total. Ahead of its own line, 10-rust lists its phases as `time: 10-rust <phase> <n> s`: fmt, clippy, test (`test first`, `test` and `test doc` when the plan names a `first` target), each smoke test, doctests, codes, driver-fmt, and outside the changed run bans, bench, driver-clippy, driver-test and driver, then study, and in a full run study-real. The times only report and gate nothing.
