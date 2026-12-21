extern crate alloc;

use alloc::collections::BTreeSet;
use core::f64::consts::LN_10;
use core::num::NonZeroU64;
use ng_blood_chemistry::speciate;
use ng_cardiovascular::resistance_share_at_debt;
use ng_contract::catalog::{PlasmaGases, Reads, SPECIATION_READERS};
use ng_contract::*;
use ng_metabolism::{GasRoutes, bed_heat, burn, carbon_dioxide_diffusion, oxygen_diffusion};
use ng_record::{Running, Session, Step};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "gas fixture: synthetic";
const BED: &str = "bed";
const SPACES: [Space; 3] = [Space::Plasma, Space::Interstitium, Space::Cells];
const WATER: [f64; 3] = [100.0, 300.0, 600.0];
const HEMOGLOBIN: f64 = 2.0;
const SOLUBILITY: f64 = 0.001;
const HEME: f64 = 4.0;
const P50: f64 = 25.0;
const HILL: (f64, f64, f64) = (2.5, 1.0, 10.0);
const BY_ACIDITY_STD: f64 = 7.5;
const BY_ACIDITY_CUBIC: [f64; 3] = [-1.0, 0.5, -0.25];
const BY_CO2_STD: f64 = 30.0;
const BY_CO2_SCALE: f64 = 10.0;
const BY_CO2_QUAD: [f64; 2] = [0.1, 0.01];
const CO2_SOLUBILITY: f64 = 0.02;
const PK: f64 = 6.0;
const STRONG_ION_OFFSET: f64 = 50.0;
const ALBUMIN: (f64, f64, f64) = (1.0, 10.0, 60.0);
const PHOSPHATE: (f64, f64, f64) = (1.0, 1.0, 6.0);
const HB_CHARGE: (f64, f64) = (5.0, 30.0);
const CARBAMINO: (f64, f64, f64) = (4.0, 10.0, 10.0);
const BUFFER_RATIOS: (f64, f64) = (15.0, 10.0);
const IONS: [(Species, f64, f64); 9] = [
    (Species::Sodium, 103.0, 1.0),
    (Species::Potassium, 4.5, 1.0),
    (Species::Magnesium, 0.8, 2.0),
    (Species::Calcium, 1.3, 2.0),
    (Species::Chloride, 97.0, -1.0),
    (Species::Lactate, 1.7, -1.0),
    (Species::Ketones, 0.4, -1.0),
    (Species::DietBase, 2.2, -1.0),
    (Species::FixedAcid, 0.9, -1.0),
];
const RENEWAL: f64 = 1.0;

#[derive(Clone, Copy, Debug)]
struct Point {
    ln_over_p50: f64,
    co2_p: f64,
}
const ARTERIAL: Point = Point {
    ln_over_p50: 1.3,
    co2_p: 31.0,
};
const VENOUS: Point = Point {
    ln_over_p50: 0.5,
    co2_p: 35.0,
};
const HEAD: f64 = 5.0;
const CO2_HEAD: f64 = 1.0;
const DEMAND: f64 = 100.0;
const CELL_P_AT_DEMAND: f64 = 20.0;
const WIDTH_SHARE: f64 = 0.02;
const GLUCOSE_SHARE: f64 = 5.0 / 28.0;
const QUOTIENT: f64 = 0.75;
const GLUCOSE_ENERGY: f64 = 100_000.0;
const FAT_ENERGY: f64 = 300_000.0;
const BED_HEAT_SPEED: f64 = 0.05;
const FEED_SPEED: f64 = 0.1;
const GLUCOSE_SET: f64 = 3_000.0;
const FAT_SET: f64 = 600.0;
const CELL_WATER_SPEED: f64 = 10.0;
const LACTATE_ENERGY: f64 = 45_000.0;
const GLUCOSE_PER_O2_SHORT: f64 = 1.0 / 6.0;
const OXYGEN_PER_LACTATE: f64 = 3.0;
const LACTATE_BURN_SPEED: f64 = 0.02;
const LACTATE_HALF_P: f64 = 2.0;
const DEBT_SHARE: f64 = 0.5;
const DEBT_HALF_TIME: f64 = 1e-3;
const DEBT_HALF: f64 = DEMAND * DEBT_HALF_TIME;
const SETTLED_S: u64 = 400;
const CLOSURE: f64 = 1e-12;
const AT_DEMAND: f64 = 1e-4;
const BODY_REACH: f64 = DEMAND / 17.0;
const REACH_AT_TEN: f64 = DEMAND / 10.0;
const DEBT_STARTED: f64 = 1e-4;
const ARTERY_OXYGEN: LawName = LawName {
    owner: Boundary::CARD,
    local: "artery oxygen",
};
const SPECIATION: [&str; 5] = [
    OxygenPartialPressure::NAME,
    OxygenSaturation::NAME,
    Bicarbonate::NAME,
    Acidity::NAME,
    CarbonDioxidePartialPressure::NAME,
];

fn ten_to(p: f64) -> f64 {
    exp(p * LN_10)
}

fn weak(acidity: f64) -> f64 {
    let acids: f64 = [ALBUMIN, PHOSPHATE]
        .iter()
        .map(|&(c, sl, off)| c * (sl * acidity - off))
        .sum();
    acids + HEMOGLOBIN * (HB_CHARGE.0 * acidity - HB_CHARGE.1)
}

fn strong_ions() -> f64 {
    IONS.iter().map(|(_, h, ch)| h * ch).sum()
}

fn bicarbonate(acidity: f64) -> f64 {
    strong_ions() + STRONG_ION_OFFSET - weak(acidity)
}

fn half(acidity: f64, pressure: f64) -> f64 {
    let d = acidity - BY_ACIDITY_STD;
    let [c1, c2, c3] = BY_ACIDITY_CUBIC;
    let u = (pressure - BY_CO2_STD) / BY_CO2_SCALE;
    let [q1, q2] = BY_CO2_QUAD;
    P50 * (1.0 + c1 * d + c2 * d * d + c3 * d * d * d) * (1.0 + q1 * u + q2 * u * u)
}

fn carbamino(dissolved: f64, sat: f64) -> f64 {
    CARBAMINO.0 * HEMOGLOBIN * dissolved / (dissolved + CARBAMINO.1 + CARBAMINO.2 * sat)
}

#[derive(Clone, Copy, Debug)]
struct Speciated {
    oxygen_pressure: f64,
    saturation: f64,
    oxygen_content: f64,
    acidity: f64,
    bicarbonate: f64,
    carbon_dioxide_pressure: f64,
    carbon_dioxide_total: f64,
}

fn speciated(pt: Point) -> Speciated {
    let (t, p) = (pt.ln_over_p50, pt.co2_p);
    let (mut lo, mut hi) = (5.0, 9.0);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if bicarbonate(mid) > CO2_SOLUBILITY * p * ten_to(mid - PK) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let ac = 0.5 * (lo + hi);
    let o2 = half(ac, p) * exp(t);
    let ex = HILL.0 - HILL.1 * exp(-o2 / HILL.2);
    let sat = 1.0 / (1.0 + exp(-ex * t));
    let dis = CO2_SOLUBILITY * p;
    let bic = bicarbonate(ac);
    Speciated {
        oxygen_pressure: o2,
        saturation: sat,
        oxygen_content: SOLUBILITY * o2 + HEME * HEMOGLOBIN * sat,
        acidity: ac,
        bicarbonate: bic,
        carbon_dioxide_pressure: p,
        carbon_dioxide_total: bic + dis + carbamino(dis, sat),
    }
}

fn flow(renewal: f64) -> f64 {
    renewal * WATER[0]
}
fn used() -> f64 {
    flow(RENEWAL) * (speciated(ARTERIAL).oxygen_content - speciated(VENOUS).oxygen_content)
}
fn made() -> f64 {
    flow(RENEWAL) * (speciated(VENOUS).carbon_dioxide_total - speciated(ARTERIAL).carbon_dioxide_total)
}
fn close(m: f64, e: f64, rel: f64) -> bool {
    (m - e).abs() <= rel * e.abs()
}
fn close_measured(m: f64, e: f64, rel: f64) -> bool {
    (m - e).abs() <= rel * m.abs()
}
fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}
fn solver_core(div: u64) -> ng_solver::Core {
    ng_solver::Core::new(SECOND / div)
}

fn bed_site() -> Result<SiteId, AdmissionError> {
    let pos = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    Ok(AnatomyBuilder::new().site::<CapillaryBed>(BED, pos).id())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cells {
    HeldUse,
    Burning,
    OneMixedBurn,
    BurningUnderTwoCards,
    BurningInTheLoop,
    HeldUseAtAStatedDebt,
    SecondReader,
}

enum Debt<'b> {
    Owed(
        ReadPort<'b, Boundary, Lactate>,
        Parameter<'b, Boundary, Quotient<Oxygen, Lactate>>,
    ),
    Stated(Parameter<'b, Boundary, Oxygen>),
}

struct Answer<'b> {
    debt: Debt<'b>,
    share: Parameter<'b, Boundary, Dimensionless>,
    half: Parameter<'b, Boundary, Oxygen>,
}

impl<'b> Answer<'b> {
    fn widened<'k, U: Dimension>(
        &self,
        k: &mut Kernel<'b, 'k, Boundary>,
        reference: Expr<'b, 'k, Boundary, U>,
    ) -> Expr<'b, 'k, Boundary, U> {
        let debt = match &self.debt {
            Debt::Owed(lactate, per) => {
                let (h, p) = (k.read(lactate), k.parameter(per));
                let ow = k.multiply(p, h);
                k.as_dimension(ow)
            }
            Debt::Stated(d) => k.parameter(d),
        };
        let (sh, hf) = (k.parameter(&self.share), k.parameter(&self.half));
        let res = resistance_share_at_debt(k, debt, sh, hf);
        let wid = k.divide(reference, res);
        k.as_dimension(wid)
    }
}

fn held_rate<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    key: &'static str,
    ans: Option<&Answer<'b>>,
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let rate = laws.parameter::<Rate<Q>>(ParameterKey::new(key), Admissible::nonnegative());
    let route = ports.route::<Q>(name)?.route;
    let f = laws.kernel(|mut k| {
        let mut v = k.parameter(&rate);
        if let Some(a) = ans {
            v = a.widened(&mut k, v);
        }
        k.finish(v, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, f));
    Ok(())
}

