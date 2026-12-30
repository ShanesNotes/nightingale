# 17: Lactate's oxidation in tissue, and the lactate made for each unit of oxygen short

Type: research
Status: open
Blocked by: 11

**Question:** Which cited forms set the rate at which a bed's cells burn lactate, against the cells' lactate and their oxygen, and how much glucose a bed's cells split into lactate for each unit of oxygen its oxygen rate falls short of its demand? [Body ticket 09](../../body/issues/09-tissues-respire.md) states both as model defaults with no source, and [research 11](11-law-forms-gas-loop.md) gives no form for either.

Today's forms, in `crates/ng-metabolism/src/burn.rs`:

- Glycolysis: `g = r max(D - B, 0)` glucose a second, with `r` = 1/6, one glucose to the six oxygen a glucose burn takes. Zero wherever the oxygen rate `B` meets the demand `D`.
- Lactate's burn: `l = k N P / (P + K)` lactate a second, first order in the cells' lactate `N` at `k` = 0.02 a second and half its speed at a cell oxygen partial pressure `K` = 2 mmHg.

- [ ] A form for lactate's oxidation in tissue against the cells' lactate and oxygen, or the evidence that first order in each is as far as sources go, with its constants and a validity range
- [x] The lactate made for each unit of oxygen short, as a yield or as a form, with its source and tier. Research 11 names 38/6 lactate an oxygen as a bound an inference record may use; this ticket checks that bound against a source before any packet uses it
- [ ] Whether cells hold lactate at rest, and what sets that amount. Today glycolysis is zero at rest, so a bed's cells admit with no lactate and owe no oxygen; a resting amount would need the debt to read lactate above it without going below zero
- [ ] How far a bed's resistance falls against its oxygen debt. [Body ticket 09](../../body/issues/09-tissues-respire.md) states `R = R_a (1 - S d / (d + K))` from research 11's row, with `S` = 0.5 and `K` the bed's demand times 1 ms, and research 11 gives no equation. A cited curve of a bed's resistance or flow against its oxygen shortfall, or against a measure of it such as its venous lactate or its tissue's oxygen partial pressure, with its source and tier, or the evidence that none exists
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it

**Non-goals:** the liver's and the kidney's uptake of lactate from blood (body ticket 14 and research 13), lactate's crossings of the cell membrane and the capillary wall, and lactate's effect on acidity, which reads plasma lactate (body ticket 18 and research 14).

Data: mt.atp_yield.glucose.*, mt.glucose.uptake.forearm_rest, mt.lactate.arterial.basal_rest, mt.lactate.arterial.basal_rest.range, mt.lactate.production.forearm_rest, mt.lactate.va_diff.forearm_rest, mt.oxygen.uptake.forearm_rest, bc.lactate.arterial.rest.range, bc.lactate.venous.rest.range

## Answer

### Box 1: Lactate oxidation kinetics in tissue

**No source on hand** gives a kinetic rate law, first-order rate constant `k` (`mt.lactate-burn-speed`), or oxygen half-pressure `K` (`mt.lactate-burn-half-pressure`) for tissue lactate oxidation against intracellular lactate and intracellular PO2, nor a validity range for `l = k N P / (P + K)`.

- Boron and Boulpaep 2e (2012), ch. 60, p. 1256 (PDF p. 1270, textbook), describes the lactate shuttle qualitatively: glycolytic type IIb fibers release lactate that oxidative type I/IIa fibers, heart, and distant muscle oxidize. It reports that oxidation accounts for about 75% of blood lactate removal (with hepatic gluconeogenesis the remainder), without giving a rate equation, population, measurement window, `k`, or `K`. Tietz 7e (2023), ch. 35, p. 353.e14 (PDF p. 1140, textbook), states that roughly 65% to 70% of basal lactate production is used by the liver and that hepatic uptake saturates above 2 mmol/L plasma (hepatic uptake is a non-goal here). Because those two textbook fractions describe different settings without primary citations, neither is promoted into `data/`.
- Guyton and Hall 12e (2011), ch. 40, Fig. 40-11, p. 501 (PDF p. 522, textbook), shows a schematic curve for *overall* cellular oxygen usage against intracellular PO2, stating that ADP controls the rate above about 1 mmHg intracellular PO2. Its visual half-max lies below 0.5 mmHg. It is not specific to lactate oxidation and does not support the engine's current `K` = 2 mmHg default.

