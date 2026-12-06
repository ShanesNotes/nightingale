use crate::{
    AnatomyDefect, AnchorId, Binding, Book, Digest, InputId, Lasting, LawName, ModeValue, ParameterKey,
    Predicate, QuantityId, RowId, RowKind, SimTime, SiteId, Sites, Slot, SourceId, Space, Species,
};

/// A refusal at a construction call, at `AnatomyBuilder::finish`, at `Assembly::compile`, or at admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmissionError {
    /// A paced cycle's anchor that is not a cycle time mean of the packet's: a sampled mean pins no period.
    PeriodAnchor {
        anchor: AnchorId,
    },
    PeriodClock {
        clock: Slot,
    },
    PeriodMismatch {
        anchor: AnchorId,
    },
    CrossingOutside,
    NonFinite,
    Anatomy(AnatomyDefect),
    Compile(CompileDefect),
    ScopeIssuedTwice {
        owner: &'static str,
    },
    /// `Mode::to` with the same value, or with a value of another mode variable.
    InvalidTransition {
        from: ModeValue,
        to: ModeValue,
    },
    ZeroRateInterval,
    ReversedValidityRange,
    NonPositivePartialVolume,
    /// A second partial-volume coefficient that differs from the first.
    PartialVolumeTwice,
    /// An energy content for a species that is no fuel, one that is no whole number of energy units from 1 to 2^53, or
    /// a second one that differs from the first.
    EnergyContent {
        species: Species,
    },
    BoundaryNamedTwice {
        name: &'static str,
    },
    UnknownBoundary {
        name: &'static str,
    },
    ZeroDenominator,
    /// An absolute scale that is not positive, or a relative scale below zero.
    NonPositiveScale,
    /// A mode variable no guard moves; one an algebraic law holds by, or whose firing resets a row or moves a
    /// draw an algebraic law reads, which the firing could leave false. A guard that silently never fires is worse
    /// than a run that never starts.
    ModesNotYetRun {
        variable: Slot,
    },
    /// A nonzero constant built only from literals, or a division of two equal expressions, which no packet entry
    /// backs. This check is partial: it reads the graph, never a value, so a regrouped sum, a swapped `scale` or
    /// `p / (p + 0)` passes.
    UnbackedConstant {
        law: LawName,
    },
    PostureOutOfRange,
    /// A forcing's period that is no whole number of nanoseconds in the clock's range, which a run could only
    /// round into another period, or a fit on one, which no solve can keep on the clock.
    ForcingPeriod {
        key: ParameterKey,
    },
    MissingStartMode {
        variable: Slot,
    },
    UnknownStartMode {
        variable: Slot,
        value: &'static str,
    },
    DuplicateStartMode {
        variable: Slot,
    },
    UnboundParameter {
        key: ParameterKey,
        binding: Binding,
    },
    UnknownParameter {
        key: ParameterKey,
        binding: Binding,
    },
    DuplicateParameter {
        key: ParameterKey,
        binding: Binding,
    },
    ParameterDimension {
        key: ParameterKey,
        binding: Binding,
    },
    ParameterOutsideSet {
        key: ParameterKey,
        binding: Binding,
    },
    MissingStart {
        row: RowKind,
    },
    UnknownStart {
        row: RowKind,
    },
    DuplicateStart {
        row: RowKind,
    },
    StartDimension {
        row: RowKind,
    },
    StartOutsideSet {
        row: RowKind,
    },
    /// A row size stated twice, on no row, in another dimension than the row's or not positive.
    RowScale {
        row: RowKind,
    },
    UnknownChannel {
        row: RowKind,
    },
    ChannelDimension {
        row: RowKind,
    },
    NegativeChannelError {
        row: RowKind,
    },
    /// Two channels that read one row one way, which would share their draws.
    DuplicateChannel {
        row: RowKind,
    },
    /// A delivery ending at or before its event.
    EmptyDelivery {
        id: InputId,
    },
    NegativeDelivery {
        id: InputId,
    },
    /// An amount so large over its span that the rate left the finite range.
    UnboundedDelivery {
        id: InputId,
    },
    /// An event on a boundary whose law never reads its drive, so the amount would never arrive.
    DriveNotRead {
        name: &'static str,
    },
    /// One id with two different payloads.
    InputConflict {
        id: InputId,
    },
    /// An event before the moment the run starts from, or before the accepted head.
    EventBeforeHead {
        id: InputId,
    },
    /// An input stamped behind the fence a cut left by not publishing at its own end, or inside the admission
    /// window, whose drives initialization has already read.
    EventBeforeFence {
        id: InputId,
        fence: SimTime,
    },
    /// A period the cycle's interval count does not divide.
    UnevenCycle,
    DuplicateAnchor {
        anchor: AnchorId,
    },
    /// An anchor on a row this body does not have, or in another dimension than the row's.
    AnchorRow {
        anchor: AnchorId,
    },
    /// An anchor on a row that reads no amount a law moves and no drive, or on a held pool, so its value is the
    /// packet's own and the anchor would be a parameter's value.
    AnchorOnParameters {
        anchor: AnchorId,
    },
    /// An instant anchor on a row in the wave or beat band: such a row has no one value to meet.
    InstantOnPulsatile {
        anchor: AnchorId,
    },
    /// A cycle-mean anchor in a packet with no cycle.
    NoCycle {
        anchor: AnchorId,
    },
    /// An anchor no channel of the request's lens reads with its method and window from this start (rule 17).
    AnchorUnread {
        anchor: AnchorId,
    },
    /// A calibrated entry that names an anchor its packet does not hold.
    UnknownAnchor {
        key: ParameterKey,
        binding: Binding,
    },
    /// Two calibrated entries on one anchor: two unknowns for one condition.
    AnchorFittedTwice {
        anchor: AnchorId,
    },
    /// A derived entry whose source the packet does not hold, or one that is itself derived or fitted.
    IdentitySource {
        key: ParameterKey,
        source: ParameterKey,
    },
    /// A calibrated entry no law behind its anchor's row reads, or that moves no row behind that anchor past rounding,
    /// so the fit could only stamp its guess.
    FitUnread {
        key: ParameterKey,
        binding: Binding,
    },
    /// A second population record for a key, a lower bound above the upper bound, or a width past the finite range.
    PopulationRange {
        key: ParameterKey,
    },
    /// A value that needs a population record its packet does not hold yet.
    NoPopulation {
        key: ParameterKey,
    },
    /// An authored value outside its population record's range (I16).
    OutsidePopulation {
        key: ParameterKey,
        binding: Binding,
    },
    DeliveryOffGrid {
        id: InputId,
    },
    ClockOffGrid {
        id: InputId,
    },
    ClockOutOfRange {
        id: InputId,
    },
    RoomOutOfRange {
        id: InputId,
    },
    InputUnstated {
        input: Lasting,
    },
    /// A delivery of the packet's day that starts before the anchor moment and ends after it, so admission would
    /// read only its end.
    DeliveryAcrossAdmission {
        id: InputId,
    },
    DuplicateDay,
    /// Parameters bound on another compiled body.
    ForeignParameters,
    /// A workspace from another compiled body, or of another shape.
    ForeignWorkspace,
    /// A run identity that is not this body's, this origin's and this solver's.
    IdentityMismatch,
    SiteOffTheMap {
        site: SiteId,
    },
    SpaceOfAnotherClass {
        site: SiteId,
        space: Space,
    },
    /// A site named to pay work that is no capillary bed.
    PayerNotABed {
        site: SiteId,
    },
    /// A payer named twice for one work, the same bed or another.
    WorkPaidTwice {
        work: crate::Work,
    },
    /// A work paid per bed passed to `Schema::pay_work` with a single bed instead of `Schema::pay_pumps`.
    PerBedWorkTakesNoBed {
        work: crate::Work,
    },
    /// A policy limit in a dimension the combination does not balance.
    QuantityDimension {
        quantity: QuantityId,
    },
    /// A certificate policy that does not hold one entry per combination, in basis order.
    PolicyCoverage,
    /// A sliding window coverage shorter than one window.
    ShortCoverage,
    /// An accuracy policy with no case, a case that never steps or a zero grid.
    EmptyAccuracyPolicy,
    /// A trace grid of fewer than two instants, or one that ends past the clock.
    TraceGridOutOfRange,
    /// A split budget whose reference share is not between zero and one.
    ReferenceShare,
    /// A healthy range whose high limit is below its low one.
    ReversedRange {
        id: &'static str,
    },
    /// A whole-period range that is not during one activity: only an activity has periods.
    WholePeriodScope {
        id: &'static str,
    },
    NegativeVariation {
        id: &'static str,
    },
    /// A second entry under one id, a second range for one reading, scope and averaging, or a second
    /// within-subject variation for one reading.
    DuplicateRangeEntry {
        id: &'static str,
    },
    /// A healthy-range set entry on a row the body holds in another dimension.
    RangeDimension {
        id: &'static str,
    },
}
impl From<AnatomyDefect> for AdmissionError {
    fn from(defect: AnatomyDefect) -> Self {
        Self::Anatomy(defect)
    }
}
impl From<CompileDefect> for AdmissionError {
    fn from(defect: CompileDefect) -> Self {
        Self::Compile(defect)
    }
}

