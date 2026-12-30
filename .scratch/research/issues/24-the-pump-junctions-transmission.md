# 24: Transmission at the respiratory pump's junction

Type: research
Status: open
Blocked by: 11
Data: ms.pimax.rv.*

**Question:** Which cited values set acetylcholine's release, reuptake, binding and efficacy at the respiratory muscles' neuromuscular junctions in [research 02](02-law-forms.md)'s receptor form, and the maximal pressure the pump makes at full effect? [Body ticket 11](../../body/issues/11-breathing-is-controlled.md) sends the pump drive to the pump as release at its junction, and [research 11](11-law-forms-gas-loop.md)'s pump row gives `P_mus = PImax E_nic` with no sourced form for force against drive.

Today's values, from body 11's plan, each synthetic: release 0.05, reuptake 50, binding on 10 and off 50 a second, efficacy 1, so the effect follows the drive within about 40 ms. `PImax` is fitted in the packet so the breath gives the ventilation the body admitted with.

- [x] How fast the pump's force follows its motor drive, and whether a junction's lag is the right place for it
- [x] Release, reuptake, binding and efficacy at that junction, or the measurement that bounds each
- [ ] The pressure the inspiratory muscles make against drive at quiet breathing's volumes, and `PImax` with the method
- [x] Each constant's row for [research 16](16-constants-and-what-binds-them.md)'s list: what measurable quantity binds it

**Non-goals:** fatigue, which stays held, and the muscles' force against length beyond quiet breathing.

## Partial findings

### 1. Speed of force following drive, and where the lag belongs

At the skeletal neuromuscular junction (NMJ), synaptic transmission completes within a few milliseconds:

- **End-plate current and ACh clearance:** Boron and Boulpaep 2e (PDF p. 233, book p. 219) reports that the end-plate current rises to a peak within 2 ms after motor-nerve stimulation and falls exponentially as acetylcholine is hydrolyzed by acetylcholinesterase (AChE). Guyton and Hall 12e (PDF p. 106, book p. 85) states that acetylcholine remains in the synaptic space for a few milliseconds at most.
- **Muscle contraction lag:** Mechanical force develops much more slowly than synaptic transmission. Plonsey and Barr 3e (PDF pp. 347 to 348) gives roughly 200 ms to peak for a typical mammalian twitch fiber contraction, and OpenStax Anatomy and Physiology 2e (p. 403) gives a twitch duration ranging from a few milliseconds to 100 ms depending on fiber type. Primary human diaphragm phrenic-nerve twitch papers (conduction latency, electromechanical delay, time to peak pressure, half-relaxation time) are not present in the local evidence store and were not verified from original pages or tables here, so no diaphragm twitch number enters `data/`.

**Where the lag belongs:** A junction lag is **not** the right physiological place for a ~40 ms lag between motor drive and pump pressure. Today's synthetic junction (`ns.reuptake-ach = 50 /s`, `rc.ach-on = 10`, `rc.ach-off = 50 /s`) is roughly an order of magnitude slower than skeletal NMJ clearance and gating (a few ms), yet faster than a typical mammalian muscle twitch. More fundamentally, [research 02](02-law-forms.md)'s receptor form (`dB/dt = k_on F (R - B) - k_off B`, `E = eps theta / (1 + (eps - 1) theta)`) describes graded metabotropic occupancy, whereas skeletal muscle fibers fire all-or-none action potentials above threshold and grade whole-muscle force by motor-unit recruitment and firing-rate coding. If rung 0 keeps the junction as the sole delay between `pump drive` and `P_mus`, the ~40 ms lag is an explicit lumped model default standing in for excitation-contraction coupling and active-state mechanics, which properly belong on `ms.*`.

### 2. Release, reuptake, binding and efficacy at the respiratory pump's junction

None of the five kinetic or efficacy parameters in `crates/ng-validate/src/body/packet.rs` (`PUMP`) has a verified primary, compiled, or textbook value in the local evidence store that maps directly onto the current model form, so none enters `data/`.

