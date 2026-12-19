use crate::conservation::AdmissionTotal;
use crate::elimination::{Elimination, EliminationMetrics, Factors};
use crate::evaluate::Tape;
use crate::identity::{Canonical, Seal};
use crate::law::{Op, Validity};
use crate::problem::Jacobian;
use crate::sources::{RefusalSource, refusal_sources};
use crate::{
    AdmissibleSet, CanonicalUnit, Class, ConservedBasis, Crossing, Digest, Lasting, LawName, Network,
    ParameterKey, Predicate, RateClass, Schema, SiteId, Space, Species,
};
use core::num::NonZeroU32;

macro_rules! index {
    ($($(#[$doc:meta])* $name:ident),*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub struct $name {
            index: usize,
        }
        impl $name {
            pub(crate) fn at(index: usize) -> Self {
                Self { index }
            }
            pub fn index(self) -> usize {
                self.index
            }
        }
        impl Seal for $name {
            fn seal(&self, out: &mut Canonical) {
                let Self { index } = self;
                index.seal(out);
            }
        }
    )*};
}
index!(
    RowId,
    /// An unknown: row `i`'s own coordinate has index `i`.
    UnknownId,
    ColumnId,
    ProgramId,
    ParameterId,
    /// One rhythm of a compiled body, numbered in its phase's row order.
    RhythmId
);

