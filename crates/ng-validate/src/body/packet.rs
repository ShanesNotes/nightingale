use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

use super::anatomy::at;
use super::schema::{BEDS, FAT_ENERGY, GLUCOSE_ENERGY, WATER_PER_VOLUME};
use crate::{CertificatePolicy, DriftTable, EdgeWindows, SlidingWindows};

const SECOND: u64 = 1_000_000_000;
const POINTS: u32 = 100;
const FLOW_SIZE: f64 = 20.0 * WATER_PER_VOLUME;
const POWER_SIZE: f64 = 1e6;
const NOTE: &str = "body fixture: synthetic";
const METHOD: &str = "a synthetic monitor";
const NEW_BED: f64 = 0.1;
const HEMOGLOBIN: f64 = 2.0;
/// The shunt's resistance, `R_s = R_c (1 - f) / f` for a fixed shunt fraction `f` of 0.02 beside the bed's 0.09
/// (research 11, Nunn pp. 244 to 245).
const SHUNT: f64 = 0.09 * 0.98 / 0.02;

/// The thermal zero is 0 degrees Celsius on the room's absolute scale (ticket 12's second ruling). The conducting
/// airway's store has its own capacity, a labelled synthetic model default with no research 16 row until a reviewed
/// value or an admissible inference exists (record 0011, consequence 42), unequal to the skin's so that a temperature
/// published on the other store's capacity shows.
const THERMAL_ZERO: f64 = 273.15;
const CORE_CAPACITY: f64 = 4e9;
const SKIN_CAPACITY: f64 = 1.7e8;
const AIRWAY_CAPACITY: f64 = 2e7;
const CORE_REFERENCE: f64 = 310.15;
const SKIN_REFERENCE: f64 = 307.15;
/// The skin's evaporative heat the start guesses, near where the body admits in its room.
const EVAPORATION_AT_REST: f64 = 2.2e5;
const SWEAT_FLOOR: f64 = 10.0;
const SWEAT_SLOPE: f64 = 40.0;
const EVAPORATION_AMPLITUDE: f64 = 0.5;

/// The viscosity the packet's edge resistances are stated at. It was read once, at 08a's admitted start from an
/// admission whose vessels did not read it, so 08a moved no pressure at rest. It is not read again when the admitted
/// hematocrit moves: the resistances then move with viscosity, as a later ticket's change asks.
const START_VISCOSITY: f64 = 7.115_102_244_801_436;

/// Each bed's oxygen demand in its cells, in `BEDS`' order, and the head of partial pressure that every wall, cell
/// membrane and the alveolar membrane take at that demand.
const USES: [f64; 11] = [1.0, 20.0, 25.0, 3.0, 10.0, 8.0, 8.0, 15.0, 2.0, 2.0, 2.0];
const HEAD: f64 = 5.0;
const SOLUBILITY: f64 = 0.001;
const HEME: f64 = 4.0;
const P50: f64 = 25.0;
const HILL: (f64, f64, f64) = (2.5, 1.0, 10.0);
/// The start's arterial and venous oxygen partial pressures as `P50 e^t`, because the host's logarithm is banned.
const REACH: (f64, f64) = (1.3, 0.5);
struct ByAcidity {
    standard: f64,
    cubic: [f64; 3],
}
const BY_ACIDITY: ByAcidity = ByAcidity {
    standard: 7.5,
    cubic: [-1.0, 0.5, -0.25],
};
struct ByCarbonDioxide {
    standard: f64,
    scale: f64,
    quadratic: [f64; 2],
}
const BY_CARBON_DIOXIDE: ByCarbonDioxide = ByCarbonDioxide {
    standard: 30.0,
    scale: 10.0,
    quadratic: [0.1, 0.01],
};
const CARBON_DIOXIDE_SOLUBILITY: f64 = 0.02;
const PK: f64 = 6.0;
const STRONG_ION_OFFSET: f64 = 50.0;
struct WeakAcid {
    concentration: f64,
    slope: f64,
    offset: f64,
}
const ALBUMIN: WeakAcid = WeakAcid {
    concentration: 1.0,
    slope: 10.0,
    offset: 60.0,
};
const PHOSPHATE: WeakAcid = WeakAcid {
    concentration: 1.0,
    slope: 1.0,
    offset: 6.0,
};
const HEMOGLOBIN_CHARGE: (f64, f64) = (5.0, 30.0);
struct Carbamino {
    sites: f64,
    half: f64,
    half_rise: f64,
}
const CARBAMINO: Carbamino = Carbamino {
    sites: 4.0,
    half: 10.0,
    half_rise: 10.0,
};
const INTERSTITIAL_BUFFER_RATIO: f64 = 15.0;
const CELL_BUFFER_RATIO: f64 = 10.0;
const GLUCOSE_SHARE: f64 = 5.0 / 28.0;
const PER_OXYGEN: f64 = GLUCOSE_SHARE + 16.0 * (1.0 - GLUCOSE_SHARE) / 23.0;
const ENERGY_PER_OXYGEN: f64 =
    GLUCOSE_SHARE * GLUCOSE_ENERGY / 6.0 + (1.0 - GLUCOSE_SHARE) * FAT_ENERGY / 23.0;
/// The coronary bed pays the heart's stroke work, so its stated demand is a basal value plus that work's oxygen. The
/// basal is its stated 8 less the oxygen of the resting work measured on this body, 18,072 a second, so its whole-beat
/// burn stays at 8. The muscle bed pays the walls' work, 2.2e-5 of oxygen a second, with no such correction.
const STROKE_PAYER: &str = "coronary bed";
const STROKE_WORK_OXYGEN: f64 = 1.32;
/// How fast line 78's work follows the stroke work: a model default with no source (research 18).
const WORK_SPEED: f64 = 0.25;
/// The muscle bed pays the work of breathing (line 84), so its stated demand gives up the oxygen of the breath's mean
/// work and its burn at rest stays where it was. The work's heat stays in the bed, so its heat at rest does not move.
const BREATH_PAYER: &str = "muscle bed";
/// `mt.shiver-demand` at the muscle bed, MT-034's `D_shiv`, a model default: a drive of one adds to the muscle bed's
/// demand half the beds' summed design demand (`USES`), never an admitted value (SRS invariant I14).
const SHIVER_SHARE_OF_DESIGN: f64 = 0.5;
/// How fast line 84's work follows the pump's: over about four breaths, as line 78's follows four beats. A model
/// default with no source.
const BREATH_WORK_SPEED: f64 = 0.05;
const CONTRACTILE_SIZE: f64 = 1e6;
/// The oxygen reach meets the demand at this cell pressure, and the oxygen rate falls short of the demand only below
/// twice it, 34 mmHg. Every bed's cells sit at 38 mmHg or more at rest, so none splits glucose there or admits lactate,
/// and halving the one-bed fixture's flow takes its cells under it.
const BODY_CELL_PRESSURE_AT_DEMAND: f64 = 17.0;
const DEBT_SHARE: f64 = 0.5;
const DEBT_HALF_TIME: f64 = 1e-3;
const WIDTH_SHARE_OF_DEMAND: f64 = 0.02;
const BED_HEAT_SPEED: f64 = 0.05;
const FEED_SPEED: f64 = 0.1;
const GLUCOSE_SET: f64 = 3_000.0;
const FAT_SET: f64 = 600.0;
const CELL_SODIUM: f64 = 24.0;
const CELL_POTASSIUM: f64 = 81.0;
const CELL_ANION: f64 = 105.0;
const CELL_WATER_CONDUCTANCE: f64 = 1.0 * WATER_PER_VOLUME;
const PUMP_VMAX: f64 = 1.0;
const PUMP_KM_K: f64 = 2.0;
const PUMP_KM_NA: f64 = 10.0;
const PUMP_NA_PER_K: f64 = 1.5;
const PUMP_ENERGY_PER_K: f64 = 100.0;
const PUMP_LEAK_K: f64 = 0.011;
const PUMP_LEAK_NA_PER_K: f64 = 0.1;
const PUMP_SODIUM_PER_POTASSIUM: f64 = 1.0;
const PUMP_CHARGE_RESTORE: f64 = 10.0;
const GLUCOSE_PER_OXYGEN_SHORT: f64 = 1.0 / 6.0;
const LACTATE_BURN_SPEED: f64 = 0.02;
const LACTATE_HALF_PRESSURE: f64 = 2.0;
const CELL_LACTATE_AT_REST: f64 = 0.0;
const ALVEOLAR_CARBON_DIOXIDE: f64 = 30.0;
const CARBON_DIOXIDE_HEAD: f64 = 1.0;
const VENOUS_CARBON_DIOXIDE_GUESS: f64 = 35.0;
/// `hp.oxygen-half`, about a four-hundredth of the liver cells' oxygen over their water at rest.
const LIVER_OXYGEN_HALF: f64 = 1e-4;
/// Near where the liver's glycogen admits, where its breakdown meets its making. The standing intake carries no
/// lactate, glycerol or amino acids, so the blood admits with none of them and none of the urea they make.
const LIVER_GLYCOGEN_GUESS: f64 = 130.0;

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, at(0.0)?).id())
}

fn set<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    key: &'static str,
    binding: Binding,
    value: f64,
) -> Result<(), AdmissionError> {
    packet.synthetic(ParameterKey::new(key), binding, Measure::<U>::new(value)?, NOTE)
}

fn edge(from: SiteId, to: SiteId) -> Binding {
    Binding::Edge { from, to }
}

fn heart_rate() -> RowKind {
    let law = LawName {
        owner: Cardiovascular::CARD,
        local: "rate",
    };
    RowKind::Algebraic(law.into())
}

fn arterial_pressure() -> Result<RowKind, AdmissionError> {
    Ok(RowKind::Algebraic(Slot {
        law: LawName {
            owner: Cardiovascular::CARD,
            local: "blood pressure",
        },
        at: Context::Site(site::<VesselSegment>("systemic arteries")?),
    }))
}

fn filtration_flow() -> Result<RowKind, AdmissionError> {
    Ok(RowKind::Algebraic(Slot {
        law: LawName {
            owner: Renal::CARD,
            local: "filtration",
        },
        at: Context::Edge {
            from: site::<CapillaryBed>("glomerular bed")?,
            to: site::<VesselSegment>("renal tubule")?,
        },
    }))
}

fn mean_anchor<U: Dimension>(id: AnchorId, row: RowKind, value: Measure<U>) -> Anchor<SyntheticFixture, U> {
    let read = Snapshot::new(row, METHOD, AnchorStatistic::CycleMean, value);
    Synthetic::new(id, read, NOTE)
}

pub fn body_lens(body: &CompiledBody) -> Result<ObservationLens, AdmissionError> {
    let window = NonZeroU64::MIN.saturating_add(u64::from(POINTS) - 1);
    let beat = NonZeroU64::MIN.saturating_add(SECOND - 1);
    let rate = ChannelSpec::new(METHOD, heart_rate()).time_averaged(beat);
    let channels =
        [arterial_pressure()?, filtration_flow()?].map(|row| ChannelSpec::new(METHOD, row).averaged(window));
    let channels = [rate].into_iter().chain(channels).collect();
    let grid = NonZeroU64::MIN.saturating_add(SECOND / u64::from(POINTS) - 1);
    body.lens(channels, grid)
}

fn water_guess(site: &str, space: Space) -> Option<f64> {
    let new_bed = ["brain bed", "coronary bed", "fat bed", "skin bed", "bone bed"];
    Some(match (site, space) {
        ("right atrium", Space::Lumen) => 54.0,
        ("right ventricle", Space::Lumen) => 100.0,
        ("pulmonary artery", Space::Lumen) => 126.0,
        ("pulmonary vein", Space::Lumen) => 300.0,
        ("left atrium", Space::Lumen) => 74.0,
        ("left ventricle", Space::Lumen) => 100.0,
        ("systemic arteries", Space::Lumen) => 800.0,
        ("portal vein", Space::Lumen) => 800.0,
        ("leg veins", Space::Lumen) => 500.0,
        ("central veins", Space::Lumen) => 370.0,
        ("pulmonary bed", Space::Plasma) => 180.0,
        ("gut bed" | "liver bed", Space::Plasma) => 108.0,
        ("muscle bed", Space::Plasma) => 110.0,
        ("glomerular bed", Space::Plasma) => 41.0,
        ("peritubular bed", Space::Plasma) => 32.0,
        ("pulmonary bed", Space::Interstitium) => 430.0,
        ("gut bed" | "liver bed", Space::Interstitium) => 2_200.0,
        ("muscle bed", Space::Interstitium) => 2_700.0,
        ("glomerular bed", Space::Interstitium) => 100.0,
        ("peritubular bed", Space::Interstitium) => 160.0,
        ("renal tubule", Space::Lumen) => 14.0,
        ("collecting duct", Space::Lumen) => 5.0,
        ("bladder", Space::Lumen) => 20.0,
        // Seed fasting gut lumens near the standing-intake equilibrium instead of the 1 L fallback.
        ("stomach", Space::Lumen) => 2.0,
        ("small intestine", Space::Lumen) => 80.0,
        (bed, Space::Plasma) if new_bed.contains(&bed) => 110.0 * NEW_BED,
        (bed, Space::Interstitium) if new_bed.contains(&bed) => 2_700.0 * NEW_BED,
        _ => return None,
    })
}

pub fn body_start_guess(row: RowKind) -> Result<Compensated, AdmissionError> {
    Ok(Compensated::of(&Measure::<Dimensionless>::new(start_guess(row))?))
}

