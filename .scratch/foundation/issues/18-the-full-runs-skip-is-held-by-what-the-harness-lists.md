# 18: The full run's skip is held by what the harness lists

Type: task
Status: claimed
Claimed by: f18
Blocked by: none

**Why.** The first milestone (SRS invariant I19) holds one healthy adult stable for 48 simulated hours, and every law on the way is held by the full run of the gate. That run leaves out each ignored test a `full_skip` entry of `tools/gate/paths.toml` names, by `--exact --skip <entry>`. A skip that takes a second test is a test the gate silently stops running. A skip that misses the entry's own test runs it for hours.

**What happens.** The rule `seam.full-skip` holds each entry by reading the source, and a scan does not see what the test harness sees. It passes a test a macro makes with the entry's name, a tests file another test file takes in with `mod`, an inner `#![ignore]` before an ordinary test, a raw identifier (`r#type` against an entry `type`), and two names that differ only by a character the compiler folds (the Kelvin sign for `K`). Three of these were shown on trees the scan passed.

- [ ] In full mode, before the tests run, `10-rust` takes three listings from the harness over the gate's packages: every test, every test under the run's own skip, and the ignored tests. A `gate.py` command passes only if the skip leaves out exactly the entries' tests, each one test, each ignored
- [ ] The source scan, its probes and its cases go, with every line that names them; the registry's own parsing of an entry stays
- [ ] A case for each way an entry can go wrong, red without the check: an entry that names no listed test, an entry whose test is not ignored, a second test of the entry's whole name in another test binary, and the three constructs the scan passed
- [ ] The Answer gives the listing's measured cost and what the check does not see

**Non-goals:** a second entry in the registry, and the generative-physiology driver's tests, which run with no skip.
