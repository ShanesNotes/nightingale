//! The liver's laws, the wall's exchange of the five solutes and the kidney's urea reclaim, each read against its
//! form. Every value is synthetic. The liver's fixture is one liver bed between an artery and a vein, and the
//! kidney's is the slice with urea added to its blood and its urine.

use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::catalog::{CapillaryAndVenousPressure, Defines};
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "liver laws fixture: synthetic";
const ARTERY: &str = "artery";
const VEIN: &str = "vein";
const LIVER: &str = "liver bed";

const FUELS: [Species; 5] = [
    Species::Glucose,
    Species::Lactate,
    Species::Glycerol,
    Species::AminoAcids,
    Species::Urea,
];
const GLUCOSE: usize = 0;
const LACTATE: usize = 1;
const GLYCEROL: usize = 2;
const AMINO: usize = 3;
const UREA: usize = 4;
const CELL_SPECIES: [Species; 8] = [
    Species::Glucose,
    Species::Lactate,
    Species::Glycerol,
    Species::AminoAcids,
    Species::Urea,
    Species::Glycogen,
    Species::Oxygen,
    Species::CarbonDioxide,
];

const CROSSING: [(&str, f64); 4] = [
    ("hp.glucose-crossing", 7.0),
    ("hp.lactate-crossing", 5.0),
    ("hp.glycerol-crossing", 3.0),
    ("hp.amino-acid-crossing", 11.0),
];
const INSULIN: f64 = 0.25;
const GLUCAGON: f64 = 0.625;
const MADE: f64 = 0.0225;
const STORE_MOST: f64 = 800.0;
const STORE_WIDTH: f64 = 0.0125;
const BROKEN: f64 = 0.045;
const BROKEN_HALF: f64 = 96.0;
const BROKEN_INSULIN: f64 = 0.4;
const BROKEN_GLUCAGON: f64 = 1.5;
const FROM_LACTATE: f64 = 0.013;
const LACTATE_GLUCAGON: f64 = 0.8;
const FROM_GLYCEROL: f64 = 0.017;
const GLYCEROL_GLUCAGON: f64 = 1.2;
const AMINO_CLEARANCE: f64 = 0.055;
const OXYGEN_HALF: f64 = 0.002;
const WALL: f64 = 9.5;
const UREA_CROSSING: f64 = 6.0;

const GLUCOSE_ENERGY: f64 = 100_000.0;
const GLYCOGEN_ENERGY: f64 = 101_000.0;
const LACTATE_ENERGY: f64 = 45_000.0;
const GLYCEROL_ENERGY: f64 = 62_000.0;
const AMINO_ENERGY: f64 = 60_000.0;
const UREA_ENERGY: f64 = 20_000.0;

/// What each reaction releases for one of its reference, from its counts and the fixture's contents.
const MADE_HEAT: f64 = (20.0 * GLUCOSE_ENERGY - 19.0 * GLYCOGEN_ENERGY) / 20.0;
const BROKEN_HEAT: f64 = GLYCOGEN_ENERGY - GLUCOSE_ENERGY;
const LACTATE_HEAT: f64 = 3.0 * LACTATE_ENERGY - GLUCOSE_ENERGY;
const GLYCEROL_HEAT: f64 = 2.0 * GLYCEROL_ENERGY - GLUCOSE_ENERGY;
const AMINO_HEAT: f64 = (8.0 * AMINO_ENERGY - 4.0 * UREA_ENERGY - 3.0 * GLUCOSE_ENERGY) / 8.0;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, at()?).id())
}

