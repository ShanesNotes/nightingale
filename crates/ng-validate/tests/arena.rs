use core::cell::Cell;
use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_solver::Core;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MS: u64 = 1_000_000;
const PAST_STEP: u64 = 500 * MS;
const UNDER_STEP: u64 = 5 * MS;
const DAY: u64 = 86_400 * SECOND;

const GATES: [ReplayGate; 7] = [
    ReplayGate::Pace,
    ReplayGate::Resume,
    ReplayGate::LateAdmission,
    ReplayGate::Rewind,
    ReplayGate::ExtraEvaluation,
    ReplayGate::StepPolicy,
    ReplayGate::NonPerturbation,
];

struct Ticks(Cell<u64>);
impl WallClock for Ticks {
    fn elapsed_ns(&self) -> Option<u64> {
        self.0.set(self.0.get() + 90 * MS);
        Some(self.0.get())
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

struct Stopped;
impl WallClock for Stopped {
    fn elapsed_ns(&self) -> Option<u64> {
        None
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

struct OnlyDeclares(DeclaredResolution);
impl CoupledSolver for OnlyDeclares {
    fn resolution(&self) -> DeclaredResolution {
        self.0.clone()
    }
    fn next_step(&self, _: AcceptedStateView<'_>) -> u64 {
        panic!("off protocol")
    }
    fn solve(&self, _: &CoupledProblem<'_>, _: &StepTicket) -> Result<StepProposal, TrialFailure> {
        panic!("off protocol")
    }
}

fn reference(dt: u64) -> ReferenceIntegrator {
    let pick = ArenaProtocol::pick();
    ReferenceIntegrator::new(dt)
        .with_scales(pick.scales)
        .with_floor(pick.minimum_interval_ns)
}

fn short() -> ArenaProtocol {
    let win = NonZeroU64::new(SECOND).unwrap();
    ArenaProtocol {
        windows: SlidingWindows::new(win, 2 * SECOND).unwrap(),
        repeats: NonZeroU32::MIN,
        ..ArenaProtocol::pick()
    }
}

fn check_score(score: &ArenaScore) {
    let (proto, ev) = (score.protocol(), score.evidence().expect("timed"));
    let tp = ev.throughput();
    assert_eq!(
        (tp.clock(), tp.runs_wall_ns().len(), ev.health().floor_faults()),
        (ClockSource::Scripted, 1, 0)
    );
    assert!(
        tp.simulated_ns() >= proto.windows.coverage_ns()
            && tp.accepted_steps() > 0
            && tp.waveform_samples() > 0
    );
    assert_ne!(score.second_policy().digest(), ev.resolution().digest());

    let cert = score.certificate().expect("closes");
    assert_eq!(
        (cert.seal(), cert.windows(), cert.span().start()),
        (ev.seal(), proto.windows, anchor_moment())
    );
    assert!(!cert.results().is_empty());

    let acc = score.accuracy().expect("acc");
    assert_eq!(
        (acc.resolution(), acc.worst().len(), acc.windows().len()),
        (ev.resolution().digest(), 7, 1)
    );

    let rep = score.replay().expect("replay");
    assert_eq!(rep.run(), ev.run());
    let fence = anchor_moment().nanoseconds() + SECOND;
    for gate in GATES {
        let of = rep.of(gate);
        assert_eq!(of.run(), ev.run());
        let [stir] = of.fired() else { panic!("{gate:?}") };
        assert!(stir.at().nanoseconds() < fence);
    }
    assert_eq!(
        (
            rep.of(ReplayGate::Pace).clock(),
            rep.of(ReplayGate::StepPolicy).tolerance_ns()
        ),
        (Some(ClockSource::Scripted), Some(100_000))
    );

    let day = score.day().expect("day");
    assert_eq!((day.run(), day.seal()), (ev.run(), ev.seal().base));
    let mut rows: Vec<u8> = day.checks().iter().map(DayCheck::row).collect();
    rows.dedup();
    assert_eq!(rows, (1..=17).collect::<Vec<u8>>());
    assert!(
        !day.checks()
            .iter()
            .any(|c| !matches!(c.verdict(), Verdict::NotAvailableYet(_)))
    );
}

#[test]
fn arena_scoring_protocols_and_off_protocol_refusals() {
    let arena = Arena::new(short()).expect("arena");
    assert_eq!(arena.protocol(), short());
    let stores = [MemoryStore::default(), MemoryStore::default()];
    let s0 = arena
        .score(
            || reference(PAST_STEP),
            || reference(UNDER_STEP),
            &Ticks(Cell::new(0)),
            &stores[0],
        )
        .unwrap();
    let s1 = arena
        .score(
            || Core::new(PAST_STEP),
            || Core::new(UNDER_STEP),
            &Ticks(Cell::new(DAY)),
            &stores[1],
        )
        .unwrap();
    check_score(&s0);
    check_score(&s1);
    assert_ne!(
        s0.evidence().map(RunEvidence::run).ok(),
        s1.evidence().map(RunEvidence::run).ok()
    );

    let sc = |v| Measure::<Dimensionless>::new(v).unwrap();
    let (looser, coarser) = (
        ErrorScales::uniform(sc(1.0), sc(1e-3)).unwrap(),
        NonZeroU64::new(MS).unwrap(),
    );
    for bad in [
        arena.score(
            || reference(PAST_STEP).with_scales(looser),
            || reference(UNDER_STEP),
            &Ticks(Cell::new(0)),
            &MemoryStore::default(),
        ),
        arena.score(
            || reference(PAST_STEP),
            || reference(UNDER_STEP).with_floor(coarser),
            &Ticks(Cell::new(0)),
            &MemoryStore::default(),
        ),
    ] {
        assert!(matches!(bad, Err(ArenaFailure::OffProtocol(_))));
    }

    let (pick, mile) = (ArenaProtocol::pick(), ArenaProtocol::milestone());
    let shape = |p: ArenaProtocol| {
        (
            p.windows.window_ns().get(),
            p.windows.coverage_ns(),
            p.repeats.get(),
        )
    };
    assert_eq!((shape(pick), shape(mile)), ((DAY, DAY, 2), (DAY, 2 * DAY, 2)));
    assert_eq!(
        (pick.scales, pick.minimum_interval_ns.get()),
        (ErrorScales::uniform(sc(0.1), sc(1e-3)).unwrap(), 100_000)
    );
    assert_eq!(
        ArenaProtocol {
            windows: pick.windows,
            ..mile
        },
        pick
    );

    let decl = |c: ReferenceIntegrator| move || OnlyDeclares(c.resolution().clone());
    let on = || reference(PAST_STEP);
    for proto in [pick, mile] {
        let a = Arena::new(proto).unwrap();
        for bad in [
            a.score(
                decl(on().with_scales(looser)),
                decl(on()),
                &Ticks(Cell::new(0)),
                &MemoryStore::default(),
            ),
            a.score(
                decl(on()),
                decl(on().with_floor(coarser)),
                &Ticks(Cell::new(0)),
                &MemoryStore::default(),
            ),
        ] {
            assert!(matches!(bad, Err(ArenaFailure::OffProtocol(_))));
        }
    }
}

#[test]
fn past_the_sit_up_the_day_checks_end_on_the_timed_runs_seal() {
    let span = 311 * SECOND;
    let wins = SlidingWindows::new(NonZeroU64::new(span / 2).unwrap(), span).unwrap();
    let arena = Arena::new(ArenaProtocol {
        windows: wins,
        repeats: NonZeroU32::MIN,
        ..ArenaProtocol::pick()
    })
    .unwrap();
    let score = arena
        .score(
            || Core::new(PAST_STEP),
            || Core::new(UNDER_STEP),
            &Ticks(Cell::new(0)),
            &MemoryStore::default(),
        )
        .unwrap();
    let seven = SimTime::from_ns(anchor_moment().nanoseconds() + 300 * SECOND);
    assert!(
        score
            .day()
            .unwrap()
            .checks()
            .iter()
            .filter(|c| c.row() == 1)
            .all(|c| c.at() == Some(seven))
    );
    score.replay().unwrap();
    score.accuracy().unwrap();
}

#[test]
fn a_clock_with_no_reading_leaves_the_day_checks_and_accuracy_standing() {
    let arena = Arena::new(short()).unwrap();
    let score = arena
        .score(
            || reference(PAST_STEP),
            || reference(UNDER_STEP),
            &Stopped,
            &MemoryStore::default(),
        )
        .unwrap();
    assert!(matches!(score.evidence(), Err(ArenaFailure::MissingThroughput)));
    assert!(
        matches!(score.certificate(), Err(ArenaFailure::MissingEvidence { part }) if *part == ScorePart::Certificate)
    );
    assert!(
        matches!(score.replay(), Err(ArenaFailure::Replay(f)) if *f == ReplayFailure::MissingEvidence { gate: ReplayGate::Pace })
    );
    let mut rows: Vec<u8> = score.day().unwrap().checks().iter().map(DayCheck::row).collect();
    rows.dedup();
    assert_eq!(rows, (1..=17).collect::<Vec<u8>>());
    score.accuracy().unwrap();
}
