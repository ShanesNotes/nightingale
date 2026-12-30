# 25: The peripheral chemoreflex on oxygen partial pressure

Type: research
Status: resolved
Blocked by: 11
Data: ns.peripheral_po2.*

**Question:** What form gives the peripheral chemoreflex's response on arterial oxygen partial pressure, which the carotid body senses, in place of saturation? [Research 11](11-law-forms-gas-loop.md)'s peripheral row reads `1 - S_a`, so [body ticket 11](../../body/issues/11-breathing-is-controlled.md)'s sensor reads arterial saturation. The two part when the dissociation curve shifts or a hemoglobin cannot carry oxygen, so the ticket that moves the curve revisits the reader.

Today's form: `u_p = G_p (1 - S_a) smooth_max(PaCO2 - B_p, 0, w)`, read at the sampled systemic arteries.

- [x] A form on arterial oxygen partial pressure with carbon dioxide's interaction, with the source and the range it was fitted over
- [x] Whether it meets Weil's and Douglas's healthy data as well as the saturation form does
- [x] How it behaves in hyperoxia against Dahan's hyperoxic slopes, where research 11's form cuts the gain by more than 90%
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it

**Non-goals:** the gains' values ([research 22](22-the-chemoreflex-gains-awake-and-asleep.md)), and disease of the carotid body.

## Answer

Replace `1 - S_a` with the two-term Lloyd-Cunningham hyperbolic interaction on arterial oxygen partial pressure (`PaO2`), guarded against its pole by `smooth_max`:

`u_p = (G_p0 + G_pH / smooth_max(PaO2 - C, eps, w_o)) smooth_max(PaCO2 - B_p, 0, w)`

Writing the baseline (`G_p0`) and hyperbolic hypoxic (`G_pH`) gains separately avoids a redundant scale parameter and stays well behaved when `G_p0` is zero (unlike factoring out `1 + A_0 / (PaO2 - C)`). It uses only existing contract operators (`subtract`, `smooth_max`, `divide`, `add`, `multiply`, `scale`). When implemented, the ticket that moves the dissociation curve must also flip the `compile_fail` doctest on `ArterialGases` in `crates/ng-contract/src/catalog.rs` (which currently exposes `oxygen_saturation` and forbids `oxygen_partial_pressure`).

### Primary sources and curated data

All promoted numbers in `data/packet-reference-man.jsonl` (`ns.peripheral_po2.*`) were checked against the original PDF page images in the local archive (`asrog`):

- **Weil et al. 1970** (`J Clin Invest 49:1061-1072`, `doi:10.1172/JCI106322`, `PMC322574`): `C = 32 mmHg` (p. 1064 and Fig 4 p. 1065, extrapolated from 18 studies in 6 normal men); Table II `PACO2` means `32.1`, `37.5`, and `42.3 mmHg` (p. 1066, `n = 6`); Table III arterial `PaO2` range `36.0` to `141.0 mmHg` across 66 serial samples in 4 normal men (pp. 1068-1069).
- **Dahan et al. 1990** (`J Physiol 428:485-499`, `doi:10.1113/jphysiol.1990.sp018223`, `PMC1181658`): Table 1 (p. 491) Group I, II, and III peripheral `CO2` sensitivity (`G_p`) in normoxia (`PET,O2 14.5 kPa`) and hyperoxia (`PET,O2 >= 70 kPa`), showing inter-subject spread (3 subjects each; note the table prints group run counts summing to 65 normoxic runs alongside the pooled row `n = 67`).

The primary PDFs of Lloyd, Jukes, and Cunningham 1958 (`Q J Exp Physiol 43:214`), Grodins et al. 1967 (`J Appl Physiol 22:260`), and Douglas et al. 1982 (`Am Rev Respir Dis 125:286`) are not in the local archive, so no numbers from them enter `data/`. They are cited strictly for form lineage and literature comparison. Pooled Dahan means and Weil Table I/II `A` and `VE0` values stay under `ns.chemoreflex.*` in research 22 to avoid overlap.

### Candidate forms and fitted range

