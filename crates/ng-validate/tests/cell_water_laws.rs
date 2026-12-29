//! The micromole liquid-water fixture uses `partial_volume = 1.0 / 55_508.0` mL per micromole. The contract documents
//! canonical `Water` in moles (`crates/ng-contract/src/species.rs`), where liquid water is `1_000_000.0 / 55_508.0`
//! mL/mol; this test checks volume-scaling agreement between the unit and micromole fixture conventions pending
//! contract-doc reconciliation.

use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::catalog::{PlasmaGases, Reads};
use ng_contract::*;
use ng_metabolism::{GasRoutes, bed_heat, burn, carbon_dioxide_diffusion, oxygen_diffusion};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "cell water laws fixture: synthetic";

const BONE: &str = "bone bed";
const MUSCLE: &str = "muscle bed";
const LIVER: &str = "liver bed";
const TUBULE: &str = "tubule bed";

const GLUCOSE_ENERGY: f64 = 100_000.0;
const FAT_ENERGY: f64 = 300_000.0;
const LACTATE_ENERGY: f64 = 45_000.0;
const MICROMOLES_PER_ML: f64 = 55_508.0;

const V_INT: f64 = 200.0;
const V_CELL: f64 = 400.0;

const DEFAULT_LC: f64 = 0.25;
const DEFAULT_VMAX: f64 = 8.0;
const DEFAULT_KM_K: f64 = 2.0;
const DEFAULT_KM_NA: f64 = 10.0;
const DEFAULT_R: f64 = 1.5;
const DEFAULT_E_PER_K: f64 = 5.0;
const DEFAULT_PK: f64 = 0.5;
const DEFAULT_RHO: f64 = 0.2;
const DEFAULT_UNIT_NA_PER_K: f64 = 1.0;
const DEFAULT_CHARGE_RESTORE: f64 = 10.0;

const DEFAULT_O2_PER_E: f64 = 1e-4;
const DEFAULT_BASAL_O2: f64 = 0.5;
const DEFAULT_BED_HEAT_SPEED: f64 = 0.1;
const DEFAULT_E_BED: f64 = 120.0;

const INT_SPECIES: [Species; 12] = [
    Species::Chloride,
    Species::CarbonDioxide,
    Species::Glucose,
    Species::Magnesium,
    Species::Phosphate,
    Species::Lactate,
    Species::Ketones,
    Species::DietBase,
    Species::Calcium,
    Species::AminoAcids,
    Species::FixedAcid,
    Species::Creatinine,
];

const CELL_COMMON: [Species; 8] = [
    Species::CarbonDioxide,
    Species::Glucose,
    Species::Magnesium,
    Species::Phosphate,
    Species::Lactate,
    Species::Ketones,
    Species::DietBase,
    Species::CellAnion,
];

fn origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn key(k: &'static str) -> ParameterKey {
    ParameterKey::new(k)
}

fn start_amount(
    pkt: &mut ParameterPacket<SyntheticFixture>,
    kind: RowKind,
    species: Species,
    val: f64,
) -> Result<(), AdmissionError> {
    macro_rules! go {
        ($($sp:ident),+ $(,)?) => {
            match species {
                $(Species::$sp => pkt.start(kind, Measure::<$sp>::new(val)?, NOTE),)+
                other => panic!("unexpected species {other:?}"),
            }
        };
    }
    go!(
        Water,
        Sodium,
        Potassium,
        Chloride,
        CarbonDioxide,
        Glucose,
        Magnesium,
        Phosphate,
        Lactate,
        Ketones,
        DietBase,
        Calcium,
        AminoAcids,
        FixedAcid,
        Creatinine,
        Urea,
        CellAnion,
        Ammonium,
        Oxygen,
        FattyAcids,
        Energy,
    )
}

fn amt(site: SiteId, space: Space, species: Species) -> RowKind {
    RowKind::Amount { site, space, species }
}

fn set_body<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    name: &'static str,
    value: f64,
) -> Result<(), AdmissionError> {
    packet.synthetic(key(name), Binding::Body, Measure::<U>::new(value)?, NOTE)
}

fn set_beds<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    beds: &[SiteId],
    name: &'static str,
    value: f64,
) -> Result<(), AdmissionError> {
    for &bed in beds {
        packet.synthetic(key(name), Binding::Site(bed), Measure::<U>::new(value)?, NOTE)?;
    }
    Ok(())
}

#[derive(Clone)]
struct Params {
    lc: f64,
    vmax: f64,
    km_k: f64,
    km_na: f64,
    r: f64,
    e_per_k: f64,
    pk: f64,
    rho: f64,
    unit_na_per_k: f64,
    charge_restore: f64,
    a_cell: f64,
    basal_o2: f64,
    o2_per_e: f64,
    bed_heat_speed: f64,
    v_int: f64,
    v_cell: f64,
    k_int: f64,
    k_cell: f64,
    na_int: f64,
    na_cell: f64,
    urea_int: f64,
    urea_cell: f64,
    extra_int: Vec<(Species, f64)>,
    extra_cell: Vec<(Species, f64)>,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            lc: DEFAULT_LC,
            vmax: DEFAULT_VMAX,
            km_k: DEFAULT_KM_K,
            km_na: DEFAULT_KM_NA,
            r: DEFAULT_R,
            e_per_k: DEFAULT_E_PER_K,
            pk: DEFAULT_PK,
            rho: DEFAULT_RHO,
            unit_na_per_k: DEFAULT_UNIT_NA_PER_K,
            charge_restore: DEFAULT_CHARGE_RESTORE,
            a_cell: 135.0 * V_CELL,
            basal_o2: DEFAULT_BASAL_O2,
            o2_per_e: DEFAULT_O2_PER_E,
            bed_heat_speed: DEFAULT_BED_HEAT_SPEED,
            v_int: V_INT,
            v_cell: V_CELL,
            k_int: 4.0 * V_INT,
            k_cell: 120.0 * V_CELL,
            na_int: 140.0 * V_INT,
            na_cell: 15.0 * V_CELL,
            urea_int: 0.0,
            urea_cell: 0.0,
            extra_int: Vec::new(),
            extra_cell: Vec::new(),
        }
    }
}

