use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::{ClockSource, ReferenceIntegrator, WallClock};

const MILLISECOND: u64 = 1_000_000;

fn explicit_resolution(tag: &[u8]) -> DeclaredResolution {
    let m = |v| Measure::<Dimensionless>::new(v).unwrap();
    DeclaredResolution::new(
        Digest::of_canonical(tag),
        NonZeroU64::new(MILLISECOND).unwrap(),
        12,
        ArithmeticProfile::contract_v1(),
        StageScheme::forward_euler(),
        ErrorScales::uniform(m(1.0), m(1e-5)).unwrap(),
    )
}

fn euler(
    p: &CoupledProblem<'_>,
    t: &StepTicket,
    mut ws: SolveWorkspace,
) -> Result<StepProposal, TrialFailure> {
    let time = t.at(0)?;
    let rates: Vec<f64> = p
        .evaluate(&ws.point(time))?
        .residuals()
        .iter()
        .map(|r| -r)
        .collect();
    ws.derivative_mut().copy_from_slice(&rates);
    let stage = p.evaluate(&ws.point(time))?;
    let mut q = p.quadrature(t);
    q.add(&stage, Ratio::ONE)?;
    let h = MethodHistory::new(
        p.accepted().method_history().schema(),
        t.interval().start(),
        Vec::new(),
    );
    Ok(p.propose(t, q.finish()?, &ws, h))
}

fn dice_of(d: Digest) -> f64 {
    f64::from(d.as_bytes()[0]) / 255.0 - 0.5
}

macro_rules! delegate_inner {
    () => {
        fn resolution(&self) -> DeclaredResolution {
            self.inner.resolution()
        }
        fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
            self.inner.next_step(accepted)
        }
    };
}

macro_rules! explicit_head {
    ($tag:expr) => {
        fn resolution(&self) -> DeclaredResolution {
            explicit_resolution($tag)
        }
        fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
            self.interval_ns
        }
    };
}

pub struct DrawsPerStep {
    pub interval_ns: u64,
    pub tone: usize,
    pub reach: f64,
}
impl CoupledSolver for DrawsPerStep {
    explicit_head!(b"draws per step");
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut workspace = problem.workspace();
        workspace.unknowns_mut()[self.tone] += self.reach * dice_of(ticket.digest());
        euler(problem, ticket, workspace)
    }
}

pub struct JittersItsSpan {
    pub inner: ReferenceIntegrator,
    pub spread_ns: u64,
}
impl CoupledSolver for JittersItsSpan {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        let d = Digest::of_canonical(&acc.time().nanoseconds().to_be_bytes());
        self.inner.next_step(acc) + u64::from_be_bytes(*d.as_bytes().first_chunk().unwrap()) % self.spread_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

pub struct DrawsPerEvaluation {
    pub interval_ns: u64,
    pub tone: usize,
    pub reach: f64,
    pub solves: Cell<u64>,
}
impl CoupledSolver for DrawsPerEvaluation {
    explicit_head!(b"draws per evaluation");
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.solves.set(self.solves.get() + 1);
        let d = Digest::of_canonical(&self.solves.get().to_be_bytes());
        let mut ws = problem.workspace();
        ws.unknowns_mut()[self.tone] += self.reach * dice_of(d);
        euler(problem, ticket, ws)
    }
}

pub struct DelaysEveryEvent {
    pub interval_ns: u64,
    pub tone: usize,
    pub by: f64,
    pub from: SimTime,
}
impl CoupledSolver for DelaysEveryEvent {
    explicit_head!(b"delays every event");
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut workspace = problem.workspace();
        if ticket.interval().start() >= self.from {
            workspace.unknowns_mut()[self.tone] -= self.by;
        }
        euler(problem, ticket, workspace)
    }
}

pub struct RefusesEveryLanding {
    pub inner: ReferenceIntegrator,
    pub interval_ns: u64,
}
impl CoupledSolver for RefusesEveryLanding {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if ticket.length_ns() < self.interval_ns {
            return Err(ticket.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(problem, ticket)
    }
}

pub struct RefusesByHash {
    pub inner: ReferenceIntegrator,
    pub salt: u64,
}
impl CoupledSolver for RefusesByHash {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut b = self.salt.to_be_bytes().to_vec();
        b.extend_from_slice(&t.interval().start().nanoseconds().to_be_bytes());
        b.extend_from_slice(&t.interval().end().nanoseconds().to_be_bytes());
        if t.length_ns() >= 2 * MILLISECOND && Digest::of_canonical(&b).as_bytes()[0].is_multiple_of(7) {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(p, t)
    }
}

pub struct TracesItsTickets {
    pub inner: RefusesByHash,
    pub trace: RefCell<Vec<(u64, u64, u32)>>,
}
impl CoupledSolver for TracesItsTickets {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        if acc.time().nanoseconds() < 10_000_000_000 {
            1_000_000_000
        } else {
            64_000_000_000
        }
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.trace
            .borrow_mut()
            .push((t.interval().start().nanoseconds(), t.length_ns(), t.attempt()));
        self.inner.solve(p, t)
    }
}

