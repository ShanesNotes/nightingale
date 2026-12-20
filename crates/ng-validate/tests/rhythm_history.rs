//! A fixture's own phase, declared a rhythm.

use core::cell::{Cell, RefCell};
use ng_contract::*;
use ng_record::{
    CheckpointError, CompactLink, ConservationView, HistoryStore, Running, Session, Step, compact, expand,
};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MS: u64 = 1_000_000;
const EXT: &str = "exterior";
const NOTE: &str = "synthetic";
const PACE: f64 = 0.8;
const EDGES: usize = 15;
const END: u64 = 19_500 * MS;
const CHECKPOINT: u64 = 10 * SECOND;
const CUT: u64 = 1_240 * MS;

enum Declares {
    Nothing,
    Phase,
    PhaseResetTwice,
    HazardThenPlain,
    PhaseTwice,
    Unreset,
}

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn origin() -> Position {
    Position::new(m(0.0), m(0.0), m(0.0))
}
fn named(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}

fn metronome(declares: Declares) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.contain(root.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.boundary::<Water>(EXT, BoundaryDirection::IntoBody, vessel.id(), Space::Lumen)?;
    schema.partial_volume(m(1.0))?;
    assemble(schema, |mut body| {
        let wave = RateClass::new(RateBand::Wave, 3_600 * SECOND)?;
        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route, drive } = ports.route::<Water>(EXT)?;
        let rate = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());

        let (mut laws, _) = body.nervous()?.parts();
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let pace =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.pace"), Admissible::positive());
        let running = laws.kernel(|mut k| {
            let v = k.parameter(&pace);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.memory_rate(&phase, running);
        let thr = laws.parameter::<Dimensionless>(ParameterKey::new("ns.threshold"), Admissible::positive());
        let beats: &[&str] = if matches!(declares, Declares::PhaseResetTwice) {
            &["beat", "echo"]
        } else {
            &["beat"]
        };
        for &beat in beats {
            let [tick, tock] = laws.modes(beat, ["tick", "tock"]);
            for (leg, (from, to)) in [(&tick, &tock), (&tock, &tick)].into_iter().enumerate() {
                if leg == 0 && matches!(declares, Declares::HazardThenPlain) {
                    let draw = laws.stream("beat draw");
                    laws.hazard(HazardGuard::new(&phase, &draw, from.to(to)?));
                    continue;
                }
                let past = laws.kernel(|mut k| {
                    let (now, t) = (k.state(&phase), k.parameter(&thr));
                    let gap = k.subtract(now, t);
                    k.finish(gap, from.only(), wave)
                });
                laws.event(Guard::new(past, Crossing::Rising, from.to(to)?).resetting(&phase));
            }
        }
        match declares {
            Declares::Nothing => {}
            Declares::Phase | Declares::PhaseResetTwice | Declares::HazardThenPlain => laws.rhythm(&phase),
            Declares::PhaseTwice => {
                laws.rhythm(&phase);
                laws.rhythm(&phase);
            }
            Declares::Unreset => {
                let other = laws.state::<Dimensionless>("other", Admissible::finite());
                let still = laws.kernel(|mut k| {
                    let z = k.zero::<Rate<Dimensionless>>();
                    k.finish(z, laws.every_mode(), wave)
                });
                laws.memory_rate(&other, still);
                laws.rhythm(&phase);
                laws.rhythm(&other);
            }
        }
        body.add(laws.finish());
        body.compile()
    })
}

fn packet(body: &CompiledBody) -> ParameterPacket<SyntheticFixture> {
    let mut p = ParameterPacket::new();
    p.synthetic(
        ParameterKey::new("ns.pace"),
        Binding::Body,
        m::<Rate<Dimensionless>>(PACE),
        NOTE,
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("ns.threshold"),
        Binding::Body,
        m::<Dimensionless>(1.0),
        NOTE,
    )
    .unwrap();
    p.start(
        RowKind::Memory(named("phase").into()),
        m::<Dimensionless>(0.0),
        NOTE,
    )
    .unwrap();
    let lumen = body
        .rows()
        .iter()
        .map(Row::kind)
        .find(|k| matches!(k, RowKind::Amount { .. }))
        .unwrap();
    p.start(lumen, m::<Water>(1_000.0), NOTE).unwrap();
    p.start_mode(named("beat"), "tick", NOTE).unwrap();
    p
}

fn boundary() -> BoundaryPort {
    let d = WaterDelivery {
        boundary: EXT,
        amount: m(36.0),
        ends: SimTime::from_ns(CUT + 360 * MS),
    };
    let id = InputId::new(Digest::of_canonical(b"a delivery inside a landing"));
    BoundaryPort::new(vec![BoundaryEvent::new(
        id,
        SimTime::from_ns(CUT),
        BoundaryInput::Water(d),
    )])
    .unwrap()
}