/// The checked, immutable result of compiling the anatomy and every fragment. Its arrays are in
/// canonical order, so neither the order fragments arrive in nor the order of declarations reaches
/// them or the model hash.
pub struct CompiledBody {
    hash: ModelHash,
    pub(crate) layout: Layout,
    elimination: Elimination,
    pub(crate) sources: Vec<RefusalSource>,
    pub(crate) tape: Tape,
    totals: Vec<AdmissionTotal>,
    lasting: Vec<Lasting>,
}
pub(crate) struct Layout {
    pub(crate) schema: Schema,
    pub(crate) rows: Vec<Row>,
    pub(crate) columns: Vec<Column>,
    pub(crate) programs: Vec<Program>,
    pub(crate) instances: Vec<Instance>,
    pub(crate) parameters: Vec<ParameterSlot>,
    pub(crate) sparsity: Sparsity,
    pub(crate) judged: Vec<u32>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) modes: Vec<ModeLayout>,
    pub(crate) guards: Vec<GuardLayout>,
    pub(crate) latched: Vec<RowId>,
    pub(crate) setters: Vec<Setter>,
    pub(crate) streams: Vec<StreamLayout>,
    pub(crate) forcings: Vec<ForcingLayout>,
    pub(crate) hazards: Vec<HazardLayout>,
    pub(crate) rhythms: Vec<RowId>,
    pub(crate) basis: ConservedBasis,
}
impl CompiledBody {
    pub(crate) fn seal(layout: Layout, elimination: Elimination, totals: Vec<AdmissionTotal>) -> Self {
        let mut out = Canonical::new("ng-contract model 2");
        layout.seal(&mut out);
        let mut lasting: Vec<Lasting> = (layout.instances.iter())
            .flat_map(|instance| &instance.inputs)
            .chain(layout.setters.iter().flat_map(|setter| &setter.inputs))
            .chain(layout.guards.iter().flat_map(|guard| &guard.inputs))
            .filter_map(|input| match *input {
                Bound::Lasting(input) => Some(input),
                _ => None,
            })
            .collect();
        lasting.sort_unstable();
        lasting.dedup();
        Self {
            hash: ModelHash { digest: out.digest() },
            sources: refusal_sources(&layout),
            tape: Tape::of(&layout),
            layout,
            elimination,
            totals,
            lasting,
        }
    }
    pub(crate) fn lasting_reads(&self) -> &[Lasting] {
        &self.lasting
    }
    pub fn model_hash(&self) -> ModelHash {
        self.hash
    }
    /// Amounts first, in registry order, then memory rows, then the rows of algebraic slots and last the rows a
    /// definition serves, each by law name and then place.
    pub fn rows(&self) -> &[Row] {
        &self.layout.rows
    }
    /// One per instance of each transfer and per species a fluid route carries. A law's own columns come first, in
    /// law-name order and then site or edge key order; the columns of routes whose rate is a flow row, and of drains,
    /// follow.
    pub fn columns(&self) -> &[Column] {
        &self.layout.columns
    }
    pub fn programs(&self) -> &[Program] {
        &self.layout.programs
    }
    pub fn instances(&self) -> &[Instance] {
        &self.layout.instances
    }
    /// Memory whose value a continuous stage must copy bit for bit from its accepted head.
    pub fn latched_rows(&self) -> &[RowId] {
        &self.layout.latched
    }
    /// The destination row of each firing kernel, in the order used by firing receipts.
    pub fn latch_targets(&self) -> impl ExactSizeIterator<Item = RowId> + '_ {
        self.layout.setters.iter().map(|set| set.row)
    }
    pub fn parameters(&self) -> &[ParameterSlot] {
        &self.layout.parameters
    }
    pub fn sparsity(&self) -> &Sparsity {
        &self.layout.sparsity
    }
    /// In dependency order: a block comes after every block it depends on.
    pub fn blocks(&self) -> &[Block] {
        &self.layout.blocks
    }
    pub fn conserved_basis(&self) -> &ConservedBasis {
        &self.layout.basis
    }
    pub(crate) fn admission_totals(&self) -> &[AdmissionTotal] {
        &self.totals
    }
    pub fn hazards(&self) -> impl Iterator<Item = LawName> + '_ {
        (self.layout.hazards.iter()).map(|hazard| self.layout.streams[hazard.stream].name)
    }
    /// Each rhythm with its phase, in `RhythmId` order.
    pub fn rhythms(&self) -> impl ExactSizeIterator<Item = (RhythmId, Slot)> + '_ {
        (self.layout.rhythms.iter().enumerate()).map(|(at, row)| {
            let RowKind::Memory(phase) = self.layout.rows[row.index()].kind else {
                unreachable!("a rhythm's phase is a memory")
            };
            (RhythmId::at(at), phase)
        })
    }
    pub fn rhythm(&self, phase: Slot) -> Option<RhythmId> {
        self.rhythms()
            .find_map(|(rhythm, slot)| (slot == phase).then_some(rhythm))
    }
    /// One Jacobian of this body factored over its elimination, or the row whose pivot it cannot take. A pivot never
    /// moves, so a core that meets one solves `Jacobian::view` its own way.
    pub fn factor(&self, jacobian: &Jacobian) -> Result<Factors<'_>, usize> {
        self.elimination.factor(&jacobian.values)
    }
    /// Stored pattern and operation counts of this body's compiled elimination plan.
    pub fn elimination_metrics(&self) -> EliminationMetrics {
        self.elimination.metrics()
    }
    /// Re-plans elimination with `extra` structural `(row, unknown)` reads added to this body's sparsity, keeping the
    /// same pivots. Returns `None` if any id is out of bounds.
    pub fn elimination_metrics_with_reads(&self, extra: &[(RowId, UnknownId)]) -> Option<EliminationMetrics> {
        let sparsity = &self.layout.sparsity;
        let size = sparsity.offsets.len() - 1;
        if extra
            .iter()
            .any(|&(row, unknown)| row.index() >= size || unknown.index() >= size)
        {
            return None;
        }
        let mut offsets = Vec::with_capacity(size + 1);
        let mut unknowns = Vec::with_capacity(sparsity.unknowns.len() + extra.len());
        let mut line = Vec::new();
        offsets.push(0);
        for row in 0..size {
            line.clear();
            line.extend_from_slice(&sparsity.unknowns[sparsity.offsets[row]..sparsity.offsets[row + 1]]);
            for &(r, u) in extra {
                if r.index() == row {
                    line.push(u);
                }
            }
            line.sort_unstable_by_key(|u| u.index());
            line.dedup_by_key(|u| u.index());
            unknowns.extend_from_slice(&line);
            offsets.push(unknowns.len());
        }
        Some(Elimination::plan(&offsets, &unknowns, &self.pivots()).metrics())
    }
    /// The row each unknown's pivot takes in `factor`: its own, or across a closed row and the store that holds it.
    pub(crate) fn pivots(&self) -> Vec<RowId> {
        self.elimination.solved_by()
    }
    pub(crate) fn specialized_masks(&self) -> impl Iterator<Item = (&[u32], &[u32])> + '_ {
        self.elimination.specialized_masks()
    }
    /// The cards held, in card order.
    pub fn held(&self) -> impl Iterator<Item = &'static str> + '_ {
        (self.layout.basis.coverage().declarations().iter()).map(|held| held.card)
    }
    /// The row whose value and size a row's residual is judged at: its own, or the store a closed row holds.
    pub(crate) fn judged_at(&self, row: usize) -> usize {
        self.layout.judged[row] as usize
    }
    /// The longest step this body's laws tolerate: the tightest class of any block a law moves and of any guard, which
    /// a longer step could cross and leave behind. `attempt` caps a ticket here, as a running delivery's end caps one, so
    /// no step runs past a law's interval. A held pool's block limits nothing. A core reads it, so it need not commit to
    /// a span the record will cap.
    pub fn longest_step_ns(&self) -> u64 {
        let blocks = self.layout.blocks.iter().map(|block| block.rate);
        let guards = self.layout.guards.iter().map(|guard| guard.code.rate);
        (blocks.chain(guards))
            .map(|rate| rate.maximum_ns())
            .min()
            .unwrap_or(u64::MAX)
    }
}
impl Layout {
    pub(crate) fn is_latched(&self, row: RowId) -> bool {
        self.latched.binary_search(&row).is_ok()
    }
    pub(crate) fn codes(&self) -> impl Clone + Iterator<Item = (LawName, &Code)> {
        let programs = self.programs.iter().map(|p| (p.law, &p.code));
        programs.chain(self.setters.iter().map(|s| (s.slot(&self.rows).law, &s.code)))
    }
    /// One firing, in stable order: each crossed guard armed before the firing and still armed on what those before it
    /// left moves its mode, so of two guards on one variable the first wins, and a guard a firing arms waits for the
    /// next step wherever it is held. The run and the ring both fire here.
    pub(crate) fn fire(&self, modes: &mut [usize], crossed: &[bool]) -> Vec<&GuardLayout> {
        let fired = self.fired(modes, crossed);
        fired.into_iter().map(|at| &self.guards[at]).collect()
    }
    pub(crate) fn fired(&self, modes: &mut [usize], crossed: &[bool]) -> Vec<usize> {
        let before = modes.to_vec();
        let mut fired = Vec::new();
        for (at, (guard, &crossed)) in self.guards.iter().zip(crossed).enumerate() {
            if crossed && guard.armed(&before) && guard.armed(modes) {
                modes[guard.variable] = guard.enters;
                fired.push(at);
            }
        }
        fired
    }
    pub(crate) fn rhythm_of(&self, row: RowId) -> Option<RhythmId> {
        self.rhythms.binary_search(&row).ok().map(RhythmId::at)
    }
}
impl Seal for Layout {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            schema,
            rows,
            columns,
            programs,
            instances,
            parameters,
            sparsity,
            judged,
            blocks,
            modes,
            guards,
            latched,
            setters,
            streams,
            forcings,
            hazards,
            rhythms,
            basis,
        } = self;
        schema.seal(out);
        rows.seal(out);
        columns.seal(out);
        programs.seal(out);
        instances.seal(out);
        parameters.seal(out);
        sparsity.seal(out);
        out.length(judged.len());
        for &store in judged {
            out.number(u64::from(store));
        }
        blocks.seal(out);
        modes.seal(out);
        guards.seal(out);
        if !latched.is_empty() {
            out.number(u64::MAX);
            latched.seal(out);
            setters.seal(out);
        }
        streams.seal(out);
        forcings.seal(out);
        hazards.seal(out);
        // Absent, no byte, so a body that declares no rhythm keeps its hash; before the basis, whose held cards end
        // the stream.
        if !rhythms.is_empty() {
            out.number(u64::MAX);
            rhythms.seal(out);
        }
        basis.seal(out);
    }
}

