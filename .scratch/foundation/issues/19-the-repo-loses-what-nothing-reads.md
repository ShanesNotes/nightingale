# 19: The repo loses what nothing reads

Type: task
Status: open
Blocked by: none

**Why.** An agent loads the repo for each ticket on the way to the first milestone (SRS invariant I19), and an audit of main before this ticket measured what nothing needs: about 1,130 of 81,616 lines of source, about 2,170 of 105,500 lines of test and gate code, and 387,926 of 3,804,227 B of Markdown. Of the source figure, about 900 lines (the audit's 810 and 92 lines of its unit tests) are the split-qualification pipeline, which stays. What goes is what no code, test, check or open ticket reads, and the docs checks below keep it from coming back.

- [ ] The six items no code reads leave the crates, and so does one copy of each of the three private functions that the slice and the body both hold: `enclosure_law`, `arterial_pressure` and `filtration_flow`
- [x] A citation into [body ticket 01](../../body/issues/01-rung-0-specification.md) names a row by an ID that does not move, and a docs check refuses a line-number citation
- [x] Docs checks refuse a pull request report inside a ticket, a status note in a wayfinder map, and a new Markdown line over 2,000 characters, with the lines over it when the check lands as its baseline. The test comments that cite [body ticket 12](../../body/issues/12-heat-balance.md)'s "What 12c showed" and "What 12f showed" cite the pull requests first
- [ ] The sketch's Rust is read against the crates, and a ruling says what of it stays

Boxes 2 and 3 landed in nightingale#282 and the pull request "Foundation 19: code cites body 01 by row ID, and the docs checks hold it".

**Non-goals.** The generative-physiology line's files, which are that line's own. The split-qualification pipeline stays, since [body ticket 27](../../body/issues/27-step-plan.md)'s Answer lists a split among what would close the rest of the way to the speed aim, and the [solver contract](../../../docs/architecture/solver-contract.md) says a split needs a measured qualification. The mutant rows that repeat a cheaper row's mutation stay, since the two rows of each pair name different tests, and a dropped row's test would stop seeing the mutation. The legacy `mutants.toml` reader stays, since `tools/gate/gate.py` reads a base revision's mutant rows through it when the base is older than `tools/gate/mutants.d/`, and the base can be one given by hand with `--base` or the first parent of a merge already on main.
