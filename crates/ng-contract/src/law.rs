use crate::catalog::{self, Coupling, Defines, Reads};
use crate::identity::{Canonical, Seal};
use crate::quantity::dimension;
use crate::scope::ENCLOSURE_PRESSURE;
use crate::{
    Admissible, AdmissibleSet, AdmissionError, Airway, Alimentary, Basis, Blood, Boundary, CapillaryBed,
    Conductance, Deviation, Dimension, Dimensionless, Includes, Landmark, Lasting, Length, Metabolism,
    Network, NonMaterial, Owner, ParameterKey, PerEdge, PerSite, Pressure, Product, Quotient, Rate, Reactant,
    Reference, SameDimension, Sensed, SiteSet, Sites, Space, Species, Substance, Temperature, Time, Urinary,
    ValidityRange, Volume, Water,
};
use core::cell::Cell;
use core::marker::PhantomData;
use core::num::NonZeroU32;

/// Invariant in `'a`, so values branded by two assemblies or two kernels never unify.
pub(crate) type Brand<'a> = PhantomData<fn(&'a ()) -> &'a ()>;

/// A law's name: its owner's card name and the slot, mode variable, route family or boundary it
/// serves. A name exists before any law is attached, so a refusal can name an omitted law.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LawName {
    pub owner: &'static str,
    pub local: &'static str,
}
/// One value of one mode variable of the owner the surrounding name gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ModeValue {
    pub variable: &'static str,
    pub value: &'static str,
}
/// Where a law holds: in every mode of its owner, or while one mode variable has one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Predicate {
    EveryMode,
    Only(ModeValue),
}

/// A declared scheduling constraint. It never makes an organ lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateClass {
    band: RateBand,
    maximum_ns: u64,
}
impl RateClass {
    pub(crate) const UNMOVED: Self = Self {
        band: RateBand::Hours,
        maximum_ns: u64::MAX,
    };
    /// Refuses a zero interval.
    pub fn new(band: RateBand, maximum_ns: u64) -> Result<Self, AdmissionError> {
        if maximum_ns == 0 {
            return Err(AdmissionError::ZeroRateInterval);
        }
        Ok(Self { band, maximum_ns })
    }
    pub fn band(&self) -> RateBand {
        self.band
    }
    /// The longest interval of simulated time, in nanoseconds, the process tolerates.
    pub fn maximum_ns(&self) -> u64 {
        self.maximum_ns
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RateBand {
    Wave,
    Beat,
    Reflex,
    Minutes,
    Hours,
}

/// The context of a kernel declared once for the whole body.
pub enum Body {}
mod edges {
    pub trait Sealed {}
}
/// The context of a kernel declared once for every edge of one route: what each end holds and whose value an
/// unbound edge parameter falls back to.
pub trait EdgeKind: edges::Sealed {
    type From: SiteSet;
    type To: SiteSet;
    const NETWORK: Network;
}
macro_rules! edge_kinds {
    ($($(#[$doc:meta])* $name:ident: $from:ty => $to:ty, $network:ident;)*) => {$(
        $(#[$doc])*
        pub enum $name {}
        impl edges::Sealed for $name {}
        impl EdgeKind for $name {
            type From = $from;
            type To = $to;
            const NETWORK: Network = Network::$network;
        }
    )*};
}
edge_kinds! {
    /// Every vascular edge with no valve: in a body that carries more than water, its flow is an algebraic row.
    VascularEdge: Blood => Blood, Vascular;
    /// Every vascular edge with a valve: its flow is memory and its laws hold by mode.
    ValveEdge: Blood => Blood, Vascular;
    /// Every lymph edge: a bed's interstitium to a vessel's lumen.
    LymphEdge: CapillaryBed => Blood, Lymph;
    /// Every urinary edge out of a bed: its plasma to a lumen.
    FilterEdge: Blood => Urinary, Urinary;
    /// Every urinary edge between two lumens.
    TubuleEdge: Urinary => Urinary, Urinary;
    /// Every reclaim edge: a lumen back to a bed's plasma.
    ReclaimEdge: Urinary => Blood, Reclaim;
    /// Every airway edge: one site's gas to the next, toward the alveolar gas.
    AirwayEdge: Airway => Airway, Airway;
    /// Every gut edge between two lumens: the stomach to the small intestine.
    GutEdge: Alimentary => Alimentary, Gut;
    /// Every gut edge into a bed: a lumen to the bed whose wall absorbs it.
    AbsorbingEdge: Alimentary => CapillaryBed, Gut;
}

/// A wall between two spaces of one capillary bed, crossed one species at a time. Water crosses the capillary wall by
/// Starling's law, and each other species crosses it by its exchange. The tubule wall's crossings are reclaim, and the
/// gut wall's are passages. These are the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wall {
    /// The cell membrane: interstitium to cells.
    Cell,
    /// The gas-exchange surface: gas to plasma.
    Alveolar,
    /// The lining that wets the gas: interstitium to gas, the water that humidifies a breath.
    Lining,
    /// Plasma to cells, past the interstitium: fat that the capillaries' lipase hands to a bed's cells.
    Endothelium,
}
impl Wall {
    const fn at(self) -> usize {
        match self {
            Wall::Cell => 6,
            Wall::Alveolar => 7,
            Wall::Lining => 8,
            Wall::Endothelium => 9,
        }
    }
    const fn crossed(self) -> &'static [Crossed] {
        match self {
            Wall::Cell => &[Crossed::Cell],
            Wall::Alveolar => &[Crossed::Alveolar],
            Wall::Lining => &[Crossed::Lining],
            Wall::Endothelium => &[Crossed::Capillary, Crossed::Cell],
        }
    }
}

/// A route along the edges of a network, one species at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Passage {
    /// Gas to gas along every airway edge: a breath in, or out at a negative rate.
    Airway,
    /// Lumen to lumen along every gut edge between two lumens.
    Transit,
    /// A gut lumen to its bed's plasma along every absorbing edge.
    Absorption,
    /// A gut lumen to its bed's interstitium along every absorbing edge: fat that leaves by the lymph.
    Chyle,
    /// The bed's cells to the gut lumen, against every absorbing edge: what the gut's cells shed.
    Shedding,
    /// The bed's cells to the urinary lumen, against every reclaim edge: what the tubule's cells secrete.
    Secretion,
}
impl Passage {
    const fn at(self) -> usize {
        match self {
            Passage::Airway => 10,
            Passage::Transit => 11,
            Passage::Absorption => 12,
            Passage::Chyle => 13,
            Passage::Shedding => 14,
            Passage::Secretion => 15,
        }
    }
}

/// Energy between the beds and the heat stores. The core store is the energy in the thermal space of the containment
/// tree's root, when the root is a tissue site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HeatRoute {
    /// Each capillary bed's heat to the core store.
    FromBeds,
    /// The core store to the store a bed sits in, at that bed, as its blood carries it.
    CarriedByBlood,
    /// The core store to each other tissue site's store, through tissue.
    Conduction,
    /// Metabolism's chemical energy into each bed's heat: the work of its cells' pumps.
    Pumps,
    /// Each bed's own heat into the core store: cellular pump work paid by that bed's fuel with no receipt.
    PaidPumps,
}
impl HeatRoute {
    const fn name(self) -> &'static str {
        match self {
            HeatRoute::FromBeds => "bed heat",
            HeatRoute::CarriedByBlood => "heat carried by blood",
            HeatRoute::Conduction => "conduction",
            HeatRoute::Pumps => "pump work",
            HeatRoute::PaidPumps => crate::scope::PAID_PUMP_WORK,
        }
    }
}

