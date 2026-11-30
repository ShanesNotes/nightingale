extern crate alloc;

use core::cell::Cell;
use ng_contract::*;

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

pub const RULE: [(Book, bool, [Figure; 3]); 11] = [
    (Book::Energy, false, [(2e6, 3e6), (1e5, 2e5), (7e4, 8e4)]),
    (
        Book::Element(Element::Carbon),
        false,
        [(6e2, 7e2), (2e1, 3e1), (9.0, 1e1)],
    ),
    (
        Book::Element(Element::Oxygen),
        false,
        [(9e3, 1e4), (3e1, 4e1), (6.0, 7.0)],
    ),
    (
        Book::Element(Element::Hydrogen),
        false,
        [(1e-4, 2e-4), (1e-5, 2e-5), (1e-6, 2e-6)],
    ),
    (
        Book::Element(Element::Hydrogen),
        true,
        [(0.3, 0.4), (3e-2, 4e-2), (1e-2, 2e-2)],
    ),
    (
        Book::Of(Species::NitrogenGas),
        false,
        [(1e4, 2e4), (1e1, 2e1), (7.0, 8.0)],
    ),
    (
        Book::Of(Species::Water),
        false,
        [(1e-1, 2e-1), (6e-3, 7e-3), (3e-3, 4e-3)],
    ),
    (
        Book::Of(Species::Sodium),
        false,
        [(8e-3, 9e-3), (8e-4, 9e-4), (3e-5, 4e-5)],
    ),
    (
        Book::Of(Species::Chloride),
        false,
        [(8e-3, 9e-3), (8e-4, 9e-4), (3e-5, 4e-5)],
    ),
    (
        Book::Of(Species::Potassium),
        false,
        [(2e-4, 3e-4), (2e-5, 3e-5), (4e-7, 5e-7)],
    ),
    (
        Book::Of(Species::Vasopressin),
        false,
        [(5e-2, 6e-2), (4e-3, 5e-3), (3e-4, 4e-4)],
    ),
];
pub const WIDEST: Figure = (1e1, 2e1);

pub fn paid_by_a_works_payer(body: &CompiledBody, terms: &[(RowId, i64)]) -> bool {
    terms.iter().all(|(row, _)| {
        matches!(body.rows()[row.index()].kind(), RowKind::Amount { site, .. } if matches!(site.key(), "coronary bed" | "muscle bed"))
    })
}

pub fn holds(body: &CompiledBody, (book, at_payer): (Book, bool), quantity: QuantityId) -> bool {
    let combination = &body.conserved_basis().combinations()[quantity.index()];
    match (book, combination.book()) {
        (Book::Energy, Book::Of(Species::Energy)) => true,
        (Book::Element(Element::Hydrogen), Book::Element(Element::Hydrogen)) => {
            paid_by_a_works_payer(body, combination.terms()) == at_payer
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
        } else if pays_work(body, *column) {
            burned.work -= count(body, *column, bed_thermal) * moved;
        } else if count(body, *column, bed_thermal) < 0.0 {
            burned.to_core += count(body, *column, core_thermal) * moved;
        }
    }
    burned
}