fn vein_out<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    renewal: &Parameter<'b, Boundary, Rate<Dimensionless>>,
    ans: Option<&Answer<'b>>,
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(name)?.route;
    let held = route.amount::<Q>();
    let f = laws.kernel(|mut k| {
        let (h, z, mut sp) = (k.read(&held), k.zero(), k.parameter(renewal));
        if let Some(a) = ans {
            sp = a.widened(&mut k, sp);
        }
        let v = k.relax(h, z, sp);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, f));
    Ok(())
}

fn restoring<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    set_key: &'static str,
    dir: BoundaryDirection,
    speed: &Parameter<'b, Boundary, Rate<Dimensionless>>,
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let set = laws.parameter::<Q>(ParameterKey::new(set_key), Admissible::nonnegative());
    let route = ports.route::<Q>(name)?.route;
    let held = route.amount::<Q>();
    let f = laws.kernel(|mut k| {
        let (s, h, sp) = (k.parameter(&set), k.read(&held), k.parameter(speed));
        let v = match dir {
            BoundaryDirection::IntoBody => k.relax(s, h, sp),
            BoundaryDirection::OutOfBody => k.relax(h, s, sp),
        };
        k.finish(v, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, f));
    Ok(())
}

fn second_reader<'b>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    gases: &PlasmaGases<Reads<'b, Metabolism>>,
) -> Result<(), AdmissionError> {
    let cls = RateClass::new(RateBand::Reflex, SECOND)?;
    let (gap_out, _) = laws.site_field::<CapillaryBed, Pressure>("gas gap", Admissible::finite());
    let f = laws.site_kernel(|mut k| {
        let (o2, co2) = (
            k.at_site(&gases.oxygen_partial_pressure),
            k.at_site(&gases.carbon_dioxide_partial_pressure),
        );
        let gap = k.subtract(o2, co2);
        let q = k.divide(o2, gap);
        let ratio: Expr<'b, '_, Metabolism, Dimensionless> = k.as_dimension(q);
        let v = k.scale(gap, ratio);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.define_at(&gap_out, f);
    Ok(())
}

fn compiled(cells: Cells) -> Result<CompiledBody, AdmissionError> {
    let pos = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", pos()?).id();
    let vessel = map.site::<VesselSegment>("vessel", pos()?).id();
    let bed_h = map.site::<CapillaryBed>(BED, pos()?);
    let bed = bed_h.id();
    if cells == Cells::BurningUnderTwoCards {
        map.serves(&bed_h, Tissue::Muscle);
    }
    map.contain(root, vessel);
    map.contain(root, bed);
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Lumen, "no vessel blood");
    sc.partial_volume(Measure::new(1.0)?)?;
    for sp in SPACES {
        sc.carry::<Oxygen, CapillaryBed>(sp);
        sc.carry::<CarbonDioxide, CapillaryBed>(sp);
    }
    let pl = Space::Plasma;
    sc.carry::<Hemoglobin, CapillaryBed>(pl);
    sc.carry::<Sodium, CapillaryBed>(pl);
    sc.carry::<Potassium, CapillaryBed>(pl);
    sc.carry::<Magnesium, CapillaryBed>(pl);
    sc.carry::<Calcium, CapillaryBed>(pl);
    sc.carry::<Chloride, CapillaryBed>(pl);
    sc.carry::<Lactate, CapillaryBed>(pl);
    sc.carry::<Ketones, CapillaryBed>(pl);
    sc.carry::<DietBase, CapillaryBed>(pl);
    sc.carry::<FixedAcid, CapillaryBed>(pl);
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    let burns = !matches!(
        cells,
        Cells::HeldUse | Cells::HeldUseAtAStatedDebt | Cells::SecondReader
    );
    sc.boundary::<Oxygen>("artery oxygen", into, bed, pl)?;
    sc.boundary::<Oxygen>("vein oxygen", out, bed, pl)?;
    sc.boundary::<CarbonDioxide>("artery carbon dioxide", into, bed, pl)?;
    sc.boundary::<CarbonDioxide>("vein carbon dioxide", out, bed, pl)?;
    if burns {
        sc.carry::<Glucose, CapillaryBed>(Space::Cells);
        sc.carry::<FattyAcids, CapillaryBed>(Space::Cells);
        sc.carry::<Energy, CapillaryBed>(Space::Thermal);
        sc.pool::<Energy>(root, Space::Thermal)?;
        sc.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
        sc.energy_content::<FattyAcids>(Measure::new(FAT_ENERGY)?)?;
        if cells != Cells::OneMixedBurn {
            sc.carry::<Lactate, CapillaryBed>(Space::Cells);
            sc.energy_content::<Lactate>(Measure::new(LACTATE_ENERGY)?)?;
        }
        if cells == Cells::BurningInTheLoop {
            sc.boundary::<Lactate>("lactate probe", out, bed, Space::Cells)?;
        }
        sc.boundary::<Glucose>("glucose feed", into, bed, Space::Cells)?;
        sc.boundary::<FattyAcids>("fatty acid feed", into, bed, Space::Cells)?;
        sc.boundary::<Water>("cell water out", out, bed, Space::Cells)?;
    } else {
        sc.boundary::<Oxygen>("oxygen use", out, bed, Space::Cells)?;
        sc.boundary::<CarbonDioxide>("carbon dioxide made", into, bed, Space::Cells)?;
    }
    assemble(sc, |mut b| {
        let mut held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE);
        for sp in SPACES.into_iter().filter(|&s| !(burns && s == Space::Cells)) {
            held = held.pool::<Water, CapillaryBed>(sp);
        }
        let held = held
            .pool::<Hemoglobin, CapillaryBed>(pl)
            .pool::<Sodium, CapillaryBed>(pl)
            .pool::<Potassium, CapillaryBed>(pl)
            .pool::<Magnesium, CapillaryBed>(pl)
            .pool::<Calcium, CapillaryBed>(pl)
            .pool::<Chloride, CapillaryBed>(pl)
            .pool::<Lactate, CapillaryBed>(pl)
            .pool::<Ketones, CapillaryBed>(pl)
            .pool::<DietBase, CapillaryBed>(pl)
            .pool::<FixedAcid, CapillaryBed>(pl);
        let held = b.hold(held)?;
        let (mut bc, bc_p) = b.blood_chemistry(Some(held))?.parts();
        speciate(&mut bc, &bc_p)?;
        b.add(bc.finish());

        let cls = RateClass::new(RateBand::Reflex, SECOND)?;
        let (mut mt, mt_p) = b.metabolism(None)?.parts();
        let o2_r = GasRoutes::<Oxygen>::request(&mut mt, &mt_p);
        let co2_r = GasRoutes::<CarbonDioxide>::request(&mut mt, &mt_p);
        let gases: PlasmaGases<Reads<'_, Metabolism>> = mt.receive();
        let cell_o2 = oxygen_diffusion(&mut mt, &o2_r, &gases.oxygen_partial_pressure)?;
        carbon_dioxide_diffusion(&mut mt, &co2_r, &gases.carbon_dioxide_partial_pressure)?;
        match cells {
            Cells::HeldUse | Cells::HeldUseAtAStatedDebt => {}
            Cells::SecondReader => second_reader(&mut mt, &gases)?,
            Cells::Burning | Cells::BurningUnderTwoCards | Cells::BurningInTheLoop => {
                burn(&mut mt, &cell_o2, None, None, None, None)?
            }
            Cells::OneMixedBurn => {
                let at = Space::Cells;
                let props = Proportions::<Oxygen, 168>::using(at)
                    .uses::<Glucose, 5>(at)
                    .uses::<FattyAcids, 6>(at)
                    .makes::<CarbonDioxide, 126>(at)
                    .makes::<Water, 126>(at)
                    .energy_into(Space::Thermal);
                let mixed = mt.reaction::<CapillaryBed, Oxygen, 168>("mixed burn", props);
                let rate = mt.site_kernel(|mut k| {
                    let z = k.zero::<Rate<Oxygen>>();
                    k.finish(z, mt.every_mode(), cls)
                });
                mt.react_at(&mixed, rate);
            }
        }
        if burns {
            bed_heat(&mut mt, &mt_p)?;
        }
        b.add(mt.finish());

        if cells == Cells::BurningUnderTwoCards {
            let h_ms = HeldDeclaration::<Musculoskeletal>::new(Vec::new(), Vec::new(), NOTE);
            let (mut ms, _) = b.hold(h_ms)?.parts();
            let at = Space::Cells;
            let props = Proportions::<Glucose>::using(at)
                .uses::<Oxygen, 6>(at)
                .makes::<CarbonDioxide, 6>(at)
                .makes::<Water, 6>(at)
                .energy_into(Space::Thermal);
            let gl = ms.reaction::<Beds<Muscle>, Glucose, 1>("glucose burn", props);
            let rate = ms.site_kernel(|mut k| {
                let z = k.zero::<Rate<Glucose>>();
                k.finish(z, ms.every_mode(), cls)
            });
            ms.react_at(&gl, rate);
            b.add(ms.finish());
        }

        let (mut bd, ports) = b.boundary()?.parts();
        let key = ParameterKey::new;
        let renewal = bd.parameter::<Rate<Dimensionless>>(key("fixture.renewal"), Admissible::nonnegative());
        let debt = match cells {
            Cells::BurningInTheLoop => {
                let probe = ports.route::<Lactate>("lactate probe")?.route;
                let none = bd.kernel(|mut k| {
                    let z = k.zero::<Rate<Lactate>>();
                    k.finish(z, bd.every_mode(), cls)
                });
                let lac = probe.amount::<Lactate>();
                bd.transfer(Transfer::new(&probe, none));
                Some(Debt::Owed(
                    lac,
                    bd.parameter(key("fixture.oxygen-per-lactate"), Admissible::positive()),
                ))
            }
            Cells::HeldUseAtAStatedDebt => Some(Debt::Stated(
                bd.parameter(key("fixture.stated-debt"), Admissible::finite()),
            )),
            _ => None,
        };
        let ans_val = debt.map(|debt| Answer {
            debt,
            share: bd.parameter(key("fixture.debt-share"), Admissible::unit_interval()),
            half: bd.parameter(key("fixture.debt-half"), Admissible::positive()),
        });
        let ans = ans_val.as_ref();
        held_rate::<Oxygen>(
            &mut bd,
            &ports,
            "artery oxygen",
            "fixture.arterial-oxygen",
            ans,
            cls,
        )?;
        held_rate::<CarbonDioxide>(
            &mut bd,
            &ports,
            "artery carbon dioxide",
            "fixture.arterial-carbon-dioxide",
            ans,
            cls,
        )?;
        if !burns {
            held_rate::<Oxygen>(&mut bd, &ports, "oxygen use", "fixture.oxygen-use", None, cls)?;
            held_rate::<CarbonDioxide>(
                &mut bd,
                &ports,
                "carbon dioxide made",
                "fixture.carbon-dioxide-made",
                None,
                cls,
            )?;
        }
        vein_out::<Oxygen>(&mut bd, &ports, "vein oxygen", &renewal, ans, cls)?;
        vein_out::<CarbonDioxide>(&mut bd, &ports, "vein carbon dioxide", &renewal, ans, cls)?;
        if burns {
            let f_sp = bd.parameter(key("fixture.feed-speed"), Admissible::nonnegative());
            restoring::<Glucose>(
                &mut bd,
                &ports,
                "glucose feed",
                "fixture.glucose-set",
                into,
                &f_sp,
                cls,
            )?;
            restoring::<FattyAcids>(
                &mut bd,
                &ports,
                "fatty acid feed",
                "fixture.fatty-acid-set",
                into,
                &f_sp,
                cls,
            )?;
            let w_sp = bd.parameter(key("fixture.cell-water-speed"), Admissible::nonnegative());
            restoring::<Water>(
                &mut bd,
                &ports,
                "cell water out",
                "fixture.cell-water-set",
                out,
                &w_sp,
                cls,
            )?;
        }
        b.add(bd.finish());
        b.compile()
    })
}

