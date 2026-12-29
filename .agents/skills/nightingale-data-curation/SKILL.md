---
name: nightingale-data-curation
description: >-
  Rules and verification loop for adding or editing sourced clinical values in data/*.jsonl and
  linking them from .scratch/research/ tickets. Load before modifying any file under data/.
---

# Nightingale data curation

`tools/gate/data.py` enforces every public data invariant. Run it after every edit:

```bash
bash tools/verify.d/30-data.sh
python3 -I tools/gate/data.py check
```

## Five files, closed schemas

Records live in `data/` across five JSONL files (`works.jsonl`, `packet-reference-man.jsonl`, `healthy-range-set.jsonl`, `inferences.jsonl`, `closure.jsonl`). Extra or misspelled keys fail `30-data.sh`.

- **`works.jsonl`:** `id` (kebab-case), `kind` (`primary`, `dataset`, `review`, `guideline`, `compilation`, `standard`, `textbook`), `citation`, and standard identifiers (`doi`, `pmid`, `pmcid`, `isbn`, `edition`, `dataset`, `standard`, `query`).
- **`packet-reference-man.jsonl`:** `kind` in `anchor`, `parameter`, `day`, `constant`, `input`.
- **`healthy-range-set.jsonl`:** `kind` in `healthy_range`, `within_subject_variation`, `shift`, `spread`.
- **`inferences.jsonl`:** `id`, `target`, `form` (`fill`, `adjust`, `flows`), `model`, `population`, `low`, `high`, `steps`, `premises`, `search`. Never sets an anchor (ADRs `docs/adr/0003-inferred-parameters.md` and `docs/adr/0004-first-milestone.md`).
- **`closure.jsonl`:** `id`, `level` (`source` or `packet`), `claim`, `lhs`, `rhs`. Dimensional expressions use `data.py`'s exact unit table (`degC` stands alone; use `K` in compound units).

## Rules that bite most often

- **Source text never enters the repo.** Only derived numbers, short metadata, and citations enter `data/`. Check every promoted number against the original source page or table (OCR pages must be verified against the page image).
- **Evidence tiers rank, never block.** Match `work.kind` to `evidence.tier`: `primary`/`dataset` -> `primary_measured` or `primary_fitted`; `review`/`guideline`/`compilation`/`standard` -> `compiled`; `textbook` -> `textbook`. State `reading` (`full_text`, `abstract`, `secondary_reproduction`) and `certainty` (`high`, `moderate`, `low`, `very_low`).
- **Locators and text caps:** `locator` <= 80 chars and must name a page or table (`p. N`, `Table N`). `population`, `conditions`, `method` <= 120 chars; `window` <= 60 chars; general text fields <= 240 chars. Never write `none`, `n/a`, `not stated`, or `unknown` where a concrete value is required.
- **Anchors:** must name both a concrete `method` and `window` and rest on no inference (`docs/adr/0005-packet-and-healthy-range-set.md`).
- **Ticket links:** list curated row IDs or prefixes (`foo.bar.*`) on a `Data:` line in the corresponding `.scratch/research/issues/` ticket; `30-data.sh` checks every `Data:` line.
- **Review requirement:** PRs touching `data/` require a source check against the cited original in addition to `tools/verify`.