/// Each names the first offender in canonical order: owners by card, laws by name, pools by site key
/// and then space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileDefect {
    /// A declared slot, a requested route family, a declared boundary or a held enclosure's pressure that
    /// no law defines. An omitted law is not zero.
    OmittedLaw { law: LawName },
    /// Two laws on one row that hold in one mode.
    SecondOwner {
        law: LawName,
        first: Predicate,
        second: Predicate,
    },
    /// A value of the row's mode variable that no law on the row holds in.
    UncoveredMode { law: LawName, mode: ModeValue },
    /// A guard whose zero kernel does not hold in the value its transition leaves.
    GuardOutsideMode { variable: LawName, leaves: &'static str },
    /// A scope this assembly issued whose fragment was never added.
    MissingFragment { owner: &'static str },
    /// Two slots, mode variables, streams, forcings, route families or schema boundaries under one name in
    /// one owner.
    NamedTwice { law: LawName },
    /// One parameter key declared with two dimensions, contexts or admissible sets.
    ParameterConflict { key: ParameterKey },
    /// A mode variable with no values, or with one value twice.
    BadModeVariable { variable: LawName },
    /// An algebraic row that no structural matching pairs with an algebraic unknown it reads, or a closed row with no
    /// store of its own to hold it.
    StructuralSingularity { law: LawName },
    /// A pool in a space its species may not hold, the first in key order.
    OutOfPlace {
        site: SiteId,
        space: Space,
        species: Species,
    },
    /// A pool this body models that no transfer moves and no held card answers for. A read never moves a
    /// pool, and a transfer whose two ends are one pool moves nothing.
    OrphanPool { site: SiteId, space: Space },
    /// A law that moves or reads a pool in a space the schema leaves out.
    LeftOutTouched {
        law: LawName,
        site: SiteId,
        space: Space,
    },
    /// A law or a guard that reads a volume when the schema declares no partial-volume coefficient. A
    /// guard is named by its mode variable.
    MissingPartialVolume { law: LawName },
    /// A boundary at a pool this body does not hold: a space its site does not have, a species that space
    /// does not carry, or a site the anatomy does not declare.
    BoundaryEndpoint { law: LawName },
    /// A stream no guard draws on, so its ordinal would never move.
    UndrawnStream { stream: LawName },
    /// A forcing no law reads.
    UnreadForcing { forcing: LawName },
    /// A second guard on one stream: one draw cannot be two events' threshold.
    SecondGuardOnStream { stream: LawName },
    /// A second guard on one integral: one reset cannot serve two thresholds, because a firing would erase what
    /// the other guard crossed.
    SecondGuardOnIntegral { integral: LawName },
    /// A hazard integral not declared nonnegative, the set that holds the reset and every threshold.
    HazardSet { integral: LawName },
    /// A law on a route that is not its owner's, or on an enclosure the map does not say it holds.
    UnclaimedLaw { law: LawName },
    /// A read of a coupling field no owner emits. An omitted law is not zero.
    UnemittedField { law: LawName, field: LawName },
    /// An edge's read of a narrower set at an end that no edge the law holds on has in that set, so it would read zero
    /// everywhere.
    EndOffSet { law: LawName },
    /// A segment the map samples where no law of another card reads blood chemistry's speciation, so the mark would
    /// keep rows nothing uses.
    UnreadSample { site: SiteId },
    /// A law that reads a field blood chemistry states where no row of the readers' table wires that quantity to its
    /// card on a set that holds the site, a store's heat or temperature that no grant of the catalog gives its card
    /// at that place, or a receptor effect that a listed effect reader reads off its quantity, its strict junction
    /// read or its sites.
    UnwiredRead { law: LawName, field: LawName },
    /// A read of a field in another dimension than the field's own.
    FieldDimension { law: LawName, field: LawName },
    /// A kernel that holds by a route's mode at a place that route does not stand, or a hazard on a mode with no one
    /// place: a hazard's draw stands for the whole body.
    ModeOfAnotherPlace { law: LawName },
    /// A read of a pool this body does not hold there, or of a place the map does not say: a landmark it does not
    /// place, a bed without exactly one drain, a segment without exactly one urinary edge in, a junction read of a
    /// route's amount, or a site's or an edge's entry in a kernel attached where neither stands.
    NoSuchRead { law: LawName },
    /// A kernel that adds a site term, attached where it stands at no site: a body memory's rate, or a guard's zero,
    /// named by its mode variable. A term is written in only at a site of its set, so there it would vanish.
    TermOffSite { law: LawName },
    /// A row `FragmentBuilder::only_at` reads at the only site of a set the map gives no site or more than one.
    NotOneSite { law: LawName, set: Sites },
    /// A guard that resets a row whose set does not hold zero, so a firing would publish a state no run can resume.
    ResetOutsideSet { law: LawName },
    /// A setter declares a read of its destination, even if it discards the value.
    SelfReadingLatch { slot: Slot },
    /// An algebraic law references a latch with a writer in this assembly.
    AlgebraicReadsLatch { law: LawName, slot: Slot },
    /// Two writers are not separated by distinct source values of the same mode variable.
    ConcurrentLatch { slot: Slot },
    /// No packet start supplies the value before the first firing.
    UninitializedLatch { slot: Slot },
    /// The destination slot belongs to a held stand-in.
    HeldLatchTarget { slot: Slot },
    /// A setter reads a held store, field or local slot (memory or algebraic), or a held card's route boundary drive.
    HeldLatchRead { law: LawName, card: &'static str },
    /// A rhythm's phase that no guard resets at one of its places, so no step would end on an edge there.
    UnresetRhythm { phase: LawName },
    /// A rhythm's phase declared twice in one fragment.
    RhythmTwice { phase: LawName },
    /// A rhythm's phase that a hazard integrates. A hazard's firing resets its integral by chance and seals no edge.
    HazardRhythm { phase: LawName },
    /// A law reads a junction at a site the map neither supplies nor states that no nerve reaches.
    NoSupply { law: LawName, site: SiteId },
    /// An `at_junction` read at a site the map says no nerve reaches.
    UnsuppliedRead { law: LawName, site: SiteId },
    /// A law reads an effect at a junction that holds no such receptor.
    NoReceptor { law: LawName, junction: SiteId },
    /// A fluid route between a space that holds a species and one that does not, with no statement that it keeps that
    /// species back. A pool left out of a schema would otherwise stop the species at a wall nobody declared.
    CargoStranded { law: LawName, species: Species },
    /// A read of a bed's extravascular pressure when its enclosure's compliance has no law yet.
    NoEnclosurePressure { law: LawName, space: SiteId },
    HeldPoolMoved {
        card: &'static str,
        site: SiteId,
        space: Space,
    },
    /// A read of the drive of a route the law's card does not own, or a route's law that reads another
    /// route's drive and would carry its delivery down the wrong route.
    DriveOfAnotherRoute { law: LawName, route: &'static str },
    /// A law that reads a lasting input of the day and no parameter or memory slot. An input scales a gain or a set
    /// point and never sets a produced quantity.
    UnscaledInput { law: LawName },
    /// A hold of a card that names no pool in this body: a whole space, with no species, or one species by site set.
    HeldNothing {
        card: &'static str,
        space: Space,
        species: Option<Species>,
    },
    PoolHeldTwice {
        cards: [&'static str; 2],
        site: SiteId,
        space: Space,
        species: Species,
    },
    /// One species across one wall at one site by two cards.
    CrossedTwice { laws: [LawName; 2], site: SiteId },
    /// A reaction that names one species twice.
    SpeciesTwice { law: LawName, species: Species },
    /// A reaction whose terms sit in two spaces of its site, named in space order. A reaction's terms sit in one space,
    /// apart from the space `energy_into` names.
    ReactionInTwoSpaces { law: LawName, spaces: [Space; 2] },
    /// One chemistry where two cards' reactions both stand: terms that match up to an overall sign once each reaction's
    /// counts are divided by their greatest common divisor, so a reaction and its reverse are one reaction.
    ReactionOwnedTwice { laws: [LawName; 2], site: SiteId },
    /// A reaction that names a fuel whose energy content the schema does not state, so its energy has no value.
    UnstatedEnergy { law: LawName, species: Species },
    /// A reaction whose counts leave a conserved quantity open: an element its uses and makes do not hold alike, or
    /// energy with no pool to take it. Names the first in `Book` order.
    UnbalancedReaction { law: LawName, book: Book },
    /// A count times a weight, or their sum, past 2^53, where an integer weight stops being exact, or exact arithmetic on
    /// the conserved combinations past i128. Names the reaction when one is to blame, and none for admission's totals.
    ConservationOverflow { law: Option<LawName> },
    /// A reaction whose pools exist together at no site of its set.
    ReactionNowhere { law: LawName },
    /// A bed named to pay work whose heat the schema holds no pool for.
    PayerHoldsNoHeat { site: SiteId },
    /// A work a law requests and the schema declares paid, with no store at the root for it to end at (elastic for
    /// stroke and walls, core thermal for paid pumps).
    PaidWorkHasNoStore { work: crate::Work },
    /// A paid work route requested on a schema that did not declare that work paid.
    UnpaidWork { work: crate::Work },
    /// Both the receipt-backed and bed-paid pump work routes requested in one body.
    PumpWorkTwice,
    /// A route whose family requires both endpoint pools, where the schema holds no pool at an endpoint or no root
    /// tissue site for a body energy store.
    RouteEndpoint {
        law: LawName,
        site: Option<SiteId>,
        space: Space,
        species: Species,
    },
    /// A site where a reaction stands without the energy pool its energy goes to.
    ReactionEndpoint {
        law: LawName,
        site: SiteId,
        space: Space,
    },
    /// A part the reaction joins whose conserved quantities miss a combination its columns leave unchanged, which the
    /// certificate could then not name.
    UnnamedConservedQuantity { law: LawName },
}

/// Why one attempt cannot stand. A smaller retry of the same base can still succeed. A row or source id
/// names the law through `CompiledBody`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumericalRefusal {
    /// The scheme's error estimate exceeds one on this row.
    Accuracy { row: RowId },
    /// The core's iteration stopped short of its own convergence.
    IterationLimit,
    /// A trial left a set, or an operator's domain, that the source names.
    TrialDomain { source: SourceId },
    /// A stage equation is unmet on this row.
    StageResidual { row: RowId },
    /// A conserved sum or a cumulative exchange left the finite range, so the ledger cannot hold the step.
    LedgerOverflow,
    /// A stage stands past an armed guard that the step's end does not, so a shorter step must look again.
    GuardInside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineFaultKind {
    /// A refusal whose retry would pass the floor or the retry budget.
    NoAdmissibleStep,
    /// Something bound to one attempt, layout or base reached another: a core bug no smaller step fixes.
    BindingMismatch,
    /// The stages are not the declared scheme's on this body.
    MethodMismatch,
}

/// The run stops here for diagnosis. It never writes death (rule 7), and no conversion to `Demise` exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineFault {
    pub(crate) kind: EngineFaultKind,
    pub(crate) at: SimTime,
    pub(crate) attempted_ns: u64,
    pub(crate) last_refusal: Option<NumericalRefusal>,
}
impl EngineFault {
    pub fn kind(&self) -> EngineFaultKind {
        self.kind
    }
    /// The instant the attempt started from.
    pub fn at(&self) -> SimTime {
        self.at
    }
    pub fn attempted_ns(&self) -> u64 {
        self.attempted_ns
    }
    /// The refusal that ended a `NoAdmissibleStep`.
    pub fn last_refusal(&self) -> Option<NumericalRefusal> {
        self.last_refusal
    }
}

/// A retryable attempt that leaves state, ledger, pending events and stream positions unchanged (I4).
/// Only `StepTicket::refuse` makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
    pub(crate) reason: NumericalRefusal,
    pub(crate) ticket: Digest,
    pub(crate) base: Digest,
    pub(crate) at: SimTime,
    pub(crate) attempted_ns: u64,
    pub(crate) retry_ns: u64,
    pub(crate) attempt: u32,
    pub(crate) fence: SimTime,
}
impl Refused {
    pub fn reason(&self) -> NumericalRefusal {
        self.reason
    }
    pub fn ticket(&self) -> Digest {
        self.ticket
    }
    pub fn at(&self) -> SimTime {
        self.at
    }
    pub fn attempted_ns(&self) -> u64 {
        self.attempted_ns
    }
    pub fn retry_ns(&self) -> u64 {
        self.retry_ns
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrialFailure {
    Refused(Refused),
    EngineFault(EngineFault),
}
impl From<EngineFault> for TrialFailure {
    fn from(fault: EngineFault) -> Self {
        Self::EngineFault(fault)
    }
}

pub struct Demise {
    _rhythm: ArrestRhythm,
    _injury: IrreversibleInjury,
}
pub enum ArrestRhythm {
    VentricularFibrillation,
    PulselessVentricularTachycardia,
    PulselessElectricalActivity,
    Asystole,
}
pub struct IrreversibleInjury {
    _accepted_revision: u64,
}
