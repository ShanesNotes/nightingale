# 02: The chart as a tree of text files

Type: task
Status: resolved
Blocked by: 01

**What to build:** One more view of the chart: a tree of plain text files for one patient. A reader that has only file tools (list, read, search) works in it the way it works in a repository.

Every screen is a pure function of the chart's read model, and so is this view. The flowsheet answers a clinician who looks at a grid. The tree answers a reader that lists a folder, opens a file and searches for a word, such as an agent, and it gives a person a chart that a diff can compare. It adds no fact and no way to write.

- [x] `tree(readModel)` gives a map from path to text and reads no clock, database or network. The same read model gives the same bytes
- [x] The root holds an index: what each folder holds, how many entries there are of each kind, what is late and what is missing
- [x] Each entry is a file with its current version, its author, its patient, its care time and its charted time, and its earlier versions beside it
- [x] The monitor's readings are files by vital and minute, with "no source" and missing stated in words
- [x] The tree loses nothing. A parser in the tests reads it back into the read model's entries, readings, statements and missing spans, and the result equals the read model, on the recorded run and on charts the tests generate
- [x] Paths are stable: an entry keeps its path when it is amended, and a new entry moves no other
- [x] A command writes the tree of the running chart into a folder
- [x] A cold read is kept as evidence in the PR. A fresh reader with only file tools answers a fixed list of questions from the tree alone, and each answer is checked against the chart's rows. The questions cover a value and where it came from, who amended what, what was charted late and which seconds are missing
- [x] The `verify-clinical-workspace` skill gains the feature: after the walk's charting it writes the tree and compares it with the chart service's read model

**Non-goals:** writing to the chart through files; who may read or write; prompts, tools or a harness for any reader; more than one patient.

## Answer

**Read model extension (`clinical-workspace/src/chart-api.ts` and `clinical-workspace/src/chart.ts`).** `EntryView<K>` keeps `versions` and adds `earlier: readonly EntryVersion<P>[]`, validated at the boundary (`charted >= care`, consecutive `1..number-1`, matching patient, entry, kind and fixed fields). `chart.ts` populates `earlier` from `chart_entry_version` and replaces hidden `inserted_at` tie-breakers with read-model-visible `COLLATE "C"` ordering on `entries`, `readings` and `statements`. Existing screens, `/api/chart` callers and `test/recorded-flowsheet.json` stay unchanged.

**Pure text tree (`clinical-workspace/src/tree.ts`).** `tree(readModel)` takes a `ReadModel` alone and returns a canonically ordered `ReadonlyMap<string, string>` with zero Node built-ins, clocks, databases or network calls:
- `index.txt`: run identity, patient time `now`, folder summary, counts per entry kind, late chart entry versions, amended chart entries, late monitor readings, missing monitor seconds, and monitor channel sourcing (`sourced` vs `no source` vs `no device statement`).
- `entries/<kind>/<safe-id>.txt`: keyed by immutable kind and percent-escaped entry id so amendments and insertions move no path (`entryPath`). Holds the current version and every earlier version in ascending order, with multiline note text fenced by `| ` prefixes and exact nanosecond care times and charted times.
- `monitor/statements.txt`, `monitor/<vital-slug>/status.txt`, and `monitor/<vital-slug>/<HH>-<MM>.txt`: channel statements, exact missing spans, and per-minute monitor readings apart from chart entries (SRS rule 1), stating `"no source"` and missing spans in words.

**CLI and verification (`clinical-workspace/scripts/tree.ts`, `clinical-workspace/test/tree-parser.ts`, `clinical-workspace/test/tree.test.ts`, `.agents/skills/verify-clinical-workspace/`).** `npm run tree -- <folder> [service-url] [--save-chart <json>]` exports `/api/chart` atomically into `<folder>`. `parseTree(readTree(dir))` reconstructs `ReadModel` with `deepStrictEqual` equality on the recorded `307caf19` run, generated multi-version/multi-device charts, shuffled permutations, adversarial note texts and path-collision inputs (`npm test`: 94/94 passed). The `verify-clinical-workspace` `tree` feature runs `scripts/tree.ts` against a live chart service and verifies lossless round-trip and live agreement (`walk.txt`: 68 PASS, 0 FAIL, sha256 `5d15d421fb9148b8ad813ada2a5a97b27c5f73d6a8439057e6bfd0e3e6dfe566`; `chart-tree.json`: sha256 `d6c168b42d1d2a809795945118a8f0ae3a4b346131165c61601ba4452a46a57b`). A blinded fresh reader with read-only access to `tree/` alone answered all four audit categories (`17/17` programmatic row checks passed against `chart-tree.json` and `note-versions.json`; `~/lanes/logs/cw-02/cold-read.md`, sha256 `8d2382d1f4ff252f447171815d07ef04bfb79130515e41909998d9e199101374`).