/// The hash of the compiled body, anatomy included. Parameter values are not in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelHash {
    digest: Digest,
}
impl ModelHash {
    pub fn digest(&self) -> Digest {
        self.digest
    }
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub(crate) unknown: UnknownId,
    pub(crate) kind: RowKind,
    pub(crate) admissible: AdmissibleSet,
    pub(crate) dimension: String,
}
impl Row {
    pub fn id(&self) -> RowId {
        RowId::at(self.unknown.index())
    }
    pub fn unknown(&self) -> UnknownId {
        self.unknown
    }
    pub fn kind(&self) -> RowKind {
        self.kind
    }
    pub fn admissible(&self) -> AdmissibleSet {
        self.admissible
    }
    pub(crate) fn unit(&self) -> Option<CanonicalUnit> {
        CanonicalUnit::for_dimension(&self.dimension)
    }
}
impl Seal for Row {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            unknown,
            kind,
            admissible,
            dimension,
        } = self;
        unknown.seal(out);
        kind.seal(out);
        out.number(*admissible as u64);
        dimension.seal(out);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowKind {
    Amount {
        site: SiteId,
        space: Space,
        species: Species,
    },
    Memory(Slot),
    Algebraic(Slot),
}
/// A law's row or mode variable and the place it stands: the body, a site or an edge, so one name serves all three.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Slot {
    pub law: LawName,
    pub at: Context,
}
impl From<LawName> for Slot {
    fn from(law: LawName) -> Self {
        Self {
            law,
            at: Context::Body,
        }
    }
}
impl Slot {
    pub fn digest(&self) -> Digest {
        let mut out = Canonical::new("slot");
        self.seal(&mut out);
        out.digest()
    }
}
impl Seal for Slot {
    fn seal(&self, out: &mut Canonical) {
        let Self { law, at } = self;
        law.seal(out);
        at.seal(out);
    }
}
impl Seal for RowKind {
    fn seal(&self, out: &mut Canonical) {
        match self {
            RowKind::Amount { site, space, species } => {
                out.number(0);
                site.seal(out);
                out.number(*space as u64);
                out.number(*species as u64);
            }
            RowKind::Memory(slot) => {
                out.number(1);
                slot.seal(out);
            }
            RowKind::Algebraic(slot) => {
                out.number(2);
                slot.seal(out);
            }
        }
    }
}

