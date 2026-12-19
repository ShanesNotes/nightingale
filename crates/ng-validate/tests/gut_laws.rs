use core::cell::RefCell;
use core::f64::consts::LN_2;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "gut laws fixture: synthetic";
const STOMACH: &str = "stomach";
const INTESTINE: &str = "small intestine";
const GUT: &str = "gut bed";
const GUT_WATER: &str = "gut water";

const MEAL: [Species; 12] = [
    Species::Water,
    Species::Sodium,
    Species::Potassium,
    Species::Chloride,
    Species::Glucose,
    Species::Triglyceride,
    Species::AminoAcids,
    Species::DietBase,
    Species::Calcium,
    Species::Phosphate,
    Species::Magnesium,
    Species::Iron,
];
const WATER: usize = 0;
const SODIUM: usize = 1;
const POTASSIUM: usize = 2;
const CHLORIDE: usize = 3;
const GLUCOSE: usize = 4;
const FAT: usize = 5;
const AMINO: usize = 6;
const EMPTIED: [usize; 4] = [WATER, GLUCOSE, FAT, AMINO];

const REFLECTION: [(&str, Species, f64); 9] = [
    ("gi.reflection-sodium", Species::Sodium, 0.55),
    ("gi.reflection-potassium", Species::Potassium, 0.65),
    ("gi.reflection-chloride", Species::Chloride, 0.45),
    ("gi.reflection-glucose", Species::Glucose, 0.85),
    ("gi.reflection-amino-acids", Species::AminoAcids, 0.8),
    ("gi.reflection-diet-base", Species::DietBase, 0.35),
    ("gi.reflection-calcium", Species::Calcium, 0.7),
    ("gi.reflection-phosphate", Species::Phosphate, 0.6),
    ("gi.reflection-magnesium", Species::Magnesium, 0.72),
];
const REFERENCE_WATER: f64 = 64.0;
const FILTRATION: f64 = 2.5;
const DRAG_SODIUM: f64 = 0.375;
const DRAG_POTASSIUM: f64 = 0.3;
const SODIUM_CARRIER: [f64; 2] = [1.25, 0.07];
const GLUCOSE_CARRIER: [f64; 2] = [0.9, 0.011];
const AMINO_CARRIER: [f64; 2] = [0.4, 0.023];
const PER_GLUCOSE: f64 = 2.0;
const CHLORIDE_CLEARANCE: f64 = 0.75;
const CHLORIDE_HALF: f64 = 0.0005;
const SODIUM_GATE_HALF: f64 = 0.0008;
const DRAG_WIDTH: f64 = 0.004;
const CHYLE: f64 = 0.0013;
const A: f64 = 10.0;
const B: f64 = 9.0;
const HALF: f64 = 0.5;
const EMPTYING_VOLUME: f64 = 25.0;
const DENSITY: f64 = 1.75;
const ENERGY: [f64; 3] = [1.5, 6.5, 2.25];
const UNABSORBED: [f64; 3] = [0.04, 0.06, 0.15];

const STOMACH_AMOUNTS: [f64; 12] = [300.0, 40.0, 6.0, 35.0, 20.0, 9.0, 12.0, 3.0, 2.0, 1.5, 0.8, 0.05];
const INTESTINE_AMOUNTS: [f64; 12] = [192.0, 30.0, 4.0, 26.0, 6.0, 5.0, 3.0, 0.8, 0.5, 0.6, 0.2, 0.03];
const PLASMA_AMOUNTS: [f64; 10] = [100.0, 14.0, 0.45, 10.5, 0.55, 0.35, 2.5, 0.24, 0.12, 0.09];
const INTERSTITIAL_WATER: f64 = 50.0;
const BED_FAT: f64 = 2.0;

type Gi = Gastrointestinal;
type Lag = Quotient<Dimensionless, Rate<Dimensionless>>;

