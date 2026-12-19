# 21: The chest wall's relaxed volume between supine and upright

Type: research
Status: resolved
Claimed by: p0-research
Blocked by: 11
Data: rs.dead_space.anatomic.*, rs.frc.seated.young_men

**Question:** How does the chest wall's relaxed volume, and with it the resting lung volume, move with the trunk's angle between lying flat and sitting up, and by how much? [Body ticket 10](../../body/issues/10-lungs-breathe.md)'s second PR states the move as linear in the sine of the trunk's angle with a synthetic slope, and [research 11](11-law-forms-gas-loop.md)'s resting volume row found the direction and the two ends only (Nunn's Figure 11, about 3,500 mL upright and 2,500 mL supine; Katz 2018) and no volume at angles between.

Today's form, in `crates/ng-respiratory/src/airway.rs`:

- `V_W0 = V_W0,supine + dV_W rise / L`, with `rise` the carotid sinus's height over the systemic arteries under the drive frame's posture and `L` its distance up the trunk, 0.2, so `rise / L` is the sine of the trunk's angle. The slope `dV_W` is 10,000 against a supine relaxed volume that the packet holds at 66,997.6: 75,750, the synthetic relaxed volume at which the lung rests at 57,000 with no drive, less the pump's mean pull, so the breath's means are the body's admitted ones. Neither figure is a source's; Nunn's are lung volumes, about 2,500 mL supine and 3,500 mL upright. Sitting up raises the resting volume by 5,000 of 57,000 and lowers the pleural pressure at rest by 0.8.
- The pleural pressure at rest follows: `P_pl,rest = -E_L E_W (V_W0 - V_L0) / (E_L + E_W)`.

- [x] The resting lung volume (FRC) at angles between supine and upright, as a curve or as values at stated angles, with the population and the method
- [x] Whether the move is the chest wall's relaxed volume alone, or the lung's or the chest wall's compliance moves with posture too, with the source
- [x] Whether the legs' position (dependent, horizontal, standing) moves the resting volume at a given trunk angle
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it

**Non-goals:** the lung's and the chest wall's values at rest supine, which [research 19](19-the-alveolar-units-values.md) asks for, and posture's effect on the circulation.

## Answer

Four works on hand in the evidence store (plus one OpenAlex abstract capture for a paywalled primary lead) answer all four boxes: `Fowler 1950` gives a direct primary spirometric measurement of `FRC` across sitting, `45 to 60 deg` semi-reclining in bed, and supine in the same conscious young men; `Nunn 1969` gives `30 deg` reverse Trendelenburg, `30 deg` Trendelenburg, and lithotomy shifts alongside posture-stratified static lung and chest wall compliances; `Katz et al. 2018` synthesizes 29 healthy-adult posture studies including standing versus sitting; and `Hall et al. 2021` (ERS GLI) + `Wagner et al. 1974` anchor seated `FRC` variability. `Lumb and Nunn 1991` (`Anesthesiology 75:983 to 989`) sits behind a paywall; only its OpenAlex abstract (`searches/registry/lumb-nunn-1991-frc-body-positions-openalex.json`) is on hand, so its numbers are reported below as abstract-tier corroboration and kept out of `data/` ([research 05](05-parameters.md) Comment).

The search: full-text and registry inspection across `nightingale-evidence` and `nightingale-evidence-store` for `Fowler 1950`, `Katz 2018`, `Hall 2021`, `Nunn 1969` (pp. 46 to 50, 55, 66 to 70, Tables 3 and 4), `Wagner 1974` (Group III supine vs erect), and `Lumb and Nunn 1991`, plus DuckDB queries for `"functional residual capacity" posture`, `"semi-reclining" FRC`, `"head-up tilt" FRC`, `"Trendelenburg" FRC`, and `"standing" "sitting" FRC`.

### What the works on hand hold

