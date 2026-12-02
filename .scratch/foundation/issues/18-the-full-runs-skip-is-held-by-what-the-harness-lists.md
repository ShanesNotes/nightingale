# 18: The full run's skip is held by what the harness lists

Type: task
Status: resolved
Claimed by: f18
Blocked by: none

**Why.** The first milestone (SRS invariant I19) holds one healthy adult stable for 48 simulated hours, and every law on the way is held by the gate. The full run leaves out each ignored test a `full_skip` entry of `tools/gate/paths.toml` names, by `--exact --skip <entry>`. A skip that takes a second test is a test the gate silently stops running. A skip that misses the entry's own test runs it for hours.

**What happens.** The rule `seam.full-skip` held each entry by reading the source, and a scan does not see what the test harness sees. It passed a test a macro makes with the entry's name, a tests file another test file takes in with `mod`, an inner `#![ignore]` before an ordinary test, a raw identifier (`r#type` against an entry `type`), and two names that differ only by a character the compiler folds (the Kelvin sign for `K`). Three of these were shown on trees the scan passed.

- [x] The merge run and the full run take three listings from the harness over the run's packages: every test, every test under the full run's skip, and the ignored tests. A `gate.py` command passes only if the skip leaves out exactly the entries' tests, each one test, each ignored
- [x] The source scan, its probes and its cases go, with every line that names them; the registry's own parsing of an entry stays
- [x] A case for each way an entry can go wrong, red without the check: an entry that names no listed test, an entry whose test is not ignored, a second test of the entry's whole name in another test binary, and the three constructs the scan passed
- [x] The Answer gives the listing's measured cost and what the check does not see

**Non-goals:** a second entry in the registry, and the generative-physiology driver's tests, which run with no skip.

## Answer

**What the check does.** `tools/verify.d/10-rust.sh` takes three listings with `cargo test --locked <the run's packages> -- --list`: every test, every test under the full run's own skip arguments (`--include-ignored --exact --skip <entry> ... --list`), and `--list --ignored`. They land in `target/gate/full-skips/`. `python3 -I tools/gate/gate.py full-skips EVERY SKIPPED IGNORED CRATE...` reads them as multisets of whole names, refuses a listing whose binary count lines do not add up, and passes only if:

- for an entry whose crate the run lists, the skip takes exactly one test of its whole name, and that test is ignored;
- for an entry whose crate the run does not list, the skip takes no listed test, since such a test is another crate's and the full run's skip would take it beside the entry's own;
- the skip takes no test that no entry names;
- no test left after the skip ends in `::<entry>`, as the entry's test does when another test file takes its file in with `mod`.

A pass prints one line, such as `10-rust: the skip leaves out 1 of 2060 listed tests, each an entry's ignored test: the_set_points_daily_swing_shows_in_core_temperature`.

**Which runs hold it.** The full run checks before its tests, after a `--no-run` build of them, so a skip that misses the entry fails before the day-long test starts. The merge run, which is the proof, checks after its own tests, with the full run's skip arguments, so its fail-fast order stays and a bad entry fails the proof. The changed run (`tools/verify --changed`) takes no listing, so it does not see a bad entry.

**What the measure showed.** On a scratch crate, `--list` prints each test's whole name as the run sees it: `tests::in_module` for a test in a module, `src/lib.rs - one (line 5)` for a doctest, `r#type` for a raw identifier, and ASCII `K` for a Kelvin sign. It honours `--exact --skip` and `--ignored`, and `--include-ignored` changes no listing. A test under an inner `#![ignore]` lists as ordinary. On the workspace at its base, each listing took about 2.6 s after a build, 2.5 s of it rustdoc reading the crates, so the three cost about 8 s a run. Two runs of each listing were identical: 2,060 tests, 2,059 under the skip, 2 ignored. The listing builds nothing the run's own calls do not: a merge run splits its calls only when every target is a lib or a test, so its calls build what a default call builds.

**The cases.** `list_cases` in `gate.py`, run by `05-seam`, drives `10-rust.sh` on twelve trees of one small crate, with real `cargo` for the build and the listings and stubs for every other call. They cost about 7.5 s together. In full mode: the entry's ignored test taken once (passes); an entry that names no listed test; an entry whose test is not ignored; a second test of the entry's whole name made by a macro in another binary; an inner `#![ignore]` before an ordinary test; a raw identifier; a character the compiler folds; a tests file another test file takes in with `mod`. In merge mode: the entry's ignored test taken once (passes); an entry that names no listed test; an entry of a crate the run does not list with a listed test of its whole name; and the same with no such test (passes). With both listing phases taken out of `10-rust.sh` every case is red, and with the comparison emptied every refusing case is red. `skip_cases` holds each listing call's arguments in the full and merge runs, and that the changed run makes none.

**Three decisions.**

- *The owning crate.* The check holds each entry to the run's whole listing, not to its own crate's tests. A listing is one call over every package and names no package for a test, and the skip itself takes from every binary of the call, so the whole listing is what the run will do. The row decides only what a run can judge: whether the entry's crate is among the listed packages. A test registered under the wrong crate's row passes a run that lists both crates, and that changes nothing a run does. A listing package by package would show it at one call per crate for each listing, 45 calls against 3 on 15 crates.
- *A fn that is not a test, with the entry's name.* The refusal goes. The harness lists no such fn and `--skip` cannot take it. The scan needed the refusal only because a `pub` before a fn hid its attributes from the scan, so it could not tell a test from a helper.
- *Placement directly under `tests/`.* Nothing of it is left. The scan needed it because only at the top of a binary's root file is a test's whole name its fn's name. The listing prints the whole name itself, so a test elsewhere either lists under the entry's whole name and is held like any other, or the skip takes nothing and the check refuses the entry.

**What the check does not see.** The changed run checks nothing. The driver's tests (`tools/generative-physiology/driver`) run with no skip, so the check does not read them. A test under the wrong crate's row, as above. A run that does not list an entry's crate holds only that no listed test has its name; today `ng-validate` depends on every other crate, so every merge run that tests a crate lists it. The `::<entry>` rule also refuses a test of another module that happens to end in the entry's name, which is stricter than the run needs.