fn compiled() -> Result<CompiledBody, AdmissionError> {
    let at = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?).id();
    let stomach = map.site::<VesselSegment>(STOMACH, at()?).id();
    let intestine = map.site::<VesselSegment>(INTESTINE, at()?).id();
    let bed = map.site::<CapillaryBed>(GUT, at()?);
    let gut = bed.id();
    let vessel = map.site::<VesselSegment>("vessel", at()?).id();
    map.serves(&bed, Tissue::Gut);
    for site in [stomach, intestine, gut, vessel] {
        map.contain(root, site);
    }
    map.connect(Network::Gut, stomach, intestine);
    map.connect(Network::Gut, intestine, gut);
    map.connect(Network::Vascular, vessel, gut);
    map.connect(Network::Vascular, gut, vessel);
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Cells, "one gut bed's plasma and interstitium");
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.carry::<Sodium, Alimentary>(Space::Lumen);
    schema.carry::<Potassium, Alimentary>(Space::Lumen);
    schema.carry::<Chloride, Alimentary>(Space::Lumen);
    schema.carry::<Glucose, Alimentary>(Space::Lumen);
    schema.carry::<Triglyceride, Alimentary>(Space::Lumen);
    schema.carry::<AminoAcids, Alimentary>(Space::Lumen);
    schema.carry::<DietBase, Alimentary>(Space::Lumen);
    schema.carry::<Calcium, Alimentary>(Space::Lumen);
    schema.carry::<Phosphate, Alimentary>(Space::Lumen);
    schema.carry::<Magnesium, Alimentary>(Space::Lumen);
    schema.carry::<Iron, Alimentary>(Space::Lumen);
    schema.pool::<Sodium>(gut, Space::Plasma)?;
    schema.pool::<Potassium>(gut, Space::Plasma)?;
    schema.pool::<Chloride>(gut, Space::Plasma)?;
    schema.pool::<Glucose>(gut, Space::Plasma)?;
    schema.pool::<AminoAcids>(gut, Space::Plasma)?;
    schema.pool::<DietBase>(gut, Space::Plasma)?;
    schema.pool::<Calcium>(gut, Space::Plasma)?;
    schema.pool::<Phosphate>(gut, Space::Plasma)?;
    schema.pool::<Magnesium>(gut, Space::Plasma)?;
    schema.pool::<Triglyceride>(gut, Space::Plasma)?;
    schema.pool::<Triglyceride>(gut, Space::Interstitium)?;
    schema.boundary::<Water>(GUT_WATER, BoundaryDirection::IntoBody, stomach, Space::Lumen)?;
    schema.process::<Feces<Water>>(intestine, Space::Lumen)?;
    schema.process::<Feces<Sodium>>(intestine, Space::Lumen)?;
    schema.process::<Feces<Potassium>>(intestine, Space::Lumen)?;
    schema.process::<Feces<Chloride>>(intestine, Space::Lumen)?;
    assemble(schema, |mut body| {
        let held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, Blood>(Space::Lumen);
        let (laws, _) = body.hold(held)?.parts();
        body.add(laws.finish());

        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route, drive } = ports.route::<Water>(GUT_WATER)?;
        let class = RateClass::new(RateBand::Minutes, 60 * SECOND)?;
        let rate = laws.kernel(|mut k| {
            let meal = k.read(&drive);
            k.finish(meal, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());

        let held = HeldDeclaration::<Gi>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, CapillaryBed>(Space::Interstitium)
            .pool::<Triglyceride, CapillaryBed>(Space::Plasma)
            .pool::<DietBase, CapillaryBed>(Space::Plasma)
            .pool::<Calcium, CapillaryBed>(Space::Plasma)
            .pool::<Phosphate, CapillaryBed>(Space::Plasma)
            .pool::<Magnesium, CapillaryBed>(Space::Plasma);
        let mut held = body.hold(held)?;
        let stomach = held.stand_ins().1.route::<Water>(GUT_WATER)?.route;
        let (mut laws, ports) = body.gastrointestinal(Some(held))?.parts();
        ng_gastrointestinal::declare(&mut laws, &ports, &stomach)?;
        body.add(laws.finish());
        body.compile()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pool {
    Stomach,
    Intestine,
    Plasma,
    Interstitium,
}

fn pool_of(site: SiteId, space: Space) -> Option<Pool> {
    match (site.key(), space) {
        (STOMACH, Space::Lumen) => Some(Pool::Stomach),
        (INTESTINE, Space::Lumen) => Some(Pool::Intestine),
        (GUT, Space::Plasma) => Some(Pool::Plasma),
        (GUT, Space::Interstitium) => Some(Pool::Interstitium),
        _ => None,
    }
}

fn slot(species: Species) -> usize {
    (MEAL.iter().position(|&known| known == species))
        .unwrap_or_else(|| panic!("{species:?} is no meal species"))
}

fn osmotic(species: Species) -> usize {
    (REFLECTION.iter().position(|&(_, known, _)| known == species))
        .unwrap_or_else(|| panic!("{species:?} is not osmotic"))
}

#[derive(Clone, Copy)]
struct Point {
    stomach: [f64; 12],
    intestine: [f64; 12],
    plasma: [f64; 10],
}
impl Point {
    fn base() -> Self {
        Self {
            stomach: STOMACH_AMOUNTS,
            intestine: INTESTINE_AMOUNTS,
            plasma: PLASMA_AMOUNTS,
        }
    }
    fn amount(&self, pool: Pool, species: Species) -> f64 {
        match (pool, species) {
            (Pool::Stomach, _) => self.stomach[slot(species)],
            (Pool::Intestine, _) => self.intestine[slot(species)],
            (Pool::Plasma, Species::Water) => self.plasma[0],
            (Pool::Plasma, Species::Triglyceride) => BED_FAT,
            (Pool::Plasma, _) => self.plasma[1 + osmotic(species)],
            (Pool::Interstitium, Species::Water) => INTERSTITIAL_WATER,
            (Pool::Interstitium, _) => BED_FAT,
        }
    }
}

struct Layout(Vec<Option<(Pool, Species)>>);
impl Layout {
    fn of(body: &CompiledBody) -> Self {
        Self(
            (body.rows().iter())
                .map(|row| match row.kind() {
                    RowKind::Amount { site, species, space } => {
                        pool_of(site, space).map(|pool| (pool, species))
                    }
                    _ => None,
                })
                .collect(),
        )
    }
    fn unknowns(&self, point: &Point) -> Vec<f64> {
        (self.0.iter())
            .map(|at| at.map_or(0.0, |(pool, species)| point.amount(pool, species)))
            .collect()
    }
    fn rate(&self, rates: &[f64], pool: Pool, species: Species) -> f64 {
        let at = self.0.iter().position(|&at| at == Some((pool, species)));
        rates[at.unwrap_or_else(|| panic!("no row of {species:?} in {pool:?}"))]
    }
    fn leaving(&self, rates: &[f64], species: Species) -> f64 {
        -(self.0.iter().zip(rates))
            .filter(|(at, _)| at.is_some_and(|(_, known)| known == species))
            .map(|(_, rate)| rate)
            .sum::<f64>()
    }
    fn gross(&self, rates: &[f64], species: Species) -> f64 {
        (self.0.iter().zip(rates))
            .filter(|(at, _)| at.is_some_and(|(_, known)| known == species))
            .map(|(_, rate)| rate.abs())
            .sum()
    }
}

fn set<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    stated: &mut Vec<f64>,
    key: &'static str,
    value: f64,
) -> Result<(), AdmissionError> {
    stated.push(value);
    packet.synthetic(
        ParameterKey::new(key),
        Binding::Body,
        Measure::<U>::new(value)?,
        NOTE,
    )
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
    for (key, _, sigma) in REFLECTION {
        set::<Dimensionless>(p, s, key, sigma)?;
    }
    set::<Water>(p, s, "gi.reference-water", REFERENCE_WATER)?;
    set::<Quotient<Rate<Water>, Concentration<Osmoles>>>(p, s, "gi.filtration", FILTRATION)?;
    for (key, share) in [
        ("gi.drag-sodium", DRAG_SODIUM),
        ("gi.drag-potassium", DRAG_POTASSIUM),
    ] {
        set::<Dimensionless>(p, s, key, value(key, share))?;
    }
    let most = value("gi.sodium-carrier-most", SODIUM_CARRIER[0]);
    set::<Rate<Sodium>>(p, s, "gi.sodium-carrier-most", most)?;
    set::<Quotient<Sodium, Water>>(p, s, "gi.sodium-carrier-half", SODIUM_CARRIER[1])?;
    set::<Quotient<Sodium, Glucose>>(p, s, "gi.sodium-per-glucose", PER_GLUCOSE)?;
    set::<Rate<Water>>(p, s, "gi.chloride-clearance", CHLORIDE_CLEARANCE)?;
    let half = value("gi.chloride-half", CHLORIDE_HALF);
    set::<Quotient<Chloride, Water>>(p, s, "gi.chloride-half", half)?;
    set::<Rate<Water>>(p, s, "gi.drag-width", value("gi.drag-width", DRAG_WIDTH))?;
    set::<Rate<Glucose>>(p, s, "gi.glucose-carrier-most", GLUCOSE_CARRIER[0])?;
    set::<Quotient<Glucose, Water>>(p, s, "gi.glucose-carrier-half", GLUCOSE_CARRIER[1])?;
    let half = value("gi.glucose-carrier-sodium-half", SODIUM_GATE_HALF);
    set::<Quotient<Sodium, Water>>(p, s, "gi.glucose-carrier-sodium-half", half)?;
    set::<Rate<AminoAcids>>(p, s, "gi.amino-acid-carrier-most", AMINO_CARRIER[0])?;
    set::<Quotient<AminoAcids, Water>>(p, s, "gi.amino-acid-carrier-half", AMINO_CARRIER[1])?;
    set::<Rate<Dimensionless>>(p, s, "gi.chyle-rate", CHYLE)?;
    set::<Quotient<Lag, Volume>>(p, s, "gi.emptying-a", A)?;
    set::<Quotient<Lag, Volume>>(p, s, "gi.emptying-b", B)?;
    set::<Dimensionless>(p, s, "gi.emptying-half", HALF)?;
    set::<Volume>(p, s, "gi.emptying-volume", EMPTYING_VOLUME)?;
    set::<Quotient<Energy, Volume>>(p, s, "gi.emptying-density", DENSITY)?;
    set::<Quotient<Energy, Glucose>>(p, s, "gi.energy-glucose", ENERGY[0])?;
    set::<Quotient<Energy, Triglyceride>>(p, s, "gi.energy-triglyceride", ENERGY[1])?;
    set::<Quotient<Energy, AminoAcids>>(p, s, "gi.energy-amino-acids", ENERGY[2])?;
    let unabsorbed = [
        ("gi.unabsorbed-water", UNABSORBED[0]),
        ("gi.unabsorbed-sodium", UNABSORBED[1]),
        ("gi.unabsorbed-potassium", UNABSORBED[2]),
    ];
    for (key, share) in unabsorbed {
        set::<Dimensionless>(p, s, key, value(key, share))?;
    }
    for (at, value) in stated.iter().enumerate() {
        assert!(
            !stated[at + 1..].contains(value),
            "the packet states {value} twice"
        );
    }
    let start = Point::base();
    let guess = |kind: RowKind| match kind {
        RowKind::Amount { site, species, space } => {
            pool_of(site, space).map_or(0.0, |pool| start.amount(pool, species))
        }
        _ => 0.0,
    };
    packet.start_rest(body, guess, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

type Rates<'r> = &'r mut dyn FnMut(&[f64]) -> Vec<f64>;

/// With the tangent at zero an amount row's residual is minus the net rate into it, so a law is read with no solve.
struct Probe<F, T> {
    inner: ReferenceIntegrator,
    read: RefCell<Option<F>>,
    out: RefCell<Option<T>>,
}
impl<F: FnOnce(Rates<'_>) -> T, T> CoupledSolver for Probe<F, T> {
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
            let mut rates = |amounts: &[f64]| {
                let mut workspace = problem.workspace();
                workspace.unknowns_mut().copy_from_slice(amounts);
                let stage = (problem.evaluate(&workspace.point(start)))
                    .unwrap_or_else(|failure| panic!("the stage does not evaluate: {failure:?}"));
                stage.residuals().iter().map(|residual| -residual).collect()
            };
            *self.out.borrow_mut() = Some(read(&mut rates));
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

fn read<T>(
    overrides: &[(&str, f64)],
    read: impl FnOnce(&Layout, Rates<'_>) -> T,
) -> Result<T, InitializationFailure> {
    let body = compiled()?;
    let layout = Layout::of(&body);
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        read: RefCell::new(Some(move |rates: Rates<'_>| read(&layout, rates))),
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

fn emptied(stomach: &[f64; 12], at: usize) -> f64 {
    let held = EMPTYING_VOLUME + stomach[WATER];
    let energy = ENERGY[0] * stomach[GLUCOSE] + ENERGY[1] * stomach[FAT] + ENERGY[2] * stomach[AMINO];
    let density = energy / (DENSITY * held);
    HALF * stomach[at] / ((A - B * exp(-density)) * held)
}

fn divisor(point: &Point) -> f64 {
    point.intestine[WATER] + REFERENCE_WATER
}

fn wetted(point: &Point) -> f64 {
    point.intestine[WATER] / divisor(point)
}

fn osmoles(lumen: &[f64; 12]) -> f64 {
    (REFLECTION.iter())
        .map(|&(_, species, sigma)| sigma * lumen[slot(species)])
        .sum()
}

fn water(point: &Point) -> f64 {
    let plasma = (REFLECTION.iter().enumerate())
        .map(|(at, &(_, _, sigma))| sigma * point.plasma[1 + at])
        .sum::<f64>()
        / point.plasma[0];
    FILTRATION * (wetted(point) * plasma - osmoles(&point.intestine) / divisor(point))
}

fn gated(amount: f64, water: f64, half: f64) -> f64 {
    amount / (half * water + amount)
}

fn plasma(point: &Point, species: Species) -> f64 {
    point.plasma[1 + osmotic(species)]
}

fn drag(point: &Point, share: f64, at: usize) -> f64 {
    let flow = water(point);
    let absorbed = 0.5 * (flow + (flow * flow + DRAG_WIDTH * DRAG_WIDTH).sqrt());
    let upstream = plasma(point, MEAL[at]) / point.plasma[0];
    share * (absorbed * point.intestine[at] / divisor(point) + (flow - absorbed) * upstream)
}

fn carrier(point: &Point, [most, half]: [f64; 2], at: usize) -> f64 {
    let amount = point.intestine[at];
    wetted(point) * most * amount / (half * divisor(point) + amount)
}

fn glucose(point: &Point) -> f64 {
    let sodium = gated(point.intestine[SODIUM], divisor(point), SODIUM_GATE_HALF);
    carrier(point, GLUCOSE_CARRIER, GLUCOSE) * sodium
}

fn sodium(point: &Point, share: f64) -> f64 {
    let coupled = PER_GLUCOSE * glucose(point);
    drag(point, share, SODIUM) + coupled + carrier(point, SODIUM_CARRIER, SODIUM)
}

fn potassium(point: &Point) -> f64 {
    drag(point, DRAG_POTASSIUM, POTASSIUM)
}

fn unpaired(point: &Point) -> f64 {
    let lumen = &point.intestine;
    CHLORIDE_CLEARANCE * (lumen[CHLORIDE] - lumen[SODIUM] - lumen[POTASSIUM]) / divisor(point)
}

fn lumen_chloride(point: &Point) -> f64 {
    gated(point.intestine[CHLORIDE], divisor(point), CHLORIDE_HALF)
}

fn chloride_gates(point: &Point) -> f64 {
    let held = gated(plasma(point, Species::Chloride), point.plasma[0], CHLORIDE_HALF);
    lumen_chloride(point) * held
}

fn runge_kutta(slope: &mut impl FnMut([f64; 4]) -> [f64; 4], y: [f64; 4], h: f64) -> [f64; 4] {
    let along = |k: [f64; 4], by: f64| -> [f64; 4] { core::array::from_fn(|i| y[i] + by * k[i]) };
    let k1 = slope(y);
    let k2 = slope(along(k1, h / 2.0));
    let k3 = slope(along(k2, h / 2.0));
    let k4 = slope(along(k3, h));
    core::array::from_fn(|i| y[i] + h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]))
}

fn half_time(layout: &Layout, rates: Rates<'_>, start: [f64; 4]) -> f64 {
    let mut slope = |y: [f64; 4]| {
        let mut point = Point::base();
        point.stomach = [0.0; 12];
        for (&at, value) in EMPTIED.iter().zip(y) {
            point.stomach[at] = value;
        }
        let read = rates(&layout.unknowns(&point));
        EMPTIED.map(|at| layout.rate(&read, Pool::Stomach, MEAL[at]))
    };
    let half = start[0] / 2.0;
    let mut y = start;
    for second in 0..1_000_000_u32 {
        let next = runge_kutta(&mut slope, y, 1.0);
        if next[0] <= half {
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..64 {
                let middle = 0.5 * (low + high);
                if runge_kutta(&mut slope, y, middle)[0] <= half {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            return f64::from(second) + 0.5 * (low + high);
        }
        y = next;
    }
    panic!("the stomach never empties to half of {}", start[0]);
}

#[test]
fn emptying_moves_each_species_at_its_share_of_the_stomach() -> Result<(), InitializationFailure> {
    let mut lean = Point::base();
    for at in [GLUCOSE, FAT, AMINO] {
        lean.stomach[at] = 0.0;
    }
    let fed = Point::base();
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&lean));
        for (at, &species) in MEAL.iter().enumerate() {
            let identity = HALF * lean.stomach[at] / ((A - B) * (EMPTYING_VOLUME + lean.stomach[WATER]));
            let got = -layout.rate(&read, Pool::Stomach, species);
            close(&format!("{species:?} at zero density"), got, identity);
        }
        let read = rates(&layout.unknowns(&fed));
        for (at, &species) in MEAL.iter().enumerate() {
            let got = -layout.rate(&read, Pool::Stomach, species);
            close(&format!("{species:?} fed"), got, emptied(&fed.stomach, at));
        }
    })
}

/// With no energy in it, a stomach of `V0` halves at `(a - b) (V_h ln 2 + V0 / 2) / h`, eqn 2's `V0 (a - b)` times
/// `1 + 2 V_h ln 2 / V0` at `h = 1/2`: 1.17329 at 200 and 1.0866 at 400.
#[test]
fn emptying_with_no_energy_halves_the_stomach_later_than_eqn_2_by_its_closed_form()
-> Result<(), InitializationFailure> {
    read(&[], |layout, rates| {
        for volume in [200.0, 400.0] {
            let ratio = half_time(layout, rates, [volume, 0.0, 0.0, 0.0]) / (volume * (A - B));
            let closed = 1.0 + 2.0 * EMPTYING_VOLUME * LN_2 / volume;
            assert!(
                (ratio - closed).abs() <= 1e-9 * closed,
                "from {volume}: the half-time is {ratio} of eqn 2's, the closed form {closed}"
            );
        }
    })
}

#[test]
fn emptying_halves_a_meal_at_its_forms_integrated_ratio_to_eqn_2() -> Result<(), InitializationFailure> {
    read(&[], |layout, rates| {
        for (volume, density, ratio) in [(200.0, 0.3, 1.0669), (600.0, 1.2, 1.0311), (864.0, 0.6, 1.0163)] {
            let each = density * DENSITY * volume / ENERGY.iter().sum::<f64>();
            let half = half_time(layout, rates, [volume, each, each, each]);
            let eqn_2 = volume * (A - B * exp(-density));
            let got = half / eqn_2;
            assert!(
                (got - ratio).abs() <= 1e-4 * ratio,
                "({volume}, {density}): the half-time is {got} of eqn 2's, the form's {ratio}"
            );
        }
    })
}

#[test]
fn water_is_absorbed_at_its_osmotic_row_at_three_points() -> Result<(), InitializationFailure> {
    let mut wet = Point::base();
    wet.intestine[WATER] = REFERENCE_WATER;
    let mut dry = Point::base();
    dry.intestine[WATER] = 0.0;
    let mut dilute = Point::base();
    for amount in &mut dilute.intestine[SODIUM..] {
        *amount *= 0.4;
    }
    read(&[], |layout, rates| {
        for (what, point) in [("at the reference water", wet), ("dilute", dilute)] {
            let got = layout.rate(&rates(&layout.unknowns(&point)), Pool::Plasma, Species::Water);
            close(what, got, water(&point));
        }
        let got = layout.rate(&rates(&layout.unknowns(&dry)), Pool::Plasma, Species::Water);
        close(
            "dry",
            got,
            -FILTRATION * osmoles(&dry.intestine) / REFERENCE_WATER,
        );
    })
}

#[test]
fn sodium_is_absorbed_by_drag_coupling_and_its_carrier() -> Result<(), InitializationFailure> {
    let fed = Point::base();
    let mut fasting = Point::base();
    fasting.intestine[GLUCOSE] = 0.0;
    read(&[], |layout, rates| {
        for (what, point) in [("fed", fed), ("with no glucose", fasting)] {
            let got = layout.rate(&rates(&layout.unknowns(&point)), Pool::Plasma, Species::Sodium);
            close(what, got, sodium(&point, DRAG_SODIUM) * chloride_gates(&point));
        }
    })?;
    read(&[("gi.drag-sodium", 0.0)], |layout, rates| {
        let got = layout.rate(&rates(&layout.unknowns(&fed)), Pool::Plasma, Species::Sodium);
        close("with no drag", got, sodium(&fed, 0.0) * chloride_gates(&fed));
    })
}

#[test]
fn potassium_is_absorbed_by_drag_alone() -> Result<(), InitializationFailure> {
    let mut dilute = Point::base();
    for amount in &mut dilute.intestine[SODIUM..] {
        *amount *= 0.4;
    }
    read(&[], |layout, rates| {
        for (what, point) in [("concentrated", Point::base()), ("dilute", dilute)] {
            let got = layout.rate(&rates(&layout.unknowns(&point)), Pool::Plasma, Species::Potassium);
            close(what, got, potassium(&point) * chloride_gates(&point));
        }
    })
}

/// The paired point's amounts over `W + W_r` and their products with `k_Cl` are exact in binary, so the linear term is
/// zero there.
#[test]
fn chloride_follows_its_cations_and_clears_the_unpaired_rest() -> Result<(), InitializationFailure> {
    let mut paired = Point::base();
    paired.intestine[WATER] = 192.0;
    paired.intestine[SODIUM] = 96.0;
    paired.intestine[POTASSIUM] = 32.0;
    paired.intestine[CHLORIDE] = 128.0;
    let short = Point::base();
    let mut over = Point::base();
    over.intestine[CHLORIDE] = 50.0;
    read(&[], |layout, rates| {
        assert_eq!(unpaired(&paired), 0.0);
        for (what, point) in [("paired", paired), ("short of chloride", short), ("over", over)] {
            let read = rates(&layout.unknowns(&point));
            let cations = layout.rate(&read, Pool::Plasma, Species::Sodium)
                + layout.rate(&read, Pool::Plasma, Species::Potassium);
            let chloride = layout.rate(&read, Pool::Plasma, Species::Chloride);
            let gates = chloride_gates(&point);
            assert!(
                (chloride - cations - unpaired(&point) * gates).abs() <= 1e-12 * chloride.abs(),
                "{what}: chloride {chloride} against its cations' {cations} and {} at gates {gates}",
                unpaired(&point)
            );
            close(
                what,
                chloride,
                (sodium(&point, DRAG_SODIUM) + potassium(&point) + unpaired(&point)) * gates,
            );
        }
    })
}

#[test]
fn glucose_and_amino_acids_are_absorbed_each_by_its_own_carrier() -> Result<(), InitializationFailure> {
    let mut even = Point::base();
    even.intestine[GLUCOSE] = 5.0;
    even.intestine[AMINO] = 5.0;
    read(&[], |layout, rates| {
        for (what, point) in [("fed", Point::base()), ("even", even)] {
            let read = rates(&layout.unknowns(&point));
            let absorbed = layout.rate(&read, Pool::Plasma, Species::Glucose);
            close(what, absorbed, glucose(&point));
            let amino = layout.rate(&read, Pool::Plasma, Species::AminoAcids);
            close(what, amino, carrier(&point, AMINO_CARRIER, AMINO));
        }
    })
}

#[test]
fn fat_moves_into_the_gut_beds_interstitium_and_never_its_plasma() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let ending = |pool| {
        let row = (body.rows().iter())
            .find(|row| match row.kind() {
                RowKind::Amount {
                    site,
                    species: Species::Triglyceride,
                    space,
                } => pool_of(site, space) == Some(pool),
                _ => false,
            })
            .unwrap_or_else(|| panic!("no triglyceride in {pool:?}"))
            .id();
        (body.columns().iter())
            .filter(|column| column.terms().iter().any(|&(at, _)| at == row))
            .count()
    };
    assert_eq!(
        ending(Pool::Plasma),
        0,
        "a triglyceride column ends in the gut bed's plasma"
    );
    assert_eq!(
        ending(Pool::Interstitium),
        1,
        "the chyle alone ends in the gut bed's interstitium"
    );
    let point = Point::base();
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let got = layout.rate(&read, Pool::Interstitium, Species::Triglyceride);
        close("into the interstitium", got, CHYLE * point.intestine[FAT]);
        assert_eq!(layout.rate(&read, Pool::Plasma, Species::Triglyceride), 0.0);
    })
}

#[test]
fn the_fecal_exits_take_their_shares_of_what_empties_and_chloride_leaves_with_its_cations()
-> Result<(), InitializationFailure> {
    let mut point = Point::base();
    for at in [SODIUM, POTASSIUM, GLUCOSE] {
        point.intestine[at] = 0.0;
    }
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let [water, sodium, potassium] = [WATER, SODIUM, POTASSIUM].map(|at| layout.leaving(&read, MEAL[at]));
        close("water", water, UNABSORBED[0] * emptied(&point.stomach, WATER));
        let gate = lumen_chloride(&point);
        close(
            "sodium",
            sodium,
            UNABSORBED[1] * emptied(&point.stomach, SODIUM) * gate,
        );
        close(
            "potassium",
            potassium,
            UNABSORBED[2] * emptied(&point.stomach, POTASSIUM) * gate,
        );
        let chloride = layout.leaving(&read, Species::Chloride);
        close("chloride with its cations", chloride, sodium + potassium);
    })
}

