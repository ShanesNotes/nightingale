# 18: How fast the heart's oxygen use follows its work, and the efficiency of muscle work

Type: research
Status: open
Blocked by: 11

**Question:** How fast does the heart's oxygen use follow a change in its work, and what share of the energy its fuel frees does muscle work take? [Body ticket 09](../../body/issues/09-tissues-respire.md) states the first as a model default with no source and holds the second at one.

Today's forms:

- Arrow 78's work, in `crates/ng-cardiovascular/src/walls/stroke_work.rs`: a memory `m` that follows the stroke work in systole, `dm/dt = k (S r - m)`, and falls in diastole, `dm/dt = -k m`, with `k` = 0.25 a second. `S r` is the summed contractile store times the activation's rate, the work every stroke-work route moves.
- The paying bed's demand, in `crates/ng-metabolism/src/burn.rs`: `D = D_basal + W e` at the heart's beds and `D_basal` at every other bed, with `e` the oxygen a unit of energy takes from the burns' contents. All the energy the burns free can pay work, so the efficiency of muscle work is one.

- [ ] A cited time course of myocardial oxygen consumption after a step in the heart's work, as a time constant or a form, with its source and tier, or the evidence that none exists
- [ ] The efficiency of the heart's work and of vascular smooth muscle's, as the work done over the energy the fuel frees, with its source and tier
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it

**Non-goals:** coronary flow's answer to the heart's oxygen use, which arrow 90's debt carries at rung 0, and the work of breathing on arrow 84 (body ticket 10).

Data: cv.cardiac_efficiency.gross.max, cv.cardiac_efficiency.gross.rest, cv.mvo2.rest.per_mass

## Findings

The evidence store (`beelink:~/nightingale-evidence-store`, strictly excluding `restricted/`) and the raw textbook PDFs and Physiome bundles on `asrog` were audited directly against their original PDF pages.

### 1. Myocardial oxygen consumption time course after a step in heart work

**No source on hand** for healthy humans.

- None of the medical physiology textbooks on hand (Guyton and Hall 12e and 13e, Berne and Levy 7e, Boron and Boulpaep 2e, Levick 6e, Ganong 26e, Klabunde 2e) reports a numeric time constant or fitted exponential form for myocardial oxygen consumption (`MVO2`) after a step in cardiac work. Guyton and Hall 12e (ch. 21, p. 248, PDF p. 268) notes only qualitatively that metabolic control of coronary blood flow overrides direct nervous effects "within seconds." Levick 6e notes that the myocardial phosphocreatine backup store sustains roughly 15 beats.
- The raw archive on `asrog` holds the Physiome CellML bundle `physiome-git-workspace--vanbeek_2007.bundle`, which cites van Beek JHM (*Am J Physiol Cell Physiol* 2007;293:C815-C829, doi:10.1152/ajpcell.00355.2006, PMID 17460105). The full paper PDF is **not on hand**. Its CellML abstract reports a computational skeleton model for the first phase of oxidative phosphorylation adaptation to steps in cardiac pacing rate: predicted generalized time constant `t(mito)` of `2.4 s` (high outer-membrane permeability), `15 s` (low permeability), and `3.7 s` (optimized permeability `21 uM/s`, matching isolated rabbit heart experiments with blocked glycolytic ATP synthesis, about 14 heartbeats). Because this is a model fit validated in rabbit heart with blocked glycolysis rather than a healthy human measurement, and the original PDF is absent, it is not entered into `data/`.
- `cv.work-speed` (`k = 0.25 /s`, `tau = 1/k = 4 s` in `crates/ng-cardiovascular/src/walls/stroke_work.rs`) therefore remains a **model default**. Note also that `stroke_work.rs` runs `dm/dt = k (S r - m)` in systole and `dm/dt = -k m` in diastole: `k` doubles as a beat-averaging filter and as the work-step lag.

### 2. Efficiency of the heart's work and of vascular smooth muscle's

#### Heart (myocardial) mechanical efficiency