/// One kind of transfer the map implies. In a body that carries more than water, a fluid route's water rate is a row
/// and it carries every species both ends hold; any other route moves its one species. A route stands wherever its
/// two pools exist, so the schema's pools say where a law reaches and no law names a site.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Family {
    Circulation,
    Valves,
    Sinusoids,
    Starling,
    Lymph,
    Filtration,
    Tubular,
    Reclaim(Species),
    Release(Species),
    Reuptake(Species),
    Binding(Sites, Species),
    Exchange(Species),
    StrokeWork,
    GravityWork,
    WallWork,
    Dissipation,
    Across(Wall, Sites, Species),
    Along(Passage, Species),
    Heat(HeatRoute),
}
impl Family {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Family::Circulation => "circulation",
            Family::Valves => "valves",
            Family::Sinusoids => "sinusoids",
            Family::Starling => "starling",
            Family::Lymph => "lymph",
            Family::Filtration => "filtration",
            Family::Tubular => "tubular flow",
            Family::Reclaim(species) => species.names()[0],
            Family::Release(species) => species.names()[1],
            Family::Reuptake(species) => species.names()[2],
            Family::Binding(_, species) => species.names()[3],
            Family::Exchange(species) => species.names()[5],
            Family::StrokeWork => "stroke work",
            Family::GravityWork => "gravity work",
            Family::WallWork => "wall work",
            Family::Dissipation => "dissipation",
            Family::Across(wall, _, species) => species.names()[wall.at()],
            Family::Along(passage, species) => species.names()[passage.at()],
            Family::Heat(route) => route.name(),
        }
    }
    pub(crate) fn fluid(self) -> bool {
        matches!(
            self,
            Family::Circulation
                | Family::Valves
                | Family::Sinusoids
                | Family::Starling
                | Family::Lymph
                | Family::Filtration
                | Family::Tubular
        )
    }
    pub(crate) fn vascular(self) -> bool {
        matches!(
            self,
            Family::Circulation | Family::Valves | Family::Sinusoids | Family::GravityWork
        )
    }
    pub(crate) fn transport(self) -> Option<(&'static [Crossed], Species)> {
        match self {
            Family::Exchange(species) => Some((&[Crossed::Capillary], species)),
            Family::Across(wall, _, species) => Some((wall.crossed(), species)),
            Family::Circulation
            | Family::Valves
            | Family::Sinusoids
            | Family::Starling
            | Family::Lymph
            | Family::Filtration
            | Family::Tubular
            | Family::Reclaim(_)
            | Family::Release(_)
            | Family::Reuptake(_)
            | Family::Binding(..)
            | Family::StrokeWork
            | Family::GravityWork
            | Family::WallWork
            | Family::Dissipation
            | Family::Along(..)
            | Family::Heat(_) => None,
        }
    }
    pub(crate) fn missing_pool(self, owner: &'static str) -> MissingPool {
        match self {
            Family::Release(_) | Family::Reuptake(_) => MissingPool::DropIfNone,
            Family::Across(Wall::Cell, Sites::Class(crate::Class::CapillaryBed), Species::Iron)
                if owner == crate::Hematology::CARD =>
            {
                MissingPool::DropEither
            }
            Family::Binding(..) | Family::Heat(HeatRoute::Conduction | HeatRoute::CarriedByBlood) => {
                MissingPool::SelectBy(End::To)
            }
            Family::Circulation
            | Family::Valves
            | Family::Sinusoids
            | Family::Starling
            | Family::Lymph
            | Family::Filtration
            | Family::Tubular
            | Family::Reclaim(_)
            | Family::Exchange(_)
            | Family::StrokeWork
            | Family::GravityWork
            | Family::WallWork
            | Family::Dissipation
            | Family::Across(Wall::Cell | Wall::Alveolar | Wall::Lining | Wall::Endothelium, ..)
            | Family::Along(
                Passage::Airway
                | Passage::Transit
                | Passage::Absorption
                | Passage::Chyle
                | Passage::Shedding
                | Passage::Secretion,
                _,
            )
            | Family::Heat(HeatRoute::FromBeds | HeatRoute::Pumps | HeatRoute::PaidPumps) => {
                MissingPool::Refuse
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MissingPool {
    Refuse,
    DropEither,
    DropIfNone,
    SelectBy(End),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Crossed {
    Capillary,
    Cell,
    Alveolar,
    Lining,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum End {
    From,
    To,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Input(Input),
    Zero(String),
    Add([usize; 2]),
    Subtract([usize; 2]),
    Multiply([usize; 2]),
    Divide([usize; 2]),
    AsDimension([usize; 1]),
    Scale([usize; 2]),
    SmoothMax([usize; 3]),
    SmoothMin([usize; 3]),
    Exp([usize; 1]),
    Logistic([usize; 1]),
    Ln([usize; 1]),
    Deviation([usize; 2]),
    Relax([usize; 3]),
    ConductanceFlow([usize; 2]),
    Volume([usize; 1]),
    Upwind([usize; 5]),
    Expm1([usize; 1]),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Input {
    Parameter(ParameterKey),
    SiteParameter(ParameterKey),
    EdgeParameter(ParameterKey),
    EndParameter(ParameterKey, End),
    Memory(&'static str),
    Algebraic(&'static str),
    Read(Source, Where),
    Draw(&'static str),
    Forcing(&'static str),
    Height(Where),
    Inflow,
    EdgeFlow,
    BedInflow,
}
/// Where a read lands, from the kernel's own place. The compiler resolves it against the map, so a law says what it
/// reads and never where that is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Where {
    Here,
    Up,
    Down,
    Junction,
    Drain,
    Mark(Landmark),
    MarkOn(Sites, Landmark),
    Sensor(Landmark),
    DownIn(Sites),
}
impl Op {
    pub(crate) fn operands(&self) -> &[usize] {
        match self {
            Op::Input(_) | Op::Zero(_) => &[],
            Op::Add(operands)
            | Op::Subtract(operands)
            | Op::Multiply(operands)
            | Op::Divide(operands)
            | Op::Scale(operands)
            | Op::Deviation(operands)
            | Op::ConductanceFlow(operands) => operands,
            Op::SmoothMax(operands) | Op::SmoothMin(operands) | Op::Relax(operands) => operands,
            Op::AsDimension(operands)
            | Op::Exp(operands)
            | Op::Logistic(operands)
            | Op::Ln(operands)
            | Op::Volume(operands)
            | Op::Expm1(operands) => operands,
            Op::Upwind(operands) => operands,
        }
    }
    pub(crate) fn map(&self, f: impl FnMut(usize) -> usize) -> Op {
        match self {
            Op::Input(input) => Op::Input(*input),
            Op::Zero(dimension) => Op::Zero(dimension.clone()),
            Op::Add(operands) => Op::Add(operands.map(f)),
            Op::Subtract(operands) => Op::Subtract(operands.map(f)),
            Op::Multiply(operands) => Op::Multiply(operands.map(f)),
            Op::Divide(operands) => Op::Divide(operands.map(f)),
            Op::AsDimension(operands) => Op::AsDimension(operands.map(f)),
            Op::Scale(operands) => Op::Scale(operands.map(f)),
            Op::SmoothMax(operands) => Op::SmoothMax(operands.map(f)),
            Op::SmoothMin(operands) => Op::SmoothMin(operands.map(f)),
            Op::Exp(operands) => Op::Exp(operands.map(f)),
            Op::Logistic(operands) => Op::Logistic(operands.map(f)),
            Op::Ln(operands) => Op::Ln(operands.map(f)),
            Op::Deviation(operands) => Op::Deviation(operands.map(f)),
            Op::Relax(operands) => Op::Relax(operands.map(f)),
            Op::ConductanceFlow(operands) => Op::ConductanceFlow(operands.map(f)),
            Op::Volume(operands) => Op::Volume(operands.map(f)),
            Op::Upwind(operands) => Op::Upwind(operands.map(f)),
            Op::Expm1(operands) => Op::Expm1(operands.map(f)),
        }
    }
}
impl Seal for Op {
    fn seal(&self, out: &mut Canonical) {
        let (tag, operands): (u64, &[usize]) = match self {
            Op::Input(input) => {
                out.number(0);
                return input.seal(out);
            }
            Op::Zero(dimension) => {
                out.number(1);
                return out.text(dimension);
            }
            Op::Add(operands) => (2, operands),
            Op::Subtract(operands) => (3, operands),
            Op::Multiply(operands) => (4, operands),
            Op::Divide(operands) => (5, operands),
            Op::AsDimension(operands) => (6, operands),
            Op::Scale(operands) => (7, operands),
            Op::SmoothMax(operands) => (8, operands),
            Op::SmoothMin(operands) => (9, operands),
            Op::Exp(operands) => (10, operands),
            Op::Logistic(operands) => (11, operands),
            Op::Ln(operands) => (12, operands),
            Op::Deviation(operands) => (13, operands),
            Op::Relax(operands) => (14, operands),
            Op::ConductanceFlow(operands) => (15, operands),
            Op::Volume(operands) => (16, operands),
            Op::Upwind(operands) => (17, operands),
            Op::Expm1(operands) => (18, operands),
        };
        out.number(tag);
        for &operand in operands {
            out.number(operand as u64);
        }
    }
}
impl Seal for Input {
    fn seal(&self, out: &mut Canonical) {
        match *self {
            Input::Parameter(key) => {
                out.number(0);
                out.text(key.key());
            }
            Input::SiteParameter(key) => {
                out.number(1);
                out.text(key.key());
            }
            Input::EdgeParameter(key) => {
                out.number(2);
                out.text(key.key());
            }
            Input::EndParameter(key, end) => {
                out.number(3);
                out.text(key.key());
                out.number(end as u64);
            }
            Input::Memory(name) => {
                out.number(4);
                out.text(name);
            }
            Input::Algebraic(name) => {
                out.number(5);
                out.text(name);
            }
            Input::Read(source, place) => {
                out.number(6);
                source.seal(out);
                place.seal(out);
            }
            Input::Draw(stream) => {
                out.number(8);
                out.text(stream);
            }
            Input::Forcing(forcing) => {
                out.number(9);
                out.text(forcing);
            }
            Input::Height(place) => {
                out.number(12);
                place.seal(out);
            }
            Input::Inflow => out.number(13),
            Input::EdgeFlow => out.number(14),
            Input::BedInflow => out.number(15),
        }
    }
}
impl Seal for Where {
    fn seal(&self, out: &mut Canonical) {
        match *self {
            Where::Here => out.number(0),
            Where::Up => out.number(1),
            Where::Down => out.number(2),
            Where::Junction => out.number(3),
            Where::Drain => out.number(4),
            Where::Mark(landmark) => {
                out.number(5);
                out.number(landmark as u64);
            }
            Where::Sensor(landmark) => {
                out.number(6);
                out.number(landmark as u64);
            }
            Where::DownIn(set) => {
                out.number(7);
                set.seal(out);
            }
            Where::MarkOn(sites, landmark) => {
                out.number(8);
                sites.seal(out);
                out.number(landmark as u64);
            }
        }
    }
}
impl Seal for Source {
    fn seal(&self, out: &mut Canonical) {
        match *self {
            Source::Amount(family, end, species) => {
                out.number(0);
                out.text(family.name());
                out.number(end as u64);
                out.number(species as u64);
            }
            Source::Pool(species) => {
                out.number(1);
                out.number(species as u64);
            }
            Source::RoutePool(route, species) => {
                out.number(2);
                out.text(route);
                out.number(species as u64);
            }
            Source::Drive(boundary) => {
                out.number(3);
                out.text(boundary);
            }
            Source::Field(name) => {
                out.number(4);
                name.seal(out);
            }
            Source::Flow(family) => {
                out.number(5);
                out.text(family.name());
            }
            Source::Extravascular => out.number(6),
            Source::Reacting(reaction, species) => {
                out.number(7);
                out.text(reaction);
                out.number(species as u64);
            }
            Source::Lasting(input) => {
                out.number(8);
                input.seal(out);
            }
            Source::TissueHeat(store) => {
                out.number(9);
                out.number(store as u64);
            }
            Source::TissueTemperature(read) => {
                out.number(10);
                match read {
                    StoreTemperature::OwnBed => out.number(0),
                    StoreTemperature::OwnExit(route) => {
                        out.number(1);
                        out.text(route);
                    }
                    StoreTemperature::CarriageEnd(end) => {
                        out.number(2);
                        out.number(end as u64);
                    }
                    StoreTemperature::SkinThermoreceptor => out.number(3),
                }
            }
        }
    }
}

fn reachable(code: &[Op], result: usize, accepting: &[usize], fields: &[FieldRead]) -> Pruned {
    reachable_placed(code, result, accepting, fields).0
}

fn reachable_placed(
    code: &[Op],
    result: usize,
    accepting: &[usize],
    fields: &[FieldRead],
) -> (Pruned, Vec<Option<usize>>) {
    fn place(code: &[Op], at: usize, placed: &mut [Option<usize>], out: &mut Vec<Op>) -> usize {
        if let Some(done) = placed[at] {
            return done;
        }
        let op = code[at].map(|operand| place(code, operand, placed, out));
        out.push(op);
        placed[at] = Some(out.len() - 1);
        out.len() - 1
    }
    let (mut out, mut placed) = (Vec::new(), vec![None; code.len()]);
    place(code, result, &mut placed, &mut out);
    let expects = |at: usize| (fields.iter().find(|read| read.at == at)).map(|read| read.expects.clone());
    let unreached = (code.iter().enumerate())
        .filter(|&(at, _)| placed[at].is_none())
        .filter_map(|(at, op)| match op {
            Op::Input(input) => Some(UnreachedRead {
                input: *input,
                accepts_no_nerve: accepting.contains(&at),
                expects: expects(at),
                origin: None,
            }),
            _ => None,
        })
        .collect();
    let pruned = Pruned {
        code: out,
        accepts_no_nerve: accepting.iter().filter_map(|&at| placed[at]).collect(),
        fields: (fields.iter())
            .filter_map(|read| {
                let at = placed[read.at]?;
                let expects = read.expects.clone();
                Some(FieldRead { at, expects })
            })
            .collect(),
        unreached,
    };
    (pruned, placed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placing {
    code: Vec<Op>,
    result: usize,
    accepting: Vec<usize>,
    fields: Vec<FieldRead>,
    splices: Vec<Splice>,
    closing: Vec<Op>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Splice {
    at: usize,
    term: TermData,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct TermData {
    law: LawName,
    set: Sites,
    graph: Placing,
}

struct Written {
    code: Vec<Op>,
    origins: Vec<Option<LawName>>,
    accepting: Vec<usize>,
    fields: Vec<FieldRead>,
    unreached: Vec<UnreachedRead>,
}

impl Placing {
    fn any_inside(&self, inside: &dyn Fn(Sites) -> bool) -> bool {
        (self.splices.iter()).any(|splice| inside(splice.term.set))
    }
    fn write(&self, inside: &dyn Fn(Sites) -> bool) -> Written {
        let mut code = self.code.clone();
        let mut origins: Vec<Option<LawName>> = vec![None; code.len()];
        let (mut accepting, mut fields) = (self.accepting.clone(), self.fields.clone());
        let mut unreached = Vec::new();
        let mut redirect: Vec<usize> = (0..code.len()).collect();
        for Splice { at, term } in &self.splices {
            let base = code[*at].operands()[0];
            if !inside(term.set) {
                redirect[*at] = base;
                continue;
            }
            let written = term.graph.write(inside);
            let offset = code.len();
            code.extend(written.code.iter().map(|op| op.map(|operand| operand + offset)));
            origins.extend((written.origins.iter()).map(|origin| Some(origin.unwrap_or(term.law))));
            redirect.extend(offset..code.len());
            accepting.extend(written.accepting.iter().map(|at| at + offset));
            fields.extend(written.fields.iter().map(|read| FieldRead {
                at: read.at + offset,
                expects: read.expects.clone(),
            }));
            unreached.extend(written.unreached);
            code[*at] = Op::Add([base, code.len() - 1]);
        }
        let follow = |mut at: usize| {
            while redirect[at] != at {
                at = redirect[at];
            }
            at
        };
        let code: Vec<Op> = code.iter().map(|op| op.map(follow)).collect();
        let (pruned, placed) = reachable_placed(&code, follow(self.result), &accepting, &fields);
        unreached.splice(0..0, pruned.unreached);
        let mut kept = vec![None; pruned.code.len()];
        for (at, place) in placed.iter().enumerate() {
            if let Some(place) = place {
                kept[*place] = origins[at];
            }
        }
        let written = Written {
            code: pruned.code,
            origins: kept,
            accepting: pruned.accepts_no_nerve,
            fields: pruned.fields,
            unreached,
        };
        if self.any_inside(inside) {
            written.shared()
        } else {
            written
        }
    }
}
impl Written {
    /// An op the host and a term both compute is the host's, since the host computes it with or without the term.
    fn shared(self) -> Self {
        let expects =
            |at: usize| (self.fields.iter().find(|read| read.at == at)).map(|read| read.expects.clone());
        let mut kept: Vec<(Op, bool, Option<String>)> = Vec::new();
        let mut origins: Vec<Option<LawName>> = Vec::new();
        let mut map: Vec<usize> = Vec::with_capacity(self.code.len());
        for (at, op) in self.code.iter().enumerate() {
            let key = (
                op.map(|operand| map[operand]),
                self.accepting.contains(&at),
                expects(at),
            );
            let index = match kept.iter().position(|known| *known == key) {
                Some(index) => {
                    if self.origins[at].is_none() {
                        origins[index] = None;
                    }
                    index
                }
                None => {
                    kept.push(key);
                    origins.push(self.origins[at]);
                    kept.len() - 1
                }
            };
            map.push(index);
        }
        let accepting: Vec<usize> = (kept.iter().enumerate())
            .filter(|(_, (_, accepts, _))| *accepts)
            .map(|(at, _)| at)
            .collect();
        let fields: Vec<FieldRead> = (kept.iter().enumerate())
            .filter_map(|(at, (_, _, expects))| {
                let expects = expects.clone()?;
                Some(FieldRead { at, expects })
            })
            .collect();
        let code: Vec<Op> = kept.into_iter().map(|(op, _, _)| op).collect();
        let root = map[self.code.len() - 1];
        let (pruned, placed) = reachable_placed(&code, root, &accepting, &fields);
        let mut kept_origins = vec![None; pruned.code.len()];
        for (at, place) in placed.iter().enumerate() {
            if let Some(place) = place {
                kept_origins[*place] = origins[at];
            }
        }
        Written {
            code: pruned.code,
            origins: kept_origins,
            accepting: pruned.accepts_no_nerve,
            fields: pruned.fields,
            unreached: self.unreached,
        }
    }
}

struct Pruned {
    code: Vec<Op>,
    accepts_no_nerve: Vec<usize>,
    fields: Vec<FieldRead>,
    unreached: Vec<UnreachedRead>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FieldRead {
    pub(crate) at: usize,
    pub(crate) expects: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnreachedRead {
    pub(crate) input: Input,
    pub(crate) accepts_no_nerve: bool,
    pub(crate) expects: Option<String>,
    pub(crate) origin: Option<LawName>,
}

/// One kernel's graph while it is built. `'k` is fresh for every kernel, so an expression belongs to
/// one graph; `S` is what the kernel is declared for: the body, a site class or a vascular edge.
pub struct Kernel<'b, 'k, O, S = Body> {
    code: Vec<Op>,
    accepts_no_nerve: Vec<usize>,
    fields: Vec<FieldRead>,
    splices: Vec<Splice>,
    brand: Brand<'b>,
    kernel: Brand<'k>,
    kind: PhantomData<(O, S)>,
}
pub struct Expr<'b, 'k, O, U> {
    at: usize,
    brand: Brand<'b>,
    kernel: Brand<'k>,
    kind: PhantomData<(O, U)>,
}
/// One node read twice is one value in the program, so a law that shares a term computes it once.
impl<O, U> Clone for Expr<'_, '_, O, U> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<O, U> Copy for Expr<'_, '_, O, U> {}
pub struct Finished<'b, 'k, O, U, S = Body> {
    code: Vec<Op>,
    accepts_no_nerve: Vec<usize>,
    fields: Vec<FieldRead>,
    splices: Vec<Splice>,
    result: usize,
    dimension: String,
    modes: ModeSet<'b, O>,
    rate: RateClass,
    kernel: Brand<'k>,
    kind: PhantomData<(U, S)>,
}
/// A closed kernel: its graph, the modes it holds in and its rate class. A site or edge kernel
/// compiles to one program applied at every site or edge of its route.
pub struct PureKernel<'b, O, U, S = Body> {
    data: KernelData,
    brand: Brand<'b>,
    kind: PhantomData<(O, U, S)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KernelData {
    pub(crate) id: u32,
    pub(crate) code: Vec<Op>,
    /// Beside `code` and never in it: a program reads the same whichever way a law spelled a read, so nothing that
    /// reads programs can tell two spellings apart.
    pub(crate) accepts_no_nerve: Vec<usize>,
    pub(crate) fields: Vec<FieldRead>,
    pub(crate) unreached: Vec<UnreachedRead>,
    pub(crate) dimension: String,
    pub(crate) modes: Selector,
    pub(crate) rate: RateClass,
    pub(crate) defines: bool,
    pub(crate) placing: Option<Box<Placing>>,
    pub(crate) origins: Vec<(usize, LawName)>,
    /// A written explicit field's value, by its op, judged by that field's validity ranges.
    pub(crate) judged: Vec<(usize, LawName, Validity)>,
}
impl KernelData {
    pub(crate) fn at(&self, inside: impl Fn(Sites) -> bool) -> Option<KernelData> {
        let placing = self.placing.as_ref()?;
        if !placing.any_inside(&inside) {
            return None;
        }
        let mut written = placing.write(&inside);
        for first in &placing.closing {
            let value = written.code.len() - 1;
            written.code.push(first.clone());
            written.code.push(Op::Subtract([value + 1, value]));
        }
        Some(KernelData {
            code: written.code,
            accepts_no_nerve: written.accepting,
            fields: written.fields,
            unreached: written.unreached,
            placing: None,
            origins: (written.origins.iter().enumerate())
                .filter_map(|(at, origin)| Some((at, (*origin)?)))
                .collect(),
            ..self.clone()
        })
    }
    pub(crate) fn has_placed_term(&self, has_site: impl Fn(Sites) -> bool) -> bool {
        self.placing
            .as_ref()
            .is_some_and(|placing| placing.any_inside(&has_site))
    }
    /// `value`, negated, so one body row's laws add to `row - sum`.
    fn summing(mut self) -> Self {
        let value = self.code.len() - 1;
        self.code.push(Op::Zero(self.dimension.clone()));
        self.code.push(Op::Subtract([value + 1, value]));
        if let Some(placing) = &mut self.placing {
            placing.closing.push(Op::Zero(self.dimension.clone()));
        }
        self
    }
    /// `row - value`, so a coupling is a plain algebraic row and a loop of couplings a coupled residual.
    pub(crate) fn defining(mut self, row: &'static str) -> Self {
        let value = self.code.len() - 1;
        self.code.push(Op::Input(Input::Algebraic(row)));
        self.code.push(Op::Subtract([value + 1, value]));
        self.defines = true;
        if let Some(placing) = &mut self.placing {
            placing.closing.push(Op::Input(Input::Algebraic(row)));
        }
        self
    }
    /// Shares no op with the host's own: a shared op would take the host's name and change the order its slopes add in.
    pub(crate) fn written_in(&self, fields: &[ExplicitLaw]) -> Result<Option<KernelData>, Unwritable> {
        let field_of = |input: &Input| match input {
            Input::Read(Source::Field(name), place) => {
                (fields.iter().find(|field| field.name == *name)).map(|field| (field, *place))
            }
            _ => None,
        };
        let stands = |place: Where| match place {
            Where::Here | Where::Mark(_) | Where::MarkOn(..) => Ok(()),
            _ => Err(Unwritable::NoSuchRead),
        };
        let inputs = (self.code.iter()).filter_map(|op| match op {
            Op::Input(input) => Some(input),
            _ => None,
        });
        let written: Vec<Where> = (inputs.chain(self.unreached.iter().map(|read| &read.input)))
            .filter_map(|input| field_of(input).map(|(_, place)| place))
            .collect();
        if written.is_empty() {
            return Ok(None);
        }
        for &place in &written {
            stands(place)?;
        }
        let mut code = self.code.clone();
        let mut origins: Vec<Option<LawName>> = vec![None; code.len()];
        for &(at, law) in &self.origins {
            origins[at] = Some(law);
        }
        let (mut accepting, mut reads) = (self.accepts_no_nerve.clone(), self.fields.clone());
        let mut moved_unreached = Vec::new();
        let mut results: Vec<(usize, &ExplicitLaw)> = Vec::new();
        let mut redirect: Vec<usize> = (0..code.len()).collect();
        for (at, op) in self.code.iter().enumerate() {
            let Some((field, place)) = (match op {
                Op::Input(input) => field_of(input),
                _ => None,
            }) else {
                continue;
            };
            if (reads.iter()).any(|read| read.at == at && read.expects != field.kernel.dimension) {
                return Err(Unwritable::Dimension(field.name));
            }
            let moved = |input: Input| match (input, place) {
                (input, Where::Here) | (input @ Input::Parameter(_), _) => Ok(input),
                (Input::Read(source, Where::Here), _) => Ok(Input::Read(source, place)),
                (Input::Height(Where::Here), _) => Ok(Input::Height(place)),
                _ => Err(Unwritable::NoSuchRead),
            };
            let offset = code.len();
            for op in &field.kernel.code {
                code.push(match op {
                    Op::Input(input) => Op::Input(moved(*input)?),
                    op => op.map(|operand| operand + offset),
                });
                origins.push(Some(field.name));
                redirect.push(redirect.len());
            }
            accepting.extend(field.kernel.accepts_no_nerve.iter().map(|at| at + offset));
            reads.extend(field.kernel.fields.iter().map(|read| FieldRead {
                at: read.at + offset,
                expects: read.expects.clone(),
            }));
            for read in &field.kernel.unreached {
                let input = moved(read.input)?;
                moved_unreached.push(UnreachedRead {
                    input,
                    origin: Some(field.name),
                    ..read.clone()
                });
            }
            redirect[at] = code.len() - 1;
            results.push((code.len() - 1, field));
        }
        let follow = |at: usize| redirect[at];
        let code: Vec<Op> = code.iter().map(|op| op.map(follow)).collect();
        let last = self.code.len() - 1;
        let closing = match (self.code.get(last.wrapping_sub(1)), &self.code[last]) {
            (Some(row @ Op::Input(Input::Algebraic(_))), Op::Subtract([at, value]))
                if self.defines && *at == last - 1 =>
            {
                Some((row.clone(), *value))
            }
            (Some(row @ Op::Zero(_)), Op::Subtract([at, value])) if *at == last - 1 => {
                Some((row.clone(), *value))
            }
            _ => None,
        };
        let result = follow(closing.as_ref().map_or(last, |&(_, value)| value));
        let (pruned, placed) = reachable_placed(&code, result, &accepting, &reads);
        let closing_row = closing.as_ref().map(|(row, _)| row);
        let unreached = (pruned.unreached.into_iter())
            .filter(|read| field_of(&read.input).is_none() && closing_row != Some(&Op::Input(read.input)))
            .chain(
                self.unreached
                    .iter()
                    .filter(|read| field_of(&read.input).is_none())
                    .cloned(),
            )
            .chain(moved_unreached)
            .collect();
        let mut kept = vec![None; pruned.code.len()];
        for (at, place) in placed.iter().enumerate() {
            if let Some(place) = place {
                kept[*place] = origins[at];
            }
        }
        let mut judged: Vec<(usize, LawName, Validity)> = (results.iter())
            .filter_map(|&(at, field)| Some((placed[at]?, field)))
            .flat_map(|(at, field)| field.validity.iter().map(move |&range| (at, field.name, range)))
            .collect();
        judged.sort_unstable();
        let mut code = pruned.code;
        if let Some((row, _)) = closing {
            let value = code.len() - 1;
            code.push(row);
            code.push(Op::Subtract([value + 1, value]));
            kept.extend([None, None]);
        }
        Ok(Some(KernelData {
            code,
            accepts_no_nerve: pruned.accepts_no_nerve,
            fields: pruned.fields,
            unreached,
            origins: (kept.iter().enumerate())
                .filter_map(|(at, origin)| Some((at, (*origin)?)))
                .collect(),
            judged,
            ..self.clone()
        }))
    }
}

impl<'b, 'k, O, S> Kernel<'b, 'k, O, S> {
    fn open() -> Self {
        Self {
            code: Vec::new(),
            accepts_no_nerve: Vec::new(),
            fields: Vec::new(),
            splices: Vec::new(),
            brand: PhantomData,
            kernel: PhantomData,
            kind: PhantomData,
        }
    }
    fn push<U>(&mut self, op: Op) -> Expr<'b, 'k, O, U> {
        self.code.push(op);
        Expr {
            at: self.code.len() - 1,
            brand: PhantomData,
            kernel: PhantomData,
            kind: PhantomData,
        }
    }
    fn input<U>(&mut self, input: Input) -> Expr<'b, 'k, O, U> {
        self.push(Op::Input(input))
    }
    fn read_at<U: Dimension>(&mut self, source: Source, place: Where) -> Expr<'b, 'k, O, U> {
        let read = self.input(Input::Read(source, place));
        if let Source::Field(_) | Source::TissueTemperature(_) = source {
            self.fields.push(FieldRead {
                at: read.at,
                expects: dimension::<U>(),
            });
        }
        read
    }
    pub fn parameter<U: Dimension>(&mut self, parameter: &Parameter<'b, O, U>) -> Expr<'b, 'k, O, U> {
        self.input(Input::Parameter(parameter.key))
    }
    pub fn state<U: NonMaterial>(&mut self, slot: &StateSlot<'b, O, U>) -> Expr<'b, 'k, O, U> {
        self.input(Input::Memory(slot.name))
    }
    pub fn latched<U: NonMaterial>(&mut self, slot: &LatchedSlot<'b, O, U>) -> Expr<'b, 'k, O, U> {
        self.input(Input::Memory(slot.0))
    }
    pub fn algebraic<U: Dimension>(&mut self, slot: &AlgebraicSlot<'b, O, U>) -> Expr<'b, 'k, O, U> {
        self.input(Input::Algebraic(slot.name))
    }
    pub fn read<U: Dimension>(&mut self, port: &ReadPort<'b, O, U>) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Here)
    }
    fn lasting<U: Dimension>(&mut self, input: Lasting) -> Expr<'b, 'k, O, U> {
        self.read_at(Source::Lasting(input), Where::Here)
    }
    pub fn clock(&mut self) -> (Expr<'b, 'k, O, Dimensionless>, Expr<'b, 'k, O, Dimensionless>) {
        (
            self.lasting(Lasting::ClockCosine),
            self.lasting(Lasting::ClockSine),
        )
    }
    pub fn asleep(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::Sleep)
    }
    pub fn voiding(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::Void)
    }
    pub fn room_air(&mut self) -> Expr<'b, 'k, O, Temperature> {
        self.lasting(Lasting::AirTemperature)
    }
    pub fn room_radiant(&mut self) -> Expr<'b, 'k, O, Temperature> {
        self.lasting(Lasting::RadiantTemperature)
    }
    pub fn room_humidity(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::Humidity)
    }
    pub fn room_air_speed(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::AirSpeed)
    }
    pub fn room_pressure(&mut self) -> Expr<'b, 'k, O, Pressure> {
        self.lasting(Lasting::Pressure)
    }
    pub fn inspired_oxygen(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::InspiredOxygen)
    }
    pub fn inspired_carbon_dioxide(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::InspiredCarbonDioxide)
    }
    pub fn clothing(&mut self) -> Expr<'b, 'k, O, Dimensionless> {
        self.lasting(Lasting::Clothing)
    }
    /// The entry at the junction that supplies this site, or the site this edge runs into. Compile refuses a site the
    /// map says no nerve reaches, a site it says nothing of, a junction with no such entry and a law of the whole body,
    /// which has no such place.
    pub fn at_junction<U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<crate::Junction, U>>,
    ) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Junction)
    }
    /// The stream's value at its current ordinal, uniform on (0, 1) and constant until a guard on the stream
    /// fires. Admission reads its mean, one half.
    pub fn draw(&mut self, stream: &Stream<'b, O>) -> Expr<'b, 'k, O, Dimensionless> {
        self.input(Input::Draw(stream.name))
    }
    /// A rate's factor at the stage's instant: `1 + a s(t)`, with `s` the cubic B-spline over seeded knots and
    /// `a` the forcing's amplitude. It stays positive, its mean is exactly one and admission reads exactly
    /// one, so `scale` by it needs no literal one and no literal can stand in for it.
    pub fn forcing(&mut self, forcing: &Forcing<'b, O>) -> Expr<'b, 'k, O, Dimensionless> {
        self.input(Input::Forcing(forcing.name))
    }
    /// The amount's volume, through the schema's fixed partial-volume coefficient; a body whose
    /// schema declares none is refused.
    pub fn volume(&mut self, amount: Expr<'b, 'k, O, Water>) -> Expr<'b, 'k, O, Volume> {
        self.push(Op::Volume([amount.at]))
    }
    /// The same coefficient on a flow, for work done on a volume.
    pub fn volume_flow(&mut self, flow: Expr<'b, 'k, O, Rate<Water>>) -> Expr<'b, 'k, O, Rate<Volume>> {
        self.push(Op::Volume([flow.at]))
    }
    /// The one literal is the additive identity; a physical value enters as a declared parameter.
    pub fn zero<U: Dimension>(&mut self) -> Expr<'b, 'k, O, U> {
        self.push(Op::Zero(dimension::<U>()))
    }
    pub fn add<U>(&mut self, a: Expr<'b, 'k, O, U>, b: Expr<'b, 'k, O, U>) -> Expr<'b, 'k, O, U> {
        self.push(Op::Add([a.at, b.at]))
    }
    pub fn subtract<U>(&mut self, a: Expr<'b, 'k, O, U>, b: Expr<'b, 'k, O, U>) -> Expr<'b, 'k, O, U> {
        self.push(Op::Subtract([a.at, b.at]))
    }
    pub fn multiply<A, B>(
        &mut self,
        a: Expr<'b, 'k, O, A>,
        b: Expr<'b, 'k, O, B>,
    ) -> Expr<'b, 'k, O, Product<A, B>> {
        self.push(Op::Multiply([a.at, b.at]))
    }
    /// The divisor's positivity is a refusal source.
    pub fn divide<A, B>(
        &mut self,
        a: Expr<'b, 'k, O, A>,
        b: Expr<'b, 'k, O, B>,
    ) -> Expr<'b, 'k, O, Quotient<A, B>> {
        self.push(Op::Divide([a.at, b.at]))
    }
    pub fn as_dimension<T: SameDimension<U>, U>(&mut self, x: Expr<'b, 'k, O, T>) -> Expr<'b, 'k, O, U> {
        self.push(Op::AsDimension([x.at]))
    }
    pub fn scale<U>(
        &mut self,
        x: Expr<'b, 'k, O, U>,
        by: Expr<'b, 'k, O, Dimensionless>,
    ) -> Expr<'b, 'k, O, U> {
        self.push(Op::Scale([x.at, by.at]))
    }
    /// `0.5 (a + b + sqrt((a - b)^2 + w^2))`, a limit with a continuous Jacobian. The width `w` comes from
    /// the law's declared values, never from a solver.
    pub fn smooth_max<U>(
        &mut self,
        a: Expr<'b, 'k, O, U>,
        b: Expr<'b, 'k, O, U>,
        width: Expr<'b, 'k, O, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.push(Op::SmoothMax([a.at, b.at, width.at]))
    }
    /// `0.5 (a + b - sqrt((a - b)^2 + w^2))`.
    pub fn smooth_min<U>(
        &mut self,
        a: Expr<'b, 'k, O, U>,
        b: Expr<'b, 'k, O, U>,
        width: Expr<'b, 'k, O, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.push(Op::SmoothMin([a.at, b.at, width.at]))
    }
    /// The contract's own exponential, identical on every host.
    pub fn exp(&mut self, x: Expr<'b, 'k, O, Dimensionless>) -> Expr<'b, 'k, O, Dimensionless> {
        self.push(Op::Exp([x.at]))
    }
    /// `e^x - 1`, which keeps its digits as `x` nears zero, where `exp(x) - 1` loses them.
    pub fn expm1(&mut self, x: Expr<'b, 'k, O, Dimensionless>) -> Expr<'b, 'k, O, Dimensionless> {
        self.push(Op::Expm1([x.at]))
    }
    /// `1 / (1 + exp(-x))`, from the contract's own exponential.
    pub fn logistic(&mut self, x: Expr<'b, 'k, O, Dimensionless>) -> Expr<'b, 'k, O, Dimensionless> {
        self.push(Op::Logistic([x.at]))
    }
    /// The argument's positivity is a refusal source.
    pub fn ln(&mut self, x: Expr<'b, 'k, O, Dimensionless>) -> Expr<'b, 'k, O, Dimensionless> {
        self.push(Op::Ln([x.at]))
    }
    /// `measured - reference`: the one way a set point meets the variable it guards. The result is its own
    /// dimension, so it can never stand for the variable.
    pub fn deviation<U: Sensed>(
        &mut self,
        measured: Expr<'b, 'k, O, U>,
        reference: Expr<'b, 'k, O, Reference<U>>,
    ) -> Expr<'b, 'k, O, Deviation<U>> {
        self.push(Op::Deviation([measured.at, reference.at]))
    }
    /// `speed (target - current)`: relaxation as a rate, which never sees a solver's interval.
    pub fn relax<U>(
        &mut self,
        target: Expr<'b, 'k, O, U>,
        current: Expr<'b, 'k, O, U>,
        speed: Expr<'b, 'k, O, Rate<Dimensionless>>,
    ) -> Expr<'b, 'k, O, Rate<U>> {
        self.push(Op::Relax([target.at, current.at, speed.at]))
    }
    pub fn conductance_flow<Q>(
        &mut self,
        conductance: Expr<'b, 'k, O, Conductance<Q>>,
        head: Expr<'b, 'k, O, Pressure>,
    ) -> Expr<'b, 'k, O, Rate<Q>> {
        self.push(Op::ConductanceFlow([conductance.at, head.at]))
    }
    pub fn finish<U: Dimension>(
        self,
        value: Expr<'b, 'k, O, U>,
        modes: ModeSet<'b, O>,
        rate: RateClass,
    ) -> Finished<'b, 'k, O, U, S> {
        Finished {
            code: self.code,
            accepts_no_nerve: self.accepts_no_nerve,
            fields: self.fields,
            splices: self.splices,
            result: value.at,
            dimension: dimension::<U>(),
            modes,
            rate,
            kernel: PhantomData,
            kind: PhantomData,
        }
    }
    /// Closes a term's graph. A term has no modes or rate of its own: it holds where the law that adds it holds.
    pub fn finish_term<U: Dimension>(self, value: Expr<'b, 'k, O, U>) -> FinishedTerm<'b, 'k, O, U, S> {
        FinishedTerm {
            graph: Placing {
                code: self.code,
                result: value.at,
                accepting: self.accepts_no_nerve,
                fields: self.fields,
                splices: self.splices,
                closing: Vec::new(),
            },
            brand: PhantomData,
            kernel: PhantomData,
            kind: PhantomData,
        }
    }
}

/// A term's closed graph, before `site_term` names it.
pub struct FinishedTerm<'b, 'k, O, U, S> {
    graph: Placing,
    brand: Brand<'b>,
    kernel: Brand<'k>,
    kind: PhantomData<(O, U, S)>,
}
/// A named value over the sites of `C` that no row holds. A law over a set that includes `C` adds it with `add_from`,
/// and compile writes it into that law's program at each site of `C` and leaves the program as it was elsewhere.
pub struct SiteTerm<'b, O, C, U> {
    data: TermData,
    brand: Brand<'b>,
    kind: PhantomData<(O, C, U)>,
}

impl<'b, 'k, S> Kernel<'b, 'k, crate::Cardiovascular, S> {
    /// `at_junction` for a law that reads a nerve at every vessel, with one or without: a site the map says no nerve
    /// reaches reads zero. Every other refusal stands.
    pub fn at_junction_if_supplied<U: Dimension>(
        &mut self,
        port: &ReadPort<'b, crate::Cardiovascular, PerSite<crate::Junction, U>>,
    ) -> Expr<'b, 'k, crate::Cardiovascular, U> {
        let read = self.at_junction(port);
        self.accepts_no_nerve.push(read.at);
        read
    }
}
#[cfg(test)]
impl<'b, 'k, O, S> Kernel<'b, 'k, O, S> {
    /// `at_junction_if_supplied` for any card, so a synthetic test assembly can ask for the lenient read on a port the
    /// catalog grants at the strict one alone, and show that the catalog refuses it.
    pub(crate) fn lenient_at_junction<U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<crate::Junction, U>>,
    ) -> Expr<'b, 'k, O, U> {
        let read = self.at_junction(port);
        self.accepts_no_nerve.push(read.at);
        read
    }
}
impl<'b, 'k, O> Kernel<'b, 'k, O> {
    /// A per-site value at a landmark. Compile refuses a landmark the map does not place, or one placed off the port.
    pub fn at_landmark<C: SiteSet, U: Dimension>(
        &mut self,
        landmark: Landmark,
        port: &ReadPort<'b, O, PerSite<C, U>>,
    ) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::MarkOn(C::SET, landmark))
    }
    /// How far a landmark sits above the site its rows stand at, under the drive frame's posture.
    pub fn rise(&mut self, landmark: Landmark) -> Expr<'b, 'k, O, Length> {
        let sensor = self.input(Input::Height(Where::Sensor(landmark)));
        let site = self.input(Input::Height(Where::Mark(landmark)));
        self.subtract(sensor, site)
    }
}
impl<'b, 'k> Kernel<'b, 'k, crate::Cardiovascular, CapillaryBed> {
    /// The signed flow of the one vascular edge into this bed, in the network's direction: the circulation edge's row
    /// or the valve's flow memory. Compile refuses a bed with two feeders, a sinusoid the hepatic card holds, and an
    /// edge with no flow row.
    /// ```
    /// use ng_contract::*;
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, CapillaryBed>) -> Expr<'b, 'k, Cardiovascular, Rate<Volume>> {
    ///     let water = k.bed_inflow();
    ///     k.volume_flow(water)
    /// }
    /// ```
    /// The read is CV's.
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(k: &mut Kernel<'b, 'k, Metabolism, CapillaryBed>) {
    ///     let _ = k.bed_inflow();
    /// }
    /// ```
    /// The flow is water until `volume_flow` converts it.
    /// ```compile_fail,E0308
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, CapillaryBed>) -> Expr<'b, 'k, Cardiovascular, Rate<Volume>> {
    ///     k.bed_inflow()
    /// }
    /// ```
    /// A body or an edge has no bed inflow.
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, Body>) {
    ///     let _ = k.bed_inflow();
    /// }
    /// ```
    /// ```compile_fail,E0599
    /// use ng_contract::*;
    /// fn wrong<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, VascularEdge>) {
    ///     let _ = k.bed_inflow();
    /// }
    /// ```
    pub fn bed_inflow(&mut self) -> Expr<'b, 'k, crate::Cardiovascular, Rate<Water>> {
        self.input(Input::BedInflow)
    }
}
impl<'b, 'k, O> Kernel<'b, 'k, O, CapillaryBed> {
    /// The entry at the one site this bed drains to. Compile refuses a bed with more or fewer.
    pub fn drained<U: Dimension>(&mut self, port: &ReadPort<'b, O, PerSite<Blood, U>>) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Drain)
    }
}
impl<'b, 'k, O, C: SiteSet> Kernel<'b, 'k, O, C> {
    pub fn at_site<U: Dimension>(&mut self, port: &ReadPort<'b, O, PerSite<C, U>>) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Here)
    }
    /// This site's entry of a port over a set that includes this kernel's.
    pub fn at_site_in<D: Includes<C>, U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<D, U>>,
    ) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Here)
    }
    /// This site's height in gravity under the drive frame's posture.
    pub fn height(&mut self) -> Expr<'b, 'k, O, Length> {
        self.input(Input::Height(Where::Here))
    }
    /// The value bound at this site, or else at its class, or at its network for a set of blood or urinary sites.
    pub fn site_parameter<U: Dimension>(
        &mut self,
        parameter: &SiteParameter<'b, O, C, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.input(Input::SiteParameter(parameter.key))
    }
    /// This site's value of a parameter over a set that includes this kernel's.
    pub fn site_parameter_in<D: Includes<C>, U: Dimension>(
        &mut self,
        parameter: &SiteParameter<'b, O, D, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.input(Input::SiteParameter(parameter.key))
    }
    /// `base` plus the term at a site of the term's set, and `base` itself, unchanged, at any other site.
    pub fn add_from<D: SiteSet, U: Dimension>(
        &mut self,
        base: Expr<'b, 'k, O, U>,
        term: &SiteTerm<'b, O, D, U>,
    ) -> Expr<'b, 'k, O, U>
    where
        C: Includes<D>,
    {
        let at = self.push(Op::AsDimension([base.at]));
        let term = term.data.clone();
        self.splices.push(Splice { at: at.at, term });
        at
    }
}
impl<'b, 'k, O, E: EdgeKind> Kernel<'b, 'k, O, E> {
    pub fn at_edge<U: Dimension>(&mut self, port: &ReadPort<'b, O, PerEdge<U, E>>) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Here)
    }
    pub fn upstream<U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<E::From, U>>,
    ) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Up)
    }
    pub fn downstream<U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<E::To, U>>,
    ) -> Expr<'b, 'k, O, U> {
        self.read_at(port.source, Where::Down)
    }
    /// The downstream site's entry of a port over a narrower set, and zero with no slope where that site is outside
    /// it. Only the card an arrow names as its receiving end holds that arrow's port:
    /// ```compile_fail,E0308
    /// use ng_contract::{catalog::*, *};
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Fluids, VascularEdge>, debt: OxygenDebtPerBed<Reads<'b, Cardiovascular>>) {
    ///     let _ = k.downstream_if_in(&debt.oxygen_debt_per_bed);
    /// }
    /// ```
    /// An end whose set cannot hold the port's sites does not compile: a blood end reading an enclosure,
    /// ```compile_fail,E0277
    /// use ng_contract::*;
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, VascularEdge>, held: ReadPort<'b, Cardiovascular, PerSite<EnclosedSpace, Dimensionless>>) {
    ///     let _ = k.downstream_if_in(&held);
    /// }
    /// ```
    /// and a tubule's end reading every bed:
    /// ```compile_fail,E0308
    /// use ng_contract::{catalog::*, *};
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, TubuleEdge>, debt: OxygenDebtPerBed<Reads<'b, Cardiovascular>>) {
    ///     let _ = k.downstream_if_in(&debt.oxygen_debt_per_bed);
    /// }
    /// ```
    /// ```
    /// use ng_contract::{catalog::*, *};
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, VascularEdge>, debt: OxygenDebtPerBed<Reads<'b, Cardiovascular>>) {
    ///     let _ = k.downstream_if_in(&debt.oxygen_debt_per_bed);
    /// }
    /// ```
    /// A blood end reads one tissue's beds, since blood includes them:
    /// ```
    /// use ng_contract::*;
    /// fn read<'b, 'k>(k: &mut Kernel<'b, 'k, Cardiovascular, VascularEdge>, skin: ReadPort<'b, Cardiovascular, PerSite<Beds<Skin>, Dimensionless>>)
    ///     -> Expr<'b, 'k, Cardiovascular, Dimensionless> {
    ///     k.downstream_if_in(&skin)
    /// }
    /// ```
    pub fn downstream_if_in<D: SiteSet, U: Dimension>(
        &mut self,
        port: &ReadPort<'b, O, PerSite<D, U>>,
    ) -> Expr<'b, 'k, O, U>
    where
        E::To: Includes<D>,
    {
        self.read_at(port.source, Where::DownIn(D::SET))
    }
    /// How far this edge falls in gravity under the drive frame's posture: the upstream height less the downstream.
    pub fn fall(&mut self) -> Expr<'b, 'k, O, Length> {
        let up = self.input(Input::Height(Where::Up));
        let down = self.input(Input::Height(Where::Down));
        self.subtract(up, down)
    }
    /// The flow row of the one urinary edge into this edge's upstream site. Compile refuses a site with more or fewer.
    pub fn inflow(&mut self) -> Expr<'b, 'k, O, Rate<Water>> {
        self.input(Input::Inflow)
    }
    /// The flow along this vascular edge, whatever law holds it.
    pub fn edge_flow(&mut self) -> Expr<'b, 'k, O, Rate<Water>> {
        self.input(Input::EdgeFlow)
    }
    /// The value bound at this edge, or else at its network.
    pub fn edge_parameter<U: Dimension>(
        &mut self,
        parameter: &EdgeParameter<'b, O, U, E>,
    ) -> Expr<'b, 'k, O, U> {
        self.input(Input::EdgeParameter(parameter.key))
    }
    /// The value bound at this edge's upstream site, or else at the vascular network.
    pub fn upstream_parameter<U: Dimension>(
        &mut self,
        parameter: &EndParameter<'b, O, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.input(Input::EndParameter(parameter.key, End::From))
    }
    /// The value bound at this edge's downstream site, or else at the vascular network.
    pub fn downstream_parameter<U: Dimension>(
        &mut self,
        parameter: &EndParameter<'b, O, U>,
    ) -> Expr<'b, 'k, O, U> {
        self.input(Input::EndParameter(parameter.key, End::To))
    }
}