fn lumen_holding(held: &[usize]) -> Point {
    let mut point = Point::base();
    point.stomach = [0.0; 12];
    point.intestine = [0.0; 12];
    for &at in held {
        point.intestine[at] = INTESTINE_AMOUNTS[at];
    }
    point
}

#[test]
fn chloride_never_leaves_a_lumen_that_holds_none() -> Result<(), InitializationFailure> {
    let points = [
        lumen_holding(&[WATER, SODIUM]),
        lumen_holding(&[WATER, POTASSIUM]),
        lumen_holding(&[WATER, SODIUM, POTASSIUM, GLUCOSE]),
    ];
    read(&[], |layout, rates| {
        for point in &points {
            let read = rates(&layout.unknowns(point));
            let lumen = layout.rate(&read, Pool::Intestine, Species::Chloride);
            assert!(lumen >= 0.0, "chloride leaves a lumen holding none at {lumen}");
        }
    })
}

/// A lumen whose chloride falls short of its potassium, so the row secretes.
#[test]
fn chloride_never_leaves_a_plasma_that_holds_none() -> Result<(), InitializationFailure> {
    let mut point = lumen_holding(&[WATER, POTASSIUM]);
    point.intestine[CHLORIDE] = 0.5;
    point.plasma[1 + osmotic(Species::Chloride)] = 0.0;
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let plasma = layout.rate(&read, Pool::Plasma, Species::Chloride);
        assert!(plasma >= 0.0, "chloride leaves a plasma holding none at {plasma}");
    })
}