/// One instance of a transfer: the amounts it moves, each with its signed coefficient. Its rate comes
/// from whichever law on its route holds in the current mode.
#[derive(Debug, PartialEq)]
pub struct Column {
    pub(crate) terms: Vec<(RowId, i64)>,
    pub(crate) origin: LawName,
    pub(crate) context: Context,
    pub(crate) receipt: Option<Receipt>,
    pub(crate) reference_count: NonZeroU32,
}
impl Column {
    /// In row order. A transfer whose two ends are one pool has none.
    pub fn terms(&self) -> &[(RowId, i64)] {
        &self.terms
    }
    /// The law name of the route family or boundary, shared by every instance of the route.
    pub fn origin(&self) -> LawName {
        self.origin
    }
    pub fn context(&self) -> Context {
        self.context
    }
    /// The exterior end of a transfer across the boundary; `None` for a transfer inside the body.
    pub fn receipt(&self) -> Option<Receipt> {
        self.receipt
    }
    pub(crate) fn turnovers(&self, value: f64) -> f64 {
        value / f64::from(self.reference_count.get())
    }
}
impl Seal for Column {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            terms,
            origin,
            context,
            receipt,
            reference_count,
        } = self;
        terms.seal(out);
        origin.seal(out);
        context.seal(out);
        receipt.seal(out);
        if *reference_count != NonZeroU32::MIN {
            out.number(u64::MAX);
            out.number(u64::from(reference_count.get()));
        }
    }
}
/// The receipt pool outside the body that takes what a boundary transfer moves, so the transfer still
/// has two ends and no amount row goes negative for the exterior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub(crate) boundary: &'static str,
    pub(crate) coefficient: i64,
}
impl Receipt {
    pub fn boundary(&self) -> &'static str {
        self.boundary
    }
    /// Its signed coefficient, the opposite of the body end's.
    pub fn coefficient(&self) -> i64 {
        self.coefficient
    }
}
impl Seal for Receipt {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            boundary,
            coefficient,
        } = self;
        boundary.seal(out);
        coefficient.seal(out);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Context {
    Body,
    Site(SiteId),
    Edge { from: SiteId, to: SiteId },
}
impl Seal for Context {
    fn seal(&self, out: &mut Canonical) {
        match self {
            Context::Body => out.number(0),
            Context::Site(site) => {
                out.number(1);
                site.seal(out);
            }
            Context::Edge { from, to } => {
                out.number(2);
                from.seal(out);
                to.seal(out);
            }
        }
    }
}