pub struct ReadPort<'b, O, U> {
    source: Source,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Amount(Family, End, Species),
    Pool(Species),
    RoutePool(&'static str, Species),
    Drive(&'static str),
    Field(LawName),
    Flow(Family),
    Extravascular,
    Reacting(&'static str, Species),
    Lasting(Lasting),
    TissueHeat(StoreHeat),
    TissueTemperature(StoreTemperature),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreHeat {
    Core,
    OwnSite,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreTemperature {
    OwnBed,
    OwnExit(&'static str),
    CarriageEnd(End),
    SkinThermoreceptor,
}
impl<'b, O, U> ReadPort<'b, O, U> {
    fn of(source: Source) -> Self {
        Self {
            source,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub(crate) fn field(name: LawName) -> Self {
        Self::of(Source::Field(name))
    }
    pub(crate) fn pool(species: Species) -> Self {
        Self::of(Source::Pool(species))
    }
    pub(crate) fn heat(store: StoreHeat) -> Self {
        Self::of(Source::TissueHeat(store))
    }
    pub(crate) fn temperature(read: StoreTemperature) -> Self {
        Self::of(Source::TissueTemperature(read))
    }
}
impl<'b, O, C: SiteSet> ReadPort<'b, O, PerSite<C, Pressure>> {
    pub(crate) fn extravascular() -> Self {
        Self::of(Source::Extravascular)
    }
}

/// A row its owner owes a law that defines it: a coupling's field, a site field, a receptor's effect or an
/// enclosure's pressure.
pub struct Output<'b, O, U> {
    name: &'static str,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
impl<'b, O, U> Output<'b, O, U> {
    pub(crate) fn named(name: &'static str) -> Self {
        Self {
            name,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Body,
    Every(Sites),
    HeldEnclosures,
    Route(Family),
    WherePool(Sites, Space, Species),
    OtherTissueHeatStores,
}
pub(crate) trait Carried {
    fn over() -> Over;
    fn dimension() -> String;
}
impl<U: Dimension> Carried for U {
    fn over() -> Over {
        Over::Body
    }
    fn dimension() -> String {
        dimension::<U>()
    }
}
impl<C: SiteSet, U: Dimension> Carried for PerSite<C, U> {
    fn over() -> Over {
        Over::Every(C::SET)
    }
    fn dimension() -> String {
        dimension::<U>()
    }
}
pub type SiteField<'b, O, C, U> = (Output<'b, O, PerSite<C, U>>, ReadPort<'b, O, PerSite<C, U>>);
/// A field with no row. Compile writes its expression into each program that reads it, where the read stood, and each
/// op it writes there names this field's law. Only a contract port issues one, and a row is not expressed.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn expressed<'b>(bc: &mut FragmentBuilder<'b, BloodChemistry>, outputs: &SpeciationOutputs<'b>) {
///     bc.express_at(&outputs.acidity.0, |mut k| {
///         let value = k.at_site(&outputs.acidity.1);
///         k.finish_term(value)
///     });
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn expressed<'b>(bc: &mut FragmentBuilder<'b, BloodChemistry>, outputs: &SpeciationOutputs<'b>) {
///     bc.express_at(&outputs.carbon_dioxide_partial_pressure.0, |mut k| {
///         let value = k.at_site(&outputs.oxygen_partial_pressure.1);
///         k.finish_term(value)
///     });
/// }
/// ```
/// The field states no rate class and no mode: the law that reads it holds them.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn expressed<'b>(bc: &mut FragmentBuilder<'b, BloodChemistry>, outputs: &SpeciationOutputs<'b>, class: RateClass) {
///     let modes = bc.every_mode();
///     bc.express_at(&outputs.carbon_dioxide_partial_pressure.0, |mut k| {
///         let value = k.at_site(&outputs.oxygen_partial_pressure.1);
///         k.finish(value, modes, class)
///     });
/// }
/// ```
/// Nor is an explicit field defined as a row is.
/// ```compile_fail,E0308
/// use ng_contract::*;
/// fn defined<'b>(
///     bc: &mut FragmentBuilder<'b, BloodChemistry>,
///     outputs: &SpeciationOutputs<'b>,
///     pressure: PureKernel<'b, BloodChemistry, Pressure, Speciated>,
/// ) {
///     bc.define_at(&outputs.carbon_dioxide_partial_pressure.0, pressure);
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn defined<'b>(
///     bc: &mut FragmentBuilder<'b, BloodChemistry>,
///     outputs: &SpeciationOutputs<'b>,
///     pressure: PureKernel<'b, BloodChemistry, Pressure, Speciated>,
/// ) {
///     bc.define_at(&outputs.oxygen_partial_pressure.0, pressure);
/// }
/// ```
pub struct Explicit<'b, O, U> {
    name: &'static str,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
/// The expression to attach with `express_at`, and the read of it, which a law or a guard reads as it reads a row. A
/// lens channel needs a row, so it does not read one.
pub type ExplicitField<'b, O, C, U> = (Explicit<'b, O, PerSite<C, U>>, ReadPort<'b, O, PerSite<C, U>>);
pub(crate) struct ExplicitLaw<'f> {
    pub(crate) name: LawName,
    pub(crate) set: Sites,
    pub(crate) kernel: &'f KernelData,
    pub(crate) validity: Vec<Validity>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unwritable {
    NoSuchRead,
    Dimension(LawName),
}
/// A route family at every site of the set `C`: one column per site and per species carried.
pub struct SiteRoute<'b, O, C, Q> {
    family: Family,
    brand: Brand<'b>,
    kind: PhantomData<(O, C, Q)>,
}
impl<'b, O, C: SiteSet, Q> SiteRoute<'b, O, C, Q> {
    pub(crate) fn requested(family: Family) -> Self {
        Self {
            family,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    /// The amount of any species at this route's upstream end. A read of a pool that does not exist is refused.
    pub fn from_amount<R: Substance>(&self) -> ReadPort<'b, O, PerSite<C, R>> {
        ReadPort::of(Source::Amount(self.family, End::From, R::SPECIES))
    }
    pub fn to_amount<R: Substance>(&self) -> ReadPort<'b, O, PerSite<C, R>> {
        ReadPort::of(Source::Amount(self.family, End::To, R::SPECIES))
    }
}
/// A route family along every edge of one kind: one column per edge and per species carried.
pub struct EdgeRoute<'b, O, Q, E: EdgeKind = VascularEdge> {
    family: Family,
    brand: Brand<'b>,
    kind: PhantomData<(O, Q, E)>,
}
impl<'b, O, C: SiteSet> SiteRoute<'b, O, C, Water> {
    /// States that this route's wall stops species `R` whole, so one end holds it and the other does not.
    pub fn keeps_back<R: Substance>(&self, laws: &mut FragmentBuilder<'b, O>) {
        laws.data.kept_back.push((self.family, R::SPECIES));
    }
}
impl<'b, O, E: EdgeKind> EdgeRoute<'b, O, Water, E> {
    /// States that this route's wall stops species `R` whole, so one end holds it and the other does not.
    pub fn keeps_back<R: Substance>(&self, laws: &mut FragmentBuilder<'b, O>) {
        laws.data.kept_back.push((self.family, R::SPECIES));
    }
}
impl<'b, O, Q, E: EdgeKind> EdgeRoute<'b, O, Q, E> {
    pub(crate) fn requested(family: Family) -> Self {
        Self {
            family,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn from_amount<R: Substance>(&self) -> ReadPort<'b, O, PerEdge<R, E>> {
        ReadPort::of(Source::Amount(self.family, End::From, R::SPECIES))
    }
    pub fn to_amount<R: Substance>(&self) -> ReadPort<'b, O, PerEdge<R, E>> {
        ReadPort::of(Source::Amount(self.family, End::To, R::SPECIES))
    }
    /// In a body that carries more than water, the water rate along each edge, a row of its own, so a lens or another
    /// law reads a flow as it reads anything.
    pub fn flow(&self) -> ReadPort<'b, O, PerEdge<Rate<Water>, E>> {
        ReadPort::of(Source::Flow(self.family))
    }
}
impl<'b, O> EdgeRoute<'b, O, Water, crate::ValveEdge> {
    /// A valve's flow is memory: its laws attach with `memory_rate`, each in its mode, and a guard resets it.
    pub fn flow_memory(&self) -> StateSlot<'b, O, Rate<Water>> {
        StateSlot {
            name: self.family.name(),
            brand: PhantomData,
            kind: PhantomData,
        }
    }
}

pub struct Endpoint<'b, O, Q> {
    brand: Brand<'b>,
    kind: PhantomData<(O, Q)>,
}
/// Both ends of one transfer, the same species at each. A boundary's pair has the receipt pool outside the body as
/// one end, and the schema names where it reaches in.
pub struct Pair<'b, O, Q> {
    serves: Obligation,
    brand: Brand<'b>,
    kind: PhantomData<(O, Q)>,
}
impl<'b, O, Q> Pair<'b, O, Q> {
    pub(crate) fn serving(serves: Obligation) -> Self {
        Self {
            serves,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    /// The amount of any species in the pool this pair leaves or, across the boundary, reaches.
    pub fn amount<R: Substance>(&self) -> ReadPort<'b, O, R> {
        ReadPort::of(Source::RoutePool(self.serves.local(), R::SPECIES))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Term {
    pub(crate) species: Species,
    pub(crate) space: Space,
    pub(crate) change: i64,
}
/// What a reaction uses and makes in one turnover: `N` units of its reference species `Q`, used or made, and each other
/// species once, each with its space and a whole count, and the space whose energy pool takes what the uses hold beyond
/// the makes. It is built only from typed species, so no law writes a coefficient, a pool or a heat, and
/// `Assembly::compile` checks it against each species' makeup.
pub struct Proportions<Q, const N: u32 = 1> {
    terms: Vec<Term>,
    energy: Option<Space>,
    reference: PhantomData<Q>,
}
impl<Q: Reactant, const N: u32> Proportions<Q, N> {
    /// `N` units of `Q` used in `space`, so the reaction's rate counts `Q` used per second. A count of zero does not
    /// compile.
    /// ```compile_fail,E0080
    /// use ng_contract::*;
    /// let _ = Proportions::<Glucose, 0>::using(Space::Cells);
    /// ```
    /// ```
    /// use ng_contract::*;
    /// let _ = Proportions::<Glucose, 20>::using(Space::Cells);
    /// ```
    pub fn using(space: Space) -> Self {
        Self::counting(space, -i64::from(Self::COUNT.get()))
    }
    /// `N` units of `Q` made in `space`, so the reaction's rate counts `Q` made per second. A count of zero does not
    /// compile.
    /// ```compile_fail,E0080
    /// use ng_contract::*;
    /// let _ = Proportions::<Glycogen, 0>::making(Space::Cells);
    /// ```
    /// ```
    /// use ng_contract::*;
    /// let _ = Proportions::<Glycogen, 19>::making(Space::Cells);
    /// ```
    pub fn making(space: Space) -> Self {
        Self::counting(space, i64::from(Self::COUNT.get()))
    }
    fn counting(space: Space, change: i64) -> Self {
        Self {
            terms: vec![Term {
                species: Q::SPECIES,
                space,
                change,
            }],
            energy: None,
            reference: PhantomData,
        }
    }
}
impl<Q, const N: u32> Proportions<Q, N> {
    const COUNT: NonZeroU32 = match NonZeroU32::new(N) {
        Some(count) => count,
        None => panic!("a reaction's count is a whole number above zero"),
    };
    /// `M` units of `R` used in `space`. A count of zero does not compile.
    pub fn uses<R: Reactant, const M: u32>(self, space: Space) -> Self {
        const { assert!(M > 0, "a reaction's count is a whole number above zero") };
        self.term(R::SPECIES, space, -i64::from(M))
    }
    /// `M` units of `R` made in `space`. A count of zero does not compile.
    pub fn makes<R: Reactant, const M: u32>(self, space: Space) -> Self {
        const { assert!(M > 0, "a reaction's count is a whole number above zero") };
        self.term(R::SPECIES, space, i64::from(M))
    }
    /// The energy the uses hold beyond the makes enters the energy pool in `space` at the reaction's site, and a
    /// reaction that holds less than none draws it from there.
    pub fn energy_into(self, space: Space) -> Self {
        Self {
            energy: Some(space),
            ..self
        }
    }
    fn term(mut self, species: Species, space: Space, change: i64) -> Self {
        self.terms.push(Term {
            species,
            space,
            change,
        });
        self
    }
}
/// A reaction its owner declared at the sites of `C` where its pools exist, its rate counted in units of `Q`. Only
/// `FragmentBuilder::reaction` makes one, and that records the rate the fragment owes.
pub struct Reaction<'b, O, C, Q> {
    name: &'static str,
    brand: Brand<'b>,
    kind: PhantomData<(O, C, Q)>,
}
impl<'b, O, C: SiteSet, Q> Reaction<'b, O, C, Q> {
    /// The amount of `R` the reaction uses or makes, at the kernel's own site. Compile refuses a species it does not
    /// hold.
    pub fn amount<R: Reactant>(&self) -> ReadPort<'b, O, PerSite<C, R>> {
        ReadPort::of(Source::Reacting(self.name, R::SPECIES))
    }
}
mod grants {
    pub trait Sealed<C> {}
}
/// A site set the contract grants a card to react at.
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, made: Proportions<Glucose>)
///     -> Reaction<'b, Metabolism, TissueSite, Glucose> {
///     mt.reaction::<TissueSite, Glucose, _>("burn", made)
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn granted<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, made: Proportions<Glucose>)
///     -> Reaction<'b, Metabolism, CapillaryBed, Glucose> {
///     mt.reaction::<CapillaryBed, Glucose, _>("burn", made)
/// }
/// ```
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(hp: &mut FragmentBuilder<'b, Hepatic>, made: Proportions<Glucose>)
///     -> Reaction<'b, Hepatic, CapillaryBed, Glucose> {
///     hp.reaction::<CapillaryBed, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(hp: &mut FragmentBuilder<'b, Hepatic>, made: Proportions<Glucose>)
///     -> Reaction<'b, Hepatic, Beds<Muscle>, Glucose> {
///     hp.reaction::<Beds<Muscle>, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn granted<'b>(hp: &mut FragmentBuilder<'b, Hepatic>, made: Proportions<Glucose>)
///     -> Reaction<'b, Hepatic, Beds<Liver>, Glucose> {
///     hp.reaction::<Beds<Liver>, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(ms: &mut FragmentBuilder<'b, Musculoskeletal>, made: Proportions<Glucose>)
///     -> Reaction<'b, Musculoskeletal, CapillaryBed, Glucose> {
///     ms.reaction::<CapillaryBed, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(ms: &mut FragmentBuilder<'b, Musculoskeletal>, made: Proportions<Glucose>)
///     -> Reaction<'b, Musculoskeletal, Beds<Liver>, Glucose> {
///     ms.reaction::<Beds<Liver>, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn granted<'b>(ms: &mut FragmentBuilder<'b, Musculoskeletal>, made: Proportions<Glucose>)
///     -> Reaction<'b, Musculoskeletal, Beds<Muscle>, Glucose> {
///     ms.reaction::<Beds<Muscle>, Glucose, _>("glycogen made", made)
/// }
/// ```
/// ```compile_fail,E0277
/// use ng_contract::*;
/// fn ungranted<'b>(rn: &mut FragmentBuilder<'b, Renal>, made: Proportions<AminoAcids>)
///     -> Reaction<'b, Renal, Beds<Liver>, AminoAcids> {
///     rn.reaction::<Beds<Liver>, AminoAcids, _>("ammonium made", made)
/// }
/// ```
/// ```
/// use ng_contract::*;
/// fn granted<'b>(rn: &mut FragmentBuilder<'b, Renal>, made: Proportions<AminoAcids>)
///     -> Reaction<'b, Renal, Beds<Tubule>, AminoAcids> {
///     rn.reaction::<Beds<Tubule>, AminoAcids, _>("ammonium made", made)
/// }
/// ```
pub trait ReactsAt<C: SiteSet>: grants::Sealed<C> + Owner {}
impl grants::Sealed<CapillaryBed> for Metabolism {}
impl ReactsAt<CapillaryBed> for Metabolism {}
impl grants::Sealed<crate::Beds<crate::Liver>> for crate::Hepatic {}
impl ReactsAt<crate::Beds<crate::Liver>> for crate::Hepatic {}
impl grants::Sealed<crate::Beds<crate::Muscle>> for crate::Musculoskeletal {}
impl ReactsAt<crate::Beds<crate::Muscle>> for crate::Musculoskeletal {}
impl grants::Sealed<crate::Beds<crate::Tubule>> for crate::Renal {}
impl ReactsAt<crate::Beds<crate::Tubule>> for crate::Renal {}
pub(crate) struct ReactionDeclaration {
    pub(crate) name: &'static str,
    pub(crate) set: Sites,
    pub(crate) terms: Vec<Term>,
    pub(crate) energy: Option<Space>,
    pub(crate) reference_count: NonZeroU32,
}

/// A transfer law on a pair: what leaves one end enters the other.
pub struct Transfer<'b, O, Q> {
    serves: Obligation,
    rate: PureKernel<'b, O, Rate<Q>>,
}
impl<'b, O, Q> Transfer<'b, O, Q> {
    pub fn new(pair: &Pair<'b, O, Q>, rate: PureKernel<'b, O, Rate<Q>>) -> Self {
        Self {
            serves: pair.serves,
            rate,
        }
    }
}
/// A schema boundary's pair and the drive the boundary port supplies at each stage.
pub struct BoundaryRoute<'b, Q, O = Boundary> {
    pub route: Pair<'b, O, Q>,
    pub drive: ReadPort<'b, O, Rate<Q>>,
}
impl<'b, Q, O> BoundaryRoute<'b, Q, O> {
    pub(crate) fn named(boundary: &'static str) -> Self {
        Self {
            route: Pair::serving(Obligation::Boundary(boundary)),
            drive: ReadPort::of(Source::Drive(boundary)),
        }
    }
    pub(crate) fn name(&self) -> &'static str {
        self.route.serves.local()
    }
}

