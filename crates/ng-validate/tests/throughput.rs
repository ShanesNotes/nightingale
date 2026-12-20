use core::cell::Cell;
use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_record::{ObservationRefusal, Running, Session, Step};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const MICROSECOND: u64 = 1_000;
const STEPS_IN_REPEAT_ZERO: u64 = 10;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn wall(ns: u64) -> NonZeroU64 {
    NonZeroU64::new(ns).unwrap()
}
fn ran(r: Result<ArenaRun<'_>, ArenaFailure>) -> ArenaRun<'_> {
    r.unwrap()
}
fn small_core() -> ReferenceIntegrator {
    ReferenceIntegrator::new(50 * MILLISECOND)
}
fn slice_core() -> ReferenceIntegrator {
    ReferenceIntegrator::new(5 * MILLISECOND)
        .with_scales(ErrorScales::uniform(measure(1.0), measure(1e-3)).unwrap())
}
fn slice_spec(body: &CompiledBody, end: SimTime, repeats: u32) -> ArenaSpec {
    ArenaSpec {
        window: Interval::new(anchor_moment(), end).unwrap(),
        packet: arena_packet(body).unwrap(),
        lens: arena_lens(body).unwrap(),
        boundary: BoundaryPort::new(Vec::new()).unwrap(),
        seed: Seed::new([1, 2, 3, 4]),
        repeats: NonZeroU32::new(repeats).unwrap(),
    }
}

struct Scripted {
    readings: Vec<u64>,
    reads: Cell<usize>,
}
impl Scripted {
    fn new(rs: &[u64]) -> Self {
        Self {
            readings: rs.to_vec(),
            reads: Cell::new(0),
        }
    }
    fn ticking() -> Self {
        Self::new(&(0..64).map(|t| t * SECOND).collect::<Vec<_>>())
    }
}
impl WallClock for Scripted {
    fn elapsed_ns(&self) -> Option<u64> {
        let at = self.reads.get();
        self.reads.set(at + 1);
        self.readings.get(at).copied()
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

struct BySolve<'c> {
    solves: &'c Cell<u64>,
}
impl WallClock for BySolve<'_> {
    fn elapsed_ns(&self) -> Option<u64> {
        Some(self.solves.get() * MICROSECOND)
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

struct OneVessel {
    body: CompiledBody,
    amount: RowKind,
    reading: RowKind,
}
impl OneVessel {
    fn built(vessel: &'static str, distrusting_zero: bool) -> Self {
        let mut map = AnatomyBuilder::new();
        let site = map.site::<VesselSegment>(vessel, Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let mut sc = Schema::new(map.finish().unwrap()).unwrap();
        sc.boundary::<Water>("in", BoundaryDirection::IntoBody, site.id(), Space::Lumen)
            .unwrap();
        let body = assemble(sc, |mut b| {
            let (mut laws, ports) = b.boundary()?.parts();
            let BoundaryRoute { route, drive } = ports.route::<Water>("in")?;
            let cls = RateClass::new(RateBand::Minutes, 60 * SECOND)?;
            let flow = laws.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, laws.every_mode(), cls)
            });
            if distrusting_zero {
                laws.validity(
                    &flow,
                    ValidityRange::new(measure(1.0), measure(2.0), Basis::Fixture("synthetic"))?,
                );
            }
            laws.transfer(Transfer::new(&route, flow));
            let rdg = laws.algebraic::<Rate<Water>>("reading", Admissible::finite());
            let res = laws.kernel(|mut k| {
                let (x, inp) = (k.algebraic(&rdg), k.read(&drive));
                let r = k.subtract(x, inp);
                k.finish(r, laws.every_mode(), cls)
            });
            laws.residual(&rdg, res);
            b.add(laws.finish());
            b.compile()
        })
        .unwrap();
        Self {
            body,
            amount: RowKind::Amount {
                site: site.id(),
                space: Space::Lumen,
                species: Species::Water,
            },
            reading: RowKind::Algebraic(
                LawName {
                    owner: "Boundary",
                    local: "reading",
                }
                .into(),
            ),
        }
    }
    fn lens(&self) -> ObservationLens {
        self.body
            .lens(
                vec![ChannelSpec::new("synthetic gauge", self.reading)],
                wall(100 * MILLISECOND),
            )
            .unwrap()
    }
    fn averaged_lens(&self, pts: u64) -> ObservationLens {
        self.body
            .lens(
                vec![ChannelSpec::new("synthetic gauge", self.reading).averaged(wall(pts))],
                wall(100 * MILLISECOND),
            )
            .unwrap()
    }
    fn spec(&self, lens: ObservationLens, from_ms: u64, to_ms: u64, repeats: u32) -> ArenaSpec {
        let mut packet = ParameterPacket::new();
        packet.within(admission_tolerance());
        packet
            .start(self.amount, measure::<Water>(10.0), "synthetic")
            .unwrap();
        packet
            .start(self.reading, measure::<Rate<Water>>(0.0), "synthetic")
            .unwrap();
        ArenaSpec {
            window: Interval::new(
                SimTime::from_ns(from_ms * MILLISECOND),
                SimTime::from_ns(to_ms * MILLISECOND),
            )
            .unwrap(),
            packet,
            lens,
            boundary: BoundaryPort::new(Vec::new()).unwrap(),
            seed: Seed::new([1, 2, 3, 4]),
            repeats: NonZeroU32::new(repeats).unwrap(),
        }
    }
}

macro_rules! delegate_head {
    () => {
        fn resolution(&self) -> DeclaredResolution {
            self.inner.resolution()
        }
        fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
            self.inner.next_step(accepted)
        }
    };
}