fn bench(partial_volume: f64) -> Result<(CompiledBody, [SiteId; 4], SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()?).id();
    let bone_s = map.site::<CapillaryBed>(BONE, origin()?);
    let muscle_s = map.site::<CapillaryBed>(MUSCLE, origin()?);
    let liver_s = map.site::<CapillaryBed>(LIVER, origin()?);
    let tubule_s = map.site::<CapillaryBed>(TUBULE, origin()?);
    map.serves(&bone_s, Tissue::Bone);
    map.serves(&muscle_s, Tissue::Muscle);
    map.serves(&liver_s, Tissue::Liver);
    map.serves(&tubule_s, Tissue::Tubule);
    let bone = bone_s.id();
    let muscle = muscle_s.id();
    let liver = liver_s.id();
    let tubule = tubule_s.id();
    let beds = [bone, muscle, liver, tubule];

    map.contain(root, vessel);
    for bed in beds {
        map.contain(root, bed);
        map.connect(Network::Vascular, vessel, bed);
        map.connect(Network::Vascular, bed, vessel);
    }

    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(partial_volume)?)?;

    schema.carry::<Sodium, CapillaryBed>(Space::Interstitium);
    schema.carry::<Potassium, CapillaryBed>(Space::Interstitium);
    schema.carry::<Chloride, CapillaryBed>(Space::Interstitium);
    schema.carry::<CarbonDioxide, CapillaryBed>(Space::Interstitium);
    schema.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    schema.carry::<Magnesium, CapillaryBed>(Space::Interstitium);
    schema.carry::<Phosphate, CapillaryBed>(Space::Interstitium);
    schema.carry::<Lactate, CapillaryBed>(Space::Interstitium);
    schema.carry::<Ketones, CapillaryBed>(Space::Interstitium);
    schema.carry::<DietBase, CapillaryBed>(Space::Interstitium);
    schema.carry::<Calcium, CapillaryBed>(Space::Interstitium);
    schema.carry::<AminoAcids, CapillaryBed>(Space::Interstitium);
    schema.carry::<FixedAcid, CapillaryBed>(Space::Interstitium);
    schema.carry::<Creatinine, CapillaryBed>(Space::Interstitium);
    schema.carry::<Urea, CapillaryBed>(Space::Interstitium);
    schema.carry::<Oxygen, CapillaryBed>(Space::Interstitium);

    schema.carry::<Sodium, CapillaryBed>(Space::Cells);
    schema.carry::<Potassium, CapillaryBed>(Space::Cells);
    schema.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
    schema.carry::<Glucose, CapillaryBed>(Space::Cells);
    schema.carry::<Magnesium, CapillaryBed>(Space::Cells);
    schema.carry::<Phosphate, CapillaryBed>(Space::Cells);
    schema.carry::<Lactate, CapillaryBed>(Space::Cells);
    schema.carry::<Ketones, CapillaryBed>(Space::Cells);
    schema.carry::<DietBase, CapillaryBed>(Space::Cells);
    schema.carry::<CellAnion, CapillaryBed>(Space::Cells);
    schema.carry::<Urea, CapillaryBed>(Space::Cells);
    schema.carry::<Oxygen, CapillaryBed>(Space::Cells);
    schema.carry::<FattyAcids, CapillaryBed>(Space::Cells);

    schema.carry::<Calcium, Beds<Bone>>(Space::Cells);
    schema.carry::<AminoAcids, Beds<Muscle>>(Space::Cells);
    schema.carry::<Creatinine, Beds<Muscle>>(Space::Cells);
    schema.carry::<AminoAcids, Beds<Liver>>(Space::Cells);
    schema.carry::<FixedAcid, Beds<Liver>>(Space::Cells);
    schema.carry::<AminoAcids, Beds<Tubule>>(Space::Cells);
    schema.carry::<Ammonium, Beds<Tubule>>(Space::Cells);

    schema.carry::<Oxygen, Blood>(Space::Plasma);
    schema.carry::<CarbonDioxide, Blood>(Space::Plasma);
    schema.carry::<Oxygen, Blood>(Space::Lumen);
    schema.carry::<CarbonDioxide, Blood>(Space::Lumen);
    schema.carry::<Energy, CapillaryBed>(Space::Thermal);
    schema.pool::<Energy>(root, Space::Thermal)?;

    schema.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
    schema.energy_content::<FattyAcids>(Measure::new(FAT_ENERGY)?)?;
    schema.energy_content::<Lactate>(Measure::new(LACTATE_ENERGY)?)?;
    schema.pay_pumps()?;

    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Reflex, SECOND)?;

        let (mut cv, cv_p) = body.cardiovascular()?.parts();
        let circ = cv_p.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), class)
        });
        cv.transfer_along(&circ, still);
        body.add(cv.finish());

        let held =
            HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), "cell water spectator pools")
                .pool::<Chloride, CapillaryBed>(Space::Interstitium)
                .pool::<Glucose, CapillaryBed>(Space::Interstitium)
                .pool::<Magnesium, CapillaryBed>(Space::Interstitium)
                .pool::<Phosphate, CapillaryBed>(Space::Interstitium)
                .pool::<Lactate, CapillaryBed>(Space::Interstitium)
                .pool::<Ketones, CapillaryBed>(Space::Interstitium)
                .pool::<DietBase, CapillaryBed>(Space::Interstitium)
                .pool::<Calcium, CapillaryBed>(Space::Interstitium)
                .pool::<AminoAcids, CapillaryBed>(Space::Interstitium)
                .pool::<FixedAcid, CapillaryBed>(Space::Interstitium)
                .pool::<Creatinine, CapillaryBed>(Space::Interstitium)
                .pool::<Urea, CapillaryBed>(Space::Interstitium)
                .pool::<Magnesium, CapillaryBed>(Space::Cells)
                .pool::<Phosphate, CapillaryBed>(Space::Cells)
                .pool::<Ketones, CapillaryBed>(Space::Cells)
                .pool::<DietBase, CapillaryBed>(Space::Cells)
                .pool::<CellAnion, CapillaryBed>(Space::Cells)
                .pool::<Urea, CapillaryBed>(Space::Cells)
                .pool::<Calcium, Beds<Bone>>(Space::Cells)
                .pool::<AminoAcids, Beds<Muscle>>(Space::Cells)
                .pool::<Creatinine, Beds<Muscle>>(Space::Cells)
                .pool::<AminoAcids, Beds<Liver>>(Space::Cells)
                .pool::<FixedAcid, Beds<Liver>>(Space::Cells)
                .pool::<AminoAcids, Beds<Tubule>>(Space::Cells)
                .pool::<Ammonium, Beds<Tubule>>(Space::Cells);
        let held = body.hold(held)?;
        let (mut bc, bc_p) = body.blood_chemistry(Some(held))?.parts();
        let outputs = bc_p.speciation(&mut bc);
        let po2_param = bc.parameter::<Pressure>(key("bc.test-po2"), Admissible::nonnegative());
        let po2_row = outputs.oxygen_partial_pressure.0;
        let po2_port = outputs.oxygen_partial_pressure.1;
        let p_o2 = bc.site_kernel(|mut k| {
            let target = k.parameter(&po2_param);
            let _ = &po2_port;
            k.finish(target, bc.every_mode(), class)
        });
        bc.define_at(&po2_row, p_o2);
        let sat_param = bc.parameter::<Dimensionless>(key("bc.test-sat"), Admissible::unit_interval());
        let sat_row = outputs.oxygen_saturation.0;
        let sat_port = outputs.oxygen_saturation.1;
        let sat = bc.site_kernel(|mut k| {
            let target = k.parameter(&sat_param);
            let _ = &sat_port;
            k.finish(target, bc.every_mode(), class)
        });
        bc.define_at(&sat_row, sat);
        let hco3_param =
            bc.parameter::<Concentration<CarbonDioxide>>(key("bc.test-hco3"), Admissible::positive());
        let hco3_row = outputs.bicarbonate.0;
        let hco3_port = outputs.bicarbonate.1;
        let hco3 = bc.site_kernel(|mut k| {
            let target = k.parameter(&hco3_param);
            let _ = &hco3_port;
            k.finish(target, bc.every_mode(), class)
        });
        bc.define_at(&hco3_row, hco3);
        let ph_param = bc.parameter::<Dimensionless>(key("bc.test-ph"), Admissible::finite());
        let ph_row = outputs.acidity.0;
        let ph_port = outputs.acidity.1;
        let ph = bc.site_kernel(|mut k| {
            let target = k.parameter(&ph_param);
            let _ = &ph_port;
            k.finish(target, bc.every_mode(), class)
        });
        bc.define_at(&ph_row, ph);
        bc.express_at(&outputs.carbon_dioxide_partial_pressure.0, |mut k| {
            let z = k.zero::<Pressure>();
            k.finish_term(z)
        });
        body.add(bc.finish());

        let (mut hp, hp_p) = body.hepatic(None)?.parts();
        let sin = hp_p.sinusoids(&mut hp);
        let sin_still = hp.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, hp.every_mode(), class)
        });
        hp.transfer_along(&sin, sin_still);
        body.add(hp.finish());

        let (mut fl, fl_p) = body.fluids()?.parts();
        ng_fluids::declare_cell_water(&mut fl, &fl_p)?;
        body.add(fl.finish());

        let (mut mt, mt_p) = body.metabolism(None)?.parts();
        let o2_r = GasRoutes::<Oxygen>::request(&mut mt, &mt_p);
        let co2_r = GasRoutes::<CarbonDioxide>::request(&mut mt, &mt_p);
        let gases: PlasmaGases<Reads<'_, Metabolism>> = mt.receive();
        let cells = oxygen_diffusion(&mut mt, &o2_r, &gases.oxygen_partial_pressure)?;
        carbon_dioxide_diffusion(&mut mt, &co2_r, &gases.carbon_dioxide_partial_pressure)?;
        burn(&mut mt, &cells, None, None, None, Some(mt_p.pump_work()))?;
        bed_heat(&mut mt, &mt_p)?;
        body.add(mt.finish());

        body.compile()
    })?;
    Ok((body, beds, root))
}

