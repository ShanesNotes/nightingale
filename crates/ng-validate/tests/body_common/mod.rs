extern crate alloc;

use core::cell::Cell;
use ng_contract::*;
use ng_validate::{anchor_moment, body_packet_with_the_drive_scale_held};

pub const MILLISECOND: u64 = 1_000_000;
pub const SECOND: u64 = 1_000 * MILLISECOND;
pub const QUARTER: f64 = 0.25;

pub struct Counted {
    pub core: ng_solver::Core,
    pub solves: Cell<u64>,
}

impl Counted {
    pub fn new(step_ns: u64) -> Self {
        Self {
            core: ng_solver::Core::new(step_ns),
            solves: Cell::new(0),
        }
    }
}

impl CoupledSolver for Counted {
    fn resolution(&self) -> DeclaredResolution {
        self.core.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.core.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.solves.set(self.solves.get() + 1);
        self.core.solve(problem, ticket)
    }
}

/// The body's first minute against body 26's ceilings, twice today's counts but for steps, which the heart sets.
#[derive(Clone, Copy, Debug)]
pub struct Counts {
    pub rows: usize,
    pub jacobian_nonzeros: usize,
    pub steps: u64,
    pub solves: u64,
}

pub const CEILINGS: Counts = Counts {
    rows: 2_744,
    jacobian_nonzeros: 17_784,
    steps: 14_000,
    solves: 29_000,
};

pub fn structural_counts(body: &CompiledBody) -> (usize, usize) {
    (body.rows().len(), body.sparsity().unknowns().len())
}

pub fn over_ceilings(counts: Counts, ceilings: Counts) -> Vec<&'static str> {
    let over = [
        ("rows", counts.rows > ceilings.rows),
        (
            "jacobian_nonzeros",
            counts.jacobian_nonzeros > ceilings.jacobian_nonzeros,
        ),
        ("steps", counts.steps > ceilings.steps),
        ("solves", counts.solves > ceilings.solves),
    ];
    over.into_iter()
        .filter(|(_, over)| *over)
        .map(|(name, _)| name)
        .collect()
}

pub type Figure = (f64, f64);

/// Where a hydrogen combination's pools sit: all at a work's payer, else one at the liver bed, whose cells trade their
/// fuels with the blood (body ticket 14), else anywhere. A row of another book takes `Anywhere`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sits {
    Anywhere,
    AtAPayer,
    AtTheLiver,
}

impl Sits {
    pub fn of(sites: &[SiteId]) -> Self {
        let payer = |site: &SiteId| matches!(site.key(), "coronary bed" | "muscle bed");
        if sites.iter().all(payer) {
            Sits::AtAPayer
        } else if sites.iter().any(|site| site.key() == "liver bed") {
            Sits::AtTheLiver
        } else {
            Sits::Anywhere
        }
    }
}

