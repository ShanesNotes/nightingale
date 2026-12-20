use super::stages::{ForwardEuler, Heun, advance, euler_step, explicit_stage, heun_stages, implicit_stage};
use super::{fresh_history, resolution};
use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::ReferenceIntegrator;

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

macro_rules! heun_head {
    () => {
        fn resolution(&self) -> DeclaredResolution {
            Heun {
                interval_ns: self.interval_ns,
            }
            .resolution()
        }
        fn next_step(&self, _accepted: AcceptedStateView<'_>) -> u64 {
            self.interval_ns
        }
    };
}

pub struct OneSample {
    pub interval_ns: u64,
}
impl CoupledSolver for OneSample {
    heun_head!();
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (first, _, workspace) = heun_stages(problem, ticket)?;
        let mut quadrature = problem.quadrature(ticket);
        quadrature.add(&first, Ratio::ONE)?;
        Ok(problem.propose(
            ticket,
            quadrature.finish()?,
            &workspace,
            fresh_history(problem, ticket),
        ))
    }
}

pub struct MisplacedStage {
    pub interval_ns: u64,
}
impl CoupledSolver for MisplacedStage {
    heun_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (mut ws, first) = euler_step(p, t)?;
        advance(&mut ws, t);
        let second = explicit_stage(p, &mut ws, t.at(t.length_ns() / 2)?)?;
        let half = Ratio::new(1, 2).unwrap();
        let mut q = p.quadrature(t);
        q.add(&first, half)?;
        q.add(&second, half)?;
        Ok(p.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}

pub struct UnreachedStage {
    pub inner: ReferenceIntegrator,
}
impl CoupledSolver for UnreachedStage {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (len, half, mut ws) = (t.length_ns(), t.length_ns() / 2, p.workspace());
        let mut stg = |off| explicit_stage(p, &mut ws, t.at(off)?);
        let (whole, first, second) = (stg(len)?, stg(half)?, stg(len)?);
        let mut q = p.quadrature(t);
        q.add(&whole, Ratio::ZERO)?;
        q.add(&first, t.fraction(half))?;
        q.add(&second, t.fraction(len - half))?;
        Ok(p.propose(t, q.finish()?, &p.workspace(), fresh_history(p, t)))
    }
}

pub struct ShowsTheDoubledSet {
    pub inner: ReferenceIntegrator,
}
impl CoupledSolver for ShowsTheDoubledSet {
    fn resolution(&self) -> DeclaredResolution {
        resolution(StageScheme::backward_euler_halved(), b"shows the doubled set", 12)
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

pub struct AlwaysHalves {
    pub interval_ns: u64,
    pub scales: ErrorScales,
    pub floor_ns: NonZeroU64,
}
impl CoupledSolver for AlwaysHalves {
    fn resolution(&self) -> DeclaredResolution {
        DeclaredResolution::new(
            Digest::of_canonical(b"always halves"),
            self.floor_ns,
            12,
            ArithmeticProfile::contract_v1(),
            StageScheme::backward_euler_halved(),
            self.scales,
        )
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (len, half, mut ws) = (t.length_ns(), t.length_ns() / 2, p.workspace());
        let (early, late) = (
            implicit_stage(p, &mut ws, t, half, half)?,
            implicit_stage(p, &mut ws, t, len, len - half)?,
        );
        let mut q = p.quadrature(t);
        q.add(&early, t.fraction(half))?;
        q.add(&late, t.fraction(len - half))?;
        Ok(p.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}

pub struct WrongWeight {
    pub interval_ns: u64,
}
impl CoupledSolver for WrongWeight {
    heun_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (first, second, ws) = heun_stages(p, t)?;
        let mut q = p.quadrature(t);
        q.add(&first, Ratio::new(3, 4).unwrap())?;
        q.add(&second, Ratio::new(1, 4).unwrap())?;
        Ok(p.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}

pub struct UnevenWeights {
    pub interval_ns: u64,
}
impl CoupledSolver for UnevenWeights {
    fn resolution(&self) -> DeclaredResolution {
        resolution(StageScheme::forward_euler(), b"uneven weights", 12)
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stg) = euler_step(p, t)?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::new(1, 2).unwrap())?;
        Ok(p.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}

pub struct UnfitWeights {
    pub interval_ns: u64,
}
impl CoupledSolver for UnfitWeights {
    fn resolution(&self) -> DeclaredResolution {
        resolution(StageScheme::forward_euler(), b"unfit weights", 12)
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stg) = euler_step(p, t)?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::new(1, u64::MAX).unwrap())?;
        q.add(&stg, Ratio::new(1, u64::MAX - 1).unwrap())?;
        Ok(p.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}

pub struct OtherValues<'c> {
    pub body: &'c CompiledBody,
    pub values: &'c BoundParameters,
    pub identity: &'c RunIdentity,
    pub inner: ReferenceIntegrator,
}
impl CoupledSolver for OtherValues<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let sh = CoupledProblem::new(
            self.body,
            self.values,
            self.identity,
            p.accepted(),
            Digest::of_canonical(b"x"),
        );
        self.inner.solve(&sh, t)
    }
}

pub struct KeptHistory {
    pub inner: ForwardEuler,
    pub keeps_after: SimTime,
}
impl CoupledSolver for KeptHistory {
    delegate_inner!();
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stg) = euler_step(problem, ticket)?;
        let mut q = problem.quadrature(ticket);
        q.add(&stg, Ratio::ONE)?;
        let acc = problem.accepted().method_history();
        let history = if ticket.interval().start() > self.keeps_after {
            MethodHistory::new(acc.schema(), acc.started_at(), Vec::new())
        } else {
            fresh_history(problem, ticket)
        };
        Ok(problem.propose(ticket, q.finish()?, &ws, history))
    }
}