fn bench() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?).id();
    let artery = map.site::<VesselSegment>(ARTERY, at()?).id();
    let vein = map.site::<VesselSegment>(VEIN, at()?).id();
    let bed = map.site::<CapillaryBed>(LIVER, at()?);
    let liver = bed.id();
    map.serves(&bed, Tissue::Liver);
    for site in [artery, vein, liver] {
        map.contain(root, site);
    }
    map.connect(Network::Vascular, artery, liver);
    map.connect(Network::Vascular, liver, vein);
    map.connect(Network::Vascular, vein, artery);
    map.connect(Network::Lymph, liver, vein);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    fn across_the_wall<Q: Substance>(schema: &mut Schema) {
        schema.carry::<Q, Blood>(Space::Plasma);
        schema.carry::<Q, Blood>(Space::Lumen);
        schema.carry::<Q, CapillaryBed>(Space::Interstitium);
    }
    across_the_wall::<Sodium>(&mut schema);
    across_the_wall::<Potassium>(&mut schema);
    across_the_wall::<Chloride>(&mut schema);
    across_the_wall::<Albumin>(&mut schema);
    across_the_wall::<Glucose>(&mut schema);
    across_the_wall::<Lactate>(&mut schema);
    across_the_wall::<Glycerol>(&mut schema);
    across_the_wall::<AminoAcids>(&mut schema);
    across_the_wall::<Urea>(&mut schema);
    schema.carry::<Glucose, CapillaryBed>(Space::Cells);
    schema.carry::<Lactate, CapillaryBed>(Space::Cells);
    schema.carry::<Glycerol, CapillaryBed>(Space::Cells);
    schema.carry::<AminoAcids, CapillaryBed>(Space::Cells);
    schema.carry::<Urea, CapillaryBed>(Space::Cells);
    schema.carry::<Glycogen, CapillaryBed>(Space::Cells);
    schema.carry::<Oxygen, CapillaryBed>(Space::Cells);
    schema.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
    schema.carry::<Energy, CapillaryBed>(Space::Thermal);
    schema.pool::<Energy>(root, Space::Elastic)?;
    schema.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
    schema.energy_content::<Glycogen>(Measure::new(GLYCOGEN_ENERGY)?)?;
    schema.energy_content::<Lactate>(Measure::new(LACTATE_ENERGY)?)?;
    schema.energy_content::<Glycerol>(Measure::new(GLYCEROL_ENERGY)?)?;
    schema.energy_content::<AminoAcids>(Measure::new(AMINO_ENERGY)?)?;
    schema.energy_content::<Urea>(Measure::new(UREA_ENERGY)?)?;
    assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Hours, 3_600 * SECOND)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let (pressure, blood) = ports.blood_pressure(&mut cv);
        let held =
            cv.site_parameter::<Blood, Pressure>(ParameterKey::new("cv.pressure"), Admissible::finite());
        let value = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&held);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&pressure, value);
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let fallen = ports.gravity_work(&mut cv);
        let paid = cv.edge_kernel(|mut k| {
            let _flow = k.edge_flow();
            let zero = k.zero::<Rate<Energy>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&fallen, paid);
        let fields: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = cv.emit();
        let capillary = cv.site_kernel(|mut k| {
            let value = k.at_site_in(&blood);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&fields.capillary_pressure, capillary);
        let venous = cv.site_kernel(|mut k| {
            let value = k.at_site_in(&blood);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&fields.venous_pressure, venous);
        body.add(cv.finish());

        let (mut hp, ports) = body.hepatic(None)?.parts();
        ng_hepatic::declare(&mut hp, &ports)?;
        body.add(hp.finish());

        let fragment = ng_fluids::declare_in_the_whole_body(body.fluids()?)?;
        body.add(fragment);
        body.compile()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pool {
    Plasma,
    Interstitium,
    Cells,
    Heat,
}
const WET: [Pool; 3] = [Pool::Plasma, Pool::Interstitium, Pool::Cells];

fn pool_of(site: SiteId, space: Space) -> Option<Pool> {
    match (site.key(), space) {
        (LIVER, Space::Plasma) => Some(Pool::Plasma),
        (LIVER, Space::Interstitium) => Some(Pool::Interstitium),
        (LIVER, Space::Cells) => Some(Pool::Cells),
        (LIVER, Space::Thermal) => Some(Pool::Heat),
        _ => None,
    }
}

/// What the liver bed holds of water, of each fuel in each of its three wet pools, and in its cells alone.
#[derive(Clone, Copy)]
struct Point {
    water: [f64; 3],
    held: [[f64; 5]; 3],
    glycogen: f64,
    oxygen: f64,
    carbon_dioxide: f64,
}
impl Point {
    fn base() -> Self {
        Self {
            water: [100.0, 64.0, 160.0],
            held: [
                [0.55, 0.12, 0.03, 0.3, 0.5],
                [0.3, 0.09, 0.025, 0.2, 0.28],
                [0.6, 0.2, 0.05, 0.45, 0.75],
            ],
            glycogen: 300.0,
            oxygen: 0.4,
            carbon_dioxide: 2.0,
        }
    }
    fn bare() -> Self {
        let mut point = Self::base();
        point.held[Pool::Cells as usize] = [0.0; 5];
        (point.glycogen, point.oxygen, point.carbon_dioxide) = (0.0, 0.0, 0.0);
        point
    }
    fn cell(&mut self, species: Species) -> &mut f64 {
        match species {
            Species::Glycogen => &mut self.glycogen,
            Species::Oxygen => &mut self.oxygen,
            Species::CarbonDioxide => &mut self.carbon_dioxide,
            fuel => &mut self.held[Pool::Cells as usize][fuel_at(fuel)],
        }
    }
    fn amount(&self, pool: Pool, species: Species) -> Option<f64> {
        match (pool, species) {
            (Pool::Heat, _) => None,
            (_, Species::Water) => Some(self.water[pool as usize]),
            (Pool::Cells, Species::Glycogen) => Some(self.glycogen),
            (Pool::Cells, Species::Oxygen) => Some(self.oxygen),
            (Pool::Cells, Species::CarbonDioxide) => Some(self.carbon_dioxide),
            _ => (FUELS.iter().position(|&fuel| fuel == species)).map(|at| self.held[pool as usize][at]),
        }
    }
    fn strength(&self, pool: Pool, at: usize) -> f64 {
        self.held[pool as usize][at] / self.water[pool as usize]
    }
}

fn fuel_at(species: Species) -> usize {
    (FUELS.iter().position(|&fuel| fuel == species)).unwrap_or_else(|| panic!("{species:?} is no fuel"))
}

#[derive(Clone, Copy, PartialEq)]
enum Unknown {
    AtTheBed(Pool, Species),
    Elsewhere,
    FlowOrField,
}

struct Layout(Vec<Unknown>);
impl Layout {
    fn of(body: &CompiledBody) -> Self {
        Self(
            (body.rows().iter())
                .map(|row| match row.kind() {
                    RowKind::Amount { site, species, space } => (pool_of(site, space))
                        .map_or(Unknown::Elsewhere, |pool| Unknown::AtTheBed(pool, species)),
                    _ => Unknown::FlowOrField,
                })
                .collect(),
        )
    }
}

fn set<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    stated: &mut Vec<f64>,
    key: &'static str,
    binding: Binding,
    value: f64,
) -> Result<(), AdmissionError> {
    stated.push(value);
    packet.synthetic(ParameterKey::new(key), binding, Measure::<U>::new(value)?, NOTE)
}

fn start(kind: RowKind) -> f64 {
    let base = Point::base();
    match kind {
        RowKind::Amount { site, species, space } => (pool_of(site, space))
            .and_then(|pool| base.amount(pool, species))
            .unwrap_or(match species {
                Species::Water => 400.0,
                Species::Energy => 50.0,
                _ => 2.0,
            }),
        _ => 0.0,
    }
}

fn packet(
    body: &CompiledBody,
    overrides: &[(&str, f64)],
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    let mut stated = Vec::new();
    let (p, s) = (&mut packet, &mut stated);
    let value = |key: &str, stated: f64| {
        (overrides.iter())
            .find(|&&(named, _)| named == key)
            .map_or(stated, |&(_, value)| value)
    };
    let (whole, beds, liver) = (
        Binding::Body,
        Binding::Class(Class::CapillaryBed),
        Binding::Site(site::<CapillaryBed>(LIVER)?),
    );
    for (key, open) in CROSSING {
        set::<Rate<Water>>(p, s, key, whole, open)?;
    }
    for (key, stated) in [
        ("hp.insulin-effect-held", INSULIN),
        ("hp.glucagon-effect-held", GLUCAGON),
        ("hp.glycogen-width", STORE_WIDTH),
        ("hp.breakdown-insulin-gain", BROKEN_INSULIN),
        ("hp.breakdown-glucagon-gain", BROKEN_GLUCAGON),
        ("hp.lactate-glucagon-gain", LACTATE_GLUCAGON),
        ("hp.glycerol-glucagon-gain", GLYCEROL_GLUCAGON),
    ] {
        set::<Dimensionless>(p, s, key, whole, value(key, stated))?;
    }
    set::<Rate<Water>>(p, s, "hp.glycogen-made-clearance", whole, MADE)?;
    set::<Glycogen>(p, s, "hp.glycogen-most", whole, STORE_MOST)?;
    set::<Rate<Glycogen>>(p, s, "hp.glycogen-breakdown-most", whole, BROKEN)?;
    set::<Glycogen>(p, s, "hp.glycogen-breakdown-half", whole, BROKEN_HALF)?;
    set::<Quotient<Rate<Glucose>, Quotient<Lactate, Water>>>(
        p,
        s,
        "hp.glucose-from-lactate",
        whole,
        FROM_LACTATE,
    )?;
    set::<Quotient<Rate<Glucose>, Quotient<Glycerol, Water>>>(
        p,
        s,
        "hp.glucose-from-glycerol",
        whole,
        FROM_GLYCEROL,
    )?;
    set::<Rate<Water>>(p, s, "hp.amino-acid-clearance", whole, AMINO_CLEARANCE)?;
    set::<Quotient<Oxygen, Water>>(p, s, "hp.oxygen-half", whole, OXYGEN_HALF)?;
    let sinusoids = Binding::Network(Network::Vascular);
    set::<Resistance>(p, s, "hp.sinusoid-resistance", sinusoids, 3.5)?;

    set::<Rate<Water>>(p, s, "fl.ion-exchange", beds, WALL)?;
    set::<Rate<Water>>(p, s, "fl.urea-crossing", liver, UREA_CROSSING)?;
    set::<Rate<Water>>(p, s, "fl.albumin-leak", beds, 0.0015)?;
    set::<Dimensionless>(p, s, "fl.albumin-reflection", beds, 0.9)?;
    set::<Conductance<Water>>(p, s, "fl.filtration", beds, 0.3)?;
    set::<Quotient<Pressure, Concentration<Albumin>>>(p, s, "fl.oncotic-slope", whole, 2.75)?;
    set::<Elastance>(p, s, "fl.interstitial-elastance", beds, 0.15)?;
    set::<Volume>(p, s, "fl.interstitial-volume", beds, 40.0)?;
    set::<Quotient<Volume, Albumin>>(p, s, "fl.albumin-volume", whole, 0.001)?;
    let lymph = Binding::Network(Network::Lymph);
    set::<Conductance<Water>>(p, s, "fl.lymph-conductance", lymph, 0.07)?;
    set::<Pressure>(p, s, "fl.lymph-threshold", lymph, -1.25)?;
    set::<Pressure>(p, s, "fl.lymph-width", lymph, 0.35)?;
    if overrides.is_empty() {
        for (at, value) in stated.iter().enumerate() {
            assert!(
                !stated[at + 1..].contains(value),
                "the packet states {value} twice"
            );
        }
    }
    for key in [ARTERY, VEIN] {
        let at = Binding::Site(site::<VesselSegment>(key)?);
        packet.synthetic(
            ParameterKey::new("cv.pressure"),
            at,
            Measure::<Pressure>::new(20.0)?,
            NOTE,
        )?;
    }
    packet.synthetic(
        ParameterKey::new("cv.pressure"),
        liver,
        Measure::<Pressure>::new(20.0)?,
        NOTE,
    )?;
    packet.start_rest(body, start, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

type Rates<'r> = &'r mut dyn FnMut(&[f64]) -> Result<Vec<f64>, String>;

/// With the tangent at zero an amount row's residual is minus the net rate into it, so a law is read with no solve.
/// The read is handed the accepted state, so a fixture moves only the unknowns it names.
struct Probe<F, T> {
    inner: ReferenceIntegrator,
    read: RefCell<Option<F>>,
    out: RefCell<Option<T>>,
}
impl<F: FnOnce(&[f64], Rates<'_>) -> T, T> CoupledSolver for Probe<F, T> {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let read = self.read.borrow_mut().take();
        if let Some(read) = read {
            let start = ticket.at(0)?;
            let mut accepted = problem.workspace();
            let accepted = accepted.unknowns_mut().to_vec();
            let mut rates = |unknowns: &[f64]| -> Result<Vec<f64>, String> {
                let mut workspace = problem.workspace();
                workspace.unknowns_mut().copy_from_slice(unknowns);
                let stage = (problem.evaluate(&workspace.point(start)))
                    .map_err(|failure| format!("the stage does not evaluate: {failure:?}"))?;
                let rates: Vec<f64> = stage.residuals().iter().map(|residual| -residual).collect();
                match rates.iter().all(|rate| rate.is_finite()) {
                    true => Ok(rates),
                    false => Err(String::from("a rate is not finite")),
                }
            };
            *self.out.borrow_mut() = Some(read(&accepted, &mut rates));
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

/// The liver bed, read at a point: every other amount stands where it was admitted, and every flow and field at
/// zero, so no fluid route carries anything.
struct Bed<'a, 'r> {
    layout: &'a Layout,
    accepted: &'a [f64],
    rates: Rates<'r>,
}
impl<'a> Bed<'a, '_> {
    fn unknowns(&self, point: &Point) -> Vec<f64> {
        let rows = self.layout.0.iter().zip(self.accepted);
        rows.map(|(at, &accepted)| match *at {
            Unknown::AtTheBed(pool, species) => point.amount(pool, species).unwrap_or(accepted),
            Unknown::Elsewhere => accepted,
            Unknown::FlowOrField => 0.0,
        })
        .collect()
    }
    fn at(&mut self, point: &Point) -> Read<'a> {
        let unknowns = self.unknowns(point);
        let rates = (self.rates)(&unknowns).unwrap_or_else(|refused| panic!("{refused}"));
        Read {
            layout: self.layout,
            rates,
        }
    }
    fn refuses(&mut self, point: &Point) -> bool {
        let unknowns = self.unknowns(point);
        (self.rates)(&unknowns).is_err()
    }
}

struct Read<'a> {
    layout: &'a Layout,
    rates: Vec<f64>,
}
impl Read<'_> {
    fn rate(&self, pool: Pool, species: Species) -> f64 {
        let at = (self.layout.0.iter()).position(|&at| at == Unknown::AtTheBed(pool, species));
        self.rates[at.unwrap_or_else(|| panic!("no row of {species:?} in {pool:?}"))]
    }
    fn cell(&self, species: Species) -> f64 {
        self.rate(Pool::Cells, species)
    }
    fn heat(&self) -> f64 {
        self.rate(Pool::Heat, Species::Energy)
    }
    /// What crosses from the interstitium into the cells: the wall's exchange cancels between the two outer pools.
    fn crossed(&self, species: Species) -> f64 {
        -(self.rate(Pool::Plasma, species) + self.rate(Pool::Interstitium, species))
    }
    fn across_the_bed(&self, species: Species) -> [f64; 2] {
        let rates = WET.map(|pool| self.rate(pool, species));
        [rates.iter().sum(), rates.iter().map(|rate| rate.abs()).sum()]
    }
}

fn liver<T>(
    overrides: &[(&str, f64)],
    read: impl FnOnce(&mut Bed<'_, '_>) -> T,
) -> Result<T, InitializationFailure> {
    let body = bench()?;
    let layout = Layout::of(&body);
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        read: RefCell::new(Some(move |accepted: &[f64], rates: Rates<'_>| {
            read(&mut Bed {
                layout: &layout,
                accepted,
                rates,
            })
        })),
        out: RefCell::new(None),
    };
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let port = BoundaryPort::new(Vec::new())?;
    let session = admit_solved(&body, packet(&body, overrides)?, port, &probe, &lens, &store)?.session;
    drop(session.step());
    Ok((probe.out.into_inner()).expect("the probe reads the body at its first ticket"))
}