fn solved(content: f64, co2_p: f64) -> Speciated {
    let (mut lo, mut hi) = (-30.0, 15.0);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if speciated(Point {
            ln_over_p50: mid,
            co2_p,
        })
        .oxygen_content
            < content
        {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    speciated(Point {
        ln_over_p50: 0.5 * (lo + hi),
        co2_p,
    })
}

fn solved_both(content: f64, total: f64) -> Speciated {
    let (mut lo, mut hi) = (1.0, 200.0);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if solved(content, mid).carbon_dioxide_total < total {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    solved(content, 0.5 * (lo + hi))
}

#[derive(Clone, Copy, Debug)]
struct Fields {
    oxygen_pressure: f64,
    saturation: f64,
    bicarbonate: f64,
    acidity: f64,
}

#[derive(Clone, Copy, Debug)]
struct Start {
    plasma: Speciated,
    guess: Fields,
    arterial: Speciated,
    renewal: f64,
    demand: f64,
    oxygen_reach: f64,
    cell_conductance: f64,
    cell_lactate: f64,
    stated_debt: f64,
    debt_share: f64,
}
impl Start {
    fn at(plasma: Speciated) -> Self {
        Self {
            plasma,
            guess: Fields {
                oxygen_pressure: plasma.oxygen_pressure,
                saturation: plasma.saturation,
                bicarbonate: plasma.bicarbonate,
                acidity: plasma.acidity,
            },
            arterial: speciated(ARTERIAL),
            renewal: RENEWAL,
            demand: DEMAND,
            oxygen_reach: DEMAND / CELL_P_AT_DEMAND,
            cell_conductance: used() / HEAD,
            cell_lactate: 0.0,
            stated_debt: 0.0,
            debt_share: DEBT_SHARE,
        }
    }
    fn cold(plasma: Speciated) -> Self {
        Self {
            guess: Fields {
                oxygen_pressure: 1.0,
                saturation: 0.01,
                bicarbonate: 1.0,
                acidity: 7.0,
            },
            ..Self::at(plasma)
        }
    }
}

fn guess(row: RowKind, start: Start) -> f64 {
    let settled = speciated(VENOUS);
    let sp_idx = |sp| SPACES.iter().position(|&s| s == sp).unwrap();
    let tissue =
        |r: f64, h: f64| CO2_SOLUBILITY * (1.0 + r) * (settled.carbon_dioxide_pressure + h * CO2_HEAD);
    match row {
        RowKind::Amount {
            species: Species::Glucose,
            ..
        } => GLUCOSE_SET,
        RowKind::Amount {
            species: Species::FattyAcids,
            ..
        } => FAT_SET,
        RowKind::Amount {
            species: Species::Energy,
            ..
        } => 0.0,
        RowKind::Amount {
            species: Species::Lactate,
            space: Space::Cells,
            ..
        } => start.cell_lactate,
        RowKind::Amount {
            species, space: at, ..
        } => {
            WATER[sp_idx(at)]
                * match (species, at) {
                    (Species::Water, _) => 1.0,
                    (Species::Hemoglobin, _) => HEMOGLOBIN,
                    (Species::Oxygen, Space::Plasma) => start.plasma.oxygen_content,
                    (Species::Oxygen, Space::Interstitium) => SOLUBILITY * (settled.oxygen_pressure - HEAD),
                    (Species::Oxygen, _) => SOLUBILITY * (settled.oxygen_pressure - 2.0 * HEAD),
                    (Species::CarbonDioxide, Space::Plasma) => start.plasma.carbon_dioxide_total,
                    (Species::CarbonDioxide, Space::Interstitium) => tissue(BUFFER_RATIOS.0, 1.0),
                    (Species::CarbonDioxide, _) => tissue(BUFFER_RATIOS.1, 2.0),
                    (ion, _) => IONS.iter().find(|&&(n, ..)| n == ion).unwrap().1,
                }
        }
        RowKind::Algebraic(slot) => match slot.law.local {
            "oxygen partial pressure" | "gas gap" => start.guess.oxygen_pressure,
            "oxygen saturation" => start.guess.saturation,
            "bicarbonate" => start.guess.bicarbonate,
            "acidity" => start.guess.acidity,
            "oxygen_debt_per_bed" => 0.0,
            _ => panic!("no start for {row:?}"),
        },
        other => panic!("no start for {other:?}"),
    }
}

fn declares(body: &CompiledBody, key: &'static str) -> bool {
    let key = ParameterKey::new(key);
    body.parameters().iter().any(|s| s.key() == key)
}

fn packet(body: &CompiledBody, start: Start) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    packet_from(body, start, |r| guess(r, start))
}

fn packet_from(
    body: &CompiledBody,
    start: Start,
    guesses: impl Fn(RowKind) -> f64,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    fn set<U: Dimension>(
        p: &mut ParameterPacket<SyntheticFixture>,
        k: &'static str,
        b: Binding,
        v: f64,
    ) -> Result<(), AdmissionError> {
        p.synthetic(ParameterKey::new(k), b, Measure::<U>::new(v)?, NOTE)
    }
    let (body_wide, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    type Sol = Quotient<Concentration<Oxygen>, Pressure>;
    type Dis = Quotient<Concentration<CarbonDioxide>, Pressure>;
    type PerAcid<Q> = Quotient<Concentration<Charge>, Concentration<Q>>;
    for k in ["bc.oxygen-solubility", "mt.tissue-oxygen-solubility"] {
        set::<Sol>(&mut packet, k, body_wide, SOLUBILITY)?;
    }
    set::<Quotient<Concentration<Oxygen>, Concentration<Hemoglobin>>>(
        &mut packet,
        "bc.heme-oxygen",
        body_wide,
        HEME,
    )?;
    for k in [
        "bc.carbon-dioxide-solubility",
        "mt.tissue-carbon-dioxide-solubility",
    ] {
        set::<Dis>(&mut packet, k, body_wide, CO2_SOLUBILITY)?;
    }
    for (k, v) in [
        ("bc.p50", P50),
        ("bc.hill-reach", HILL.2),
        ("bc.standard-carbon-dioxide", BY_CO2_STD),
        ("bc.carbon-dioxide-scale", BY_CO2_SCALE),
    ] {
        set::<Pressure>(&mut packet, k, body_wide, v)?;
    }
    let ([c1, c2, c3], [q1, q2]) = (BY_ACIDITY_CUBIC, BY_CO2_QUAD);
    for (k, v) in [
        ("bc.hill-ceiling", HILL.0),
        ("bc.hill-fall", HILL.1),
        ("bc.standard-acidity", BY_ACIDITY_STD),
        ("bc.p50-acidity-1", c1),
        ("bc.p50-acidity-2", c2),
        ("bc.p50-acidity-3", c3),
        ("bc.p50-carbon-dioxide-1", q1),
        ("bc.p50-carbon-dioxide-2", q2),
        ("bc.pk", PK),
        ("bc.ln-ten", LN_10),
        ("mt.interstitial-buffer-ratio", BUFFER_RATIOS.0),
        ("mt.cell-buffer-ratio", BUFFER_RATIOS.1),
    ] {
        set::<Dimensionless>(&mut packet, k, body_wide, v)?;
    }
    set::<Concentration<Charge>>(&mut packet, "bc.strong-ion-offset", body_wide, STRONG_ION_OFFSET)?;
    set::<Quotient<Concentration<CarbonDioxide>, Concentration<Charge>>>(
        &mut packet,
        "bc.bicarbonate-per-charge",
        body_wide,
        1.0,
    )?;
    set::<Concentration<Albumin>>(&mut packet, "bc.plasma-albumin", body_wide, ALBUMIN.0)?;
    set::<Concentration<Phosphate>>(&mut packet, "bc.plasma-phosphate", body_wide, PHOSPHATE.0)?;
    set::<PerAcid<Albumin>>(&mut packet, "bc.albumin-slope", body_wide, ALBUMIN.1)?;
    set::<PerAcid<Albumin>>(&mut packet, "bc.albumin-offset", body_wide, ALBUMIN.2)?;
    set::<PerAcid<Phosphate>>(&mut packet, "bc.phosphate-slope", body_wide, PHOSPHATE.1)?;
    set::<PerAcid<Phosphate>>(&mut packet, "bc.phosphate-offset", body_wide, PHOSPHATE.2)?;
    set::<PerAcid<Hemoglobin>>(&mut packet, "bc.hemoglobin-slope", body_wide, HB_CHARGE.0)?;
    set::<PerAcid<Hemoglobin>>(&mut packet, "bc.hemoglobin-offset", body_wide, HB_CHARGE.1)?;
    set::<Quotient<Concentration<CarbonDioxide>, Concentration<Hemoglobin>>>(
        &mut packet,
        "bc.carbamino-sites",
        body_wide,
        CARBAMINO.0,
    )?;
    set::<Concentration<CarbonDioxide>>(&mut packet, "bc.carbamino-half", body_wide, CARBAMINO.1)?;
    set::<Concentration<CarbonDioxide>>(&mut packet, "bc.carbamino-half-rise", body_wide, CARBAMINO.2)?;
    set::<Conductance<Oxygen>>(&mut packet, "mt.wall-oxygen-conductance", beds, used() / HEAD)?;
    set::<Conductance<Oxygen>>(
        &mut packet,
        "mt.cell-oxygen-conductance",
        beds,
        start.cell_conductance,
    )?;
    for k in [
        "mt.wall-carbon-dioxide-conductance",
        "mt.cell-carbon-dioxide-conductance",
    ] {
        set::<Conductance<CarbonDioxide>>(&mut packet, k, beds, made() / CO2_HEAD)?;
    }
    let fl = flow(start.renewal);
    set::<Rate<Oxygen>>(
        &mut packet,
        "fixture.arterial-oxygen",
        body_wide,
        fl * start.arterial.oxygen_content,
    )?;
    set::<Rate<CarbonDioxide>>(
        &mut packet,
        "fixture.arterial-carbon-dioxide",
        body_wide,
        fl * start.arterial.carbon_dioxide_total,
    )?;
    if declares(body, "mt.oxygen-demand") {
        set::<Rate<Oxygen>>(&mut packet, "mt.oxygen-demand", beds, start.demand)?;
        set::<Conductance<Oxygen>>(&mut packet, "mt.oxygen-reach", beds, start.oxygen_reach)?;
        set::<Dimensionless>(&mut packet, "mt.oxygen-rate-width-share", beds, WIDTH_SHARE)?;
        set::<Dimensionless>(&mut packet, "mt.glucose-share", beds, GLUCOSE_SHARE)?;
        set::<Rate<Dimensionless>>(&mut packet, "mt.bed-heat-speed", beds, BED_HEAT_SPEED)?;
        set::<Quotient<Glucose, Oxygen>>(
            &mut packet,
            "mt.glucose-per-oxygen-short",
            beds,
            GLUCOSE_PER_O2_SHORT,
        )?;
        set::<Rate<Dimensionless>>(&mut packet, "mt.lactate-burn-speed", beds, LACTATE_BURN_SPEED)?;
        set::<Pressure>(&mut packet, "mt.lactate-burn-half-pressure", beds, LACTATE_HALF_P)?;
        set::<Quotient<Oxygen, Lactate>>(&mut packet, "mt.oxygen-per-lactate", beds, OXYGEN_PER_LACTATE)?;
        set::<Rate<Dimensionless>>(&mut packet, "fixture.feed-speed", body_wide, FEED_SPEED)?;
        set::<Glucose>(&mut packet, "fixture.glucose-set", body_wide, GLUCOSE_SET)?;
        set::<FattyAcids>(&mut packet, "fixture.fatty-acid-set", body_wide, FAT_SET)?;
        set::<Water>(&mut packet, "fixture.cell-water-set", body_wide, WATER[2])?;
        set::<Rate<Dimensionless>>(
            &mut packet,
            "fixture.cell-water-speed",
            body_wide,
            CELL_WATER_SPEED,
        )?;
    } else {
        set::<Rate<Oxygen>>(&mut packet, "fixture.oxygen-use", body_wide, used())?;
        set::<Rate<CarbonDioxide>>(&mut packet, "fixture.carbon-dioxide-made", body_wide, made())?;
    }
    set::<Rate<Dimensionless>>(&mut packet, "fixture.renewal", body_wide, start.renewal)?;
    if declares(body, "fixture.debt-half") {
        set::<Dimensionless>(&mut packet, "fixture.debt-share", body_wide, start.debt_share)?;
        set::<Oxygen>(
            &mut packet,
            "fixture.debt-half",
            body_wide,
            start.demand * DEBT_HALF_TIME,
        )?;
    }
    if declares(body, "fixture.oxygen-per-lactate") {
        set::<Quotient<Oxygen, Lactate>>(
            &mut packet,
            "fixture.oxygen-per-lactate",
            body_wide,
            OXYGEN_PER_LACTATE,
        )?;
    }
    if declares(body, "fixture.stated-debt") {
        set::<Oxygen>(&mut packet, "fixture.stated-debt", body_wide, start.stated_debt)?;
    }
    packet.start_rest(body, guesses, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

fn admit<'m>(
    body: &'m CompiledBody,
    core: &'m ng_solver::Core,
    store: &'m MemoryStore,
    packet: ParameterPacket<SyntheticFixture>,
) -> Result<Session<'m, Running>, InitializationFailure> {
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    Ok(admit_solved(body, packet, BoundaryPort::new(Vec::new())?, core, &lens, store)?.session)
}

fn admitted<'m>(
    body: &'m CompiledBody,
    core: &'m ng_solver::Core,
    store: &'m MemoryStore,
    start: Start,
) -> Result<Session<'m, Running>, InitializationFailure> {
    admit(body, core, store, packet(body, start)?)
}

