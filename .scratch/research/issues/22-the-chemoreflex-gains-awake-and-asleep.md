# 22: The chemoreflex's gains awake and in NREM sleep

Type: research
Status: open
Blocked by: none
Data: ns.chemoreflex.*

The forms it sources values for are on main since nightingale#211 and nightingale#214, and the question reads the literature and needs no more merged code. The PR that binds the gains waits on this Answer: [body ticket 11](../../body/issues/11-breathing-is-controlled.md) states each value as synthetic and points here, and [body 38](../../body/issues/38-the-drive-moves-the-breaths-depth.md) binds none until it lands.

**Question:** Which cited values set the central and peripheral chemoreflex gains of a healthy adult at rest, awake and in NREM sleep, so the resting loop gives the measured ventilation slopes? [Research 11](11-law-forms-gas-loop.md) decided the controller's gains are calibrated until the resting loop gives Dahan's and Douglas's slopes, which are ventilation per mmHg of the whole loop, and bound no value. [Body ticket 11](../../body/issues/11-breathing-is-controlled.md) states each as a synthetic value.

Today's forms, on main as body 11 built them:

- The drive scale is `C = R - W s + (1 - L s) (G_p (x_p - r_p) / w_p - G_c (pH - r_c) / w_c)`, as `crates/ng-nervous/src/chemoreflex.rs` has it, with `R` the scale's rest, 1 in the body packet. The body packet's gains are synthetic: `G_c = 2 / 0.778` for the central arm and `G_p = 1 / 0.778` for the peripheral, relative gains 2 and 1 raised by 1 / 0.778 since the scale moves the breath's rate.
- The peripheral sensor reads `x_p = (1 - S_a) smooth_max(PaCO2 - B_p, 0, w)`, research 11's arm with its gain `G_p` in the scale above, and the peripheral offset `B_p` at 20.
- Sleep removes the wake drive `W`, 0.15, and lowers both gains by `L`, 0.4.

- [x] The whole loop's ventilation slope against carbon dioxide and against desaturation, awake and in NREM sleep, with the population and the method (Douglas 1982 ARRD 125/126 are abstract-only because full texts are paywalled; Dahan 1990 and Weil 1970 are full text with Table page images checked)
- [x] Each arm's share of the carbon dioxide response, and the peripheral offset (Dahan 1990 normoxia directly gives the shares; `B_p` is derived across studies via `NS-032` and sits near 34.5 to 37.8 mmHg, not the synthetic 20)
- [x] The wake drive's size, read as the shift of the apnoeic level between waking and NREM sleep, and each arm's sleep factor (abstract-only caveats: Skatrud and Dempsey 1983 report 2 normal adults and 1 chronic tracheostomy patient and do not measure an awake apnoeic threshold; Gothe 1981 omits `n` in the abstract)
- [x] Whether a gain that meets these slopes makes the loop swing at rest, since periodic breathing is a non-goal
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it (rows `NS-028` to `NS-036` already exist; key mapping listed below)
- [x] The steady change in arterial carbon dioxide a healthy adult shows for a stated change in carbon dioxide production or in inspired carbon dioxide, with the population and the method, so that once [body 38](../../body/issues/38-the-drive-moves-the-breaths-depth.md) has built depth, the whole loop, depth and rate together, can be sized against a cited figure and not by its slopes alone (Miyamoto 2015 gives arterial blood gas for 0% to 5% FICO2 in 40% O2 and Hashem 2025 gives PETCO2 for 0% to 3% FICO2 in normoxia; both have elevated seated baselines of 10.9 and 12.15 L/min, and a pure resting normoxic `delta VCO2` without exercise feedforward remains open)
- [x] The wake drive the cited values give stays below the drive scale's rest, so the sleeping baseline, the scale with no deviation at either sensor, stays above zero. It does not keep the scale above zero, since the arms still move it. The check of nightingale#214 showed the fault on a fixture admitted awake that slept at one second: a wake drive that reaches the rest admitted and faulted at sleep's onset. A body can also be admitted asleep, which that check did not run