pub struct ForeignHistory {
    pub inner: ForwardEuler,
}
impl CoupledSolver for ForeignHistory {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stg) = euler_step(p, t)?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        let h = MethodHistory::new(
            Digest::of_canonical(b"another core's continuation"),
            t.interval().start(),
            Vec::new(),
        );
        Ok(p.propose(t, q.finish()?, &ws, h))
    }
}

pub struct StaleProposal {
    pub inner: ForwardEuler,
    pub kept: RefCell<Option<StepProposal>>,
}
impl CoupledSolver for StaleProposal {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if let Some(st) = self.kept.borrow_mut().take() {
            return Ok(st);
        }
        self.kept.replace(Some(self.inner.solve(p, t)?));
        self.inner.solve(p, t)
    }
}

pub struct StaleIncrement {
    pub inner: ForwardEuler,
    pub kept: RefCell<Option<Increment>>,
}
impl CoupledSolver for StaleIncrement {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stg) = euler_step(p, t)?;
        if let Some(st) = self.kept.borrow_mut().take() {
            return Ok(p.propose(t, st, &ws, fresh_history(p, t)));
        }
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        self.kept.replace(Some(q.finish()?));
        self.inner.solve(p, t)
    }
}

pub struct EarlierAttempt {
    pub inner: ForwardEuler,
    pub kept: RefCell<Option<StageEvaluation>>,
}
impl CoupledSolver for EarlierAttempt {
    delegate_inner!();
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (ws, stage) = euler_step(problem, ticket)?;
        let kept = self.kept.borrow_mut().take();
        match kept {
            None => {
                self.kept.replace(Some(stage));
                Err(ticket.refuse(NumericalRefusal::IterationLimit))
            }
            Some(earlier) => {
                let mut quadrature = problem.quadrature(ticket);
                quadrature.add(&earlier, Ratio::ONE)?;
                Ok(problem.propose(ticket, quadrature.finish()?, &ws, fresh_history(problem, ticket)))
            }
        }
    }
}

pub struct SwappedTicket {
    pub inner: ForwardEuler,
    pub kept: RefCell<Option<StepTicket>>,
}
impl CoupledSolver for SwappedTicket {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let k = self.kept.borrow().clone();
        match k {
            Some(e) => self.inner.solve(p, &e),
            None => {
                self.kept.replace(Some(t.clone()));
                self.inner.solve(p, t)
            }
        }
    }
}

pub struct ForeignRefusal {
    pub inner: ForwardEuler,
    pub kept: RefCell<Option<StepTicket>>,
}
impl CoupledSolver for ForeignRefusal {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let k = self.kept.borrow().clone();
        match k {
            Some(e) => Err(e.refuse(NumericalRefusal::IterationLimit)),
            None => {
                self.kept.replace(Some(t.clone()));
                self.inner.solve(p, t)
            }
        }
    }
}

