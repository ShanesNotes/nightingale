use super::body_certificate;
use crate::run::accept;
use crate::{
    AfterFailure, Certificate, CertificateFailure, KeepsNothing, ReplayStore, RollingConfig, RollingError,
    RollingStatus, RollingStore, SavedCheckpoint, ScheduledInput, SlidingWindows, StoreListing, run_rolling,
};
use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use ng_contract::{
    AcceptedStateView, AdmissionError, BoundaryEvent, CompiledBody, CoupledProblem, CoupledSolver,
    DeclaredResolution, Digest, Measure, RowId, RowKind, RunIdentity, SimTime, StepProposal, StepTicket,
    TrialFailure,
};
use ng_record::{AuthorizedInput, Checkpoint, CheckpointError, FaultReport, Running, Session};

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const WINDOW: NonZeroU64 = NonZeroU64::MIN.saturating_add(10 * SECOND - 1);

/// One minute of a minute trace: its start and each traced row's mean over it.
#[derive(Clone, Debug)]
pub struct Minute {
    start: SimTime,
    means: Vec<(RowKind, f64)>,
}
impl Minute {
    pub fn start(&self) -> SimTime {
        self.start
    }
    /// The row's mean over this minute in the dimension `U` its value carries, or `None` for a row the trace does
    /// not hold.
    pub fn mean<U>(&self, row: RowKind) -> Option<Measure<U>> {
        let (_, mean) = self.means.iter().find(|(kind, _)| *kind == row)?;
        Measure::new(*mean).ok()
    }
}

/// One mean per whole minute of each row a run names, from the run's first head: each accepted step's value at its
/// end is held over its length, and a step that crosses a minute's end is split there. It is folded from each
/// accepted head as the run steps, so it is never rebuilt from history.
#[derive(Clone, Debug)]
pub struct MinuteTrace {
    rows: Vec<(RowKind, RowId)>,
    start: Option<SimTime>,
    last: Option<SimTime>,
    sums: Vec<f64>,
    minutes: Vec<Minute>,
}
impl MinuteTrace {
    pub fn new(body: &CompiledBody, rows: &[RowKind]) -> Result<Self, DayRunError> {
        let bound = |&kind: &RowKind| {
            let found = body.rows().iter().find(|row| row.kind() == kind);
            found
                .map(|row| (kind, row.id()))
                .ok_or(DayRunError::MissingRow(kind))
        };
        Ok(Self {
            rows: rows.iter().map(bound).collect::<Result<_, _>>()?,
            start: None,
            last: None,
            sums: vec![0.0; rows.len()],
            minutes: Vec::new(),
        })
    }
    /// Folds one accepted head: the run's first, then each one after the step that made it.
    pub fn see(&mut self, head: AcceptedStateView<'_>) {
        let time = head.time().nanoseconds();
        let values: Vec<f64> = (self.rows.iter())
            .map(|&(_, row)| f64::from_bits(head.value(row).bits()[0]))
            .collect();
        let start = *self.start.get_or_insert(head.time());
        let mut from = self.last.map_or(time, SimTime::nanoseconds);
        while from < time {
            let edge = start.nanoseconds() + (self.minutes.len() as u64 + 1) * MINUTE;
            let to = time.min(edge);
            for (sum, value) in self.sums.iter_mut().zip(&values) {
                *sum += value * (to - from) as f64;
            }
            if to == edge {
                let means = (self.rows.iter().zip(&mut self.sums))
                    .map(|(&(kind, _), sum)| (kind, core::mem::take(sum) / MINUTE as f64))
                    .collect();
                self.minutes.push(Minute {
                    start: SimTime::from_ns(edge - MINUTE),
                    means,
                });
            }
            from = to;
        }
        self.last = Some(head.time());
    }
    /// Each whole minute the trace has folded, oldest first.
    pub fn minutes(&self) -> &[Minute] {
        &self.minutes
    }
}

/// What a body's day run takes besides the body, its core and the store: the admitted start, the day's events, its
/// end and the rows it traces.
pub struct DayRunSpec<'a> {
    pub start: &'a Checkpoint,
    pub identity: &'a RunIdentity,
    pub events: Vec<BoundaryEvent>,
    pub end: SimTime,
    pub rows: Vec<RowKind>,
}

/// Where a day run stopped: the certificate's first failure as the fold found it, the head it stopped at, and the
/// store's listing there, whose flight recorder runs from the checkpoint before the failing window to that head.
pub struct DayStop {
    pub failure: CertificateFailure,
    pub head: SavedCheckpoint,
    pub listing: StoreListing,
}

pub enum DayEnd {
    /// Reached the end certifying, with the fold's certificate at the end.
    Completed(Result<Certificate, CertificateFailure>),
    /// Stopped at the certificate's first failure, then carried on to the end with no link kept.
    Stopped(DayStop),
}