/// One compiled kernel. A site or edge law is one program however many sites or edges it applies at.
#[derive(Debug, PartialEq)]
pub struct Program {
    pub(crate) id: ProgramId,
    pub(crate) law: LawName,
    pub(crate) code: Code,
}
impl Program {
    pub fn id(&self) -> ProgramId {
        self.id
    }
}
impl Seal for Program {
    fn seal(&self, out: &mut Canonical) {
        let Self { id, law, code } = self;
        id.seal(out);
        law.seal(out);
        code.seal(out);
    }
}
#[derive(Debug, PartialEq)]
pub(crate) struct Code {
    pub(crate) ops: Vec<Op>,
    pub(crate) dimension: String,
    pub(crate) predicate: Predicate,
    pub(crate) rate: RateClass,
    pub(crate) validity: Vec<Validity>,
    pub(crate) defines: bool,
    pub(crate) origins: Vec<(usize, LawName)>,
    pub(crate) judged: Vec<(usize, LawName, Validity)>,
}
impl Code {
    pub(crate) fn origin(&self, op: usize) -> Option<LawName> {
        let found = self.origins.binary_search_by_key(&op, |&(at, _)| at);
        found.ok().map(|at| self.origins[at].1)
    }
}
impl Seal for Code {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            ops,
            dimension,
            predicate,
            rate,
            validity,
            defines,
            origins,
            judged,
        } = self;
        ops.seal(out);
        dimension.seal(out);
        predicate.seal(out);
        rate.seal(out);
        validity.seal(out);
        out.number(u64::from(*defines));
        if !origins.is_empty() {
            out.number(u64::MAX);
            out.length(origins.len());
            for (at, law) in origins {
                out.number(*at as u64);
                law.seal(out);
            }
        }
        if !judged.is_empty() {
            out.number(u64::MAX - 1);
            out.length(judged.len());
            for &(op, law, range) in judged {
                out.number(op as u64);
                law.seal(out);
                range.seal(out);
            }
        }
    }
}