### Box 2: Lactate made per unit of oxygen short (checking research 11's `38/6` bound)

**Key correction:** [research 11](11-law-forms-gas-loop.md)'s `38/6` (6.33 mol lactate per mol O2) bound relies on legacy textbook P:O accounting (3 ATP per NADH, 2 ATP per FADH2) in Guyton and Hall 12e, ch. 67, p. 815 (PDF p. 836, textbook, `mt.atp_yield.glucose.aerobic.legacy_guyton` = 38).

Modern textbook stoichiometry in Boron and Boulpaep 2e (2012), ch. 58, Table 58-4, p. 1231 (PDF p. 1245, textbook, `upgrade: true`) uses 2.5 ATP per NADH and 1.5 ATP per FADH2:

- Complete aerobic oxidation of 1 mol glucose (6 mol O2 consumed): **30 mol ATP** via the glycerol-3-phosphate shuttle (`mt.atp_yield.glucose.aerobic.g3p_shuttle`) or **32 mol ATP** via the malate-aspartate shuttle (`mt.atp_yield.glucose.aerobic.ma_shuttle`), i.e., **5.00 to 5.33 mol ATP per mol O2**.
- Anaerobic glycolysis of 1 mol glucose to 2 mol lactate (p. 1219 / PDF p. 1233, Table 58-3 footnote, and p. 1231): **2 mol ATP** (`mt.atp_yield.glucose.anaerobic`), i.e., **1 mol ATP per mol lactate**.
- ATP-equivalent anaerobic upper bound: **30/6 = 5.00** to **32/6 = 5.33 mol lactate per mol O2 short** (2.50 to 2.67 mol glucose per mol O2 short). Research 11's `38/6` overstates the modern textbook ATP-equivalent bound by 19% to 27%.
- Comparison to `crates/ng-metabolism/src/burn.rs`: today's `mt.glucose-per-oxygen-short` = 1/6 (0.167 mol glucose per mol O2 short) conserves glucose throughput (`1 glucose <-> 6 O2`) rather than ATP, yielding only 1/3 mol lactate (= 1/3 mol ATP) per mol O2 missing, 15 to 16 times below the ATP-equivalent bound.
- **Tier caveat:** Only textbook-tier sources are on hand for ATP yield per glucose. Berne and Levy 7e (2018), p. 259 (PDF p. 273) still prints 36 ATP per mol blood glucose (37 from glycogen glucose-1-phosphate), and Modern Nutrition 11e, p. 89 (PDF p. 115) prints 38 ATP per mol glucose citing Flatt and Tremblay's P:O = 3:1 assumption. No primary human in vivo measurement of lactate made per unit O2 shortfall is on hand.

### Box 3: Resting intracellular lactate and what sets it