/// What a body's day run hands back: how it ended, the head it reached and that head's seal, the steps it accepted
/// and the attempts refused over both parts, and its minute trace.
pub struct DayRun {
    pub ended: DayEnd,
    pub reached: SimTime,
    pub seal: Digest,
    pub accepted: u64,
    pub refused: u64,
    pub minutes: MinuteTrace,
}

#[derive(Debug)]
pub enum DayRunError {
    /// A row the trace names that this body lacks.
    MissingRow(RowKind),
    /// The body's certificate refused this run's length or its body.
    Policy(AdmissionError),
    Checkpoint(CheckpointError),
    Rolling(RollingError),
    Faulted(FaultReport),
}

/// The caller's core as it is, which also folds each accepted head it is asked to step from into the trace and
/// counts the refusals of each base by its tickets.
struct Tracing<'c> {
    core: &'c dyn CoupledSolver,
    trace: RefCell<MinuteTrace>,
    refusals: Cell<u32>,
    refused: Cell<u64>,
}
impl Tracing<'_> {
    fn see(&self, head: AcceptedStateView<'_>) {
        self.trace.borrow_mut().see(head);
        let base = u64::from(self.refusals.take());
        self.refused.set(self.refused.get() + base);
    }
}
impl CoupledSolver for Tracing<'_> {
    fn resolution(&self) -> DeclaredResolution {
        self.core.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.see(accepted);
        self.core.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.refusals.set(ticket.attempt());
        self.core.solve(problem, ticket)
    }
}

fn carried<'m>(mut session: Session<'m, Running>, end: SimTime) -> Result<Session<'m, Running>, DayRunError> {
    while session.record().accepted().time() < end {
        session = match accept(session) {
            Ok((next, _)) => next,
            Err(mut faulted) => {
                return Err(faulted
                    .export()
                    .map_or_else(DayRunError::Checkpoint, DayRunError::Faulted));
            }
        };
    }
    Ok(session)
}

/// The body's day run. It resumes the admitted start on `store`, schedules every event at the start's revision, so
/// a stop leaves none unsent, and certifies with `run_rolling` under the body's certificate over ten-second windows
/// to `end`, stopping at the fold's first failure. A stopped run is carried on from its head through a store that
/// reads `store` and keeps no link, so `store` holds after it what it held at the stop. The minute trace folds every
/// accepted head of both parts.
pub fn body_day_run(
    body: &CompiledBody,
    core: &dyn CoupledSolver,
    store: &RollingStore,
    spec: DayRunSpec<'_>,
) -> Result<DayRun, DayRunError> {
    let DayRunSpec {
        start,
        identity,
        events,
        end,
        rows,
    } = spec;
    let tracing = Tracing {
        core,
        trace: RefCell::new(MinuteTrace::new(body, &rows)?),
        refusals: Cell::new(0),
        refused: Cell::new(0),
    };
    let session = Session::resume(start, identity, body, &tracing, store).map_err(DayRunError::Checkpoint)?;
    let (from, revision) = (session.record().accepted().time(), session.record().revision());
    let length = end.nanoseconds().saturating_sub(from.nanoseconds());
    let windows = SlidingWindows::new(WINDOW, length);
    let policy = windows.and_then(|windows| body_certificate(body, windows));
    let policy = policy.map_err(DayRunError::Policy)?;
    let command = Digest::of_canonical(b"the body's day");
    let late_inputs = (events.into_iter())
        .map(|event| ScheduledInput {
            at_revision: revision,
            input: AuthorizedInput::from_command_receipt(command, event),
        })
        .collect();
    let config = RollingConfig {
        late_inputs,
        after_failure: AfterFailure::Stop,
        ..RollingConfig::default()
    };
    let out = run_rolling(session, end, &policy, store, config).map_err(DayRunError::Rolling)?;
    let nothing = KeepsNothing;
    let replay = ReplayStore::from_rolling(store, &nothing);
    let (ended, last) = match out.status {
        RollingStatus::Completed(session) => (DayEnd::Completed(out.certificate), session),
        RollingStatus::Faulted(report) => return Err(DayRunError::Faulted(report)),
        RollingStatus::Stopped { head, .. } => {
            let Err(failure) = out.certificate else {
                unreachable!("a stop hands back the fold's failure")
            };
            let resumed = Session::resume(&head.checkpoint, identity, body, &tracing, &replay);
            let session = carried(resumed.map_err(DayRunError::Checkpoint)?, end)?;
            let stop = DayStop {
                failure,
                head,
                listing: out.listing,
            };
            (DayEnd::Stopped(stop), session)
        }
    };
    let record = last.record();
    tracing.see(record.accepted());
    let (reached, seal, accepted) = (
        record.accepted().time(),
        record.seal().digest(),
        record.revision() - revision,
    );
    drop(last);
    Ok(DayRun {
        ended,
        reached,
        seal,
        accepted,
        refused: tracing.refused.get(),
        minutes: tracing.trace.into_inner(),
    })
}