fn value(body: &CompiledBody, s: &Session<'_, Running>, kind: RowKind) -> f64 {
    let row = body.rows().iter().find(|r| r.kind() == kind).unwrap();
    f64::from_bits(s.record().accepted().value(row.id()).bits()[0])
}

fn field(local: &'static str) -> Result<RowKind, AdmissionError> {
    let owner = if SPECIATION.contains(&local) {
        BloodChemistry::CARD
    } else {
        Metabolism::CARD
    };
    Ok(RowKind::Algebraic(Slot {
        law: law(owner, local),
        at: Context::Site(bed_site()?),
    }))
}

fn amount(species: Species, space: Space) -> Result<RowKind, AdmissionError> {
    Ok(RowKind::Amount {
        site: bed_site()?,
        species,
        space,
    })
}

fn fields(body: &CompiledBody, s: &Session<'_, Running>) -> Result<Fields, AdmissionError> {
    Ok(Fields {
        oxygen_pressure: value(body, s, field("oxygen partial pressure")?),
        saturation: value(body, s, field("oxygen saturation")?),
        bicarbonate: value(body, s, field("bicarbonate")?),
        acidity: value(body, s, field("acidity")?),
    })
}

fn after<'m>(s: Session<'m, Running>, seconds: u64) -> Session<'m, Running> {
    run_until(s, SimTime::from_ns(seconds * SECOND)).unwrap_or_else(|st| panic!("{:?}", st.fault()))
}

fn settling<'m>(
    body: &'m CompiledBody,
    core: &'m ng_solver::Core,
    store: &'m MemoryStore,
) -> Result<Session<'m, Running>, InitializationFailure> {
    Ok(after(
        admitted(body, core, store, Start::at(speciated(ARTERIAL)))?,
        SETTLED_S,
    ))
}

fn rest_of(body: &CompiledBody, s: &Session<'_, Running>) -> Vec<(RowKind, f64)> {
    body.rows()
        .iter()
        .map(|r| (r.kind(), value(body, s, r.kind())))
        .collect()
}

fn settled(body: &CompiledBody) -> Result<Vec<(RowKind, f64)>, InitializationFailure> {
    let (core, store) = (solver_core(100), MemoryStore::default());
    Ok(rest_of(body, &settling(body, &core, &store)?))
}

fn readmitted<'m>(
    body: &'m CompiledBody,
    core: &'m ng_solver::Core,
    store: &'m MemoryStore,
    start: Start,
    from: &[(RowKind, f64)],
) -> Result<Session<'m, Running>, InitializationFailure> {
    admit(
        body,
        core,
        store,
        packet_from(body, start, |r| from.iter().find(|&&(k, _)| k == r).unwrap().1)?,
    )
}

fn step_once<'m>(s: Session<'m, Running>) -> Session<'m, Running> {
    match s.step() {
        Step::Accepted(next, _) => next,
        Step::Refused(r) => panic!("refused: {:?}", r.refused().reason()),
        Step::Faulted(f) => panic!("faulted: {:?}", f.fault()),
    }
}

fn tissue_oxygen(body: &CompiledBody, s: &Session<'_, Running>, space: Space) -> Result<f64, AdmissionError> {
    Ok(value(body, s, amount(Species::Oxygen, space)?)
        / value(body, s, amount(Species::Water, space)?)
        / SOLUBILITY)
}

fn oxygen_rate(demand: f64, cell_p: f64) -> f64 {
    let (allowed, w) = (DEMAND / CELL_P_AT_DEMAND * cell_p, WIDTH_SHARE * demand);
    let bent = |fl: f64| {
        let g = demand - fl;
        0.5 * (demand + fl - (g * g + w * w).sqrt())
    };
    bent(allowed) - bent(0.0)
}

fn column_of(body: &CompiledBody, named: LawName) -> ColumnId {
    body.instances()
        .iter()
        .find_map(|i| match i.target() {
            Target::Column(c) if body.columns()[c.index()].origin() == named => Some(c),
            _ => None,
        })
        .unwrap()
}

fn column_rate(body: &CompiledBody, s: &Session<'_, Running>, named: LawName) -> f64 {
    let col = column_of(body, named);
    let view = s.conservation();
    let head = view.head().unwrap();
    let iv = head.interval();
    let (fw, rv) = head.exchange(col);
    let gain = |c: &[Compensated]| f64::from_bits(c[1].bits()[0]) - f64::from_bits(c[0].bits()[0]);
    let ext = gain(&fw.on(iv).unwrap()) - gain(&rv.on(iv).unwrap());
    ext * SECOND as f64 / iv.length_ns() as f64
}

fn extent(body: &CompiledBody, s: &Session<'_, Running>, local: &'static str) -> f64 {
    column_rate(body, s, law(Metabolism::CARD, local))
}

#[derive(Clone, Copy, Debug)]
struct Burned {
    oxygen: f64,
    carbon_dioxide: f64,
    heat: f64,
}

fn burned(body: &CompiledBody, s: &Session<'_, Running>, local: &'static str) -> Burned {
    let named = law(Metabolism::CARD, local);
    let col = column_of(body, named);
    let per_s = column_rate(body, s, named);
    let cnt = |sp: Species| -> f64 {
        body.columns()[col.index()]
            .terms()
            .iter()
            .filter(|&&(r, _)| matches!(body.rows()[r.index()].kind(), RowKind::Amount { species, .. } if species == sp))
            .map(|&(_, c)| c as f64)
            .sum()
    };
    Burned {
        oxygen: -cnt(Species::Oxygen) * per_s,
        carbon_dioxide: cnt(Species::CarbonDioxide) * per_s,
        heat: cnt(Species::Energy) * per_s,
    }
}