/// What a program instance defines: a memory or algebraic row, or a transfer's column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Row(RowId),
    Column(ColumnId),
}
impl Seal for Target {
    fn seal(&self, out: &mut Canonical) {
        match self {
            Target::Row(row) => {
                out.number(0);
                row.seal(out);
            }
            Target::Column(column) => {
                out.number(1);
                column.seal(out);
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Instance {
    pub(crate) program: ProgramId,
    pub(crate) context: Context,
    pub(crate) target: Target,
    pub(crate) parameters: Vec<ParameterId>,
    pub(crate) inputs: Vec<Bound>,
    pub(crate) mode: Option<(usize, usize)>,
    pub(crate) rectified: bool,
}
impl Instance {
    pub fn program(&self) -> ProgramId {
        self.program
    }
    pub fn context(&self) -> Context {
        self.context
    }
    pub fn target(&self) -> Target {
        self.target
    }
    /// The parameter slots the program reads here, each once, in the order the program first reads them.
    pub fn parameters(&self) -> &[ParameterId] {
        &self.parameters
    }
    pub(crate) fn holds(&self, modes: &[usize]) -> bool {
        self.mode.is_none_or(|(variable, value)| modes[variable] == value)
    }
}
impl Seal for Instance {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            program,
            context,
            target,
            parameters,
            inputs,
            mode,
            rectified,
        } = self;
        program.seal(out);
        context.seal(out);
        target.seal(out);
        parameters.seal(out);
        inputs.seal(out);
        mode.seal(out);
        out.number(u64::from(*rectified));
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Parameter(ParameterId),
    Unknown(UnknownId),
    Boundary(&'static str),
    Draw(usize),
    Forcing(usize),
    Gauge,
    Height(u64),
    Lasting(Lasting),
}
impl Bound {
    pub(crate) fn unknown(&self) -> Option<UnknownId> {
        match *self {
            Bound::Unknown(unknown) => Some(unknown),
            Bound::Parameter(_)
            | Bound::Boundary(_)
            | Bound::Draw(_)
            | Bound::Forcing(_)
            | Bound::Gauge
            | Bound::Height(_)
            | Bound::Lasting(_) => None,
        }
    }
}
impl Seal for Bound {
    fn seal(&self, out: &mut Canonical) {
        match self {
            Bound::Parameter(parameter) => {
                out.number(0);
                parameter.seal(out);
            }
            Bound::Unknown(unknown) => {
                out.number(1);
                unknown.seal(out);
            }
            Bound::Boundary(boundary) => {
                out.number(2);
                boundary.seal(out);
            }
            Bound::Draw(stream) => {
                out.number(3);
                stream.seal(out);
            }
            Bound::Forcing(forcing) => {
                out.number(4);
                forcing.seal(out);
            }
            Bound::Gauge => out.number(5),
            Bound::Height(axial) => {
                out.number(6);
                out.number(*axial);
            }
            Bound::Lasting(input) => {
                out.number(7);
                input.seal(out);
            }
        }
    }
}

/// Where a parameter's value binds: the body, one site, one edge, or as a default, a site class or a
/// network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Binding {
    Body,
    Site(SiteId),
    Edge { from: SiteId, to: SiteId },
    Class(Class),
    Network(Network),
}
impl Seal for Binding {
    fn seal(&self, out: &mut Canonical) {
        match self {
            Binding::Body => out.number(0),
            Binding::Site(site) => {
                out.number(1);
                site.seal(out);
            }
            Binding::Edge { from, to } => {
                out.number(2);
                from.seal(out);
                to.seal(out);
            }
            Binding::Class(class) => {
                out.number(3);
                out.number(*class as u64);
            }
            Binding::Network(network) => {
                out.number(4);
                out.number(*network as u64);
            }
        }
    }
}
/// A parameter's slot in the layout. Its value binds later and stays out of the model hash.
#[derive(Debug, PartialEq)]
pub struct ParameterSlot {
    pub(crate) key: ParameterKey,
    pub(crate) binding: Binding,
    pub(crate) default: Option<Binding>,
    pub(crate) admissible: AdmissibleSet,
    pub(crate) dimension: String,
}
impl ParameterSlot {
    pub fn key(&self) -> ParameterKey {
        self.key
    }
    pub fn binding(&self) -> Binding {
        self.binding
    }
    /// Where the value binds when the packet gives none for `binding`; a whole-body parameter has none.
    pub fn default_binding(&self) -> Option<Binding> {
        self.default
    }
    pub fn admissible(&self) -> AdmissibleSet {
        self.admissible
    }
}
impl Seal for ParameterSlot {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            key,
            binding,
            default,
            admissible,
            dimension,
        } = self;
        key.key().seal(out);
        binding.seal(out);
        default.seal(out);
        out.number(*admissible as u64);
        dimension.seal(out);
    }
}

/// The structural sparsity in compressed rows: row `r` reads the unknowns
/// `unknowns()[row_offsets()[r]..row_offsets()[r + 1]]`.
#[derive(Debug, PartialEq)]
pub struct Sparsity {
    pub(crate) offsets: Vec<usize>,
    pub(crate) unknowns: Vec<UnknownId>,
}
impl Sparsity {
    pub fn row_offsets(&self) -> &[usize] {
        &self.offsets
    }
    pub fn unknowns(&self) -> &[UnknownId] {
        &self.unknowns
    }
}
impl Seal for Sparsity {
    fn seal(&self, out: &mut Canonical) {
        let Self { offsets, unknowns } = self;
        offsets.seal(out);
        unknowns.seal(out);
    }
}

/// A strongly connected part of the matched equation graph, with the most restrictive rate class of
/// the laws in it. A held pool's block has no law, so its class limits nothing. Structure only, never
/// permission to lag a dependency.
#[derive(Debug, PartialEq)]
pub struct Block {
    pub(crate) rows: Vec<RowId>,
    pub(crate) unknowns: Vec<UnknownId>,
    pub(crate) rate: RateClass,
}
impl Block {
    pub fn rows(&self) -> &[RowId] {
        &self.rows
    }
    pub fn unknowns(&self) -> &[UnknownId] {
        &self.unknowns
    }
    pub fn rate_class(&self) -> RateClass {
        self.rate
    }
}
impl Seal for Block {
    fn seal(&self, out: &mut Canonical) {
        let Self { rows, unknowns, rate } = self;
        rows.seal(out);
        unknowns.seal(out);
        rate.seal(out);
    }
}

pub(crate) struct ModeLayout {
    pub(crate) variable: Slot,
    pub(crate) values: Vec<&'static str>,
}
impl Seal for ModeLayout {
    fn seal(&self, out: &mut Canonical) {
        let Self { variable, values } = self;
        variable.seal(out);
        out.length(values.len());
        for value in values {
            value.seal(out);
        }
    }
}
pub(crate) struct GuardLayout {
    pub(crate) sets: Vec<usize>,
    pub(crate) variable: usize,
    pub(crate) leaves: usize,
    pub(crate) enters: usize,
    pub(crate) crossing: Crossing,
    pub(crate) code: Code,
    pub(crate) inputs: Vec<Bound>,
    pub(crate) resets: Option<RowId>,
}
impl GuardLayout {
    pub(crate) fn armed(&self, modes: &[usize]) -> bool {
        modes[self.variable] == self.leaves
    }
}
impl Seal for GuardLayout {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            variable,
            leaves,
            enters,
            crossing,
            sets,
            code,
            inputs,
            resets,
        } = self;
        variable.seal(out);
        leaves.seal(out);
        enters.seal(out);
        crossing.seal(out);
        code.seal(out);
        inputs.seal(out);
        resets.seal(out);
        if !sets.is_empty() {
            out.number(u64::MAX);
            sets.seal(out);
        }
    }
}