struct Counted<'c> {
    inner: ReferenceIntegrator,
    solves: &'c Cell<u64>,
}
impl CoupledSolver for Counted<'_> {
    delegate_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.solves.set(self.solves.get() + 1);
        self.inner.solve(p, t)
    }
}

struct Shifting {
    inner: ReferenceIntegrator,
    steps: Cell<u64>,
}
impl CoupledSolver for Shifting {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.steps.set(self.steps.get() + 1);
        let sp = self.inner.next_step(accepted);
        if self.steps.get() > STEPS_IN_REPEAT_ZERO {
            sp / 2
        } else {
            sp
        }
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

struct RefusingFrom<'c> {
    inner: &'c dyn CoupledSolver,
    from: SimTime,
    sources: [SourceId; 2],
}
impl CoupledSolver for RefusingFrom<'_> {
    delegate_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() < self.from {
            return self.inner.solve(p, t);
        }
        Err(t.refuse(NumericalRefusal::TrialDomain {
            source: self.sources[t.attempt() as usize % 2],
        }))
    }
}

struct MismatchedFrom {
    inner: ReferenceIntegrator,
    from: SimTime,
}
impl CoupledSolver for MismatchedFrom {
    delegate_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() < self.from {
            return self.inner.solve(p, t);
        }
        Err(t.mismatch().into())
    }
}

struct RefusedAt {
    inner: ReferenceIntegrator,
    at: SimTime,
    refused: Cell<u32>,
    renamed: bool,
}
impl CoupledSolver for RefusedAt {
    delegate_head!();
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() != self.at || t.attempt() > 0 {
            return self.inner.solve(p, t);
        }
        self.refused.set(self.refused.get() + 1);
        let r = match (self.renamed, self.refused.get()) {
            (true, 2..) => NumericalRefusal::GuardInside,
            _ => NumericalRefusal::IterationLimit,
        };
        Err(t.refuse(r))
    }
}

fn stepped<'m>(
    s: Session<'m, Running>,
    refused: &mut Vec<NumericalRefusal>,
    excursions: &mut u64,
    retries: &mut Vec<Vec<u64>>,
) -> Session<'m, Running> {
    let (mut att, mut spans) = (s.step(), Vec::new());
    loop {
        match att {
            Step::Accepted(nx, rc) => {
                *excursions += rc.excursions().len() as u64;
                retries.push(spans);
                return nx;
            }
            Step::Refused(rf) => {
                refused.push(rf.refused().reason());
                spans.push(rf.refused().retry_ns());
                att = rf.retry();
            }
            Step::Faulted(st) => panic!("{:?}", st.fault()),
        }
    }
}

fn tallied(reasons: &[NumericalRefusal]) -> Vec<(NumericalRefusal, u64)> {
    let mut out: Vec<(NumericalRefusal, u64)> = Vec::new();
    for &r in reasons {
        match out.iter_mut().find(|(s, _)| *s == r) {
            Some((_, c)) => *c += 1,
            None => out.push((r, 1)),
        }
    }
    out
}