The form of the sleep law that the cited gains land in is in [body 38](../../body/issues/38-the-drive-moves-the-breaths-depth.md)'s box from ticket 11.

**Non-goals:** REM sleep, the transport delays research 11 dropped, and how the drive splits into rate and depth ([research 23](23-how-the-drive-splits-into-rate-and-depth.md)).

## Answer

First pass curated from `beelink:~/nightingale-evidence-store` (excluding `restricted/` and MIMIC), page-image audits of raw PDFs from the read-only `asrog` archive (Dahan 1990 p. 491 Table 1; Weil 1970 pp. 1065 to 1066 Tables I and II), NCBI PMC full-text XML (Gederi 2014 `PMC4324174`; Miyamoto 2015 `PMC4629632`; Hashem 2025 `PMC12061692`), and PubMed abstracts (Douglas 1982 `PMID 7065538` and `7149440`; Skatrud and Dempsey 1983 `PMID 6415011`; Gothe 1981 `PMID 6790487`). No work duplicates `origin/main` or open PRs nightingale#329, nightingale#330, and nightingale#331. Ticket stays `open` until paywalled full texts and a quiet-rest normoxic arterial step are checked.

### 1. Whole-loop CO2 and desaturation slopes (awake and NREM)

- **Dahan et al. 1990** (`dahan-1990-oxygen-co2`, full text, Table 1 p. 491 image checked; 9 healthy men 20 to 26 y, seated with face mask, dynamic end-tidal forcing +1 kPa PETCO2 steps, two-compartment fit, `primary_fitted`):
  - Normoxia (`PETO2` 14.5 kPa, 67 runs): `G_c = 10.04` (SD `3.04`) L/min/kPa (`1.339` L/min/mmHg), `G_p = 4.36` (SD `1.37`) L/min/kPa (`0.581` L/min/mmHg), total `G_c + G_p = 14.40` L/min/kPa (`1.920` L/min/mmHg), apnoeic threshold `B = 4.36` (SD `0.34`) kPa (`32.70` mmHg).
  - Hyperoxia (`PETO2 > 70` kPa, 76 runs): `G_c = 8.46` (SD `1.97`), `G_p = 1.29` (SD `0.71`) L/min/kPa, `B = 3.71` (SD `0.46`) kPa (`27.83` mmHg).
  - Hypoxia (`PETO2` 10 kPa, 27 runs): `G_c = 9.91` (SD `3.52`), `G_p = 7.11` (SD `2.81`) L/min/kPa, `B = 4.44` (SD `0.40`) kPa (`33.30` mmHg).
- **Douglas et al. 1982 HCVR** (`douglas-1982-hcvr-sleep`, abstract, `certainty: low`; 12 healthy adults, modified rebreathing): awake `1.60` (SE `0.19`), NREM `0.75` (SE `0.08`), REM `0.45` (SE `0.10`) L/min/mmHg.
- **Douglas et al. 1982 HVR** (`douglas-1982-hvr-sleep`, abstract, `certainty: low`; 6 healthy men, progressive isocapnic hypoxia): awake `1.07` (SE `0.19`), NREM `0.63` (SE `0.09`), REM `0.33` (SE `0.04`) L/min/% SaO2.
- **Weil et al. 1970** (`weil-1970-hypoxic-drive`, full text, Tables I and II pp. 1065 to 1066 images checked; normal men at 1600 m, Denver, nonlinear fit `VE = VE0 + A / (PAO2 - 32)` STPD): Table I (n = 10) `A = 180.2` (SE `14.5`) L/min*mmHg, `VE0 = 4.8` (SE `0.3` in Table I; text p. 1065 prints `0.5`) L/min at `PACO2 36.5` (SE `1.0`) mmHg. Table II (n = 6) confirms strong CO2 scaling: `A = 30.2` (SE `6.8`) at `PACO2 32.1`, `181.0` (SE `24.8`) at `37.5`, and `453.4` (SE `103.0`) at `42.3` mmHg.

