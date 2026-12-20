use core::cell::Cell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::Step;
use ng_solver::Core;
use ng_validate::*;

const MS: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MS;
const INTERVAL_NS: u64 = 500 * MS;
const NEWTON_LIMIT: u32 = 64;
const NEWTON_STOP: f64 = 8.0 * f64::EPSILON;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn high(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn reference() -> ReferenceIntegrator {
    ReferenceIntegrator::new(INTERVAL_NS)
}

fn resolution(tag: &[u8]) -> DeclaredResolution {
    let scales = ErrorScales::uniform(m(1.0), m(1e-5)).expect("positive");
    let floor = NonZeroU64::new(1_000_000).expect("floor");
    let scheme = StageScheme::backward_euler_doubled();
    DeclaredResolution::new(
        Digest::of_canonical(tag),
        floor,
        12,
        ArithmeticProfile::contract_v1(),
        scheme,
        scales,
    )
}

fn amount_slots(p: &CoupledProblem<'_>) -> Vec<usize> {
    p.body()
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r.kind(), RowKind::Amount { .. }))
        .map(|(i, _)| i)
        .collect()
}

struct RefusesNearEmpty(ReferenceIntegrator);
impl CoupledSolver for RefusesNearEmpty {
    fn resolution(&self) -> DeclaredResolution {
        resolution(b"refuses near empty")
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(acc)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let held: Vec<_> = amount_slots(p)
            .into_iter()
            .filter_map(|s| p.row(s))
            .map(|r| p.accepted().value(r))
            .collect();
        if held
            .iter()
            .any(|lo| held.iter().any(|hi| !hi.at_most(lo.times(&m(10.0)))))
        {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.0.solve(p, t)
    }
}

struct LeakGuard(ReferenceIntegrator);
impl CoupledSolver for LeakGuard {
    fn resolution(&self) -> DeclaredResolution {
        resolution(b"leak guard")
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(acc)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let ws = p.workspace();
        let head = p.evaluate(&ws.point(t.at(0)?))?;
        if amount_slots(p)
            .into_iter()
            .map(|s| -head.residuals()[s])
            .sum::<f64>()
            < 0.0
        {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.0.solve(p, t)
    }
}

#[derive(Clone, Copy)]
enum Stop {
    Rounding,
    RatioToFirst,
}

struct Newton {
    stop: Stop,
    remembers: bool,
    damping: Cell<f64>,
}

impl Newton {
    fn new(stop: Stop, remembers: bool) -> Self {
        Self {
            stop,
            remembers,
            damping: Cell::new(1.0),
        }
    }
    fn refused<T>(&self, out: Result<T, TrialFailure>) -> Result<T, TrialFailure> {
        if out.is_err() && self.remembers {
            self.damping.set(0.5);
        }
        out
    }
    fn stage(
        &self,
        p: &CoupledProblem<'_>,
        ws: &mut SolveWorkspace,
        t: &StepTicket,
        off: u64,
        span: u64,
    ) -> Result<StageEvaluation, TrialFailure> {
        let (time, shift, rate) = (t.at(off)?, t.shift(span)?, 1e9 / span as f64);
        let start = ws.unknowns_mut().to_vec();
        let (mut first, mut settled) = (None, false);
        for _ in 0..NEWTON_LIMIT {
            let u = ws.unknowns_mut().to_vec();
            for ((tan, now), then) in ws.derivative_mut().iter_mut().zip(&u).zip(&start) {
                *tan = (now - then) * rate;
            }
            let pt = ws.point(time);
            let stg = self.refused(p.evaluate(&pt))?;
            let sz = stg
                .residuals()
                .iter()
                .fold(0.0, |mx, v| if v.abs() > mx { v.abs() } else { mx });
            let f0 = *first.get_or_insert(sz);
            settled |= matches!(self.stop, Stop::RatioToFirst) && sz / f0 <= 1e-3;
            if settled {
                return Ok(stg);
            }
            let jac = self.refused(p.linearize(&pt, shift))?;
            let fac = p
                .body()
                .factor(&jac)
                .map_err(|_| t.refuse(NumericalRefusal::IterationLimit))?;
            let mut upd = stg.residuals().to_vec();
            fac.solve(&mut upd);
            let dmp = self.damping.get();
            let mv = upd.iter().zip(&u).enumerate().fold(0.0, |mx, (s, (ch, uk))| {
                let sh = dmp * ch.abs() / (p.row_size(s) + uk.abs());
                if sh > mx { sh } else { mx }
            });
            settled = matches!(self.stop, Stop::Rounding) && mv <= NEWTON_STOP;
            for (uk, ch) in ws.unknowns_mut().iter_mut().zip(upd) {
                *uk -= dmp * ch;
            }
        }
        Err(t.refuse(NumericalRefusal::IterationLimit))
    }
}

impl CoupledSolver for Newton {
    fn resolution(&self) -> DeclaredResolution {
        match self.stop {
            Stop::Rounding => resolution(b"keeps its damping"),
            Stop::RatioToFirst => resolution(b"relative stop"),
        }
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        INTERVAL_NS
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let (len, half) = (t.length_ns(), t.length_ns() / 2);
        let mut q = p.quadrature(t);
        q.add(&self.stage(p, &mut p.workspace(), t, len, len)?, Ratio::ZERO)?;
        let mut ws = p.workspace();
        q.add(&self.stage(p, &mut ws, t, half, half)?, t.fraction(half))?;
        q.add(
            &self.stage(p, &mut ws, t, len, len - half)?,
            t.fraction(len - half),
        )?;
        let hist = MethodHistory::new(
            p.accepted().method_history().schema(),
            t.interval().start(),
            Vec::new(),
        );
        Ok(p.propose(t, q.finish()?, &ws, hist))
    }
}

struct RefusesBeforeEvaluating(ReferenceIntegrator);
impl CoupledSolver for RefusesBeforeEvaluating {
    fn resolution(&self) -> DeclaredResolution {
        self.0.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(acc)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() == SimTime::from_ns(0) && t.attempt() == 0 {
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.0.solve(p, t)
    }
}

struct OvershootsEnd {
    inner: ReferenceIntegrator,
    switch_at: SimTime,
    tail_ns: u64,
}
impl CoupledSolver for OvershootsEnd {
    fn resolution(&self) -> DeclaredResolution {
        resolution(b"overshoots end")
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        if acc.time() >= self.switch_at {
            self.tail_ns
        } else {
            self.inner.next_step(acc)
        }
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

fn manufactured() -> Vec<AccuracyCase> {
    AccuracyCase::manufactured().expect("cases")
}
fn alone(case: AccuracyCase) -> AccuracyPolicy {
    AccuracyPolicy::new(vec![case], m(5.0), m(0.0), 100 * SECOND).expect("policy")
}

fn verdict(core: &dyn CoupledSolver, case: AccuracyCase) -> &'static str {
    match accuracy(core, &alone(case)) {
        Ok(_) => "pass",
        Err(AccuracyFailure::Exceeded { .. }) => "exceeded",
        Err(AccuracyFailure::Faulted(f)) if f.kind() == EngineFaultKind::NoAdmissibleStep => "no step",
        Err(AccuracyFailure::Dependent { .. }) => "dependent",
        Err(AccuracyFailure::NothingRefused { .. }) => "nothing refused",
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn reference_order_adversarial_cores_and_policy_identities() {
    let policy = AccuracyPolicy::manufactured().expect("default");
    let cases = manufactured();
    let comb = accuracy(&ReferenceIntegrator::new(500 * MS), &policy).expect("ok");
    let tol = Compensated::of(&Oscillation::self_sustained().expect("body").tolerance());
    assert_eq!(
        (cases.len(), comb.worst().len(), comb.amplitude_tolerance()),
        (6, 6, Some(tol))
    );

    let without_osc: Vec<_> = cases
        .into_iter()
        .filter(|c| !matches!(c, AccuracyCase::SelfSustainedOscillation))
        .collect();
    let res_pol = AccuracyPolicy::new(without_osc, m(5.0), m(0.0), 100 * SECOND).expect("policy");
    let run_p = |pol: &AccuracyPolicy, dt| accuracy(&ReferenceIntegrator::new(dt), pol).expect("ok");
    let (r1, r2, r3) = (
        run_p(&res_pol, 16 * SECOND),
        run_p(&res_pol, 8 * SECOND),
        run_p(&res_pol, 4 * SECOND),
    );
    observed_order([&r1, &r2, &r3], m(1.9), m(2.1)).expect("order");
    let osc_pol = alone(AccuracyCase::SelfSustainedOscillation);
    let (o1, o2, o3) = (
        run_p(&osc_pol, 500 * MS),
        run_p(&osc_pol, 250 * MS),
        run_p(&osc_pol, 125 * MS),
    );
    observed_order([&o1, &o2, &o3], m(1.9), m(2.1)).expect("order");

    let cores: [(&str, &dyn CoupledSolver, [&str; 6]); 7] = [
        ("ref", &reference(), ["pass"; 6]),
        (
            "empty",
            &RefusesNearEmpty(reference()),
            ["pass", "no step", "pass", "pass", "pass", "pass"],
        ),
        (
            "leak",
            &LeakGuard(reference()),
            ["pass", "no step", "pass", "no step", "pass", "pass"],
        ),
        (
            "rel",
            &Newton::new(Stop::RatioToFirst, false),
            ["pass", "pass", "no step", "pass", "pass", "pass"],
        ),
        (
            "damp",
            &Newton::new(Stop::Rounding, true),
            ["pass", "pass", "pass", "pass", "dependent", "pass"],
        ),
        (
            "ref6",
            &ReferenceIntegrator::new(6 * SECOND),
            ["pass", "pass", "pass", "pass", "pass", "exceeded"],
        ),
        (
            "core6",
            &Core::new(6 * SECOND),
            ["pass", "pass", "pass", "pass", "pass", "exceeded"],
        ),
    ];
    for (name, core, exp) in cores {
        let seen: Vec<_> = manufactured().into_iter().map(|c| verdict(core, c)).collect();
        assert_eq!(seen, exp, "{name}");
    }

    let osc = Oscillation::self_sustained().expect("body");
    assert_eq!(
        (
            high(Compensated::of(&osc.period())),
            high(Compensated::of(&osc.growth()))
        ),
        (60.0, 0.01)
    );
    assert_eq!(
        (
            high(Compensated::of(&osc.amplitude())),
            high(Compensated::of(&osc.exact_amplitude(SimTime::from_ns(0))))
        ),
        (1.0, 0.5)
    );
    assert_eq!(osc.reference_step_ns(), 500 * MS);
    assert!(
        osc.damping_step_ns() > 3_600 * MS
            && osc.damping_step_ns() < 3_700 * MS
            && 6 * SECOND > osc.damping_step_ns()
    );
    for c in [
        &ReferenceIntegrator::new(500 * MS) as &dyn CoupledSolver,
        &Core::new(500 * MS),
    ] {
        assert!(accuracy(c, &osc_pol).expect("ok").worst()[0].at_most(tol));
    }
    assert!(matches!(
        accuracy(&Core::new(SECOND), &osc_pol),
        Err(AccuracyFailure::Exceeded { case: 0, .. })
    ));

    let closed = || {
        AccuracyCase::TwoReservoir(Box::new(
            TwoReservoirs::closed()
                .expect("b")
                .until(SimTime::from_ns(2_000 * SECOND)),
        ))
    };
    let rem = Newton::new(Stop::Rounding, true);
    accuracy(&rem, &alone(closed())).expect("ok");
    assert!(matches!(
        accuracy(&rem, &alone(AccuracyCase::EvaluationIndependence)),
        Err(AccuracyFailure::Dependent { case: 0 })
    ));
    assert_eq!(
        verdict(
            &reference().with_floor(NonZeroU64::new(INTERVAL_NS).unwrap()),
            AccuracyCase::EvaluationIndependence
        ),
        "pass"
    );
    let pre = RefusesBeforeEvaluating(reference());
    accuracy(&pre, &alone(closed())).expect("ok");
    assert_eq!(
        verdict(&pre, AccuracyCase::EvaluationIndependence),
        "nothing refused"
    );

    let digests: Vec<_> = manufactured().into_iter().map(|c| alone(c).digest()).collect();
    for (i, d) in digests.iter().enumerate() {
        assert!(!digests[..i].contains(d));
    }
    assert_ne!(
        alone(closed()).digest(),
        alone(AccuracyCase::EvaluationIndependence).digest()
    );
}

#[test]
fn an_honest_core_past_four_growth_over_omega_squared_closes_every_ledger_and_fails_only_the_oscillation_case()
 {
    let case = Oscillation::self_sustained().expect("a body");
    let cap = 6 * SECOND;
    let cores: [&dyn CoupledSolver; 2] = [&Core::new(cap), &ReferenceIntegrator::new(cap)];
    let others: Vec<_> = manufactured()
        .into_iter()
        .filter(|c| !matches!(c, AccuracyCase::SelfSustainedOscillation))
        .collect();
    let without_osc = AccuracyPolicy::new(others, m(5.0), m(0.0), 100 * SECOND).expect("policy");
    let full = AccuracyPolicy::manufactured().expect("default");

    for core in cores {
        let store = MemoryStore::default();
        let mut sess = case.admit(core, &store).expect("admitted");
        let mut refusals = 0_u64;
        while sess.record().accepted().time() < case.end() {
            let mut st = sess.step();
            sess = loop {
                match st {
                    Step::Accepted(next, _) => break next,
                    Step::Refused(r) => {
                        refusals += 1;
                        st = r.retry();
                    }
                    Step::Faulted(s) => panic!("{:?}", s.fault()),
                }
            };
        }
        assert_eq!(refusals, 0);
        let view = sess.conservation();
        let qs = view
            .basis()
            .ids()
            .map(|q| QuantityPolicy::new(q, m::<Water>(1e-24), m(1e-9), m(1e-9)))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let end_ns = case.end().nanoseconds();
        let wins = SlidingWindows::new(NonZeroU64::new(end_ns).unwrap(), end_ns).unwrap();
        let cert = certify(
            &view,
            &CertificatePolicy::new(view.basis(), qs, ExpectedDrift::Zero, wins).unwrap(),
        )
        .expect("closes");
        assert_eq!(
            (cert.results().len(), cert.results()[0].worst_closure()),
            (1, Compensated::ZERO)
        );
        accuracy(core, &without_osc).expect("others pass");
        assert!(matches!(
            accuracy(core, &full),
            Err(AccuracyFailure::Exceeded { case: 5, .. })
        ));
        let [xr, yr] = case.rows();
        let acc = sess.record().accepted();
        let (x, y) = (high(acc.value(xr)), high(acc.value(yr)));
        assert!(
            high(Compensated::of(&case.exact_amplitude(acc.time()))) > 0.999 && (x * x + y * y).sqrt() < 1e-3
        );
    }
}

#[test]
fn oscillation_scoring_clips_at_case_end() {
    let core = OvershootsEnd {
        inner: ReferenceIntegrator::new(500 * MS),
        switch_at: SimTime::from_ns(1_199 * SECOND + 500 * MS),
        tail_ns: 6 * SECOND,
    };
    accuracy(&core, &alone(AccuracyCase::SelfSustainedOscillation)).expect("within tolerance");
}