/// A whole-body parameter slot. Its value binds later, by key, and stays out of the model hash.
pub struct Parameter<'b, O, U> {
    key: ParameterKey,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
pub struct StateSlot<'b, O, U: NonMaterial> {
    name: &'static str,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
/// Memory held between firings. Its required packet start entry supplies the opening value unless
/// periodic admission carries a value set by a firing on the cycle.
pub struct LatchedSlot<'b, O, U: NonMaterial>(&'static str, PhantomData<(Brand<'b>, O, U)>);
/// An unknown its residual law closes.
pub struct AlgebraicSlot<'b, O, U> {
    name: &'static str,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}
/// A parameter of every site of the set `C`, bound per site with the class as default, or the network for a set of
/// blood or urinary sites.
pub struct SiteParameter<'b, O, C, U> {
    key: ParameterKey,
    brand: Brand<'b>,
    kind: PhantomData<(O, C, U)>,
}
/// A wall's two settings at every site of `C` for one species: how easily it crosses, and the share of it the wall holds
/// back from the water a route moves, in the unit interval. Only `FragmentBuilder::membrane` makes one.
#[non_exhaustive]
pub struct Membrane<'b, O, C, G> {
    pub conductance: SiteParameter<'b, O, C, G>,
    pub reflection: SiteParameter<'b, O, C, Dimensionless>,
}
/// A parameter of every edge of one kind, bound per edge with the network as default.
pub struct EdgeParameter<'b, O, U, E: EdgeKind = VascularEdge> {
    key: ParameterKey,
    brand: Brand<'b>,
    kind: PhantomData<(O, U, E)>,
}
/// A parameter of every site at an end of a vascular edge, bound per site with the network as
/// default, so one edge law reads each end's own value without naming a site.
pub struct EndParameter<'b, O, U> {
    key: ParameterKey,
    brand: Brand<'b>,
    kind: PhantomData<(O, U)>,
}