fn close(what: &str, got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-12 * want.abs(),
        "{what}: {got} against {want}"
    );
}

/// For a rate that is a difference of terms: `size` is the sum of their sizes.
fn near(what: &str, got: f64, want: f64, size: f64) {
    assert!((got - want).abs() <= 1e-12 * size, "{what}: {got} against {want}");
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

fn smooth_min(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b - ((a - b) * (a - b) + width * width).sqrt())
}

fn exchange(point: &Point, at: usize) -> f64 {
    WALL * (point.strength(Pool::Plasma, at) - point.strength(Pool::Interstitium, at))
}

fn crossing(point: &Point, at: usize) -> f64 {
    CROSSING[at].1 * (point.strength(Pool::Interstitium, at) - point.strength(Pool::Cells, at))
}

fn urea_crossing(point: &Point) -> f64 {
    UREA_CROSSING * (point.strength(Pool::Interstitium, UREA) - point.strength(Pool::Cells, UREA))
}

/// The share of a burning reaction's rate the cells' oxygen allows, `c_O2 / (K_O + c_O2)`. No research row gives it:
/// it keeps a reaction from drawing oxygen out of a cell that holds none.
fn oxygen(point: &Point) -> f64 {
    point.oxygen / (OXYGEN_HALF * point.water[Pool::Cells as usize] + point.oxygen)
}

/// Research 13: `J_syn = k_syn E_ins c_glc,cell smooth_max(1 - G_L / G_max, 0, w)`.
fn made(point: &Point, insulin: f64) -> f64 {
    let room = smooth_max((STORE_MOST - point.glycogen) / STORE_MOST, 0.0, STORE_WIDTH);
    MADE * point.strength(Pool::Cells, GLUCOSE) * insulin * room * oxygen(point)
}

/// Research 13: `J_brk = k_brk (1 - S_I E_ins)(1 + S_G E_gcg) G_L / (K_G + G_L)`.
fn broken(point: &Point, insulin: f64, glucagon: f64) -> f64 {
    let share = point.glycogen / (BROKEN_HALF + point.glycogen);
    BROKEN * share * (1.0 - BROKEN_INSULIN * insulin) * (1.0 + BROKEN_GLUCAGON * glucagon)
}

/// Research 13: `J_X = k_X c_X,cell (1 + S_G,X E_gcg)`.
fn from_lactate(point: &Point, glucagon: f64) -> f64 {
    let plain = FROM_LACTATE * point.strength(Pool::Cells, LACTATE);
    plain * (1.0 + LACTATE_GLUCAGON * glucagon) * oxygen(point)
}

fn from_glycerol(point: &Point, glucagon: f64) -> f64 {
    let plain = FROM_GLYCEROL * point.strength(Pool::Cells, GLYCEROL);
    plain * (1.0 + GLYCEROL_GLUCAGON * glucagon) * oxygen(point)
}

/// Research 13: `J_aa = k_aa c_aa,cell`.
fn deaminated(point: &Point) -> f64 {
    AMINO_CLEARANCE * point.strength(Pool::Cells, AMINO) * oxygen(point)
}