pub struct RefusesItsFirstTrial {
    pub inner: ReferenceIntegrator,
    pub interval_ns: u64,
    pub seen: Cell<Option<u64>>,
}
impl CoupledSolver for RefusesItsFirstTrial {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.attempt() == 0 && t.length_ns() < self.interval_ns && self.seen.get().is_none() {
            self.seen.set(Some(t.length_ns()));
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(p, t)
    }
}

pub struct KeepsItsHistoryAcrossAFiring {
    pub interval_ns: u64,
}
impl CoupledSolver for KeepsItsHistoryAcrossAFiring {
    explicit_head!(b"keeps its history across a firing");
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (mut ws, time) = (problem.workspace(), ticket.at(0)?);
        let rates: Vec<f64> = problem
            .evaluate(&ws.point(time))?
            .residuals()
            .iter()
            .map(|r| -r)
            .collect();
        ws.derivative_mut().copy_from_slice(&rates);
        let stg = problem.evaluate(&ws.point(time))?;
        let mut q = problem.quadrature(ticket);
        q.add(&stg, Ratio::ONE)?;
        let kept = problem.accepted().method_history().clone();
        Ok(problem.propose(ticket, q.finish()?, &ws, kept))
    }
}

pub struct CountsEvaluations {
    pub inner: ReferenceIntegrator,
    pub evaluations: Cell<u64>,
}
impl CoupledSolver for CountsEvaluations {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        p.evaluate(&p.workspace().point(t.at(0)?))?;
        self.evaluations.set(self.evaluations.get() + 1);
        self.inner.solve(p, t)
    }
}

pub struct VerifiesDry {
    pub inner: ReferenceIntegrator,
    pub checked: Cell<u64>,
}
impl CoupledSolver for VerifiesDry {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        assert!(self.inner.solve(p, t)?.verify(p)?.into_parts().fired.is_empty());
        self.checked.set(self.checked.get() + 1);
        self.inner.solve(p, t)
    }
}

pub struct LosesItsWayIfResumedAt {
    pub inner: ReferenceIntegrator,
    pub head: SimTime,
    pub first: Cell<bool>,
}
impl CoupledSolver for LosesItsWayIfResumedAt {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if self.first.replace(false) && p.accepted().time() == self.head {
            return Err(t.mismatch().into());
        }
        self.inner.solve(p, t)
    }
}

pub struct DifferencesItsJacobian {
    pub inner: ReferenceIntegrator,
    pub compared: Cell<u64>,
}
impl CoupledSolver for DifferencesItsJacobian {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        const W: f64 = 1e-6;
        let (time, mut ws) = (t.at(0)?, p.workspace());
        let lin = p.linearize(&ws.point(time), t.shift(t.length_ns())?)?;
        let (shift, vw) = (1e9 / t.length_ns() as f64, lin.view());
        let base = p.evaluate(&ws.point(time))?.residuals().to_vec();
        for col in 0..base.len() {
            let held = ws.unknowns_mut()[col];
            let w = W * (1.0 + held.abs());
            ws.unknowns_mut()[col] = held + w;
            let moved = p.evaluate(&ws.point(time))?.residuals().to_vec();
            ws.unknowns_mut()[col] = held;
            for row in 0..base.len() {
                let entry = (vw.row_offsets()[row]..vw.row_offsets()[row + 1])
                    .find(|&e| vw.columns()[e].index() == col);
                let slope = entry.map_or(0.0, |e| vw.values()[e]) - if row == col { shift } else { 0.0 };
                assert!((slope - (moved[row] - base[row]) / w).abs() <= W * (1.0 + slope.abs()));
            }
        }
        self.compared.set(self.compared.get() + 1);
        self.inner.solve(p, t)
    }
}

pub struct ReadingClock {
    pub readings: Vec<u64>,
    pub next: Cell<usize>,
}
impl WallClock for ReadingClock {
    fn elapsed_ns(&self) -> Option<u64> {
        let r = *self.readings.get(self.next.get())?;
        self.next.set(self.next.get() + 1);
        Some(r)
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}