- **`ns.release-ach` (synthetic `0.05 /s`):** In `crates/ng-nervous/src/shared.rs`, release is `q_i a V` (fractional emptying of the vesicle pool per unit drive per second). Guyton and Hall 12e (PDF p. 104, book p. 83) notes that a single end plate holds about 300,000 vesicles and releases about 125 vesicles per impulse (~0.04% per action potential, not a continuous `1/s` rate on normalized drive). Without motor-unit firing rate and replenishment/recycling dynamics, no single sourced number binds `ns.release-ach`.
- **`ns.reuptake-ach` (synthetic `50.0 /s`):** **Mechanism mismatch.** At the skeletal NMJ, ACh is not cleared primarily by presynaptic reuptake of intact ACh. It is hydrolyzed in the synaptic cleft by AChE (producing choline, which is then reclaimed, plus acetate), with a minor fraction diffusing out (Guyton and Hall 12e PDF p. 106, book p. 85; Boron and Boulpaep 2e PDF p. 233, book p. 219; Katzung 14e PDF p. 489, book p. 475). Clearance takes a few milliseconds at most, implying a lumped first-order removal rate much faster than `50 /s`, but no verified primary human respiratory-pump rate enters `data/`.
- **`rc.ach-sites` (synthetic `1.0`) and `rc.ach-on` (synthetic `10.0`):** Because `crates/ng-receptor/src/shared.rs` (`in_cleft`) treats a junction cleft as having no volume, the contract reads ligand amount `F` rather than molar concentration, so `R` (mol) and `k_on` (`1 / (mol s)`) require cleft volume `V_cleft` and tissue mass served to map from in vitro densities and association rates ([research 16](16-constants-and-what-binds-them.md) MS-021 and MS-022). Katzung 14e (PDF p. 489, book p. 475) cites nicotinic receptor densities of about 10,000/um^2 in some species, which still requires end-plate area and fiber count.
- **`rc.ach-off` (synthetic `50.0 /s`):** Adult human muscle nicotinic receptors have stoichiometry `(alpha1)_2 beta1 delta epsilon` and require **two** ACh molecules to open (Boron and Boulpaep 2e PDF p. 236, book p. 222; Katzung 14e PDF p. 489, book p. 475; Guyton and Hall 12e PDF p. 105, book p. 84 cites the fetal `gamma` subunit). That produces cooperative activation rather than 1-site binding. No verified original-source PDF/table for adult human muscle nAChR `k_on`, `k_off`, or `K_d` is on hand in the local evidence store, so no value enters `data/`.
- **`rc.ach-efficacy` (synthetic `1.0`):** **Mechanism mismatch and non-identifiability.** The normal NMJ operates with a high safety factor, about three times the end-plate potential needed to trigger a muscle action potential (Guyton and Hall 12e PDF p. 106, book p. 85). Individual fibers therefore behave nearly all-or-none, and whole-pump force vs drive reflects recruitment and rate coding rather than `KD / EC50` at one receptor population. In `P_mus = PImax E_nic`, `rc.ach-efficacy` trades off against `PImax` and the release/reuptake ratio unless the curvature of pressure vs drive is measured.

### 3. Inspiratory pressure vs drive at quiet breathing, and `PImax` with method

**What is verified and promoted to `data/` (at RV, not FRC):**

Laveneziana et al. 2019 (ERS statement on respiratory muscle testing, *Eur Respir J* 53:1801214, DOI `10.1183/13993003.01214-2018`, PMID 30956204) compiles `PImax` reference values and testing methods (PDF text layer verified, zero table numbers missing from page text):

- **Method (p. 99, Table S8 p. 195):** Seated Mueller manoeuvre (maximal static inspiratory effort) against an occluded airway with a small leak (about 2 mm internal diameter, 20 to 30 mm long) to prevent glottic closure. Record the maximum value of three manoeuvres varying by less than 10% (peak or 1 s sustained plateau during at least 1.5 s effort); flanged mouthpieces are recommended for clinical use even though they give somewhat lower pressures than tube mouthpieces. Reliability improves with at least 5 attempts (peak typically reached after 9 efforts for `PImax`).
- **Standardized lung volume:** `PImax` varies with lung volume because of the muscles' force-length relation and passive elastic recoil of the respiratory system. ATS/ERS 2002 / ERS 2019 standardizes `PImax` at or close to **residual volume (RV)**, while noting that **functional residual capacity (FRC)** is an option closer to operational lung volume (p. 99).
- **Curated `data/` rows (`kind: "input"`, positive inspiratory magnitude, Table S3 p. 190 compiling Sclauser Pessoa et al. 2014 meta-analysis of 22 studies, n = 840, at RV):**
  - `ms.pimax.rv.men_18_29`: mean `128.0 cmH2O` (95% CI `116.3` to `139.5`, 6 studies, n = 96)
  - `ms.pimax.rv.men_30_39`: mean `128.5 cmH2O` (95% CI `118.3` to `138.7`, 6 studies, n = 69)
  - `ms.pimax.rv.women_18_29`: mean `97.0 cmH2O` (95% CI `88.6` to `105.4`, 6 studies, n = 92)
  - `ms.pimax.rv.women_30_39`: mean `89.0 cmH2O` (95% CI `84.5` to `93.5`, 6 studies, n = 66)