#[test]
fn glucose_waits_for_the_lumens_sodium() -> Result<(), InitializationFailure> {
    let point = lumen_holding(&[WATER, GLUCOSE]);
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let glucose = layout.rate(&read, Pool::Plasma, Species::Glucose);
        assert_eq!(glucose, 0.0, "glucose is absorbed without sodium");
        let sodium = layout.rate(&read, Pool::Intestine, Species::Sodium);
        assert!(sodium >= 0.0, "sodium leaves a lumen holding none at {sodium}");
    })
}

#[test]
fn the_feces_take_no_chloride_the_stomach_does_not_empty_into_a_lumen_holding_none()
-> Result<(), InitializationFailure> {
    let mut point = lumen_holding(&[WATER]);
    for at in [WATER, SODIUM, POTASSIUM] {
        point.stomach[at] = STOMACH_AMOUNTS[at];
    }
    read(&[], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let exit = layout.leaving(&read, Species::Chloride);
        let emptied = -layout.rate(&read, Pool::Stomach, Species::Chloride);
        assert!(
            exit <= emptied,
            "the feces take chloride at {exit} while the lumen gains {emptied}"
        );
    })
}

/// The feces' exits are read as what the body's rows lose, absorption's rows among them, so the bound is 1e-12 of
/// those rows' gross.
#[test]
fn the_feces_carry_no_charge_and_no_salt_out_of_a_lumen_holding_no_chloride()
-> Result<(), InitializationFailure> {
    let mut bare = lumen_holding(&[WATER, SODIUM, POTASSIUM]);
    for at in [WATER, SODIUM, POTASSIUM] {
        bare.stomach[at] = STOMACH_AMOUNTS[at];
    }
    let mut low = Point::base();
    low.intestine[CHLORIDE] = 0.05;
    let salts = [Species::Sodium, Species::Potassium, Species::Chloride];
    read(&[], |layout, rates| {
        for (what, point) in [
            ("base", Point::base()),
            ("no chloride", bare),
            ("low in chloride", low),
        ] {
            let read = rates(&layout.unknowns(&point));
            let left = salts.map(|species| layout.leaving(&read, species));
            let gross = salts.map(|species| layout.gross(&read, species));
            let bound = 1e-12 * gross.iter().sum::<f64>();
            let charge = left[0] + left[1] - left[2];
            assert!(
                charge.abs() <= bound,
                "{what}: the feces carry {charge} of charge, over {bound}"
            );
            if point.intestine[CHLORIDE] == 0.0 {
                for (species, left) in salts.iter().zip(left) {
                    assert!(left.abs() <= bound, "{what}: {species:?} leaves at {left}");
                }
            }
        }
    })
}

