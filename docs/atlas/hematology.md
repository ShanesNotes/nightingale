# HC. Hematology and coagulation

Formed elements, factors and clotting.

## What it must get right first

Red cell mass as a conserved inventory with production, destruction, loss and transfusion, then a reduced coagulation model whose outputs are INR, aPTT and bleeding competence.

## What it owns

Production, destruction and consumption of red cells, platelets, leukocytes and factors, clot competence at bleeding edges, products for transfusion, thrombosis events.

## Shared substrates

- **Posts flux to:** S1 (bleeding edge competence, products), S2 (carrier capacity, P50 through DPG), S4 (lysis release, citrate and K in products), S7 (coagulation ligands), S9 (owns production, destruction, counts, factors).
- **Reads:** S3, S5, S6, S8, S10.

## Direct couplings

- **Out:** CV (hemostatic competence at bleeding edges, viscosity, thrombosis events).
- **In:** IM (tissue factor, hepcidin, destruction hazards), HP (factor synthesis), RN (EPO), FL (vessel wall tissue factor exposure), MT (temperature).

## Place in the contract ownership register

Formed elements and factors: HC owns production, destruction and consumption. Blood volume: HC owns red cell production and destruction reactions. Vessel wall: HC reads tissue factor exposure from FL (A section 3); contract candidate B makes the wall a shared typed seam.

## Injury, failure and demise

Anemia, polycythemia, thrombocytopenia, coagulopathy, DIC, thrombosis, HIT. **Demise:** exsanguination through CV and the lethal triad of coagulopathy, acidosis and hypothermia.

## Timescales

Platelet plug in minutes, factor half-lives over days, reticulocyte response in 3 to 5 days, hemoglobin recovery over weeks.

## Where it lives

| | |
|---|---|
| Pulse reference | No matching Pulse system model; parts appear as Pulse actions or inside other models |
| Proposed crate | `ng-hematology` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

Hemoglobin concentration is mass over blood volume, so dilution and refill emerge.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card HC at line 1167; injury table at line 1249; timescales at line 1263.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), hematology section at line 517.