- **No source on hand** measures resting *intracellular* lactate concentration in human tissues (e.g., muscle biopsy or MRS).
- **Resting glycolysis is non-zero in primary human data:** Andres, Cader, and Zierler 1956 (J Clin Invest 35:671-82, `doi:10.1172/JCI103324`, `pmid:13319506`, `pmcid:PMC441640`, `primary_measured`, full text) directly refutes the model's zero-resting-glycolysis assumption. Across 14 fasting supine men at rest (Table III, p. 674), arterial whole-blood lactate averaged **0.67 mmol/L** (range 0.37 to 1.19; `mt.lactate.arterial.basal_rest`), and deep forearm venous minus arterial lactate averaged **0.11 +/- 0.022 mmol/L** (SEM; range 0.00 to 0.27, positive in 13 of 14 and zero in 1; `mt.lactate.va_diff.forearm_rest`). In the 8 subjects with valid dual-vein dye-dilution blood flow (Table V, p. 676; mean flow 3.6 mL/min per 100 mL forearm), resting forearm lactate production was **0.42 +/- 0.116 umol/min per 100 mL forearm** (`mt.lactate.production.forearm_rest`), alongside O2 uptake **11.7 +/- 1.34 umol/min per 100 mL** (`mt.oxygen.uptake.forearm_rest`) and glucose uptake **0.38 +/- 0.143 umol/min per 100 mL** (`mt.glucose.uptake.forearm_rest`). Lactate V-A showed no correlation with O2 extraction, and accounted for about 60% of basal glucose uptake (Table VII, p. 678).
- **Resting blood lactate reference intervals** (Tietz 7e, 2023, ch. 35, p. 353.e15 / PDF p. 1141, `textbook`, `upgrade: true`, citing its ref. 85): arterial whole blood **0.3 to 1.5 mmol/L** (`bc.lactate.arterial.rest.range`), venous whole blood **0.3 to 2.0 mmol/L** (`bc.lactate.venous.rest.range`). Note that Rose and Post 5e (2001, p. 593 / PDF p. 717) also states basal whole-body lactic acid production of 15 to 20 mmol/kg/day (not promoted because its CHM-converted PDF has minor rendering overlap and cites secondary textbook refs).
- **What sets intracellular lactate:** qualitatively, the cytosolic LDH equilibrium (`[lactate]/[pyruvate]` proportional to `[NADH][H+]/[NAD+]`, Tietz 7e p. 353.e14, Rose and Post 5e p. 593) together with the steady-state balance of basal glycolytic production, mitochondrial oxidation, and MCT membrane export (non-goal). If basal glycolysis is added, oxygen debt must read cellular lactate *above* a resting baseline without going negative.

### Box 4: Vascular resistance or blood flow vs oxygen shortfall, venous lactate, or tissue PO2

**No source on hand** supplies an equation or human curve of a bed's vascular resistance or blood flow against oxygen debt, oxygen shortfall, venous lactate, or tissue PO2.