#[test]
fn each_fuel_crosses_the_liver_cell_membrane_on_its_own_conductance() -> Result<(), InitializationFailure> {
    let mut leaving = Point::base();
    for held in &mut leaving.held[Pool::Cells as usize][..UREA] {
        *held *= 3.0;
    }
    liver(&[], |bed| {
        for (inward, point) in [(true, Point::base()), (false, leaving)] {
            let read = bed.at(&point);
            for (at, species) in FUELS.into_iter().enumerate().take(UREA) {
                let want = crossing(&point, at);
                assert_eq!(want > 0.0, inward, "{species:?} crosses the other way");
                let size = want.abs() + exchange(&point, at).abs();
                near(&format!("{species:?}"), read.crossed(species), want, size);
            }
        }
    })
}

#[test]
fn glycogen_is_made_at_research_13s_form_with_the_held_insulin_effect() -> Result<(), InitializationFailure> {
    let mut lower = None;
    for insulin in [INSULIN, 0.75] {
        let first = liver(&[("hp.insulin-effect-held", insulin)], |bed| {
            let mut first = None;
            for glycogen in [300.0, 796.0, 880.0] {
                let mut point = Point::base();
                point.glycogen = glycogen;
                for fuel in [LACTATE, GLYCEROL, AMINO] {
                    point.held[Pool::Cells as usize][fuel] = 0.0;
                }
                let read = bed.at(&point);
                let (stored, released) = (made(&point, insulin), broken(&point, insulin, GLUCAGON));
                assert!(stored > 0.0, "a store of {glycogen} takes none");
                first.get_or_insert((stored, released));
                let what = |species: &str| format!("{species} at a store of {glycogen}, insulin {insulin}");
                close(
                    &what("carbon dioxide"),
                    read.cell(Species::CarbonDioxide),
                    6.0 / 20.0 * stored,
                );
                close(&what("oxygen"), read.cell(Species::Oxygen), -6.0 / 20.0 * stored);
                let size = stored + released;
                near(
                    &what("glycogen"),
                    read.cell(Species::Glycogen),
                    19.0 / 20.0 * stored - released,
                    size,
                );
                near(
                    &what("water"),
                    read.cell(Species::Water),
                    25.0 / 20.0 * stored - released,
                    2.0 * size,
                );
                let crossed = crossing(&point, GLUCOSE);
                near(
                    &what("glucose"),
                    read.cell(Species::Glucose),
                    crossed - stored + released,
                    crossed.abs() + size,
                );
                near(
                    &what("heat"),
                    read.heat(),
                    MADE_HEAT * stored + BROKEN_HEAT * released,
                    MADE_HEAT * size,
                );
            }
            first
        })?;
        if let (Some((low_stored, low_released)), Some((stored, released))) = (lower, first) {
            assert!(
                stored > low_stored && released < low_released,
                "at the first store, insulin {insulin} makes {stored} against {low_stored} and breaks down {released} against {low_released}"
            );
        }
        lower = first;
    }
    Ok(())
}

#[test]
fn glycogen_is_broken_down_at_research_13s_form_with_both_held_effects() -> Result<(), InitializationFailure>
{
    for (insulin, glucagon) in [(INSULIN, GLUCAGON), (1.0, 0.0), (0.0, 1.0)] {
        let effects = [
            ("hp.insulin-effect-held", insulin),
            ("hp.glucagon-effect-held", glucagon),
        ];
        liver(&effects, |bed| {
            for glycogen in [300.0, BROKEN_HALF, 24.0] {
                let mut point = Point::bare();
                point.glycogen = glycogen;
                let read = bed.at(&point);
                let released = broken(&point, insulin, glucagon);
                let what =
                    |species: &str| format!("{species} at a store of {glycogen}, {insulin}, {glucagon}");
                close(&what("glycogen"), read.cell(Species::Glycogen), -released);
                close(&what("water"), read.cell(Species::Water), -released);
                close(&what("heat"), read.heat(), BROKEN_HEAT * released);
                let crossed = crossing(&point, GLUCOSE);
                near(
                    &what("glucose"),
                    read.cell(Species::Glucose),
                    crossed + released,
                    crossed + released,
                );
            }
        })?;
    }
    Ok(())
}

#[test]
fn glucose_is_made_from_lactate_and_from_glycerol_each_at_research_13s_form()
-> Result<(), InitializationFailure> {
    for glucagon in [GLUCAGON, 0.125] {
        liver(&[("hp.glucagon-effect-held", glucagon)], |bed| {
            for lactate in [0.2, 0.5] {
                let mut point = Point::bare();
                (point.oxygen, point.held[Pool::Cells as usize][LACTATE]) = (0.4, lactate);
                let read = bed.at(&point);
                let rate = from_lactate(&point, glucagon);
                let what =
                    |species: &str| format!("{species} from {lactate} of lactate, glucagon {glucagon}");
                close(
                    &what("carbon dioxide"),
                    read.cell(Species::CarbonDioxide),
                    3.0 * rate,
                );
                close(&what("oxygen"), read.cell(Species::Oxygen), -3.0 * rate);
                close(&what("water"), read.cell(Species::Water), 3.0 * rate);
                close(&what("heat"), read.heat(), LACTATE_HEAT * rate);
                let crossed = [crossing(&point, LACTATE), crossing(&point, GLUCOSE)];
                near(
                    &what("lactate"),
                    read.cell(Species::Lactate),
                    crossed[0] - 3.0 * rate,
                    crossed[0].abs() + 3.0 * rate,
                );
                near(
                    &what("glucose"),
                    read.cell(Species::Glucose),
                    crossed[1] + rate,
                    crossed[1] + rate,
                );
            }
            for glycerol in [0.05, 0.125] {
                let mut point = Point::bare();
                (point.oxygen, point.held[Pool::Cells as usize][GLYCEROL]) = (0.4, glycerol);
                let read = bed.at(&point);
                let rate = from_glycerol(&point, glucagon);
                let what =
                    |species: &str| format!("{species} from {glycerol} of glycerol, glucagon {glucagon}");
                assert_eq!(
                    read.cell(Species::CarbonDioxide),
                    0.0,
                    "glycerol makes no carbon dioxide"
                );
                close(&what("oxygen"), read.cell(Species::Oxygen), -rate);
                close(&what("water"), read.cell(Species::Water), 2.0 * rate);
                close(&what("heat"), read.heat(), GLYCEROL_HEAT * rate);
                let crossed = [crossing(&point, GLYCEROL), crossing(&point, GLUCOSE)];
                near(
                    &what("glycerol"),
                    read.cell(Species::Glycerol),
                    crossed[0] - 2.0 * rate,
                    crossed[0].abs() + 2.0 * rate,
                );
                near(
                    &what("glucose"),
                    read.cell(Species::Glucose),
                    crossed[1] + rate,
                    crossed[1] + rate,
                );
            }
        })?;
    }
    Ok(())
}

#[test]
fn amino_acids_become_urea_and_glucose_at_research_13s_form() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        for amino in [0.45, 1.2] {
            let mut point = Point::bare();
            (point.oxygen, point.held[Pool::Cells as usize][AMINO]) = (0.4, amino);
            point.held[Pool::Interstitium as usize][UREA] = 0.0;
            let read = bed.at(&point);
            let rate = deaminated(&point);
            let what = |species: &str| format!("{species} from {amino} of amino acids");
            close(&what("urea"), read.cell(Species::Urea), 4.0 / 8.0 * rate);
            close(
                &what("carbon dioxide"),
                read.cell(Species::CarbonDioxide),
                2.0 / 8.0 * rate,
            );
            close(&what("oxygen"), read.cell(Species::Oxygen), -6.0 / 8.0 * rate);
            close(&what("water"), read.cell(Species::Water), 2.0 / 8.0 * rate);
            close(&what("heat"), read.heat(), AMINO_HEAT * rate);
            let crossed = [crossing(&point, AMINO), crossing(&point, GLUCOSE)];
            near(
                &what("amino acids"),
                read.cell(Species::AminoAcids),
                crossed[0] - rate,
                crossed[0].abs() + rate,
            );
            near(
                &what("glucose"),
                read.cell(Species::Glucose),
                crossed[1] + 3.0 / 8.0 * rate,
                crossed[1] + rate,
            );
        }
    })
}

