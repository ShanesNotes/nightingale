# NS. Nervous

Central and autonomic nervous system.

## What it must get right first

Autonomic outflow is a release rate of norepinephrine or acetylcholine into a target's interstitium, not a dimensionless scale, so a reflex and a drug compete for the same receptor.

## What it owns

Afferent integration, baroreflex and chemoreflex, autonomic release (sole writer of S10), respiratory drive, thermostat set point, a labeled consciousness index, intracranial pressure and volume, brain injury integrals.

## Shared substrates

- **Posts flux to:** S7 (hypothalamic releasing signals), S10 (sole writer).
- **Reads:** S1 (afferents), S2, S3, S4 (pH, Na, osmolality), S5 (brain glucose), S6 (thermoreceptors), S8.

## Direct couplings

- **Out:** RS (drive and cough), MT and MS (thermostat, shiver and sweat drive, motor drive), EN (CRH, vasopressin and oxytocin drive, circadian phase).
- **In:** CV (baroreceptor afferents), RS (lung afferents), HP (ammonia), IM (PGE2 set point shift), FL (brain water), MT (temperature, O2 debt).

## Place in the contract ownership register

Autonomic transmitters: NS owns release transfers and reuptake and clearance reactions (A section 3).

## Injury, failure and demise

Sedation and encephalopathy, delirium, global hypoxic-ischemic injury, stroke, raised ICP and herniation, seizure, spinal cord injury. **Demise:** the time integral of cerebral O2 deficit above threshold turns reversible depression into permanent loss; herniation is a staged failure. This is the anoxic brain injury that pulse 0004 requires.

## Timescales

Milliseconds (conduction) to seconds (vagal and sympathetic responses), minutes (central chemoreflex, consciousness), and resetting over days.

## Where it lives

| | |
|---|---|
| Pulse reference | `NervousModel.cpp` in Pulse REL_4_3_2; today's crate cites it line by line in its source headers |
| Proposed crate | `ng-nervous` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

NS is the only writer of autonomic release. Reflex outputs act only through receptors.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card NS at line 367; injury table at line 460; timescales at line 473.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), nervous section at line 179.