#[test]
fn slice_window_throughput_and_refusal_accounting() {
    let body = arena_body().unwrap();
    let core = slice_core();
    let end = SimTime::from_ns(anchor_moment().nanoseconds() + 2 * SECOND);
    let store = MemoryStore::default();
    let clock = Scripted::new(&[0, 7 * SECOND, 8 * SECOND, 10 * SECOND, 11 * SECOND, 14 * SECOND]);
    let arena = ran(run(&body, &core, slice_spec(&body, end, 2), &clock, &store));
    let rec = arena.session().record();
    let (head, rev, id) = (rec.accepted().time(), rec.revision(), rec.identity().digest());
    let ev = arena.into_evidence();
    let tp = ev.throughput();
    assert_eq!(clock.reads.get(), 6);
    assert_eq!(
        (tp.clock(), tp.admission_wall_ns()),
        (ClockSource::Scripted, 7 * SECOND)
    );
    assert_eq!(tp.runs_wall_ns(), [wall(2 * SECOND), wall(3 * SECOND)]);
    assert!(head >= end && (2 * SECOND..2 * SECOND + 5 * MILLISECOND).contains(&tp.simulated_ns()));
    assert_eq!(
        (tp.accepted_steps(), tp.waveform_samples(), ev.run()),
        (rev, 6, id)
    );

    let h = ev.health();
    let s_store = MemoryStore::default();
    let sp = slice_spec(&body, end, 1);
    let mut s = admit_at(
        &body,
        sp.packet,
        sp.boundary,
        &core,
        &sp.lens,
        anchor_moment(),
        &s_store,
    )
    .unwrap()
    .session;
    let (mut refused, mut excursions, mut retries) = (Vec::new(), 0, Vec::new());
    while s.record().accepted().time() < end {
        s = stepped(s, &mut refused, &mut excursions, &mut retries);
    }
    assert!(!refused.is_empty());
    assert_eq!(
        (h.refusals(), h.excursions(), h.floor_faults()),
        (&*tallied(&refused), excursions, 0)
    );
    let deepest = retries.iter().map(Vec::len).max().unwrap();
    assert!((1..refused.len()).contains(&deepest) && h.most_refusals() as usize == deepest);
    assert_eq!(h.shortest_retry_ns(), retries.iter().flatten().copied().min());

    let def = NumericalHealth::default();
    assert_eq!((def.most_refusals(), def.shortest_retry_ns()), (0, None));
}

#[test]
fn one_vessel_repeat_wall_seed_clock_fault_and_excursion_checks() {
    let small = OneVessel::built("synthetic vessel", false);
    let store = MemoryStore::default();

    let solves = Cell::new(0);
    let c_cnt = Counted {
        inner: small_core(),
        solves: &solves,
    };
    let tp = ran(run(
        &small.body,
        &c_cnt,
        small.spec(small.lens(), 0, 1000, 3),
        &BySolve { solves: &solves },
        &store,
    ))
    .into_evidence()
    .throughput()
    .clone();
    let runs = tp.runs_wall_ns();
    assert_eq!((tp.admission_wall_ns(), runs.len()), (0, 3));
    assert!(runs.iter().all(|r| *r == runs[0]));
    assert_eq!(
        runs.iter().map(|r| r.get()).sum::<u64>(),
        solves.get() * MICROSECOND
    );

    let sh_core = Shifting {
        inner: ReferenceIntegrator::new(100 * MILLISECOND),
        steps: Cell::new(0),
    };
    assert!(matches!(
        run(
            &small.body,
            &sh_core,
            small.spec(small.lens(), 0, 1000, 3),
            &Scripted::ticking(),
            &store
        ),
        Err(ArenaFailure::RepeatDiffered { repeat: 1 })
    ));

    let other = OneVessel::built("another vessel", false);
    assert!(matches!(
        run(
            &small.body,
            &small_core(),
            small.spec(other.lens(), 0, 1000, 1),
            &Scripted::ticking(),
            &store
        ),
        Err(ArenaFailure::Observation(ObservationRefusal::OtherLens))
    ));

    let named = |seed| {
        let mut sp = small.spec(small.lens(), 0, 1000, 1);
        sp.seed = seed;
        ran(run(
            &small.body,
            &small_core(),
            sp,
            &Scripted::ticking(),
            &MemoryStore::default(),
        ))
        .into_evidence()
        .run()
    };
    let s1 = named(Seed::new([1, 2, 3, 4]));
    assert!(s1 == named(Seed::new([1, 2, 3, 4])) && s1 != named(Seed::new([4, 3, 2, 1])));

    let clk1 = Scripted::ticking();
    let mut bad_sp = small.spec(small.lens(), 0, 1000, 1);
    bad_sp.packet = ParameterPacket::new();
    assert!(matches!(
        run(&small.body, &small_core(), bad_sp, &clk1, &store),
        Err(ArenaFailure::Initialization(_))
    ));
    assert_eq!(clk1.reads.get(), 1);

    let mm_core = MismatchedFrom {
        inner: small_core(),
        from: SimTime::from_ns(500 * MILLISECOND),
    };
    let Err(ArenaFailure::Faulted { report, health }) = run(
        &small.body,
        &mm_core,
        small.spec(small.lens(), 0, 1000, 1),
        &Scripted::ticking(),
        &store,
    ) else {
        panic!("expected fault");
    };
    assert_eq!(
        (report.fault().kind(), health.floor_faults()),
        (EngineFaultKind::BindingMismatch, 0)
    );

    let dist = OneVessel::built("synthetic vessel", true);
    let ev_d = ran(run(
        &dist.body,
        &small_core(),
        dist.spec(dist.lens(), 0, 1000, 3),
        &Scripted::ticking(),
        &store,
    ))
    .into_evidence();
    assert!(ev_d.throughput().accepted_steps() > 1 && ev_d.health().refusals().is_empty());
    assert_eq!(ev_d.health().excursions(), ev_d.throughput().accepted_steps());

    let repeated = |renamed| {
        let cr = RefusedAt {
            inner: small_core(),
            at: SimTime::from_ns(500 * MILLISECOND),
            refused: Cell::new(0),
            renamed,
        };
        let r_store = MemoryStore::default();
        let out = run(
            &small.body,
            &cr,
            small.spec(small.lens(), 0, 1000, 2),
            &Scripted::ticking(),
            &r_store,
        );
        assert_eq!(cr.refused.get(), 2);
        out.map(ArenaRun::into_evidence).map_err(Box::new)
    };
    assert_eq!(
        repeated(false).unwrap().health().refusals(),
        [(NumericalRefusal::IterationLimit, 1)]
    );
    assert!(matches!(repeated(true), Err(f) if matches!(*f, ArenaFailure::RepeatDiffered { repeat: 1 })));
}