| Candidate form | Lineage | Fitted or tested range | Contract impact |
|---|---|---|---|
| `G_p0 + G_pH / smooth_max(PaO2 - C, eps, w_o)` times `smooth_max(PaCO2 - B_p, 0, w)` | Lloyd, Jukes, and Cunningham 1958; Weil et al. 1970 p. 1064 (`VE = VE0 + A / (PAO2 - 32)`) | Weil Table III `PaO2` `36.0` to `141.0 mmHg`, Table II `PACO2` `28.2` to `46.3 mmHg`; Dahan Table 1 `PET,O2` `10` to `>= 70 kPa` (`75` to `>= 525 mmHg`) | `smooth_max` keeps `divide` strictly positive for all `PaO2`; no new operator |
| `G_p (c_0 + exp(-PaO2 / K_O2)) smooth_max(PaCO2 - B_p, 0, w)` | Grodins 1967 class (`K_O2 = 20 mmHg`, i.e., `0.05 /mmHg`) | Model comparison only (primary PDF not on hand) | No pole; fails Dahan hyperoxia and hypoxia jointly (below) |
| `G_p (c_0 + (1 - S_0(PaO2))) smooth_max(PaCO2 - B_p, 0, w)` | Fixed-curve Hill (Dash 2016 at standard `pH 7.40`, `PCO2 40 mmHg`, `37 C`) | Same as research 11 (`PO2 0` to `150 mmHg`) | Removes Bohr and COHb shifts, but still fails Dahan hyperoxia (below) |

### Comparison against Weil 1970 and Douglas 1982

Within-subject linear fits `VE = VE0_s + k_s f(O2)` on all `n = 66` paired arterial blood rows of Weil 1970 Table III (`PaO2 36.0` to `141.0 mmHg`, pp. 1068-1069), compared with research 11's `1 - S_a`:

| Form | Shared parameter | `PaO2` pooled `R^2` (`n = 66`) | `PaO2` RMSE (L/min) | `PAO2` pooled `R^2` (`n = 64`) | `R^2` vs `1 - S_a` over `SaO2 75%` to `97%` |
|---|---|---|---|---|---|
| `1 - S_a` (Severinghaus std) | fixed | `0.9481` | `1.566` | `0.9615` | `1.0000` |
| `1 - S_a` (Dash std) | fixed | `0.9477` | `1.573` | `0.9615` | `1.0000` |
| `1 - S_a` (Bohr pH-shifted Sev) | fixed | `0.9494` | `1.547` | (arterial pH) | (shifts with pH) |
| Measured `CaO2` (`n = 63`) | data | `0.9224` | `1.887` | (arterial) | (linear in content) |
| Hyperbolic `1 / (PaO2 - 32)` | `C = 32 mmHg` (Weil p. 1064) | `0.8304` | `2.832` | `0.8842` | `0.9592` |
| Hyperbolic `1 / (PaO2 - C)` | `C = 15.5 mmHg` (`17.0` on `PAO2`) | `0.9420` | `1.655` | `0.9613` | `0.9987` |
| Exponential `exp(-PaO2 / 20)` | `K_O2 = 20 mmHg` | `0.9513` | `1.517` | `0.9621` | `0.9990` |
| Exponential `exp(-PaO2 / K_O2)` | `K_O2 = 21.5 mmHg` | `0.9520` | `1.507` | `0.9625` | `0.9976` |

- **Why `C = 32 mmHg` lags on Weil Table III:** The pole at `32 mmHg` bends too sharply near `36` to `45 mmHg` (subject E. B.-Q. drops to `R^2 = 0.650`, R. McG. `0.920`). Refitting `C` to `15.5 mmHg` on arterial `PaO2` (`17.0 mmHg` on `PAO2`) restores parity with `1 - S_a` (`R^2 = 0.9420` vs `0.9481`; on `PAO2`, `0.9613` vs `0.9615`).
- **Carbon dioxide scaling (Weil Table II, p. 1066, `n = 6`):** Mean `A` grows nearly linearly across `PACO2 = 32.1`, `37.5`, and `42.3 mmHg` (`30.2`, `181.0`, `453.4`), giving mean-row fit `A = 41.21 (PACO2 - 31.92)` (`R^2 = 0.9612`) and per-subject extrapolated `B_p = 31.72 mmHg` (SD `3.18`, range `28.32` to `36.98`, individual `R^2 = 0.928` to `0.999`). This matches the multiplicative `smooth_max(PaCO2 - B_p, 0, w)` structure.
- **Douglas 1982 linearity context:** Douglas 1982 (`Am Rev Respir Dis 125:286`, literature abstract only) reports linear hypoxic slopes against `SaO2` (`1.07` awake, `0.63` NREM, `0.33 L/min/% SaO2` REM). Over `SaO2 75%` to `97%` (`PaO2 40.0` to `90.6 mmHg`), both `1 / (PaO2 - 15.5)` (`R^2 = 0.9987`) and `exp(-PaO2 / 20)` (`R^2 = 0.9990`) are virtually linear in `1 - S_a`. The two-term baseline `G_p0` is constant in `PaO2`, so it contributes zero slope to `dVE/dPaO2` at fixed `PaCO2` and does not distort the hypoxic slope.