| Work | Tier | Who, how many, how | What it gives |
|---|---|---|---|
| Fowler 1950, J Clin Invest 29:1437 to 1438, full text (p. 1437, Table I p. 1438) | primary | 5 healthy male physicians aged 27 to 35 y, volumes BTPS. Continuous 8 to 10 min closed-circuit O2 rebreathing into a 6 L recording Benedict-Roth spirometer with CO2 absorber on a rapid hinged-back chair across three postures: sitting in a chair, semi-reclining in bed (`head and trunk elevated 45 to 60 deg above the bed`), and supine in bed with one pillow | All 5 men had smaller FRC in semi-reclining and supine than when sitting: mean decrease from sitting was **`556 mL` semi-reclining (`45 to 60 deg`)** and **`787 mL` supine** (p. 1437). Equivalently, **rising from supine (`0 deg`)**: `+231 mL` at `45 to 60 deg` semi-reclining in bed (`29.4%` of the full rise), and **`+787 mL` sitting upright**. Dead space moved in parallel (`100.6`, `124.2`, `146.8 mL`, `rs.dead_space.anatomic.*`) |
| Nunn, Applied Respiratory Physiology 1e, 1969 (reprinted 1972), full text (Table 3 p. 50, Table 4 p. 55, pp. 46 to 48, 66 to 70) | textbook (Table 3's anaesthetized shifts cite Wood-Smith, Horne and Nunn 1961) | Conscious adult summary + anaesthetized supine-referenced posture series | Conscious FRC (Table 3 p. 50, Fig. 11 pp. 46 to 47): `2,500 mL` supine, `3,500 mL` upright (`+1,000 mL`). Anaesthetized FRC changes relative to supine (Table 3 p. 50): **`30 deg` Trendelenburg `-95 mL`**, **`30 deg` reverse Trendelenburg `+213 mL`**, **lithotomy `-67 mL`**, prone `+70 mL`, lateral `+300 mL`. Static compliances (Table 4 p. 55): conscious `C_L` rises from **`150 mL/cmH2O` supine** to **`200 mL/cmH2O` upright**, while thoracic cage `C_W` is **`200 mL/cmH2O`** (p. 66 notes Ferris et al. 1952 suggested seated `C_W` 30% above supine; p. 67 states no physiological factor apart from abdominal muscle tone importantly alters `C_W`) |
| Katz, Arish, Rokach, Zaltzman and Marcus 2018, BMC Pulm Med 18:159, full text (Results and Discussion) | compiled (systematic review, no pooled meta-analysis) | 43 studies (29 in healthy subjects) comparing pulmonary function across body positions | FRC is consistently higher in standing and sitting than supine across healthy cohorts (citing Chang 2005 in 20 healthy men aged `28.3 +/- 4.8 y`, Yap 2000, Watson 2005), while TLC and RV do not differ significantly between sitting and supine. Discussion explains why **standing exceeds sitting**: sitting flexes the hips and presses abdominal organs higher against the diaphragm, takes backrest constraint on the thorax, and pools less blood into the legs than standing. Reports no intermediate-angle FRC table |
| Lumb and Nunn 1991, Anesthesiology 75:983 to 989, OpenAlex registry abstract (`412c6dc3...`) | primary, abstract only (paywalled; unbound in `data/`) | 13 conscious healthy male volunteers, sitting and four horizontal positions, by RIP and lung-volume testing | Sitting-to-supine FRC decrease **`806 +/- 293 mL` (`p < 0.001`)**, closely matching Fowler 1950's `787 mL`. Relative to flat supine: supine with arms raised above head `+252 +/- 329 mL` (`p < 0.01`); prone and lateral `+350 mL` (`p < 0.001`, still `~450 mL` below sitting). Ribcage contribution to tidal breathing: `70 +/- 11%` sitting vs `32 to 36%` across horizontal postures |
| Hall et al. 2021, Eur Respir J 57:2000289, full text (Table 2 p. 4, Table 3 p. 5, p. 8, p. 10) & Wagner et al. 1974 (Table I p. 58) | compiled standard & primary | 7,190 seated healthy European-ancestry observations aged 5 to 80 y (Hall 2021); 7 young men aged 21 to 24 y (Wagner 1974) | Seated FRC growth plateaus by age 20 y with population CV `~20%` (normal limits `60 to 140%`, Hall p. 10); seated young-male FRC `3.89 +/- 0.56 L` (`rs.frc.seated.young_men`) |

### 1. Resting lung volume (FRC) at angles between supine and upright

Measured relative to flat supine (`0 deg`, `sin = 0`), the works on hand give four trunk angles:

- **`-30 deg` (`sin = -0.500`, `30 deg` Trendelenburg, whole body tilted head-down, anaesthetized):** **`-95 mL`** (`Nunn 1969` Table 3 p. 50).
- **`+30 deg` (`sin = +0.500`, `30 deg` reverse Trendelenburg, whole body tilted head-up with hips straight, anaesthetized):** **`+213 mL`** (`Nunn 1969` Table 3 p. 50).
- **`+45 to +60 deg` (`sin = +0.707 to +0.866`, semi-reclining in bed with trunk elevated `45 to 60 deg` and legs horizontal on the bed, conscious young men, `n = 5`):** **`+231 mL`** above supine (`556 mL` below sitting; `Fowler 1950` p. 1437).
- **`+90 deg` (`sin = +1.000`, sitting upright in a chair, conscious young men):** **`+787 mL`** above supine in `Fowler 1950` (`n = 5`, p. 1437), corroborated by **`+806 +/- 293 mL`** in `Lumb and Nunn 1991`'s abstract (`n = 13`) and `+1,000 mL` in `Nunn 1969` Table 3 (p. 50, upright reference).

**Shape against `sin(theta)`:** `Fowler 1950`'s semi-reclining bed measurement (`+231 mL` at `sin = 0.707 to 0.866`, only **`29.4%`** of the `+787 mL` sitting rise) proves that **trunk elevation in bed with horizontal legs is strongly sub-linear in `sin(theta)`**: two-thirds of the sitting rise (`+556 mL`) occurs between semi-reclining in bed and sitting upright in a chair, when the pelvis and thighs drop so abdominal viscera fall away from the diaphragm. Conversely, whole-body head-up tilt with straight hips (`+213 mL` at `sin(30 deg) = 0.500`, `Nunn 1969` Table 3) is much closer to half of an anaesthetized tilt range. Therefore, `airway.rs`'s `V_W0 = V_W0,supine + dV_W (rise / L)` is an explicit **model default interpolation** that hits the supine (`sin = 0`) and upright (`sin = 1`) endpoints exactly (`+787 mL` from `Fowler 1950`), while over-predicting hip-flexed bed semi-recumbency (`45 to 60 deg`) by `325 to 450 mL`. A primary head-up tilt-table `FRC` series (`0, 15, 30, 45, 60, 90 deg` with straight hips in conscious young adults) is not in the store and would separate pure trunk-sine hydrostatics from hip flexion.

### 2. Relaxed volume alone, or compliance changes too?

**Both `V_W0` and measured static `C_L` move with posture in people, while `C_W` is treated as posture-invariant:**

- **What moves in people (`Nunn 1969` Table 4 p. 55, pp. 46 to 48, 66 to 70):** Gravity pulling the abdominal contents caudad shifts the relaxed chest wall/diaphragm equilibrium volume `V_W0` upward (`Fig. 11` pp. 46 to 47: zero-pleural-pressure chest wall volume rises from `~500 mL` above `FRC` supine, `~3,000 mL`, to `~1,000 mL` above `FRC` upright, `~4,500 mL`). At the same time, conscious static lung compliance `C_L` rises from **`150 mL/cmH2O` supine** to **`200 mL/cmH2O` upright** (`+33%`, Table 4 p. 55) because the upright lung operates higher on its pressure-volume curve with less intrathoracic blood volume and less dependent small-airway closure. Thoracic cage compliance `C_W` stays at **`200 mL/cmH2O`** (`Table 4` p. 55 and p. 67; p. 66 notes Ferris et al. 1952's suggestion of a `30%` higher seated `C_W`, which Nunn does not adopt).
- **Mapping to `dV_W` (`RS-006`, key `rs.wall-rest-rise`) in `airway.rs`:** Because `airway.rs` holds constant `E_L` and `E_W` across postures (`FRC = (E_L V_L0 + E_W V_W0) / (E_L + E_W)` at zero drive, and `dFRC = dV_W E_W / (E_L + E_W)` even under a held mean muscle pressure `P_mus,rest`), the required wall-rest rise is **`dV_W = dFRC (E_L + E_W) / E_W = dFRC (C_L + C_W) / C_L`**:
  - From `Fowler 1950`'s primary `dFRC = +787 mL` paired with [research 19](19-the-alveolar-units-values.md)'s supine `C_L = 150 mL/cmH2O` and `C_W = 200 mL/cmH2O` (`(C_L + C_W) / C_L = 7 / 3`): **`dV_W = 787 * 7 / 3 = 1,836.3 mL`**, which lowers resting pleural pressure on sitting by `dP_pl = -dFRC * E_L = -787 / 150 = -5.25 cmH2O = -3.86 mmHg`.
  - If `packet.rs` instead uses upright `C_L = 200 mL/cmH2O` (`E_L = E_W`, `(C_L + C_W) / C_L = 2`): **`dV_W = 787 * 2 = 1,574.0 mL`**, lowering resting pleural pressure on sitting by `dP_pl = -787 / 200 = -3.935 cmH2O = -2.89 mmHg` (closer to the `-1.84 mmHg` supine to `-3.68 mmHg` upright difference in Nunn because the real lung's `33%` compliance rise absorbs part of the transpulmonary recoil). Both mappings are stated so the builder matches whichever single `E_L` `packet.rs` binds.

### 3. Does the legs' position move the resting volume at a given trunk angle?

**Yes, at every trunk angle tested in the store:**

1. **Vertical trunk (`90 deg`), standing (legs vertical) versus sitting (thighs horizontal, hips flexed):** `Katz et al. 2018` (Discussion, citing Chang 2005 in 20 healthy young men, Yap 2000 and Watson 2005) reports higher `FRC` and static lung volumes in **standing than sitting** despite identical vertical trunk orientation, attributing the loss in sitting to hip flexion pushing abdominal organs upward against the diaphragm, chair-backrest restriction of ribcage expansion, and greater lower-limb venous pooling when standing.
2. **Horizontal trunk (`0 deg`), legs flat supine versus lithotomy (hips and knees flexed, legs raised):** `Nunn 1969` Table 3 (p. 50) reports a **`-67 mL`** fall in `FRC` in lithotomy relative to flat supine.
3. **Inclined trunk (`45 to 60 deg` vs `30 deg`), legs horizontal in bed versus straight-body tilt:** `Fowler 1950`'s semi-reclining bed position (`45 to 60 deg` trunk, horizontal legs) raises `FRC` by only `+231 mL`, nearly no more than `30 deg` reverse Trendelenburg with straight hips (`+213 mL`, `Nunn 1969` Table 3). Because `airway.rs` reads only the trunk vector (`carotid sinus` minus `systemic arteries`), it does not separate sitting from standing or flat supine from lithotomy at rung 0.

### 4. Rows for research 16

| Row | Constant and key | Binds it | Source and value on hand | Contract value |
|---|---|---|---|---|
| RS-006 | `dV_W` (`rs.wall-rest-rise`) | Sitting minus supine `FRC` in the same healthy adults, scaled by `(E_L + E_W) / E_W = (C_L + C_W) / C_L` | Fowler 1950 p. 1437 primary `dFRC = +787 mL` (`n = 5` men 27 to 35 y; Lumb and Nunn 1991 abstract `806 +/- 293 mL`, `n = 13`) with Nunn 1969 Table 4 p. 55 `C_W = 200` and `C_L = 150` supine (`200` upright). Linear-in-sine is a model default that hits supine and upright endpoints and over-predicts hip-flexed bed semi-recumbency (`+231 mL` at `45 to 60 deg`) | `1,836.3 mL` (at supine `C_L = 150`) or `1,574.0 mL` (at `C_L = 200`) |
| RS-007 | `L` (`rs.trunk-length`) | Distance along the trunk from `systemic arteries` (`0.5 m`) to `carotid sinus` (`0.7 m`) in the body map (`crates/ng-validate/src/body/anatomy.rs`) so `rise / L = sin(theta)` | Body map site coordinates (`0.7 m - 0.5 m = 0.2 m`, exact geometry identity) | `0.2 m` |
