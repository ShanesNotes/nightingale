---
name: nightingale-engine-slice
description: >-
  Checklist and non-obvious traps for implementing a Rust engine slice (body, native-contract, or
  solver PR) in Nightingale. Load before writing crate code, updating expect-tests, adding mutant
  rows, or changing tools/gate/paths.toml.
---

# Nightingale engine slice

Load `docs/srs.md`, `docs/architecture/solver-contract.md`, `GLOSSARY.md`, and the target ticket before editing code.

## Before writing code

- Check live state: `python3 -I tools/frontier --in-flight` (never guess frontier or in-flight branches from ticket headers alone).
- Check `docs/adr/` for settled decisions in the area you touch. Never silently override a record; flag a contradiction or propose a superseding record.
- Check `docs/atlas/` cards only for the system your ticket names.
- Keep test values obviously synthetic (`AGENTS.md` Nonclinical first). Never read `data/` from a crate unless the ticket explicitly wires it.

## Non-obvious build and gate traps

- **New crate:** requires both a row in `docs/architecture/solver-contract.md` (crate table) and a `[[crate]]` entry in `tools/gate/paths.toml`. `tools/verify.d/05-seam.sh` bans external crates and `std` host services in workspace crates (tests included) unless hash-pinned under `host_allow`.
- **Public API dimensions:** no bare `f64`/`f32` across a crate boundary unless justified in `tools/gate/paths.toml` (`f64_allow`). Pair type-level invariants with `compile_fail` doctests declaring exact rustc error codes (`tools/gate/gate.py` `codes`).
- **Seals and digests:** every struct field must be named in seals/digests; any intentionally omitted field needs a `seal_skip` row in `tools/gate/paths.toml`.
- **Outside-workspace crates:** `tools/bench` and `tools/generative-physiology/driver` sit outside `Cargo.toml` workspace members, and `tools/verify.d/10-rust.sh` builds them outside `--changed`. Check them after any public signature change.
- **`UPDATE_EXPECT` in a worktree:** set `CARGO_WORKSPACE_DIR` to the worktree root so expect-test updates write inside the worktree instead of the main checkout. `tools/gate/scrub.sh` unsets `UPDATE_EXPECT` during `tools/verify`. Explain every trace change in the PR.
- **`CoupledProblem` parameter slices:** a caller may pass another body's shorter parameter slice; index with `.get(...)`.
- **Intentional aborts in tests:** mark the process non-dumpable before aborting so system crash watchers do not log false core dumps.

## Mutants and cost budget

- Add targeted regression rows under `tools/gate/mutants.d/` for any bug or law edge that a bit pin alone could miss.
- Fast-check mutant rows before a full proof:

```bash
python3 -I tools/mutate.py tools/gate/mutants.d/<table.toml> --check --only <row-name>
```

- When touching body laws or solver hot paths, check instruction cost against `.scratch/body/issues/26-cost-budget.md`:

```bash
python3 -I tools/bench/run.py cost body
```

## Closing the PR

- Run a comment audit matching `AGENTS.md`'s Comments rule (keep only non-obvious whys and cited physiological sources).
- Update the ticket (`Status: resolved`, `## Answer`) and append its context pointer to the effort's `map.md` in the same PR so `tools/frontier` stays accurate. Do not write PR reports in tickets, `map.md` status notes, dates, em dashes, or line citations of `.scratch/body/issues/01-rung-0-specification.md` (cite row IDs like `01:XX-NN`).
- Run `.agents/skills/verify-nightingale/prove.sh` on the exact PR head and paste the `full_proof: yes` block plus handoff into the PR.