/// A key's word derives from the name, so the name is what the model hash covers.
pub(crate) struct StreamLayout {
    pub(crate) name: LawName,
    pub(crate) key: u64,
}
impl Seal for StreamLayout {
    fn seal(&self, out: &mut Canonical) {
        let Self { name, key: _ } = self;
        name.seal(out);
    }
}
pub(crate) struct ForcingLayout {
    pub(crate) name: LawName,
    pub(crate) key: u64,
    pub(crate) period: ParameterId,
    pub(crate) amplitude: ParameterId,
}
impl Seal for ForcingLayout {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            name,
            key: _,
            period,
            amplitude,
        } = self;
        name.seal(out);
        period.seal(out);
        amplitude.seal(out);
    }
}
pub(crate) struct Setter {
    pub(crate) row: RowId,
    pub(crate) code: Code,
    pub(crate) inputs: Vec<Bound>,
}
impl Setter {
    pub(crate) fn slot(&self, rows: &[Row]) -> Slot {
        let RowKind::Memory(slot) = rows[self.row.index()].kind else {
            unreachable!()
        };
        slot
    }
}
impl Seal for Setter {
    fn seal(&self, out: &mut Canonical) {
        let Self { row, code, inputs } = self;
        row.seal(out);
        code.seal(out);
        inputs.seal(out);
    }
}
pub(crate) struct HazardLayout {
    pub(crate) sets: Vec<usize>,
    pub(crate) integral: RowId,
    pub(crate) stream: usize,
    pub(crate) variable: usize,
    pub(crate) leaves: usize,
    pub(crate) enters: usize,
}
impl HazardLayout {
    pub(crate) fn armed(&self, modes: &[usize]) -> bool {
        modes[self.variable] == self.leaves
    }
}
impl Seal for HazardLayout {
    fn seal(&self, out: &mut Canonical) {
        let Self {
            integral,
            sets,
            stream,
            variable,
            leaves,
            enters,
        } = self;
        if !sets.is_empty() {
            out.number(u64::MAX);
            sets.seal(out);
        }
        integral.seal(out);
        stream.seal(out);
        variable.seal(out);
        leaves.seal(out);
        enters.seal(out);
    }
}