- Guyton and Hall 12e (2011), ch. 17, p. 192 (PDF p. 213), Fig. 17-2, shows a textbook curve for an **isolated dog leg** where blood flow rises to roughly **3 times normal** as arterial O2 saturation drops from 100% to 25% (animal, arterial saturation rather than tissue PO2 or debt, no equation).
- Guyton and Hall 12e, ch. 17, p. 192 (PDF p. 213) states that an 8-fold rise in tissue metabolism acutely raises blood flow about **4-fold** (Fig. 17-1) and that total cyanide poisoning raises local flow up to **7-fold**. On p. 194 (PDF p. 215), reactive hyperemia after arterial occlusion raises peak flow to **4 to 7 times normal** (corresponding to a 75% to 86% resistance drop at constant driving pressure, larger than the engine's current `S_d` = 0.5 default, which caps flow rise at 2-fold).
- Klabunde 2e (2012), ch. 7, pp. 156 to 157 (PDF pp. 170 to 171), gives schematic reactive and active hyperemia plots (Figs. 7.4 and 7.5) and notes wide inter-organ variation (skeletal muscle flow can rise over 20- to 50-fold during exercise due to high resting tone, while cerebral flow rises at most 2-fold).

### Box 5: Draft rows for [research 16](16-constants-and-what-binds-them.md)

| Draft ID / existing row | Symbol & crate key | Route | What measurable quantity binds it | Mapping / notes |
|---|---|---|---|---|
| `MT-010` (update) | `r_L = 2 r_g`; `mt.glucose-per-oxygen-short` (today 1/6) | inference | No in vivo human measurement of lactate made per unit O2 shortfall | ATP-equivalent bound revised from research 11's `38/6` (6.33) to **30/6 to 32/6** (5.00 to 5.33 mol lactate / mol O2 short; 2.50 to 2.67 mol glucose / mol O2 short) from `mt.atp_yield.glucose.*` (textbook tier). Today's 1/6 conserves glucose throughput, not ATP. |
| New (`mt.lactate-burn-speed`) | `k` (today 0.02 /s) | unknown | Intracellular lactate oxidation flux `J_ox` paired with intracellular lactate pool `N_cell` in intact human tissue at ample O2 | `k = J_ox / N_cell`, 1/s. No source on hand gives both `J_ox` and `N_cell` in the same bed; fallback is an inference record once resting `N_cell` and oxidation share are sourced. |
| New (`mt.lactate-burn-half-pressure`) | `K` (today 2 mmHg) | unknown | Tissue lactate oxidation rate as a function of measured intracellular PO2 in intact tissue | Half-max PO2 of lactate oxidation. No source on hand measures it; Guyton Fig. 40-11 (overall O2 uptake knee near 1 mmHg, half-max below 0.5 mmHg) is a schematic for total respiration, not lactate oxidation. |
| New (`mt.oxygen-per-lactate`, relates to `MT-012`) | `per_lactate` | model default / derivation | Depends on contract meaning: chemical oxidation takes **3 mol O2 / mol lactate** (exact stoichiometry, `C3H6O3 + 3 O2 -> 3 CO2 + 3 H2O`); ATP-deficit inverse of `r_L` is **6/32 to 6/30** (0.1875 to 0.20 mol O2 / mol lactate) | Converts cellular lactate `N` to published `oxygen_debt_per_bed` (arrow 90). Clarify contract convention in body 09 / research 16 before binding. |
| New (`N_rest`, conditional) | Resting cellular lactate (none in `burn.rs` today) | unknown | Human tissue biopsy or MRS intracellular lactate concentration at supine rest (mmol/kg tissue water) | Needed if basal glycolysis (Andres 1956) is introduced so debt reads `max(N - N_rest, 0)`. No source on hand measures intracellular `N_rest`. |
| `CV-080` (note) | `S_d` (today 0.5) | model default | Peak reactive hyperemia or maximal metabolic vasodilation flow ratio at constant driving pressure | `S_d = 1 - 1 / (F_peak / F_rest)`. Textbook reactive hyperemia peaks of 4 to 7x (Guyton p. 194) suggest 0.75 to 0.86 if applied uniformly, with large organ differences (Klabunde). No sourced debt-vs-resistance curve exists. |
| `CV-081` (note) | `K_d` (today `D * 1 ms`) | model default | Oxygen debt or shortfall at half-maximal resistance drop | No source on hand gives a curve of resistance against oxygen debt, venous lactate, or tissue PO2. |

## No source on hand

- **Kinetic form and constants for tissue lactate oxidation** (`l` vs cellular lactate and PO2, `k`, `K`, validity range): store searches returned only qualitative descriptions (Boron 2e p. 1256, Tietz 7e p. 353.e14, Guyton 12e Fig. 40-11).
- **Primary P:O ratio / ATP-per-glucose paper** and **in vivo lactate yield per unit O2 shortfall**: only textbook pathway accounts are on hand (Boron 2e 30 to 32, Berne and Levy 7e 36, Guyton 12e and Modern Nutrition 11e 38).
- **Resting human intracellular lactate concentration** (`N_rest`, biopsy or MRS): store searches returned arterial/venous blood values (Andres 1956, Tietz 7e) and basal forearm efflux (Andres 1956), no intracellular concentration.
- **Human curve of vascular resistance or blood flow vs oxygen debt, oxygen shortfall, venous lactate, or tissue PO2**: only textbook animal/schematic curves (Guyton 12e Fig. 17-2 isolated dog leg vs SaO2, reactive hyperemia peak range 4 to 7x; Klabunde 2e Figs. 7.4 and 7.5).
