# HP. Hepatic

Liver and biliary tree.

## What it must get right first

The glucose and lactate hub under insulin and glucagon, then well-stirred drug clearance, so first-pass metabolism, flow-limited clearance and cirrhosis dosing come from one equation.

## What it owns

Hepatic glucose, lactate, ketone and fatty acid reactions, drug metabolism reactions, synthesis of albumin, clotting factors and angiotensinogen, ammonia clearance, sinusoidal resistance and the portal shunt edge, bile.

## Shared substrates

- **Posts flux to:** S1 (sinusoidal resistance, shunt edge), S4 (lactate, urea, albumin charge), S5 (glucose, lactate, ketones, FFA), S6 (heat production), S7 (angiotensinogen, IGF-1, binding proteins, clearance), S9 (factors, fibrinogen, thrombopoietin).
- **Reads:** S2, S3, S8, S10.

## Direct couplings

- **Out:** CV (portal pressure through sinusoidal resistance and shunt), NS (ammonia).
- **In:** GI (portal delivery of absorbed species and bacterial products), EN (insulin and glucagon, portal gradient), IM (inflammatory injury rate), MT (temperature, O2 debt).

## Place in the contract ownership register

Solutes: HP owns its tissue reactions. Hormones and drugs: HP owns its clearance and metabolic reactions. Formed elements and factors: HP owns factor synthesis (A section 3).

## Injury, failure and demise

Shock liver, congestive hepatopathy, drug-induced injury, cholestasis, hepatitis, cirrhosis, acute liver failure. **Demise:** acute liver failure progresses to coagulopathy, hypoglycemia and cerebral edema (NS); the atlas lists transplant or death as its end states.

## Timescales

Glycogenolysis in minutes, insulin-driven storage within an hour, glycogen exhaustion at 12 to 24 h, INR and transaminase courses over days, albumin and regeneration over weeks.

## Where it lives

| | |
|---|---|
| Pulse reference | `HepaticModel.cpp` in Pulse REL_4_3_2 (empty); today's crate cites it line by line in its source headers |
| Proposed crate | `ng-hepatic` (see the [crate map](https://github.com/ShanesNotes/nightingale-pulse/blob/bdc01c567f6cadacbd96728c0600a2e052882a59/docs/atlas/crate-map.md)) |

## Decided

Hepatic function is built new; there is nothing to port.

## Sources

- Arena atlas ("Nightingale Organ System Architecture Atlas", sha256 `4eb9fa7c`), card HP at line 654; injury table at line 736; timescales at line 748.
- DAE atlas ("Version 1.0, Native Rust first", sha256 `cb4ecaa5`), hepatic section at line 289.