/// Absorption is read on the gut bed's plasma, which no other row of the fixture moves, so the bound is 1e-12 of the
/// three salt rows' gross there.
#[test]
fn absorption_carries_no_charge_but_the_gated_linear_term_and_no_salt_out_of_a_lumen_holding_no_chloride()
-> Result<(), InitializationFailure> {
    let mut low = Point::base();
    low.intestine[CHLORIDE] = 0.05;
    let bare = lumen_holding(&[WATER, SODIUM, POTASSIUM, GLUCOSE]);
    let mut plasma_low = Point::base();
    plasma_low.plasma[1 + osmotic(Species::Chloride)] = 0.05;
    let mut paired = Point::base();
    paired.intestine[WATER] = 192.0;
    paired.intestine[SODIUM] = 96.0;
    paired.intestine[POTASSIUM] = 32.0;
    paired.intestine[CHLORIDE] = 128.0;
    let salts = [Species::Sodium, Species::Potassium, Species::Chloride];
    read(&[], |layout, rates| {
        assert_eq!(unpaired(&paired), 0.0);
        for (what, point) in [
            ("base", Point::base()),
            ("low in chloride", low),
            ("no chloride", bare),
            ("plasma low in chloride", plasma_low),
            ("paired", paired),
        ] {
            let read = rates(&layout.unknowns(&point));
            let [sodium, potassium, chloride] =
                salts.map(|species| layout.rate(&read, Pool::Plasma, species));
            let bound = 1e-12 * (sodium.abs() + potassium.abs() + chloride.abs());
            let charge = sodium + potassium - chloride;
            let linear = -chloride_gates(&point) * unpaired(&point);
            assert!(
                (charge - linear).abs() <= bound,
                "{what}: absorption carries {charge} of charge against {linear}, over {bound}"
            );
            if point.intestine[CHLORIDE] == 0.0 {
                for (species, rate) in [(Species::Sodium, sodium), (Species::Potassium, potassium)] {
                    assert!(rate.abs() <= bound, "{what}: {species:?} is absorbed at {rate}");
                }
            }
        }
    })
}

