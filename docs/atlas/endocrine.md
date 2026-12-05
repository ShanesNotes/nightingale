# EN. Endocrine

Glands and hormone axes.

## What it must get right first

The glucose, insulin, glucagon and catecholamine axis, then RAAS and vasopressin, which decide sodium and volume over days.

## What it owns

Secretion of every hormone and its conversions (pancreas, adrenal, pituitary, thyroid, parathyroid), RAAS conversion steps.

## Shared substrates

- **Posts flux to:** S7 (secretion of every hormone; conversions).
- **Reads:** S1, S2, S4 (K, Ca, glucose, osmolality), S5, S8, S10 (adrenal medulla input).

## Direct couplings

- **Out:** Every card through free hormone concentrations at receptors (S7), so no direct wires.
- **In:** NS (CRH, vasopressin and oxytocin drive, circadian phase), RN (renin), CV (wall stress for natriuretic peptides).

## Place in the contract ownership register

Hormones: EN owns secretion from glands and free fractions where binding is fast (A section 3).

## Injury, failure and demise

Type 1 and type 2 diabetes, hypoglycemia unawareness, adrenal insufficiency, Cushing state, SIADH and diabetes insipidus, thyroid disease. **Demise:** through extremes such as DKA, adrenal crisis or thyroid storm, which act on other cards.

## Timescales

Under a minute (angiotensin II, epinephrine) to minutes (insulin, vasopressin), hours (aldosterone, cortisol effects), weeks (T4 pool, HPA suppression).

## Where it lives

| | |
|---|---|
| Pulse reference | `EndocrineModel.cpp` in Pulse REL_4_3_2; today's crate cites it line by line in its source headers |
| Proposed crate | `ng-endocrine` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

Hormones are species with receptor tables; nothing reaches a target except through a receptor.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card EN at line 927; injury table at line 1006; timescales at line 1020.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), endocrine section at line 407.