fn start_guess(row: RowKind) -> f64 {
    match row {
        RowKind::Amount {
            site,
            species: Species::Water,
            space: Space::Gas,
        } if site.key() == "pulmonary bed" => 0.183 * WATER_PER_VOLUME,
        RowKind::Amount {
            species: Species::Water,
            space: Space::Gas,
            ..
        } => 0.006 * WATER_PER_VOLUME,
        RowKind::Amount {
            site,
            species,
            space: Space::Gas,
        } => match (site.key(), species) {
            ("pulmonary bed", Species::Oxygen) => 8_769.0,
            ("pulmonary bed", Species::CarbonDioxide) => 2_631.0,
            ("pulmonary bed", _) => 45_600.0,
            (_, Species::Oxygen) => 618.0,
            (_, Species::CarbonDioxide) => 78.5,
            _ => 2_703.5,
        },
        RowKind::Amount {
            site,
            species: Species::Acetylcholine,
            space,
        } if site.key() == PUMP_JUNCTION => {
            let [vesicle, cleft, bound] = PUMP.steady(BODY_RHYTHM.mean_drive());
            match space {
                Space::Vesicle => vesicle,
                Space::Cleft => cleft,
                _ => bound,
            }
        }
        RowKind::Amount {
            site,
            species: Species::Energy,
            space: Space::Thermal,
        } if matches!(site.key(), "body" | "skin heat site" | "conducting airway") => {
            let (capacity, reference) = match site.key() {
                "body" => (CORE_CAPACITY, CORE_REFERENCE),
                "skin heat site" => (SKIN_CAPACITY, SKIN_REFERENCE),
                _ => (AIRWAY_CAPACITY, CORE_REFERENCE),
            };
            capacity * (reference - THERMAL_ZERO)
        }
        RowKind::Amount { site, species, space } => {
            if let Some(rest) = burn_rest(site.key(), species, space) {
                return rest;
            }
            let guess = water_guess(site.key(), space);
            let water = guess.unwrap_or(1_000.0);
            let holds = if guess.is_some() { water } else { 1.0 };
            match (species, space) {
                (Species::Water, _) => water * WATER_PER_VOLUME,
                (Species::Sodium, Space::Cells) => CELL_SODIUM * water,
                (Species::Potassium, Space::Cells) => CELL_POTASSIUM * water,
                (Species::CellAnion, Space::Cells) => CELL_ANION * water,
                (Species::Sodium, _) => 100.0 * holds,
                (Species::Potassium, _) => 5.0 * holds,
                (Species::Chloride, _) => 105.0 * holds,
                (Species::Albumin, Space::Interstitium) => 0.1 * holds,
                (Species::Albumin, _) => holds,
                (Species::Hemoglobin, _) => HEMOGLOBIN * holds,
                (Species::Oxygen, Space::Plasma | Space::Lumen | Space::Interstitium | Space::Cells) => {
                    oxygen_guess(site.key(), space) * water
                }
                (Species::CarbonDioxide, Space::Lumen)
                    if matches!(site.key(), "renal tubule" | "collecting duct" | "bladder") =>
                {
                    0.5
                }
                (
                    Species::CarbonDioxide,
                    Space::Plasma | Space::Lumen | Space::Interstitium | Space::Cells,
                ) => carbon_dioxide_guess(site.key(), space) * water,
                (Species::Vasopressin, Space::Bound) => 0.8,
                (Species::Vasopressin, _) => 0.4 * holds,
                (
                    Species::AngiotensinII | Species::Aldosterone | Species::NatriureticPeptide,
                    Space::Bound,
                ) => 0.5,
                (
                    Species::Renin
                    | Species::AngiotensinII
                    | Species::Aldosterone
                    | Species::NatriureticPeptide,
                    _,
                ) => 0.5 * holds,
                (Species::Energy, Space::Thermal) => 2e7,
                (Species::Energy, _) => 16_000.0,
                (_, Space::Vesicle) => 100.0,
                (Species::Triglyceride, Space::Interstitium) => 0.0,
                (
                    Species::Glucose
                    | Species::Triglyceride
                    | Species::AminoAcids
                    | Species::DietBase
                    | Species::Calcium
                    | Species::Phosphate
                    | Species::Magnesium
                    | Species::Iron,
                    Space::Lumen,
                ) if matches!(site.key(), "stomach" | "small intestine") => 0.0,
                (Species::Glycogen, Space::Cells) if site.key() == "liver bed" => LIVER_GLYCOGEN_GUESS,
                (
                    Species::Lactate | Species::Glycerol | Species::Urea | Species::AminoAcids,
                    Space::Plasma | Space::Lumen | Space::Interstitium,
                ) => 0.0,
                (Species::Glycerol | Species::Urea | Species::AminoAcids, Space::Cells)
                    if site.key() == "liver bed" =>
                {
                    0.0
                }
                _ => 0.5,
            }
        }
        RowKind::Memory(slot) if slot.law.local == "afferent filter" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "baroreflex set point" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "central set point" => blood("brain bed").acidity,
        RowKind::Memory(slot) if slot.law.local == "peripheral set point" => peripheral_guess(),
        RowKind::Memory(slot) if slot.law.local == "mixing share" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "latched drive scale" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "ventilation scale" => 1.0,
        RowKind::Memory(slot) if slot.law.local == "latched drive peak" => BODY_RHYTHM.peak,
        RowKind::Memory(slot) if slot.law.local == "pump drive" => BODY_RHYTHM.mean_drive(),
        RowKind::Memory(slot) if slot.law.local == "breath work memory" => BODY_RHYTHM.work(),
        RowKind::Memory(slot) if slot.law.local == "thermostat set point" => CORE_REFERENCE,
        RowKind::Memory(slot) if slot.law.local == "atrial wall stress memory" => 4.0,
        RowKind::Memory(slot) if slot.law.local == "peritubular pressure memory" => 6.6,
        RowKind::Memory(_) => 0.0,
        RowKind::Algebraic(slot) => {
            let bed = match slot.at {
                Context::Site(site) => site.key(),
                _ => "pulmonary bed",
            };
            let blood = blood(bed);
            match slot.law.local {
                "oxygen partial pressure" => blood.oxygen_pressure,
                "oxygen saturation" => blood.saturation,
                "bicarbonate" => blood.bicarbonate,
                "acidity" => blood.acidity,
                "oxygen_debt_per_bed" => 0.0,
                "chest wall rest volume" => BODY_RHYTHM.wall_rest(),
                "pump_force" => BODY_RHYTHM.rest_force(),
                "work_of_breathing" => BODY_RHYTHM.work(),
                "evaporation" => EVAPORATION_AT_REST,
                "paid pump work" => 50.0,
                "core_temperature" => CORE_REFERENCE,
                "tissue_temperature" if bed == "skin heat site" => SKIN_REFERENCE,
                "tissue_temperature" => CORE_REFERENCE,
                "sudomotor command"
                | "constrictor command"
                | "shiver command"
                | "shiver_drive"
                | "sweat rate" => 0.0,
                "skin arteriole exponent" => 0.0,
                "circulation" | "sinusoids" | "starling" | "lymph" | "filtration" | "tubular flow"
                | "urine" => WATER_PER_VOLUME,
                _ => 1.0,
            }
        }
    }
}

/// A bed's rest at its demand: its cells' glucose, fatty acids and water, and its heat, each where its held feed or
/// drain or its way to the core store meets what the burn makes or uses.
fn burn_rest(site: &str, species: Species, space: Space) -> Option<f64> {
    let used = USES[BEDS.iter().position(|bed| *bed == site)?];
    let (glucose, fat) = (GLUCOSE_SHARE * used / 6.0, (1.0 - GLUCOSE_SHARE) * used / 23.0);
    Some(match (species, space) {
        (Species::Glucose, Space::Cells) => GLUCOSE_SET - glucose / FEED_SPEED,
        (Species::FattyAcids, Space::Cells) => FAT_SET - fat / FEED_SPEED,
        (Species::Energy, Space::Thermal) => basal(site, used) * ENERGY_PER_OXYGEN / BED_HEAT_SPEED,
        (Species::Lactate, Space::Cells) => CELL_LACTATE_AT_REST,
        _ => return None,
    })
}

/// The burn adds the work's oxygen back to the payer's demand and passes its heat to the walls.
fn basal(bed: &str, used: f64) -> f64 {
    if bed == STROKE_PAYER {
        used - STROKE_WORK_OXYGEN
    } else {
        used
    }
}

fn ten_to(power: f64) -> f64 {
    exp(power * core::f64::consts::LN_10)
}

fn weak(acidity: f64) -> f64 {
    let acids: f64 = ([ALBUMIN, PHOSPHATE].iter())
        .map(|acid| acid.concentration * (acid.slope * acidity - acid.offset))
        .sum();
    acids + HEMOGLOBIN * (HEMOGLOBIN_CHARGE.0 * acidity - HEMOGLOBIN_CHARGE.1)
}

