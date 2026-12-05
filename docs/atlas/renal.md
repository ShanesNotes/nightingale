# RN. Renal

Kidneys and urinary tract.

## What it must get right first

Filtration is a Starling balance across a glomerulus whose perfusion is autoregulated and whose nephron number is finite, and everything downstream is saturable transport along a tubule under aldosterone and vasopressin.

## What it owns

Glomerular filtration on the afferent and efferent edges, tubular transport by segment, urine, renin, EPO and calcitriol secretion, tubuloglomerular feedback, dialysis edges.

## Shared substrates

- **Posts flux to:** S1 (afferent and efferent edges, dialysis edges), S4 (excretion, reclamation, acid), S5 (glucose spill, small gluconeogenesis), S7 (renin, EPO, calcitriol), S8 (water excretion), S9 (EPO flux to HC).
- **Reads:** S2 (tissue PO2 for EPO), S10.

## Direct couplings

- **Out:** CV (tubuloglomerular feedback on the afferent edge), EN (renin flux starts RAAS).
- **In:** CV (renal perfusion), EN (aldosterone, vasopressin, natriuretic peptides through receptors), GI (intra-abdominal pressure), MS and HC (myoglobin and free hemoglobin as tubular toxins), devices (Foley, dialysis).

## Place in the contract ownership register

Blood volume: RN owns glomerular filtration edges. Solutes: RN owns tubule membrane transfers. Hormones: RN owns renin and EPO secretion and its share of clearance. Drugs: RN owns excretion (A section 3).

## Injury, failure and demise

Pre-renal, ATN, obstruction, glomerular injury, chronic nephron loss, cardiorenal and hepatorenal states, pigment injury. **Demise:** renal failure kills through what it retains (potassium, acid, water), which reach CV rhythm hazards and RS through BC and FL; RN has no death state of its own.

## Timescales

Myogenic autoregulation in seconds, tubuloglomerular feedback within a minute, hormones over minutes to hours, new creatinine steady state over days, ATN course over weeks.

## Where it lives

| | |
|---|---|
| Pulse reference | `RenalModel.cpp` in Pulse REL_4_3_2; today's crate cites it line by line in its source headers |
| Proposed crate | `ng-renal` (contract candidate A proposes `ng-kidney`) (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

Nephron mass is the parameter CKD acts on. Both contract drafts use the kidney as the first bench organ, and the next council pass is the kidney.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card RN at line 516; injury table at line 600; timescales at line 614.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), renal section at line 231.