/// Where a kernel holds: every mode of its owner, or one value of one mode variable.
pub struct ModeSet<'b, O> {
    selector: Selector,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selector {
    Every,
    Only { variable: usize, value: usize },
}
/// One value of one of its owner's mode variables, such as a valve shut or open. Only a guard's
/// transition changes the current value.
pub struct Mode<'b, O> {
    variable: usize,
    value: usize,
    name: ModeValue,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
impl<'b, O> Mode<'b, O> {
    pub fn only(&self) -> ModeSet<'b, O> {
        ModeSet {
            selector: Selector::Only {
                variable: self.variable,
                value: self.value,
            },
            brand: PhantomData,
            owner: PhantomData,
        }
    }
    /// The change a guard fires. Refuses the same value and a value of another variable.
    pub fn to(&self, target: &Mode<'b, O>) -> Result<ModeTransition<'b, O>, AdmissionError> {
        if self.variable != target.variable || self.value == target.value {
            return Err(AdmissionError::InvalidTransition {
                from: self.name,
                to: target.name,
            });
        }
        Ok(ModeTransition {
            variable: self.variable,
            from: self.value,
            to: target.value,
            brand: PhantomData,
            owner: PhantomData,
        })
    }
}
pub struct ModeTransition<'b, O> {
    variable: usize,
    from: usize,
    to: usize,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Crossing {
    Rising,
    Falling,
}
/// A zero function, the crossing that counts and the transition it fires. The zero kernel keeps its
/// own dimension, and compilation requires it to hold in the value the transition leaves. A guard over a route's
/// mode has one instance per edge.
///
/// It fires when an armed guard's zero has crossed at a step's end, whatever it read before: the gap is the zero with
/// the sign `Crossing` gives it, so a landing reads a plain guard as it reads a hazard.
pub struct Guard<'b, O, U, S = Body> {
    zero: PureKernel<'b, O, U, S>,
    crossing: Crossing,
    transition: ModeTransition<'b, O>,
    resets: Option<&'static str>,
    sets: Vec<SetDeclaration>,
}
impl<'b, O, U: Sensed, S> Guard<'b, O, U, S> {
    pub fn new(zero: PureKernel<'b, O, U, S>, crossing: Crossing, transition: ModeTransition<'b, O>) -> Self {
        Self {
            zero,
            crossing,
            transition,
            resets: None,
            sets: Vec::new(),
        }
    }
    pub fn latching<V: NonMaterial>(
        mut self,
        to: &LatchedSlot<'b, O, V>,
        set: PureKernel<'b, O, V, S>,
    ) -> Self {
        self.sets.push((to.0, set.data));
        self
    }
    /// The firing sets this memory to zero. `bind` refuses a reset row an algebraic law reads, so a firing leaves every
    /// algebraic value true and no landing needs a solve.
    pub fn resetting<V: NonMaterial>(self, slot: &StateSlot<'b, O, V>) -> Self {
        Self {
            resets: Some(slot.name),
            ..self
        }
    }
}