pub const RULE: [(Book, Sits, [Figure; 3]); 16] = [
    (Book::Energy, Sits::Anywhere, [(1e6, 2e6), (1e5, 2e5), (8e4, 9e4)]),
    (
        Book::Element(Element::Carbon),
        Sits::Anywhere,
        [(5e2, 6e2), (2e1, 3e1), (7.0, 8.0)],
    ),
    (
        Book::Element(Element::Oxygen),
        Sits::Anywhere,
        [(1e4, 2e4), (3e1, 4e1), (6.0, 7.0)],
    ),
    (
        Book::Element(Element::Hydrogen),
        Sits::Anywhere,
        [(1e-4, 2e-4), (1e-5, 2e-5), (2e-6, 3e-6)],
    ),
    (
        Book::Element(Element::Hydrogen),
        Sits::AtAPayer,
        [(1.0, 2.0), (1e-1, 2e-1), (1e-2, 2e-2)],
    ),
    (
        Book::Element(Element::Hydrogen),
        Sits::AtTheLiver,
        [(6e-2, 7e-2), (6e-3, 7e-3), (1e-5, 2e-5)],
    ),
    (
        Book::Of(Species::NitrogenGas),
        Sits::Anywhere,
        [(1e4, 2e4), (1e1, 2e1), (4.0, 5.0)],
    ),
    (
        Book::Of(Species::Water),
        Sits::Anywhere,
        [(7e-2, 8e-2), (6e-3, 7e-3), (4e-3, 5e-3)],
    ),
    (
        Book::Of(Species::Sodium),
        Sits::Anywhere,
        [(5e-3, 6e-3), (5e-4, 6e-4), (4e-5, 5e-5)],
    ),
    (
        Book::Of(Species::Chloride),
        Sits::Anywhere,
        [(5e-3, 6e-3), (5e-4, 6e-4), (3e-5, 4e-5)],
    ),
    (
        Book::Of(Species::Potassium),
        Sits::Anywhere,
        [(5e-4, 6e-4), (5e-5, 6e-5), (1e-6, 2e-6)],
    ),
    (
        Book::Of(Species::Vasopressin),
        Sits::Anywhere,
        [(2e-1, 3e-1), (1e-2, 2e-2), (2e-3, 3e-3)],
    ),
    (
        Book::Of(Species::Renin),
        Sits::Anywhere,
        [(1e-3, 2e-3), (4e-5, 5e-5), (5e-5, 6e-5)],
    ),
    (
        Book::Of(Species::AngiotensinII),
        Sits::Anywhere,
        [(1e-2, 2e-2), (3e-4, 4e-4), (3e-4, 4e-4)],
    ),
    (
        Book::Of(Species::Aldosterone),
        Sits::Anywhere,
        [(1e-4, 2e-4), (1e-5, 2e-5), (1e-5, 2e-5)],
    ),
    (
        Book::Of(Species::NatriureticPeptide),
        Sits::Anywhere,
        [(2e-1, 3e-1), (1e-2, 2e-2), (1e-2, 2e-2)],
    ),
];
pub const WIDEST: Figure = (1e1, 2e1);

pub fn holds(body: &CompiledBody, (book, sits): (Book, Sits), quantity: QuantityId) -> bool {
    let combination = &body.conserved_basis().combinations()[quantity.index()];
    match (book, combination.book()) {
        (Book::Energy, Book::Of(Species::Energy)) => true,
        (Book::Element(Element::Hydrogen), Book::Element(Element::Hydrogen)) => {
            let sites: Vec<SiteId> = (combination.terms().iter())
                .filter_map(|(row, _)| match body.rows()[row.index()].kind() {
                    RowKind::Amount { site, .. } => Some(site),
                    RowKind::Memory(_) | RowKind::Algebraic(_) => None,
                })
                .collect();
            Sits::of(&sites) == sits
        }
        (row, of) => row == of,
    }
}

pub fn lead(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

pub fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let origin = || Measure::new(0.0).expect("finite");
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(origin(), origin(), origin()))
        .id()
}

pub fn finite<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

/// A stated tolerance at a value: the packet's figures, written in the test and not read from the packet.
pub fn error_scale(value: f64) -> f64 {
    1e-9 + 1e-10 * value.abs()
}

/// The clock's cosine and sine at the anchor, 06:55, minute 415 of the day's 1,440.
#[allow(dead_code)]
pub const ANCHOR_CLOCK: (f64, f64) = (-0.237685892326173, 0.9713420698132614);
/// The clock's cosine and sine at each minute the reference run reaches, 06:55 to 06:59.
#[allow(dead_code)]
pub const RUN_CLOCK: [(f64, f64); 5] = [
    ANCHOR_CLOCK,
    (-0.24192189559966773, 0.9702957262759965),
    (-0.24615329302899303, 0.9692309097067544),
    (-0.25038000405444144, 0.9681476403781077),
    (-0.2546019482055276, 0.9670459389139431),
];

