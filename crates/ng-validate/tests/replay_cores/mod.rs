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

fn explicit(
    p: &CoupledProblem<'_>,
    t: &StepTicket,
    counters: Vec<u64>,
) -> Result<StepProposal, TrialFailure> {
    let (mut ws, time) = (p.workspace(), t.at(0)?);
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
        counters,
    );
    Ok(p.propose(t, q.finish()?, &ws, h))
}

macro_rules! inner_res_solve {
    () => {
        fn resolution(&self) -> DeclaredResolution {
            self.inner.resolution()
        }
        fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
            self.inner.solve(p, t)
        }
    };
}

pub struct KeepsACache {
    pub interval_ns: u64,
    pub steps: Cell<u64>,
}
impl CoupledSolver for KeepsACache {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"keeps a count")
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        let steps = self.steps.get();
        self.steps.set(steps + 1);
        self.interval_ns / (1 + steps % 3)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        explicit(p, t, Vec::new())
    }
}

pub struct CountsInACell {
    pub interval_ns: u64,
    pub steps: Cell<u64>,
}
impl CoupledSolver for CountsInACell {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"counts in a cell")
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.steps.set(self.steps.get() + 1);
        explicit(p, t, vec![self.steps.get()])
    }
}

pub struct KeepsACount {
    pub interval_ns: u64,
}
impl CoupledSolver for KeepsACount {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"keeps a count")
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.interval_ns / (1 + acc.method_history().counters().first().copied().unwrap_or(0) % 3)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let steps = p
            .accepted()
            .method_history()
            .counters()
            .first()
            .copied()
            .unwrap_or(0);
        explicit(p, t, vec![steps + 1])
    }
}

pub struct ClipsAt {
    pub inner: ReferenceIntegrator,
    pub outputs: Vec<SimTime>,
}
impl CoupledSolver for ClipsAt {
    inner_res_solve!();
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        let (own, head) = (self.inner.next_step(accepted), accepted.time());
        let next = self.outputs.iter().find(|output| **output > head);
        next.map_or(own, |output| own.min(output.nanoseconds() - head.nanoseconds()))
    }
}

pub struct ScriptedClock {
    pub readings: Vec<u64>,
    pub next: Cell<usize>,
    pub last: Cell<u64>,
}
impl ScriptedClock {
    pub fn new(readings: Vec<u64>) -> Self {
        Self {
            readings,
            next: Cell::new(0),
            last: Cell::new(0),
        }
    }
}
impl WallClock for ScriptedClock {
    fn elapsed_ns(&self) -> Option<u64> {
        let r = *self.readings.get(self.next.get())?;
        self.next.set(self.next.get() + 1);
        self.last.set(r);
        Some(r)
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

pub struct ReadsTheHostClock {
    pub inner: ReferenceIntegrator,
    pub clock: &'static ScriptedClock,
}
impl CoupledSolver for ReadsTheHostClock {
    inner_res_solve!();
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted) + self.clock.last.get() % 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub interval: Interval,
    pub attempt: u32,
    pub digest: Digest,
}

pub struct ReadsPastTheBreakpoint {
    pub inner: ReferenceIntegrator,
    pub span_ns: u64,
    pub refuses_over_ns: u64,
    pub seen: &'static RefCell<Vec<Seen>>,
}
impl CoupledSolver for ReadsPastTheBreakpoint {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.span_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.seen.borrow_mut().push(Seen {
            interval: t.interval(),
            attempt: t.attempt(),
            digest: t.digest(),
        });
        if t.length_ns() > self.refuses_over_ns {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(p, t)
    }
}

pub struct ActsOnACut {
    pub span_ns: u64,
    pub read: Cell<Option<u64>>,
}
impl CoupledSolver for ActsOnACut {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"acts on a cut")
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        let read = accepted.method_history().counters().first().copied();
        let left = read.map(|r| r.saturating_sub(accepted.time().nanoseconds()));
        left.filter(|left| *left > 1)
            .map_or(self.span_ns, |left| left / 2)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.attempt() == 0 && t.length_ns() < self.span_ns && self.read.get().is_none() {
            self.read.set(Some(t.interval().end().nanoseconds()));
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        let kept = p.accepted().method_history().counters().to_vec();
        explicit(p, t, self.read.get().map_or(kept, |r| vec![r]))
    }
}