/// An amino acid holds one nitrogen and a urea two, and with no flow nothing else moves either across the bed.
#[test]
fn the_urea_reaction_closes_nitrogen() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let point = Point::base();
        let read = bed.at(&point);
        let (amino, urea) = (
            read.across_the_bed(Species::AminoAcids),
            read.across_the_bed(Species::Urea),
        );
        let (lost, gained) = (-amino[0], 2.0 * urea[0]);
        let size = amino[1] + 2.0 * urea[1];
        assert!(lost > 0.0, "the liver uses no amino acids");
        near("the nitrogen the urea gains", gained, lost, size);
        near("the amino acids used", lost, deaminated(&point), size);
    })
}

#[test]
fn each_burning_reaction_slows_as_the_cells_oxygen_runs_out() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let half = OXYGEN_HALF * Point::base().water[Pool::Cells as usize];
        for held in [0.4, half, 0.004] {
            let mut point = Point::base();
            point.oxygen = held;
            let read = bed.at(&point);
            let rates = [
                made(&point, INSULIN),
                from_lactate(&point, GLUCAGON),
                from_glycerol(&point, GLUCAGON),
                deaminated(&point),
            ];
            let made = 6.0 / 20.0 * rates[0] + 3.0 * rates[1] + 2.0 / 8.0 * rates[3];
            close(
                &format!("carbon dioxide at {held} of oxygen"),
                read.cell(Species::CarbonDioxide),
                made,
            );
            let used = 6.0 / 20.0 * rates[0] + 3.0 * rates[1] + rates[2] + 6.0 / 8.0 * rates[3];
            close(
                &format!("oxygen at {held} of oxygen"),
                read.cell(Species::Oxygen),
                -used,
            );
        }
    })
}

#[test]
fn a_held_effect_or_the_insulin_gain_above_one_is_refused() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let core = ReferenceIntegrator::new(SECOND);
    for key in [
        "hp.insulin-effect-held",
        "hp.glucagon-effect-held",
        "hp.breakdown-insulin-gain",
    ] {
        let store = MemoryStore::default();
        let (port, packet) = (BoundaryPort::new(Vec::new())?, packet(&body, &[(key, 1.0625)])?);
        let admitted = admit_solved(&body, packet, port, &core, &lens, &store);
        assert!(
            matches!(
                admitted,
                Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet { key: refused, .. }))
                    if refused == ParameterKey::new(key)
            ),
            "{key} at 1.0625 is not refused"
        );
    }
    Ok(())
}

#[test]
fn the_wall_exchanges_each_of_the_five_solutes_on_the_one_conductance() -> Result<(), InitializationFailure> {
    let mut returning = Point::base();
    for held in &mut returning.held[Pool::Interstitium as usize] {
        *held *= 3.0;
    }
    liver(&[], |bed| {
        for point in [Point::base(), returning] {
            let read = bed.at(&point);
            for (at, species) in FUELS.into_iter().enumerate() {
                close(
                    &format!("{species:?}"),
                    read.rate(Pool::Plasma, species),
                    -exchange(&point, at),
                );
            }
        }
    })
}

#[test]
fn urea_crosses_the_liver_cell_membrane_on_its_own_conductance() -> Result<(), InitializationFailure> {
    let mut entering = Point::base();
    entering.held[Pool::Cells as usize][UREA] = 0.1;
    liver(&[], |bed| {
        for (inward, mut point) in [(false, Point::base()), (true, entering)] {
            point.held[Pool::Cells as usize][AMINO] = 0.0;
            let want = urea_crossing(&point);
            assert_eq!(want > 0.0, inward, "urea crosses the other way");
            close("urea", bed.at(&point).cell(Species::Urea), want);
        }
    })
}

#[test]
fn no_fuel_crosses_out_of_an_interstitium_or_a_liver_cell_that_holds_none()
-> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        for (at, species) in FUELS.into_iter().enumerate().take(UREA) {
            let mut point = Point::base();
            point.held[Pool::Interstitium as usize][at] = 0.0;
            let read = bed.at(&point);
            assert!(read.crossed(species) < 0.0, "{species:?} stays in the cells");
            let left = read.rate(Pool::Interstitium, species);
            assert!(
                left >= 0.0,
                "{species:?} leaves an interstitium holding none at {left}"
            );
            let mut point = Point::base();
            point.held[Pool::Cells as usize][at] = 0.0;
            let read = bed.at(&point);
            assert!(read.crossed(species) > 0.0, "{species:?} stays outside the cells");
            let left = read.cell(species);
            assert!(left >= 0.0, "{species:?} leaves a cell holding none at {left}");
            point.held[Pool::Interstitium as usize][at] = 0.0;
            let crossed = bed.at(&point).crossed(species);
            assert_eq!(crossed, 0.0, "{species:?} crosses between two pools holding none");
        }
    })
}

#[test]
fn the_wall_draws_no_solute_from_a_plasma_or_an_interstitium_that_holds_none()
-> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        for (at, species) in FUELS.into_iter().enumerate() {
            for emptied in [Pool::Plasma, Pool::Interstitium] {
                let mut point = Point::base();
                point.held[emptied as usize][at] = 0.0;
                let read = bed.at(&point);
                assert!(
                    read.rate(Pool::Plasma, species) != 0.0,
                    "{species:?} does not cross the wall"
                );
                let left = read.rate(emptied, species);
                assert!(
                    left >= 0.0,
                    "{species:?} leaves a {emptied:?} holding none at {left}"
                );
            }
            let mut point = Point::base();
            (
                point.held[Pool::Plasma as usize][at],
                point.held[Pool::Interstitium as usize][at],
            ) = (0.0, 0.0);
            let left = bed.at(&point).rate(Pool::Plasma, species);
            assert_eq!(left, 0.0, "{species:?} crosses between two pools holding none");
        }
    })
}

#[test]
fn urea_crosses_out_of_no_interstitium_or_liver_cell_that_holds_none() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let mut point = Point::base();
        point.held[Pool::Cells as usize][AMINO] = 0.0;
        point.held[Pool::Cells as usize][UREA] = 0.0;
        let left = bed.at(&point).cell(Species::Urea);
        assert!(left > 0.0, "urea enters no cell that holds none: {left}");
        point.held[Pool::Interstitium as usize][UREA] = 0.0;
        let left = bed.at(&point).cell(Species::Urea);
        assert_eq!(left, 0.0, "urea crosses between two pools holding none");
        let mut point = Point::base();
        point.held[Pool::Interstitium as usize][UREA] = 0.0;
        let read = bed.at(&point);
        assert!(read.cell(Species::Urea) < 0.0, "urea stays in the cells");
        let left = read.rate(Pool::Interstitium, Species::Urea);
        assert!(left >= 0.0, "urea leaves an interstitium holding none at {left}");
    })
}

#[test]
fn no_glycogen_is_made_in_a_cell_with_no_glucose_or_no_oxygen() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let mut point = Point::bare();
        (point.oxygen, point.glycogen) = (0.4, 300.0);
        let read = bed.at(&point);
        assert_eq!(read.cell(Species::Oxygen), 0.0, "a cell with no glucose burns");
        close(
            "glycogen with no glucose",
            read.cell(Species::Glycogen),
            -broken(&point, INSULIN, GLUCAGON),
        );
        assert!(
            read.cell(Species::Glucose) > 0.0,
            "glucose leaves a cell holding none"
        );
        let mut point = Point::bare();
        (point.held[Pool::Cells as usize][GLUCOSE], point.glycogen) = (0.6, 300.0);
        let read = bed.at(&point);
        assert_eq!(read.cell(Species::Oxygen), 0.0, "a cell with no oxygen burns");
        assert_eq!(
            read.cell(Species::CarbonDioxide),
            0.0,
            "a cell with no oxygen burns"
        );
        close(
            "glycogen with no oxygen",
            read.cell(Species::Glycogen),
            -broken(&point, INSULIN, GLUCAGON),
        );
    })
}