All values on hand are **textbook tier** (`upgrade: true`); no primary human catheterization (for example Bing et al. 1949) or `11C`-acetate PET (for example Knaapen et al. 2007) PDF is on hand in the store. Every textbook value is far below the engine's current implicit efficiency of `1.0` (`100%`).

| Quantity | Value | Basis and notes | Source and locator | Tier | Record |
|---|---|---|---|---|---|
| Resting gross mechanical efficiency | `5% to 10%` | External work over total energy expended; cites ion-pump basal cost (~25%) and isovolumetric tension cost | Levick 6e, ch. 6.14, p. 109 (PDF p. 132) | `textbook` (`low`, `upgrade: true`) | `cv.cardiac_efficiency.gross.rest` |
| Maximum normal efficiency | `20% to 25%` | Work output over total chemical energy expenditure (heart failure cited as 5% to 10%, out of scope) | Guyton and Hall 12e, ch. 9, p. 110 (PDF p. 131) | `textbook` (`low`, `upgrade: true`) | `cv.cardiac_efficiency.gross.max` |
| Basal myocardial `VO2` | `8 to 10 mL/min/100 g` | Recorded as `0.08 to 0.10 mL/min/g`; nonbeating (asystolic) perfused heart falls to `<= 2 mL/min/100 g` | Berne and Levy 7e, ch. 16, pp. 340 to 341 (PDF pp. 354 to 355) | `textbook` (`low`, `upgrade: true`) | `cv.mvo2.rest.per_mass` |
| Worked resting gross efficiency | `~14%` | Single worked example without spread: 300-g heart at `9 mL O2/min/100 g` (`27 mL/min`, `130 cal/min` at RQ `0.82`) doing `8 kg-m/min` (`18.7 cal/min`), `18.7 / 130 = 14.4%` | Berne and Levy 7e, ch. 16, p. 341 (PDF p. 355), Eq. 16.9 | `textbook` (prose only, no spread) | none |
| Worked resting net efficiency | `~18%` | Same worked example after subtracting nonbeating asystolic `VO2` (`~2 mL/min/100 g`, leaving `7/9` of `130 cal/min`), `18.7 / (130 * 7 / 9) = 18.5%`. Berne and Levy calls this "actual gross mechanical efficiency"; subtracting basal metabolism makes it **net** efficiency | Berne and Levy 7e, ch. 16, p. 341 (PDF p. 355) | `textbook` (prose only, no spread) | none |
| Dynamic exercise efficiency | `~15%` | Single approximate figure without spread; flow rises more than pressure | Levick 6e, ch. 6.14, p. 109 (PDF p. 132) | `textbook` (prose only, no spread) | none |

**Gross vs net and `burn.rs`:** `crates/ng-metabolism/src/burn.rs` writes `D = D_basal + W e`, so `D_basal` is already billed separately. The efficiency that divides into incremental work oxygen is therefore **net** mechanical efficiency (`W_ext / (E_total - E_basal)`), not gross efficiency (`W_ext / E_total`). Furthermore, `stroke_work.rs` feeds `W` as summed contractile store times activation rate rather than external `P dV` stroke work alone, so wiring an efficiency factor must avoid double-counting internal/isovolumetric tension cost.