- **Additional compiled equations in Table S2 (p. 189, at RV, not added to `data/` because no per-age sample `n` is printed in Table S2):**
  - Evans and Whitelaw 2009 (5 studies, flanged mouthpiece): Male `120 - 0.41 * age`, Female `108 - 0.61 * age` cmH2O.
  - Black and Hyatt 1969 (n = 120, tube mouthpiece): Male `143 - 0.55 * age`, Female `104 - 0.51 * age` cmH2O.
  - Neder et al. 1999 (n = 100): Male `155 - 0.8 * age`, Female `110 - 0.49 * age` cmH2O.
- **Resting drive and quiet-breathing pressure context (not added to `data/` because no exact coverage/SD is stated):**
  - Airway occlusion pressure `P0.1` in healthy resting subjects usually ranges between `0.5` and `1.5 cmH2O` (Laveneziana et al. 2019, p. 97, citing Tobin and Gardner 1998).
  - Textbook quiet-breathing pleural pressure moves from about `-5` to `-7.5 cmH2O` during a `0.5 L` inspiration, a swing of about `2.5 cmH2O` (Guyton and Hall 12e PDF p. 487, book p. 466 to 467).

**Why Box 3 remains open:**

1. `ms.pump-pressure` ([research 16](16-constants-and-what-binds-them.md) MS-002) requires `PImax` at **FRC**, where passive respiratory-system recoil is zero. All pooled reference rows in Laveneziana Table S2 and Table S3 were measured at **RV**, where outward elastic recoil assists inspiration. No verified primary source on hand measures `PImax` directly at FRC in healthy young adults, and no verified nonlinear recoil curve at RV is on hand to convert RV values cleanly.
2. No sourced quantitative curve links inspiratory muscle pressure (`P_mus`) to neural motor drive at quiet-breathing volumes (same gap noted in [research 11](11-law-forms-gas-loop.md)).

### 4. Binding rows for research 16

| Parameter key | Research 16 ID | Current status / route | What measurable quantity binds it | On hand / gap |
|---|---|---|---|---|
| `ms.pump-pressure` | MS-002 | `sourced` (open at FRC) | Maximal static inspiratory mouth pressure at FRC (zero passive recoil) in healthy adults by ERS technique, converted from cmH2O to Pa (`98.0665 Pa/cmH2O`) | Laveneziana 2019 Table S3 (p. 190) gives RV values (`ms.pimax.rv.*`); FRC primary source still needed |
| `rc.ach-sites` | MS-021 | `sourced` (needs cleft mass/area) | Adult human skeletal muscle nAChR density (`B_max`) multiplied by end-plate area / tissue mass served | No human respiratory-muscle value on hand; Katzung 14e p. 475 notes `~10,000/um^2` in some species |
| `rc.ach-on` | MS-022 | `sourced` (needs `V_cleft`) | Association rate constant `k_on` of ACh at human adult muscle nAChR (`(alpha1)_2 beta1 delta epsilon`), divided by `V_cleft` to convert from `1/(M s)` to `1/(mol s)` | No verified primary PDF/table on hand; current 1-site form omits 2-site cooperative gating |
| `rc.ach-off` | MS-023 | `sourced` | Dissociation rate constant `k_off` of ACh from human adult muscle nAChR (or `K_d k_on`) | No verified primary PDF/table on hand |
| `rc.ach-efficacy` | MS-003 | `unknown` (candidate `model default` or lumped fit) | Effective curve of `P_mus / PImax` against motor drive at quiet breathing (recruitment and rate coding), not in vitro receptor `K_d / EC_50` | No sourced force-vs-drive curve on hand; confounded with `PImax` and release/reuptake |
| `ns.release-ach` (pump junction) | no row yet | `inference` or `model default` | Fractional vesicle-pool emptying per unit drive per second, bounded by quantal release per impulse times firing rate divided by total releasable pool | Guyton 12e p. 83 gives `~125` of `~300,000` vesicles per impulse only; no firing-rate-linked respiratory-pump value on hand |
| `ns.reuptake-ach` (pump junction) | no row yet | `sourced` (restate as AChE hydrolysis clearance) | Effective first-order ACh clearance rate in the synaptic cleft (AChE hydrolysis plus diffusion), bounded by inverse decay time constant of end-plate current/clearance | Guyton 12e p. 85 ("a few ms at most") and Boron 2e p. 219 (EPC peak `<2 ms`, decays via AChE); no exact human respiratory-pump rate constant in `data/` |
| `ns.motor-share` (pump junction) | no row yet | `model default` | Structural routing weight (`1.0` at pump junction, `0.0` elsewhere) | Exact structural choice in `crates/ng-nervous/src/shared.rs` |