#[test]
fn no_glycogen_is_broken_down_in_a_cell_that_holds_none() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let mut point = Point::bare();
        let read = bed.at(&point);
        assert_eq!(read.cell(Species::Glycogen), 0.0, "an empty store moves");
        assert_eq!(read.cell(Species::Water), 0.0, "an empty store draws water");
        assert_eq!(read.heat(), 0.0, "an empty store warms the bed");
        (point.held[Pool::Cells as usize][GLUCOSE], point.oxygen) = (0.6, 0.4);
        let stored = bed.at(&point).cell(Species::Glycogen);
        close(
            "an empty store fills",
            stored,
            19.0 / 20.0 * made(&point, INSULIN),
        );
    })
}

#[test]
fn no_glucose_is_made_from_lactate_or_glycerol_in_a_cell_with_none_or_with_no_oxygen()
-> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        for (at, species) in [(LACTATE, Species::Lactate), (GLYCEROL, Species::Glycerol)] {
            let mut point = Point::bare();
            point.oxygen = 0.4;
            let read = bed.at(&point);
            assert_eq!(
                read.cell(Species::Oxygen),
                0.0,
                "a cell with no {species:?} burns"
            );
            close(
                &format!("{species:?} into a cell holding none"),
                read.cell(species),
                crossing(&point, at),
            );
            let mut point = Point::bare();
            point.held[Pool::Cells as usize][at] = 0.2;
            let read = bed.at(&point);
            assert_eq!(
                read.cell(Species::Oxygen),
                0.0,
                "{species:?} burns with no oxygen"
            );
            assert_eq!(
                read.cell(Species::Water),
                0.0,
                "{species:?} makes water with no oxygen"
            );
            near(
                &format!("{species:?} with no oxygen"),
                read.cell(species),
                crossing(&point, at),
                crossing(&point, at).abs(),
            );
            close(
                &format!("glucose beside {species:?} with no oxygen"),
                read.cell(Species::Glucose),
                crossing(&point, GLUCOSE),
            );
        }
    })
}

#[test]
fn no_amino_acids_are_used_in_a_cell_with_none_or_with_no_oxygen() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let mut point = Point::bare();
        point.oxygen = 0.4;
        point.held[Pool::Interstitium as usize][UREA] = 0.0;
        let read = bed.at(&point);
        assert_eq!(
            read.cell(Species::Urea),
            0.0,
            "a cell with no amino acids makes urea"
        );
        assert_eq!(
            read.cell(Species::Oxygen),
            0.0,
            "a cell with no amino acids burns"
        );
        close(
            "amino acids into a cell holding none",
            read.cell(Species::AminoAcids),
            crossing(&point, AMINO),
        );
        let mut point = Point::bare();
        point.held[Pool::Cells as usize][AMINO] = 0.45;
        point.held[Pool::Interstitium as usize][UREA] = 0.0;
        let read = bed.at(&point);
        assert_eq!(
            read.cell(Species::Urea),
            0.0,
            "amino acids make urea with no oxygen"
        );
        assert_eq!(read.cell(Species::Oxygen), 0.0, "amino acids burn with no oxygen");
        near(
            "amino acids with no oxygen",
            read.cell(Species::AminoAcids),
            crossing(&point, AMINO),
            crossing(&point, AMINO).abs(),
        );
    })
}

/// A cell that holds one species alone, or none, loses nothing it does not hold: each reaction that draws a second
/// pool waits for it.
#[test]
fn a_liver_cell_gives_up_nothing_it_does_not_hold() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        for alone in [None].into_iter().chain(CELL_SPECIES.map(Some)) {
            let mut point = Point::bare();
            if let Some(species) = alone {
                *point.cell(species) = Point::base()
                    .amount(Pool::Cells, species)
                    .expect("a cell species");
            }
            let read = bed.at(&point);
            for species in CELL_SPECIES {
                if Some(species) != alone {
                    let left = read.cell(species);
                    assert!(
                        left >= 0.0,
                        "{species:?} leaves a cell holding {alone:?} alone at {left}"
                    );
                }
            }
            let heat = read.heat();
            assert!(
                heat >= 0.0,
                "a cell holding {alone:?} alone cools its bed at {heat}"
            );
        }
    })
}

/// Glycogen's breakdown takes one water. Every law of the cells reads a concentration in their water, so a cell
/// with none has no rate to give: the stage is refused whole.
#[test]
fn a_liver_cell_with_no_water_has_no_rate() -> Result<(), InitializationFailure> {
    liver(&[], |bed| {
        let mut point = Point::base();
        point.water[Pool::Cells as usize] = 0.0;
        assert!(bed.refuses(&point), "a cell with no water has rates");
    })
}

const MILLISECOND: u64 = 1_000_000;
const GLOMERULAR: &str = "glomerular bed";
const PERITUBULAR: &str = "peritubular bed";
const TUBULE: &str = "renal tubule";
const DUCT: &str = "collecting duct";
const BLADDER: &str = "bladder";
const VEINS: &str = "central veins";
const FILTERED: &str = "urea filtered";
const CLEARED: &str = "urea cleared";
const UREA_FILTERED: f64 = 0.03;
const UREA_CLEARED: f64 = 0.002;
const SEGMENTS: [&str; 2] = [TUBULE, DUCT];
const AT_TUBULE: usize = 0;
const AT_DUCT: usize = 1;
const PASSED_MOST: [f64; 2] = [0.8, 0.6];
const FLOW_LIMIT: [f64; 2] = [0.3, 0.02];
const FLOW_POWER: [f64; 2] = [0.25, 0.5];
const WIDTH: [f64; 2] = [0.04, 0.05];
/// The slice's own water shares: the tubule's one, and the duct's least and most.
const TUBULE_SHARE: f64 = 0.8;
const DUCT_SHARE: [f64; 2] = [0.5, 0.99];

/// The slice's exits, with urea into the tubule at a held rate and out of the central veins at first order. The
/// slice's filter passes urea too, so a read of the tubule's own reclaim names a glomerular plasma that holds none.
fn exits(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let (mut laws, ports) = body.boundary()?.parts();
    let urine = ports.route::<Water>("urine")?.route;
    let rest = laws.parameter::<Water>(ParameterKey::new("bd.bladder-rest"), Admissible::nonnegative());
    let voiding =
        laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.bladder-speed"), Admissible::positive());
    let width = laws.parameter::<Rate<Water>>(ParameterKey::new("bd.bladder-width"), Admissible::positive());
    let heat = ports.route::<Energy>("heat")?.route;
    let loss =
        laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.heat-speed"), Admissible::positive());
    let filtered = ports.route::<Urea>(FILTERED)?.route;
    let arriving =
        laws.parameter::<Rate<Urea>>(ParameterKey::new("bd.urea-filtered"), Admissible::nonnegative());
    let cleared = ports.route::<Urea>(CLEARED)?.route;
    let clearing =
        laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.urea-cleared"), Admissible::positive());
    let class = RateClass::new(RateBand::Hours, 3_600 * SECOND)?;
    let rate = laws.kernel(|mut k| {
        let (held, floor, pace) = (
            k.read(&urine.amount::<Water>()),
            k.parameter(&rest),
            k.parameter(&voiding),
        );
        let draining = k.relax(held, floor, pace);
        let (zero, soft) = (k.zero(), k.parameter(&width));
        let rate = k.smooth_max(draining, zero, soft);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&urine, rate));
    let rate = laws.kernel(|mut k| {
        let (held, zero, pace) = (k.read(&heat.amount::<Energy>()), k.zero(), k.parameter(&loss));
        let rate = k.relax(held, zero, pace);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&heat, rate));
    let rate = laws.kernel(|mut k| {
        let rate = k.parameter(&arriving);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&filtered, rate));
    let rate = laws.kernel(|mut k| {
        let (held, zero, pace) = (
            k.read(&cleared.amount::<Urea>()),
            k.zero(),
            k.parameter(&clearing),
        );
        let rate = k.relax(held, zero, pace);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&cleared, rate));
    body.add(laws.finish());
    Ok(())
}

