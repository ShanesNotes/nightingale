# 19: The repo loses what nothing reads

Type: task
Status: open
Blocked by: none

**Why.** An agent loads the repo for each ticket on the way to the first milestone (SRS invariant I19), and an audit of main before this ticket measured what nothing needs: about 1,130 of 81,616 lines of source, about 2,170 of 105,500 lines of test and gate code, and 387,926 of 3,804,227 B of Markdown. What goes is what no code, test, check or open ticket reads, and the docs checks below keep it from coming back.

- [ ] The split-qualification pipeline leaves the crates, with the six items no code reads, the four functions the slice and the body each hold, the mutant rows that repeat a cheaper row's mutation, and the legacy `mutants.toml` reader
- [ ] A citation into [body ticket 01](../../body/issues/01-rung-0-specification.md) names a row by an ID that does not move, and a docs check refuses a line-number citation
- [ ] Docs checks refuse a pull request report inside a ticket, a status note in a wayfinder map, and a new Markdown line over 2,000 characters, with the lines over it when the check lands as its baseline. The four test comments that cite [body ticket 12](../../body/issues/12-heat-balance.md)'s "What 12c showed" and "What 12f showed" cite the pull requests first
- [ ] The sketch's Rust is read against the crates, and a ruling says what of it stays

**Non-goals.** The generative-physiology line's files, which are that line's own.
