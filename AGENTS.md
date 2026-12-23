# AGENTS: working in the Nightingale repo

The team contract is `~/memory/AGENTS.md`: read it if your harness has not loaded it. This file adds what is specific here.

The native Rust engine for one simulated patient. `docs/srs.md` binds, and every lower doc yields to it. `docs/governance.md` says what may enter the repo and which doc to load when. Tickets are in `.scratch/`; `docs/agents/issue-tracker.md` says how to read them. This file and the docs carry no dates and no progress notes.

## Lines of work

| Line | Start at | Tickets |
|---|---|---|
| The engine, to the first milestone (SRS invariant I19) | `docs/srs.md`, then `docs/architecture/solver-contract.md` | `.scratch/foundation/map.md`, `.scratch/native-contract/issues/`, `.scratch/body/map.md` |
| The reference man's sourced numbers | `data/` | `.scratch/research/map.md` |
| The clinical workspace prototype, a replay that never builds or runs the engine | `clinical-workspace/` and the `verify-clinical-workspace` skill | `.scratch/clinical-workspace/map.md` |
| Generative physiology, a learned model that the engine teaches | `tools/generative-physiology/` | `.scratch/generative-physiology/map.md` |
| The evidence library | Its store is outside the repo | `.scratch/evidence-library/map.md` |

## Rules

- **Glossary.** Use `GLOSSARY.md`'s words and none of its _Avoid_ words. A new or renamed term lands there in the same PR. State, chart entries and observations are different kinds of fact and never merge (SRS rule 1).
- **Nonclinical first.** Test values are obviously synthetic. A clinical value enters only in a reviewed packet or healthy-range set, attested by cited, clinically reviewed literature with a stated tier. The one exception is a labeled inference record, within the limits of records 0003 and 0004; it never sets an anchor.
- **Human gates.** A release is a `ready-for-human` ticket, routed around, never faked.
- **Types.** Physical quantities are dimensioned types, never a bare `f64` across a crate boundary. Systems never own amounts, and illegal states are unrepresentable. Each type rule has a compile-fail test.
- **Behavior.** Only checks drawn from anchors and requirements judge physiology, never a previous run's output. An expect-test trace shows change, not correctness: the PR that changes it updates and explains it.
- **Comments.** Only a non-obvious why or a cited physiological source.
- **Pulse.** Read nightingale-pulse only at the commit [0001](docs/adr/0001-native-engine-repo.md) names, cite its records as pulse 000N with a permalink, and never depend on it to build or run.
- **Held by checks.** The other rules fail `tools/verify` when broken; `docs/agents/checks.md` maps each to its check.

## Verify and merge

Run the `verify-nightingale` skill (`.agents/skills/verify-nightingale/SKILL.md`) on the PR's current head. `.agents/skills/verify-clinical-workspace/SKILL.md` drives the workspace prototype. The proof block must show `full_proof: yes`. A push voids the proof, and the pre-push hook's `tools/verify --changed` run is never proof.

- **Docs-only PR** (the proof block shows `gate_scope: docs-only`): merges on that proof plus `MERGEABLE`. Reviews on it are informational.
- **Code PR:** also needs a `/no-comments` report and no open review thread. One local `codex review` on Omarchy of the head to be merged is advisory: a finding holds the PR only with a failing test, a repro, a checker counterexample or a quoted line plus the source text it contradicts. The author fixes or rebuts each finding in one line, the merger decides, and review does not rerun. Never request Codex through GitHub.
- **Clinical content or sourced data:** also needs a check against the cited source.

Write `nightingale-pulse#N` or `nightingale#N`, never a bare `#N`. A handoff goes in the PR and in `vault-log`: paths changed, commands run with results, synthetic or clinical status, evidence hashes and the next step.