fn slice_with_urea() -> Result<CompiledBody, AdmissionError> {
    let mut schema = arena_schema()?;
    schema.carry::<Urea, Blood>(Space::Plasma);
    schema.carry::<Urea, Blood>(Space::Lumen);
    schema.carry::<Urea, CapillaryBed>(Space::Interstitium);
    schema.carry::<Urea, Urinary>(Space::Lumen);
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    schema.boundary::<Urea>(FILTERED, into, site::<VesselSegment>(TUBULE)?, Space::Lumen)?;
    schema.boundary::<Urea>(CLEARED, out, site::<VesselSegment>(VEINS)?, Space::Lumen)?;
    assemble(schema, |mut body| {
        hold_outside_slice(&mut body)?;
        exits(&mut body)?;
        let fragment = ng_cardiovascular::declare(body.cardiovascular()?)?;
        body.add(fragment);
        let fragment = ng_fluids::declare(body.fluids()?)?;
        body.add(fragment);
        let fragment = ng_renal::declare_in_the_whole_body(body.renal()?)?;
        body.add(fragment);
        let fragment = ng_nervous::declare(body.nervous()?)?;
        body.add(fragment);
        let fragment = ng_receptor::declare(body.receptor()?)?;
        body.add(fragment);
        body.compile()
    })
}

/// `overrides` name a key and the segment whose reclaim edge takes the value.
fn slice_packet(
    body: &CompiledBody,
    overrides: &[(&str, usize, f64)],
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = arena_packet(body)?;
    let peritubular = site::<CapillaryBed>(PERITUBULAR)?;
    packet.synthetic(
        ParameterKey::new("bd.urea-filtered"),
        Binding::Body,
        Measure::<Rate<Urea>>::new(UREA_FILTERED)?,
        NOTE,
    )?;
    packet.synthetic(
        ParameterKey::new("bd.urea-cleared"),
        Binding::Body,
        Measure::<Rate<Dimensionless>>::new(UREA_CLEARED)?,
        NOTE,
    )?;
    for (segment, from) in SEGMENTS.into_iter().enumerate() {
        let at = Binding::Edge {
            from: site::<VesselSegment>(from)?,
            to: peritubular,
        };
        let value = |key: &str, stated: f64| {
            (overrides.iter())
                .find(|&&(named, edge, _)| named == key && edge == segment)
                .map_or(stated, |&(_, _, value)| value)
        };
        for (key, stated) in [
            ("rn.urea-passed-most", PASSED_MOST[segment]),
            ("rn.urea-flow-power", FLOW_POWER[segment]),
            ("rn.urea-width", WIDTH[segment]),
        ] {
            packet.synthetic(
                ParameterKey::new(key),
                at,
                Measure::<Dimensionless>::new(value(key, stated))?,
                NOTE,
            )?;
        }
        let key = "rn.urea-flow-limit";
        let limit = Measure::<Rate<Water>>::new(value(key, FLOW_LIMIT[segment]))?;
        packet.synthetic(ParameterKey::new(key), at, limit, NOTE)?;
    }
    Ok(packet)
}

/// The slice's tract, read at a point: every unknown stands where the slice admitted it but the ones a read names.
struct Tract<'a, 'r> {
    rows: &'a [RowKind],
    accepted: &'a [f64],
    rates: Rates<'r>,
}
impl Tract<'_, '_> {
    fn row(&self, what: &str, found: impl Fn(RowKind) -> bool) -> usize {
        (self.rows.iter().position(|&kind| found(kind))).unwrap_or_else(|| panic!("no row of {what}"))
    }
    fn lumen(&self, at: &'static str, species: Species) -> usize {
        self.row(at, |kind| {
            matches!(kind, RowKind::Amount { site, space: Space::Lumen, species: held }
                if site.key() == at && held == species)
        })
    }
    fn plasma(&self, at: &'static str, species: Species) -> usize {
        self.row(at, |kind| {
            matches!(kind, RowKind::Amount { site, space: Space::Plasma, species: held }
                if site.key() == at && held == species)
        })
    }
    fn flow(&self, local: &'static str, from: &'static str, to: &'static str) -> usize {
        self.row(local, |kind| {
            matches!(kind, RowKind::Algebraic(Slot { law, at: Context::Edge { from: up, to: down } })
                if law.owner == Renal::CARD && law.local == local && up.key() == from && down.key() == to)
        })
    }
    fn effect(&self) -> usize {
        self.row("the vasopressin effect", |kind| {
            matches!(kind, RowKind::Algebraic(Slot { law, at: Context::Site(site) })
                if law.owner == Receptor::CARD && law.local == "effect vasopressin" && site.key() == PERITUBULAR)
        })
    }
    fn at(&mut self, named: &[(usize, f64)]) -> Vec<f64> {
        let mut unknowns = self.accepted.to_vec();
        for &(row, value) in named {
            unknowns[row] = value;
        }
        (self.rates)(&unknowns).unwrap_or_else(|refused| panic!("{refused}"))
    }
}

fn tract<T>(
    overrides: &[(&str, usize, f64)],
    read: impl FnOnce(&mut Tract<'_, '_>) -> T,
) -> Result<T, InitializationFailure> {
    let body = slice_with_urea()?;
    let rows: Vec<RowKind> = body.rows().iter().map(|row| row.kind()).collect();
    let probe = Probe {
        inner: ReferenceIntegrator::new(10 * MILLISECOND),
        read: RefCell::new(Some(move |accepted: &[f64], rates: Rates<'_>| {
            read(&mut Tract {
                rows: &rows,
                accepted,
                rates,
            })
        })),
        out: RefCell::new(None),
    };
    let store = MemoryStore::default();
    let (packet, lens) = (slice_packet(&body, overrides)?, arena_lens(&body)?);
    let port = BoundaryPort::new(Vec::new())?;
    let session = admit_at(&body, packet, port, &probe, &lens, anchor_moment(), &store)?.session;
    drop(session.step());
    Ok((probe.out.into_inner()).expect("the probe reads the body at its first ticket"))
}

/// The clearance the kernel takes, with `ratio` the guarded flow over the limit and `root` its `power`th root:
/// `K = (V_a / phi_m) smooth_max(ratio / root, ratio, w) - V_a ratio`.
fn clearance(passed: f64, root: impl Fn(f64) -> f64, [most, limit, width]: [f64; 3]) -> f64 {
    let ratio = smooth_max(passed / limit, 0.0, width);
    limit / most * smooth_max(ratio / root(ratio), ratio, width) - limit * ratio
}

fn fourth_root(ratio: f64) -> f64 {
    ratio.sqrt().sqrt()
}

fn of_segment(segment: usize) -> [f64; 3] {
    [PASSED_MOST[segment], FLOW_LIMIT[segment], WIDTH[segment]]
}