fn each_refused(keys: &[&'static str], value: f64) -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let core = ReferenceIntegrator::new(SECOND);
    for &key in keys {
        let store = MemoryStore::default();
        let (port, packet) = (BoundaryPort::new(Vec::new())?, packet(&body, &[(key, value)])?);
        let admitted = admit_solved(&body, packet, port, &core, &lens, &store);
        assert!(
            matches!(
                admitted,
                Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet { key: refused, .. }))
                    if refused == ParameterKey::new(key)
            ),
            "{key} at {value} is not refused"
        );
    }
    Ok(())
}

#[test]
fn a_fecal_or_drag_share_above_one_is_refused() -> Result<(), InitializationFailure> {
    let shares = [
        "gi.unabsorbed-water",
        "gi.unabsorbed-sodium",
        "gi.unabsorbed-potassium",
        "gi.drag-sodium",
        "gi.drag-potassium",
    ];
    each_refused(&shares, 1.0625)
}

#[test]
fn a_zero_half_or_width_is_refused() -> Result<(), InitializationFailure> {
    let halves = [
        "gi.chloride-half",
        "gi.drag-width",
        "gi.glucose-carrier-sodium-half",
    ];
    each_refused(&halves, 0.0)
}

#[test]
fn drag_carries_no_salt_out_of_a_plasma_that_holds_none() -> Result<(), InitializationFailure> {
    let mut point = Point::base();
    point.intestine[GLUCOSE] = 0.0;
    for at in [SODIUM, POTASSIUM] {
        point.plasma[1 + osmotic(MEAL[at])] = 0.0;
    }
    read(&[("gi.sodium-carrier-most", 0.0)], |layout, rates| {
        let read = rates(&layout.unknowns(&point));
        let water = layout.rate(&read, Pool::Plasma, Species::Water);
        assert!(water < 0.0, "the lumen draws no water: {water}");
        for species in [Species::Sodium, Species::Potassium] {
            let plasma = layout.rate(&read, Pool::Plasma, species);
            assert!(
                plasma >= 0.0,
                "{species:?} leaves a plasma holding none at {plasma}"
            );
        }
    })
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_length_that_ends_past_the_clock() {
    let _ = body_standing_intake(anchor_moment(), 35);
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_length_no_u64_holds() {
    let _ = body_standing_intake(anchor_moment(), 64);
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_start_whose_length_ends_past_the_last_instant() {
    let _ = body_standing_intake(SimTime::from_ns(u64::MAX - 500_000_000), 0);
}