#[cfg(test)]
mod tests {
    use super::{Column, Context, RowId};
    use crate::identity::{Canonical, Seal};
    use crate::*;
    use core::num::NonZeroU32;

    fn there_and_back() -> CompiledBody {
        let origin = || {
            Position::new(
                Measure::new(0.0).expect("finite"),
                Measure::new(0.0).expect("finite"),
                Measure::new(0.0).expect("finite"),
            )
        };
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", origin());
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
            let (mut ns, _) = body.nervous()?.parts();
            let x = ns.state::<Dimensionless>("x", Admissible::finite());
            let speed =
                ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("speed"), Admissible::positive());
            let rate = ns.kernel(|mut k| {
                let (zero, current, speed) = (k.zero(), k.state(&x), k.parameter(&speed));
                let rate = k.relax(zero, current, speed);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&x, rate);
            let [a, b] = ns.modes("switch", ["a", "b"]);
            for (from, to) in [(&a, &b), (&b, &a)] {
                let gap = ns.kernel(|mut k| {
                    let value = k.state(&x);
                    k.finish(value, from.only(), class)
                });
                ns.event(Guard::new(gap, Crossing::Rising, from.to(to)?));
            }
            body.add(ns.finish());
            body.compile()
        })
        .expect("compiled")
    }

    #[test]
    fn a_firing_moves_the_same_guards_whatever_order_they_are_held_in() {
        let mut body = there_and_back();
        let mut read = Vec::new();
        for _ in 0..2 {
            let mut modes = vec![0];
            let fired = body.layout.fired(&mut modes, &[true, true]);
            let guards = &body.layout.guards;
            let moved: Vec<(usize, usize)> = (fired.iter())
                .map(|&at| (guards[at].leaves, guards[at].enters))
                .collect();
            read.push((modes, moved));
            body.layout.guards.reverse();
        }
        assert_eq!(read[0], (vec![1], vec![(0, 1)]), "held first, only a to b fires");
        assert_eq!(read[1], read[0], "held last, the same");
    }

    fn column(reference_count: NonZeroU32) -> Column {
        Column {
            terms: vec![(RowId::at(0), -2), (RowId::at(1), 1)],
            origin: LawName {
                owner: "MT",
                local: "reaction",
            },
            context: Context::Body,
            receipt: None,
            reference_count,
        }
    }

    fn sealed(column: &Column) -> Vec<u8> {
        let mut out = Canonical::new("column");
        column.seal(&mut out);
        out.into_bytes()
    }

    #[test]
    fn a_count_above_one_moves_the_seal_and_a_count_of_one_seals_only_the_other_fields() {
        let once = column(NonZeroU32::MIN);
        let twice = column(NonZeroU32::new(2).expect("above zero"));
        assert_ne!(sealed(&once), sealed(&twice));
        let mut fields = Canonical::new("column");
        once.terms.seal(&mut fields);
        once.origin.seal(&mut fields);
        once.context.seal(&mut fields);
        once.receipt.seal(&mut fields);
        assert_eq!(sealed(&once), fields.into_bytes());
        for count in [2, 3] {
            let counted = column(NonZeroU32::new(count).expect("above zero"));
            let mut fields = Canonical::new("column");
            counted.terms.seal(&mut fields);
            counted.origin.seal(&mut fields);
            counted.context.seal(&mut fields);
            counted.receipt.seal(&mut fields);
            fields.number(u64::MAX);
            fields.number(u64::from(count));
            assert_eq!(sealed(&counted), fields.into_bytes(), "count {count}");
        }
    }
}