#[allow(dead_code)]
pub fn parameter(provenance: &InitializationProvenance, name: &'static str) -> Compensated {
    (provenance.values().iter())
        .find_map(|record| match record.name {
            ValueName::Parameter { key, .. } if key == ParameterKey::new(name) => Some(record.value),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no parameter {name}"))
}

#[allow(dead_code)]
pub struct SetPointLaw {
    mean: f64,
    terms: [f64; 5],
    pub speed: f64,
}
#[allow(dead_code)]
impl SetPointLaw {
    pub fn of(provenance: &InitializationProvenance) -> Self {
        let value = |name| lead(parameter(provenance, name));
        Self {
            mean: value("ns.thermostat-target"),
            terms: [
                "ns.target-day-cosine",
                "ns.target-day-sine",
                "ns.target-half-day-cosine",
                "ns.target-half-day-sine",
                "ns.target-sleep-step",
            ]
            .map(value),
            speed: value("ns.thermostat-speed"),
        }
    }
    /// Research 12's set point's target at a clock reading and sleep state,
    /// `M + a_1 C + b_1 S + a_2 (C C - S S) + b_2 S C + d s`.
    pub fn target(&self, (cosine, sine): (f64, f64), asleep: f64) -> f64 {
        let factors = [cosine, sine, cosine * cosine - sine * sine, sine * cosine, asleep];
        (self.terms.iter().zip(factors)).fold(self.mean, |sum, (term, factor)| sum + term * factor)
    }
}

pub fn every_column(body: &CompiledBody) -> Vec<ColumnId> {
    let mut columns: Vec<ColumnId> = (body.instances().iter())
        .filter_map(|instance| match instance.target() {
            Target::Column(column) => Some(column),
            Target::Row(_) => None,
        })
        .collect();
    columns.sort();
    columns.dedup();
    assert_eq!(columns.len(), body.columns().len(), "a column no law moves");
    columns
}

pub fn count(body: &CompiledBody, column: ColumnId, on: impl Fn(SiteId, Species, Space) -> bool) -> f64 {
    (body.columns()[column.index()].terms().iter())
        .filter(|(row, _)| match body.rows()[row.index()].kind() {
            RowKind::Amount { site, species, space } => on(site, species, space),
            RowKind::Memory(_) | RowKind::Algebraic(_) => false,
        })
        .map(|&(_, count)| count as f64)
        .sum()
}

pub fn burns(body: &CompiledBody, column: ColumnId) -> bool {
    let origin = body.columns()[column.index()].origin();
    origin.owner == "MT"
        && ["glucose burn", "fatty acid burn", "glycolysis", "lactate burn"].contains(&origin.local)
}

/// The liver's reactions take oxygen and post heat in the liver bed as the burns do, and they are no burn: they follow
/// the liver's fuels and not a bed's oxygen demand, so the burns' respiratory quotient leaves them out.
pub fn liver_reacts(body: &CompiledBody, column: ColumnId) -> bool {
    let origin = body.columns()[column.index()].origin();
    origin.owner == Hepatic::CARD
        && [
            "glycogen made",
            "glycogen broken down",
            "glucose from lactate",
            "glucose from glycerol",
            "amino acids into urea and glucose",
        ]
        .contains(&origin.local)
}

pub fn at_bed(body: &CompiledBody, column: ColumnId, bed: SiteId) -> bool {
    body.columns()[column.index()].context() == Context::Site(bed)
}

pub fn pays_work(body: &CompiledBody, column: ColumnId) -> bool {
    ["stroke work", "wall work"].contains(&body.columns()[column.index()].origin().local)
}

#[allow(dead_code)]
#[derive(Debug)]
pub struct Burned {
    pub oxygen: f64,
    pub lung_bed_oxygen: f64,
    pub carbon_dioxide: f64,
    pub lung_bed_carbon_dioxide: f64,
    pub energy: f64,
    pub liver_oxygen: f64,
    pub liver_carbon_dioxide: f64,
    pub liver_energy: f64,
    pub to_core: f64,
    pub work: f64,
}

pub fn burned(body: &CompiledBody, columns: &[ColumnId], from: &[f64], to: &[f64]) -> Burned {
    let lung = site::<CapillaryBed>("pulmonary bed");
    let bed_thermal = |site: SiteId, species, space| {
        species == Species::Energy && space == Space::Thermal && site.key().ends_with(" bed")
    };
    let core = site::<TissueSite>("body");
    let core_thermal =
        |site: SiteId, species, space| site == core && species == Species::Energy && space == Space::Thermal;
    let mut burned = Burned {
        oxygen: 0.0,
        lung_bed_oxygen: 0.0,
        carbon_dioxide: 0.0,
        lung_bed_carbon_dioxide: 0.0,
        energy: 0.0,
        liver_oxygen: 0.0,
        liver_carbon_dioxide: 0.0,
        liver_energy: 0.0,
        to_core: 0.0,
        work: 0.0,
    };
    for column in columns {
        let moved = to[column.index()] - from[column.index()];
        let of = |gas: Species| count(body, *column, |_, species, _| species == gas);
        if burns(body, *column) {
            let (oxygen, made) = (-of(Species::Oxygen) * moved, of(Species::CarbonDioxide) * moved);
            burned.oxygen += oxygen;
            burned.carbon_dioxide += made;
            burned.energy += of(Species::Energy) * moved;
            if at_bed(body, *column, lung) {
                burned.lung_bed_oxygen += oxygen;
                burned.lung_bed_carbon_dioxide += made;
            }
        } else if liver_reacts(body, *column) {
            burned.liver_oxygen -= of(Species::Oxygen) * moved;
            burned.liver_carbon_dioxide += of(Species::CarbonDioxide) * moved;
            burned.liver_energy += of(Species::Energy) * moved;
        } else if pays_work(body, *column) {
            burned.work -= count(body, *column, bed_thermal) * moved;
        } else if count(body, *column, bed_thermal) < 0.0 {
            burned.to_core += count(body, *column, core_thermal) * moved;
        }
    }
    burned
}

const LEAK_NOTE: &str = "synthetic: a test's leak";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leak {
    Oxygen,
    Carbon,
    NitrogenGas,
    Vasopressin,
}
impl Leak {
    #[allow(dead_code)]
    pub fn size(self) -> f64 {
        match self {
            Leak::Oxygen => 6e1,
            Leak::Carbon => 5e1,
            Leak::NitrogenGas => 3e1,
            Leak::Vasopressin => 3e-2,
        }
    }
    /// Each route's rate is sized so its row nets its size over the window it is refused in. The lungs breathe most of
    /// the nitrogen gas in their gas out within a breath, so its route is near six times its size. That gas lowers
    /// oxygen's row by about a third of each unit and carbon's by about a fortieth, so carbon dioxide's route takes
    /// back carbon's share, and oxygen gas's route makes up what oxygen's row lacks of its size after the two oxygen
    /// atoms each carbon dioxide brings.
    pub fn route(self) -> (f64, &'static str) {
        match self {
            Leak::Oxygen => (5.82, "oxygen gas into the arteries' blood"),
            Leak::Carbon => (5.39e1, "carbon dioxide into the arteries' blood"),
            Leak::NitrogenGas => (1.73e2, "nitrogen gas into the pulmonary bed's gas"),
            Leak::Vasopressin => (2.25e-2, "vasopressin into the central veins' blood"),
        }
    }
}

#[allow(dead_code)]
pub fn gate(at: u64, gate: Gate) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(&[u8::from(gate == Gate::Open)]));
    BoundaryEvent::new(
        id,
        SimTime::from_ns(anchor_moment().nanoseconds() + at),
        BoundaryInput::Void(gate),
    )
}

#[allow(dead_code)]
pub fn leaking_packet(body: &CompiledBody, rate: f64) -> ParameterPacket<SyntheticFixture> {
    let mut packet = body_packet_with_the_drive_scale_held(body, finite(rate)).expect("a packet");
    let (key, at) = (ParameterKey::new, Binding::Body);
    let route = |leak: Leak| leak.route().0;
    let stated = [
        packet.synthetic(
            key("bd.oxygen-leak"),
            at,
            finite::<Rate<Oxygen>>(route(Leak::Oxygen)),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.carbon-dioxide-leak"),
            at,
            finite::<Rate<CarbonDioxide>>(route(Leak::Carbon)),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.nitrogen-gas-leak"),
            at,
            finite::<Rate<NitrogenGas>>(route(Leak::NitrogenGas)),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.vasopressin-leak"),
            at,
            finite::<Rate<Vasopressin>>(route(Leak::Vasopressin)),
            LEAK_NOTE,
        ),
    ];
    for stated in stated {
        stated.expect("once");
    }
    packet
}