### 2. Central and peripheral shares, and peripheral offset `B_p`

- **Shares (same-study derived, Dahan 1990 normoxia):** central share `10.04 / 14.40 = 0.6972`, peripheral share `4.36 / 14.40 = 0.3028` (`XC-22.shares` closes to 1 within `0.001`). Ratio `G_c / G_p = 2.303`, close to body 11's synthetic `2 : 1`. In mild hypoxia Dahan's table gives `7.11 / (9.91 + 7.11) = 0.418` (paper p. 491 states `0.42`).
- **Peripheral offset `B_p` (cross-study synthesis, not stored as one packet row):** using `NS-032`'s formula `B_p = PaCO2 - S_hyp (1 - S_a) / S_CO2,p` with Douglas 1982 awake `S_hyp = 107` L/min per unit SaO2 and Dahan 1990 normoxic `S_CO2,p = 0.5813` L/min/mmHg:
  - At `PaCO2 = 40.0 mmHg`: `B_p = 34.48 mmHg` (`S_a = 0.97`) or `36.32 mmHg` (`S_a = 0.98`).
  - At the packet anchor `rs.paco2.arterial.supine_rest = 41.5 mmHg`: `B_p = 35.98 mmHg` (`S_a = 0.97`), `36.90 mmHg` (`S_a = 0.975`), or `37.82 mmHg` (`S_a = 0.98`).
  - Body 11's synthetic `B_p = 20 mmHg` sits far below this range and makes the hypoxic slope over 3 times too large for a given peripheral CO2 gain.

### 3. Wake drive `W` and sleep factors `g_c`, `g_p`

- **Sleep gain factors (same-study derived):**
  - `g_c` from Douglas 1982 HCVR (rebreathing): `0.75 / 1.60 = 0.4688` (fall `L_c = 0.5312`).
  - `g_p` from Douglas 1982 HVR (isocapnic hypoxia): `0.63 / 1.07 = 0.5888` (fall `L_p = 0.4112`).
  - Gothe 1981 stage II quiet sleep (supine canopy CO2, abstract `PMID 6790487`, `doi:10.1152/jappl.1981.50.4.724`): `0.79` (fall `L = 0.21`), with room-air `PETCO2` rising `39.1 -> 42.5` Torr (`+3.4 mmHg`) and `VE` falling `6.5 -> 5.8 L/min` (`-10.8%`). Kept in prose only (not entered in `data/`) because the abstract omits `n` and spread (`data.population` rule 11).
  - Note that body 11's single shared sleep fall `L = 0.4` sits between Douglas's HVR fall (`0.411`) and HCVR fall (`0.531`), and above Gothe's (`0.21`).
- **Wake drive `W` and apnoeic shift (abstract caveat):** Skatrud and Dempsey 1983 (2 normal adults and 1 chronic tracheostomy patient, `FIO2 0.50` hyperoxia) report resting `PETCO2` rising `40.4 (SD 0.7) -> 43.2 (SD 1.4)` Torr (`+2.8 mmHg`) from awake to NREM sleep, and NREM apnoea at `3 to 6` Torr below NREM eupnea (`1 to 2` Torr below waking eupnea). Awake, 27 of 28 trials produced no apnoea even at `29 (SD 2)` Torr, so the study does not measure a paired awake apnoeic threshold in the same subjects. Comparing Skatrud and Dempsey's NREM threshold (`37.2 to 40.2` Torr) against Dahan's extrapolated hyperoxic threshold (`27.83` mmHg) mixes populations and methods.

### 4. Loop gain and periodic breathing at rest

