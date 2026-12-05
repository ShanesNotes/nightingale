# The chart as a text tree

The chart service exports the whole read model into a plain text tree on disk: a root `index.txt` summarizing the run, counts, late chart entries, amended chart entries, late monitor readings, missing monitor seconds (from statement at through the second before now) and monitor channels, one file per chart entry holding `Provenance: clinician chart entry` and versions from current down to version 1, and a `monitor/` folder holding `statements.txt` and active vital minute files with a `=` legend.

## Sub-features

- `tree-export` exports the running chart's text tree with `npm run tree` and keeps the read model JSON beside it.
- `tree-roundtrip` parses the exported text tree back into a read model and checks `deepStrictEqual` against the chart service's read model.
- `tree-contents` verifies `index.txt`, stable chart entry files with earlier versions, and monitor vitals by minute saying `no source` and `missing` in words.

## How to get to it (user POV)

- Run `npm run tree -- <folder> [<service url>]` from `clinical-workspace/` while the chart service is answering, then inspect `index.txt`, `entries/vital/`, `entries/note/` and `monitor/` with any text reader.

## Driving it with npm run drive

Preconditions:

- The launch and doctor checks pass, and the `chart-a-vital`, `amend`, `chart-a-note` and `device-messages` recipes have written the three vital entries (with RR amended to version 2), the amended note (version 2) and `verify-walk-device`'s missing span.

- **Export.** From `clinical-workspace/`, run `node scripts/tree.ts <evidence>/tree <service url> --save-chart <evidence>/chart-tree.json`. Check that `<evidence>/tree/index.txt`, `<evidence>/tree/monitor/statements.txt` and `<evidence>/chart-tree.json` exist, and that neither `<evidence>/tree/monitor/HR/status.txt` nor `<evidence>/tree/monitor/SpO2` exists.
- **Round-trip.** In `node --input-type=module`, import `parseReadModel` from `src/chart-api.ts` and `parseTree` and `readTree` from `test/tree-parser.ts`. Parse `<evidence>/chart-tree.json` with `parseReadModel`, parse `<evidence>/tree` with `parseTree(readTree(...))`, and assert `deepStrictEqual` between the parsed tree and the read model from `chart-tree.json`.
- **Contents.** Check that `index.txt` says `Synthetic: yes`, `Missing monitor seconds (from statement at through the second before now)`, `no source` and `missing` in words, that `entries/vital/` and `entries/note/` hold `.txt` entry files (each named by its stable entry id, with `Provenance: clinician chart entry` on line 2 and versions from current down to version 1), and that `monitor/<vital-slug>/` exists only for active vitals with `<HH>-<MM>.txt` minute files (bearing the `Legend:` line when readings exist) and no `status.txt`.
- **Live agreement.** Fetch `curl -sf <service url>/api/chart` independently and check that the live service agrees with `chart-tree.json` on `run`, `now` (`treeModel.now <= liveModel.now`), all 4 entries (3 vitals and 1 note, including `earlier` versions for amended RR and the amended note), `statements`, and `verify-walk-device`'s missing span.
- **Proof.** Keep `<evidence>/tree/` and `<evidence>/chart-tree.json` beside `walk.txt`.

## Gotchas

- `scripts/tree.ts` swaps the target folder atomically, so re-exporting into an existing folder removes stale files from earlier exports.
- The bedside monitor keeps sending readings while the walk runs, so a live `GET /api/chart` fetched after `scripts/tree.ts` may have a later `now`, additional monitor readings, and a longer trailing missing span for `verify-walk-device`. Compare `run`, `entries`, `statements`, `treeModel.now <= liveModel.now`, and `verify-walk-device`'s bounded missing span rather than exact whole-chart equality against a later fetch.
- Because `scripts/tree.ts` rejects empty paths and `/`, always pass a dedicated folder such as `<evidence>/tree`.