fn every_quantity_closes(body: &CompiledBody, s: &Session<'_, Running>, cov_s: u64) -> Certificate {
    let wins = SlidingWindows::new(NonZeroU64::MIN.saturating_add(10 * SECOND - 1), cov_s * SECOND).unwrap();
    struct Unbounded(QuantityId);
    impl Visit for Unbounded {
        type Output = Result<QuantityPolicy, AdmissionError>;
        fn visit<Q: Substance>(self) -> Self::Output {
            QuantityPolicy::new(
                self.0,
                Measure::<Q>::new(0.0)?,
                Measure::new(CLOSURE)?,
                Measure::new(1e9)?,
            )
        }
    }
    let basis = body.conserved_basis();
    let qs = basis
        .ids()
        .map(|q| match q.book() {
            Book::Of(sp) => sp.visit(Unbounded(q)),
            Book::Energy => Species::Energy.visit(Unbounded(q)),
            Book::Element(_) => {
                QuantityPolicy::element(q, Measure::new(0.0)?, Measure::new(CLOSURE)?, Measure::new(1e9)?)
            }
            Book::Charge => QuantityPolicy::charge(q, Measure::new(0.0)?, Measure::new(CLOSURE)?),
        })
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let pol = CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, wins).unwrap();
    certify(&s.conservation(), &pol).unwrap()
}

#[derive(Debug)]
struct Renewed {
    refused: usize,
    refused_again: usize,
    accepted: usize,
}

fn renewed(cells: Cells, start: Start, target_law: LawName) -> Result<Renewed, InitializationFailure> {
    let (body, core, store) = (compiled(cells)?, solver_core(100), MemoryStore::default());
    let mut s = admitted(&body, &core, &store, start)?;
    let mut out = Renewed {
        refused: 0,
        refused_again: 0,
        accepted: 0,
    };
    'run: while s.record().accepted().time().nanoseconds() < SECOND / 10 {
        let (mut att, mut before) = (s.step(), false);
        loop {
            match att {
                Step::Accepted(next, _) => {
                    s = next;
                    out.accepted += 1;
                    let v = s.record().accepted();
                    assert!(
                        body.rows()
                            .iter()
                            .all(|r| f64::from_bits(v.value(r.id()).bits()[0]).is_finite())
                    );
                    break;
                }
                Step::Refused(ret) => {
                    let hit = matches!(
                        ret.refused().reason(),
                        NumericalRefusal::TrialDomain { source }
                            if matches!(
                                body.refusal_sources()[source.index()],
                                RefusalSource::Divisor { law: n } | RefusalSource::LogarithmArgument { law: n } if n == target_law
                            )
                    );
                    out.refused += usize::from(hit);
                    out.refused_again += usize::from(hit && before);
                    before = hit;
                    att = ret.retry();
                }
                Step::Faulted(_) => break 'run,
            }
        }
    }
    Ok(out)
}

#[derive(Debug)]
struct Stressed {
    least: [f64; 3],
    refusals: usize,
    rate: f64,
    expected: f64,
    least_burn: f64,
    most_burn: f64,
}

fn stepped(
    body: &CompiledBody,
    from: &[(RowKind, f64)],
    start: Start,
    cell_p: Option<f64>,
    seconds: u64,
) -> Result<Stressed, InitializationFailure> {
    let cells = amount(Species::Oxygen, Space::Cells)?;
    let held = |row| match cell_p {
        Some(p) if row == cells => SOLUBILITY * p * WATER[2],
        _ => from.iter().find(|&&(k, _)| k == row).unwrap().1,
    };
    let (core, store) = (solver_core(100), MemoryStore::default());
    let mut s = admit(body, &core, &store, packet_from(body, start, held)?)?;
    let mut seen = Stressed {
        least: [f64::INFINITY; 3],
        refusals: 0,
        rate: 0.0,
        expected: 0.0,
        least_burn: f64::INFINITY,
        most_burn: f64::NEG_INFINITY,
    };
    while s.record().accepted().time().nanoseconds() < seconds * SECOND {
        let mut att = s.step();
        loop {
            match att {
                Step::Accepted(next, _) => {
                    s = next;
                    break;
                }
                Step::Refused(r) => {
                    seen.refusals += 1;
                    att = r.retry();
                }
                Step::Faulted(f) => panic!("{:?}", f.fault()),
            }
        }
        let ps = [
            value(body, &s, field("oxygen partial pressure")?),
            tissue_oxygen(body, &s, Space::Interstitium)?,
            tissue_oxygen(body, &s, Space::Cells)?,
        ];
        for (l, p) in seen.least.iter_mut().zip(ps) {
            if p < *l {
                *l = p;
            }
        }
        for loc in ["glucose burn", "fatty acid burn"] {
            let o2 = burned(body, &s, loc).oxygen;
            if o2 < seen.least_burn {
                seen.least_burn = o2;
            }
            if o2 > seen.most_burn {
                seen.most_burn = o2;
            }
        }
    }
    let [gl, fa] = ["glucose burn", "fatty acid burn"].map(|l| burned(body, &s, l));
    seen.rate = gl.oxygen + fa.oxygen;
    seen.expected = oxygen_rate(start.demand, tissue_oxygen(body, &s, Space::Cells)?);
    Ok(seen)
}

struct Marched {
    refusals: usize,
    least: [f64; 3],
    debts: Vec<(f64, f64)>,
    extractions: Vec<f64>,
    flows: Vec<f64>,
    least_rates: [f64; 2],
}

fn march<'m>(
    body: &'m CompiledBody,
    mut s: Session<'m, Running>,
    seconds: u64,
) -> Result<(Session<'m, Running>, Marched), InitializationFailure> {
    let t0 = s.record().accepted().time().nanoseconds();
    let mut seen = Marched {
        refusals: 0,
        least: [f64::INFINITY; 3],
        debts: Vec::new(),
        extractions: Vec::new(),
        flows: Vec::new(),
        least_rates: [f64::INFINITY; 2],
    };
    while s.record().accepted().time().nanoseconds() < t0 + seconds * SECOND {
        let mut att = s.step();
        loop {
            match att {
                Step::Accepted(next, _) => {
                    s = next;
                    break;
                }
                Step::Refused(r) => {
                    seen.refusals += 1;
                    att = r.retry();
                }
                Step::Faulted(f) => panic!("{:?}", f.fault()),
            }
        }
        let ps = [
            value(body, &s, field("oxygen partial pressure")?),
            tissue_oxygen(body, &s, Space::Interstitium)?,
            tissue_oxygen(body, &s, Space::Cells)?,
        ];
        for (l, p) in seen.least.iter_mut().zip(ps) {
            if p < *l {
                *l = p;
            }
        }
        for (l, loc) in seen.least_rates.iter_mut().zip(["glycolysis", "lactate burn"]) {
            let r = extent(body, &s, loc);
            if r < *l {
                *l = r;
            }
        }
        let now = (s.record().accepted().time().nanoseconds() - t0) as f64 / SECOND as f64;
        seen.debts
            .push((now, value(body, &s, field("oxygen_debt_per_bed")?)));
        let art = speciated(ARTERIAL).oxygen_content;
        let pl = value(body, &s, amount(Species::Oxygen, Space::Plasma)?) / WATER[0];
        seen.extractions.push(1.0 - pl / art);
        seen.flows
            .push(column_rate(body, &s, ARTERY_OXYGEN) / (flow(RENEWAL) * art));
    }
    Ok((s, seen))
}

struct ShutBedStep {
    glycolysis: f64,
    lactate_burn: f64,
    debt: f64,
    held: f64,
}

fn stepped_at(
    body: &CompiledBody,
    from_base: &[(RowKind, f64)],
    (demand, cell_p, lactate): (f64, f64, f64),
) -> Result<ShutBedStep, InitializationFailure> {
    let start = Start {
        demand,
        cell_conductance: 0.0,
        cell_lactate: lactate,
        ..Start::at(speciated(ARTERIAL))
    };
    let (o2_row, lac_row) = (
        amount(Species::Oxygen, Space::Cells)?,
        amount(Species::Lactate, Space::Cells)?,
    );
    let mut from = from_base.to_vec();
    for (r, v) in &mut from {
        if *r == o2_row {
            *v = SOLUBILITY * cell_p * WATER[2];
        } else if *r == lac_row {
            *v = lactate;
        }
    }
    let (core, store) = (solver_core(10_000), MemoryStore::default());
    let s = step_once(readmitted(body, &core, &store, start, &from)?);
    Ok(ShutBedStep {
        glycolysis: extent(body, &s, "glycolysis"),
        lactate_burn: extent(body, &s, "lactate burn"),
        debt: value(body, &s, field("oxygen_debt_per_bed")?),
        held: value(body, &s, lac_row),
    })
}

#[test]
fn speciation_meets_its_closed_forms_at_three_points_from_a_cold_guess_and_a_warm_one()
-> Result<(), InitializationFailure> {
    let (body, core, store) = (
        compiled(Cells::HeldUse)?,
        solver_core(100),
        MemoryStore::default(),
    );
    for pt in [
        Point {
            ln_over_p50: -0.5,
            co2_p: 20.0,
        },
        ARTERIAL,
        Point {
            ln_over_p50: 0.5,
            co2_p: 45.0,
        },
    ] {
        let exp = speciated(pt);
        for start in [Start::at(exp), Start::cold(exp)] {
            let s = admitted(&body, &core, &store, start)?;
            let got = fields(&body, &s)?;
            assert!(close(got.oxygen_pressure, exp.oxygen_pressure, 1e-12));
            assert!((got.saturation - exp.saturation).abs() <= 1e-12);
            assert!(close(got.bicarbonate, exp.bicarbonate, 1e-12));
            assert!((got.acidity - exp.acidity).abs() <= 1e-12);
            let unbal = strong_ions() + STRONG_ION_OFFSET - weak(got.acidity) - got.bicarbonate;
            assert!(unbal.abs() <= 1e-12 * STRONG_ION_OFFSET);
            let dis = got.bicarbonate / ten_to(got.acidity - PK);
            let tot = got.bicarbonate + dis + carbamino(dis, got.saturation);
            let held = value(&body, &s, amount(Species::CarbonDioxide, Space::Plasma)?) / WATER[0];
            assert!(close(tot, held, 1e-12));
        }
    }
    let speciates = |b: &CompiledBody| {
        let decl = declares(b, "bc.p50");
        let fs = ["oxygen partial pressure", "acidity"].map(|l| {
            b.rows()
                .iter()
                .any(|r| matches!(r.kind(), RowKind::Algebraic(sl) if sl.law.local == l))
        });
        (decl, fs)
    };
    assert_eq!(speciates(&whole_body()?), (true, [true, true]));
    assert_eq!(speciates(&arena_body()?), (false, [false, false]));
    Ok(())
}