- **Dynamic NREM loop gain:** Gederi et al. 2014 (`gederi-2014-loop-gain-spontaneous`, full text, `PMC4324174`; 8 healthy non-OSA controls, age `35 +/- 10 y`, supine NREM sleep on baseline CPAP, adaptive multivariate AR model) measure dynamic loop gain **`0.07` (SD `0.04`)**, well below the instability threshold of 1.0 (OSA n = 13: `0.14 +/- 0.10`).
- **Static (DC) loop gain and oscillation boundary:** Miyamoto et al. 2015 (`miyamoto-2015-respiratory-loop-gain`, full text, `PMC4629632`; 9 healthy men, age `20.4 +/- 1.7 y`, seated, 40% O2 hyperoxic background) measure static controller gain `2.0` (SD `1.3`) L/min/mmHg, plant gain magnitude `2.6` (SD `1.2`) mmHg*min/L, and static (DC) total loop gain `TG = 5.6` (SD `3.6`) (`XC-22.miyamoto_tg` closes `2.0 * 2.6 = 5.2` vs `5.6` within `10%`). A DC loop gain near 5.6 is stable and compresses steady disturbances to `1 / (1 + TG) = 0.15`; Miyamoto's closed-loop simulation triggers periodic breathing only when gain increases up to 3-fold and circulatory lag time lengthens up to 20 s.
- **Implication for tuning:** meeting Dahan's and Douglas's slopes with healthy lung-to-chemoreceptor lag keeps the resting loop damped. Any periodic breathing seen in the engine at normal gains would point to excessive delay or excessive gain relative to these bounds, not to the cited slopes themselves.

### 5. Mapping to research 16 rows

Research 16 already carries `NS-028` to `NS-036` with "no key yet". Here is how each maps to the keys on main (`crates/ng-nervous/src/chemoreflex.rs` and `crates/ng-nervous/src/breath.rs`):

| Research 16 | Symbol | Key on main | Binding quantity and route |
|---|---|---|---|
| `NS-028` | `G_c` | `ns.central-gain` | Dahan 1990 normoxic `G_c` calibrated on the closed loop (`primary_fitted`) |
| `NS-029` | `H_c0` | slow memory `central set point` | Dahan 1990 `B` / admission-solved resting brain acidity (set point follows slowly at `ns.chemo-set-point-speed`) |
| `NS-030` | `w` (central) | `ns.central-width` | Normalization width / smoothing scale (model default) |
| `NS-031` | `G_p` | `ns.peripheral-gain` | Dahan 1990 normoxic `G_p` calibrated on the closed loop (`primary_fitted`) |
| `NS-032` | `B_p` | `ns.peripheral-offset` | Ratio from `S_hyp (1 - S_a) / S_CO2,p` (`34.5 to 37.8 mmHg`, cross-study synthesis) |
| `NS-033` | `w` (peripheral) | `ns.peripheral-smoothing` | Smoothing width of `smooth_max` (model default); `ns.peripheral-width` scales the deviation |
| `NS-034` | `W` | `ns.wake-drive` | Awake-to-NREM resting `PETCO2` and apnoeic shift (Skatrud and Dempsey 1983, Gothe 1981) |
| `NS-035` | `g_c` | `ns.sleep-gain-fall` (`1 - L`) | Douglas 1982 HCVR NREM/awake ratio `0.469` (rebreathing) vs Gothe 1981 `0.79` (canopy) |
| `NS-036` | `g_p` | `ns.sleep-gain-fall` (`1 - L`) | Douglas 1982 HVR NREM/awake ratio `0.589` (isocapnic hypoxia); body 11 currently shares one `L` |

### 6. Steady change in arterial CO2 for a stated `delta FICO2`

