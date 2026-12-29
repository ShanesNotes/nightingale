//! Synthetic fixtures, the slice's composition root and held stand-ins, the admission solve, the reference
//! integrator, the accuracy gate, the certificate, the replay gates, the arena run, the split gate, the day checks, and
//! the arena that scores a core.
//!
//! # Type rules
//!
//! The certificate cannot pair one record's amounts with another's exchanges: a record lends no separate
//! histories, only one view.
//! ```compile_fail,E0599
//! use ng_record::PatientRecord;
//! use ng_validate::*;
//! fn cross(first: &PatientRecord, second: &PatientRecord, policy: &CertificatePolicy)
//!     -> Result<Certificate, CertificateFailure> {
//!     certify(first.inventory_history(), second.ledger(), policy)
//! }
//! ```
//! ```
//! use ng_record::{Running, Session};
//! use ng_validate::*;
//! fn one(session: &Session<'_, Running>, policy: &CertificatePolicy)
//!     -> Result<Certificate, CertificateFailure> {
//!     certify(&session.conservation(), policy)
//! }
//! ```
//! A live fold reads one session through its bound feed and takes no raw segment from a caller.
//! ```compile_fail,E0599
//! use ng_record::HistorySegment;
//! use ng_validate::CertificateFold;
//! fn injected(fold: &mut CertificateFold<'_, '_>, segment: HistorySegment) {
//!     fold.push(segment);
//! }
//! ```
//! ```
//! use ng_record::{ConservationRefusal, Running, Session};
//! use ng_validate::{CertificateFold, CertificatePolicy};
//! fn folded<'m, 'p>(session: &Session<'m, Running>, policy: &'p CertificatePolicy)
//!     -> Result<CertificateFold<'m, 'p>, ng_validate::CertificateFailure> {
//!     CertificateFold::open(session, policy)
//! }
//! fn stepped<'m>(fold: &mut CertificateFold<'m, '_>, session: &Session<'m, Running>)
//!     -> Result<(), ConservationRefusal> {
//!     fold.advance(session)
//! }
//! ```
//! Charge's drift holds to its closure bound, so a policy cannot give charge a drift bound of its own.
//! ```compile_fail,E0277
//! use ng_contract::*;
//! use ng_validate::QuantityPolicy;
//! fn bounded(quantity: QuantityId, floor: Measure<Charge>, relative: Measure<Dimensionless>, drift: Measure<Charge>)
//!     -> Result<QuantityPolicy, AdmissionError> {
//!     QuantityPolicy::new(quantity, floor, relative, drift)
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::QuantityPolicy;
//! fn held(quantity: QuantityId, floor: Measure<Charge>, relative: Measure<Dimensionless>)
//!     -> Result<QuantityPolicy, AdmissionError> {
//!     QuantityPolicy::charge(quantity, floor, relative)
//! }
//! ```
//! A window between edges allows a rate times its own length, so an edge rate is a rate and not an amount.
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn amount(quantity: QuantityId, amount: Measure<Water>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, amount, None)
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn rate(quantity: QuantityId, rate: Measure<Rate<Water>>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, rate, None)
//! }
//! ```
//! The rate before the settling time is in the settled rate's units.
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn mixed(quantity: QuantityId, settled: Measure<Rate<Water>>, settling: Measure<Rate<Sodium>>)
//!     -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, settled, Some(settling))
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn settling(quantity: QuantityId, settled: Measure<Rate<Water>>, settling: Measure<Rate<Water>>)
//!     -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, settled, Some(settling))
//! }
//! ```
//! An element's rate is its atoms a second, not its carrier's molecules.
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn molecules(quantity: QuantityId, rate: Measure<Rate<Oxygen>>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::element(quantity, rate, None)
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn atoms(quantity: QuantityId, rate: Measure<Rate<Atoms>>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::element(quantity, rate, None)
//! }
//! ```
//! Charge holds to its closure bound, so it has no rate between edges.
//! ```compile_fail,E0277
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn charge(quantity: QuantityId, rate: Measure<Rate<Charge>>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, rate, None)
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::EdgeRate;
//! fn sodium(quantity: QuantityId, rate: Measure<Rate<Sodium>>) -> Result<EdgeRate, AdmissionError> {
//!     EdgeRate::new(quantity, rate, None)
//! }
//! ```
//! A policy names a rhythm's clock by its phase's slot, as a paced cycle does, so one policy serves every model of
//! its basis; a window has a length.
//! ```compile_fail,E0308
//! use ng_contract::RhythmId;
//! use ng_validate::EdgeWindows;
//! use core::num::NonZeroU64;
//! fn by_body(rhythm: RhythmId, length: NonZeroU64) -> EdgeWindows { EdgeWindows::new(rhythm, 0, length, 0) }
//! ```
//! ```compile_fail,E0308
//! use ng_contract::Slot;
//! use ng_validate::EdgeWindows;
//! fn empty(clock: Slot) -> EdgeWindows { EdgeWindows::new(clock, 0, 0, 0) }
//! ```
//! ```
//! use ng_contract::Slot;
//! use ng_validate::EdgeWindows;
//! use core::num::NonZeroU64;
//! fn named(clock: Slot, length: NonZeroU64) -> EdgeWindows { EdgeWindows::new(clock, 0, length, 0) }
//! ```
//! What the windows between edges found comes only from `certify`.
//! ```compile_fail,E0451
//! use ng_contract::{Interval, SimTime};
//! use ng_validate::{EdgeWindows, RhythmResult};
//! fn forged(windows: EdgeWindows, widest: Interval) -> RhythmResult {
//!     RhythmResult { windows, judged: 0, results: Vec::new(), widest, last_close: None::<SimTime> }
//! }
//! ```
//! ```
//! use ng_validate::{Certificate, RhythmResult};
//! fn found(certificate: &Certificate) -> Option<&RhythmResult> { certificate.rhythm() }
//! ```
//! A pace is when a host calls `step`, and `step` takes nothing, so a caller's stop cannot cut a step.
//! ```compile_fail,E0061
//! use ng_contract::SimTime;
//! use ng_record::*;
//! fn clipped<'m>(session: Session<'m, Running>, stop: SimTime) -> Step<'m> { session.step(stop) }
//! ```
//! ```
//! use ng_contract::SimTime;
//! use ng_record::*;
//! use ng_validate::*;
//! fn paced<'m>(session: Session<'m, Running>, stop: SimTime)
//!     -> Result<Session<'m, Running>, Session<'m, Faulted>> {
//!     run_until(session, stop)
//! }
//! ```
//! Admission here takes only a synthetic fixture, so a run it admits is nonclinical by type.
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_record::{HistoryStore, Running, Session};
//! use ng_validate::*;
//! fn clinical<'m>(body: &'m CompiledBody, packet: ParameterPacket<Reviewed>, port: BoundaryPort,
//!     core: &'m dyn CoupledSolver, store: &'m dyn HistoryStore)
//!     -> Result<Session<'m, Running>, InitializationFailure> {
//!     admit_fixture(body, packet, port, core, store)
//! }
//! ```
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn clinical<'m>(body: &'m CompiledBody, packet: ParameterPacket<Reviewed>, port: BoundaryPort,
//!     core: &'m dyn CoupledSolver, lens: &ObservationLens, store: &'m dyn HistoryStore)
//!     -> Result<Admitted<'m>, InitializationFailure> {
//!     admit_solved(body, packet, port, core, lens, store)
//! }
//! ```
//! Solver contract: “The numbers are synthetic by type: the validation crate accepts only a fixture packet.”
//! ```compile_fail,E0603
//! use ng_contract::*;
//! use ng_record::{HistoryStore, Session};
//! use ng_validate::*;
//! fn clinical<'m>(body: &'m CompiledBody, packet: ParameterPacket<Reviewed>, port: BoundaryPort,
//!     core: &'m dyn CoupledSolver, lens: &ObservationLens, store: &'m dyn HistoryStore)
//!     -> Result<Admitted<'m>, InitializationFailure> {
//!     let at = SimTime::from_ns(0);
//!     let request = InitializationRequest::at(at).reading(lens);
//!     let system = body.initialization(body.bind(packet)?, port, request)?;
//!     let solved = ng_validate::initialize(&system, body);
//!     let history = MethodHistory::new(core.resolution().policy(), at, Vec::new());
//!     let start = system.admit(solved, history)?;
//!     let provenance = start.provenance().clone();
//!     let identity = RunIdentity::new(body.model_hash(), start.packet_hash(), arena_seed(), core.resolution());
//!     let session = Session::admit(body, core, start, identity, store)?;
//!     Ok(Admitted { session, provenance })
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn synthetic<'m>(body: &'m CompiledBody, packet: ParameterPacket<SyntheticFixture>, port: BoundaryPort,
//!     core: &'m dyn CoupledSolver, lens: &ObservationLens, store: &'m dyn HistoryStore)
//!     -> Result<Admitted<'m>, InitializationFailure> {
//!     admit_solved(body, packet, port, core, lens, store)
//! }
//! ```
//! The arena takes only a synthetic fixture, so a run it times is nonclinical by type.
//! ```compile_fail,E0308
//! use core::num::NonZeroU32;
//! use ng_contract::*;
//! use ng_validate::*;
//! fn clinical(window: Interval, packet: ParameterPacket<Reviewed>, lens: ObservationLens, boundary: BoundaryPort,
//!     seed: Seed, repeats: NonZeroU32) -> ArenaSpec {
//!     ArenaSpec { window, packet, lens, boundary, seed, repeats }
//! }
//! ```
//! ```
//! use core::num::NonZeroU32;
//! use ng_contract::*;
//! use ng_validate::*;
//! fn synthetic(window: Interval, packet: ParameterPacket<SyntheticFixture>, lens: ObservationLens,
//!     boundary: BoundaryPort, seed: Seed, repeats: NonZeroU32) -> ArenaSpec {
//!     ArenaSpec { window, packet, lens, boundary, seed, repeats }
//! }
//! ```
//! No throughput number enters the certificate: the run's evidence stands beside the record.
//! ```compile_fail,E0308
//! use ng_validate::*;
//! fn timed(run: ArenaRun<'_>, policy: &CertificatePolicy) -> Result<Certificate, CertificateFailure> {
//!     certify(&run.into_evidence(), policy)
//! }
//! ```
//! ```
//! use ng_validate::*;
//! fn conserved(run: &ArenaRun<'_>, policy: &CertificatePolicy) -> Result<Certificate, CertificateFailure> {
//!     certify(&run.session().conservation(), policy)
//! }
//! ```
//! Evidence comes only from a gate that ran.
//! ```compile_fail,E0451
//! use ng_contract::Digest;
//! use ng_validate::*;
//! fn forged(run: Digest, pace: GateEvidence) -> ReplayEvidence {
//!     ReplayEvidence {
//!         run,
//!         pace: pace.clone(),
//!         resume: pace.clone(),
//!         late_admission: pace.clone(),
//!         rewind: pace.clone(),
//!         extra_evaluation: pace.clone(),
//!         step_policy: pace.clone(),
//!         non_perturbation: pace,
//!     }
//! }
//! ```
//! ```
//! use ng_validate::*;
//! fn ran(case: &TwoReservoirs, cores: &dyn CoreFactory, plan: &ReplayPlan<'_>)
//!     -> Result<ReplayEvidence, ReplayFailure> {
//!     replay_gates(case, cores, plan)
//! }
//! ```
//! Throughput evidence comes only from a run that the host's clock timed.
//! ```compile_fail,E0451
//! use core::num::NonZeroU64;
//! use ng_validate::*;
//! fn forged(clock: ClockSource, wall: NonZeroU64) -> ThroughputEvidence {
//!     ThroughputEvidence {
//!         clock,
//!         admission_wall_ns: 0,
//!         runs_wall_ns: vec![wall],
//!         simulated_ns: 1,
//!         accepted_steps: 1,
//!         waveform_samples: 1,
//!     }
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn timed<'m>(body: &'m CompiledBody, core: &'m dyn CoupledSolver, spec: ArenaSpec, clock: &dyn WallClock,
//!     store: &'m dyn HistoryStore) -> Result<ThroughputEvidence, ArenaFailure> {
//!     Ok(run(body, core, spec, clock, store)?.into_evidence().throughput().clone())
//! }
//! ```
//! A day report comes only from the runs its checks read.
//! ```compile_fail,E0451
//! use ng_contract::{Digest, SimTime};
//! use ng_validate::*;
//! fn forged(run: Digest, at: SimTime, checks: Vec<DayCheck>) -> DayReport {
//!     DayReport {
//!         run,
//!         seal: run,
//!         start: at,
//!         end: at,
//!         beats: 0,
//!         checks,
//!     }
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::*;
//! fn checked(body: &CompiledBody, core: &dyn CoupledSolver, spec: DaySpec) -> Result<DayReport, DayFailure> {
//!     day_checks(body, core, spec)
//! }
//! ```
//! A healthy-range report and a return report come only from the checks that read the run.
//! ```compile_fail,E0451
//! use ng_contract::Digest;
//! use ng_validate::*;
//! fn forged(run: Digest, results: Vec<RangeResult>, gaps: Vec<RangeGap>) -> RangeReport {
//!     RangeReport { run, seal: run, set: run, lens: run, day: run, results, gaps }
//! }
//! ```
//! ```compile_fail,E0451
//! use ng_contract::{Digest, PacketHash};
//! use ng_validate::*;
//! fn forged(run: Digest, packet: PacketHash, results: Vec<AnchorReturn>, gaps: Vec<ReturnGap>) -> ReturnReport {
//!     ReturnReport { run, seal: run, set: run, lens: run, packet, results, gaps }
//! }
//! ```
//! ```
//! use ng_validate::*;
//! fn read(checks: ReadingChecks<'_>) -> (RangeReport, ReturnReport) {
//!     checks.finish()
//! }
//! ```
//! A score comes only from `Arena::score`, so every part it holds came from a gate the arena ran.
//! ```compile_fail,E0451
//! use ng_contract::DeclaredResolution;
//! use ng_validate::*;
//! fn assembled(protocol: ArenaProtocol, second_policy: DeclaredResolution, evidence: RunEvidence,
//!     certificate: Certificate, accuracy: AccuracyEvidence, replay: ReplayEvidence, day: DayReport) -> ArenaScore {
//!     ArenaScore {
//!         protocol,
//!         second_policy,
//!         evidence: Ok(evidence),
//!         certificate: Ok(certificate),
//!         accuracy: Ok(accuracy),
//!         replay: Ok(replay),
//!         day: Ok(day),
//!     }
//! }
//! ```
//! ```
//! use ng_contract::CoupledSolver;
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn scored<C: CoupledSolver + 'static>(arena: &Arena, cores: impl Fn() -> C, second_policy: impl Fn() -> C,
//!     clock: &dyn WallClock, store: &dyn HistoryStore) -> Result<ArenaScore, ArenaFailure> {
//!     arena.score(cores, second_policy, clock, store)
//! }
//! ```
//! The second policy is the same core under another step policy, so a score cannot hold the step-policy evidence of
//! another core.
//! ```compile_fail,E0308
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn mixed(arena: &Arena, clock: &dyn WallClock, store: &dyn HistoryStore) -> Result<ArenaScore, ArenaFailure> {
//!     arena.score(|| ng_solver::Core::new(10_000_000), || ReferenceIntegrator::new(5_000_000), clock, store)
//! }
//! ```
//! ```
//! use ng_record::HistoryStore;
//! use ng_validate::*;
//! fn same(arena: &Arena, clock: &dyn WallClock, store: &dyn HistoryStore) -> Result<ArenaScore, ArenaFailure> {
//!     arena.score(|| ng_solver::Core::new(10_000_000), || ng_solver::Core::new(5_000_000), clock, store)
//! }
//! ```
//! A flight recorder's suffix certificate covers only a retained span and cannot produce a whole-run drift tally.
//! ```compile_fail,E0599
//! use ng_validate::*;
//! fn tally(suffix: &SuffixCertificate) -> DriftTally {
//!     suffix.drift_tally()
//! }
//! ```
//! ```
//! use ng_contract::Interval;
//! use ng_validate::*;
//! fn covered(suffix: &SuffixCertificate) -> Interval {
//!     suffix.span()
//! }
//! ```
//! A minute's mean comes back in the dimension of the `TracedRow` that reads it, and in no other.
//! ```compile_fail,E0308
//! use ng_contract::*;
//! use ng_validate::*;
//! fn water(minute: &Minute, row: &TracedRow<Temperature>) -> Option<Measure<Water>> {
//!     minute.mean(row)
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::*;
//! fn temperature(minute: &Minute, row: &TracedRow<Temperature>) -> Option<Measure<Temperature>> {
//!     minute.mean(row)
//! }
//! ```
//! A `TracedRow` comes only from `TracedRow::new`, which finds its row in the body in its dimension.
//! ```compile_fail,E0451
//! use core::marker::PhantomData;
//! use ng_contract::*;
//! use ng_validate::*;
//! fn forged(kind: RowKind) -> TracedRow<Temperature> {
//!     TracedRow { kind, dimension: PhantomData }
//! }
//! ```
//! ```
//! use ng_contract::*;
//! use ng_validate::*;
//! fn found(body: &CompiledBody, kind: RowKind) -> Result<TracedRow<Temperature>, DayRunError> {
//!     TracedRow::new(body, kind)
//! }
//! ```

extern crate alloc;

mod accuracy;
mod arena;
mod body;
mod burning;
mod certificate;
mod day;
mod fixture;
mod healthy;
mod initialize;
mod oscillation;
mod reference;
mod replay;
mod run;
mod score;
mod slice;
mod split;
mod trim;
mod window;

pub use accuracy::{
    AccuracyCase, AccuracyEvidence, AccuracyFailure, AccuracyPolicy, accuracy, observed_order,
};
pub use arena::{Arena, ArenaProtocol};
pub use body::{
    BodyBreath, BodyCase, DEFERRED_ABSORPTION, FluidRoute, HOLD_TABLE, Held, Hold, KEEP_BACKS, KeepBack,
    Release, WholeBody, body_anatomy, body_awake, body_breath, body_certificate, body_clock, body_lens,
    body_packet, body_packet_at_viscosity_exponent, body_packet_breath_at_rest,
    body_packet_for_thermostat_day, body_packet_with_hormones_and_pressure_held,
    body_packet_with_hormones_held_and_arterial_load, body_packet_with_steady_evaporation,
    body_packet_with_the_drive_scale_held, body_room, body_schema, body_standing_intake, body_start_guess,
    whole_body, whole_body_leaking, whole_body_losing_water,
};
pub use body::{
    DayEnd, DayRun, DayRunError, DayRunSpec, DayStop, Minute, MinuteTrace, TracedRow, body_day_run,
};
pub use burning::BurningBeds;
pub use certificate::{
    Certificate, CertificateCheck, CertificateFailure, CertificateFold, CertificatePolicy, DriftRecheck,
    DriftTally, EdgeRate, EdgeResult, EdgeWindows, ExpectedDrift, HeldSupport, QuantityPolicy,
    QuantityResult, RhythmResult, SlidingWindows, SuffixCertificate, certify, certify_flight_recorder,
};
pub use day::{
    DayCheck, DayFailure, DayPlan, DayQuantity, DayReport, DaySpec, Miss, Unavailable, Verdict, day_checks,
};
pub use fixture::{ChanceCase, Delivery, TwoReservoirs, admit_fixture, admit_seeded};
pub use healthy::{
    AnchorReturn, BareLens, CheckVerdict, DayActivities, RangeFailure, RangeGap, RangeReport, RangeResult,
    RangeStretch, ReadingCheckError, ReadingChecks, ReturnGap, ReturnReport,
};
pub use initialize::{Admitted, admission_tolerance, admit_at, admit_solved, solve_fixture};
pub use oscillation::Oscillation;
pub use reference::ReferenceIntegrator;
pub use replay::{
    ChancePlan, ClockSource, CoreFactory, GateEvidence, MemoryStore, ReplayCase, ReplayEvidence,
    ReplayFailure, ReplayGate, ReplayPlan, WallClock, replay_gate, replay_gates,
};
pub use run::{
    ArenaFailure, ArenaRun, ArenaSpec, NumericalHealth, RunEvidence, ThroughputEvidence, run, run_until,
};
pub use score::{ArenaScore, ScorePart};
pub use slice::{
    AssemblyCase, CaseAssembly, DriftTable, Slice, SliceCase, anchor_moment, arena_anatomy, arena_body,
    arena_certificate, arena_lens, arena_organs, arena_packet, arena_schema, arena_seed, certificate_with,
    hold_outside_slice,
};
pub use split::{SplitFailure, draw_split_trace, split_gate};
pub use trim::{
    AfterFailure, EventLog, FlightRecorderSpan, FlightRecorderTrigger, KeepsNothing, LinkBackend,
    LoggedEvent, MemoryLinks, Regenerated, RegenerationError, RegenerationFinding, RegenerationSource,
    ReplayStore, RollingConfig, RollingError, RollingOutcome, RollingStatus, RollingStore, SavedCheckpoint,
    ScheduledInput, StepTrace, StoreListing, WitnessEntry, regenerate, run_rolling, run_rolling_with_replay,
};
pub use window::{Compared, SliceWindow, WindowPolicy};

pub(crate) const HEART_PHASE: ng_contract::RowKind = ng_contract::RowKind::Memory(ng_contract::Slot {
    law: ng_contract::LawName {
        owner: "CV",
        local: "phase",
    },
    at: ng_contract::Context::Body,
});