#[test]
fn the_bed_settles_where_the_fick_identity_puts_it() -> Result<(), InitializationFailure> {
    let (body, core, store) = (
        compiled(Cells::HeldUse)?,
        solver_core(100),
        MemoryStore::default(),
    );
    let s = settling(&body, &core, &store)?;
    let (art, ven) = (speciated(ARTERIAL), speciated(VENOUS));
    let o2_c = value(&body, &s, amount(Species::Oxygen, Space::Plasma)?) / WATER[0];
    let co2_c = value(&body, &s, amount(Species::CarbonDioxide, Space::Plasma)?) / WATER[0];
    assert!(close(flow(RENEWAL) * (art.oxygen_content - o2_c), used(), 1e-6));
    assert!(close(
        flow(RENEWAL) * (co2_c - art.carbon_dioxide_total),
        made(),
        1e-6
    ));
    let got = fields(&body, &s)?;
    assert!(close_measured(got.oxygen_pressure, ven.oxygen_pressure, 1e-6));
    assert!((got.acidity - ven.acidity).abs() <= 1e-6);
    assert!(close_measured(got.bicarbonate, ven.bicarbonate, 1e-6));
    let pl_co2 = ven.carbon_dioxide_pressure;
    for (sp, space, idx, div, exp) in [
        (
            Species::Oxygen,
            Space::Interstitium,
            1,
            SOLUBILITY,
            got.oxygen_pressure - HEAD,
        ),
        (
            Species::Oxygen,
            Space::Cells,
            2,
            SOLUBILITY,
            got.oxygen_pressure - 2.0 * HEAD,
        ),
        (
            Species::CarbonDioxide,
            Space::Interstitium,
            1,
            CO2_SOLUBILITY * (1.0 + BUFFER_RATIOS.0),
            pl_co2 + CO2_HEAD,
        ),
        (
            Species::CarbonDioxide,
            Space::Cells,
            2,
            CO2_SOLUBILITY * (1.0 + BUFFER_RATIOS.1),
            pl_co2 + 2.0 * CO2_HEAD,
        ),
    ] {
        let held = value(&body, &s, amount(sp, space)?) / WATER[idx] / div;
        assert!(close(held, exp, 1e-6));
    }

    // Oxygen and CO2 close to the ledger floor through speciation.
    for q in body.conserved_basis().ids() {
        match q.book() {
            Book::Of(_) | Book::Charge => {}
            other => panic!("no element or energy in this fixture: {other:?}"),
        }
    }
    let cert = every_quantity_closes(&body, &s, SETTLED_S);
    for sp in [Species::Oxygen, Species::CarbonDioxide] {
        assert!(cert.results().iter().any(|r| r.quantity().book() == Book::Of(sp)));
    }
    Ok(())
}

#[test]
fn a_saturation_outside_zero_to_one_is_refused_before_carbamino_reads_it() -> Result<(), InitializationFailure>
{
    let (body, core, store) = (
        compiled(Cells::HeldUse)?,
        solver_core(100),
        MemoryStore::default(),
    );
    let pl = speciated(ARTERIAL);
    let _ = admitted(&body, &core, &store, Start::at(pl))?;
    let sat_row = field("oxygen saturation")?;
    for saturation in [-0.25, 1.5] {
        let start = Start {
            guess: Fields {
                saturation,
                ..Start::at(pl).guess
            },
            ..Start::at(pl)
        };
        assert_eq!(
            body.bind(packet(&body, start)?).err(),
            Some(AdmissionError::StartOutsideSet { row: sat_row })
        );
    }

    // Bound share leaving [0, 1] and bicarbonate >= total are refused by law name.
    for (c, p) in [(HEME * HEMOGLOBIN + 1.0, 41.0), (6.0, 7_000.0)] {
        let sp = solved(c, ARTERIAL.co2_p);
        let st = Start {
            guess: Fields {
                oxygen_pressure: p,
                ..Start::at(sp).guess
            },
            ..Start::at(sp)
        };
        assert_eq!(
            admitted(&body, &core, &store, st).err(),
            Some(InitializationFailure::Undefined {
                law: law(BloodChemistry::CARD, "oxygen partial pressure"),
            })
        );
    }
    for bicarbonate in [pl.carbon_dioxide_total, pl.carbon_dioxide_total + 1.0] {
        let st = Start {
            guess: Fields {
                bicarbonate,
                ..Start::at(pl).guess
            },
            ..Start::at(pl)
        };
        assert_eq!(
            admitted(&body, &core, &store, st).err(),
            Some(InitializationFailure::Undefined {
                law: law(BloodChemistry::CARD, "acidity"),
            })
        );
    }

    // Fast renewal domain refusals and capacity crossing.
    let low_co2 = Speciated {
        carbon_dioxide_pressure: ARTERIAL.co2_p,
        carbon_dioxide_total: 1.0,
        ..pl
    };
    for (art, ren, loc) in [
        (solved(30.0, ARTERIAL.co2_p), 1_000.0, "oxygen partial pressure"),
        (low_co2, 10_000.0, "acidity"),
    ] {
        let r = renewed(
            Cells::HeldUse,
            Start {
                arterial: art,
                renewal: ren,
                ..Start::at(pl)
            },
            law(BloodChemistry::CARD, loc),
        )?;
        assert!(r.refused > 0 && r.refused_again > 0);
    }
    let near = renewed(
        Cells::HeldUse,
        Start {
            arterial: low_co2,
            renewal: 100.0,
            ..Start::at(pl)
        },
        law(BloodChemistry::CARD, "acidity"),
    )?;
    assert!(near.accepted > 0);

    let above_st = Start::at(solved(HEME * HEMOGLOBIN + 1.0, ARTERIAL.co2_p));
    let above_s = admitted(&body, &core, &store, above_st)?;
    assert!(close(
        value(&body, &above_s, field("oxygen partial pressure")?),
        above_st.guess.oxygen_pressure,
        1e-9,
    ));

    let content = HEME * HEMOGLOBIN + 2.0;
    let cross_st = Start {
        arterial: Speciated {
            oxygen_pressure: 0.0,
            saturation: 0.0,
            oxygen_content: content,
            ..pl
        },
        ..Start::at(speciated(VENOUS))
    };
    let mut cs = admitted(&body, &core, &store, cross_st)?;
    while cs.record().accepted().time().nanoseconds() < 200 * SECOND {
        cs = step_once(cs);
    }
    let set_o2 = content - used() / flow(RENEWAL);
    let held_o2 = value(&body, &cs, amount(Species::Oxygen, Space::Plasma)?) / WATER[0];
    let exp_pl = solved_both(set_o2, speciated(VENOUS).carbon_dioxide_total);
    assert!(close(held_o2, set_o2, 1e-6));
    assert!(close_measured(
        fields(&body, &cs)?.oxygen_pressure,
        exp_pl.oxygen_pressure,
        1e-6
    ));
    Ok(())
}

#[test]
fn the_bed_at_rest_burns_its_demand() -> Result<(), InitializationFailure> {
    let (body, core, store) = (
        compiled(Cells::Burning)?,
        solver_core(100),
        MemoryStore::default(),
    );
    let s = settling(&body, &core, &store)?;
    let [gl, fa] = ["glucose burn", "fatty acid burn"].map(|l| burned(&body, &s, l));
    assert!(close(gl.oxygen + fa.oxygen, DEMAND, AT_DEMAND));

    // Each burn share, respiratory quotient, heat settling, and zero rest glycolysis/debt.
    let rate = oxygen_rate(DEMAND, tissue_oxygen(&body, &s, Space::Cells)?);
    let (g_sh, f_sh) = (GLUCOSE_SHARE * rate, (1.0 - GLUCOSE_SHARE) * rate);
    for (got, exp) in [
        (gl, (g_sh, g_sh, g_sh / 6.0 * GLUCOSE_ENERGY)),
        (fa, (f_sh, 16.0 / 23.0 * f_sh, f_sh / 23.0 * FAT_ENERGY)),
    ] {
        assert!(
            close(got.oxygen, exp.0, 1e-6)
                && close(got.carbon_dioxide, exp.1, 1e-6)
                && close(got.heat, exp.2, 1e-6)
        );
    }
    let pl_o2 = value(&body, &s, amount(Species::Oxygen, Space::Plasma)?) / WATER[0];
    assert!(close(
        flow(RENEWAL) * (speciated(ARTERIAL).oxygen_content - pl_o2),
        rate,
        1e-6
    ));

    assert!(close(
        GLUCOSE_SHARE + 16.0 * (1.0 - GLUCOSE_SHARE) / 23.0,
        QUOTIENT,
        1e-15
    ));
    assert!(close(
        (gl.carbon_dioxide + fa.carbon_dioxide) / (gl.oxygen + fa.oxygen),
        QUOTIENT,
        1e-12
    ));
    let pl_co2 = value(&body, &s, amount(Species::CarbonDioxide, Space::Plasma)?) / WATER[0];
    let art = speciated(ARTERIAL);
    assert!(close(
        (pl_co2 - art.carbon_dioxide_total) / (art.oxygen_content - pl_o2),
        QUOTIENT,
        1e-6
    ));

    let heat_row = RowKind::Amount {
        site: bed_site()?,
        species: Species::Energy,
        space: Space::Thermal,
    };
    assert!(close(
        value(&body, &s, heat_row),
        (gl.heat + fa.heat) / BED_HEAT_SPEED,
        1e-6
    ));

    let rest_lac = value(&body, &s, amount(Species::Lactate, Space::Cells)?);
    let rest_debt = value(&body, &s, field("oxygen_debt_per_bed")?);
    assert_eq!(extent(&body, &s, "glycolysis"), 0.0);
    assert!((0.0..1e-5).contains(&rest_lac) && close(rest_debt, OXYGEN_PER_LACTATE * rest_lac, 1e-12));

    // Zero demand and tiny positive demand on settled state, plus compile refusals.
    let base = rest_of(&body, &s);
    for (dem, exact_zero) in [(0.0, true), (1e-170, false)] {
        let (c2, s2) = (solver_core(100), MemoryStore::default());
        let st = Start {
            demand: dem,
            ..Start::at(art)
        };
        let step_s = step_once(readmitted(&body, &c2, &s2, st, &base)?);
        for loc in ["glucose burn", "fatty acid burn"] {
            let b = burned(&body, &step_s, loc);
            let arr = [b.oxygen, b.carbon_dioxide, b.heat];
            if exact_zero {
                assert_eq!(arr, [0.0; 3]);
            } else {
                assert!(arr.iter().all(|v| v.is_finite() && *v >= 0.0));
            }
        }
    }
    assert_eq!(
        compiled(Cells::OneMixedBurn).err(),
        Some(AdmissionError::Compile(CompileDefect::UnnamedConservedQuantity {
            law: law(Metabolism::CARD, "mixed burn"),
        }))
    );
    match compiled(Cells::BurningUnderTwoCards).err() {
        Some(AdmissionError::Compile(CompileDefect::ReactionOwnedTwice { laws, site })) => {
            let (m, ms) = (
                law(Metabolism::CARD, "glucose burn"),
                law(Musculoskeletal::CARD, "glucose burn"),
            );
            assert!((laws == [m, ms] || laws == [ms, m]) && site == bed_site()?);
        }
        other => panic!("unexpected {other:?}"),
    }
    Ok(())
}