/// A named sequence of random draws of one owner, under a stable key: owner and name. Its draws are a pure
/// function of the run seed, that key and an event ordinal, so adding a stream changes no other.
pub struct Stream<'b, O> {
    name: &'static str,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
/// Smooth seeded variability of one owner: knots every declared period, under a stable key. A knot is no
/// breakpoint, so a forcing never cuts a step.
pub struct Forcing<'b, O> {
    name: &'static str,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
/// Fires when `integral` reaches its stream's exponential draw, `-ln u`, while its mode variable holds the
/// value the transition leaves. The integral's rate stays a law on its slot, attached with `memory_rate`, and
/// the contract integrates that rate's positive part, so an integral never falls and a published value below
/// the draw rules out a crossing at any earlier instant. Firing resets the integral, moves the stream to its
/// next ordinal and applies the transition, together, when the image publishes.
pub struct HazardGuard<'b, O> {
    integral: &'static str,
    stream: &'static str,
    transition: ModeTransition<'b, O>,
    sets: Vec<SetDeclaration>,
}
impl<'b, O> HazardGuard<'b, O> {
    pub fn new(
        integral: &StateSlot<'b, O, Dimensionless>,
        stream: &Stream<'b, O>,
        transition: ModeTransition<'b, O>,
    ) -> Self {
        Self {
            integral: integral.name,
            stream: stream.name,
            transition,
            sets: Vec::new(),
        }
    }
    pub fn latching<V: NonMaterial>(mut self, to: &LatchedSlot<'b, O, V>, set: PureKernel<'b, O, V>) -> Self {
        self.sets.push((to.0, set.data));
        self
    }
}

/// One owner's declarations. Continuous slots require laws. Firings drive latched slots, and a read-only alias
/// can read the packet's initial value from a latch with no writer.
pub struct FragmentBuilder<'b, O> {
    data: FragmentData,
    kernels: Cell<u32>,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