### Hyperoxia behavior against Dahan 1990

Dahan 1990 Table 1 (p. 491, `n = 9` men, 170 runs) reports peripheral `CO2` sensitivity `G_p` at `PET,O2` `10 kPa` (`75.0 mmHg`), `14.5 kPa` (`108.8 mmHg`), and `>= 70 kPa` (`>= 525.0 mmHg`): observed means `7.11`, `4.36`, and `1.29 L/min/kPa` (`hyp/nor = 1.631`, `hpx/nor = 0.296`, a `70.4%` fall in hyperoxia).

| Form | Pure (`c_0 = 0`) `hyp/nor` | Pure `hpx/nor` (% drop) | Two-term fit `G_p = g_0 + g_1 f(O2)` | Two-term RMSE (L/min/kPa) | `g_0 / G_p(norm)` |
|---|---|---|---|---|---|
| Observed Dahan Table 1 | `1.631` | `0.296` (`70.4%`) | `[7.11, 4.36, 1.29]` | `0.000` | (target) |
| `1 - S_a` (Severinghaus std) | `2.904` | `0.0092` (`99.1%`) | `1.73 + 109.6 f` -> `[7.35, 3.66, 1.75]` | `0.50` | `0.472` |
| `1 - S_a` (Dash std) | `2.763` | `0.0120` (`98.8%`) | `1.67 + 108.5 f` -> `[7.34, 3.72, 1.70]` | `0.46` | `0.449` |
| `exp(-PaO2 / 20)` | `5.407` | `0.0000` (`100.0%`) | `2.25 + 216.1 f` -> `[7.33, 3.19, 2.25]` | `0.88` | `0.705` |
| `1 / (PaO2 - 32)` | `1.785` | `0.1557` (`84.4%`) | `0.75 + 274.3 f` -> `[7.13, 4.32, 1.31]` | `0.025` | `0.174` |
| `1 / (PaO2 - 30)` | `1.745` | `0.1605` (`84.0%`) | `0.71 + 288.1 f` -> `[7.11, 4.36, 1.29]` | `0.003` | `0.162` |
| `1 / (PaO2 - 15.5)` | `1.567` | `0.1830` (`81.7%`) | `0.43 + 389.2 f` -> `[6.97, 4.60, 1.19]` | `0.171` | `0.093` |

- **Hyperoxia distinguishes the forms decisively.** Pure `1 - S_a` removes `99%` of peripheral gain, and `exp(-PaO2 / 20)` removes `100%`. Even with an added constant `c_0`, neither curve matches Dahan's mild-hypoxia-to-hyperoxia ratio simultaneously (`RMSE = 0.46` to `0.88 L/min/kPa`; an exponential matching `hyp/nor = 1.631` alone needs `K_O2 = 69.0 mmHg`, losing the hypoxic bend in Weil Table III).
- **The two-term hyperbola matches all three Dahan regimes.** At `C = 32 mmHg`, `RMSE = 0.025 L/min/kPa`; with a realistic A-a gradient (`PaO2 = 68, 100, 500 mmHg`), `C = 15.5 mmHg` improves from `RMSE = 0.171` to `0.131 L/min/kPa` (`g_0 = 0.51`, `g_1 = 341.1`) and `C = 20 mmHg` gives `RMSE = 0.077`. So `C` around `15.5` to `20 mmHg` best balances Weil's arterial hypoxia curve, Douglas's linearity vs `SaO2`, and Dahan's three `O2` levels, whereas Weil's `C = 32 mmHg` is sharper in severe hypoxia and slightly tighter on Dahan's means.
- **Inter-subject spread and caveats.** In Dahan Table 1, Group I (3 subjects, `5.60` to `0.41 L/min/kPa`) falls `92.7%`, Group II (`4.30` to `1.17`) falls `72.8%`, and Group III (`3.19` to `2.28`) falls `28.5%`. Because `1 / (PaO2 - C)` alone retains `15.6%` (`C = 32`) to `18.3%` (`C = 15.5`) at `525 mmHg`, Group I yields a slightly negative `g_0` (`-0.55` to `-0.75`) when fitted to one pole, showing that individual subjects vary widely in baseline hyperoxic persistence. Weil (p. 1070) also warns that extrapolating the empirical hyperbola to high `PaO2` is artificial, and Dahan (p. 491) reports a separate `15%` fall in central `CO2` sensitivity in hyperoxia.