pub struct Spans {
    pub inner: ForwardEuler,
    pub then_ns: u64,
}
impl CoupledSolver for Spans {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        if acc.time() == SimTime::from_ns(0) {
            self.inner.next_step(acc)
        } else {
            self.then_ns
        }
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

pub type TicketReads = (
    Option<EngineFaultKind>,
    Option<EngineFaultKind>,
    Option<EngineFaultKind>,
);
pub struct ReadsItsTicket {
    pub inner: ForwardEuler,
    pub reads: RefCell<Vec<TicketReads>>,
}
impl CoupledSolver for ReadsItsTicket {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (kind, len) = (|f: EngineFault| f.kind(), t.length_ns());
        self.reads.borrow_mut().push((
            t.at(len).map(|_| ()).map_err(kind).err(),
            t.at(len + 1).map(|_| ()).map_err(kind).err(),
            t.shift(0).map(|_| ()).map_err(kind).err(),
        ));
        self.inner.solve(p, t)
    }
}

macro_rules! foreign_struct {
    ($name:ident) => {
        pub struct $name<'c> {
            pub inner: ForwardEuler,
            pub body: &'c CompiledBody,
            pub values: &'c BoundParameters,
            pub identity: &'c RunIdentity,
            pub accepted: AcceptedStateView<'c>,
        }
        impl $name<'_> {
            fn prob(&self) -> CoupledProblem<'_> {
                CoupledProblem::new(
                    self.body,
                    self.values,
                    self.identity,
                    self.accepted,
                    Digest::of_canonical(b"f"),
                )
            }
        }
    };
}

foreign_struct!(ForeignBody);
impl CoupledSolver for ForeignBody<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (_, stg) = euler_step(&self.prob(), t)?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        Ok(p.propose(t, q.finish()?, &p.workspace(), fresh_history(p, t)))
    }
}

foreign_struct!(ForeignWorkspace);
impl CoupledSolver for ForeignWorkspace<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let stg = p.evaluate(&self.prob().workspace().point(t.at(0)?))?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        Ok(p.propose(t, q.finish()?, &p.workspace(), fresh_history(p, t)))
    }
}

foreign_struct!(ForeignProposal);
impl CoupledSolver for ForeignProposal<'_> {
    delegate_inner!();
    fn solve(&self, _: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let fp = self.prob();
        let (ws, stg) = euler_step(&fp, t)?;
        let mut q = fp.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        Ok(fp.propose(t, q.finish()?, &ws, fresh_history(&fp, t)))
    }
}

foreign_struct!(ShortWorkspace);
impl CoupledSolver for ShortWorkspace<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        p.evaluate(&self.prob().workspace().point(t.at(0)?))?;
        self.inner.solve(p, t)
    }
}

pub struct NeverConverges {
    pub interval_ns: u64,
    pub budget: u32,
}
impl CoupledSolver for NeverConverges {
    fn resolution(&self) -> DeclaredResolution {
        resolution(StageScheme::forward_euler(), b"never converges", self.budget)
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        self.interval_ns
    }
    fn solve(&self, _: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        Err(t.refuse(NumericalRefusal::IterationLimit))
    }
}

pub struct PoisonedPoint {
    pub inner: ForwardEuler,
}
impl CoupledSolver for PoisonedPoint {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut ws = p.workspace();
        ws.unknowns_mut()[1] = f64::INFINITY;
        p.evaluate(&ws.point(t.at(0)?))?;
        self.inner.solve(p, t)
    }
}

pub struct TrialOutside<'c> {
    pub inner: &'c dyn CoupledSolver,
    pub amounts: [f64; 2],
}
impl CoupledSolver for TrialOutside<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let mut ws = p.workspace();
        ws.unknowns_mut().copy_from_slice(&self.amounts);
        let pt = ws.point(t.at(0)?);
        p.evaluate(&pt)?;
        p.linearize(&pt, t.shift(t.length_ns())?)?;
        self.inner.solve(p, t)
    }
}

pub struct ProposesThroughAnotherBody<'c> {
    pub inner: ForwardEuler,
    pub foreign: &'c CompiledBody,
    pub values: &'c BoundParameters,
    pub identity: &'c RunIdentity,
    pub accepted: AcceptedStateView<'c>,
    pub stash: Option<[f64; 2]>,
}
impl CoupledSolver for ProposesThroughAnotherBody<'_> {
    delegate_inner!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (mut ws, stg) = euler_step(p, t)?;
        let mut q = p.quadrature(t);
        q.add(&stg, Ratio::ONE)?;
        if let Some(st) = self.stash {
            ws.unknowns_mut()[..2].copy_from_slice(&st);
        }
        let fp = CoupledProblem::new(
            self.foreign,
            self.values,
            self.identity,
            self.accepted,
            Digest::of_canonical(b"f"),
        );
        Ok(fp.propose(t, q.finish()?, &ws, fresh_history(p, t)))
    }
}