#[test]
fn the_oxygen_rate_bends_below_a_raised_demand_or_a_halved_flow_with_no_step_refused()
-> Result<(), InitializationFailure> {
    let body = compiled(Cells::Burning)?;
    let base = settled(&body)?;
    for (demand, renewal) in [
        (1.5 * DEMAND, RENEWAL),
        (3.0 * DEMAND, RENEWAL),
        (DEMAND, 0.5 * RENEWAL),
    ] {
        let start = Start {
            demand,
            renewal,
            ..Start::at(speciated(ARTERIAL))
        };
        let seen = stepped(&body, &base, start, None, 300)?;
        assert!(seen.refusals == 0 && seen.least.iter().all(|&l| l > 0.0));
        assert!(close(seen.rate, seen.expected, 1e-6) && seen.rate < demand);
    }
    Ok(())
}

#[test]
fn the_oxygen_rate_is_zero_with_no_cell_oxygen_and_never_runs_a_burn_backward()
-> Result<(), InitializationFailure> {
    let body = compiled(Cells::Burning)?;
    let base = settled(&body)?;
    for (cell_p, demand) in [(0.0, DEMAND), (1e-3, DEMAND), (0.0, 0.0), (1e-3, 0.0)] {
        let start = Start {
            demand,
            cell_conductance: 0.0,
            ..Start::at(speciated(ARTERIAL))
        };
        let seen = stepped(&body, &base, start, Some(cell_p), 20)?;
        assert!(seen.refusals == 0 && seen.least_burn >= 0.0 && seen.least[2] >= 0.0);
        if cell_p == 0.0 || demand == 0.0 {
            assert_eq!(seen.most_burn, 0.0);
        } else {
            assert!(seen.least[2] < cell_p);
        }
    }
    Ok(())
}

#[test]
fn an_abundant_oxygen_reach_preserves_the_beds_demand() -> Result<(), InitializationFailure> {
    let body = compiled(Cells::Burning)?;
    let base = settled(&body)?;
    let start = Start {
        oxygen_reach: 1e20,
        ..Start::at(speciated(ARTERIAL))
    };
    let (core, store) = (solver_core(100), MemoryStore::default());
    let s = step_once(readmitted(&body, &core, &store, start, &base)?);
    assert!(tissue_oxygen(&body, &s, Space::Cells)? > 1.0);
    let rate: f64 = ["glucose burn", "fatty acid burn"]
        .map(|l| burned(&body, &s, l).oxygen)
        .iter()
        .sum();
    assert!(close(rate, start.demand, AT_DEMAND));
    Ok(())
}

fn prog_items<'a>(listing: &'a str, label: &str) -> Vec<&'a str> {
    let start = listing.find(label).unwrap() + label.len();
    let (mut depth, mut from, mut out) = (0, start, Vec::new());
    for (at, c) in listing[start..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                out.push(listing[from..start + at].trim());
                break;
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(listing[from..start + at].trim());
                from = start + at + 1;
            }
            _ => {}
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