- **Miyamoto et al. 2015** (`PMC4629632`, Table 1 p. 136, 9 healthy men 20.4 y, seated, brachial arterial catheter, 40% O2 hyperoxia, 12-min steady-state step `0% -> 5% FICO2`): `PaCO2` rises `44.5 (SD 3.9) -> 51.2 (SD 3.1)` mmHg (`delta PaCO2 = +6.7` mmHg, `XC-22.miyamoto_delta_paco2`), `VE` rises `10.9 (SD 2.1) -> 25.2 (SD 6.9)` L/min (`+14.3` L/min), and `pH` falls `7.39 -> 7.35`. Caveats: hyperoxic background blunts the peripheral arm, and seated baseline `VE` is elevated (`10.9` L/min) relative to supine rest (`6 to 7.7` L/min).
- **Hashem et al. 2025** (`hashem-2025-co2-inhalation-exercise`, `PMC12061692`, Table 1, 6 healthy young men 21.8 y, seated on cycle ergometer, normoxia, 6-min session 1 rest `0% -> 3% FICO2`): `PETCO2` rises `36.35 (SE 1.23) -> 42.45 (SE 1.72)` mmHg (`delta PETCO2 = +6.10` mmHg) and `VE` rises `12.15 (SE 0.83) -> 14.96 (SE 1.29)` L/min (`+2.81` L/min). Caveats: `PETCO2` rather than arterial `PaCO2`, 6-min stage may slightly precede full central steady state, and resting `VE` (`12.15` L/min) is elevated.
- **Open gap:** no open-access primary study in our search gave a quiet supine normoxic arterial `delta PaCO2` for a pure resting `delta VCO2` step without exercise feedforward (`PMC13532942` in the evidence store measures `delta PaCO2 / delta VCO2` across cycling steps MOD1 to HVY2, where exercise feedforward dominates and holds `PaCO2` flat).

### 7. Wake drive vs drive scale rest (`R = 1.0`)

In body 11's dimensionless scale `C = R - W s + (1 - L s) (arms)` with `R = 1.0`, the sleeping baseline `1 - W` stays strictly above zero across every cited estimate:

- Threshold shift `delta B = 1 to 2 mmHg` divided by `VE_rest = 7.0 L/min`: `W = G * delta B / VE_rest` gives `0.274 to 0.549` (Dahan `G = 1.920`) or `0.229 to 0.457` (Douglas `G = 1.60`).
- Closed-loop NREM steady state `C_sleep = 1 - W + (1 - L) (G / VE_awake) delta P`:
  - Skatrud and Dempsey 1983 hyperoxia (`40.4 -> 43.2 mmHg`, `C_sleep ~ 40.4 / 43.2 = 0.935`) with Douglas `G = 1.60`, `VE_awake = 7.0`, `1 - L = 0.469`: `W = 0.365` (`1 - W = 0.635 > 0`).
  - Gothe 1981 room air (`39.1 -> 42.5 mmHg`, `VE 6.5 -> 5.8 L/min`, `C_sleep = 0.892`, `1 - L = 0.79`) with `G = 1.60`: `W = 0.769` (`1 - W = 0.231 > 0`).
- Body 11's synthetic `W = 0.15` sits strictly below `1.0` (`1 - W = 0.85`), below the threshold-shift range above, and slightly above the unbuffered room-air ventilation drop seen in Gothe 1981 (`0.108`) and Douglas 1982 Thorax (`0.063`).

### Open items

- Obtain full texts of the four abstract-only papers (Douglas 1982 ARRD 125 and 126, Skatrud and Dempsey 1983, Gothe 1981) to upgrade certainty from `low` and verify exact `n`, individual values, and hyperoxic/normoxic rebreathing details.
- Find a quiet supine normoxic arterial `delta PaCO2` for a resting `delta FICO2` (2% to 4% CO2, >= 12 min) or non-exercise `delta VCO2` perturbation, to size body 38's closed loop without the hyperoxia or elevated-baseline caveats of Miyamoto 2015 and Hashem 2025.
- Decide whether the nervous card splits `ns.sleep-gain-fall` into separate central (`0.531`) and peripheral (`0.411`) sleep falls or keeps one shared `L`, when binding the gains into the body packet.
