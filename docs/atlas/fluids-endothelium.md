# FL. Fluid compartments and the endothelium

Water distribution, Starling exchange, lymph and the vessel wall.

## What it must get right first

Starling exchange with a nonlinear interstitial compliance and lymph return.

## What it owns

Water and osmole distribution between plasma, interstitial, intracellular and transcellular spaces, Starling filtration, lymph return, the intake and output ledger, and the vessel wall state (glycocalyx, tissue factor exposure, NO synthase capacity).

## Shared substrates

- **Posts flux to:** S1 (Starling filtration, lymph return), S8 (owns distribution and the I&O ledger).
- **Reads:** S4, S6, S7 (endothelial receptors), S10.

## Direct couplings

- **Out:** RS, NS, GI and MS (interstitial volume per region: lung water, brain water and ICP, gut wall, skin edema, compartment pressure).
- **In:** CV (capillary and venous pressure), IM (permeability and glycocalyx), devices (infusion edges, infiltration).

## Place in the contract ownership register

Interstitial water: FL owns Starling filtration and lymph return on every bed. Vessel wall: FL owns its dynamics (A section 3). Contract candidate B: one `VesselWall` per surface shared by fluid, immune and clotting laws.

## Injury, failure and demise

Hypovolemia, hypervolemia, capillary leak, hypoalbuminemia, third spacing, cerebral edema, infiltration and extravasation. **Demise:** through shock (CV) and cerebral edema (NS).

## Timescales

Osmotic water in seconds to minutes, crystalloid distribution in 20 to 30 min, refill after hemorrhage over hours, albumin pool over weeks.

## Where it lives

| | |
|---|---|
| Pulse reference | `TissueModel.cpp` in Pulse REL_4_3_2; today's crate cites it line by line in its source headers |
| Proposed crate | `ng-fluids` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

No global edema pool; each organ's interstitium is its own compartment.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card FL at line 1433; injury table at line 1498; timescales at line 1512.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), fluid section at line 621.