impl<'b, O: Owner> FragmentBuilder<'b, O> {
    pub(crate) fn new() -> Self {
        Self {
            data: FragmentData::empty(O::CARD),
            kernels: Cell::new(0),
            brand: PhantomData,
            owner: PhantomData,
        }
    }
    pub(crate) fn hold_all_slots(&mut self) {
        self.data.held_slot_count = usize::MAX;
    }
    pub(crate) fn finish_stand_ins(&mut self) {
        self.data.held_slot_count = self.data.slots.len();
    }
    fn close<U, S>(&self, finished: Finished<'b, '_, O, U, S>) -> PureKernel<'b, O, U, S> {
        let id = self.kernels.get();
        self.kernels.set(id + 1);
        let placing = (!finished.splices.is_empty()).then(|| {
            Box::new(Placing {
                code: finished.code.clone(),
                result: finished.result,
                accepting: finished.accepts_no_nerve.clone(),
                fields: finished.fields.clone(),
                splices: finished.splices,
                closing: Vec::new(),
            })
        });
        let Pruned {
            code,
            accepts_no_nerve,
            fields,
            unreached,
        } = match &placing {
            None => reachable(
                &finished.code,
                finished.result,
                &finished.accepts_no_nerve,
                &finished.fields,
            ),
            Some(placing) => {
                let written = placing.write(&|_| false);
                Pruned {
                    code: written.code,
                    accepts_no_nerve: written.accepting,
                    fields: written.fields,
                    unreached: written.unreached,
                }
            }
        };
        PureKernel {
            data: KernelData {
                id,
                code,
                accepts_no_nerve,
                fields,
                unreached,
                dimension: finished.dimension,
                modes: finished.modes.selector,
                rate: finished.rate,
                defines: false,
                placing,
                origins: Vec::new(),
                judged: Vec::new(),
            },
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn kernel<U: Dimension, F>(&self, build: F) -> PureKernel<'b, O, U>
    where
        F: for<'k> FnOnce(Kernel<'b, 'k, O>) -> Finished<'b, 'k, O, U>,
    {
        self.close(build(Kernel::open()))
    }
    pub fn site_kernel<C: SiteSet, U: Dimension, F>(&self, build: F) -> PureKernel<'b, O, U, C>
    where
        F: for<'k> FnOnce(Kernel<'b, 'k, O, C>) -> Finished<'b, 'k, O, U, C>,
    {
        self.close(build(Kernel::open()))
    }
    /// Declares a term named `name` over the sites of `C`. It is no row: compile writes it into each law that adds it.
    pub fn site_term<C: SiteSet, U: Dimension, F>(
        &mut self,
        name: &'static str,
        build: F,
    ) -> SiteTerm<'b, O, C, U>
    where
        F: for<'k> FnOnce(Kernel<'b, 'k, O, C>) -> FinishedTerm<'b, 'k, O, U, C>,
    {
        self.data.terms.push(name);
        let law = LawName {
            owner: self.data.owner,
            local: name,
        };
        SiteTerm {
            data: TermData {
                law,
                set: C::SET,
                graph: build(Kernel::open()).graph,
            },
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn edge_kernel<E: EdgeKind, U: Dimension, F>(&self, build: F) -> PureKernel<'b, O, U, E>
    where
        F: for<'k> FnOnce(Kernel<'b, 'k, O, E>) -> Finished<'b, 'k, O, U, E>,
    {
        self.close(build(Kernel::open()))
    }
    fn declare_parameter<U: Dimension>(
        &mut self,
        key: ParameterKey,
        context: ParameterContext,
        set: AdmissibleSet,
    ) {
        self.data.parameters.push(ParameterDeclaration {
            key,
            context,
            dimension: dimension::<U>(),
            set,
        });
    }
    pub fn parameter<U: Dimension>(
        &mut self,
        key: ParameterKey,
        domain: Admissible<U>,
    ) -> Parameter<'b, O, U> {
        self.declare_parameter::<U>(key, ParameterContext::Body, domain.set());
        Parameter {
            key,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn site_parameter<C: SiteSet, U: Dimension>(
        &mut self,
        key: ParameterKey,
        domain: Admissible<U>,
    ) -> SiteParameter<'b, O, C, U> {
        self.declare_parameter::<U>(key, ParameterContext::Site(C::SET), domain.set());
        SiteParameter {
            key,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn edge_parameter<E: EdgeKind, U: Dimension>(
        &mut self,
        key: ParameterKey,
        domain: Admissible<U>,
    ) -> EdgeParameter<'b, O, U, E> {
        self.declare_parameter::<U>(key, ParameterContext::Edge(E::NETWORK), domain.set());
        EdgeParameter {
            key,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn end_parameter<U: Dimension>(
        &mut self,
        key: ParameterKey,
        domain: Admissible<U>,
    ) -> EndParameter<'b, O, U> {
        self.declare_parameter::<U>(key, ParameterContext::Edge(Network::Vascular), domain.set());
        EndParameter {
            key,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    fn declare_slot<U: Dimension>(&mut self, name: &'static str, kind: SlotKind, set: AdmissibleSet) {
        self.data.slots.push(SlotDeclaration {
            name,
            kind,
            dimension: dimension::<U>(),
            set,
            over: Over::Body,
        });
    }
    pub fn state<U: NonMaterial>(
        &mut self,
        name: &'static str,
        domain: Admissible<U>,
    ) -> StateSlot<'b, O, U> {
        self.declare_slot::<U>(name, SlotKind::Memory, domain.set());
        StateSlot {
            name,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    pub fn latched<U: NonMaterial>(
        &mut self,
        name: &'static str,
        domain: Admissible<U>,
    ) -> LatchedSlot<'b, O, U> {
        self.declare_slot::<U>(name, SlotKind::Latched, domain.set());
        LatchedSlot(name, PhantomData)
    }
    /// Slow memory in the unit of the variable it guards. History and disease move it; nothing
    /// writes the guarded variable.
    pub fn set_point<U: Sensed>(
        &mut self,
        name: &'static str,
        domain: Admissible<Reference<U>>,
    ) -> StateSlot<'b, O, Reference<U>> {
        self.state(name, domain)
    }
    pub fn algebraic<U: Dimension>(
        &mut self,
        name: &'static str,
        domain: Admissible<U>,
    ) -> AlgebraicSlot<'b, O, U> {
        self.declare_slot::<U>(name, SlotKind::Algebraic, domain.set());
        AlgebraicSlot {
            name,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    /// A row at every site of a set, its law attached with `define_at`, and the read of it. One law, one row per site.
    pub fn site_field<C: SiteSet, U: Dimension>(
        &mut self,
        name: &'static str,
        domain: Admissible<U>,
    ) -> SiteField<'b, O, C, U> {
        self.data.slots.push(SlotDeclaration {
            name,
            kind: SlotKind::Defined,
            dimension: dimension::<U>(),
            set: domain.set(),
            over: Over::Every(C::SET),
        });
        let owner = O::CARD;
        (
            Output::named(name),
            ReadPort::field(LawName { owner, local: name }),
        )
    }
    pub(crate) fn explicit_field<C: SiteSet, U: Dimension>(
        &mut self,
        name: &'static str,
    ) -> ExplicitField<'b, O, C, U> {
        self.data.slots.push(SlotDeclaration {
            name,
            kind: SlotKind::Explicit,
            dimension: dimension::<U>(),
            set: AdmissibleSet::Finite,
            over: Over::Every(C::SET),
        });
        let field = Explicit {
            name,
            brand: PhantomData,
            kind: PhantomData,
        };
        let owner = O::CARD;
        (field, ReadPort::field(LawName { owner, local: name }))
    }
    /// The expression of an explicit field at each site of its set, closed as a site term's is: it closes on no row,
    /// and it holds where and at the rate class of the law that reads it, where the read stands.
    pub fn express_at<C: SiteSet, U: Dimension, F>(
        &mut self,
        field: &Explicit<'b, O, PerSite<C, U>>,
        build: F,
    ) where
        F: for<'k> FnOnce(Kernel<'b, 'k, O, C>) -> FinishedTerm<'b, 'k, O, U, C>,
    {
        let Placing {
            code,
            result,
            accepting,
            fields,
            splices,
            ..
        } = build(Kernel::open()).graph;
        let finished: Finished<'b, '_, O, U, C> = Finished {
            code,
            accepts_no_nerve: accepting,
            fields,
            splices,
            result,
            dimension: dimension::<U>(),
            modes: self.every_mode(),
            rate: RateClass::UNMOVED,
            kernel: PhantomData,
            kind: PhantomData,
        };
        let kernel = self.close(finished);
        self.attach(Obligation::Explicit(field.name), kernel.data);
    }
    /// Where an explicit field's value is trusted. Each program the field is written into judges it, and leaving the
    /// range is reported under the field's law, never refused.
    pub fn field_validity<C: SiteSet, U>(
        &mut self,
        field: &Explicit<'b, O, PerSite<C, U>>,
        range: ValidityRange<U>,
    ) {
        let (lower, upper, basis) = range.parts();
        let validity = Validity { lower, upper, basis };
        self.data.field_validity.push((field.name, validity));
    }
    /// Declares one mode variable of this owner and returns its values in order.
    pub fn modes<const N: usize>(
        &mut self,
        name: &'static str,
        values: [&'static str; N],
    ) -> [Mode<'b, O>; N] {
        self.declare_modes(name, values, Over::Body)
    }
    /// One mode variable per edge of a route, as a valve is open or shut on its own edge. A kernel reads one only in
    /// that route's own context; compile refuses any other.
    pub fn modes_along<Q, E: EdgeKind, const N: usize>(
        &mut self,
        route: &EdgeRoute<'b, O, Q, E>,
        name: &'static str,
        values: [&'static str; N],
    ) -> [Mode<'b, O>; N] {
        self.declare_modes(name, values, Over::Route(route.family))
    }
    fn declare_modes<const N: usize>(
        &mut self,
        name: &'static str,
        values: [&'static str; N],
        over: Over,
    ) -> [Mode<'b, O>; N] {
        let variable = self.data.modes.len();
        self.data.modes.push(ModeDeclaration {
            name,
            values: values.to_vec(),
            over,
        });
        core::array::from_fn(|value| Mode {
            variable,
            value,
            name: ModeValue {
                variable: name,
                value: values[value],
            },
            brand: PhantomData,
            owner: PhantomData,
        })
    }
    /// Records a guard the fragment owes: a stream no guard draws on is refused at compile.
    pub fn stream(&mut self, name: &'static str) -> Stream<'b, O> {
        self.data.streams.push(name);
        Stream {
            name,
            brand: PhantomData,
            owner: PhantomData,
        }
    }
    /// Records a law the fragment owes: a forcing no law reads is refused at compile. Both numbers are packet
    /// values: the knots' period, positive, and the amplitude, in the unit interval so the factor stays
    /// positive. Declaring them here means neither can be given another set.
    pub fn forcing(
        &mut self,
        name: &'static str,
        period: ParameterKey,
        amplitude: ParameterKey,
    ) -> Forcing<'b, O> {
        self.declare_parameter::<Time>(
            period,
            ParameterContext::Body,
            Admissible::<Time>::positive().set(),
        );
        self.declare_parameter::<Dimensionless>(
            amplitude,
            ParameterContext::Body,
            Admissible::<Dimensionless>::unit_interval().set(),
        );
        self.data.forcings.push(ForcingDeclaration {
            name,
            period,
            amplitude,
        });
        Forcing {
            name,
            brand: PhantomData,
            owner: PhantomData,
        }
    }
    pub fn every_mode(&self) -> ModeSet<'b, O> {
        ModeSet {
            selector: Selector::Every,
            brand: PhantomData,
            owner: PhantomData,
        }
    }
    /// Declares where a kernel is trusted. Leaving the range is reported on the receipt, never refused.
    pub fn validity<U, S>(&mut self, kernel: &PureKernel<'b, O, U, S>, range: ValidityRange<U>) {
        let (lower, upper, basis) = range.parts();
        self.data
            .validity
            .push((kernel.data.id, Validity { lower, upper, basis }));
    }
    fn attach(&mut self, serves: Obligation, kernel: KernelData) {
        self.data.laws.push(LawDeclaration { serves, kernel });
    }
    /// The contract integrates the rate; no law steps its own memory.
    pub fn memory_rate<U: NonMaterial, S>(
        &mut self,
        slot: &StateSlot<'b, O, U>,
        rate: PureKernel<'b, O, Rate<U>, S>,
    ) {
        self.attach(Obligation::Slot(slot.name), rate.data);
    }
    pub fn residual<U: Dimension>(&mut self, slot: &AlgebraicSlot<'b, O, U>, residual: PureKernel<'b, O, U>) {
        self.attach(Obligation::Slot(slot.name), residual.data);
    }
    /// A body row that is one site kernel summed over a set: the row less the sum of `value` at every site.
    pub fn sum_at<C: SiteSet, U: Dimension>(
        &mut self,
        slot: &AlgebraicSlot<'b, O, U>,
        row: PureKernel<'b, O, U>,
        value: PureKernel<'b, O, U, C>,
    ) {
        self.attach(Obligation::Slot(slot.name), row.data);
        self.attach(Obligation::Sum(slot.name, C::SET), value.data.summing());
    }
    /// A body row that is one site kernel at the only site of its set. Compile refuses the row where the map gives the
    /// set no site or more than one.
    pub fn only_at<C: SiteSet, U: Dimension>(
        &mut self,
        slot: &AlgebraicSlot<'b, O, U>,
        row: PureKernel<'b, O, U>,
        value: PureKernel<'b, O, U, C>,
    ) {
        self.attach(Obligation::Slot(slot.name), row.data);
        self.attach(Obligation::Only(slot.name, C::SET), value.data.summing());
    }
    /// An unknown no row of its own defines: `residual` is zero by way of an amount `slot`'s rate moves, as a store is
    /// held to a sum by the flow out of it. Compile matches the row to `slot` by this declaration, and a stage's
    /// tangent is what lets the solve reach it, so a body with no cycle refuses it at the rank report.
    pub fn closes<U: Dimension, V: Dimension>(
        &mut self,
        slot: &AlgebraicSlot<'b, O, U>,
        residual: PureKernel<'b, O, V>,
    ) {
        self.attach(Obligation::Slot(slot.name), residual.data);
        self.data.closed.push(slot.name);
    }
    /// Issues the outputs of an arrow the map draws from this owner, and records a law owed on each.
    pub fn emit<P>(&mut self) -> P
    where
        P: Coupling<From = O, Side = Defines<'b, O>>,
    {
        let (payload, fields) = catalog::issued::<P>();
        for field in fields {
            self.data.slots.push(SlotDeclaration {
                name: field.name,
                kind: SlotKind::Defined,
                dimension: field.dimension,
                set: AdmissibleSet::Finite,
                over: field.over,
            });
        }
        payload
    }
    /// The only way to read a coupling field, so every such read is a line of the map.
    pub fn receive<P>(&self) -> P
    where
        P: Coupling<To = O, Side = Reads<'b, O>>,
    {
        catalog::issued::<P>().0
    }
    /// A validity range on `value` judges the row.
    pub fn define<U: Dimension>(&mut self, output: &Output<'b, O, U>, value: PureKernel<'b, O, U>) {
        self.attach(Obligation::Defined(output.name), value.data.defining(output.name));
    }
    pub fn define_at<C: SiteSet, U: Dimension>(
        &mut self,
        output: &Output<'b, O, PerSite<C, U>>,
        value: PureKernel<'b, O, U, C>,
    ) {
        self.attach(Obligation::Defined(output.name), value.data.defining(output.name));
    }
    pub(crate) fn owe_enclosure_pressure(&mut self) {
        self.data.slots.push(SlotDeclaration {
            name: ENCLOSURE_PRESSURE,
            kind: SlotKind::Defined,
            dimension: dimension::<Pressure>(),
            set: AdmissibleSet::Finite,
            over: Over::HeldEnclosures,
        });
    }
    pub fn transfer_at<C: SiteSet, Q>(
        &mut self,
        route: &SiteRoute<'b, O, C, Q>,
        rate: PureKernel<'b, O, Rate<Q>, C>,
    ) {
        self.attach(Obligation::Family(route.family), rate.data);
    }
    pub fn transfer_along<Q, E: EdgeKind>(
        &mut self,
        route: &EdgeRoute<'b, O, Q, E>,
        rate: PureKernel<'b, O, Rate<Q>, E>,
    ) {
        self.attach(Obligation::Family(route.family), rate.data);
    }
    pub fn transfer<Q>(&mut self, transfer: Transfer<'b, O, Q>) {
        self.attach(transfer.serves, transfer.rate.data);
    }
    /// Declares a reaction at every site of `C` where each pool it uses or makes exists, and records the rate it owes.
    pub fn reaction<C: SiteSet, Q: Reactant, const N: u32>(
        &mut self,
        name: &'static str,
        proportions: Proportions<Q, N>,
    ) -> Reaction<'b, O, C, Q>
    where
        O: ReactsAt<C>,
    {
        let Proportions {
            terms,
            energy,
            reference: _,
        } = proportions;
        self.data.reactions.push(ReactionDeclaration {
            name,
            set: C::SET,
            terms,
            energy,
            reference_count: Proportions::<Q, N>::COUNT,
        });
        Reaction {
            name,
            brand: PhantomData,
            kind: PhantomData,
        }
    }
    /// The reaction's rate in its reference species used or made per second, as a source states it, positive forward:
    /// one law in each mode, as a route's. The column's rate, in turnovers, is this value over the reference's count.
    pub fn react_at<C: SiteSet, Q>(
        &mut self,
        reaction: &Reaction<'b, O, C, Q>,
        rate: PureKernel<'b, O, Rate<Q>, C>,
    ) {
        self.attach(Obligation::Reaction(reaction.name), rate.data);
    }
    /// How much of species `R` this bed's wall holds back from the water the route moves: `1 - sigma` of it crosses.
    /// A species with no such line crosses freely. Returns the parameter, so a law can read the sigma it depends on.
    pub fn reflect<R: Substance>(
        &mut self,
        route: &SiteRoute<'b, O, CapillaryBed, Water>,
        key: ParameterKey,
    ) -> SiteParameter<'b, O, CapillaryBed, Dimensionless> {
        self.reflection::<CapillaryBed, R>(route.family, key)
    }
    /// The wall `route` crosses, as it holds species `Q`: a positive conductance and a reflection. On a fluid route,
    /// where water carries the species, the reflection lowers as `reflect`'s does, so a body declared either way
    /// compiles to one model; on a wall's or a passage's own route nothing carries the species, so the law reads
    /// the reflection as a share.
    pub fn membrane<C: SiteSet, R, Q: Substance, G: Dimension>(
        &mut self,
        route: &SiteRoute<'b, O, C, R>,
        conductance: ParameterKey,
        reflection: ParameterKey,
    ) -> Membrane<'b, O, C, G> {
        Membrane {
            conductance: self.site_parameter(conductance, Admissible::positive()),
            reflection: self.reflection::<C, Q>(route.family, reflection),
        }
    }
    fn reflection<C: SiteSet, Q: Substance>(
        &mut self,
        family: Family,
        key: ParameterKey,
    ) -> SiteParameter<'b, O, C, Dimensionless> {
        self.data.reflections.push((family, Q::SPECIES, key));
        self.site_parameter(key, Admissible::unit_interval())
    }
    pub(crate) fn request(&mut self, family: Family) {
        if self.data.families.contains(&family) {
            return;
        }
        self.data.families.push(family);
    }
    pub(crate) fn owe_flow_memory(&mut self, family: Family) {
        self.data.slots.push(SlotDeclaration {
            name: family.name(),
            kind: SlotKind::Memory,
            dimension: dimension::<Rate<Water>>(),
            set: AdmissibleSet::Finite,
            over: Over::Route(family),
        });
    }
    pub(crate) fn owe_defined<U: Dimension>(&mut self, name: &'static str, over: Over) {
        self.data.slots.push(SlotDeclaration {
            name,
            kind: SlotKind::Defined,
            dimension: dimension::<U>(),
            set: AdmissibleSet::Finite,
            over,
        });
    }
    pub fn event<U, S>(&mut self, guard: Guard<'b, O, U, S>) {
        self.data.guards.push(GuardDeclaration {
            zero: guard.zero.data,
            crossing: guard.crossing,
            variable: guard.transition.variable,
            leaves: guard.transition.from,
            enters: guard.transition.to,
            resets: guard.resets,
            sets: guard.sets,
        });
    }
    /// Declares `phase` a rhythm's phase: each accepted step end at which a guard's landing resets it is one of the
    /// rhythm's edges, and the record seals each edge. A fragment that never calls this declares no rhythm and adds
    /// nothing to its body's model hash. Compile refuses a phase no guard resets, a phase declared twice and a phase
    /// a hazard integrates.
    pub fn rhythm(&mut self, phase: &StateSlot<'b, O, Dimensionless>) {
        self.data.rhythms.push(phase.name);
    }
    pub fn hazard(&mut self, guard: HazardGuard<'b, O>) {
        self.data.hazards.push(HazardDeclaration {
            integral: guard.integral,
            stream: guard.stream,
            sets: guard.sets,
            variable: guard.transition.variable,
            leaves: guard.transition.from,
            enters: guard.transition.to,
        });
    }
    pub fn finish(self) -> Fragment<'b, O> {
        Fragment {
            data: self.data,
            brand: PhantomData,
            owner: PhantomData,
        }
    }
}

/// What a system crate declares, as data the contract compiles. No fragment runs during a solve.
pub struct Fragment<'b, O> {
    pub(crate) data: FragmentData,
    brand: Brand<'b>,
    owner: PhantomData<O>,
}
pub(crate) struct FragmentData {
    pub(crate) owner: &'static str,
    pub(crate) slots: Vec<SlotDeclaration>,
    held_slot_count: usize,
    pub(crate) modes: Vec<ModeDeclaration>,
    pub(crate) parameters: Vec<ParameterDeclaration>,
    pub(crate) families: Vec<Family>,
    pub(crate) laws: Vec<LawDeclaration>,
    pub(crate) guards: Vec<GuardDeclaration>,
    pub(crate) streams: Vec<&'static str>,
    pub(crate) forcings: Vec<ForcingDeclaration>,
    pub(crate) hazards: Vec<HazardDeclaration>,
    pub(crate) rhythms: Vec<&'static str>,
    pub(crate) validity: Vec<(u32, Validity)>,
    pub(crate) closed: Vec<&'static str>,
    pub(crate) reflections: Vec<(Family, Species, ParameterKey)>,
    pub(crate) kept_back: Vec<(Family, Species)>,
    pub(crate) reactions: Vec<ReactionDeclaration>,
    pub(crate) terms: Vec<&'static str>,
    pub(crate) field_validity: Vec<(&'static str, Validity)>,
}
impl FragmentData {
    pub(crate) fn holds_slot(&self, name: &str) -> bool {
        self.slots
            .iter()
            .take(self.held_slot_count)
            .any(|slot| slot.name == name)
    }
    pub(crate) fn firing_sets(&self) -> impl Iterator<Item = (usize, usize, &SetDeclaration)> {
        let plain = self.guards.iter().map(|g| (g.variable, g.leaves, &g.sets));
        let chance = self.hazards.iter().map(|g| (g.variable, g.leaves, &g.sets));
        plain
            .chain(chance)
            .flat_map(|(var, from, sets)| sets.iter().map(move |set| (var, from, set)))
    }
    pub(crate) fn owe_flow(&mut self, family: Family) {
        self.owe_defined_route(family, dimension::<Rate<Water>>());
    }
    pub(crate) fn owe_defined_route(&mut self, family: Family, dimension: String) {
        self.slots.push(SlotDeclaration {
            name: family.name(),
            kind: SlotKind::Defined,
            dimension,
            set: AdmissibleSet::Finite,
            over: Over::Route(family),
        });
    }
    pub(crate) fn empty(owner: &'static str) -> Self {
        Self {
            owner,
            slots: Vec::new(),
            held_slot_count: 0,
            modes: Vec::new(),
            parameters: Vec::new(),
            families: Vec::new(),
            laws: Vec::new(),
            guards: Vec::new(),
            streams: Vec::new(),
            forcings: Vec::new(),
            hazards: Vec::new(),
            rhythms: Vec::new(),
            validity: Vec::new(),
            closed: Vec::new(),
            reflections: Vec::new(),
            kept_back: Vec::new(),
            reactions: Vec::new(),
            terms: Vec::new(),
            field_validity: Vec::new(),
        }
    }
}
pub(crate) struct SlotDeclaration {
    pub(crate) name: &'static str,
    pub(crate) kind: SlotKind,
    pub(crate) dimension: String,
    pub(crate) set: AdmissibleSet,
    pub(crate) over: Over,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SlotKind {
    Memory,
    Latched,
    Algebraic,
    /// Only a definition serves it and only a port reads it, so a plain slot of its name does neither.
    Defined,
    Explicit,
}
pub(crate) struct ModeDeclaration {
    pub(crate) name: &'static str,
    pub(crate) values: Vec<&'static str>,
    pub(crate) over: Over,
}
pub(crate) struct ParameterDeclaration {
    pub(crate) key: ParameterKey,
    pub(crate) context: ParameterContext,
    pub(crate) dimension: String,
    pub(crate) set: AdmissibleSet,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParameterContext {
    Body,
    Site(Sites),
    Edge(Network),
}
pub(crate) struct LawDeclaration {
    pub(crate) serves: Obligation,
    pub(crate) kernel: KernelData,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Obligation {
    Slot(&'static str),
    Defined(&'static str),
    Family(Family),
    Boundary(&'static str),
    Sum(&'static str, Sites),
    Only(&'static str, Sites),
    Reaction(&'static str),
    Explicit(&'static str),
}
impl Obligation {
    pub(crate) fn local(self) -> &'static str {
        match self {
            Obligation::Slot(name)
            | Obligation::Defined(name)
            | Obligation::Boundary(name)
            | Obligation::Sum(name, _)
            | Obligation::Only(name, _)
            | Obligation::Reaction(name)
            | Obligation::Explicit(name) => name,
            Obligation::Family(family) => family.name(),
        }
    }
}
pub(crate) type SetDeclaration = (&'static str, KernelData);
pub(crate) struct GuardDeclaration {
    pub(crate) sets: Vec<SetDeclaration>,
    pub(crate) zero: KernelData,
    pub(crate) crossing: Crossing,
    pub(crate) variable: usize,
    pub(crate) leaves: usize,
    pub(crate) enters: usize,
    pub(crate) resets: Option<&'static str>,
}
pub(crate) struct ForcingDeclaration {
    pub(crate) name: &'static str,
    pub(crate) period: ParameterKey,
    pub(crate) amplitude: ParameterKey,
}
pub(crate) struct HazardDeclaration {
    pub(crate) sets: Vec<SetDeclaration>,
    pub(crate) integral: &'static str,
    pub(crate) stream: &'static str,
    pub(crate) variable: usize,
    pub(crate) leaves: usize,
    pub(crate) enters: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Validity {
    pub(crate) lower: u64,
    pub(crate) upper: u64,
    pub(crate) basis: Basis,
}

impl Seal for LawName {
    fn seal(&self, out: &mut Canonical) {
        let Self { owner, local } = self;
        out.text(owner);
        out.text(local);
    }
}
impl Seal for ModeValue {
    fn seal(&self, out: &mut Canonical) {
        let Self { variable, value } = self;
        out.text(variable);
        out.text(value);
    }
}
impl Seal for Predicate {
    fn seal(&self, out: &mut Canonical) {
        match self {
            Predicate::EveryMode => out.number(0),
            Predicate::Only(mode) => {
                out.number(1);
                mode.seal(out);
            }
        }
    }
}
impl Seal for RateClass {
    fn seal(&self, out: &mut Canonical) {
        let Self { band, maximum_ns } = self;
        out.number(*band as u64);
        out.number(*maximum_ns);
    }
}
impl Seal for Crossing {
    fn seal(&self, out: &mut Canonical) {
        out.number(*self as u64);
    }
}
impl Seal for Validity {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            lower,
            upper,
            basis: Basis::Fixture(name),
        } = self;
        out.number(*lower);
        out.number(*upper);
        out.text(name);
    }
}