/// The acidity whose charge balance's bicarbonate is `10^(pH - pK)` times the dissolved carbon dioxide at `pressure`,
/// by bisection, with the strong ions' own charge at zero as the packet's guesses give it.
fn acidity_at(pressure: f64) -> f64 {
    let (mut low, mut high) = (5.0, 9.0);
    for _ in 0..200 {
        let middle = 0.5 * (low + high);
        let bicarbonate = STRONG_ION_OFFSET - weak(middle);
        if bicarbonate > CARBON_DIOXIDE_SOLUBILITY * pressure * ten_to(middle - PK) {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

struct Blood {
    oxygen_pressure: f64,
    saturation: f64,
    oxygen_content: f64,
    acidity: f64,
    bicarbonate: f64,
    carbon_dioxide_pressure: f64,
    carbon_dioxide_total: f64,
}

fn speciated(t: f64, pressure: f64) -> Blood {
    let acidity = acidity_at(pressure);
    let bicarbonate = STRONG_ION_OFFSET - weak(acidity);
    let d = acidity - BY_ACIDITY.standard;
    let [c1, c2, c3] = BY_ACIDITY.cubic;
    let u = (pressure - BY_CARBON_DIOXIDE.standard) / BY_CARBON_DIOXIDE.scale;
    let [q1, q2] = BY_CARBON_DIOXIDE.quadratic;
    let half = P50 * (1.0 + c1 * d + c2 * d * d + c3 * d * d * d) * (1.0 + q1 * u + q2 * u * u);
    let oxygen = half * exp(t);
    let exponent = HILL.0 - HILL.1 * exp(-oxygen / HILL.2);
    let saturation = 1.0 / (1.0 + exp(-exponent * t));
    let content = SOLUBILITY * oxygen + HEME * HEMOGLOBIN * saturation;
    let dissolved = CARBON_DIOXIDE_SOLUBILITY * pressure;
    let reach = CARBAMINO.half + CARBAMINO.half_rise * saturation;
    let carbamino = CARBAMINO.sites * HEMOGLOBIN * dissolved / (dissolved + reach);
    Blood {
        oxygen_pressure: oxygen,
        saturation,
        oxygen_content: content,
        acidity,
        bicarbonate,
        carbon_dioxide_pressure: pressure,
        carbon_dioxide_total: bicarbonate + dissolved + carbamino,
    }
}

fn blood(site: &str) -> Blood {
    let arterial = matches!(
        site,
        "pulmonary bed" | "pulmonary vein" | "left atrium" | "left ventricle" | "systemic arteries"
    );
    let arterial_pressure = ALVEOLAR_CARBON_DIOXIDE + CARBON_DIOXIDE_HEAD;
    if arterial {
        speciated(REACH.0, arterial_pressure)
    } else {
        speciated(REACH.1, VENOUS_CARBON_DIOXIDE_GUESS)
    }
}

fn oxygen_guess(site: &str, space: Space) -> f64 {
    let Blood {
        oxygen_pressure: pressure,
        oxygen_content: content,
        ..
    } = blood(site);
    match space {
        Space::Plasma | Space::Lumen => content,
        Space::Interstitium => SOLUBILITY * (pressure - HEAD),
        _ => SOLUBILITY * (pressure - 2.0 * HEAD),
    }
}

fn carbon_dioxide_guess(site: &str, space: Space) -> f64 {
    let Blood {
        carbon_dioxide_pressure: pressure,
        carbon_dioxide_total: total,
        ..
    } = blood(site);
    let tissue = |ratio: f64, heads: f64| {
        CARBON_DIOXIDE_SOLUBILITY * (1.0 + ratio) * (pressure + heads * CARBON_DIOXIDE_HEAD)
    };
    match space {
        Space::Plasma | Space::Lumen => total,
        Space::Interstitium => tissue(INTERSTITIAL_BUFFER_RATIO, 1.0),
        _ => tissue(CELL_BUFFER_RATIO, 2.0),
    }
}

type Zero = fn(&mut ParameterPacket<SyntheticFixture>, &'static str, Binding) -> Result<(), AdmissionError>;

fn zero<Q>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    key: &'static str,
    at: Binding,
) -> Result<(), AdmissionError>
where
    Rate<Q>: Dimension,
{
    set::<Rate<Q>>(packet, key, at, 0.0)
}

const ZERO_STAND_INS: &[(&str, Zero)] = &[
    ("en.cortisol-clearance", zero::<Cortisol>),
    ("en.cortisol-secretion", zero::<Cortisol>),
    ("en.glucagon-clearance", zero::<Glucagon>),
    ("en.glucagon-secretion", zero::<Glucagon>),
    ("en.insulin-clearance", zero::<Insulin>),
    ("en.insulin-secretion", zero::<Insulin>),
    ("en.parathyroid-hormone-clearance", zero::<ParathyroidHormone>),
    ("en.parathyroid-hormone-secretion", zero::<ParathyroidHormone>),
    ("gi.feces-amino-acids", zero::<AminoAcids>),
    ("gi.feces-calcium", zero::<Calcium>),
    ("gi.feces-glucose", zero::<Glucose>),
    ("gi.feces-iron", zero::<Iron>),
    ("gi.feces-magnesium", zero::<Magnesium>),
    ("gi.feces-phosphate", zero::<Phosphate>),
    ("gi.feces-triglyceride", zero::<Triglyceride>),
    ("hc.hemoglobin-destruction", zero::<Hemoglobin>),
    ("hc.hemoglobin-production", zero::<Hemoglobin>),
    ("hp.albumin-loss", zero::<Albumin>),
    ("hp.albumin-synthesis", zero::<Albumin>),
    ("hp.fixed-acid-made", zero::<FixedAcid>),
    ("hp.insulin-first-pass", zero::<Insulin>),
    ("rs.expired-carbon-dioxide", zero::<CarbonDioxide>),
    ("rs.expired-nitrogen-gas", zero::<NitrogenGas>),
    ("rs.expired-oxygen", zero::<Oxygen>),
    ("rs.inspired-carbon-dioxide", zero::<CarbonDioxide>),
    ("rs.inspired-nitrogen-gas", zero::<NitrogenGas>),
    ("rs.inspired-oxygen", zero::<Oxygen>),
];

fn zero_stand_ins(
    packet: &mut ParameterPacket<SyntheticFixture>,
    body: &CompiledBody,
) -> Result<(), AdmissionError> {
    for slot in body.parameters() {
        let key = slot.key();
        if let Some((name, zero)) = ZERO_STAND_INS
            .iter()
            .find(|(name, _)| ParameterKey::new(name) == key)
        {
            zero(packet, name, slot.binding())?;
        }
    }
    Ok(())
}

pub fn body_packet(body: &CompiledBody) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    body_packet_at_viscosity_exponent(body, Measure::new(-1.0)?)
}

/// The body's packet with viscosity's exponent `C` at `exponent`, so a test reads the row at a sign the body does not
/// take.
pub fn body_packet_at_viscosity_exponent(
    body: &CompiledBody,
    exponent: Measure<Dimensionless>,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    packet_of(
        body,
        exponent,
        [CENTRAL_GAIN, PERIPHERAL_GAIN],
        BODY_RHYTHM.rate,
        EVAPORATION_AMPLITUDE,
        true,
        (false, 1.0),
    )
}

/// The body's packet with the evaporation's forcing at an amplitude of zero, so the skin's evaporation is its form
/// exactly. Every other value stays the body's.
pub fn body_packet_with_steady_evaporation(
    body: &CompiledBody,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    packet_of(
        body,
        Measure::new(-1.0)?,
        [CENTRAL_GAIN, PERIPHERAL_GAIN],
        BODY_RHYTHM.rate,
        0.0,
        true,
        (false, 1.0),
    )
}

/// The body's packet with both chemoreflex gains zero, so the drive scale is its rest exactly while `ns.breath-rate`,
/// stated as `rate`, and the breath's two lengths set the rate. Every other value stays the rhythm's.
pub fn body_packet_with_the_drive_scale_held(
    body: &CompiledBody,
    rate: Measure<Rate<Dimensionless>>,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let rate = f64::from_bits(Compensated::of(&rate).bits()[0]);
    packet_of(
        body,
        Measure::new(-1.0)?,
        [0.0, 0.0],
        rate,
        EVAPORATION_AMPLITUDE,
        true,
        (false, 1.0),
    )
}

/// The body's packet with the breath held at rest: `ns.breath-start` at zero, so the breath never starts and the
/// mixing exchange carries the ventilation, and both chemoreflex gains zero, so the drive scale is its rest exactly.
/// Every other value stays the body's.
pub fn body_packet_breath_at_rest(
    body: &CompiledBody,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    packet_of(
        body,
        Measure::new(-1.0)?,
        [0.0, 0.0],
        BODY_RHYTHM.rate,
        EVAPORATION_AMPLITUDE,
        false,
        (false, 1.0),
    )
}

/// The body's packet with all renal hormone reclaim gains (`angiotensin`, `aldosterone`, `natriuretic peptide`, and
/// potassium-secretion `aldosterone`) zeroed and the mean arterial pressure anchor scaled by
/// `arterial_pressure_scale`, so arterial and renal pressures move together with hormone effects held.
/// Collecting-duct water reclaim keeps its periodic water-balance range `(0.5, 0.99)` so admission can close total
/// body water against the standing intake while `E_V2` and collecting-duct water reclaim fraction stay constant across
/// the test window (verified directly by the pressure-natriuresis test).
pub fn body_packet_with_hormones_held_and_arterial_load(
    body: &CompiledBody,
    arterial_pressure_scale: Measure<Dimensionless>,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let arterial_pressure_scale = f64::from_bits(Compensated::of(&arterial_pressure_scale).bits()[0]);
    build_packet(
        body,
        Measure::new(-1.0)?,
        [CENTRAL_GAIN, PERIPHERAL_GAIN],
        BODY_RHYTHM.rate,
        EVAPORATION_AMPLITUDE,
        true,
        (true, false, arterial_pressure_scale, true),
    )
}

/// Same as `body_packet_with_hormones_held_and_arterial_load`, with `rn.reclaim-pressure-gain` also zeroed as a
/// matched pressure-response-disabled control.
pub fn body_packet_with_hormones_and_pressure_held(
    body: &CompiledBody,
    arterial_pressure_scale: Measure<Dimensionless>,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let arterial_pressure_scale = f64::from_bits(Compensated::of(&arterial_pressure_scale).bits()[0]);
    build_packet(
        body,
        Measure::new(-1.0)?,
        [CENTRAL_GAIN, PERIPHERAL_GAIN],
        BODY_RHYTHM.rate,
        EVAPORATION_AMPLITUDE,
        true,
        (true, true, arterial_pressure_scale, true),
    )
}

/// The body's packet with vasopressin and filtration clock terms zeroed so freezing the clock in the daily thermostat
/// control isolates the thermostat's swing alone.
pub fn body_packet_for_thermostat_day(
    body: &CompiledBody,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    build_packet(
        body,
        Measure::new(-1.0)?,
        [CENTRAL_GAIN, PERIPHERAL_GAIN],
        BODY_RHYTHM.rate,
        EVAPORATION_AMPLITUDE,
        true,
        (false, false, 1.0, false),
    )
}

fn packet_of(
    body: &CompiledBody,
    exponent: Measure<Dimensionless>,
    gains: [f64; 2],
    breath_rate: f64,
    evaporation_amplitude: f64,
    breath_starts: bool,
    (hormones_held, arterial_pressure_scale): (bool, f64),
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    build_packet(
        body,
        exponent,
        gains,
        breath_rate,
        evaporation_amplitude,
        breath_starts,
        (hormones_held, false, arterial_pressure_scale, true),
    )
}

fn build_packet(
    body: &CompiledBody,
    exponent: Measure<Dimensionless>,
    [central, peripheral]: [f64; 2],
    breath_rate: f64,
    evaporation_amplitude: f64,
    breath_starts: bool,
    (hormones_held, pressure_held, arterial_pressure_scale, non_thermal_clocks): (bool, bool, f64, bool),
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    assert!(
        validate_volume_hormone_bounds(
            FEEDBACK_MIDDLE,
            (FILTRATION_DAY_COSINE, FILTRATION_DAY_SINE),
            (AVP_DAY_COSINE, AVP_DAY_SINE),
            RENIN_MACULA_GAIN,
            RENIN_ANGIOTENSIN_GAIN,
            RECLAIM_PRESSURE_GAIN,
            RECLAIM_NATRIURETIC_PEPTIDE_GAIN,
        )
        .is_ok(),
        "volume-hormone packet constants violate safe gain or clock bounds"
    );
    assert!(
        validate_cell_water_bounds(
            CELL_WATER_CONDUCTANCE,
            PUMP_VMAX,
            PUMP_KM_K,
            PUMP_KM_NA,
            PUMP_NA_PER_K,
            PUMP_ENERGY_PER_K,
            PUMP_LEAK_K,
            PUMP_LEAK_NA_PER_K,
            PUMP_SODIUM_PER_POTASSIUM,
            PUMP_CHARGE_RESTORE,
        )
        .is_ok(),
        "cell-water and pump packet constants violate safe bounds"
    );
    let rate = AnchorId::new("heart rate");
    let phase = LawName {
        owner: Cardiovascular::CARD,
        local: "phase",
    };
    let cycle = Cycle::new(
        NonZeroU64::MIN.saturating_add(SECOND - 1),
        NonZeroU32::MIN.saturating_add(POINTS - 1),
    )?
    .paced(phase.into(), rate);
    let mut packet = ParameterPacket::periodic(cycle);
    let unit = |value| Measure::<Dimensionless>::new(value);
    packet.within(ErrorScales::uniform(unit(1e-9)?, unit(1e-10)?)?);

    let (arteries, glomerular) = (
        site::<VesselSegment>("systemic arteries")?,
        site::<CapillaryBed>("glomerular bed")?,
    );
    let read = Snapshot::new(
        heart_rate(),
        METHOD,
        AnchorStatistic::CycleTimeMean,
        Measure::<Rate<Dimensionless>>::new(1.0)?,
    );
    packet.anchor(Synthetic::new(rate, read, NOTE))?;
    packet.calibrated(
        ParameterKey::new("cv.intrinsic-rate"),
        Binding::Body,
        Measure::<Rate<Dimensionless>>::new(1.35)?,
        rate,
    )?;
    let pressure = AnchorId::new("mean arterial pressure");
    packet.anchor(mean_anchor(
        pressure,
        arterial_pressure()?,
        Measure::<Pressure>::new(100.0 * arterial_pressure_scale)?,
    ))?;
    let afferent_scale = if arterial_pressure_scale <= 1.0 {
        1.0
    } else {
        1.0 + 4.0 * (arterial_pressure_scale - 1.0)
    };
    packet.calibrated(
        ParameterKey::new("cv.resistance"),
        edge(arteries, glomerular),
        Measure::<Resistance>::new(0.36 * afferent_scale / WATER_PER_VOLUME)?,
        pressure,
    )?;
    let filtered = AnchorId::new("filtration");
    packet.anchor(mean_anchor(
        filtered,
        filtration_flow()?,
        Measure::<Rate<Water>>::new(2.0 * WATER_PER_VOLUME)?,
    ))?;
    packet.calibrated(
        ParameterKey::new("rn.sodium-capacity"),
        edge(
            site::<VesselSegment>("renal tubule")?,
            site::<CapillaryBed>("peritubular bed")?,
        ),
        Measure::<Rate<Sodium>>::new(270.0)?,
        filtered,
    )?;

    let valve = |from: &'static str, to: &'static str| -> Result<Slot, AdmissionError> {
        let law = LawName {
            owner: Cardiovascular::CARD,
            local: "valve",
        };
        let (from, to) = (site::<VesselSegment>(from)?, site::<VesselSegment>(to)?);
        Ok(Slot {
            law,
            at: Context::Edge { from, to },
        })
    };
    let rhythm = LawName {
        owner: Cardiovascular::CARD,
        local: "rhythm",
    };
    packet.start_mode(rhythm, "systole", NOTE)?;
    packet.start_mode(valve("left ventricle", "systemic arteries")?, "shut", NOTE)?;
    packet.start_mode(valve("left atrium", "left ventricle")?, "open", NOTE)?;
    packet.start_mode(valve("right ventricle", "pulmonary artery")?, "shut", NOTE)?;
    packet.start_mode(valve("right atrium", "right ventricle")?, "open", NOTE)?;
    packet.start_mode(valve("leg veins", "central veins")?, "open", NOTE)?;
    let stirring = LawName {
        owner: Musculoskeletal::CARD,
        local: "stirring",
    };
    packet.start_mode(stirring, "still", NOTE)?;
    let breath = LawName {
        owner: Nervous::CARD,
        local: "breath",
    };
    packet.start_mode(breath, "rest", NOTE)?;

    table(
        &mut packet,
        exponent,
        breath_rate,
        breath_starts,
        (hormones_held, pressure_held, non_thermal_clocks),
    )?;
    set::<Dimensionless>(&mut packet, "ns.central-gain", Binding::Body, central)?;
    set::<Dimensionless>(&mut packet, "ns.peripheral-gain", Binding::Body, peripheral)?;
    oxygen_per_lactate(&mut packet, body)?;
    tissue_heat(&mut packet, evaporation_amplitude)?;
    twins(&mut packet)?;
    thermostat(&mut packet)?;
    skin_bed(&mut packet)?;
    sweat(&mut packet)?;
    gut(&mut packet)?;
    liver(&mut packet)?;
    cell_water_and_pump(&mut packet)?;
    zero_stand_ins(&mut packet, body)?;
    packet.start_rest(body, start_guess, NOTE)?;
    for row in body.rows() {
        let kind = row.kind();
        match kind {
            RowKind::Amount {
                species: Species::Water,
                ..
            } => packet.row_scale(kind, Measure::<Water>::new(WATER_PER_VOLUME)?)?,
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => match slot.law.local {
                "valves" | "circulation" | "sinusoids" => {
                    packet.row_scale(kind, Measure::<Rate<Water>>::new(FLOW_SIZE)?)?
                }
                "starling" | "lymph" | "filtration" | "tubular flow" | "urine" | "sweat rate" => {
                    packet.row_scale(kind, Measure::<Rate<Water>>::new(WATER_PER_VOLUME)?)?
                }
                "wall power" => packet.row_scale(kind, Measure::<Rate<Energy>>::new(POWER_SIZE)?)?,
                "contractile store" => packet.row_scale(kind, Measure::<Energy>::new(CONTRACTILE_SIZE)?)?,
                _ => {}
            },
            _ => {}
        }
    }
    Ok(packet)
}

fn table(
    packet: &mut ParameterPacket<SyntheticFixture>,
    exponent: Measure<Dimensionless>,
    breath_rate: f64,
    breath_starts: bool,
    (hormones_held, pressure_held, non_thermal_clocks): (bool, bool, bool),
) -> Result<(), AdmissionError> {
    let blood = Binding::Network(Network::Vascular);
    let (urinary, lymph) = (
        Binding::Network(Network::Urinary),
        Binding::Network(Network::Lymph),
    );
    let (body, beds, junctions) = (
        Binding::Body,
        Binding::Class(Class::CapillaryBed),
        Binding::Class(Class::Junction),
    );
    set::<Quotient<Pressure, Length>>(packet, "cv.head-per-length", body, 70.0)?;
    for (key, value) in [
        ("cv.beta-gain", 1.0),
        ("cv.vagal-gain", 0.7),
        ("cv.systole-end", 0.3),
        ("cv.cycle-end", 1.0),
        ("cv.activation-peak", 1.0),
        ("cv.half", 0.5),
        ("ns.carotid-share", 0.7),
        ("ns.arch-share", 0.3),
        ("ns.sympathetic-rest", -1.1),
        ("ns.vagal-rest", 0.0),
        ("rn.feedback-rest", 1.0),
        ("rn.feedback-gain", 0.6),
        ("rn.feedback-middle", FEEDBACK_MIDDLE),
    ] {
        set::<Dimensionless>(packet, key, body, value)?;
    }
    for (key, value) in [
        ("cv.rise-speed", 20.0),
        ("cv.fall-speed", 20.0),
        ("ns.filter-speed", 4.0),
        ("ns.set-point-speed", 1e-6),
        ("en.avp-clearance", 2e-3),
        ("bd.bladder-speed", 1e-3),
        ("ms.stir-rate", 2.0),
    ] {
        set::<Rate<Dimensionless>>(packet, key, body, value)?;
    }
    set::<Pressure>(packet, "cv.stretch-reference", body, 100.0)?;
    set::<Volume>(packet, "cv.collapse-width", body, 1.0)?;
    set::<Dimensionless>(packet, "cv.collapse-power", body, 1.5)?;
    set::<Dimensionless>(packet, "cv.collapse-share", blood, 0.05)?;
    set::<Rate<Energy>>(packet, "cv.heat-width", body, 100.0)?;
    set::<Quotient<Volume, Albumin>>(packet, "cv.albumin-volume", body, 0.05)?;
    set::<Quotient<Volume, Albumin>>(packet, "fl.albumin-volume", body, 0.05)?;
    set::<Pressure>(packet, "gi.abdominal-pressure", body, ABDOMINAL_PRESSURE)?;
    respiratory(packet, breath_rate, breath_starts)?;
    set::<Deviation<Dimensionless>>(packet, "ns.sympathetic-width", body, 0.035)?;
    set::<Deviation<Dimensionless>>(packet, "ns.vagal-width", body, 0.05)?;
    set::<Quotient<Pressure, Concentration<Albumin>>>(packet, "fl.oncotic-slope", body, 20.0)?;
    set::<Quotient<Pressure, Concentration<Albumin>>>(packet, "rn.oncotic-slope", body, 20.0)?;
    set::<Concentration<Sodium>>(packet, "rn.feedback-sodium", body, 30.0)?;
    set::<Concentration<Sodium>>(packet, "rn.feedback-width", body, 5.0)?;
    set::<Quotient<Rate<Renin>, Concentration<Renin>>>(packet, "en.renin-clearance", body, 0.1)?;
    set::<Quotient<Rate<AngiotensinII>, Renin>>(packet, "en.angiotensin-ii-per-renin", body, 0.005)?;
    set::<Quotient<Rate<AngiotensinII>, Concentration<AngiotensinII>>>(
        packet,
        "en.angiotensin-ii-clearance",
        body,
        0.8,
    )?;
    set::<Rate<Aldosterone>>(packet, "en.aldosterone-rate", body, 0.02)?;
    set::<Dimensionless>(packet, "en.aldosterone-angiotensin-gain", body, 1.0)?;
    set::<Concentration<Potassium>>(packet, "en.aldosterone-potassium-threshold", body, 4.0)?;
    set::<Concentration<Potassium>>(packet, "en.aldosterone-potassium-scale", body, 1.0)?;
    set::<Concentration<Potassium>>(packet, "en.aldosterone-potassium-width", body, 0.2)?;
    set::<Rate<Dimensionless>>(packet, "en.aldosterone-clearance", body, 1.8e-4)?;
    set::<Rate<NatriureticPeptide>>(packet, "en.natriuretic-peptide-rate", body, 0.50)?;
    set::<Pressure>(packet, "en.natriuretic-peptide-threshold", body, 4.8)?;
    set::<Deviation<Pressure>>(packet, "en.natriuretic-peptide-scale", body, 0.50)?;
    set::<Deviation<Pressure>>(packet, "en.natriuretic-peptide-width", body, 0.5)?;
    set::<Rate<Dimensionless>>(packet, "en.wall-stress-speed", body, 0.1)?;
    set::<Rate<Dimensionless>>(packet, "en.natriuretic-peptide-clearance", body, 5e-3)?;
    set::<Rate<Vasopressin>>(packet, "en.avp-rate", body, 0.78)?;
    let (avp_cos, avp_sin, filt_cos, filt_sin) = if non_thermal_clocks {
        (
            AVP_DAY_COSINE,
            AVP_DAY_SINE,
            FILTRATION_DAY_COSINE,
            FILTRATION_DAY_SINE,
        )
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };
    set::<Dimensionless>(packet, "en.avp-day-cosine", body, avp_cos)?;
    set::<Dimensionless>(packet, "en.avp-day-sine", body, avp_sin)?;
    set::<Concentration<Osmoles>>(packet, "ns.avp-threshold", body, 225.0)?;
    set::<Concentration<Osmoles>>(packet, "ns.avp-scale", body, 5.0)?;
    set::<Concentration<Osmoles>>(packet, "ns.avp-width", body, 1.0)?;
    set::<Volume>(packet, "ns.avp-volume-reference", body, 350.0)?;
    set::<Quotient<Concentration<Osmoles>, Volume>>(packet, "ns.avp-volume-slope", body, 0.05)?;
    set::<Dimensionless>(packet, "rn.filtration-day-cosine", body, filt_cos)?;
    set::<Dimensionless>(packet, "rn.filtration-day-sine", body, filt_sin)?;
    set::<Pressure>(packet, "rn.reclaim-pressure", body, 6.5)?;
    set::<Rate<Dimensionless>>(packet, "rn.peritubular-pressure-speed", body, 0.1)?;
    set::<Deviation<Pressure>>(packet, "rn.reclaim-pressure-width", body, 1.0)?;
    set::<Rate<Renin>>(packet, "rn.renin-rate", body, 0.05)?;
    set::<Dimensionless>(packet, "rn.renin-macula-gain", body, RENIN_MACULA_GAIN)?;
    set::<Concentration<Sodium>>(packet, "rn.renin-sodium", body, 30.0)?;
    set::<Concentration<Sodium>>(packet, "rn.renin-width", body, 5.0)?;
    set::<Dimensionless>(packet, "rn.renin-sympathetic-gain", body, 1.0)?;
    set::<Dimensionless>(packet, "rn.renin-angiotensin-gain", body, RENIN_ANGIOTENSIN_GAIN)?;
    set::<Dimensionless>(packet, "rn.potassium-secretion-power", body, 1.0)?;
    set::<Concentration<Potassium>>(packet, "rn.potassium-secretion-reference", body, 5.0)?;
    set::<Dimensionless>(
        packet,
        "rn.potassium-secretion-aldosterone-gain",
        body,
        if hormones_held { 0.0 } else { 0.5 },
    )?;
    set::<Dimensionless>(packet, "rn.potassium-secretion-flow-gain", body, 0.5)?;
    set::<Dimensionless>(packet, "rn.potassium-secretion-flow-least", body, 0.1)?;
    set::<Dimensionless>(packet, "rn.potassium-secretion-flow-width", body, 0.1)?;
    set::<Water>(packet, "bd.bladder-rest", body, 0.0)?;
    set::<Rate<Water>>(packet, "bd.bladder-width", body, 1e-3 * WATER_PER_VOLUME)?;

    set::<Dimensionless>(packet, "cv.inotropy", blood, 1.0)?;
    set::<Elastance>(packet, "cv.active-elastance", blood, 0.0)?;
    set::<Volume>(packet, "cv.unstressed-gain", blood, 0.0)?;
    fn wall(
        packet: &mut ParameterPacket<SyntheticFixture>,
        at: Binding,
        (elastance, active, unstressed, gain): (f64, f64, f64, f64),
    ) -> Result<(), AdmissionError> {
        set::<Elastance>(packet, "cv.elastance", at, elastance)?;
        if active > 0.0 {
            set::<Elastance>(packet, "cv.active-elastance", at, active)?;
        }
        set::<Volume>(packet, "cv.unstressed", at, unstressed)?;
        if gain > 0.0 {
            set::<Volume>(packet, "cv.unstressed-gain", at, gain)?;
        }
        Ok(())
    }
    for (key, values) in [
        ("right atrium", (0.25, 0.0, 30.0, 0.0)),
        ("right ventricle", (0.05, 0.75, 40.0, 0.0)),
        ("pulmonary artery", (0.5, 0.0, 90.0, 0.0)),
        ("pulmonary vein", (0.1, 0.0, 180.0, 0.0)),
        ("left atrium", (0.25, 0.0, 30.0, 0.0)),
        ("left ventricle", (0.1, 3.0, 20.0, 0.0)),
        ("systemic arteries", (1.0, 0.0, 700.0, 0.0)),
        ("portal vein", (0.1, 0.0, 1_064.0, 800.0)),
        ("leg veins", (0.4, 0.0, 566.0, 200.0)),
        ("central veins", (0.1, 0.0, 300.0, 0.0)),
    ] {
        wall(packet, Binding::Site(site::<VesselSegment>(key)?), values)?;
    }
    let leg = ((2.0, 0.0, 100.0, 0.0), 0.002, 0.04, 2_750.0);
    let scaled = {
        let ((elastance, active, unstressed, gain), filtration, stiffness, rest) = leg;
        (
            (elastance / NEW_BED, active, unstressed * NEW_BED, gain * NEW_BED),
            filtration * NEW_BED,
            stiffness / NEW_BED,
            rest * NEW_BED,
        )
    };
    for (key, (values, filtration, stiffness, rest)) in [
        ("pulmonary bed", ((0.25, 0.0, 120.0, 0.0), 0.002, 0.05, 420.0)),
        ("gut bed", ((2.0, 0.0, 100.0, 0.0), 0.003, 0.04, 2_250.0)),
        ("muscle bed", leg),
        ("glomerular bed", ((4.0, 0.0, 30.0, 0.0), 0.0005, 0.05, 40.0)),
        ("peritubular bed", ((4.0, 0.0, 30.0, 0.0), 0.002, 0.05, 200.0)),
        ("brain bed", scaled),
        ("coronary bed", scaled),
        ("liver bed", ((2.0, 0.0, 100.0, 0.0), 0.003, 0.04, 2_250.0)),
        ("fat bed", scaled),
        ("skin bed", scaled),
        ("bone bed", scaled),
    ] {
        let at = Binding::Site(site::<CapillaryBed>(key)?);
        wall(packet, at, values)?;
        set::<Conductance<Water>>(packet, "fl.filtration", at, filtration * WATER_PER_VOLUME)?;
        set::<Elastance>(packet, "fl.interstitial-elastance", at, stiffness)?;
        set::<Volume>(packet, "fl.interstitial-volume", at, rest)?;
    }

    set::<Resistance>(packet, "cv.resistance", blood, 0.01 / WATER_PER_VOLUME)?;
    set::<Dimensionless>(packet, "cv.tone-gain", blood, 0.0)?;
    set::<Dimensionless>(packet, "cv.feedback-share", blood, 0.0)?;
    set::<Inertance>(packet, "cv.inertance", blood, 5e-4 / WATER_PER_VOLUME)?;
    set::<Orifice>(
        packet,
        "cv.orifice",
        blood,
        5e-5 / (WATER_PER_VOLUME * WATER_PER_VOLUME),
    )?;
    set::<Resistance>(packet, "cv.valve-reading", blood, 0.01 / WATER_PER_VOLUME)?;
    set::<Pressure>(packet, "cv.opening-head", blood, 0.01)?;
    let veins = site::<VesselSegment>("central veins")?;
    let bed = |key| site::<CapillaryBed>(key);
    let (lung, gut, muscle, peritubular, liver) = (
        bed("pulmonary bed")?,
        bed("gut bed")?,
        bed("muscle bed")?,
        bed("peritubular bed")?,
        bed("liver bed")?,
    );
    let (artery, pulmonary_vein, portal, leg_veins) = (
        site::<VesselSegment>("pulmonary artery")?,
        site::<VesselSegment>("pulmonary vein")?,
        site::<VesselSegment>("portal vein")?,
        site::<VesselSegment>("leg veins")?,
    );
    let arteries = site::<VesselSegment>("systemic arteries")?;
    let glomerular = bed("glomerular bed")?;
    set::<Orifice>(
        packet,
        "cv.orifice",
        edge(leg_veins, veins),
        1e-3 / (WATER_PER_VOLUME * WATER_PER_VOLUME),
    )?;
    for (from, to, resistance) in [
        (artery, lung, 0.06),
        (lung, pulmonary_vein, 0.03),
        (artery, pulmonary_vein, SHUNT),
        (gut, portal, 0.5),
        (muscle, leg_veins, 0.5),
        (glomerular, peritubular, 2.0),
        (peritubular, veins, 0.2),
    ] {
        set::<Resistance>(
            packet,
            "cv.resistance",
            edge(from, to),
            resistance / WATER_PER_VOLUME,
        )?;
    }
    set::<Dimensionless>(packet, "cv.tone-gain", edge(arteries, glomerular), 60.0)?;
    for (to, resistance) in [(gut, 1.09), (muscle, 1.4)] {
        let at = edge(arteries, to);
        set::<Resistance>(packet, "cv.resistance", at, resistance / WATER_PER_VOLUME)?;
        set::<Dimensionless>(packet, "cv.tone-gain", at, 6.0)?;
    }
    for (key, toned) in [
        ("brain bed", false),
        ("coronary bed", false),
        ("fat bed", true),
        ("skin bed", true),
        ("bone bed", true),
    ] {
        let new = bed(key)?;
        set::<Resistance>(
            packet,
            "cv.resistance",
            edge(arteries, new),
            1.4 / (NEW_BED * WATER_PER_VOLUME),
        )?;
        set::<Resistance>(
            packet,
            "cv.resistance",
            edge(new, veins),
            0.5 / (NEW_BED * WATER_PER_VOLUME),
        )?;
        if toned {
            set::<Dimensionless>(packet, "cv.tone-gain", edge(arteries, new), 6.0)?;
        }
    }
    for (from, to, resistance) in [
        (portal, liver, 0.05),
        (liver, veins, 0.05),
        (arteries, liver, 1.4 / NEW_BED),
    ] {
        set::<Resistance>(
            packet,
            "hp.sinusoid-resistance",
            edge(from, to),
            resistance / WATER_PER_VOLUME,
        )?;
    }
    set::<Dimensionless>(packet, "cv.feedback-share", edge(arteries, glomerular), 1.0)?;

    set::<Rate<Water>>(packet, "fl.ion-exchange", beds, 10.0 * WATER_PER_VOLUME)?;
    set::<Rate<Water>>(packet, "fl.albumin-leak", beds, 1e-3 * WATER_PER_VOLUME)?;
    set::<Dimensionless>(packet, "fl.albumin-reflection", beds, 0.9)?;
    set::<Dimensionless>(packet, "fl.albumin-reflection", Binding::Site(peritubular), 0.5)?;
    set::<Conductance<Water>>(packet, "fl.lymph-conductance", lymph, 0.04 * WATER_PER_VOLUME)?;
    set::<Conductance<Water>>(
        packet,
        "fl.lymph-conductance",
        edge(glomerular, veins),
        0.002 * WATER_PER_VOLUME,
    )?;
    set::<Conductance<Water>>(
        packet,
        "fl.lymph-conductance",
        edge(peritubular, veins),
        0.005 * WATER_PER_VOLUME,
    )?;
    for key in ["brain bed", "coronary bed", "fat bed", "skin bed", "bone bed"] {
        set::<Conductance<Water>>(
            packet,
            "fl.lymph-conductance",
            edge(bed(key)?, veins),
            0.04 * NEW_BED * WATER_PER_VOLUME,
        )?;
    }
    // An enclosed bed's threshold is the opening less its enclosure's design pressure, so the body admits where it did.
    set::<Pressure>(packet, "fl.lymph-threshold", lymph, LYMPH_OPENING)?;
    for (at, enclosure) in [
        (lung, PLEURAL_REST),
        (bed("coronary bed")?, PLEURAL_REST),
        (gut, ABDOMINAL_PRESSURE),
        (liver, ABDOMINAL_PRESSURE),
    ] {
        set::<Pressure>(
            packet,
            "fl.lymph-threshold",
            edge(at, veins),
            LYMPH_OPENING - enclosure,
        )?;
    }
    set::<Pressure>(packet, "fl.lymph-width", lymph, 0.5)?;

    let (tubule, duct, bladder) = (
        site::<VesselSegment>("renal tubule")?,
        site::<VesselSegment>("collecting duct")?,
        site::<VesselSegment>("bladder")?,
    );
    for (at, stiffness, rest) in [(tubule, 0.5, 10.0), (duct, 1.0, 5.0), (bladder, 1e-3, 0.0)] {
        set::<Elastance>(packet, "rn.lumen-elastance", Binding::Site(at), stiffness)?;
        set::<Volume>(packet, "rn.lumen-volume", Binding::Site(at), rest)?;
    }
    set::<Conductance<Water>>(packet, "rn.filtration", urinary, 0.1186 * WATER_PER_VOLUME)?;
    set::<Resistance>(packet, "rn.tubule-resistance", urinary, 5.0 / WATER_PER_VOLUME)?;
    for (from, water_least, water_most, half) in
        [(tubule, 0.8, 0.8, 200.0), (duct, 0.5, 0.99, DUCT_SODIUM_HALF)]
    {
        let at = edge(from, peritubular);
        set::<Dimensionless>(packet, "rn.water-least", at, water_least)?;
        set::<Dimensionless>(packet, "rn.water-most", at, water_most)?;
        set::<Sodium>(packet, "rn.sodium-half", at, half)?;
        set::<Chloride>(packet, "rn.chloride-half", at, 1.0)?;
    }
    let (e_tub, e_duct) = (edge(tubule, peritubular), edge(duct, peritubular));
    set::<Rate<Sodium>>(packet, "rn.sodium-capacity", e_duct, DUCT_SODIUM_CAPACITY)?;
    set::<Dimensionless>(
        packet,
        "rn.reclaim-pressure-gain",
        body,
        if pressure_held { 0.0 } else { RECLAIM_PRESSURE_GAIN },
    )?;
    set::<Dimensionless>(
        packet,
        "rn.reclaim-angiotensin-gain",
        body,
        if hormones_held {
            0.0
        } else {
            RECLAIM_ANGIOTENSIN_GAIN
        },
    )?;
    set::<Dimensionless>(
        packet,
        "rn.reclaim-aldosterone-gain",
        body,
        if hormones_held {
            0.0
        } else {
            RECLAIM_ALDOSTERONE_GAIN
        },
    )?;
    set::<Dimensionless>(
        packet,
        "rn.reclaim-natriuretic-peptide-gain",
        body,
        if hormones_held {
            0.0
        } else {
            RECLAIM_NATRIURETIC_PEPTIDE_GAIN
        },
    )?;
    set::<Rate<Potassium>>(packet, "rn.potassium-secretion", e_tub, 0.0)?;
    set::<Rate<Potassium>>(packet, "rn.potassium-secretion", e_duct, 0.02)?;
    set::<Rate<Water>>(
        packet,
        "rn.potassium-secretion-flow",
        body,
        0.4 * WATER_PER_VOLUME,
    )?;

    for (release, reuptake, out, back) in [
        ("ns.release-ne", "ns.reuptake-ne", 0.005, 0.25),
        ("ns.release-ach", "ns.reuptake-ach", 0.04, 2.0),
    ] {
        set::<Rate<Dimensionless>>(packet, release, junctions, out)?;
        set::<Rate<Dimensionless>>(packet, reuptake, junctions, back)?;
    }
    set::<Norepinephrine>(packet, "rc.ne-sites", junctions, 1.0)?;
    set::<Affinity<Norepinephrine>>(packet, "rc.ne-on", junctions, 10.0)?;
    set::<Rate<Dimensionless>>(packet, "rc.ne-off", junctions, 10.0)?;
    let renal = Binding::Site(site::<Junction>("renal junction")?);
    set::<Rate<Dimensionless>>(packet, "rc.ne-off", renal, 40.0)?;
    set::<Dimensionless>(packet, "rc.ne-efficacy", junctions, 1.0)?;
    set::<Acetylcholine>(packet, "rc.ach-sites", junctions, 1.0)?;
    set::<Affinity<Acetylcholine>>(packet, "rc.ach-on", junctions, 10.0)?;
    set::<Rate<Dimensionless>>(packet, "rc.ach-off", junctions, 10.0)?;
    set::<Dimensionless>(packet, "rc.ach-efficacy", junctions, 2.0)?;
    set::<Dimensionless>(packet, "ns.vagal-share", junctions, 1.0)?;
    set::<Dimensionless>(packet, "ns.motor-share", junctions, 0.0)?;
    let pump = Binding::Site(site::<Junction>(PUMP_JUNCTION)?);
    set::<Dimensionless>(packet, "ns.vagal-share", pump, 0.0)?;
    set::<Dimensionless>(packet, "ns.motor-share", pump, 1.0)?;
    set::<Rate<Dimensionless>>(packet, "ns.release-ach", pump, PUMP.release)?;
    set::<Rate<Dimensionless>>(packet, "ns.reuptake-ach", pump, PUMP.reuptake)?;
    let skin = Binding::Site(site::<Junction>("skin junction")?);
    set::<Dimensionless>(packet, "ns.vagal-share", skin, 0.0)?;
    set::<Dimensionless>(packet, "ns.sympathetic-share", junctions, 1.0)?;
    for share in ["ns.sudomotor-share", "ns.constrictor-share"] {
        set::<Dimensionless>(packet, share, junctions, 0.0)?;
        set::<Dimensionless>(packet, share, skin, 1.0)?;
    }
    set::<Acetylcholine>(packet, "rc.ach-sites", pump, PUMP.sites)?;
    set::<Affinity<Acetylcholine>>(packet, "rc.ach-on", pump, PUMP.on)?;
    set::<Rate<Dimensionless>>(packet, "rc.ach-off", pump, PUMP.off)?;
    set::<Dimensionless>(packet, "rc.ach-efficacy", pump, PUMP.efficacy)?;
    set::<Vasopressin>(packet, "rc.avp-sites", blood, 1.0)?;
    set::<Affinity<Concentration<Vasopressin>>>(packet, "rc.avp-on", blood, 0.6)?;
    set::<Rate<Dimensionless>>(packet, "rc.avp-off", blood, 0.1)?;
    set::<Dimensionless>(packet, "rc.avp-efficacy", blood, 2.0)?;
    set::<AngiotensinII>(packet, "rc.angiotensin-ii-sites", blood, 1.0)?;
    set::<Affinity<Concentration<AngiotensinII>>>(packet, "rc.angiotensin-ii-on", blood, 0.5)?;
    set::<Rate<Dimensionless>>(packet, "rc.angiotensin-ii-off", blood, 0.25)?;
    set::<Dimensionless>(packet, "rc.angiotensin-ii-efficacy", blood, 1.0)?;
    set::<Aldosterone>(packet, "rc.aldosterone-sites", blood, 1.0)?;
    set::<Affinity<Concentration<Aldosterone>>>(packet, "rc.aldosterone-on", blood, 0.5)?;
    set::<Rate<Dimensionless>>(packet, "rc.aldosterone-off", blood, 0.25)?;
    set::<Dimensionless>(packet, "rc.aldosterone-efficacy", blood, 1.0)?;
    set::<NatriureticPeptide>(packet, "rc.natriuretic-peptide-sites", blood, 1.0)?;
    set::<Affinity<Concentration<NatriureticPeptide>>>(packet, "rc.natriuretic-peptide-on", blood, 0.5)?;
    set::<Rate<Dimensionless>>(packet, "rc.natriuretic-peptide-off", blood, 0.25)?;
    set::<Dimensionless>(packet, "rc.natriuretic-peptide-efficacy", blood, 1.0)?;
    let right_atrium = site::<VesselSegment>("right atrium")?;
    set::<Dimensionless>(packet, "cv.atrial-weight", blood, 0.0)?;
    set::<Dimensionless>(packet, "cv.atrial-weight", Binding::Site(right_atrium), 1.0)?;
    hematology(packet, exponent)?;
    gases(packet)
}

fn hematology(
    packet: &mut ParameterPacket<SyntheticFixture>,
    exponent: Measure<Dimensionless>,
) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    set::<Viscosity>(packet, "hc.plasma-viscosity", body, 2.0)?;
    set::<Concentration<Hemoglobin>>(packet, "hc.red-cell-hemoglobin", body, 5.0)?;
    for (key, value) in [
        ("hc.reference-hematocrit", Measure::new(0.6)?),
        ("hc.relative-viscosity-at-reference", Measure::new(4.0)?),
        ("hc.viscosity-exponent", exponent),
        ("hc.wall-factor", Measure::new(1.25)?),
        ("hc.unit", Measure::new(1.0)?),
    ] {
        packet.synthetic(ParameterKey::new(key), body, value, NOTE)?;
    }
    set::<Quotient<Dimensionless, Viscosity>>(
        packet,
        "cv.reference-viscosity-reciprocal",
        body,
        1.0 / START_VISCOSITY,
    )
}

fn gases(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    type Solubility = Quotient<Concentration<Oxygen>, Pressure>;
    set::<Solubility>(packet, "bc.oxygen-solubility", body, SOLUBILITY)?;
    set::<Solubility>(packet, "mt.tissue-oxygen-solubility", body, SOLUBILITY)?;
    set::<Quotient<Concentration<Oxygen>, Concentration<Hemoglobin>>>(packet, "bc.heme-oxygen", body, HEME)?;
    for (key, value) in [
        ("bc.p50", P50),
        ("bc.hill-reach", HILL.2),
        ("bc.standard-carbon-dioxide", BY_CARBON_DIOXIDE.standard),
        ("bc.carbon-dioxide-scale", BY_CARBON_DIOXIDE.scale),
    ] {
        set::<Pressure>(packet, key, body, value)?;
    }
    let [c1, c2, c3] = BY_ACIDITY.cubic;
    let [q1, q2] = BY_CARBON_DIOXIDE.quadratic;
    for (key, value) in [
        ("bc.hill-ceiling", HILL.0),
        ("bc.hill-fall", HILL.1),
        ("bc.standard-acidity", BY_ACIDITY.standard),
        ("bc.p50-acidity-1", c1),
        ("bc.p50-acidity-2", c2),
        ("bc.p50-acidity-3", c3),
        ("bc.p50-carbon-dioxide-1", q1),
        ("bc.p50-carbon-dioxide-2", q2),
        ("bc.pk", PK),
        ("bc.ln-ten", core::f64::consts::LN_10),
        ("mt.interstitial-buffer-ratio", INTERSTITIAL_BUFFER_RATIO),
        ("mt.cell-buffer-ratio", CELL_BUFFER_RATIO),
    ] {
        set::<Dimensionless>(packet, key, body, value)?;
    }
    carbon_dioxide(packet)?;
    let total: f64 = USES.iter().sum();
    set::<Conductance<Oxygen>>(packet, "rs.oxygen-diffusing", body, total / HEAD)?;
    let made = PER_OXYGEN * total / CARBON_DIOXIDE_HEAD;
    set::<Conductance<CarbonDioxide>>(packet, "rs.carbon-dioxide-diffusing", body, made)?;
    burn(packet)?;
    set::<Quotient<Oxygen, Energy>>(packet, "mt.oxygen-per-energy", body, 1.0 / ENERGY_PER_OXYGEN)?;
    set::<Rate<Dimensionless>>(packet, "cv.work-speed", body, WORK_SPEED)?;
    let blood = Binding::Network(Network::Vascular);
    set::<Dimensionless>(packet, "cv.debt-share", blood, 0.0)?;
    set::<Oxygen>(packet, "cv.debt-half", blood, 1.0)?;
    for (bed, used) in BEDS.into_iter().zip(USES) {
        let at = Binding::Site(site::<CapillaryBed>(bed)?);
        // The liver's inflows are the hepatic sinusoids', which read no debt; the peritubular inflow leaves
        // the glomerular bed, whose tone is the kidney's; the lung's vessels answer alveolar oxygen, not their
        // tissue's debt.
        if bed != "liver bed" {
            let silent = matches!(bed, "peritubular bed" | "pulmonary bed");
            let share = if silent { 0.0 } else { DEBT_SHARE };
            set::<Dimensionless>(packet, "cv.debt-share", at, share)?;
            set::<Oxygen>(packet, "cv.debt-half", at, used * DEBT_HALF_TIME)?;
        }
        let breathing = if bed == BREATH_PAYER {
            BODY_RHYTHM.work() / ENERGY_PER_OXYGEN
        } else {
            0.0
        };
        set::<Rate<Oxygen>>(packet, "mt.oxygen-demand", at, basal(bed, used) - breathing)?;
        set::<Conductance<Oxygen>>(packet, "mt.oxygen-reach", at, used / BODY_CELL_PRESSURE_AT_DEMAND)?;
        if bed == "muscle bed" {
            set::<Rate<Oxygen>>(packet, "mt.shiver-demand", at, SHIVER_SHARE_OF_DESIGN * total)?;
        }
        set::<Conductance<Oxygen>>(packet, "mt.wall-oxygen-conductance", at, used / HEAD)?;
        set::<Conductance<Oxygen>>(packet, "mt.cell-oxygen-conductance", at, used / HEAD)?;
        let made = PER_OXYGEN * used / CARBON_DIOXIDE_HEAD;
        type Conducted = Conductance<CarbonDioxide>;
        set::<Conducted>(packet, "mt.wall-carbon-dioxide-conductance", at, made)?;
        set::<Conducted>(packet, "mt.cell-carbon-dioxide-conductance", at, made)?;
    }
    Ok(())
}

/// The tissue heat stores' packet, every value synthetic in the body's energy unit. Each key maps to research 16: the
/// core store's capacity `c_body m_core` (MT-013, MT-015), the skin store's `c_body m_skin` (MT-013, MT-014), the skin's
/// conductance `K_min A` (MT-020, MT-021), radiation's `h_r A` (MT-021, MT-022), still air's `h_c0 A` (MT-021,
/// MT-023), still air's speed `v_0` (MT-024) and its width (MT-025), the Lewis relation (MT-026), the skin's
/// wettedness from diffusion (MT-027). The room's air speed is its ratio to 0.1 m/s, so still air reads 1.
/// Model defaults with no row: the thermal zero (ticket 12's second ruling), the airway store's capacity and its
/// conductance, the air speed's exponent (Stolwijk's square root), one clo's conductance over the body's surface for
/// dry heat (Gagge's 0.155 m2 C/W a clo) and for vapour (0.143), and the evaporation's forcing, which keeps the period
/// and amplitude of the skin water loss it replaces.
fn tissue_heat(packet: &mut ParameterPacket<SyntheticFixture>, amplitude: f64) -> Result<(), AdmissionError> {
    type HeatConductance = Quotient<Rate<Energy>, Temperature>;
    let body = Binding::Body;
    set::<Temperature>(packet, "mt.thermal-zero", body, THERMAL_ZERO)?;
    set::<Quotient<Energy, Temperature>>(packet, "mt.core-capacity", body, CORE_CAPACITY)?;
    for (store, conductance, capacity) in [
        ("skin heat site", 1.4e5, SKIN_CAPACITY),
        ("conducting airway", 1e5, AIRWAY_CAPACITY),
    ] {
        let at = Binding::Site(site::<TissueSite>(store)?);
        set::<HeatConductance>(packet, "mt.heat-conductance", at, conductance)?;
        set::<Quotient<Energy, Temperature>>(packet, "mt.tissue-capacity", at, capacity)?;
    }
    set::<HeatConductance>(packet, "mt.radiant-conductance", body, 1.4e5)?;
    set::<HeatConductance>(packet, "mt.convective-conductance", body, 7.6e4)?;
    set::<Dimensionless>(packet, "mt.still-air-speed", body, 1.0)?;
    set::<Dimensionless>(packet, "mt.air-speed-width", body, 0.2)?;
    set::<Dimensionless>(packet, "mt.air-speed-exponent", body, 0.5)?;
    set::<HeatConductance>(packet, "mt.clothing-conductance", body, 1.7e5)?;
    set::<HeatConductance>(packet, "mt.clothing-vapour-conductance", body, 1.8e5)?;
    set::<Quotient<Temperature, Pressure>>(packet, "mt.lewis-relation", body, 2.2)?;
    set::<Dimensionless>(packet, "mt.diffusion-wettedness", body, 0.06)?;
    set::<Time>(packet, "mt.evaporation-period", body, 300.0)?;
    set::<Dimensionless>(packet, "mt.evaporation-amplitude", body, amplitude)
}

/// The constants the skin's and the airway's laws both read, one design value each for the two cards' keys, so one
/// room gives the skin and the airway one saturated vapour pressure and their water one latent heat: water's latent
/// heat (MT-028, and RS-015, which research 16 says one record should serve with it) and the vapour form's (MT-030 to
/// MT-033, which the respiratory keys bind to as well), with Kingma's `c` for degrees Celsius moved onto the room's
/// absolute scale.
fn twins(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    for key in ["mt.latent-heat", "rs.latent-heat"] {
        set::<Quotient<Rate<Energy>, Rate<Water>>>(packet, key, body, 2.2e7 / WATER_PER_VOLUME)?;
    }
    for key in ["mt.vapour-reference", "rs.vapour-reference"] {
        set::<Pressure>(packet, key, body, 7.50062)?;
    }
    for key in ["mt.vapour-a", "rs.vapour-a"] {
        set::<Dimensionless>(packet, key, body, 16.6536)?;
    }
    for key in ["mt.vapour-b", "rs.vapour-b"] {
        set::<Temperature>(packet, key, body, 4030.183)?;
    }
    for key in ["mt.vapour-c", "rs.vapour-c"] {
        set::<Temperature>(packet, key, body, 235.0 - THERMAL_ZERO)?;
    }
    Ok(())
}

/// The thermostat's packet, every value synthetic. Each key maps to research 16: the skin reference `T_s_ref` (NS-046),
/// the mean `M` of the set point's target (NS-047, with the sudomotor command's threshold fixed by convention), the
/// clock's harmonic terms `a_1` (NS-048), `b_1` (NS-049), `a_2` (NS-050) and `b_2` (NS-051), sleep's step `d` (NS-052)
/// and the set point's speed `k_set` (NS-053), each command's core width `D_c`, skin width `D_s` and threshold `theta`
/// (sudomotor NS-037 to NS-039, constrictor NS-040 to NS-042, shiver NS-043 to NS-045), the commands' smoothing width
/// (NS-055) and the shiver drive's (NS-056). Model defaults with no row: the shiver drive's cap of one, and each
/// junction's sudomotor, sympathetic and constrictor shares, set with the junctions'.
fn thermostat(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    set::<Reference<Temperature>>(packet, "ns.skin-reference", body, SKIN_REFERENCE)?;
    set::<Temperature>(packet, "ns.thermostat-target", body, CORE_REFERENCE)?;
    for (key, value) in [
        ("ns.target-day-cosine", -0.3),
        ("ns.target-day-sine", -0.4),
        ("ns.target-half-day-cosine", 0.05),
        ("ns.target-half-day-sine", 0.02),
        ("ns.target-sleep-step", -0.5),
    ] {
        set::<Temperature>(packet, key, body, value)?;
    }
    set::<Rate<Dimensionless>>(packet, "ns.thermostat-speed", body, 1e-4)?;
    for ((core_key, core), (skin_key, skin), (threshold_key, threshold)) in [
        (
            ("ns.sudomotor-core-width", 1.0),
            ("ns.sudomotor-skin-width", 10.0),
            ("ns.sudomotor-threshold", 1.0),
        ),
        (
            ("ns.constrictor-core-width", 1.0),
            ("ns.constrictor-skin-width", 4.0),
            ("ns.constrictor-threshold", -0.5),
        ),
        (
            ("ns.shiver-core-width", 1.0),
            ("ns.shiver-skin-width", 4.0),
            ("ns.shiver-threshold", -1.0),
        ),
    ] {
        set::<Deviation<Temperature>>(packet, core_key, body, core)?;
        set::<Deviation<Temperature>>(packet, skin_key, body, skin)?;
        set::<Dimensionless>(packet, threshold_key, body, threshold)?;
    }
    set::<Dimensionless>(packet, "ns.command-width", body, 0.1)?;
    set::<Dimensionless>(packet, "ns.shiver-cap", body, 1.0)?;
    set::<Dimensionless>(packet, "ns.shiver-cap-width", body, 0.1)
}

/// The skin bed's heat keys, every value synthetic. Each maps to research 16: blood's heat per volume per kelvin `c_bl`
/// (CV-082), at the body, and at the skin bed the skin arteriole's dilator gain `S_d` (CV-083) and its width `b_v`
/// against the skin's temperature (CV-084). Model defaults with no row: the skin arteriole's `ln 2` and its one.
fn skin_bed(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    type BloodHeat = Quotient<Quotient<Rate<Energy>, Temperature>, Rate<Volume>>;
    let (body, bed) = (Binding::Body, Binding::Site(site::<CapillaryBed>("skin bed")?));
    set::<BloodHeat>(packet, "cv.blood-heat", body, 1e5)?;
    set::<Dimensionless>(packet, "cv.skin-dilator-gain", bed, 9.0)?;
    set::<Deviation<Temperature>>(packet, "cv.skin-width", bed, 4.0)?;
    set::<Dimensionless>(packet, "cv.ln-two", body, core::f64::consts::LN_2)?;
    set::<Dimensionless>(packet, "cv.unit", body, 1.0)
}

/// The sweat's keys, every value synthetic. Each maps to research 16: the sweat gland's maximal rate `m_max` (MT-035)
/// and its width `b_sw` against the skin's temperature (MT-036), the width `w` of `smooth_min(E_rsw, E_max, w)`
/// (MT-029), and the concentration each salt rides at on the secreted sweat, its floor `c_0` and slope `k_c`, sodium's
/// (MT-037, MT-038) and chloride's (MT-039, MT-040). Model defaults: the sweat gland's `ln 2`, with no row, and
/// chloride's floor and slope at sodium's values, so the sweat carries no net charge, as the gut's salts carry none
/// across the body's edge and the body's charge holds to its closure.
fn sweat(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    set::<Rate<Water>>(
        packet,
        "mt.sweat-gland-maximal-rate",
        body,
        0.1 * WATER_PER_VOLUME,
    )?;
    set::<Deviation<Temperature>>(packet, "mt.sweat-width", body, 4.0)?;
    set::<Dimensionless>(packet, "mt.ln-two", body, core::f64::consts::LN_2)?;
    set::<Rate<Energy>>(packet, "mt.evaporation-width", body, 1e3)?;
    set::<Quotient<Sodium, Water>>(
        packet,
        "mt.sweat-sodium-floor",
        body,
        SWEAT_FLOOR / WATER_PER_VOLUME,
    )?;
    set::<Quotient<Sodium, Water>>(
        packet,
        "mt.sweat-sodium-slope",
        body,
        SWEAT_SLOPE / WATER_PER_VOLUME,
    )?;
    set::<Quotient<Chloride, Water>>(
        packet,
        "mt.sweat-chloride-floor",
        body,
        SWEAT_FLOOR / WATER_PER_VOLUME,
    )?;
    set::<Quotient<Chloride, Water>>(
        packet,
        "mt.sweat-chloride-slope",
        body,
        SWEAT_SLOPE / WATER_PER_VOLUME,
    )
}

/// The gut's values, each synthetic with no cited source.
fn gut(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    type Lag = Quotient<Dimensionless, Rate<Dimensionless>>;
    let body = Binding::Body;
    for key in [
        "gi.reflection-sodium",
        "gi.reflection-potassium",
        "gi.reflection-chloride",
        "gi.reflection-glucose",
        "gi.reflection-amino-acids",
        "gi.reflection-diet-base",
        "gi.reflection-calcium",
        "gi.reflection-phosphate",
        "gi.reflection-magnesium",
        "gi.drag-sodium",
        "gi.drag-potassium",
    ] {
        set::<Dimensionless>(packet, key, body, 0.5)?;
    }
    for key in [
        "gi.unabsorbed-water",
        "gi.unabsorbed-sodium",
        "gi.unabsorbed-potassium",
    ] {
        set::<Dimensionless>(packet, key, body, 0.05)?;
    }
    set::<Quotient<Rate<Water>, Concentration<Osmoles>>>(
        packet,
        "gi.filtration",
        body,
        1e-2 * WATER_PER_VOLUME,
    )?;
    set::<Water>(packet, "gi.reference-water", body, 100.0 * WATER_PER_VOLUME)?;
    set::<Rate<Sodium>>(packet, "gi.sodium-carrier-most", body, 2.0)?;
    set::<Quotient<Sodium, Water>>(packet, "gi.sodium-carrier-half", body, 50.0 / WATER_PER_VOLUME)?;
    set::<Quotient<Sodium, Glucose>>(packet, "gi.sodium-per-glucose", body, 2.0)?;
    set::<Rate<Water>>(packet, "gi.chloride-clearance", body, 0.02 * WATER_PER_VOLUME)?;
    set::<Quotient<Chloride, Water>>(packet, "gi.chloride-half", body, 0.01 / WATER_PER_VOLUME)?;
    set::<Rate<Water>>(packet, "gi.drag-width", body, 1e-4 * WATER_PER_VOLUME)?;
    set::<Rate<Glucose>>(packet, "gi.glucose-carrier-most", body, 1.0)?;
    set::<Quotient<Glucose, Water>>(packet, "gi.glucose-carrier-half", body, 1.0 / WATER_PER_VOLUME)?;
    set::<Quotient<Sodium, Water>>(
        packet,
        "gi.glucose-carrier-sodium-half",
        body,
        0.01 / WATER_PER_VOLUME,
    )?;
    set::<Rate<AminoAcids>>(packet, "gi.amino-acid-carrier-most", body, 1.0)?;
    set::<Quotient<AminoAcids, Water>>(packet, "gi.amino-acid-carrier-half", body, 1.0 / WATER_PER_VOLUME)?;
    set::<Rate<Dimensionless>>(packet, "gi.chyle-rate", body, 1e-3)?;
    set::<Rate<Dimensionless>>(packet, "gi.deferred-absorption", body, 1e-3)?;
    set::<Quotient<Lag, Volume>>(packet, "gi.emptying-a", body, 10.0)?;
    set::<Quotient<Lag, Volume>>(packet, "gi.emptying-b", body, 9.0)?;
    set::<Dimensionless>(packet, "gi.emptying-half", body, 0.5)?;
    set::<Volume>(packet, "gi.emptying-volume", body, 25.0)?;
    set::<Quotient<Energy, Volume>>(packet, "gi.emptying-density", body, 1e5)?;
    set::<Quotient<Energy, Glucose>>(packet, "gi.energy-glucose", body, 1e5)?;
    set::<Quotient<Energy, Triglyceride>>(packet, "gi.energy-triglyceride", body, 1e6)?;
    set::<Quotient<Energy, AminoAcids>>(packet, "gi.energy-amino-acids", body, 1e5)
}

/// The liver's values, the wall's urea crossing at its bed and the kidney's urea reclaim, each synthetic with no cited
/// source. The two held effects are insulin's and glucagon's until body ticket 15 reads them. The oxygen half-point
/// sits far below the liver cells' oxygen at rest, so the share it sets is within one part in a hundred of one there
/// and falls to zero only as the cells' oxygen does. The tubule passes on all the urea that reaches it, and the
/// collecting duct, whose flow is the urine's, holds research 13's share.
fn liver(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    for (key, value) in [
        ("hp.glucose-crossing", 12.0),
        ("hp.lactate-crossing", 10.0),
        ("hp.glycerol-crossing", 8.0),
        ("hp.amino-acid-crossing", 9.0),
        ("hp.glycogen-made-clearance", 0.02),
        ("hp.amino-acid-clearance", 0.05),
    ] {
        set::<Rate<Water>>(packet, key, body, value * WATER_PER_VOLUME)?;
    }
    for (key, value) in [
        ("hp.insulin-effect-held", 0.5),
        ("hp.glucagon-effect-held", 0.25),
        ("hp.glycogen-width", 0.01),
        ("hp.breakdown-insulin-gain", 0.4),
        ("hp.breakdown-glucagon-gain", 1.5),
        ("hp.lactate-glucagon-gain", 0.8),
        ("hp.glycerol-glucagon-gain", 1.2),
    ] {
        set::<Dimensionless>(packet, key, body, value)?;
    }
    set::<Quotient<Oxygen, Water>>(
        packet,
        "hp.oxygen-half",
        body,
        LIVER_OXYGEN_HALF / WATER_PER_VOLUME,
    )?;
    set::<Glycogen>(packet, "hp.glycogen-most", body, 1_000.0)?;
    set::<Rate<Glycogen>>(packet, "hp.glycogen-breakdown-most", body, 0.04)?;
    set::<Glycogen>(packet, "hp.glycogen-breakdown-half", body, 100.0)?;
    type Made<X> = Quotient<Rate<Glucose>, Quotient<X, Water>>;
    set::<Made<Lactate>>(packet, "hp.glucose-from-lactate", body, 0.01 * WATER_PER_VOLUME)?;
    set::<Made<Glycerol>>(packet, "hp.glucose-from-glycerol", body, 0.015 * WATER_PER_VOLUME)?;

    let liver = Binding::Site(site::<CapillaryBed>("liver bed")?);
    set::<Rate<Water>>(packet, "fl.urea-crossing", liver, 7.0 * WATER_PER_VOLUME)?;
    let peritubular = site::<CapillaryBed>("peritubular bed")?;
    for (from, most, limit) in [("renal tubule", 1.0, 1e-4), ("collecting duct", 0.6, 0.02)] {
        let at = edge(site::<VesselSegment>(from)?, peritubular);
        set::<Dimensionless>(packet, "rn.urea-passed-most", at, most)?;
        set::<Rate<Water>>(packet, "rn.urea-flow-limit", at, limit * WATER_PER_VOLUME)?;
        set::<Dimensionless>(packet, "rn.urea-flow-power", at, 0.5)?;
        set::<Dimensionless>(packet, "rn.urea-width", at, 0.01)?;
    }
    Ok(())
}

fn cell_water_and_pump(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let (body, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    set::<Quotient<Rate<Water>, Concentration<Osmoles>>>(
        packet,
        "fl.cell-water-conductance",
        beds,
        CELL_WATER_CONDUCTANCE,
    )?;
    set::<Rate<Potassium>>(packet, "fl.pump-vmax", beds, PUMP_VMAX)?;
    set::<Concentration<Potassium>>(packet, "fl.pump-km", beds, PUMP_KM_K)?;
    set::<Concentration<Sodium>>(packet, "fl.pump-na-half", beds, PUMP_KM_NA)?;
    set::<Dimensionless>(packet, "fl.pump-na-per-k", body, PUMP_NA_PER_K)?;
    set::<Quotient<Energy, Potassium>>(packet, "fl.pump-energy-per-k", body, PUMP_ENERGY_PER_K)?;
    set::<Quotient<Rate<Potassium>, Concentration<Potassium>>>(packet, "fl.leak-k", beds, PUMP_LEAK_K)?;
    set::<Dimensionless>(packet, "fl.leak-na-per-k", beds, PUMP_LEAK_NA_PER_K)?;
    set::<Quotient<Sodium, Potassium>>(packet, "fl.sodium-per-potassium", body, PUMP_SODIUM_PER_POTASSIUM)?;
    set::<Quotient<Rate<Potassium>, Concentration<Charge>>>(
        packet,
        "fl.pump-charge-restore",
        body,
        PUMP_CHARGE_RESTORE,
    )
}

/// The debt's oxygen to each lactate is the lactate burn's own counts, read from the compiled body.
fn oxygen_per_lactate(
    packet: &mut ParameterPacket<SyntheticFixture>,
    body: &CompiledBody,
) -> Result<(), AdmissionError> {
    let burn = LawName {
        owner: Metabolism::CARD,
        local: "lactate burn",
    };
    let column = (body.columns().iter()).find(|column| column.origin() == burn);
    let count = |species| {
        (column.into_iter().flat_map(|column| column.terms()))
            .filter(|(row, _)| {
                matches!(body.rows()[row.index()].kind(), RowKind::Amount { species: of, .. } if of == species)
            })
            .map(|&(_, count)| count as f64)
            .sum::<f64>()
    };
    let beds = Binding::Class(Class::CapillaryBed);
    let per = count(Species::Oxygen) / count(Species::Lactate);
    set::<Quotient<Oxygen, Lactate>>(packet, "mt.oxygen-per-lactate", beds, per)
}

fn burn(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let (body, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    set::<Dimensionless>(packet, "mt.glucose-share", beds, GLUCOSE_SHARE)?;
    set::<Dimensionless>(packet, "mt.oxygen-rate-width-share", beds, WIDTH_SHARE_OF_DEMAND)?;
    set::<Rate<Dimensionless>>(packet, "mt.bed-heat-speed", beds, BED_HEAT_SPEED)?;
    set::<Rate<Dimensionless>>(packet, "mt.feed-speed", body, FEED_SPEED)?;
    set::<Glucose>(packet, "mt.cell-glucose-set", body, GLUCOSE_SET)?;
    set::<FattyAcids>(packet, "mt.cell-fatty-acid-set", body, FAT_SET)?;
    set::<Quotient<Glucose, Oxygen>>(
        packet,
        "mt.glucose-per-oxygen-short",
        beds,
        GLUCOSE_PER_OXYGEN_SHORT,
    )?;
    set::<Rate<Dimensionless>>(packet, "mt.lactate-burn-speed", beds, LACTATE_BURN_SPEED)?;
    set::<Pressure>(
        packet,
        "mt.lactate-burn-half-pressure",
        beds,
        LACTATE_HALF_PRESSURE,
    )
}

fn carbon_dioxide(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    type Solubility = Quotient<Concentration<CarbonDioxide>, Pressure>;
    set::<Solubility>(
        packet,
        "bc.carbon-dioxide-solubility",
        body,
        CARBON_DIOXIDE_SOLUBILITY,
    )?;
    set::<Solubility>(
        packet,
        "mt.tissue-carbon-dioxide-solubility",
        body,
        CARBON_DIOXIDE_SOLUBILITY,
    )?;
    set::<Concentration<Charge>>(packet, "bc.strong-ion-offset", body, STRONG_ION_OFFSET)?;
    type PerCharge = Quotient<Concentration<CarbonDioxide>, Concentration<Charge>>;
    set::<PerCharge>(packet, "bc.bicarbonate-per-charge", body, 1.0)?;
    set::<Concentration<Albumin>>(packet, "bc.plasma-albumin", body, ALBUMIN.concentration)?;
    set::<Concentration<Phosphate>>(packet, "bc.plasma-phosphate", body, PHOSPHATE.concentration)?;
    type PerAcid<Q> = Quotient<Concentration<Charge>, Concentration<Q>>;
    set::<PerAcid<Albumin>>(packet, "bc.albumin-slope", body, ALBUMIN.slope)?;
    set::<PerAcid<Albumin>>(packet, "bc.albumin-offset", body, ALBUMIN.offset)?;
    set::<PerAcid<Phosphate>>(packet, "bc.phosphate-slope", body, PHOSPHATE.slope)?;
    set::<PerAcid<Phosphate>>(packet, "bc.phosphate-offset", body, PHOSPHATE.offset)?;
    set::<PerAcid<Hemoglobin>>(packet, "bc.hemoglobin-slope", body, HEMOGLOBIN_CHARGE.0)?;
    set::<PerAcid<Hemoglobin>>(packet, "bc.hemoglobin-offset", body, HEMOGLOBIN_CHARGE.1)?;
    type Sites = Quotient<Concentration<CarbonDioxide>, Concentration<Hemoglobin>>;
    set::<Sites>(packet, "bc.carbamino-sites", body, CARBAMINO.sites)?;
    set::<Concentration<CarbonDioxide>>(packet, "bc.carbamino-half", body, CARBAMINO.half)?;
    set::<Concentration<CarbonDioxide>>(packet, "bc.carbamino-half-rise", body, CARBAMINO.half_rise)
}

/// The body's own bounds for energy, for the elements its reactions join and for each species that moves on it, each
/// as (the drift over any ten seconds, the edge rate between breath edges, the rate of a window between edges that
/// opens before the settling time). As on the slice (solver contract, section 7), each is fixture data that stands in
/// for 1.96 times a within-subject variation, a synthetic target that scores a solver and judges no body. The body's
/// measured day (ticket 24) replaces it, and a reviewed packet's bound comes only from the healthy-range set (record
/// 0004).
///
/// Each is sized on the suite's reference run, the sleeping branch of `body_run`: the body admitted, asleep from 30 s
/// after the anchor, awake again from 150 s, to 300 s. A drift bound is twice the larger of the worst ten-second change
/// and the most one breath moves the quantity, an edge rate twice the worst rate of a window between edges that opens
/// from the settling time on, a settling rate twice the worst of one that opens before it, and the widest stretch twice
/// the widest gap between edges, each rounded up to one significant figure. The onset is pinned at 30 s because the
/// figures are taken there, inside the admission's own fall of energy, which puts energy's above a settled onset's, so
/// moving the onset moves them. The salts' excess grows to the run's end, so a longer run leaves their bounds (body
/// ticket 17). Their figures carry the sweat's salts, which follow the skin as evaporation's forcing leaves the mean
/// that admission holds it at, and vasopressin's drift and settling rate carry the sweat, whose water the run that
/// lowers the gland's maximal rate does not part from its heat (body ticket 12).
/// Energy's figures are sized by native-contract 85's rule from the reference run, which includes the airway's latent
/// heat (body ticket 12), and are sized again when body tickets 13 to 17 land. With cell water connected across all
/// beds, hydrogen is unified into one body-wide `Element::Hydrogen` combination alongside body water (sized from the
/// 300 s reference run), and water's oxygen atom enters `Element::Oxygen`; only static cavities remain in
/// `Book::Of(Species::Water)`. Nitrogen keeps the slice's
/// bound for an element, since the body's own intake carries no amino acids and the reference run moves none to size
/// one on. Oxygen and carbon dioxide as species keep only held pools that never move, so the slice's bound for an
/// unmoved species holds them.
const ELEMENT_BOUNDS: [(Element, f64, f64, f64); 3] = [
    (Element::Carbon, 6e2, 3e1, 8.0),
    (Element::Hydrogen, 8e3, 8e2, 5e2),
    (Element::Oxygen, 2e4, 4e2, 3e2),
];
const SPECIES_BOUNDS: [(Species, f64, f64, f64); 11] = [
    (Species::Energy, 2e6, 2e5, 9e4),
    (Species::Water, 8e-2, 7e-3, 5e-3),
    (Species::Sodium, 4e-3, 4e-4, 5e-5),
    (Species::Chloride, 5e-3, 5e-4, 5e-5),
    (Species::Potassium, 6e-4, 6e-5, 2e-6),
    (Species::Vasopressin, 2e-1, 1e-2, 3e-3),
    (Species::Renin, 2e-3, 9e-5, 2e-4),
    (Species::AngiotensinII, 2e-2, 9e-4, 5e-4),
    (Species::Aldosterone, 4e-4, 3e-5, 5e-6),
    (Species::NatriureticPeptide, 3e-1, 2e-2, 2e-2),
    (Species::NitrogenGas, 2e4, 2e1, 5.0),
];
const SETTLING_TIME: u64 = 20 * SECOND;
const EDGE_WINDOW: NonZeroU64 = NonZeroU64::MIN.saturating_add(10 * SECOND - 1);
const WIDEST_STRETCH: u64 = 20 * SECOND;

struct BodyDrifts;
impl BodyDrifts {
    fn of_species(species: Species) -> Option<(f64, f64, f64)> {
        let named = SPECIES_BOUNDS.iter().find(|(named, ..)| *named == species);
        named.map(|&(_, drift, settled, settling)| {
            if species == Species::Water {
                (
                    drift * WATER_PER_VOLUME,
                    settled * WATER_PER_VOLUME,
                    settling * WATER_PER_VOLUME,
                )
            } else {
                (drift, settled, settling)
            }
        })
    }
    fn of_element(element: Element, _at: &[SiteId]) -> Option<(f64, f64, f64)> {
        let named = ELEMENT_BOUNDS.iter().find(|(named, ..)| *named == element);
        named.map(|&(_, drift, settled, settling)| (drift, settled, settling))
    }
    fn rates<U>(bounds: Option<(f64, f64, f64)>) -> Result<Option<[Measure<Rate<U>>; 2]>, AdmissionError> {
        let rates =
            bounds.map(|(_, settled, settling)| Ok([Measure::new(settled)?, Measure::new(settling)?]));
        rates.transpose()
    }
}
impl DriftTable for BodyDrifts {
    fn names(&self, species: Species) -> bool {
        Self::of_species(species).is_some()
    }
    fn drift<Q: Substance>(&self) -> Result<Measure<Q>, AdmissionError> {
        Measure::new(Self::of_species(Q::SPECIES).map_or(f64::NAN, |(drift, ..)| drift))
    }
    fn element(&self, element: Element, at: &[SiteId]) -> Result<Option<Measure<Atoms>>, AdmissionError> {
        (Self::of_element(element, at))
            .map(|(drift, ..)| Measure::new(drift))
            .transpose()
    }
    fn edges(&self) -> Option<EdgeWindows> {
        let phase = LawName {
            owner: Nervous::CARD,
            local: "breath phase",
        };
        Some(EdgeWindows::new(
            phase.into(),
            SETTLING_TIME,
            EDGE_WINDOW,
            WIDEST_STRETCH,
        ))
    }
    fn rate<Q: Substance>(&self) -> Result<Option<[Measure<Rate<Q>>; 2]>, AdmissionError> {
        Self::rates(Self::of_species(Q::SPECIES))
    }
    fn element_rate(
        &self,
        element: Element,
        at: &[SiteId],
    ) -> Result<Option<[Measure<Rate<Atoms>>; 2]>, AdmissionError> {
        Self::rates(Self::of_element(element, at))
    }
}

pub fn body_certificate(
    body: &CompiledBody,
    windows: SlidingWindows,
) -> Result<CertificatePolicy, AdmissionError> {
    crate::certificate_with(body, windows, &BodyDrifts)
}

fn respiratory(
    packet: &mut ParameterPacket<SyntheticFixture>,
    breath_rate: f64,
    breath_starts: bool,
) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    for (key, value) in [
        ("rs.oxygen-inspired", 0.21),
        ("rs.carbon-dioxide-inspired", 0.0004),
    ] {
        set::<Dimensionless>(packet, key, body, value)?;
    }
    set::<Pressure>(packet, "rs.room-pressure", body, 700.0)?;
    set::<Pressure>(packet, "rs.water-vapour-pressure", body, 50.0)?;
    set::<Pressure>(packet, "rs.head-width", body, HEAD_WIDTH)?;
    set::<Elastance>(packet, "rs.lung-elastance", body, LUNG_ELASTANCE)?;
    set::<Elastance>(packet, "rs.wall-elastance", body, WALL_ELASTANCE)?;
    set::<Volume>(packet, "rs.lung-rest-volume", body, 38_250.0)?;
    set::<Volume>(packet, "rs.wall-rest-volume", body, BODY_RHYTHM.wall_rest())?;
    set::<Elastance>(packet, "rs.dead-space-elastance", body, DEAD_SPACE_ELASTANCE)?;
    set::<Volume>(packet, "rs.dead-space-volume", body, DEAD_SPACE)?;
    set::<Quotient<Volume, Oxygen>>(packet, "rs.oxygen-volume", body, 1.0)?;
    set::<Quotient<Volume, CarbonDioxide>>(packet, "rs.carbon-dioxide-volume", body, 1.0)?;
    set::<Quotient<Volume, NitrogenGas>>(packet, "rs.nitrogen-volume", body, 1.0)?;
    set::<Conductance<Volume>>(packet, "rs.airway-conductance", body, AIRWAY_CONDUCTANCE)?;
    set::<Rate<Volume>>(packet, "rs.airway-mixing", body, MIXING)?;
    set::<Quotient<Volume, Water>>(packet, "rs.water-volume", body, 24_000.0 / WATER_PER_VOLUME)?;
    set::<Rate<Volume>>(packet, "rs.alveolar-ventilation", body, alveolar_ventilation())?;
    set::<Rate<Dimensionless>>(packet, "rs.lining-speed", body, LINING_SPEED)?;
    for (key, value) in [
        ("ns.breath-rate", breath_rate),
        ("ns.drive-rise", BODY_RHYTHM.rise),
        ("ns.drive-fall", BODY_RHYTHM.fall),
        ("ns.rest-speed", 1.0),
        ("ns.share-fall", 1.0),
        ("ns.breath-start", 1_000.0),
    ] {
        let value = if key == "ns.breath-start" && !breath_starts {
            0.0
        } else {
            value
        };
        set::<Rate<Dimensionless>>(packet, key, body, value)?;
    }
    for (key, value) in [
        ("ns.inspiration-length", BODY_RHYTHM.inspiration),
        ("ns.expiration-length", BODY_RHYTHM.expiration),
        ("ns.drive-peak", BODY_RHYTHM.peak),
        ("ns.rest-drive", BODY_RHYTHM.mean_drive()),
        ("ns.rest-share", 1.0),
        ("ns.breath-split-bend", BREATH_SPLIT_BEND),
        ("ns.breath-split-intercept", BREATH_SPLIT_INTERCEPT),
        ("ns.breath-split-width", BREATH_SPLIT_WIDTH),
    ] {
        set::<Dimensionless>(packet, key, body, value)?;
    }
    set::<Pressure>(packet, "ms.pump-pressure", body, BODY_RHYTHM.pump())?;
    set::<Rate<Energy>>(packet, "rs.work-mean", body, BODY_RHYTHM.work())?;
    set::<Rate<Dimensionless>>(packet, "rs.work-speed", body, BREATH_WORK_SPEED)?;
    set::<Volume>(packet, "rs.wall-rest-rise", body, 10_000.0)?;
    set::<Length>(packet, "rs.trunk-length", body, CAROTID_ABOVE_ARTERIES)?;
    chemoreflex(packet)
}

/// Research 11's chemoreflex at relative gains 2 (central) and 1 (peripheral), each raised by 1 / 0.778, alveolar
/// ventilation's sensitivity to the breath's rate. Each width is what a unit relative change in arterial carbon dioxide
/// moves its sensor by at the packet's arterial guess, so a gain is the scale's move for that change. Research 22.
const CENTRAL_GAIN: f64 = 2.0 / 0.778;
const PERIPHERAL_GAIN: f64 = 1.0 / 0.778;
const PERIPHERAL_OFFSET: f64 = 20.0;
const PERIPHERAL_SMOOTHING: f64 = 0.5;
/// Research 23's ranges form splits the drive scale into a rate factor and a depth factor. Its bend is the depth
/// factor at which the rate starts to rise, a model default: Clark and von Euler 1972 report a tidal volume of
/// typically 1.5 to 2 times its resting value there (p. 267).
const BREATH_SPLIT_BEND: f64 = 1.5;
/// The ranges form's intercept over the resting tidal volume, a model default: Clark and von Euler 1972 report 0 to
/// 0.5 L (p. 280). At zero each factor rises as a square root above the bend.
const BREATH_SPLIT_INTERCEPT: f64 = 0.0;
/// The width of the rate factor's smooth maximum, a model default with no source. Research 23 gives about 6.7e-9 as
/// the widest at which both factors are exactly one at a drive scale of one.
const BREATH_SPLIT_WIDTH: f64 = 6.7e-9;
/// Sleep takes the wake drive from the scale's rest and lowers each gain by the gain's fall. Research 22.
const WAKE_DRIVE: f64 = 0.15;
const SLEEP_GAIN_FALL: f64 = 0.4;

fn chemoreflex(packet: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let body = Binding::Body;
    let arterial = blood("systemic arteries");
    set::<Deviation<Dimensionless>>(packet, "ns.central-width", body, core::f64::consts::LOG10_E)?;
    let width = (1.0 - arterial.saturation) * arterial.carbon_dioxide_pressure;
    set::<Deviation<Pressure>>(packet, "ns.peripheral-width", body, width)?;
    set::<Pressure>(packet, "ns.peripheral-offset", body, PERIPHERAL_OFFSET)?;
    set::<Pressure>(packet, "ns.peripheral-smoothing", body, PERIPHERAL_SMOOTHING)?;
    set::<Rate<Dimensionless>>(packet, "ns.chemo-set-point-speed", body, 1e-6)?;
    set::<Dimensionless>(packet, "ns.wake-drive", body, WAKE_DRIVE)?;
    set::<Dimensionless>(packet, "ns.sleep-gain-fall", body, SLEEP_GAIN_FALL)?;
    set::<Dimensionless>(packet, "ns.unit", body, 1.0)?;
    set::<Dimensionless>(packet, "ns.drive-scale-rest", body, 1.0)
}

fn peripheral_guess() -> f64 {
    let arterial = blood("systemic arteries");
    let above = arterial.carbon_dioxide_pressure - PERIPHERAL_OFFSET;
    (1.0 - arterial.saturation) * smooth_max(above, 0.0, PERIPHERAL_SMOOTHING)
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

/// The pleural pressure at rest that `WALL_REST` is stated at, the design pressure of the enclosure around the lung's
/// and the heart's beds. No packet value sets it: the lung's and the wall's rest volumes and elastances give it, and
/// `the_chest_rests_at_the_pressure_its_beds_lymph_thresholds_are_stated_over` holds it to them. The chest beds'
/// thresholds do not follow a changed design: that test refuses one until its author restates them.
const PLEURAL_REST: f64 = -3.0;
/// The abdomen's held pressure, the enclosure around the gut's and the liver's beds.
const ABDOMINAL_PRESSURE: f64 = 4.0;
/// The tissue pressure, enclosure included, at which lymph opens, as the law read it before it read its enclosure's.
const LYMPH_OPENING: f64 = -2.0;
const LUNG_ELASTANCE: f64 = 1.6e-4;
const WALL_ELASTANCE: f64 = 1.6e-4;
/// The chest wall's relaxed volume with the drive at zero, at which the lung rests at 57,000 and the pleural space at
/// -3.0, the values the circulation's packet is stated at.
const WALL_REST: f64 = 75_750.0;
const MIXING: f64 = 3_240.0;
/// How fast the lining draws the alveolar gas toward its vapour limit: a model default with no source.
const LINING_SPEED: f64 = 10.0;
const DEAD_SPACE: f64 = 3_400.0;
const DEAD_SPACE_ELASTANCE: f64 = 6.4e-4;
const AIRWAY_CONDUCTANCE: f64 = 15_600.0;
const HEAD_WIDTH: f64 = 0.01;
const CAROTID_ABOVE_ARTERIES: f64 = 0.2;

struct BreathRhythm {
    rate: f64,
    inspiration: f64,
    expiration: f64,
    rise: f64,
    fall: f64,
    peak: f64,
}

/// The body packet's breath: its rate, inspiration's and expiration's phase lengths, the pump drive's rise and fall
/// speeds and its peak, and the rest drive the packet states by closed form.
pub struct BodyBreath {
    pub rate: Measure<Rate<Dimensionless>>,
    pub inspiration: Measure<Dimensionless>,
    pub expiration: Measure<Dimensionless>,
    pub rise: Measure<Rate<Dimensionless>>,
    pub fall: Measure<Rate<Dimensionless>>,
    pub peak: Measure<Dimensionless>,
    pub rest_drive: Measure<Dimensionless>,
    pub mixing: Measure<Rate<Volume>>,
    pub alveolar_ventilation: Measure<Rate<Volume>>,
    /// `PImax`, fitted through the pump junction's kinetics.
    pub pump_pressure: Measure<Pressure>,
    /// The pump's force at rest: `PImax` times the junction's steady effect at the rest drive.
    pub rest_force: Measure<Pressure>,
    /// `PLEURAL_REST`, which the chest beds' lymph thresholds are stated over.
    pub pleural_rest: Measure<Pressure>,
}

pub fn body_breath() -> Result<BodyBreath, AdmissionError> {
    let rhythm = &BODY_RHYTHM;
    Ok(BodyBreath {
        rate: Measure::new(rhythm.rate)?,
        inspiration: Measure::new(rhythm.inspiration)?,
        expiration: Measure::new(rhythm.expiration)?,
        rise: Measure::new(rhythm.rise)?,
        fall: Measure::new(rhythm.fall)?,
        peak: Measure::new(rhythm.peak)?,
        rest_drive: Measure::new(rhythm.mean_drive())?,
        mixing: Measure::new(MIXING)?,
        alveolar_ventilation: Measure::new(alveolar_ventilation())?,
        pump_pressure: Measure::new(rhythm.pump())?,
        rest_force: Measure::new(rhythm.rest_force())?,
        pleural_rest: Measure::new(PLEURAL_REST)?,
    })
}

/// The breath's alveolar ventilation, which the lining reads: two mixed exchanges in series ventilate the alveolar
/// unit at half the mixing exchange.
fn alveolar_ventilation() -> f64 {
    MIXING / 2.0
}

const BODY_RHYTHM: BreathRhythm = BreathRhythm {
    rate: 0.2,
    inspiration: 0.4,
    expiration: 0.6,
    rise: 1.5,
    fall: 2.0,
    peak: 1.0,
};

impl BreathRhythm {
    /// The drive at inspiration's start and end once breaths repeat: `a1 = peak (1 - e_i) + a0 e_i` and `a0 = a1 e_e`,
    /// with `e_i` and `e_e` the rise's and the fall's decay over inspiration and expiration.
    fn ends(&self) -> (f64, f64, f64, f64) {
        let (inspiring, expiring) = (self.inspiration / self.rate, self.expiration / self.rate);
        let (e_i, e_e) = (exp(-self.rise * inspiring), exp(-self.fall * expiring));
        let end = self.peak * (1.0 - e_i) / (1.0 - e_i * e_e);
        (end * e_e, end, inspiring, expiring)
    }
    fn mean_drive(&self) -> f64 {
        let (start, end, inspiring, expiring) = self.ends();
        let rising =
            self.peak * inspiring + (start - self.peak) * (1.0 - exp(-self.rise * inspiring)) / self.rise;
        let falling = end * (1.0 - exp(-self.fall * expiring)) / self.fall;
        (rising + falling) * self.rate
    }
    /// The breath's tidal volume that ventilates the alveolar unit as the breath at rest does, where each exchange is
    /// the mixing exchange `M` plus `G w / 2`, the bulk flow the smoothed head carries each way at zero head. Two such
    /// exchanges in series put the alveolar unit at `2 P / X` for `X = M + G w / 2`, and a breath of volume `V_T`
    /// through a mixed dead space `V_D` at `P T / (V_T - V_D tanh(V_T / 2 V_D))` while the alveolar gas holds through
    /// the breath, so `V_T` solves `V_T - V_D tanh(V_T / 2 V_D) = X T / 2` by Newton's method.
    fn tidal(&self) -> f64 {
        let goal = (MIXING + AIRWAY_CONDUCTANCE * HEAD_WIDTH / 2.0) / (2.0 * self.rate);
        let mut tidal = goal + DEAD_SPACE;
        for _ in 0..50 {
            let decay = exp(-tidal / DEAD_SPACE);
            let tanh = (1.0 - decay) / (1.0 + decay);
            let slope = 1.0 - (1.0 - tanh * tanh) / 2.0;
            tidal -= (tidal - DEAD_SPACE * tanh - goal) / slope;
        }
        tidal
    }
    /// `PImax`, so that the alveolar unit's volume swings by the tidal volume over a breath once breaths repeat. The
    /// mechanics are linear in the pump's pressure, so that swing is `PImax` times the swing at a pressure of one.
    fn pump(&self) -> f64 {
        let Stepped { x_least, x_most, .. } = self.stepped();
        self.tidal() / (x_most - x_least)
    }
    fn rest_force(&self) -> f64 {
        self.pump() * PUMP.effect(self.mean_drive())
    }
    /// The pump's mean work, its pressure times the breath's inflow at the room's side, on the mechanics the airway
    /// builds: the alveolar unit fills at `G (P_mus - (E_L + E_W) x)` for its volume `x` above the static rest, and
    /// the room refills the dead space at `G E_D y` for the shortfall `y` that filling leaves there. The mechanics are
    /// linear in the pump's pressure, so the work at `PImax` is its square times the work at a pressure of one.
    fn work(&self) -> f64 {
        let pump = self.pump();
        pump * pump * self.stepped().work
    }
    /// Twenty breaths of the drive, the pump junction and the mechanics at a pressure of one a unit of effect, stepped
    /// implicitly at 0.1 ms, so the last breath is periodic. Each volume settles within a breath's tenth and the
    /// junction within a tenth of a second. The airway's resistance adds its work to the elastic
    /// `(P_1^2 - P_0^2) / 2 (E_L + E_W)` a breath, about a third more here.
    fn stepped(&self) -> Stepped {
        const STEP: f64 = 1e-4;
        const BREATHS: usize = 20;
        let elastance = LUNG_ELASTANCE + WALL_ELASTANCE;
        let (_, _, inspiring, expiring) = self.ends();
        let steps = [inspiring, expiring].map(|length| {
            let mut count = 0_u32;
            while f64::from(count) * STEP < length {
                count += 1;
            }
            count
        });
        let (rise, fall) = (exp(-self.rise * STEP), exp(-self.fall * STEP));
        let mut drive = self.mean_drive();
        let mut junction = PUMP.steady(drive);
        let (mut x, mut y) = (0.0, 0.0);
        let mut last = Stepped {
            x_least: f64::INFINITY,
            x_most: f64::NEG_INFINITY,
            work: 0.0,
        };
        for breath in 1..=BREATHS {
            for (phase, count) in steps.into_iter().enumerate() {
                for _ in 0..count {
                    drive = if phase == 0 {
                        self.peak + (drive - self.peak) * rise
                    } else {
                        drive * fall
                    };
                    junction = PUMP.step(junction, drive, STEP);
                    let pressure = PUMP.of_bound(junction[2]);
                    x = (x + STEP * AIRWAY_CONDUCTANCE * pressure)
                        / (1.0 + STEP * AIRWAY_CONDUCTANCE * elastance);
                    let filling = AIRWAY_CONDUCTANCE * (pressure - elastance * x);
                    y = (y + STEP * filling) / (1.0 + STEP * AIRWAY_CONDUCTANCE * DEAD_SPACE_ELASTANCE);
                    let inflow = AIRWAY_CONDUCTANCE * DEAD_SPACE_ELASTANCE * y;
                    if breath == BREATHS {
                        if x < last.x_least {
                            last.x_least = x;
                        }
                        if x > last.x_most {
                            last.x_most = x;
                        }
                        if inflow > 0.0 {
                            last.work += pressure * inflow * STEP;
                        }
                    }
                }
            }
        }
        last.work /= inspiring + expiring;
        last
    }
    /// The chest wall's relaxed volume less the pump's pull at rest over the wall's elastance, so at rest the lung's
    /// static volume and the pleural pressure are the ones the body admits at with no drive.
    fn wall_rest(&self) -> f64 {
        WALL_REST - self.rest_force() / WALL_ELASTANCE
    }
}

struct Stepped {
    x_least: f64,
    x_most: f64,
    work: f64,
}

const PUMP_JUNCTION: &str = "respiratory pump junction";

/// The respiratory pump junction's acetylcholine: release `q a V` from the vesicle by the pump drive `a`, reuptake
/// `r C` from the cleft, and binding `k_on C (R - B) - k_off B` at the receptor's `R` sites, each fast beside the
/// breath, so the effect follows the drive within about 40 ms. Its store `T = V + C + B` is the vesicle's guess.
struct PumpJunction {
    release: f64,
    reuptake: f64,
    on: f64,
    off: f64,
    sites: f64,
    efficacy: f64,
    store: f64,
}

const PUMP: PumpJunction = PumpJunction {
    release: 0.05,
    reuptake: 50.0,
    on: 10.0,
    off: 50.0,
    sites: 1.0,
    efficacy: 1.0,
    store: 100.0,
};

impl PumpJunction {
    /// Vesicle, cleft and bound at a held drive. With `C = rho V`, `rho = q a / r`, `B = R k_on C / (k_off + k_on C)`
    /// and `V + C + B = T`, the cleft solves `alpha k_on C^2 + (alpha k_off + (R - T) k_on) C - T k_off = 0` with
    /// `alpha = (1 + rho) / rho`, taken in the form that subtracts nothing.
    fn steady(&self, drive: f64) -> [f64; 3] {
        if drive <= 0.0 {
            return [self.store, 0.0, 0.0];
        }
        let rho = self.release * drive / self.reuptake;
        let alpha = (1.0 + rho) / rho;
        let (a, b, c) = (
            alpha * self.on,
            alpha * self.off + (self.sites - self.store) * self.on,
            self.store * self.off,
        );
        let cleft = 2.0 * c / (b + (b * b + 4.0 * a * c).sqrt());
        let bound = self.sites * self.on * cleft / (self.off + self.on * cleft);
        [cleft / rho, cleft, bound]
    }
    /// The receptor's effect `E = eps theta / (1 + (eps - 1) theta)` with `theta = B / R` (research 02).
    fn of_bound(&self, bound: f64) -> f64 {
        let theta = bound / self.sites;
        self.efficacy * theta / (1.0 + (self.efficacy - 1.0) * theta)
    }
    fn effect(&self, drive: f64) -> f64 {
        self.of_bound(self.steady(drive)[2])
    }
    /// One implicit step: the vesicle and the bound amount at the step's end, by a few passes that converge at this
    /// step's size, and the cleft as what the store leaves.
    fn step(&self, [vesicle, cleft, bound]: [f64; 3], drive: f64, step: f64) -> [f64; 3] {
        let (mut v, mut c, mut b) = (vesicle, cleft, bound);
        for _ in 0..6 {
            v = (vesicle + step * self.reuptake * c) / (1.0 + step * self.release * drive);
            b = (bound + step * self.on * c * self.sites) / (1.0 + step * (self.on * c + self.off));
            c = self.store - v - b;
        }
        [v, c, b]
    }
}

const FEEDBACK_MIDDLE: f64 = 0.5;
const AVP_DAY_COSINE: f64 = 0.1;
const AVP_DAY_SINE: f64 = 0.05;
const FILTRATION_DAY_COSINE: f64 = -0.05;
const FILTRATION_DAY_SINE: f64 = 0.0;
const DUCT_SODIUM_HALF: f64 = 25.0;
const DUCT_SODIUM_CAPACITY: f64 = 12.156;
const RENIN_MACULA_GAIN: f64 = 1.0;
const RENIN_ANGIOTENSIN_GAIN: f64 = 0.5;
const RECLAIM_PRESSURE_GAIN: f64 = 0.2;
const RECLAIM_ANGIOTENSIN_GAIN: f64 = 0.40;
const RECLAIM_ALDOSTERONE_GAIN: f64 = 0.41;
const RECLAIM_NATRIURETIC_PEPTIDE_GAIN: f64 = 0.45;

fn validate_volume_hormone_bounds(
    middle: f64,
    filtration_clock: (f64, f64),
    avp_clock: (f64, f64),
    renin_macula_gain: f64,
    renin_angiotensin_gain: f64,
    reclaim_pressure_gain: f64,
    reclaim_np_gain: f64,
) -> Result<(), &'static str> {
    for (ac, as_) in [filtration_clock, avp_clock] {
        if ac * ac + as_ * as_ >= 1.0 {
            return Err("clock amplitudes leave the open unit disk");
        }
    }
    if !(0.0 < middle && middle < 1.0) {
        return Err("feedback middle must lie strictly inside (0, 1)");
    }
    let other = 1.0 - middle;
    let swing = if middle >= other { middle } else { other };
    if renin_macula_gain * swing >= 1.0 {
        return Err("renin macula gain can drive renin factor non-positive");
    }
    if renin_angiotensin_gain >= 1.0 {
        return Err("renin angiotensin gain must stay strictly below 1");
    }
    if reclaim_pressure_gain * swing >= 1.0 {
        return Err("reclaim pressure gain can drive pressure factor non-positive");
    }
    if reclaim_np_gain >= 1.0 {
        return Err("reclaim natriuretic peptide gain must stay strictly below 1");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_cell_water_bounds(
    cell_water_conductance: f64,
    pump_vmax: f64,
    pump_km_k: f64,
    pump_km_na: f64,
    pump_na_per_k: f64,
    pump_energy_per_k: f64,
    pump_leak_k: f64,
    pump_leak_na_per_k: f64,
    sodium_per_potassium: f64,
    pump_charge_restore: f64,
) -> Result<(), &'static str> {
    for (name, value) in [
        ("cell water conductance", cell_water_conductance),
        ("pump vmax", pump_vmax),
        ("pump km k", pump_km_k),
        ("pump km na", pump_km_na),
        ("pump na per k", pump_na_per_k),
        ("pump energy per k", pump_energy_per_k),
        ("pump charge restore", pump_charge_restore),
    ] {
        if !(value.is_finite() && value > 0.0) {
            return Err(match name {
                "cell water conductance" => "cell water conductance must be finite and positive",
                "pump vmax" => "pump vmax must be finite and positive",
                "pump km k" => "pump potassium half-point must be finite and positive",
                "pump km na" => "pump sodium half-point must be finite and positive",
                "pump na per k" => "pump stoichiometry must be finite and positive",
                "pump energy per k" => "pump energy per potassium must be finite and positive",
                _ => "pump charge restore must be finite and positive",
            });
        }
    }
    if !(pump_leak_k.is_finite() && pump_leak_k >= 0.0) {
        return Err("pump potassium leak must be finite and nonnegative");
    }
    if !(pump_leak_na_per_k.is_finite() && pump_leak_na_per_k >= 0.0) {
        return Err("pump sodium-to-potassium leak ratio must be finite and nonnegative");
    }
    if sodium_per_potassium != 1.0 {
        return Err("sodium-per-potassium conversion must be exactly 1.0");
    }
    Ok(())
}

#[cfg(test)]
mod cell_water_packet_tests {
    use super::*;

    #[test]
    fn cell_water_constants_pass_and_nonunity_conversion_is_rejected() {
        assert!(
            validate_cell_water_bounds(
                CELL_WATER_CONDUCTANCE,
                PUMP_VMAX,
                PUMP_KM_K,
                PUMP_KM_NA,
                PUMP_NA_PER_K,
                PUMP_ENERGY_PER_K,
                PUMP_LEAK_K,
                PUMP_LEAK_NA_PER_K,
                PUMP_SODIUM_PER_POTASSIUM,
                PUMP_CHARGE_RESTORE,
            )
            .is_ok()
        );
        for bad_unit in [1.0 + f64::EPSILON, 1.5, 0.5, 0.0, f64::NAN] {
            assert!(
                validate_cell_water_bounds(
                    CELL_WATER_CONDUCTANCE,
                    PUMP_VMAX,
                    PUMP_KM_K,
                    PUMP_KM_NA,
                    PUMP_NA_PER_K,
                    PUMP_ENERGY_PER_K,
                    PUMP_LEAK_K,
                    PUMP_LEAK_NA_PER_K,
                    bad_unit,
                    PUMP_CHARGE_RESTORE,
                )
                .is_err(),
                "expected rejection for sodium_per_potassium={bad_unit:?}"
            );
        }
        assert!(
            validate_cell_water_bounds(
                0.0,
                PUMP_VMAX,
                PUMP_KM_K,
                PUMP_KM_NA,
                PUMP_NA_PER_K,
                PUMP_ENERGY_PER_K,
                PUMP_LEAK_K,
                PUMP_LEAK_NA_PER_K,
                PUMP_SODIUM_PER_POTASSIUM,
                PUMP_CHARGE_RESTORE,
            )
            .is_err()
        );
        assert!(
            validate_cell_water_bounds(
                CELL_WATER_CONDUCTANCE,
                0.0,
                PUMP_KM_K,
                PUMP_KM_NA,
                PUMP_NA_PER_K,
                PUMP_ENERGY_PER_K,
                PUMP_LEAK_K,
                PUMP_LEAK_NA_PER_K,
                PUMP_SODIUM_PER_POTASSIUM,
                PUMP_CHARGE_RESTORE,
            )
            .is_err()
        );
        assert!(
            validate_cell_water_bounds(
                CELL_WATER_CONDUCTANCE,
                PUMP_VMAX,
                PUMP_KM_K,
                PUMP_KM_NA,
                PUMP_NA_PER_K,
                PUMP_ENERGY_PER_K,
                PUMP_LEAK_K,
                PUMP_LEAK_NA_PER_K,
                PUMP_SODIUM_PER_POTASSIUM,
                0.0,
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod volume_hormone_packet_tests {
    use super::*;

    #[test]
    fn whole_body_packet_respects_safe_clock_and_pressure_gain_bounds() {
        assert_eq!(
            validate_volume_hormone_bounds(
                FEEDBACK_MIDDLE,
                (FILTRATION_DAY_COSINE, FILTRATION_DAY_SINE),
                (AVP_DAY_COSINE, AVP_DAY_SINE),
                RENIN_MACULA_GAIN,
                RENIN_ANGIOTENSIN_GAIN,
                RECLAIM_PRESSURE_GAIN,
                RECLAIM_NATRIURETIC_PEPTIDE_GAIN,
            ),
            Ok(())
        );
        const {
            assert!(RENIN_MACULA_GAIN < 2.0);
            assert!(RENIN_ANGIOTENSIN_GAIN < 1.0);
            assert!(RECLAIM_PRESSURE_GAIN < 2.0);
            assert!(RECLAIM_NATRIURETIC_PEPTIDE_GAIN < 1.0);
        }
        assert!(validate_volume_hormone_bounds(0.5, (0.0, 0.0), (0.0, 0.0), 3.0, 0.5, 0.2, 0.2).is_err());
        assert!(validate_volume_hormone_bounds(0.5, (0.0, 0.0), (0.0, 0.0), 1.0, 1.0, 0.2, 0.2).is_err());
        assert!(validate_volume_hormone_bounds(0.5, (0.0, 0.0), (0.0, 0.0), 1.0, 0.5, 2.0, 0.2).is_err());
        assert!(validate_volume_hormone_bounds(0.5, (0.0, 0.0), (0.0, 0.0), 1.0, 0.5, 0.2, 1.0).is_err());
        assert!(validate_volume_hormone_bounds(0.5, (0.75, 0.75), (0.0, 0.0), 1.0, 0.5, 0.2, 0.2).is_err());
        assert!(validate_volume_hormone_bounds(0.5, (0.0, 0.0), (0.75, 0.75), 1.0, 0.5, 0.2, 0.2).is_err());
        assert_eq!(FEEDBACK_MIDDLE, 0.5);
        assert_eq!(DUCT_SODIUM_HALF, 25.0);
        assert_eq!(DUCT_SODIUM_CAPACITY, 12.156);
    }

    #[test]
    fn reduced_arterial_pressure_load_keeps_positive_afferent_resistance_guess() {
        let body = crate::whole_body().expect("whole body compiles");
        let load = || Measure::<Dimensionless>::new(0.75).expect("valid pressure scale");
        let held = body_packet_with_hormones_held_and_arterial_load(&body, load())
            .expect("packet with hormones held builds");
        body.bind(held)
            .expect("binding succeeds at reduced arterial pressure load");
        let pressure_held = body_packet_with_hormones_and_pressure_held(&body, load())
            .expect("packet with hormones and pressure held builds");
        body.bind(pressure_held)
            .expect("binding succeeds with pressure response held at reduced load");
    }
}