#[derive(Default)]
struct Compacting {
    held: RefCell<Vec<(Digest, Vec<u8>)>>,
    given: RefCell<Vec<Vec<u8>>>,
    altered: Cell<Option<Digest>>,
}

impl HistoryStore for Compacting {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        let held = self.held.borrow();
        let at = held.iter().position(|(h, _)| h == seal)?;
        let prev = at.checked_sub(1).map(|b| CompactLink {
            seal: held[b].0,
            bytes: &held[b].1,
        });
        let mut link = expand(prev, &held[at].1)?;
        if self.altered.get() == Some(*seal) {
            let last = link.len() - 1;
            link[last] ^= 1;
        }
        Some(link)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        let mut held = self.held.borrow_mut();
        if !held.iter().any(|(h, _)| *h == seal) {
            self.given.borrow_mut().push(link.to_vec());
            let next = compact(
                held.last().map(|(s, bytes)| CompactLink { seal: *s, bytes }),
                link,
            );
            held.push((seal, next));
        }
        Ok(())
    }
}

struct Refusing {
    core: ReferenceIntegrator,
    calls: Cell<u64>,
}

impl CoupledSolver for Refusing {
    fn resolution(&self) -> DeclaredResolution {
        self.core.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.core.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.calls.set(self.calls.get() + 1);
        if ticket.attempt() == 0 && self.calls.get().is_multiple_of(4) {
            return Err(ticket.refuse(NumericalRefusal::IterationLimit));
        }
        self.core.solve(problem, ticket)
    }
}

type Steps = Vec<(Interval, bool)>;

fn run<'m>(
    mut sess: Session<'m, Running>,
    end: u64,
    steps: &mut Steps,
    retries: &mut u32,
) -> Session<'m, Running> {
    while sess.record().accepted().time() < SimTime::from_ns(end) {
        let (start, beat) = (
            sess.record().accepted().time(),
            sess.record().accepted().modes().to_vec(),
        );
        let mut step = sess.step();
        sess = loop {
            match step {
                Step::Accepted(next, _) => break next,
                Step::Refused(r) => {
                    *retries += 1;
                    step = r.retry();
                }
                Step::Faulted(f) => panic!("faulted: {:?}", f.fault()),
            }
        };
        let acc = sess.record().accepted();
        steps.push((
            Interval::new(start, acc.time()).unwrap(),
            acc.modes() != beat.as_slice(),
        ));
    }
    sess
}

fn admitted<'m>(
    b: &'m CompiledBody,
    c: &'m dyn CoupledSolver,
    s: &'m dyn HistoryStore,
) -> Session<'m, Running> {
    admit_fixture(b, packet(b), boundary(), c, s).expect("adm")
}

fn edges(view: &ConservationView<'_>) -> Result<Steps, CheckpointError> {
    let [(rhythm, phase)] = view.rhythms().collect::<Vec<_>>()[..] else {
        panic!("one rhythm")
    };
    assert_eq!(phase, Slot::from(named("phase")));
    let ord = view.in_time_order()?;
    ord.from(SimTime::from_ns(0))
        .map(|i| i.map(|(_, s)| (s.interval(), s.ends_on_edge(rhythm))))
        .collect()
}

#[test]
fn compile_refuses_a_rhythm_whose_phase_no_guard_resets_one_declared_twice_and_one_a_hazard_integrates() {
    for (decl, exp) in [
        (
            Declares::Unreset,
            CompileDefect::UnresetRhythm {
                phase: named("other"),
            },
        ),
        (
            Declares::PhaseTwice,
            CompileDefect::RhythmTwice {
                phase: named("phase"),
            },
        ),
        (
            Declares::HazardThenPlain,
            CompileDefect::HazardRhythm {
                phase: named("phase"),
            },
        ),
    ] {
        assert_eq!(metronome(decl).err(), Some(AdmissionError::Compile(exp)));
    }
    assert!(metronome(Declares::Phase).is_ok());
}