pub struct RefusesOne {
    pub inner: ReferenceIntegrator,
    pub interval: Interval,
    pub later_ns: u64,
    pub seen: &'static RefCell<Vec<Seen>>,
}
impl CoupledSolver for RefusesOne {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        if acc.time() == SimTime::from_ns(0) {
            self.inner.next_step(acc)
        } else {
            self.later_ns
        }
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.seen.borrow_mut().push(Seen {
            interval: t.interval(),
            attempt: t.attempt(),
            digest: t.digest(),
        });
        if t.interval() == self.interval {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(p, t)
    }
}

pub struct KeepsTheDigest {
    pub interval_ns: u64,
}
impl CoupledSolver for KeepsTheDigest {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"keeps the digest")
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.interval_ns + acc.method_history().counters().first().copied().unwrap_or(0) % 1_000
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let d = t.digest();
        explicit(
            p,
            t,
            vec![u64::from_be_bytes(*d.as_bytes().first_chunk().unwrap())],
        )
    }
}

pub struct ShowsAt {
    pub inner: ReferenceIntegrator,
    pub at: SimTime,
    pub primed: Cell<bool>,
}
impl CoupledSolver for ShowsAt {
    inner_res_solve!();
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        let head = acc.time();
        if head < self.at {
            self.primed.set(true);
        }
        let own = self.inner.next_step(acc);
        if head == self.at && !self.primed.get() {
            own / 2
        } else {
            own
        }
    }
}

pub struct RefusesByHash {
    pub inner: ReferenceIntegrator,
    pub salt: u64,
}
impl CoupledSolver for RefusesByHash {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(acc)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut b = self.salt.to_be_bytes().to_vec();
        b.extend_from_slice(&t.interval().start().nanoseconds().to_be_bytes());
        b.extend_from_slice(&t.interval().end().nanoseconds().to_be_bytes());
        if Digest::of_canonical(&b).as_bytes()[0].is_multiple_of(3) {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.inner.solve(p, t)
    }
}

pub struct RestartsAfterAJump {
    pub inner: ReferenceIntegrator,
    pub last: Cell<Option<SimTime>>,
    pub restarted: Cell<bool>,
}
impl CoupledSolver for RestartsAfterAJump {
    inner_res_solve!();
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        let head = acc.time();
        let jumped = self
            .last
            .replace(Some(head))
            .map_or(head.nanoseconds() > 0, |l| head <= l);
        self.restarted.set(self.restarted.get() || jumped);
        let own = self.inner.next_step(acc);
        if self.restarted.get() { own / 2 } else { own }
    }
}

pub struct RefreshesASixth {
    pub inner: ReferenceIntegrator,
    pub calls: Cell<u64>,
}
impl CoupledSolver for RefreshesASixth {
    inner_res_solve!();
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        let (calls, own) = (
            self.calls.replace(self.calls.get() + 1),
            self.inner.next_step(acc),
        );
        if calls % 6 == 5 && acc.time().nanoseconds() % (6 * own) != 5 * own {
            own / 2
        } else {
            own
        }
    }
}

pub struct MarksItsFirstSteps {
    pub marker: u64,
}
impl CoupledSolver for MarksItsFirstSteps {
    fn resolution(&self) -> DeclaredResolution {
        explicit_resolution(b"marks its first steps")
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        1_000 * MILLISECOND
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        explicit(
            p,
            t,
            vec![if t.interval().end().nanoseconds() <= 2_000 * MILLISECOND {
                self.marker
            } else {
                0
            }],
        )
    }
}