fn build_packet(
    body: &CompiledBody,
    beds: &[SiteId; 4],
    root: SiteId,
    partial_volume: f64,
    p: &Params,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut pkt = ParameterPacket::new();
    let water_scale = 1.0 / partial_volume;

    set_beds::<Quotient<Rate<Water>, Concentration<Osmoles>>>(
        &mut pkt,
        beds,
        "fl.cell-water-conductance",
        p.lc * water_scale,
    )?;
    set_beds::<Rate<Potassium>>(&mut pkt, beds, "fl.pump-vmax", p.vmax)?;
    set_beds::<Concentration<Potassium>>(&mut pkt, beds, "fl.pump-km", p.km_k)?;
    set_beds::<Concentration<Sodium>>(&mut pkt, beds, "fl.pump-na-half", p.km_na)?;
    set_body::<Dimensionless>(&mut pkt, "fl.pump-na-per-k", p.r)?;
    set_body::<Quotient<Energy, Potassium>>(&mut pkt, "fl.pump-energy-per-k", p.e_per_k)?;
    set_beds::<Quotient<Rate<Potassium>, Concentration<Potassium>>>(&mut pkt, beds, "fl.leak-k", p.pk)?;
    set_beds::<Dimensionless>(&mut pkt, beds, "fl.leak-na-per-k", p.rho)?;
    set_body::<Quotient<Sodium, Potassium>>(&mut pkt, "fl.sodium-per-potassium", p.unit_na_per_k)?;
    set_body::<Quotient<Rate<Potassium>, Concentration<Charge>>>(
        &mut pkt,
        "fl.pump-charge-restore",
        p.charge_restore,
    )?;

    set_body::<Pressure>(&mut pkt, "bc.test-po2", 40.0)?;
    set_body::<Dimensionless>(&mut pkt, "bc.test-sat", 0.9)?;
    set_body::<Concentration<CarbonDioxide>>(&mut pkt, "bc.test-hco3", 24.0)?;
    set_body::<Dimensionless>(&mut pkt, "bc.test-ph", 7.4)?;
    set_beds::<Conductance<Oxygen>>(&mut pkt, beds, "mt.wall-oxygen-conductance", 1.0)?;
    set_beds::<Conductance<Oxygen>>(&mut pkt, beds, "mt.cell-oxygen-conductance", 1.0)?;
    set_beds::<Conductance<CarbonDioxide>>(&mut pkt, beds, "mt.wall-carbon-dioxide-conductance", 1.0)?;
    set_beds::<Conductance<CarbonDioxide>>(&mut pkt, beds, "mt.cell-carbon-dioxide-conductance", 1.0)?;
    set_body::<Quotient<Concentration<Oxygen>, Pressure>>(&mut pkt, "mt.tissue-oxygen-solubility", 1.0)?;
    set_body::<Quotient<Concentration<CarbonDioxide>, Pressure>>(
        &mut pkt,
        "mt.tissue-carbon-dioxide-solubility",
        1.0,
    )?;
    set_body::<Dimensionless>(&mut pkt, "mt.interstitial-buffer-ratio", 1.0)?;
    set_body::<Dimensionless>(&mut pkt, "mt.cell-buffer-ratio", 1.0)?;
    set_beds::<Rate<Oxygen>>(&mut pkt, beds, "mt.oxygen-demand", p.basal_o2)?;
    set_beds::<Conductance<Oxygen>>(&mut pkt, beds, "mt.oxygen-reach", 10.0)?;
    set_beds::<Dimensionless>(&mut pkt, beds, "mt.oxygen-rate-width-share", 1e-4)?;
    set_beds::<Dimensionless>(&mut pkt, beds, "mt.glucose-share", 1.0)?;
    set_beds::<Rate<Dimensionless>>(&mut pkt, beds, "mt.bed-heat-speed", p.bed_heat_speed)?;
    set_body::<Quotient<Oxygen, Energy>>(&mut pkt, "mt.oxygen-per-energy", p.o2_per_e)?;
    set_beds::<Quotient<Glucose, Oxygen>>(&mut pkt, beds, "mt.glucose-per-oxygen-short", 0.0)?;
    set_beds::<Rate<Dimensionless>>(&mut pkt, beds, "mt.lactate-burn-speed", 0.0)?;
    set_beds::<Pressure>(&mut pkt, beds, "mt.lactate-burn-half-pressure", 1.0)?;
    set_beds::<Quotient<Oxygen, Lactate>>(&mut pkt, beds, "mt.oxygen-per-lactate", 3.0)?;

    let kinds: Vec<RowKind> = body.rows().iter().map(|r| r.kind()).collect();
    for kind in kinds {
        match kind {
            RowKind::Amount { site, space, species } => {
                let val = match (space, species) {
                    (Space::Interstitium, Species::Water) => p.v_int * water_scale,
                    (Space::Cells, Species::Water) => p.v_cell * water_scale,
                    (Space::Plasma, Species::Water) => 100.0 * water_scale,
                    (Space::Interstitium, Species::Potassium) => p.k_int,
                    (Space::Cells, Species::Potassium) => p.k_cell,
                    (Space::Interstitium, Species::Sodium) => p.na_int,
                    (Space::Cells, Species::Sodium) => p.na_cell,
                    (Space::Cells, Species::CellAnion) => p.a_cell,
                    (Space::Interstitium, Species::Urea) => p.urea_int,
                    (Space::Cells, Species::Urea) => p.urea_cell,
                    (Space::Plasma, Species::Oxygen) => 100.0,
                    (Space::Interstitium, Species::Oxygen) => 40.0 * p.v_int,
                    (Space::Cells, Species::Oxygen) => 40.0 * p.v_cell,
                    (Space::Cells, Species::Glucose) => 100.0,
                    (Space::Cells, Species::FattyAcids) => 100.0,
                    (Space::Thermal, Species::Energy) if site == root => 1000.0,
                    (Space::Thermal, Species::Energy) => DEFAULT_E_BED,
                    _ => 0.0,
                };
                let val = match space {
                    Space::Interstitium => p
                        .extra_int
                        .iter()
                        .find(|(sp, _)| *sp == species)
                        .map_or(val, |&(_, v)| val + v),
                    Space::Cells => p
                        .extra_cell
                        .iter()
                        .find(|(sp, _)| *sp == species)
                        .map_or(val, |&(_, v)| val + v),
                    _ => val,
                };
                start_amount(&mut pkt, kind, species, val)?;
            }
            RowKind::Algebraic(slot) if matches!(slot.law.local, "circulation" | "sinusoids") => {
                pkt.start(kind, Measure::<Rate<Water>>::new(0.0)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "paid pump work" => {
                pkt.start(kind, Measure::<Rate<Energy>>::new(0.0)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "oxygen partial pressure" => {
                pkt.start(kind, Measure::<Pressure>::new(40.0)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "oxygen saturation" => {
                pkt.start(kind, Measure::<Dimensionless>::new(0.9)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "bicarbonate" => {
                pkt.start(kind, Measure::<Concentration<CarbonDioxide>>::new(24.0)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "acidity" => {
                pkt.start(kind, Measure::<Dimensionless>::new(7.4)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "carbon dioxide partial pressure" => {
                pkt.start(kind, Measure::<Pressure>::new(0.0)?, NOTE)?;
            }
            RowKind::Algebraic(slot) if slot.law.local == "oxygen_debt_per_bed" => {
                pkt.start(kind, Measure::<Oxygen>::new(0.0)?, NOTE)?;
            }
            _ => {
                pkt.start(kind, Measure::<Dimensionless>::new(0.0)?, NOTE)?;
            }
        }
    }
    Ok(pkt)
}

type Settled = Result<(Vec<f64>, Vec<f64>), String>;

struct Probe {
    inner: ReferenceIntegrator,
    algebraic: Vec<bool>,
    out: RefCell<Option<Settled>>,
}

impl CoupledSolver for Probe {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if self.out.borrow().is_none() {
            let start = ticket.at(0)?;
            let eval = |unknowns: &[f64]| -> Result<Vec<f64>, String> {
                let mut workspace = problem.workspace();
                workspace.unknowns_mut().copy_from_slice(unknowns);
                let stage = problem
                    .evaluate(&workspace.point(start))
                    .map_err(|failure| format!("stage eval failed: {failure:?}"))?;
                Ok(stage.residuals().iter().map(|r| -r).collect())
            };
            let settle = || -> Settled {
                let mut held = problem.workspace().unknowns_mut().to_vec();
                for _ in 0..8 {
                    let off = eval(&held)?;
                    for ((h, o), is_alg) in held.iter_mut().zip(off).zip(&self.algebraic) {
                        if *is_alg {
                            *h += o;
                        }
                    }
                }
                let rates = eval(&held)?;
                Ok((held, rates))
            };
            *self.out.borrow_mut() = Some(settle());
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

struct Read {
    rows: Vec<RowKind>,
    held: Vec<f64>,
    rates: Vec<f64>,
}

impl Read {
    fn idx(&self, wanted: impl Fn(RowKind) -> bool) -> usize {
        self.rows.iter().position(|&k| wanted(k)).expect("row present")
    }
    fn rate(&self, bed: SiteId, space: Space, species: Species) -> f64 {
        self.rates[self.idx(|k| k == amt(bed, space, species))]
    }
    fn paid_pump_work(&self, bed: SiteId) -> f64 {
        self.held[self.idx(|k| {
            matches!(k, RowKind::Algebraic(slot) if slot.law.local == "paid pump work" && slot.at == Context::Site(bed))
        })]
    }
}

fn eval_point(body: &CompiledBody, beds: &[SiteId; 4], root: SiteId, pv: f64, p: &Params) -> Read {
    let rows: Vec<RowKind> = body.rows().iter().map(|r| r.kind()).collect();
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        algebraic: rows.iter().map(|k| matches!(k, RowKind::Algebraic(_))).collect(),
        out: RefCell::new(None),
    };
    let pkt = build_packet(body, beds, root, pv, p).expect("packet");
    let store = MemoryStore::default();
    let lens = body
        .lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))
        .expect("lens");
    let session = admit_solved(
        body,
        pkt,
        BoundaryPort::new(Vec::new()).expect("empty"),
        &probe,
        &lens,
        &store,
    )
    .expect("admit")
    .session;
    drop(session.step());
    let (held, rates) = probe.out.into_inner().expect("probe ran").expect("settled");
    Read { rows, held, rates }
}

fn expected_pump(p: &Params) -> (f64, f64, f64, f64) {
    let c_ki = p.k_int / p.v_int;
    let c_kc = p.k_cell / p.v_cell;
    let c_nai = p.na_int / p.v_int;
    let c_nac = p.na_cell / p.v_cell;
    let j_p = p.vmax * (c_ki / (p.km_k + c_ki)) * (c_nac / (p.km_na + c_nac));
    let den = c_ki + p.rho * c_nai + p.km_k;
    let w_ki = c_ki / den;
    let w_nai = (p.rho * c_nai) / den;
    let w_nac = (p.rho * c_nac) / den;
    let j_exch = (w_nai + p.r * w_ki) * j_p + p.pk * (w_nac * c_ki - w_nai * c_kc);
    let c_ac = p.a_cell / p.v_cell;
    let q_diff = c_ac - (c_nac + c_kc);
    let cap_base = p.charge_restore * q_diff;
    let g_k = (c_ki / (p.km_k + c_ki)) * (c_kc / (p.km_k + c_kc));
    let g_na = (c_nac / (p.km_na + c_nac)) * (c_nai / (p.km_na + c_nai));
    let j_k = j_exch + cap_base * g_k;
    let j_na = cap_base * g_na * p.unit_na_per_k - j_exch * p.unit_na_per_k;
    let w_pump = p.e_per_k * j_p;
    (j_p, j_k, j_na, w_pump)
}

fn assert_close(label: &str, got: f64, want: f64) {
    let scale = if want.abs() > 1.0 { want.abs() } else { 1.0 };
    assert!(
        (got - want).abs() <= 1e-11 * scale,
        "{label}: got {got:.15e}, want {want:.15e}, diff {:.3e}",
        got - want
    );
}

fn assert_rel_close(label: &str, got: f64, want: f64) {
    if want == 0.0 {
        assert_eq!(got, 0.0, "{label}: got {got:.15e}, want exact 0.0");
    } else {
        let rel = (got - want).abs() / want.abs();
        assert!(
            rel < 1e-12,
            "{label}: got {got:.15e}, want {want:.15e}, rel {rel:.3e}"
        );
    }
}

#[test]
fn every_osmotic_species_moves_water_and_urea_is_excluded() {
    let (body, beds, root) = bench(1.0).expect("bench");
    let [bone, muscle, liver, tubule] = beds;

    let base = Params::default();
    let r0 = eval_point(&body, &beds, root, 1.0, &base);
    let base_jw = -r0.rate(bone, Space::Interstitium, Species::Water);

    let mut with_urea = base.clone();
    with_urea.urea_int = 123.0;
    with_urea.urea_cell = 456.0;
    let ru = eval_point(&body, &beds, root, 1.0, &with_urea);
    for &bed in &beds {
        let jw = -ru.rate(bed, Space::Interstitium, Species::Water);
        assert_close("urea excluded", jw, base_jw);
    }

    for sp in INT_SPECIES {
        let mut q = base.clone();
        q.extra_int.push((sp, 40.0));
        let rq = eval_point(&body, &beds, root, 1.0, &q);
        let jw = -rq.rate(bone, Space::Interstitium, Species::Water);
        assert_close(
            &format!("int {sp:?}"),
            jw - base_jw,
            -base.lc * (40.0 / base.v_int),
        );
    }

    let mut na_q = base.clone();
    na_q.na_int += 40.0;
    let jw_na = -eval_point(&body, &beds, root, 1.0, &na_q).rate(bone, Space::Interstitium, Species::Water);
    assert_close("int Sodium", jw_na - base_jw, -base.lc * (40.0 / base.v_int));

    let mut k_q = base.clone();
    k_q.k_int += 40.0;
    let jw_k = -eval_point(&body, &beds, root, 1.0, &k_q).rate(bone, Space::Interstitium, Species::Water);
    assert_close("int Potassium", jw_k - base_jw, -base.lc * (40.0 / base.v_int));

    for sp in CELL_COMMON {
        let mut q = base.clone();
        q.extra_cell.push((sp, 80.0));
        let rq = eval_point(&body, &beds, root, 1.0, &q);
        let jw = -rq.rate(bone, Space::Interstitium, Species::Water);
        assert_close(
            &format!("cell {sp:?}"),
            jw - base_jw,
            base.lc * (80.0 / base.v_cell),
        );
    }

    let mut na_c = base.clone();
    na_c.na_cell += 80.0;
    let jw_nac = -eval_point(&body, &beds, root, 1.0, &na_c).rate(bone, Space::Interstitium, Species::Water);
    assert_close("cell Sodium", jw_nac - base_jw, base.lc * (80.0 / base.v_cell));

    let mut k_c = base.clone();
    k_c.k_cell += 80.0;
    let jw_kc = -eval_point(&body, &beds, root, 1.0, &k_c).rate(bone, Space::Interstitium, Species::Water);
    assert_close("cell Potassium", jw_kc - base_jw, base.lc * (80.0 / base.v_cell));

    let bed_cases = [
        (Species::Calcium, vec![bone]),
        (Species::AminoAcids, vec![muscle, liver, tubule]),
        (Species::Creatinine, vec![muscle]),
        (Species::FixedAcid, vec![liver]),
        (Species::Ammonium, vec![tubule]),
    ];
    for (sp, owners) in bed_cases {
        let mut q = base.clone();
        q.extra_cell.push((sp, 80.0));
        let rq = eval_point(&body, &beds, root, 1.0, &q);
        for &bed in &beds {
            let jw = -rq.rate(bed, Space::Interstitium, Species::Water);
            let want = if owners.contains(&bed) {
                base.lc * (80.0 / base.v_cell)
            } else {
                0.0
            };
            assert_close(&format!("bed term {sp:?} at {bed:?}"), jw - base_jw, want);
        }
    }
}

#[test]
fn regularized_pump_leak_balances_local_current_handles_empty_donors_and_pays_burn() {
    let (body, beds, root) = bench(1.0).expect("bench");
    let bed = beds[0];

    let base = Params::default();
    let r = eval_point(&body, &beds, root, 1.0, &base);
    let (_j_p, j_k, j_na, w_pump) = expected_pump(&base);

    let got_jk = r.rate(bed, Space::Cells, Species::Potassium);
    let got_jna = r.rate(bed, Space::Cells, Species::Sodium);
    let got_w = r.paid_pump_work(bed);
    assert_close("J_K", got_jk, j_k);
    assert_close("J_Na", got_jna, j_na);
    assert_close("W_pump", got_w, w_pump);
    assert_eq!(got_jk + got_jna, 0.0, "local current must cancel exactly");
    assert_close(
        "int K mirrors cell K",
        r.rate(bed, Space::Interstitium, Species::Potassium),
        -got_jk,
    );
    assert_close(
        "int Na mirrors cell Na",
        r.rate(bed, Space::Interstitium, Species::Sodium),
        -got_jna,
    );

    let mut active = base.clone();
    active.pk = 0.0;
    active.rho = 0.0;
    let ra = eval_point(&body, &beds, root, 1.0, &active);
    assert!(ra.rate(bed, Space::Cells, Species::Potassium) > 0.0);
    assert!(ra.rate(bed, Space::Cells, Species::Sodium) < 0.0);
    assert_eq!(
        ra.rate(bed, Space::Cells, Species::Potassium) + ra.rate(bed, Space::Cells, Species::Sodium),
        0.0
    );

    let mut higher_r = active.clone();
    higher_r.r = 2.0;
    let rhr = eval_point(&body, &beds, root, 1.0, &higher_r);
    assert!(
        rhr.rate(bed, Space::Cells, Species::Potassium) > ra.rate(bed, Space::Cells, Species::Potassium),
        "higher r raises pump weight"
    );

    let c_ki = base.k_int / base.v_int;
    let c_nai = base.na_int / base.v_int;
    let c_nac = base.na_cell / base.v_cell;
    let j_p_rest = base.vmax * (c_ki / (base.km_k + c_ki)) * (c_nac / (base.km_na + c_nac));
    let k_c_rest = c_ki * (c_nac / c_nai)
        + ((base.rho * c_nai + base.r * c_ki) / (base.pk * base.rho * c_nai)) * j_p_rest;
    let mut rest = base.clone();
    rest.k_cell = k_c_rest * base.v_cell;
    rest.a_cell = rest.k_cell + rest.na_cell;
    let rr = eval_point(&body, &beds, root, 1.0, &rest);
    assert!(rr.rate(bed, Space::Cells, Species::Potassium).abs() <= 1e-11);
    assert!(rr.rate(bed, Space::Cells, Species::Sodium).abs() <= 1e-11);
    let w_rest = rr.paid_pump_work(bed);
    assert!(w_rest > 0.0);
    assert_close("rest W_pump", w_rest, base.e_per_k * j_p_rest);

    let mut no_pump = rest.clone();
    no_pump.vmax = 0.0;
    let rn = eval_point(&body, &beds, root, 1.0, &no_pump);
    let d_o2 = -(rr.rate(bed, Space::Cells, Species::Oxygen) - rn.rate(bed, Space::Cells, Species::Oxygen));
    assert_close(
        "burn oxygen rises by o2_per_e * W_pump",
        d_o2,
        base.o2_per_e * w_rest,
    );
    let d_e = rr.rate(bed, Space::Thermal, Species::Energy) - rn.rate(bed, Space::Thermal, Species::Energy);
    let want_d_e = (d_o2 / 6.0) * GLUCOSE_ENERGY - w_rest;
    assert_close("bed thermal rate tracks burn energy minus W_pump", d_e, want_d_e);

    let mut hi_km = active.clone();
    hi_km.km_k *= 2.0;
    assert!(
        eval_point(&body, &beds, root, 1.0, &hi_km).paid_pump_work(bed) < ra.paid_pump_work(bed),
        "higher K_m lowers pump work"
    );
    let mut hi_kmna = active.clone();
    hi_kmna.km_na *= 2.0;
    assert!(
        eval_point(&body, &beds, root, 1.0, &hi_kmna).paid_pump_work(bed) < ra.paid_pump_work(bed),
        "higher K_mNa lowers pump work"
    );
    let mut leak_only = base.clone();
    leak_only.vmax = 0.0;
    let rl0 = eval_point(&body, &beds, root, 1.0, &leak_only);
    let mut leak_hi_pk = leak_only.clone();
    leak_hi_pk.pk *= 2.0;
    assert_close(
        "doubling P_K doubles leak flux",
        eval_point(&body, &beds, root, 1.0, &leak_hi_pk).rate(bed, Space::Cells, Species::Potassium),
        2.0 * rl0.rate(bed, Space::Cells, Species::Potassium),
    );
    let mut leak_zero_rho = leak_only.clone();
    leak_zero_rho.rho = 0.0;
    assert!(
        eval_point(&body, &beds, root, 1.0, &leak_zero_rho)
            .rate(bed, Space::Cells, Species::Potassium)
            .abs()
            <= 1e-12,
        "zero rho shuts coupled leak"
    );

    for (label, mutate) in [
        (
            "c_Ki = 0",
            Box::new(|q: &mut Params| q.k_int = 0.0) as Box<dyn Fn(&mut Params)>,
        ),
        ("c_Nac = 0", Box::new(|q: &mut Params| q.na_cell = 0.0)),
        ("c_Kc = 0", Box::new(|q: &mut Params| q.k_cell = 0.0)),
        ("c_Nai = 0", Box::new(|q: &mut Params| q.na_int = 0.0)),
        (
            "all zero",
            Box::new(|q: &mut Params| {
                q.k_int = 0.0;
                q.na_cell = 0.0;
                q.k_cell = 0.0;
                q.na_int = 0.0;
            }),
        ),
    ] {
        let mut q = base.clone();
        mutate(&mut q);
        q.a_cell = q.k_cell + q.na_cell;
        let rq = eval_point(&body, &beds, root, 1.0, &q);
        let jk = rq.rate(bed, Space::Cells, Species::Potassium);
        let jna = rq.rate(bed, Space::Cells, Species::Sodium);
        let wp = rq.paid_pump_work(bed);
        assert!(
            jk.is_finite() && jna.is_finite() && wp.is_finite(),
            "{label} finite"
        );
        assert_eq!(jk + jna, 0.0, "{label} local current must cancel exactly");
        if q.k_int == 0.0 {
            assert!(jk <= 0.0 && wp == 0.0, "{label} no pull from empty K_int");
        }
        if q.na_cell == 0.0 {
            assert!(jna >= 0.0 && wp == 0.0, "{label} no pull from empty Na_cell");
        }
        if q.k_cell == 0.0 {
            assert!(jk >= 0.0, "{label} no pull from empty K_cell");
        }
        if q.na_int == 0.0 {
            assert!(jna <= 0.0, "{label} no pull from empty Na_int");
        }
        if label == "all zero" {
            assert!(jk == 0.0 && jna == 0.0 && wp == 0.0, "all zero exact zero");
        }
    }

    let mut excess = base.clone();
    excess.a_cell = base.k_cell + base.na_cell - 5.0 * base.v_cell;
    let re = eval_point(&body, &beds, root, 1.0, &excess);
    let (_, want_jk_e, want_jna_e, _) = expected_pump(&excess);
    assert_close(
        "excess cation J_K",
        re.rate(bed, Space::Cells, Species::Potassium),
        want_jk_e,
    );
    assert_close(
        "excess cation J_Na",
        re.rate(bed, Space::Cells, Species::Sodium),
        want_jna_e,
    );
    assert!(
        re.rate(bed, Space::Cells, Species::Potassium) + re.rate(bed, Space::Cells, Species::Sodium) < 0.0,
        "excess cell cations must restore outward"
    );

    let mut deficit = base.clone();
    deficit.a_cell = base.k_cell + base.na_cell + 5.0 * base.v_cell;
    let rd = eval_point(&body, &beds, root, 1.0, &deficit);
    assert!(
        rd.rate(bed, Space::Cells, Species::Potassium) + rd.rate(bed, Space::Cells, Species::Sodium) > 0.0,
        "cell cation deficit must restore inward"
    );

    let mut empty_ki_def = deficit.clone();
    empty_ki_def.k_int = 0.0;
    assert!(
        empty_ki_def.a_cell > empty_ki_def.na_cell + empty_ki_def.k_cell,
        "empty K_int case must keep inward restoring gradient"
    );
    let rk0 = eval_point(&body, &beds, root, 1.0, &empty_ki_def);
    assert!(
        rk0.rate(bed, Space::Cells, Species::Potassium) <= 0.0,
        "empty K_int does not pull inward"
    );

    let mut empty_kc_exc = excess.clone();
    empty_kc_exc.k_cell = 0.0;
    empty_kc_exc.a_cell = empty_kc_exc.na_cell - 5.0 * base.v_cell;
    assert!(
        empty_kc_exc.a_cell < empty_kc_exc.na_cell + empty_kc_exc.k_cell,
        "empty K_cell case must keep outward restoring gradient"
    );
    let rkc0 = eval_point(&body, &beds, root, 1.0, &empty_kc_exc);
    assert!(
        rkc0.rate(bed, Space::Cells, Species::Potassium) >= 0.0,
        "empty K_cell does not pull outward"
    );

    let mut empty_nac_exc = excess.clone();
    empty_nac_exc.na_cell = 0.0;
    empty_nac_exc.a_cell = empty_nac_exc.k_cell - 5.0 * base.v_cell;
    assert!(
        empty_nac_exc.a_cell < empty_nac_exc.na_cell + empty_nac_exc.k_cell,
        "empty Na_cell case must keep outward restoring gradient"
    );
    let rnac0 = eval_point(&body, &beds, root, 1.0, &empty_nac_exc);
    assert!(
        rnac0.rate(bed, Space::Cells, Species::Sodium) >= 0.0,
        "empty Na_cell does not pull outward"
    );

    let mut empty_nai_def = deficit.clone();
    empty_nai_def.na_int = 0.0;
    assert!(
        empty_nai_def.a_cell > empty_nai_def.na_cell + empty_nai_def.k_cell,
        "empty Na_int case must keep inward restoring gradient"
    );
    let rnai0 = eval_point(&body, &beds, root, 1.0, &empty_nai_def);
    assert!(
        rnai0.rate(bed, Space::Cells, Species::Sodium) <= 0.0,
        "empty Na_int does not pull inward"
    );
}

#[test]
fn micromole_water_fixture_matches_unit_partial_volume_scaling() {
    let pv_a = 1.0;
    let pv_b = 1.0 / MICROMOLES_PER_ML;
    let (body_a, beds_a, root_a) = bench(pv_a).expect("bench A");
    let (body_b, beds_b, root_b) = bench(pv_b).expect("bench B");

    let mut p = Params::default();
    p.a_cell = p.k_cell + p.na_cell + 200.0;
    p.extra_int.push((Species::Chloride, 150.0));

    let ra = eval_point(&body_a, &beds_a, root_a, pv_a, &p);
    let rb = eval_point(&body_b, &beds_b, root_b, pv_b, &p);

    for i in 0..4 {
        let v_int_a = ra.held[ra.idx(|k| k == amt(beds_a[i], Space::Interstitium, Species::Water))] * pv_a;
        let v_int_b = rb.held[rb.idx(|k| k == amt(beds_b[i], Space::Interstitium, Species::Water))] * pv_b;
        let v_cell_a = ra.held[ra.idx(|k| k == amt(beds_a[i], Space::Cells, Species::Water))] * pv_a;
        let v_cell_b = rb.held[rb.idx(|k| k == amt(beds_b[i], Space::Cells, Species::Water))] * pv_b;
        for (label, space, sp, va, vb) in [
            ("c_Ki", Space::Interstitium, Species::Potassium, v_int_a, v_int_b),
            ("c_Kc", Space::Cells, Species::Potassium, v_cell_a, v_cell_b),
            ("c_Nai", Space::Interstitium, Species::Sodium, v_int_a, v_int_b),
            ("c_Nac", Space::Cells, Species::Sodium, v_cell_a, v_cell_b),
        ] {
            let ca = ra.held[ra.idx(|k| k == amt(beds_a[i], space, sp))] / va;
            let cb = rb.held[rb.idx(|k| k == amt(beds_b[i], space, sp))] / vb;
            assert_rel_close(label, cb, ca);
        }
        let jw_a = -ra.rate(beds_a[i], Space::Interstitium, Species::Water) * pv_a;
        let jw_b = -rb.rate(beds_b[i], Space::Interstitium, Species::Water) * pv_b;
        assert_rel_close("physical water flow", jw_b, jw_a);
        let wp_a = ra.paid_pump_work(beds_a[i]);
        let wp_b = rb.paid_pump_work(beds_b[i]);
        assert_rel_close("J_p", wp_b / p.e_per_k, wp_a / p.e_per_k);
        assert_rel_close(
            "J_K",
            rb.rate(beds_b[i], Space::Cells, Species::Potassium),
            ra.rate(beds_a[i], Space::Cells, Species::Potassium),
        );
        assert_rel_close(
            "J_Na",
            rb.rate(beds_b[i], Space::Cells, Species::Sodium),
            ra.rate(beds_a[i], Space::Cells, Species::Sodium),
        );
        assert_rel_close("W_pump", wp_b, wp_a);
    }
}