#[test]
fn each_edge_is_sealed_where_the_selected_landing_reset_the_phase_and_reads_back_from_every_link_and_a_resume()
 {
    let body = metronome(Declares::Phase).expect("compiled");
    let (core, store) = (ReferenceIntegrator::new(SECOND), Compacting::default());
    let (mut steps, mut retries) = (Steps::new(), 0);
    let sess = run(
        admitted(&body, &core, &store),
        CHECKPOINT,
        &mut steps,
        &mut retries,
    );
    let (saved, before) = (sess.checkpoint().expect("cp"), steps.len());
    let sess = run(sess, END, &mut steps, &mut retries);
    assert_eq!((retries, steps.iter().filter(|(_, e)| *e).count()), (0, EDGES));
    let cut = steps.iter().position(|(s, _)| s.end() == SimTime::from_ns(CUT));
    let at = |i: usize| (steps[i].0.start().nanoseconds(), steps[i].1);
    assert_eq!(
        cut.map(|c| (at(c), at(c + 1))),
        Some(((SECOND, false), (CUT, true)))
    );

    let view = sess.conservation();
    assert_eq!(edges(&view), Ok(steps.clone()));
    let mut newest: Vec<_> = view.newest_first().map(|s| s.unwrap().interval()).collect();
    newest.reverse();
    assert!(newest.iter().eq(steps.iter().map(|(s, _)| s)));

    let (given, held) = (store.given.borrow().clone(), store.held.borrow().clone());
    assert_eq!(given.len(), steps.len());
    assert!(
        held.iter()
            .zip(&given)
            .skip(1)
            .all(|((_, k), l)| k.len() < l.len())
    );

    let (fresh, again) = (ReferenceIntegrator::new(SECOND), Compacting::default());
    let whole = run(
        admitted(&body, &fresh, &again),
        END,
        &mut Steps::new(),
        &mut retries,
    );
    let mut later = steps[..before].to_vec();
    let res_s = Session::resume(&saved, sess.record().identity(), &body, &fresh, &store).expect("res");
    let resumed = run(res_s, END, &mut later, &mut retries);
    assert_eq!(later, steps);
    assert_eq!(edges(&resumed.conservation()), Ok(steps.clone()));
    assert_eq!(resumed.record().seal(), sess.record().seal());
    assert_eq!(whole.record().seal(), sess.record().seal());

    let seal = held[steps.iter().position(|(_, e)| *e).unwrap()].0;
    store.altered.set(Some(seal));
    assert_eq!(
        edges(&sess.conservation()),
        Err(CheckpointError::HistoryAltered { seal })
    );
}

#[test]
fn two_guards_that_reset_the_phase_in_one_firing_seal_one_edge() {
    let body = metronome(Declares::PhaseResetTwice).expect("compiled");
    let (core, store) = (ReferenceIntegrator::new(SECOND), Compacting::default());
    let mut p = packet(&body);
    p.start_mode(named("echo"), "tick", NOTE).unwrap();
    let (mut steps, mut retries) = (Steps::new(), 0);
    let sess = run(
        admit_fixture(&body, p, boundary(), &core, &store).unwrap(),
        END,
        &mut steps,
        &mut retries,
    );
    assert_eq!(steps.iter().filter(|(_, e)| *e).count(), EDGES);
    assert_eq!(edges(&sess.conservation()), Ok(steps));

    let single = metronome(Declares::Phase).expect("compiled");
    let refusing = Refusing {
        core: ReferenceIntegrator::new(SECOND),
        calls: Cell::new(0),
    };
    let rstore = Compacting::default();
    let (mut rs, mut rr) = (Steps::new(), 0);
    let rsess = run(admitted(&single, &refusing, &rstore), END, &mut rs, &mut rr);
    assert!(rr > 0 && rs.iter().filter(|(_, e)| *e).count() == EDGES);
    assert_eq!(edges(&rsess.conservation()), Ok(rs));
}

#[test]
fn a_body_that_declares_no_rhythm_writes_its_old_links_and_one_that_does_adds_its_edges_to_each() {
    let read = |declares| {
        let body = metronome(declares).expect("compiled");
        let (core, store) = (ReferenceIntegrator::new(SECOND), Compacting::default());
        let (mut steps, mut retries) = (Steps::new(), 0);
        let sess = run(admitted(&body, &core, &store), END, &mut steps, &mut retries);
        let view = sess.conservation();
        let shape = (
            view.basis().ids().count(),
            body.columns().len(),
            view.rhythms().len(),
        );
        let kept: Vec<usize> = store.held.borrow().iter().map(|(_, k)| k.len()).collect();
        let raw: Vec<usize> = store.given.borrow().iter().map(Vec::len).collect();
        (steps, shape, raw, kept)
    };
    let (steps, shape, raw, kept) = read(Declares::Phase);
    let (plain, (qs, cols, none), praw, pkept) = read(Declares::Nothing);
    assert_eq!((shape, none, &steps), ((qs, cols, 1), 0, &plain));
    let whole = 2 * 32 + 2 * 8 + 2 * 16 * (3 * qs + 2 * cols);
    assert!(praw.iter().all(|&r| r == whole));
    for at in 0..steps.len() {
        assert_eq!(
            (raw[at] - praw[at], kept[at] - pkept[at]),
            (32, if at == 0 { 32 } else { 16 })
        );
    }
}
