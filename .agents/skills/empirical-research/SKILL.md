---
name: empirical-research
description: >-
  Evaluate a proposed optimization, solver change, architecture idea, tool, or model hypothesis
  against Nightingale's binding rules and measurable goals using the cheapest falsifying experiment.
  Use before building speculative changes, performance tweaks, or external integrations.
---

# Empirical research

Test an idea against Nightingale's written rules and measurable goals before building it into production crates or workflows. Popular patterns, intuition, and isolated demos are not evidence that an idea belongs here. Split multi-part proposals and judge each part separately.

## 1. Check authority first

Read the governing constraints before running any experiment:

1. `docs/srs.md` (hard rules 1 to 17 and invariants I1 to I19)
2. Relevant `docs/adr/` records and `docs/governance.md`
3. Target budgets and baselines (for example `.scratch/body/issues/26-cost-budget.md` for engine instruction cost, `docs/architecture/solver-contract.md` for seam rules, or the relevant `.scratch/` effort map)

If a binding rule or ADR already forbids the idea, quote it and stop. Recommend `drop`, or `adapt` only if a form inside the rule serves the same need. Reopening a settled ADR requires an explicit superseding record proposal.

## 2. State a falsifiable claim

Write one concrete claim before touching code:

`<change> moves <measured metric> from <measured baseline> to <target> without regressing <guardrails>.`

State the kill criterion upfront: what measured result makes you drop the idea.

## 3. Run the cheapest experiment that can disprove it

- Run in a scratch branch, worktree, or isolated probe outside `main`.
- Measure baseline and candidate under identical conditions (same commit base, build profile, input seed, and machine). Never compare numbers across different commits or hosts.
- **Explain the number:** before reporting a result, state what actually limits it and rule out confounders (caching, fixture size, compile vs runtime, skipped checks, bit-level seal drift). For engine performance use `python3 -I tools/bench/run.py`.
- **Attack the premise:** if two or more fixes or tweaks fail on the same symptom, write down the shared assumption they relied on and test that assumption directly before trying a third tweak.

## 4. Verdict and cleanup

Lead with one verdict: **`adopt`**, **`adapt`**, **`drop`**, or **`inconclusive`**. Report:

- exact baseline vs candidate numbers and conditions,
- which guardrails were checked and what was not tested,
- which SRS rule, ADR, or budget decided the call.

Record the verdict in the relevant `.scratch/` ticket or PR so the same idea is not retested without new evidence, and remove temporary scratch probes once recorded. A verdict does not by itself authorize merging production code.