For skeletal muscle context (relevant to `burn.rs`'s breathing-work term, which shares `mt.oxygen-per-energy` with the heart): Guyton and Hall 12e (ch. 6, p. 78, PDF p. 99) states nutrient-to-work efficiency is `< 25%` (about half lost forming ATP and 40% to 45% of ATP energy converted to work); Berne and Levy 7e (ch. 12, p. 254, PDF p. 268) states ATP-to-mechanical-energy efficiency is `~65%` in isolated muscle and `40% to 57%` during steady-state ergometer exercise; Berne and Levy 7e (ch. 16, p. 341, PDF p. 355) gives `~60%` chemical efficiency for generating ATP by oxidative phosphorylation.

#### Vascular smooth muscle mechanical efficiency

**No source on hand.**

- None of the books or papers in `beelink:~/nightingale-evidence-store` or `asrog` reports mechanical efficiency (`work done / energy fuel frees`) for vascular smooth muscle.
- Guyton and Hall 12e (ch. 8, p. 93, PDF p. 114), Berne and Levy 7e (ch. 14, p. 290, PDF p. 304), and Levick 6e (ch. 12, p. 225, PDF p. 248) all quote the latch-state maintenance ratio (`1/10 to 1/300` or `1/300` the energy/ATP of comparable sustained skeletal muscle contraction). That ratio compares isometric force-maintenance cost to skeletal muscle, not work done over metabolic energy freed.

### 3. Draft rows for research 16

| ID (draft) | Parameter | Law, form and rung 0 | Measurable quantity and route | Mapping | At the instant | On hand |
|---|---|---|---|---|---|---|
| CV-work-speed | `k` (`cv.work-speed`). Binds at: body | Arrow 78's myocardial work memory (`crates/ng-cardiovascular/src/walls/stroke_work.rs`): `dm/dt = k (S r - m)` in systole, `dm/dt = -k m` in diastole | Time constant `tau` of myocardial oxygen consumption (or coronary sinus `O2` uptake) after a step change in cardiac work (pacing rate or load) in healthy adults. Route: **model default** until a primary human step-response study is on hand | `k = 1 / tau` (1/s), separating beat-averaging from metabolic lag if the two differ | no | None in store for humans; `vanbeek_2007.bundle` on `asrog` cites model/rabbit-heart `t(mito) = 3.7 s` (full PDF not on hand) |
| MT-heart-efficiency | `eta_heart` (new; enters `mt.oxygen-per-energy`). Binds at: heart bed | Paying bed demand (`crates/ng-metabolism/src/burn.rs`): `D = D_basal + W e` | Net left ventricular mechanical efficiency: external stroke power over incremental oxidative metabolic power above nonbeating/basal `MVO2` (catheterization with coronary sinus blood gas, or `11C`-acetate PET plus echocardiography/CMR) in healthy adults. Route: **sourced** (textbook tier on hand; primary study needed for upgrade) | `e = 1 / (eta_heart * E_per_O2)` in mol `O2` per J, where `E_per_O2` is metabolic energy freed per mol `O2` (from Weir/fuel mix); must align `W` definition (external `P dV` vs internal contractile power) | no | Levick 6e ch. 6.14 p. 109 (gross rest `5% to 10%`, exercise `~15%`); Guyton and Hall 12e ch. 9 p. 110 (max `20% to 25%`); Berne and Levy 7e ch. 16 pp. 340 to 341 (gross `~14%`, net `~18%` above `2 mL/min/100 g` asystolic `VO2`) |
| MT-vsm-efficiency | `eta_vsm` (new; vascular smooth muscle work). Binds at: muscle bed (or wall-work payer) | Paying bed demand (`crates/ng-metabolism/src/burn.rs`) for vessel-wall work | Mechanical work done during shortening over incremental metabolic energy freed (oxygen uptake plus lactate ATP equivalents) in isolated human vascular smooth muscle strips. Route: **unknown** (no source on hand) | `e_vsm = 1 / (eta_vsm * E_per_O2)` in mol `O2` per J; isometric tone maintenance belongs to basal/maintenance cost rather than shortening efficiency | no | None named for mechanical efficiency; textbooks cite only the `1/300` latch-state tension-maintenance ratio |

## Remaining gaps

- Primary human `MVO2` step-response time constant (or formal evidence of absence in vivo) is needed to move `cv.work-speed` off a model default.
- Primary human left ventricular mechanical efficiency (Bing et al. 1949 catheterization, Knaapen et al. 2007 `11C`-acetate PET) is needed to upgrade the three textbook-tier records and separate gross from net efficiency in `data/`.
- Primary vascular smooth muscle mechanical efficiency (work over energy freed, separate from isometric latch-state maintenance cost) is needed before charging vessel-wall work at an efficiency below `1.0`.
