# MS. Musculoskeletal and skin

Muscle, neuromuscular junction, bone and skin.

## What it must get right first

The neuromuscular junction and muscle force, then skin as a perfused barrier with a pressure-injury dose model.

## What it owns

Junction transmission, muscle force and fatigue, the respiratory pump force, lean mass, bone exchange, skin perfusion and pressure injury dose, fracture and compartment pressure.

## Shared substrates

- **Posts flux to:** S1 (fracture bleeding edges, compartment pressure), S4 (K, phosphate, CK, myoglobin release; bone exchange), S5 (glycogen, amino acids), S6 (shivering, activity), S9 (creatinine production; receptor density).
- **Reads:** S2, S7, S8, S10.

## Direct couplings

- **Out:** RS (respiratory pump force and fatigue), CV, RS, NS and GI (position vector and gravity, interface pressures to skin).
- **In:** NS (motor drive, shiver drive), RS (pump load), FL (skin and compartment interstitial volume), MT (temperature).

## Place in the contract ownership register

Work and ATP: MS charges muscle work (A section 3). Solutes: MS owns its tissue reactions.

## Injury, failure and demise

Deconditioning, residual blockade, myasthenic weakness, rhabdomyolysis, compartment syndrome, hyperthermic syndromes, fracture. **Demise:** respiratory pump failure (through RS) and hyperkalemia from lysis (through BC and CV).

## Timescales

Junction in milliseconds, blocker onset in 1 to 2 min, fatigue in minutes, pressure injury over hours, CK peak over days.

## Where it lives

| | |
|---|---|
| Pulse reference | No matching Pulse system model; parts appear as Pulse actions or inside other models |
| Proposed crate | `ng-musculoskeletal` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

Respiratory pump force is MS state that RS reads, not an RS parameter.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card MS at line 1685; injury table at line 1761; timescales at line 1776.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), musculoskeletal section at line 725.