fn speciation_readers(body: &CompiledBody) -> BTreeSet<(String, &'static str)> {
    let fmt_law = |o: &str, l: &str| format!("LawName {{ owner: {o:?}, local: {l:?} }}");
    let co2_f = fmt_law(BloodChemistry::CARD, CarbonDioxidePartialPressure::NAME);
    let mut readers = BTreeSet::new();
    for prog in body.programs() {
        let lst = format!("{prog:?}");
        let owner = lst
            .split("owner: \"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap();
        if owner == BloodChemistry::CARD {
            continue;
        }
        let written: Vec<&str> = prog_items(&lst, "origins: [")
            .into_iter()
            .filter(|o| o.ends_with(&format!("{co2_f})")))
            .filter_map(|o| o.trim_start_matches('(').split(',').next())
            .collect();
        if !written.is_empty() {
            readers.insert((owner.to_string(), CarbonDioxidePartialPressure::NAME));
        }
        for (at, op) in prog_items(&lst, "ops: [").into_iter().enumerate() {
            let idx = at.to_string();
            for q in SPECIATION {
                if op.contains(&format!("Field({})", fmt_law(BloodChemistry::CARD, q)))
                    && !written.contains(&idx.as_str())
                {
                    readers.insert((owner.to_string(), q));
                }
            }
        }
    }
    readers
}

#[test]
fn blood_chemistry_alone_states_speciation_and_names_the_explicit_fields_ops()
-> Result<(), InitializationFailure> {
    let fmt_law = |o: &str, l: &str| format!("LawName {{ owner: {o:?}, local: {l:?} }}");
    let (once, whole) = (compiled(Cells::HeldUse)?, whole_body()?);
    for (body, sites) in [(&once, 1), (&whole, 12)] {
        for q in SPECIATION {
            let owners: Vec<&str> = body
                .rows()
                .iter()
                .filter_map(|r| match r.kind() {
                    RowKind::Algebraic(sl) if sl.law.local == q => Some(sl.law.owner),
                    _ => None,
                })
                .collect();
            let rows = if q == CarbonDioxidePartialPressure::NAME {
                0
            } else {
                sites
            };
            assert_eq!(owners, vec![BloodChemistry::CARD; rows]);
        }
        let listings: Vec<String> = body.programs().iter().map(|p| format!("{p:?}")).collect();
        let co2_f = fmt_law(BloodChemistry::CARD, CarbonDioxidePartialPressure::NAME);
        assert!(listings.iter().filter(|l| l.contains(&co2_f)).count() >= 3);
        assert!(!listings.iter().any(|l| l.contains(&format!("Field({co2_f})"))));
        for q in SPECIATION {
            let stand_in = fmt_law(Metabolism::CARD, q);
            assert!(!listings.iter().any(|l| l.contains(&stand_in)));
        }
    }

    let wired: BTreeSet<(String, &'static str)> = SPECIATION_READERS
        .iter()
        .flat_map(|r| r.wired.iter().map(move |rd| (r.reader.to_string(), rd.quantity)))
        .collect();
    let mt_only = wired
        .iter()
        .filter(|(r, _)| r == Metabolism::CARD)
        .cloned()
        .collect();
    assert_eq!(speciation_readers(&once), mt_only);
    assert_eq!(speciation_readers(&whole), wired);

    let twice = compiled(Cells::SecondReader)?;
    assert_eq!(twice.rows().len(), once.rows().len() + 1);
    let low = speciated(Point {
        ln_over_p50: 0.1,
        co2_p: 50.0,
    });
    let r = renewed(
        Cells::SecondReader,
        Start {
            arterial: low,
            renewal: 100.0,
            ..Start::at(speciated(VENOUS))
        },
        law(Metabolism::CARD, "gas gap"),
    )?;
    assert!(r.refused > 0 && r.refused_again > 0);
    Ok(())
}

#[test]
fn glycolysis_lactates_burn_and_the_debt_meet_their_forms_and_their_zeros()
-> Result<(), InitializationFailure> {
    let body = compiled(Cells::Burning)?;
    let col_terms = |loc: &'static str| {
        let col = body
            .columns()
            .iter()
            .find(|c| c.origin() == law(Metabolism::CARD, loc))
            .unwrap();
        let mut ts: Vec<(Species, i64)> = col
            .terms()
            .iter()
            .map(|&(r, c)| match body.rows()[r.index()].kind() {
                RowKind::Amount { species, .. } => (species, c),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        ts.sort_by_key(|(sp, _)| format!("{sp:?}"));
        ts
    };
    assert_eq!(
        col_terms("glycolysis"),
        vec![
            (Species::Energy, 10_000),
            (Species::Glucose, -1),
            (Species::Lactate, 2)
        ]
    );
    let lb = col_terms("lactate burn");
    assert_eq!(
        lb,
        vec![
            (Species::CarbonDioxide, 3),
            (Species::Energy, 45_000),
            (Species::Lactate, -1),
            (Species::Oxygen, -3),
            (Species::Water, 3),
        ]
    );
    let per = |species| {
        lb.iter()
            .find(|(of, _)| *of == species)
            .map(|(_, count)| *count as f64)
    };
    assert_eq!(
        per(Species::Oxygen)
            .zip(per(Species::Lactate))
            .map(|(o, l)| o / l),
        Some(OXYGEN_PER_LACTATE),
        "the debt's oxygen to each lactate is the burn's own"
    );

    let base = settled(&body)?;
    for (pt, sp_r, b_r) in [
        ((DEMAND, 0.0, 80.0), GLUCOSE_PER_O2_SHORT * DEMAND, 0.0),
        ((DEMAND, 60.0, 0.0), 0.0, 0.0),
    ] {
        let m = stepped_at(&body, &base, pt)?;
        assert_eq!((m.glycolysis, m.lactate_burn), (sp_r, b_r));
    }
    for lac in [0.0, 10.0, 100.0] {
        let m = stepped_at(&body, &base, (DEMAND, 0.0, lac))?;
        let exp = OXYGEN_PER_LACTATE * m.held;
        assert!((m.debt - exp).abs() <= 1e-9 * (1.0 + exp));
    }
    let (core, store) = (solver_core(100), MemoryStore::default());
    let raised = Start {
        demand: 3.0 * DEMAND,
        ..Start::at(speciated(ARTERIAL))
    };
    let (s, seen_60) = march(&body, readmitted(&body, &core, &store, raised, &base)?, 60)?;
    assert!(seen_60.least_rates[0] > 0.0);
    let cert = every_quantity_closes(&body, &s, 60);
    let books: Vec<Book> = cert.results().iter().map(|r| r.quantity().book()).collect();
    for bk in [
        Book::Element(Element::Carbon),
        Book::Element(Element::Hydrogen),
        Book::Element(Element::Oxygen),
        Book::Energy,
        Book::Charge,
    ] {
        assert!(books.contains(&bk));
    }
    let (s, _) = march(&body, s, 60)?;
    let p = tissue_oxygen(&body, &s, Space::Cells)?;
    let h = value(&body, &s, amount(Species::Lactate, Space::Cells)?);
    let raw_gap = raised.demand - oxygen_rate(raised.demand, p);
    let gap = if raw_gap > 0.0 { raw_gap } else { 0.0 };
    let exp_sp = GLUCOSE_PER_O2_SHORT * gap;
    let exp_lb = LACTATE_BURN_SPEED * h * p / (p + LACTATE_HALF_P);
    for (m, e) in [
        (extent(&body, &s, "glycolysis"), exp_sp),
        (extent(&body, &s, "lactate burn"), exp_lb),
    ] {
        assert!(e > 0.0 && close(m, e, 1e-5));
    }

    // Debt buildup & repayment under BODY_REACH vs REACH_AT_TEN.
    for (dem, ren, reach, builds) in [
        (1.5 * DEMAND, RENEWAL, BODY_REACH, true),
        (2.0 * DEMAND, RENEWAL, BODY_REACH, true),
        (3.0 * DEMAND, RENEWAL, BODY_REACH, true),
        (DEMAND, 0.5 * RENEWAL, BODY_REACH, true),
        (DEMAND, 0.25 * RENEWAL, BODY_REACH, true),
        (1.5 * DEMAND, RENEWAL, REACH_AT_TEN, false),
        (DEMAND, 0.5 * RENEWAL, REACH_AT_TEN, false),
    ] {
        let (c1, s1) = (solver_core(100), MemoryStore::default());
        let st = Start {
            demand: dem,
            renewal: ren,
            oxygen_reach: reach,
            ..Start::at(speciated(ARTERIAL))
        };
        let (end, stress) = march(&body, readmitted(&body, &c1, &s1, st, &base)?, 120)?;
        let built = value(&body, &end, field("oxygen_debt_per_bed")?);
        let at_end = rest_of(&body, &end);
        let (c2, s2) = (solver_core(100), MemoryStore::default());
        let back = Start {
            oxygen_reach: reach,
            ..Start::at(speciated(ARTERIAL))
        };
        let (_, repay) = march(&body, readmitted(&body, &c2, &s2, back, &at_end)?, 300)?;
        assert!(stress.refusals == 0 && repay.refusals == 0);
        assert!(stress.least.iter().chain(&repay.least).all(|&l| l > 0.0));
        assert!(
            stress
                .least_rates
                .iter()
                .chain(&repay.least_rates)
                .all(|&l| l >= 0.0)
        );
        if builds {
            let first = repay.debts[0].1;
            assert!(built > 1e-3 && repay.debts.iter().any(|&(_, d)| d <= 0.1 * first));
        } else {
            assert!(built < 1e-6);
        }
    }
    Ok(())
}

#[test]
fn the_beds_resistance_meets_its_form_at_no_debt_a_hair_under_none_and_its_half()
-> Result<(), InitializationFailure> {
    let (plain, stated) = (compiled(Cells::HeldUse)?, compiled(Cells::HeldUseAtAStatedDebt)?);
    let rest = Start::at(speciated(ARTERIAL));
    let (c1, s1, c2, s2) = (
        solver_core(100),
        MemoryStore::default(),
        solver_core(100),
        MemoryStore::default(),
    );
    let without = after(admitted(&plain, &c1, &s1, rest)?, 1);
    let at_none = after(admitted(&stated, &c2, &s2, rest)?, 1);
    for r in plain.rows() {
        assert_eq!(
            value(&plain, &without, r.kind()).to_bits(),
            value(&stated, &at_none, r.kind()).to_bits()
        );
    }
    for debt in [0.0, -1e-29, DEBT_HALF] {
        let share = (DEBT_HALF + (debt - DEBT_SHARE * debt)) / (debt + DEBT_HALF);
        let (c, st) = (solver_core(100), MemoryStore::default());
        let s = after(
            admitted(
                &stated,
                &c,
                &st,
                Start {
                    stated_debt: debt,
                    ..rest
                },
            )?,
            SETTLED_S,
        );
        let held = value(&stated, &s, amount(Species::Oxygen, Space::Plasma)?);
        let exp = WATER[0] * speciated(ARTERIAL).oxygen_content - share * used() / RENEWAL;
        assert!(close(held, exp, 1e-6));
    }
    Ok(())
}

#[test]
fn a_full_debt_share_keeps_a_positive_resistance_at_finite_debt() -> Result<(), InitializationFailure> {
    let (plain, stated) = (compiled(Cells::HeldUse)?, compiled(Cells::HeldUseAtAStatedDebt)?);
    let rest = Start::at(speciated(ARTERIAL));
    let (c1, s1, c2, s2) = (
        solver_core(100),
        MemoryStore::default(),
        solver_core(100),
        MemoryStore::default(),
    );
    let without = after(admitted(&plain, &c1, &s1, rest)?, 1);
    let debt = 1e16;
    let start = Start {
        stated_debt: debt,
        debt_share: 1.0,
        renewal: rest.renewal * (DEBT_HALF / (debt + DEBT_HALF)),
        ..rest
    };
    let with = after(admitted(&stated, &c2, &s2, start)?, 1);
    let (exp, deliv) = (
        column_rate(&plain, &without, ARTERY_OXYGEN),
        column_rate(&stated, &with, ARTERY_OXYGEN),
    );
    assert!(exp > 0.0 && close(deliv, exp, 1e-10));
    Ok(())
}

#[test]
fn the_closed_loops_half_response_uses_the_beds_stated_demand() -> Result<(), InitializationFailure> {
    let body = compiled(Cells::BurningInTheLoop)?;
    let base = settled(&body)?;
    let start = Start {
        demand: 3.0 * DEMAND,
        renewal: RENEWAL,
        oxygen_reach: BODY_REACH,
        ..Start::at(speciated(ARTERIAL))
    };
    let (core, store) = (solver_core(100), MemoryStore::default());
    let s = run_until(
        readmitted(&body, &core, &store, start, &base)?,
        SimTime::from_ns(SECOND / 10),
    )
    .unwrap_or_else(|st| panic!("{:?}", st.fault()));
    let debt = value(&body, &s, field("oxygen_debt_per_bed")?);
    let secs = s.conservation().head().unwrap().interval().length_ns() as f64 / SECOND as f64;
    let owed = debt + OXYGEN_PER_LACTATE * extent(&body, &s, "lactate burn") * secs;
    let half = start.demand * DEBT_HALF_TIME;
    let least_res = 1.0 - DEBT_SHARE * owed / (owed + half);
    let most_deliv = flow(start.renewal) * start.arterial.oxygen_content / least_res;
    let deliv = column_rate(&body, &s, ARTERY_OXYGEN);
    assert!(debt > 0.0 && deliv > 0.0 && deliv <= most_deliv * (1.0 + 1e-3));

    // Halving flow response ordering + closed-loop stress settling.
    let half_st = Start {
        renewal: 0.5 * RENEWAL,
        oxygen_reach: BODY_REACH,
        ..Start::at(speciated(ARTERIAL))
    };
    let (ch, sh) = (solver_core(100), MemoryStore::default());
    let (_, seen_h) = march(&body, readmitted(&body, &ch, &sh, half_st, &base)?, 300)?;
    let ts: Vec<f64> = seen_h.debts.iter().map(|&(t, _)| t).collect();
    let ds: Vec<f64> = seen_h.debts.iter().map(|&(_, d)| d).collect();
    let widest = seen_h
        .flows
        .iter()
        .zip(&ds)
        .map(|(&fl, &d)| {
            let share = (DEBT_HALF + (d - DEBT_SHARE * d)) / (d + DEBT_HALF);
            (fl * RENEWAL / half_st.renewal * share - 1.0).abs()
        })
        .fold(0.0_f64, |a, b| if b > a { b } else { a });
    let half_move = |ser: &[f64]| {
        let (f, l) = (ser[0], ser[ser.len() - 1]);
        ts.iter()
            .zip(ser)
            .find(|&(_, &v)| (v - f) / (l - f) >= 0.5)
            .map_or(f64::NAN, |(&t, _)| t)
    };
    let halves = [
        half_move(&seen_h.extractions),
        half_move(&ds),
        half_move(&seen_h.flows),
    ];
    let started = ts
        .iter()
        .zip(&ds)
        .find(|&(_, &d)| d > DEBT_STARTED)
        .map_or(f64::NAN, |(&t, _)| t);
    assert!(seen_h.refusals == 0 && widest < 1e-4);
    assert!(halves[0] < started && started < halves[2] && halves[2] <= halves[1]);

    for (dem, ren) in [
        (DEMAND, 0.5 * RENEWAL),
        (DEMAND, 0.25 * RENEWAL),
        (2.0 * DEMAND, RENEWAL),
        (3.0 * DEMAND, RENEWAL),
    ] {
        let st = Start {
            demand: dem,
            renewal: ren,
            oxygen_reach: BODY_REACH,
            ..Start::at(speciated(ARTERIAL))
        };
        let (c2, s2) = (solver_core(100), MemoryStore::default());
        let (_, sn) = march(&body, readmitted(&body, &c2, &s2, st, &base)?, 900)?;
        let d_ser: Vec<f64> = sn.debts.iter().map(|&(_, d)| d).collect();
        let i800 = sn.debts.iter().position(|&(t, _)| t >= 800.0).unwrap_or(0);
        let still = [&sn.extractions, &d_ser, &sn.flows].map(|ser| {
            let f = ser[0];
            let w = ser
                .iter()
                .map(|&v| (v - f).abs())
                .fold(0.0_f64, |a, b| if b > a { b } else { a });
            ((ser[ser.len() - 1] - ser[i800]) / w).abs()
        });
        assert!(
            sn.refusals == 0 && sn.least.iter().all(|&l| l > 0.0) && sn.least_rates.iter().all(|&l| l >= 0.0)
        );
        assert!(still.iter().all(|&sh| sh < 1e-3));
    }
    Ok(())
}

#[test]
fn burning_lactate_never_makes_a_negative_oxygen_debt() -> Result<(), InitializationFailure> {
    let body = compiled(Cells::Burning)?;
    let base = settled(&body)?;
    for lac in [50.0, 1e-9, 0.0] {
        let m = stepped_at(&body, &base, (DEMAND, 60.0, lac))?;
        assert_eq!(m.glycolysis, 0.0);
        assert!(m.held <= lac && m.debt >= 0.0 && close(m.debt, OXYGEN_PER_LACTATE * m.held, 1e-12));
    }
    Ok(())
}