#[test]
fn a_throughput_that_measured_nothing_is_missing() {
    let (small, core) = (OneVessel::built("synthetic vessel", false), small_core());
    for rs in [&[][..], &[0, 1], &[2, 1, 2, 3], &[0, 1, 2, 2], &[0, 1, 3, 2]] {
        let store = MemoryStore::default();
        let out = run(
            &small.body,
            &core,
            small.spec(small.lens(), 0, 1000, 1),
            &Scripted::new(rs),
            &store,
        );
        assert!(matches!(out, Err(ArenaFailure::MissingThroughput)));
    }
    for sp in [
        small.spec(small.lens(), 10, 60, 1),
        small.spec(small.averaged_lens(10), 0, 500, 1),
    ] {
        let store = MemoryStore::default();
        let out = run(&small.body, &core, sp, &Scripted::ticking(), &store);
        assert!(matches!(out, Err(ArenaFailure::MissingThroughput)));
    }
}

#[test]
fn a_slice_window_that_faults_at_the_floor_reports_its_health_up_to_the_fault() {
    let body = arena_body().unwrap();
    let rows = body.rows();
    let (low, high) = (
        body.row_source(rows[0].id()),
        body.row_source(rows[rows.len() - 1].id()),
    );
    let inner = slice_core();
    let core = RefusingFrom {
        inner: &inner,
        from: SimTime::from_ns(anchor_moment().nanoseconds() + 50 * MILLISECOND),
        sources: [high, low],
    };
    let end = SimTime::from_ns(anchor_moment().nanoseconds() + 2 * SECOND);
    let Err(ArenaFailure::Faulted { report, health }) = run(
        &body,
        &core,
        slice_spec(&body, end, 2),
        &Scripted::ticking(),
        &MemoryStore::default(),
    ) else {
        panic!("expected fault");
    };
    assert_eq!(
        (report.fault().kind(), health.floor_faults()),
        (EngineFaultKind::NoAdmissibleStep, 1)
    );
    let planted = report.refusals().len() as u64;
    assert!(planted >= 2);
    assert_eq!(
        health.by_source(),
        [(low, planted / 2), (high, planted.div_ceil(2))]
    );
    assert!(health.refusals().iter().map(|(_, c)| c).sum::<u64>() > planted);
    assert!(u64::from(health.most_refusals()) >= planted);
    let nearest = report.refusals().iter().map(|r| r.retry_ns()).min();
    let floor = inner.resolution().minimum_interval_ns().get();
    assert_eq!(health.shortest_retry_ns(), nearest);
    assert!(nearest.is_some_and(|ns| (floor..2 * floor).contains(&ns)));
}