### Constant rows for research 16

These rows replace `NS-031` (`G_p` on `1 - S_a`) when the peripheral sensor switches to `PaO2`; `NS-032` (`B_p`) and `NS-033` (`w`) keep their definitions. As in research 16, `at the instant` is "yes" for `G_p0`, `G_pH`, `C`, and `B_p` because the sources fit per-breath ventilation while the engine evaluates release inside each tidal breath.

| Research 16 ID | Constant (proposed key) | Route | Measurable quantity that binds it | Mapping (with units) | Works on hand |
|---|---|---|---|---|---|
| replaces `NS-031` (baseline) | `G_p0` (`ns.peripheral-po2-base-gain`), release per Pa | **sourced** | Asymptotic high-`PaO2` intercept of the peripheral `CO2` sensitivity fit `S_CO2,p(PaO2) = g_0 + g_1 / (PaO2 - C)` across mild hypoxia, normoxia, and hyperoxia (healthy adults awake) | `G_p0 = g_0 / (dV'E/du)`, with `g_0` in `(m^3/s)/Pa` and `dV'E/du` the resting loop's ventilation per unit release (`PImax` MS-002, `eps` MS-003, `C_L` RS-001, `C_W` RS-002, `R_aw` RS-004) | Dahan 1990 Table 1 p. 491 (primary, in store) |
| replaces `NS-031` (hypoxic) | `G_pH` (`ns.peripheral-po2-hypoxic-gain`), release | **sourced** | Hypoxic slope coefficient `g_1` of `S_CO2,p(PaO2) = g_0 + g_1 / (PaO2 - C)`, or equivalently Weil's `A` slope `dA/dPaCO2` | `G_pH = g_1 / (dV'E/du)` (same resting loop calibration; `g_1` in `m^3/s` since `PaO2` and `PaCO2` cancel) | Dahan 1990 Table 1 p. 491; Weil 1970 Table II p. 1066 (primary, in store) |
| new row | `C` (`ns.peripheral-po2-asymptote`), Pa | **sourced** | Hypoxic asymptote fitted jointly across progressive isocapnic hypoxia curves (arterial `PaO2`) and multi-level `PET,O2` `CO2` steps | Identity after `mmHg` to `Pa` by `133.322` (`32 mmHg` from Weil p. 1064; `15.5 mmHg` refitted to Weil Table III arterial `PaO2`; `15.5` to `20 mmHg` jointly balances Weil and Dahan) | Weil 1970 p. 1064, Table III pp. 1068-1069; Dahan 1990 Table 1 p. 491 (primary, in store) |
| keeps `NS-032` | `B_p` (`ns.peripheral-offset`), Pa | **sourced** | Extrapolated `PaCO2` intercept where Weil's `A` vanishes across `PACO2` levels, or ratio of hypoxic to peripheral `CO2` slope | Identity after `mmHg` to `Pa` by `133.322` (Weil Table II mean-row `31.92 mmHg`; per-subject mean `31.72 mmHg`, SD `3.18`) | Weil 1970 Table II p. 1066; Dahan 1990 Table 1 p. 491 (primary, in store) |
| keeps `NS-033` | `w` (`ns.peripheral-smoothing`), Pa | **model default** | Numerical smoothing width rounding the hard `PaCO2` threshold | Identity, Pa | none named |
| new row | `eps` (`ns.peripheral-po2-floor`), Pa | **model default** | Positive floor keeping `divide` valid if `PaO2 <= C` (never reached in healthy adults, where Table III stays `>= 36 mmHg`) | Identity, Pa | none named |
| new row | `w_o` (`ns.peripheral-po2-smoothing`), Pa | **model default** | Numerical smoothing width rounding `smooth_max(PaO2 - C, eps, w_o)` | Identity, Pa | none named |

Note: `crates/ng-nervous/src/chemoreflex.rs` normalizes the peripheral sensor deviation by `ns.peripheral-width` (`w_p`) and scales the dimensionless ratio by `ns.peripheral-gain`. When switching to `PaO2`, `G_p0` and `G_pH` fold into `chemoreflex.rs` alongside `ns.peripheral-gain` (with `G_p0 / G_pH` setting the relative weighting inside `measure()` and `research 22` calibrating the overall gain on the closed loop).