#[test]
fn the_kidney_reclaims_urea_at_its_clearance_on_both_branches_of_each_segment()
-> Result<(), InitializationFailure> {
    tract(&[], |tract| {
        let filtration = tract.flow("filtration", GLOMERULAR, TUBULE);
        let (down, out) = (
            tract.flow("tubular flow", TUBULE, DUCT),
            tract.flow("tubular flow", DUCT, BLADDER),
        );
        let effect = tract.effect();
        let unfiltered = tract.plasma(GLOMERULAR, Species::Urea);
        let tubule = [
            tract.lumen(TUBULE, Species::Water),
            tract.lumen(TUBULE, Species::Urea),
        ];
        let duct = [
            tract.lumen(DUCT, Species::Water),
            tract.lumen(DUCT, Species::Urea),
        ];
        let (water, urea) = (12.0, 0.9);
        for over_the_limit in [0.25, 0.9, 1.6, 4.0] {
            let passed = over_the_limit * FLOW_LIMIT[AT_TUBULE];
            let inflow = passed / (1.0 - TUBULE_SHARE);
            let passed = inflow - inflow * TUBULE_SHARE;
            let read = tract.at(&[
                (filtration, inflow),
                (unfiltered, 0.0),
                (down, 0.0),
                (tubule[0], water),
                (tubule[1], urea),
            ]);
            let want = clearance(passed, fourth_root, of_segment(AT_TUBULE)) * urea / water;
            near(
                &format!("the tubule at {over_the_limit} of its limit"),
                UREA_FILTERED - read[tubule[1]],
                want,
                UREA_FILTERED + want,
            );
            let held = 0.5;
            let share = DUCT_SHARE[0] + (DUCT_SHARE[1] - DUCT_SHARE[0]) * held;
            let passed = over_the_limit * FLOW_LIMIT[AT_DUCT];
            let inflow = passed / (1.0 - share);
            let passed = inflow - inflow * share;
            let read = tract.at(&[
                (down, inflow),
                (out, 0.0),
                (effect, held),
                (tubule[1], 0.0),
                (duct[0], water),
                (duct[1], urea),
            ]);
            let want = clearance(passed, f64::sqrt, of_segment(AT_DUCT)) * urea / water;
            close(
                &format!("the duct at {over_the_limit} of its limit"),
                read[duct[1]],
                -want,
            );
        }
    })
}

/// Research 13: "Of the filtered urea `F_u`, the tubule passes `phi(V) F_u` into the urine and reclaims the rest,
/// with `phi(V) = phi_m smooth_min(exp(0.5 ln(V / V_a)), 1, w)` and `V` the urine flow." The kernel is a clearance
/// on the lumen's urea, so a segment passes `phi(V)` of what arrives only once its lumen is steady. There, from a
/// quarter of the limit to four times it, the two agree within two widths squared.
#[test]
fn a_steady_duct_passes_research_13s_share_of_the_urea_that_reaches_it() -> Result<(), InitializationFailure>
{
    let mut parted = Vec::new();
    for width in [WIDTH[AT_DUCT], 0.01] {
        let gaps = tract(&[("rn.urea-width", AT_DUCT, width)], |tract| {
            let (down, out) = (
                tract.flow("tubular flow", TUBULE, DUCT),
                tract.flow("tubular flow", DUCT, BLADDER),
            );
            let effect = tract.effect();
            let tubule = [
                tract.lumen(TUBULE, Species::Water),
                tract.lumen(TUBULE, Species::Urea),
            ];
            let duct = [
                tract.lumen(DUCT, Species::Water),
                tract.lumen(DUCT, Species::Urea),
            ];
            let bladder = tract.lumen(BLADDER, Species::Urea);
            let (held, water, strength) = (0.5, 8.0, 0.075);
            let share = DUCT_SHARE[0] + (DUCT_SHARE[1] - DUCT_SHARE[0]) * held;
            let mut gaps = Vec::new();
            for over_the_limit in [0.25, 0.5625, 1.0, 2.25, 4.0] {
                let inflow = over_the_limit * FLOW_LIMIT[AT_DUCT] / (1.0 - share);
                let urine = inflow - inflow * share;
                let mut read = |urea: f64| {
                    let read = tract.at(&[
                        (down, inflow),
                        (out, urine),
                        (effect, held),
                        (tubule[0], water),
                        (tubule[1], strength * water),
                        (duct[0], water),
                        (duct[1], urea),
                        (bladder, 0.0),
                    ]);
                    [read[duct[1]], read[bladder]]
                };
                let arriving = inflow * strength;
                let [empty, _] = read(0.0);
                close("the urea that reaches the duct", empty, arriving);
                let [filled, _] = read(1.0);
                let steady = empty / (empty - filled);
                let [net, passed] = read(steady);
                assert!(
                    net.abs() <= 1e-12 * arriving,
                    "the duct's urea still moves at {net} of {arriving}"
                );
                let ratio = urine / FLOW_LIMIT[AT_DUCT];
                let research = PASSED_MOST[AT_DUCT] * smooth_min(ratio.sqrt(), 1.0, width) * arriving;
                gaps.push((over_the_limit, (passed - research).abs() / research));
            }
            gaps
        })?;
        parted.push((width, gaps));
    }
    let within =
        |&(width, ref gaps): &(f64, Vec<(f64, f64)>)| gaps.iter().all(|&(_, gap)| gap <= 2.0 * width * width);
    assert!(
        parted.iter().all(within),
        "the urea passed parts from research 13's share, by width and flow over the limit: {parted:?}"
    );
    Ok(())
}

#[test]
fn the_kidney_reclaims_no_urea_from_a_lumen_that_holds_none() -> Result<(), InitializationFailure> {
    for most in [PASSED_MOST[AT_DUCT], 1.0] {
        tract(&[("rn.urea-passed-most", AT_DUCT, most)], |tract| {
            let (down, out) = (
                tract.flow("tubular flow", TUBULE, DUCT),
                tract.flow("tubular flow", DUCT, BLADDER),
            );
            let urea = [
                tract.lumen(TUBULE, Species::Urea),
                tract.lumen(DUCT, Species::Urea),
            ];
            for inflow in [-0.05, 0.0, 0.004, 0.02, 0.4, 50.0] {
                let read = tract.at(&[(down, inflow), (out, 0.0), (urea[0], 0.0), (urea[1], 0.0)]);
                assert_eq!(
                    read[urea[1]], 0.0,
                    "an empty duct's urea moves at an inflow of {inflow}"
                );
                let read = tract.at(&[(down, inflow), (out, 0.0), (urea[0], 0.0), (urea[1], 0.9)]);
                assert!(
                    read[urea[1]] <= 0.0,
                    "at an inflow of {inflow} and a most of {most} the reclaim runs out of the plasma: {}",
                    read[urea[1]]
                );
            }
        })?;
    }
    Ok(())
}

/// Above one the clearance would turn negative and draw urea from the plasma. At zero the clearance has no value.
#[test]
fn a_share_of_urea_passed_above_one_or_of_none_is_refused() -> Result<(), InitializationFailure> {
    let body = slice_with_urea()?;
    let core = ReferenceIntegrator::new(10 * MILLISECOND);
    let key = "rn.urea-passed-most";
    let lens = arena_lens(&body)?;
    let store = MemoryStore::default();
    let (packet, port) = (
        slice_packet(&body, &[(key, AT_DUCT, 1.0625)])?,
        BoundaryPort::new(Vec::new())?,
    );
    let admitted = admit_at(&body, packet, port, &core, &lens, anchor_moment(), &store);
    assert!(
        matches!(
            admitted,
            Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet { key: refused, .. }))
                if refused == ParameterKey::new(key)
        ),
        "{key} at 1.0625 is not refused"
    );
    let store = MemoryStore::default();
    let (packet, port) = (
        slice_packet(&body, &[(key, AT_DUCT, 0.0)])?,
        BoundaryPort::new(Vec::new())?,
    );
    let admitted = admit_at(&body, packet, port, &core, &lens, anchor_moment(), &store);
    assert!(admitted.is_err(), "a duct that passes no urea is admitted");
    Ok(())
}
