mod replay_cores;

use core::cell::{Cell, RefCell};
use ng_contract::*;
use ng_record::*;
use ng_validate::*;
use replay_cores::{
    ActsOnACut, ClipsAt, CountsInACell, KeepsACache, KeepsACount, KeepsTheDigest, MarksItsFirstSteps,
    ReadsPastTheBreakpoint, ReadsTheHostClock, RefreshesASixth, RefusesByHash, RefusesOne,
    RestartsAfterAJump, ScriptedClock, Seen, ShowsAt,
};

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
const RAW_DIGEST: core::ops::Range<usize> = 8..40;
const HEADER: usize = 128;
const GATES: [ReplayGate; 6] = [
    ReplayGate::Pace,
    ReplayGate::Resume,
    ReplayGate::LateAdmission,
    ReplayGate::Rewind,
    ReplayGate::ExtraEvaluation,
    ReplayGate::NonPerturbation,
];
const STATED: [(&str, f64); 12] = [
    ("clock cosine", 0.0),
    ("clock sine", 1.0),
    ("sleep", 0.0),
    ("void", 0.0),
    ("air", 307.0),
    ("radiant", 308.0),
    ("humidity", 0.15),
    ("air speed", 2.0),
    ("pressure", 765.0),
    ("oxygen", 0.4),
    ("carbon dioxide", 0.03),
    ("clothing", 0.9),
];

type Seeing = &'static RefCell<Vec<Seen>>;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn shared<T>(v: T) -> &'static T {
    Box::leak(Box::new(v))
}
fn at(s: u64) -> SimTime {
    SimTime::from_ns(s * SECOND)
}
fn start() -> [Measure<Water>; 2] {
    [measure(500_500.0), measure(499_500.0)]
}
fn at_rest() -> [Measure<Water>; 2] {
    [measure(1_000.0), measure(1_000.0)]
}
fn delivery(id: &'static [u8], from: u64, to: u64) -> Delivery {
    Delivery {
        id,
        from: at(from),
        to: at(to),
        amount: measure(100.0),
    }
}
fn delivering(d: Vec<Delivery>, end: u64) -> TwoReservoirs {
    TwoReservoirs::delivering(start(), d)
        .expect("body")
        .until(at(end))
}
fn at_rest_with(d: Vec<Delivery>) -> TwoReservoirs {
    TwoReservoirs::delivering(at_rest(), d)
        .expect("body")
        .until(at(12_000))
}
fn busy() -> TwoReservoirs {
    let off = Delivery {
        id: b"off the grid",
        from: SimTime::from_ns(45 * SECOND + 500_000_000),
        to: at(70),
        amount: measure(40.0),
    };
    delivering(
        vec![delivery(b"first", 30, 90), delivery(b"beside it", 30, 60), off],
        120,
    )
}
fn input_id(id: &[u8]) -> InputId {
    InputId::new(Digest::of_canonical(id))
}
fn branch_id(id: &[u8]) -> BranchId {
    BranchId::new(Digest::of_canonical(id))
}
fn water(id: &[u8], from: SimTime, to: SimTime, amount: f64) -> BoundaryEvent {
    let w = WaterDelivery {
        boundary: "exterior",
        amount: measure(amount),
        ends: to,
    };
    BoundaryEvent::new(input_id(id), from, BoundaryInput::Water(w))
}
fn auth_event(ev: BoundaryEvent) -> AuthorizedInput {
    AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a command"), ev)
}
fn authorized(id: &[u8], from: u64, to: u64) -> AuthorizedInput {
    auth_event(water(id, at(from), at(to), 100.0))
}
fn reference(ns: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(ns)
}
fn ref8() -> ReferenceIntegrator {
    reference(8 * SECOND)
}
fn missing(gate: ReplayGate) -> Option<ReplayFailure> {
    Some(ReplayFailure::MissingEvidence { gate })
}
fn diverged(gate: ReplayGate, s: u64) -> Option<ReplayFailure> {
    Some(ReplayFailure::Diverged {
        gate,
        first_divergence: at(s),
    })
}
fn run_gate<C: ReplayCase, F: CoreFactory>(
    gate: ReplayGate,
    case: &C,
    cores: &F,
) -> Result<GateEvidence, ReplayFailure> {
    let clk = script();
    replay_gate(gate, case, cores, &plan(&clk))
}
fn run_resume<C: ReplayCase, F: CoreFactory>(
    re: u64,
    case: &C,
    cores: &F,
) -> Result<GateEvidence, ReplayFailure> {
    let clk = script();
    replay_gate(
        ReplayGate::Resume,
        case,
        cores,
        &ReplayPlan {
            resume_every: re,
            ..plan(&clk)
        },
    )
}
fn res_err<S: CoupledSolver, H: HistoryStore>(
    cp: &Checkpoint,
    id: &RunIdentity,
    body: &CompiledBody,
    core: &S,
    store: &H,
) -> Option<CheckpointError> {
    Session::resume(cp, id, body, core, store).err()
}
fn refused_past_the_input() -> ReferenceIntegrator {
    reference(16 * SECOND).with_scales(ErrorScales::uniform(measure(0.1), measure(0.0)).expect("sc"))
}
fn script() -> ScriptedClock {
    ScriptedClock::new(vec![
        0,
        0,
        5 * SECOND,
        5 * SECOND,
        7 * SECOND,
        900 * SECOND,
        90_000 * SECOND,
    ])
}
fn plan(clock: &ScriptedClock) -> ReplayPlan<'_> {
    ReplayPlan {
        clock,
        simulated_per_wall: 1,
        chunks: vec![3 * SECOND, 11 * SECOND + 1, SECOND / 2],
        resume_every: 5,
        chance: None,
    }
}
fn advance(session: Session<'_, Running>) -> Session<'_, Running> {
    let mut attempt = session.step();
    loop {
        attempt = match attempt {
            Step::Accepted(s, _) => return s,
            Step::Refused(s) => s.retry(),
            Step::Faulted(st) => panic!("faulted: {:?}", st.fault()),
        };
    }
}
fn to(mut s: Session<'_, Running>, end: SimTime) -> Session<'_, Running> {
    while s.record().accepted().time() < end {
        s = advance(s);
    }
    s
}
fn seals(mut s: Session<'_, Running>, end: SimTime) -> Vec<(SimTime, Seal)> {
    let mut rows = vec![(s.record().accepted().time(), s.record().seal())];
    while s.record().accepted().time() < end {
        s = advance(s);
        rows.push((s.record().accepted().time(), s.record().seal()));
    }
    rows
}
fn saved_at(s: Session<'_, Running>, head: SimTime) -> (Session<'_, Running>, Checkpoint) {
    let s = to(s, head);
    let saved = s.checkpoint().expect("saved");
    (s, saved)
}
fn resealed(mut bytes: Vec<u8>) -> Checkpoint {
    let raw = Digest::of_canonical(&bytes[RAW_DIGEST.end..]);
    bytes[RAW_DIGEST].copy_from_slice(raw.as_bytes());
    Checkpoint::from_bytes(bytes)
}
fn reader(span_ns: u64, refuses_over_ns: u64, seen: Seeing) -> ReadsPastTheBreakpoint {
    ReadsPastTheBreakpoint {
        inner: reference(8 * SECOND),
        span_ns,
        refuses_over_ns,
        seen,
    }
}
fn refusing(cut: u64, seen: Seeing) -> RefusesOne {
    let iv = Interval::new(at(0), at(cut)).expect("iv");
    RefusesOne {
        inner: reference(8 * SECOND),
        interval: iv,
        later_ns: 8 * SECOND,
        seen,
    }
}
fn counting(interval: u64) -> impl Fn() -> KeepsACache {
    move || KeepsACache {
        interval_ns: interval * SECOND,
        steps: Cell::new(0),
    }
}
fn two_callers(first: Vec<SimTime>, later: Vec<SimTime>) -> impl Fn() -> ClipsAt {
    let calls = Cell::new(0);
    move || {
        let outputs = if calls.get() == 0 {
            first.clone()
        } else {
            later.clone()
        };
        calls.set(calls.get() + 1);
        ClipsAt {
            inner: reference(8 * SECOND),
            outputs,
        }
    }
}

#[derive(Default, Clone)]
struct Store {
    links: RefCell<Vec<(Digest, Vec<u8>)>>,
}
impl Store {
    fn replace(&self, seal: Digest, link: Vec<u8>) {
        let mut links = self.links.borrow_mut();
        links.retain(|k| k.0 != seal);
        links.push((seal, link));
    }
    fn without(&self, seal: Digest) -> Self {
        let s = self.clone();
        s.links.borrow_mut().retain(|k| k.0 != seal);
        s
    }
    fn link(&self, idx: usize) -> (Digest, Vec<u8>) {
        self.links.borrow()[idx].clone()
    }
}
impl HistoryStore for Store {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.links
            .borrow()
            .iter()
            .find(|k| k.0 == *seal)
            .map(|k| k.1.clone())
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.replace(seal, link.to_vec());
        Ok(())
    }
}

#[derive(Default)]
struct Recording {
    offered: RefCell<Vec<Digest>>,
    kept: RefCell<Vec<(Digest, Vec<u8>)>>,
    refusing: Cell<bool>,
}
impl Recording {
    fn kept(&self) -> Vec<Digest> {
        self.kept.borrow().iter().map(|l| l.0).collect()
    }
}
impl HistoryStore for Recording {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.kept
            .borrow()
            .iter()
            .find(|l| l.0 == *seal)
            .map(|l| l.1.clone())
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.offered.borrow_mut().push(seal);
        if self.refusing.get() {
            return Err(CheckpointError::StoreFailed { seal });
        }
        self.kept.borrow_mut().push((seal, link.to_vec()));
        Ok(())
    }
}

struct AdmittedAt {
    inner: TwoReservoirs,
    origin: SimTime,
}
impl AdmittedAt {
    fn session<'m>(
        &'m self,
        core: &'m dyn CoupledSolver,
        events: Vec<BoundaryEvent>,
        store: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        let body = self.body();
        let req = InitializationRequest::at(self.origin);
        let sys = body.initialization(self.inner.other_values()?, BoundaryPort::new(events)?, req)?;
        let res = core.resolution();
        let ws = sys.workspace();
        let origin = sys.admit(ws, MethodHistory::new(res.policy(), self.origin, Vec::new()))?;
        let id = RunIdentity::new(
            body.model_hash(),
            origin.packet_hash(),
            Seed::new([1, 2, 3, 4]),
            res,
        );
        Ok(Session::admit(body, core, origin, id, store)?)
    }
}
impl ReplayCase for AdmittedAt {
    fn body(&self) -> &CompiledBody {
        self.inner.body()
    }
    fn end(&self) -> SimTime {
        self.inner.end()
    }
    fn events(&self) -> Result<Vec<BoundaryEvent>, AdmissionError> {
        self.inner.events()
    }
    fn admit<'m>(
        &'m self,
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        self.session(c, self.events()?, s)
    }
    fn admit_withheld<'m>(
        &'m self,
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        self.session(c, Vec::new(), s)
    }
}

struct WithholdsNothing(TwoReservoirs);
impl ReplayCase for WithholdsNothing {
    fn body(&self) -> &CompiledBody {
        self.0.body()
    }
    fn end(&self) -> SimTime {
        self.0.end()
    }
    fn events(&self) -> Result<Vec<BoundaryEvent>, AdmissionError> {
        self.0.events()
    }
    fn admit<'m>(
        &'m self,
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        self.0.admit(c, s)
    }
    fn admit_withheld<'m>(
        &'m self,
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        self.0.admit(c, s)
    }
}

struct FaultsAt {
    inner: ReferenceIntegrator,
    at: SimTime,
}
impl CoupledSolver for FaultsAt {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() == self.at {
            return Err(t.mismatch().into());
        }
        self.inner.solve(p, t)
    }
}

#[test]
fn every_gate_passes_the_reference_core_with_one_set_of_digests() {
    let store = MemoryStore::default();
    for case in [delivering(vec![delivery(b"input", 2_000, 6_000)], 7_000), busy()] {
        let clock = script();
        let pl = ReplayPlan {
            resume_every: 100,
            ..plan(&clock)
        };
        let ev = replay_gates(&case, &|| reference(8 * SECOND), &pl).expect("every gate");
        let core = reference(8 * SECOND);
        let run = case
            .admit(&core, &store)
            .expect("admitted")
            .record()
            .identity()
            .digest();
        assert_eq!(ev.run(), run);
        let ref_d = to(case.admit(&core, &store).expect("admitted"), case.end())
            .record()
            .digests();
        assert_ne!(
            ref_d.applied,
            case.admit(&core, &store)
                .expect("admitted")
                .record()
                .digests()
                .applied
        );
        for g in GATES {
            let of = ev.of(g);
            assert_eq!((of.gate(), of.run()), (g, run));
            assert!(of.runs().len() >= 2);
            assert_eq!(of.runs()[0], ref_d);
        }
        let watched = ev.of(ReplayGate::Pace).observed()[0];
        for g in [
            ReplayGate::Pace,
            ReplayGate::Resume,
            ReplayGate::LateAdmission,
            ReplayGate::Rewind,
        ] {
            let obs = ev.of(g).observed();
            assert_eq!(obs.len(), ev.of(g).runs().len());
            assert!(obs.iter().all(|d| *d == watched));
        }
        for g in [ReplayGate::Pace, ReplayGate::LateAdmission, ReplayGate::Rewind] {
            assert!(ev.of(g).runs().iter().all(|r| *r == ref_d));
        }
    }
}

#[test]
fn a_withheld_start_that_already_holds_its_inputs_fails_late_admission() {
    let clock = script();
    let cores = || reference(8 * SECOND);
    replay_gate(ReplayGate::LateAdmission, &busy(), &cores, &plan(&clock)).expect("late");
    let err = replay_gate(
        ReplayGate::LateAdmission,
        &WithholdsNothing(busy()),
        &cores,
        &plan(&clock),
    );
    assert!(matches!(err, Err(ReplayFailure::NoLateBoundary { .. })));
}

#[test]
fn an_input_a_case_lists_twice_arrives_once_and_passes_late_admission() {
    let clock = script();
    let cores = || reference(8 * SECOND);
    let twice = delivering(
        vec![delivery(b"repeat", 30, 90), delivery(b"repeat", 30, 90)],
        120,
    );
    let once = delivering(vec![delivery(b"repeat", 30, 90)], 120);
    let ev2 = replay_gate(ReplayGate::LateAdmission, &twice, &cores, &plan(&clock)).expect("one");
    let ev1 = replay_gate(ReplayGate::LateAdmission, &once, &cores, &plan(&clock)).expect("one");
    assert_eq!(ev2.runs(), ev1.runs());
}

#[test]
fn a_core_that_keeps_a_cache_outside_its_continuation_fails_resume_and_rewind() {
    let case = delivering(vec![delivery(b"input", 40, 60)], 100);
    let cores = || KeepsACache {
        interval_ns: 12 * SECOND,
        steps: Cell::new(0),
    };
    let clock = script();
    for g in [ReplayGate::Resume, ReplayGate::Rewind] {
        let err = replay_gate(g, &case, &cores, &plan(&clock));
        assert!(matches!(err, Err(ReplayFailure::Diverged { gate, .. }) if gate == g));
    }
}

#[test]
fn a_core_that_clips_at_caller_output_times_fails_every_gate() {
    let case = delivering(vec![delivery(b"input", 40, 60)], 100);
    let clock = script();
    let out = vec![SimTime::from_ns(19 * SECOND + 7)];
    for g in GATES {
        let err = replay_gate(g, &case, &two_callers(Vec::new(), out.clone()), &plan(&clock));
        assert!(matches!(
            err,
            Err(ReplayFailure::Diverged { gate, first_divergence })
                if gate == g && first_divergence == out[0].min(at(24))
        ));
    }
    let clock = script();
    assert!(
        replay_gate(
            ReplayGate::Pace,
            &case,
            &two_callers(out.clone(), out),
            &plan(&clock)
        )
        .is_ok()
    );
}

#[test]
fn a_core_told_the_timeline_in_only_one_run_fails_late_admission() {
    let case = delivering(vec![delivery(b"input", 40, 60)], 100);
    let cores = two_callers(vec![at(20), at(30), at(35)], Vec::new());
    let clock = script();
    let err = replay_gate(ReplayGate::LateAdmission, &case, &cores, &plan(&clock)).err();
    let exp = ReplayFailure::Diverged {
        gate: ReplayGate::LateAdmission,
        first_divergence: at(20),
    };
    assert_eq!(err, Some(exp));
}

#[test]
fn a_core_that_reads_the_host_clock_fails_pace() {
    let case = delivering(vec![delivery(b"input", 40, 60)], 100);
    let clock = shared(ScriptedClock::new(vec![0, 7, 19, 101, 90_000 * SECOND]));
    let cores = move || ReadsTheHostClock {
        inner: reference(8 * SECOND),
        clock,
    };
    let pl = ReplayPlan {
        clock,
        simulated_per_wall: 1,
        chunks: vec![SECOND],
        resume_every: 5,
        chance: None,
    };
    assert!(matches!(
        replay_gate(ReplayGate::Pace, &case, &cores, &pl),
        Err(ReplayFailure::Diverged { .. })
    ));
}

#[test]
fn a_core_that_tries_to_read_past_the_breakpoint_fails_late_admission() {
    let case = delivering(vec![delivery(b"input", 2_000, 6_000)], 12_000);
    let clock = script();
    let ref_c = || reader(1 << 50, 8 * SECOND, shared(RefCell::default()));
    let err = replay_gate(ReplayGate::LateAdmission, &case, &ref_c, &plan(&clock));
    assert!(matches!(
        err,
        Err(ReplayFailure::Faulted { gate: ReplayGate::LateAdmission, fault })
            if fault.kind() == EngineFaultKind::NoAdmissibleStep
    ));
    let pass_c = || reader(1 << 50, u64::MAX, shared(RefCell::default()));
    let err2 = replay_gate(ReplayGate::LateAdmission, &case, &pass_c, &plan(&clock));
    assert!(matches!(err2, Err(ReplayFailure::NoLateBoundary { .. })));
}

#[test]
fn a_core_that_acts_on_a_cut_it_read_has_no_late_boundary() {
    let case = at_rest_with(vec![delivery(b"input", 2_000, 6_000)]);
    let cores = || ActsOnACut {
        span_ns: 1 << 50,
        read: Cell::new(None),
    };
    let clock = script();
    let err = replay_gate(ReplayGate::LateAdmission, &case, &cores, &plan(&clock));
    assert!(matches!(err, Err(ReplayFailure::NoLateBoundary { .. })));
}

fn tickets_until_the_fault(
    case: &TwoReservoirs,
    span_ns: u64,
    refuses_over_ns: u64,
) -> (Vec<Seen>, EngineFault) {
    let store = MemoryStore::default();
    let seen = shared(RefCell::default());
    let core = reader(span_ns, refuses_over_ns, seen);
    let mut attempt = case.admit(&core, &store).expect("admitted").step();
    loop {
        attempt = match attempt {
            Step::Accepted(..) => panic!("no fault"),
            Step::Refused(s) => s.retry(),
            Step::Faulted(st) => return (seen.take(), *st.fault()),
        };
    }
}

#[test]
fn pace_breakpoint_fence_and_enqueue_laws() {
    let store = MemoryStore::default();
    let c8 = reference(8 * SECOND);

    let short = TwoReservoirs::delivering(start(), Vec::new())
        .expect("body")
        .until(SimTime::from_ns(1));
    for g in [ReplayGate::Resume, ReplayGate::Rewind] {
        let ev = run_gate(g, &short, &ref8).expect("ok");
        assert_eq!(ev.observed().len(), ev.runs().len());
    }

    let origin_case = AdmittedAt {
        inner: delivering(vec![delivery(b"past zero", 104, 106)], 110),
        origin: at(100),
    };
    let clk10 = ScriptedClock::new((0..=10).map(|e| e * SECOND).collect());
    assert!(
        replay_gate(
            ReplayGate::Pace,
            &origin_case,
            &|| reference(SECOND),
            &plan(&clk10)
        )
        .is_ok()
    );

    let c18 = delivering(vec![delivery(b"input", 18, 118)], 60);
    let rpi = refused_past_the_input();
    let heads: Vec<u64> = seals(c18.admit(&rpi, &store).unwrap(), c18.end())
        .iter()
        .map(|r| r.0.nanoseconds() / SECOND)
        .collect();
    assert_eq!(heads, [0, 8, 16, 18, 34, 50, 66]);
    assert_eq!(
        run_gate(ReplayGate::LateAdmission, &c18, &refused_past_the_input)
            .unwrap()
            .runs()
            .len(),
        2
    );
    let mut late = to(c18.admit_withheld(&rpi, &store).unwrap(), at(16));
    assert_eq!(late.record().accepted().time(), at(16));
    late.enqueue(authorized(b"input", 18, 118)).unwrap();
    assert_eq!(
        seals(late, c18.end()),
        seals(c18.admit(&rpi, &store).unwrap(), c18.end())[2..]
    );

    let c16 = delivering(vec![delivery(b"input", 16, 116)], 60);
    let mut late16 = to(c16.admit_withheld(&c8, &store).unwrap(), at(16));
    late16.enqueue(authorized(b"input", 16, 116)).unwrap();
    let known16 = to(c16.admit(&c8, &store).unwrap(), at(16));
    assert_eq!(late16.record().seal(), known16.record().seal());
    assert_eq!(seals(late16, c16.end()), seals(known16, c16.end()));

    let c_two = delivering(vec![delivery(b"later", 40, 50), delivery(b"sooner", 30, 50)], 60);
    let mut late24 = to(c_two.admit_withheld(&c8, &store).unwrap(), at(24));
    late24.enqueue(authorized(b"later", 40, 50)).unwrap();
    late24.enqueue(authorized(b"sooner", 30, 50)).unwrap();
    assert_eq!(
        late24.record().digests(),
        to(c_two.admit(&c8, &store).unwrap(), at(24)).record().digests()
    );

    let c40 = delivering(vec![delivery(b"input", 40, 60)], 100);
    for g in [ReplayGate::Resume, ReplayGate::Rewind] {
        assert!(
            run_gate(g, &c40, &|| KeepsACount {
                interval_ns: 12 * SECOND
            })
            .is_ok()
        );
    }

    let pace_ev = run_gate(ReplayGate::Pace, &busy(), &ref8).unwrap();
    assert_eq!(
        (pace_ev.clock(), pace_ev.runs().len()),
        (Some(ClockSource::Scripted), 3)
    );
    let short_clk = ScriptedClock::new(vec![0, 5 * SECOND]);
    assert_eq!(
        replay_gate(ReplayGate::Pace, &busy(), &ref8, &plan(&short_clk)).err(),
        missing(ReplayGate::Pace)
    );

    let clk = script();
    for (g, chunks, re) in [
        (ReplayGate::Pace, Vec::new(), 5),
        (ReplayGate::Pace, vec![SECOND, 0], 5),
        (ReplayGate::Resume, vec![SECOND], 0),
    ] {
        let pl = ReplayPlan {
            clock: &clk,
            simulated_per_wall: 1,
            chunks,
            resume_every: re,
            chance: None,
        };
        assert_eq!(replay_gate(g, &busy(), &ref8, &pl).err(), missing(g));
    }
    assert_eq!(
        run_gate(ReplayGate::LateAdmission, &delivering(Vec::new(), 100), &ref8).err(),
        missing(ReplayGate::LateAdmission)
    );

    let (span, over) = (1 << 50, 8 * SECOND);
    let (rd, flt) = tickets_until_the_fault(
        &delivering(vec![delivery(b"input", 2_000, 6_000)], 12_000),
        span,
        over,
    );
    assert_eq!(
        rd,
        tickets_until_the_fault(&delivering(Vec::new(), 12_000), span, over).0
    );
    assert_eq!((rd.len(), flt.kind()), (13, EngineFaultKind::NoAdmissibleStep));
    for (h, s) in rd.iter().enumerate() {
        assert_eq!(s.interval.length_ns(), span >> h);
    }

    let run_seen = |c: &TwoReservoirs| -> Vec<Seen> {
        let seen = shared(RefCell::default());
        let cr = ReadsPastTheBreakpoint {
            inner: refused_past_the_input(),
            span_ns: 16 * SECOND,
            refuses_over_ns: u64::MAX,
            seen,
        };
        to(c.admit(&cr, &store).unwrap(), at(18));
        seen.take()
    };
    let (kn, qt) = (run_seen(&c18), run_seen(&delivering(Vec::new(), 60)));
    assert_eq!((&kn[..qt.len()], kn.len()), (&qt[..], qt.len() + 1));
    let (passed, cut) = (qt[qt.len() - 1], kn[qt.len()]);
    assert!(passed.interval.end() > at(18));
    assert_eq!((cut.interval.end(), cut.attempt), (at(18), passed.attempt));

    let seen = shared(RefCell::default());
    let cr_cut = reader(span, u64::MAX, seen);
    let c_ar1 = at_rest_with(vec![delivery(b"input", 2_000, 6_000)]);
    let s_cut = advance(c_ar1.admit(&cr_cut, &store).unwrap());
    assert_eq!(s_cut.record().accepted().time(), at(2_000));
    let rd_cut = seen.take();
    assert_eq!(
        rd_cut.iter().map(|s| s.interval.length_ns()).collect::<Vec<_>>(),
        [span, 2_000 * SECOND]
    );
    assert_eq!((rd_cut[0].attempt, rd_cut[1].attempt), (0, 0));
    let c_ar0 = at_rest_with(Vec::new());
    let s_qt = advance(c_ar0.admit(&cr_cut, &store).unwrap());
    assert_eq!(
        (s_qt.record().accepted().time(), seen.take().len()),
        (SimTime::from_ns(span), 1)
    );

    assert!(
        run_gate(
            ReplayGate::LateAdmission,
            &delivering(vec![delivery(b"input", 5_000, 5_100)], 6_000),
            &|| KeepsTheDigest {
                interval_ns: 8 * SECOND
            },
        )
        .is_ok()
    );

    for (cut_s, retry_s) in [(5, 4), (7, 4), (3, 2)] {
        let sn = shared(RefCell::default());
        let cr = refusing(cut_s, sn);
        let c_cs = delivering(vec![delivery(b"input", cut_s, 100)], 200);
        let s = advance(c_cs.admit(&cr, &store).unwrap());
        let rd = sn.take();
        assert_eq!(
            rd.iter()
                .map(|x| x.interval.length_ns() / SECOND)
                .collect::<Vec<_>>(),
            [8, cut_s, retry_s]
        );
        assert_eq!((rd[2].attempt, s.record().accepted().time()), (1, at(retry_s)));
    }

    let cr6 = refusing(6, shared(RefCell::default()));
    let c6_200 = delivering(vec![delivery(b"input", 6, 100)], 200);
    let mut s_f = advance(c6_200.admit(&cr6, &store).unwrap());
    assert_eq!(
        (s_f.record().accepted().time(), s_f.record().earliest_stamp()),
        (at(4), at(6))
    );
    assert_eq!(
        s_f.enqueue(auth_event(water(b"behind", at(5), at(100), 1.0)))
            .err(),
        Some(AdmissionError::EventBeforeFence {
            id: input_id(b"behind"),
            fence: at(6)
        })
    );
    s_f.enqueue(authorized(b"at the fence", 6, 100)).unwrap();

    let cr6_1 = RefusesOne {
        later_ns: SECOND,
        ..refusing(6, shared(RefCell::default()))
    };
    let s1 = advance(advance(c6_200.admit(&cr6_1, &store).unwrap()));
    assert_eq!(
        (s1.record().accepted().time(), s1.record().earliest_stamp()),
        (at(5), at(6))
    );
    let s2 = advance(s1);
    assert_eq!(s2.record().earliest_stamp(), at(6));
    let s3 = advance(s2);
    assert_eq!(
        (s3.record().accepted().time(), s3.record().earliest_stamp()),
        (at(7), at(7))
    );

    let cr6_m = refusing(6, shared(RefCell::default()));
    let kn_f = delivering(
        vec![delivery(b"input", 6, 100), delivery(b"at the fence", 6, 100)],
        40,
    );
    let c6_40 = delivering(vec![delivery(b"input", 6, 100)], 40);
    let mut s_lf = advance(c6_40.admit(&cr6_m, &store).unwrap());
    s_lf.enqueue(authorized(b"at the fence", 6, 100)).unwrap();
    assert_eq!(
        seals(s_lf, kn_f.end()),
        seals(kn_f.admit(&cr6_m, &store).unwrap(), kn_f.end())[1..]
    );

    let c5_200 = delivering(vec![delivery(b"input", 5, 100)], 200);
    let s_pub = advance(c5_200.admit(&c8, &store).unwrap());
    assert_eq!(
        (s_pub.record().accepted().time(), s_pub.record().earliest_stamp()),
        (at(5), at(5))
    );

    let empty100 = delivering(Vec::new(), 100);
    let mut s_enq = to(empty100.admit(&c8, &store).unwrap(), at(16));
    let (before_d, before_seal) = (s_enq.record().digests(), s_enq.record().seal());
    assert_eq!(
        s_enq.enqueue(authorized(b"back-dated", 15, 50)).err(),
        Some(AdmissionError::EventBeforeHead {
            id: input_id(b"back-dated")
        })
    );
    assert_eq!(s_enq.record().digests(), before_d);
    s_enq.enqueue(authorized(b"at the head", 16, 50)).unwrap();
    let after_d = s_enq.record().digests();
    assert_ne!(after_d.waiting, before_d.waiting);
    assert_eq!(
        RecordDigests {
            waiting: before_d.waiting,
            ..after_d
        },
        before_d
    );
    assert_eq!(
        (s_enq.record().seal(), s_enq.record().revision()),
        (before_seal, before_d.revision)
    );

    let mut s_adm = empty100.admit(&c8, &store).unwrap();
    assert_eq!(s_adm.record().earliest_stamp(), SimTime::from_ns(1));
    assert_eq!(
        s_adm.enqueue(authorized(b"at admission", 0, 50)).err(),
        Some(AdmissionError::EventBeforeFence {
            id: input_id(b"at admission"),
            fence: SimTime::from_ns(1)
        })
    );
    s_adm
        .enqueue(auth_event(water(b"just after", SimTime::from_ns(1), at(50), 1.0)))
        .unwrap();

    let mut s_id = to(empty100.admit(&c8, &store).unwrap(), at(16));
    let rec = s_id.enqueue(authorized(b"input", 20, 40)).unwrap();
    assert_eq!((rec.id(), rec.at()), (input_id(b"input"), at(20)));
    assert_eq!(s_id.enqueue(authorized(b"input", 20, 40)).unwrap(), rec);
    let mut s_id = to(s_id, at(48));
    let cmd2 = Digest::of_canonical(b"another command");
    let rep = AuthorizedInput::from_command_receipt(cmd2, water(b"input", at(20), at(40), 100.0));
    assert_eq!((rep.command(), s_id.enqueue(rep)), (cmd2, Ok(rec)));
    let s_end = to(s_id, at(60));
    let col = empty100.exterior().unwrap();
    let view = s_end.conservation();
    let seg = view.head().unwrap();
    let tot = f64::from_bits(seg.exchange(col).0.on(seg.interval()).unwrap()[1].bits()[0]);
    assert!((tot - 100.0).abs() < 1e-9);

    let c_kn = delivering(vec![delivery(b"known", 40, 50)], 100);
    let mut s_chk = to(c_kn.admit(&c8, &store).unwrap(), at(16));
    let unk = BoundaryEvent::new(
        input_id(b"unknown"),
        at(20),
        BoundaryInput::Water(WaterDelivery {
            boundary: "nowhere",
            amount: measure(1.0),
            ends: at(30),
        }),
    );
    for (ev, err) in [
        (
            water(b"known", at(40), at(55), 100.0),
            AdmissionError::InputConflict {
                id: input_id(b"known"),
            },
        ),
        (
            water(b"empty", at(30), at(30), 1.0),
            AdmissionError::EmptyDelivery {
                id: input_id(b"empty"),
            },
        ),
        (
            water(b"negative", at(30), at(40), -1.0),
            AdmissionError::NegativeDelivery {
                id: input_id(b"negative"),
            },
        ),
        (
            water(b"unbounded", at(30), SimTime::from_ns(30 * SECOND + 1), f64::MAX),
            AdmissionError::UnboundedDelivery {
                id: input_id(b"unbounded"),
            },
        ),
        (unk, AdmissionError::UnknownBoundary { name: "nowhere" }),
    ] {
        assert_eq!(s_chk.enqueue(auth_event(ev)).err(), Some(err));
    }
}

fn trailer_offset(bytes: &[u8]) -> usize {
    let img = u64::from_be_bytes(*bytes[HEADER..].first_chunk().unwrap()) as usize;
    let br = HEADER + 8 + img;
    let forks = u64::from_be_bytes(*bytes[br + 32..].first_chunk().unwrap()) as usize;
    let op = br + 32 + 8 + forks * 48;
    let op_cnt = u64::from_be_bytes(*bytes[op..].first_chunk().unwrap()) as usize;
    op + 8 + op_cnt * 16 + 32
}

fn relinked(store: &Store, saved: &Checkpoint, image: &[u8], chunk: &[u8]) -> (Digest, Checkpoint) {
    let (_, link) = store.link(0);
    let rev = u64::from_be_bytes(*saved.as_bytes()[80..].first_chunk().unwrap());
    let mut chained = link[..32].to_vec();
    chained.extend_from_slice(&rev.to_be_bytes());
    chained.extend_from_slice(image);
    chained.extend_from_slice(Digest::for_record(chunk, RecordHash::Blake2b).as_bytes());
    let seal = Digest::for_record(&chained, RecordHash::Blake2b);
    let stored = [&link[..32], image, chunk].concat();
    store.replace(seal, stored.clone());
    let raw = saved.as_bytes();
    let tr = trailer_offset(raw);
    let mut named = raw[..tr + 8].to_vec();
    named.extend_from_slice(&(stored.len() as u64).to_be_bytes());
    named.extend_from_slice(&stored);
    let named_len = (named.len() - HEADER) as u64;
    named[40..48].copy_from_slice(&named_len.to_be_bytes());
    named[88..120].copy_from_slice(seal.as_bytes());
    (seal, resealed(named))
}

fn with_first_ordinal(saved: &Checkpoint, ordinal: u64, body: &CompiledBody) -> Checkpoint {
    let mut bytes = saved.as_bytes().to_vec();
    let amounts = body
        .rows()
        .iter()
        .filter(|r| matches!(r.kind(), RowKind::Amount { .. }))
        .count();
    let coords = body.rows().len() - amounts;
    let lists = 8 + 16 * amounts + 8 + 8 + 8 * coords + 8 + 8 + 8;
    let pos = HEADER + 8 + 8 + "ng-contract image 1".len() + 8 + lists;
    bytes[pos..pos + 8].copy_from_slice(&ordinal.to_be_bytes());
    resealed(bytes)
}

#[test]
fn checkpoint_resume_tamper_and_store_laws() {
    let c8 = reference(8 * SECOND);
    let fresh = reference(8 * SECOND);
    let b_case = busy();
    let st = Store::default();
    let (sess, sv) = saved_at(b_case.admit(&c8, &st).unwrap(), at(40));
    assert_eq!(sv.as_bytes(), sess.checkpoint().unwrap().as_bytes());
    let id = sess.record().identity();
    let from_b = Checkpoint::from_bytes(sv.as_bytes().to_vec());
    let res = Session::resume(&from_b, id, b_case.body(), &fresh, &st).unwrap();
    assert_eq!(res.checkpoint().unwrap().as_bytes(), sv.as_bytes());
    assert_eq!(
        (
            res.record().seal(),
            res.record().digests(),
            res.record().revision()
        ),
        (
            sess.record().seal(),
            sess.record().digests(),
            sess.record().revision()
        )
    );
    assert_eq!(
        (res.conservation().span(), res.conservation().seal()),
        (sess.conservation().span(), sess.conservation().seal())
    );
    assert_eq!(seals(res, b_case.end()), seals(sess, b_case.end()));

    let st0 = Store::default();
    let s0 = b_case.admit(&c8, &st0).unwrap();
    let sv0 = s0.checkpoint().unwrap();
    assert!(st0.links.borrow().is_empty());
    let r0 = Session::resume(&sv0, s0.record().identity(), b_case.body(), &c8, &st0).unwrap();
    assert_eq!(r0.record().digests(), s0.record().digests());

    let st_w = Store::default();
    let w_case = delivering(Vec::new(), 100);
    let mut sw = to(w_case.admit(&c8, &st_w).unwrap(), at(16));
    sw.enqueue(authorized(b"input", 40, 60)).unwrap();
    let sv_w = sw.checkpoint().unwrap();
    let rw = Session::resume(&sv_w, sw.record().identity(), w_case.body(), &c8, &st_w).unwrap();
    assert_eq!(rw.record().digests(), sw.record().digests());
    assert_eq!(seals(rw, w_case.end()), seals(sw, w_case.end()));

    let st_e = Store::default();
    let e_case = delivering(vec![delivery(b"input", 8, 16)], 100);
    let (se, sv_e) = saved_at(e_case.admit(&c8, &st_e).unwrap(), at(16));
    assert_eq!(se.record().accepted().time(), at(16));
    let re = Session::resume(&sv_e, se.record().identity(), e_case.body(), &c8, &st_e).unwrap();
    assert_eq!(advance(re).record().digests(), advance(se).record().digests());

    let st_f = Store::default();
    let cr6 = refusing(6, shared(RefCell::default()));
    let f_case = delivering(vec![delivery(b"input", 6, 100)], 200);
    let sf = advance(f_case.admit(&cr6, &st_f).unwrap());
    let rf = Session::resume(
        &sf.checkpoint().unwrap(),
        sf.record().identity(),
        f_case.body(),
        &cr6,
        &st_f,
    )
    .unwrap();
    assert_eq!(rf.record().earliest_stamp(), at(6));

    let p_case = delivering(vec![delivery(b"input", 8, 16)], 40);
    let st_p = Store::default();
    let (sp, sv_p) = saved_at(p_case.admit(&c8, &st_p).unwrap(), p_case.end());
    let pid = sp.record().identity();
    let pbody = p_case.body();
    let raw = sv_p.as_bytes();
    for pos in 0..raw.len() {
        let mut b = raw.to_vec();
        b[pos] ^= 0x10;
        let err = Session::resume(&Checkpoint::from_bytes(b), pid, pbody, &c8, &st_p).err();
        assert!(matches!(
            err,
            Some(
                CheckpointError::Corrupt
                    | CheckpointError::UnknownFormat
                    | CheckpointError::Truncated
                    | CheckpointError::TrailingContent
            )
        ));
    }
    let ref_err = |b: Vec<u8>| Session::resume(&Checkpoint::from_bytes(b), pid, pbody, &c8, &st_p).err();
    assert_eq!(
        ref_err(raw[..HEADER - 1].to_vec()),
        Some(CheckpointError::Truncated)
    );
    assert_eq!(
        ref_err(raw[..raw.len() - 1].to_vec()),
        Some(CheckpointError::Truncated)
    );
    let mut long = raw.to_vec();
    long.push(0);
    assert_eq!(ref_err(long), Some(CheckpointError::TrailingContent));
    let mut foreign = raw.to_vec();
    foreign[0] ^= 1;
    assert_eq!(ref_err(foreign), Some(CheckpointError::UnknownFormat));
    let mut flipped = raw.to_vec();
    flipped[HEADER] ^= 1;
    assert_eq!(ref_err(flipped), Some(CheckpointError::Corrupt));
    let mut unstated = raw.to_vec();
    unstated[HEADER - 1] = 2;
    assert_eq!(
        Session::resume(&resealed(unstated), pid, pbody, &c8, &st_p).err(),
        Some(CheckpointError::UnknownFormat)
    );
    let mut stated = raw.to_vec();
    stated[40..48].copy_from_slice(&u64::MAX.to_be_bytes());
    assert_eq!(ref_err(stated), Some(CheckpointError::Truncated));

    let c4 = reference(4 * SECOND);
    let other_run = RunIdentity::new(
        pid.model(),
        pid.packet(),
        Seed::new([9, 9, 9, 9]),
        c4.resolution(),
    );
    let seeded = RunIdentity::new(
        pid.model(),
        pid.packet(),
        Seed::new([9, 9, 9, 9]),
        c8.resolution(),
    );
    let closed = TwoReservoirs::closed().unwrap();
    for err in [
        res_err(&sv_p, pid, pbody, &c4, &st_p),
        res_err(&sv_p, &other_run, pbody, &c4, &st_p),
        res_err(&sv_p, pid, closed.body(), &c8, &st_p),
        res_err(&sv_p, &seeded, pbody, &c8, &st_p),
    ] {
        assert_eq!(err, Some(CheckpointError::IdentityMismatch));
    }

    let (p_dig, p_earl) = (sp.record().digests(), sp.record().earliest_stamp());
    let img_len = u64::from_be_bytes(*raw[HEADER..].first_chunk().unwrap()) as usize;
    let br_off = HEADER + 8 + img_len;
    for pos in HEADER..raw.len() {
        for fl in [0x01, 0x80] {
            let mut b = raw.to_vec();
            b[pos] ^= fl;
            match Session::resume(&resealed(b), pid, pbody, &c8, &st_p) {
                Ok(s) => {
                    assert!((br_off..br_off + 40).contains(&pos));
                    assert_eq!(
                        (s.record().digests(), s.record().earliest_stamp()),
                        (p_dig, p_earl)
                    );
                }
                Err(
                    CheckpointError::Malformed
                    | CheckpointError::SealMismatch
                    | CheckpointError::HistoryMissing { .. }
                    | CheckpointError::HistoryAltered { .. },
                ) => {}
                Err(e) => panic!("pos {pos}: {e:?}"),
            }
        }
    }

    let mut b_val = raw.to_vec();
    b_val[br_off - 16] ^= 1;
    assert!(matches!(
        res_err(&resealed(b_val), pid, pbody, &c8, &st_p),
        Some(CheckpointError::HistoryAltered { .. })
    ));

    let mut b_extra = raw.to_vec();
    b_extra.push(0);
    let extra_len = (b_extra.len() - HEADER) as u64;
    b_extra[40..48].copy_from_slice(&extra_len.to_be_bytes());
    assert_eq!(
        res_err(&resealed(b_extra), pid, pbody, &c8, &st_p),
        Some(CheckpointError::Malformed)
    );

    let mut word = 0x9E37_79B9_7F4A_7C15_u64;
    for len in (0..4_000).step_by(37) {
        let mut b = raw[..HEADER].to_vec();
        b[40..48].copy_from_slice(&(len as u64).to_be_bytes());
        for _ in 0..len {
            word ^= word << 13;
            word ^= word >> 7;
            word ^= word << 17;
            b.push(word as u8);
        }
        assert_eq!(
            res_err(&resealed(b), pid, pbody, &c8, &st_p),
            Some(CheckpointError::Malformed)
        );
    }

    let ec_case = ChanceCase::ectopy().unwrap();
    let c1 = reference(SECOND);
    let st_ec = Store::default();
    let s_ec = to(ec_case.admit(&c1, &st_ec).unwrap(), at(10));
    let forged = with_first_ordinal(&s_ec.checkpoint().unwrap(), 5, ec_case.body());
    assert_eq!(
        res_err(&forged, s_ec.record().identity(), ec_case.body(), &c1, &st_ec),
        Some(CheckpointError::SealMismatch)
    );

    let (seal0, link0) = st_p.link(0);
    assert_eq!(
        res_err(&sv_p, pid, pbody, &c8, &st_p.without(seal0)),
        Some(CheckpointError::HistoryMissing { seal: seal0 })
    );
    for (pos, len) in [(70, link0.len()), (40, link0.len()), (0, link0.len()), (70, 70)] {
        let ch = st_p.clone();
        let mut b = link0.clone();
        b[pos] ^= 1;
        b.truncate(len);
        ch.replace(seal0, b);
        assert_eq!(
            res_err(&sv_p, pid, pbody, &c8, &ch),
            Some(CheckpointError::HistoryAltered { seal: seal0 })
        );
    }
    for sh in [31, 63] {
        let ch = st_p.clone();
        ch.replace(seal0, vec![0; sh]);
        assert_eq!(
            res_err(&sv_p, pid, pbody, &c8, &ch),
            Some(CheckpointError::HistoryAltered { seal: seal0 })
        );
    }

    let c16 = delivering(vec![delivery(b"input", 8, 16)], 16);
    let st16 = Store::default();
    let (s16, sv16) = saved_at(c16.admit(&c8, &st16).unwrap(), at(8));
    let id16 = s16.record().identity();
    let (img16, good16) = (st16.link(0).1[32..64].to_vec(), st16.link(0).1[64..].to_vec());
    let mut long16 = good16.clone();
    long16.push(0);
    let empty_iv = [&good16[8..16], &good16[8..16], &good16[16..]].concat();
    let mut inf16 = good16.clone();
    inf16[16..24].copy_from_slice(&f64::INFINITY.to_bits().to_be_bytes());
    let (_, same16) = relinked(&st16, &sv16, &img16, &good16);
    assert!(Session::resume(&same16, id16, c16.body(), &c8, &st16).is_ok());
    for chk in [Vec::new(), long16, empty_iv, inf16] {
        let (sl, nm) = relinked(&st16, &sv16, &img16, &chk);
        assert_eq!(
            res_err(&nm, id16, c16.body(), &c8, &st16),
            Some(CheckpointError::HistoryAltered { seal: sl })
        );
    }
    let (_, bad_img) = relinked(&st16, &sv16, &[7; 32], &good16);
    assert_eq!(
        res_err(&bad_img, id16, c16.body(), &c8, &st16),
        Some(CheckpointError::SealMismatch)
    );
    let mut miss_op = sv16.as_bytes().to_vec();
    let op_end = trailer_offset(&miss_op) - 32;
    miss_op[op_end - 1] ^= 1;
    assert!(matches!(
        res_err(&resealed(miss_op), id16, c16.body(), &c8, &st16),
        Some(CheckpointError::HistoryAltered { .. })
    ));

    let c_op = delivering(Vec::new(), 40);
    let st_op = Store::default();
    let s_op = c_op.admit(&c8, &st_op).unwrap();
    let vals = c_op.body().conserved_basis().combinations().len();
    let mut b_op = s_op.checkpoint().unwrap().as_bytes().to_vec();
    let cnt_at = b_op.len() - 32 - 16 * vals - 8;
    b_op[cnt_at..cnt_at + 8].copy_from_slice(&(vals as u64 - 1).to_be_bytes());
    b_op.drain(cnt_at + 8..cnt_at + 24);
    let op_len = (b_op.len() - HEADER) as u64;
    b_op[40..48].copy_from_slice(&op_len.to_be_bytes());
    assert_eq!(
        res_err(
            &resealed(b_op),
            s_op.record().identity(),
            c_op.body(),
            &c8,
            &st_op
        ),
        Some(CheckpointError::Malformed)
    );

    let rec = Recording::default();
    let mut sr = c_op.admit(&c8, &rec).unwrap();
    sr.checkpoint().unwrap();
    let mut r_seals = Vec::new();
    while sr.record().accepted().time() < at(40) {
        sr = advance(sr);
        r_seals.push(sr.record().seal().digest());
        sr.checkpoint().unwrap();
    }
    assert_eq!(
        (r_seals.len(), &*rec.offered.borrow(), &rec.kept()),
        (5, &r_seals, &r_seals)
    );
    for p in rec.kept.borrow().windows(2) {
        assert_eq!(p[1].1[..32], *p[0].0.as_bytes());
    }

    let rec_ref = Recording::default();
    let cr5 = refusing(5, shared(RefCell::default()));
    let c5_200 = delivering(vec![delivery(b"input", 5, 100)], 200);
    let Step::Refused(s_rf) = c5_200.admit(&cr5, &rec_ref).unwrap().step() else {
        panic!("expected refused");
    };
    assert!(rec_ref.offered.borrow().is_empty());
    let Step::Accepted(_, rcpt) = s_rf.retry() else {
        panic!("expected accepted")
    };
    assert_eq!(rec_ref.kept(), [rcpt.seal().digest()]);

    let rec_fail = Recording::default();
    rec_fail.refusing.set(true);
    let sf0 = b_case.admit(&c8, &rec_fail).unwrap();
    sf0.checkpoint().unwrap();
    let sf1 = advance(sf0);
    let oldest = sf1.record().seal().digest();
    let sf40 = to(sf1, at(40));
    assert!(sf40.record().revision() > 1);
    assert_eq!(
        sf40.checkpoint().err(),
        Some(CheckpointError::StoreFailed { seal: oldest })
    );
    assert!(rec_fail.kept.borrow().is_empty());
    assert!(rec_fail.offered.borrow().iter().all(|s| *s == oldest));
    assert_eq!(rec_fail.offered.borrow().len() as u64, sf40.record().revision());

    let rec_fl = Recording::default();
    rec_fl.refusing.set(true);
    let mut sfl = b_case.admit(&c8, &rec_fl).unwrap();
    let mut hds = Vec::new();
    while sfl.record().revision() < 2 {
        sfl = advance(sfl);
        hds.push(sfl.record().seal().digest());
    }
    assert_eq!(
        sfl.checkpoint().err(),
        Some(CheckpointError::StoreFailed { seal: hds[0] })
    );
    rec_fl.refusing.set(false);
    let sfl = advance(sfl);
    hds.push(sfl.record().seal().digest());
    assert_eq!(rec_fl.kept(), hds);
    let r_fl = Session::resume(
        &sfl.checkpoint().unwrap(),
        sfl.record().identity(),
        b_case.body(),
        &fresh,
        &rec_fl,
    )
    .unwrap();
    assert_eq!(
        (r_fl.record().digests(), seals(r_fl, b_case.end())),
        (sfl.record().digests(), seals(sfl, b_case.end()))
    );
}

#[test]
fn rewind_latch_divergence_and_random_timeline_laws() {
    let c8 = reference(8 * SECOND);
    let b_case = busy();
    let st = Store::default();
    let (s40, sv40) = saved_at(b_case.admit(&c8, &st).unwrap(), at(40));
    let (f_rev, f_at, own_br) = (
        s40.record().revision(),
        s40.record().accepted().time(),
        s40.conservation().seal().branch,
    );
    assert_eq!(
        s40.rewind(&sv40, BranchId::new(own_br)).err(),
        Some(CheckpointError::BranchInUse)
    );
    let first = branch_id(b"first");
    let fk1 = s40.rewind(&sv40, first).unwrap();
    assert_eq!(fk1.rewind(&sv40, first).err(), Some(CheckpointError::BranchInUse));
    assert_eq!(
        fk1.rewind(&sv40, BranchId::new(own_br)).err(),
        Some(CheckpointError::BranchInUse)
    );

    let f_st = Store::default();
    let c16 = reference(16 * SECOND);
    let f_case = delivering(vec![delivery(b"first", 30, 90)], 120);
    let (f_run, f_bytes) = saved_at(f_case.admit(&c16, &f_st).unwrap(), at(32));
    assert_eq!(
        s40.rewind(&f_bytes, first).err(),
        Some(CheckpointError::IdentityMismatch)
    );
    assert_eq!(
        f_run.rewind(&sv40, first).err(),
        Some(CheckpointError::IdentityMismatch)
    );
    let p_case = delivering(vec![delivery(b"sibling", 16, 90)], 120);
    let (_, off_ch) = saved_at(p_case.admit(&c8, &st).unwrap(), at(40));
    assert_eq!(
        s40.rewind(&off_ch, first).err(),
        Some(CheckpointError::NotOnThisBranch)
    );

    let parent = to(s40, at(80));
    let before = parent.record().digests();
    let fork = parent.rewind(&sv40, branch_id(b"try again")).unwrap();
    assert_eq!(
        (
            fork.record().accepted().time(),
            fork.record().revision(),
            parent.record().digests()
        ),
        (f_at, f_rev, before)
    );
    let anc = fork.record().ancestry();
    assert_eq!(
        (anc.len(), anc[0].parent(), anc[0].revision(), anc[0].at()),
        (1, parent.conservation().seal().branch, f_rev, f_at)
    );
    assert_eq!(
        fork.conservation().seal().branch,
        Digest::of_canonical(b"try again")
    );
    let fork = to(fork, at(80));
    assert_eq!(
        (fork.record().seal(), fork.record().digests()),
        (parent.record().seal(), before)
    );
    let loaded = Session::resume(
        &fork.checkpoint().unwrap(),
        fork.record().identity(),
        b_case.body(),
        &c8,
        &st,
    )
    .unwrap();
    assert_eq!(loaded.record().ancestry(), fork.record().ancestry());

    let st_sib = Store::default();
    let c_e40 = delivering(Vec::new(), 40);
    let (s_sib, sv_sib) = saved_at(c_e40.admit(&c8, &st_sib).unwrap(), at(8));
    let mut sib = s_sib.rewind(&sv_sib, branch_id(b"sibling")).unwrap();
    sib.enqueue(auth_event(water(b"nothing", at(8), at(24), 0.0)))
        .unwrap();
    let (sib, par) = (to(sib, at(16)), to(s_sib, at(16)));
    assert_eq!(sib.record().digests().ledger, par.record().digests().ledger);
    assert_ne!(sib.record().seal(), par.record().seal());
    assert_eq!(
        par.rewind(&sib.checkpoint().unwrap(), branch_id(b"other")).err(),
        Some(CheckpointError::NotOnThisBranch)
    );

    let st_anc = Store::default();
    let s_anc = to(b_case.admit(&c8, &st_anc).unwrap(), at(16));
    let mid = s_anc.rewind(&s_anc.checkpoint().unwrap(), first).unwrap();
    let last = mid
        .rewind(&mid.checkpoint().unwrap(), branch_id(b"second"))
        .unwrap();
    assert_eq!(last.record().ancestry().len(), 2);
    assert_eq!(
        last.rewind(&last.checkpoint().unwrap(), first).err(),
        Some(CheckpointError::BranchInUse)
    );

    let st_tw = Store::default();
    let s_tw = to(b_case.admit(&c8, &st_tw).unwrap(), at(16));
    let tw_id = branch_id(b"twin");
    let tw_sv = to(s_tw.rewind(&s_tw.checkpoint().unwrap(), tw_id).unwrap(), at(24))
        .checkpoint()
        .unwrap();
    assert_eq!(
        to(s_tw, at(24)).rewind(&tw_sv, tw_id).err(),
        Some(CheckpointError::BranchInUse)
    );

    let cr_flt = FaultsAt {
        inner: reference(8 * SECOND),
        at: at(16),
    };
    let st_flt = Store::default();
    let s_flt = to(b_case.admit(&cr_flt, &st_flt).unwrap(), at(16));
    let earlier = Checkpoint::from_bytes(s_flt.checkpoint().unwrap().as_bytes().to_vec());
    let Step::Faulted(mut stopped) = s_flt.step() else {
        panic!("not faulted")
    };
    let rep = stopped.export().unwrap();
    assert_eq!(
        (rep.fault().kind(), rep.refusals()),
        (EngineFaultKind::BindingMismatch, stopped.refusals())
    );
    assert_eq!(
        Session::resume(
            rep.last_accepted(),
            stopped.record().identity(),
            b_case.body(),
            &cr_flt,
            &st_flt
        )
        .err(),
        Some(CheckpointError::Latched)
    );
    let rec_br = branch_id(b"recovered");
    let rec_s = stopped.recover(rep.last_accepted(), rec_br).unwrap();
    assert_eq!(
        (rec_s.record().accepted().time(), rec_s.record().ancestry().len()),
        (at(16), 1)
    );
    assert_eq!(
        rec_s.rewind(rep.last_accepted(), branch_id(b"another")).err(),
        Some(CheckpointError::Latched)
    );
    assert_eq!(rec_s.record().digests(), stopped.record().digests());
    assert_eq!(
        stopped.recover(&earlier, rec_br).unwrap().record().digests(),
        stopped.record().digests()
    );
    let stop_br = BranchId::new(stopped.conservation().seal().branch);
    assert_eq!(
        stopped.recover(&earlier, stop_br).err(),
        Some(CheckpointError::BranchInUse)
    );

    let st_cs = Store::default();
    let fresh = reference(8 * SECOND);
    let s_cs = to(b_case.admit(&c8, &st_cs).unwrap(), at(40));
    let sv_cs = s_cs.checkpoint().unwrap();
    let r_cs = Session::resume(
        &Checkpoint::from_bytes(sv_cs.as_bytes().to_vec()),
        s_cs.record().identity(),
        b_case.body(),
        &fresh,
        &st_cs,
    )
    .unwrap();
    let fk_cs = s_cs.rewind(&sv_cs, branch_id(b"fork")).unwrap();
    assert_eq!(
        (r_cs.record().digests(), fk_cs.record().digests()),
        (s_cs.record().digests(), s_cs.record().digests())
    );

    let c_e40 = delivering(Vec::new(), 40);
    assert_eq!(
        run_resume(3, &c_e40, &|| CountsInACell {
            interval_ns: 8 * SECOND,
            steps: Cell::new(0)
        })
        .err(),
        diverged(ReplayGate::Resume, 16)
    );
    assert_eq!(
        run_gate(ReplayGate::Rewind, &c_e40, &|| ShowsAt {
            inner: ref8(),
            at: at(16),
            primed: Cell::new(false),
        })
        .err(),
        diverged(ReplayGate::Rewind, 20)
    );
    assert_eq!(
        run_gate(ReplayGate::Rewind, &c_e40, &|| RestartsAfterAJump {
            inner: ref8(),
            last: Cell::new(None),
            restarted: Cell::new(false),
        })
        .err(),
        diverged(ReplayGate::Rewind, 20)
    );

    for re in [3, 1_000_000] {
        assert!(matches!(
            run_resume(re, &delivering(Vec::new(), 100), &counting(12)),
            Err(ReplayFailure::Diverged { .. })
        ));
    }
    for end in (50..=200).step_by(2) {
        let res = run_gate(
            ReplayGate::Rewind,
            &delivering(vec![delivery(b"input", 40, 45)], end),
            &counting(12),
        );
        assert!(matches!(res, Err(ReplayFailure::Diverged { .. })));
    }
    assert!(matches!(
        run_gate(ReplayGate::Rewind, &delivering(Vec::new(), 88), &counting(12)),
        Err(ReplayFailure::Diverged { .. })
    ));

    for stp in [40, 200] {
        let case = delivering(vec![delivery(b"input", stp, 300)], 40);
        assert_eq!(
            run_gate(ReplayGate::LateAdmission, &case, &ref8).err(),
            Some(ReplayFailure::NoLateBoundary {
                id: input_id(b"input")
            })
        );
    }

    let c40_60 = delivering(vec![delivery(b"input", 40, 60)], 100);
    let clk = script();
    assert_eq!(
        replay_gate(
            ReplayGate::Pace,
            &c40_60,
            &ref8,
            &ReplayPlan {
                chunks: vec![3_000 * SECOND],
                ..plan(&clk)
            }
        )
        .err(),
        missing(ReplayGate::Pace)
    );
    let one_clk = ScriptedClock::new(vec![3_000 * SECOND]);
    assert_eq!(
        replay_gate(ReplayGate::Pace, &c40_60, &ref8, &plan(&one_clk)).err(),
        missing(ReplayGate::Pace)
    );

    struct NeverRead;
    impl WallClock for NeverRead {
        fn elapsed_ns(&self) -> Option<u64> {
            panic!("spin")
        }
        fn source(&self) -> ClockSource {
            ClockSource::Host
        }
    }
    let pl_nr = ReplayPlan {
        clock: &NeverRead,
        simulated_per_wall: 0,
        chunks: vec![SECOND],
        resume_every: 5,
        chance: None,
    };
    assert_eq!(
        replay_gate(ReplayGate::Pace, &c_e40, &ref8, &pl_nr).err(),
        missing(ReplayGate::Pace)
    );

    let calls = Cell::new(0);
    let clk = script();
    assert_eq!(
        replay_gates(
            &c40_60,
            &|| {
                calls.set(calls.get() + 1);
                reference(if calls.get() <= 4 { 8 } else { 4 } * SECOND)
            },
            &plan(&clk)
        )
        .err(),
        missing(ReplayGate::Resume)
    );

    assert_eq!(
        run_resume(1, &delivering(Vec::new(), 24), &|| RefreshesASixth {
            inner: reference(SECOND),
            calls: Cell::new(0),
        })
        .err(),
        Some(ReplayFailure::Diverged {
            gate: ReplayGate::Resume,
            first_divergence: SimTime::from_ns(6 * SECOND + SECOND / 2),
        })
    );

    let ms = MemoryStore::default();
    let c_mk = delivering(vec![delivery(b"nothing", 4, 6)], 10);
    let (mk1, mk2) = (MarksItsFirstSteps { marker: 1 }, MarksItsFirstSteps { marker: 2 });
    let (m1, m2) = (
        to(c_mk.admit(&mk1, &ms).unwrap(), c_mk.end()),
        to(c_mk.admit(&mk2, &ms).unwrap(), c_mk.end()),
    );
    assert_eq!(m1.record().digests(), m2.record().digests());
    assert_ne!(m1.record().seal(), m2.record().seal());
    let calls2 = Cell::new(0);
    let clk = script();
    assert_eq!(
        replay_gates(
            &c_mk,
            &|| {
                calls2.set(calls2.get() + 1);
                MarksItsFirstSteps {
                    marker: if calls2.get() <= 4 { 1 } else { 2 },
                }
            },
            &plan(&clk)
        )
        .err(),
        missing(ReplayGate::Resume)
    );

    let cl1 = TwoReservoirs::closed().unwrap();
    let cl2 = AdmittedAt {
        inner: TwoReservoirs::closed().unwrap(),
        origin: at(100),
    };
    let c1 = reference(SECOND);
    let st_o = Store::default();
    let par_o = cl1.admit(&c1, &st_o).unwrap();
    let own_sv = par_o.checkpoint().unwrap();
    let for_sv = cl2.session(&c1, Vec::new(), &st_o).unwrap().checkpoint().unwrap();
    let par_o = to(par_o, at(2));
    assert_eq!(
        par_o
            .rewind(&own_sv, branch_id(b"own origin"))
            .unwrap()
            .record()
            .accepted()
            .time(),
        at(0)
    );
    assert_eq!(
        par_o.rewind(&for_sv, branch_id(b"another origin")).err(),
        Some(CheckpointError::IdentityMismatch)
    );

    let zero_case = delivering(vec![delivery(b"input", 8, 16)], 0);
    for g in GATES {
        assert_eq!(run_gate(g, &zero_case, &ref8).err(), missing(g));
    }
    assert!(matches!(
        run_gate(
            ReplayGate::Rewind,
            &delivering(vec![delivery(b"input", 8, 16)], 8),
            &|| KeepsACache {
                interval_ns: 8 * SECOND,
                steps: Cell::new(0)
            }
        ),
        Err(ReplayFailure::Diverged { .. })
    ));

    let d0 = vec![Delivery {
        id: b"nothing",
        from: at(12),
        to: at(48),
        amount: measure(0.0),
    }];
    let c_end = TwoReservoirs::delivering(at_rest(), d0).unwrap().until(at(80));
    assert!(matches!(
        run_resume(100, &c_end, &|| ShowsAt {
            inner: reference(4 * SECOND),
            at: at(48),
            primed: Cell::new(false),
        }),
        Err(ReplayFailure::Diverged {
            gate: ReplayGate::Resume,
            ..
        })
    ));

    let c_bp = delivering(vec![delivery(b"input", 8, 16)], 40);
    let mut s_bp = c_bp.admit(&c8, &ms).unwrap();
    let mut bp_flags = Vec::new();
    while s_bp.record().accepted().time() < at(32) {
        let Step::Accepted(nx, rc) = s_bp.step() else {
            panic!("not accepted")
        };
        bp_flags.push(rc.after_breakpoint());
        s_bp = nx;
    }
    assert_eq!(bp_flags, [false, true, true, false]);

    assert_eq!(
        run_gate(
            ReplayGate::LateAdmission,
            &delivering(vec![delivery(b"input", 8, 24)], 40),
            &ref8
        )
        .unwrap()
        .runs()
        .len(),
        2
    );
    assert_eq!(
        run_gate(
            ReplayGate::LateAdmission,
            &delivering(vec![delivery(b"input", 5, 24)], 40),
            &ref8
        )
        .err(),
        Some(ReplayFailure::NoLateBoundary {
            id: input_id(b"input")
        })
    );

    let mut rnd = Random(0x9E37_79B9_7F4A_7C15);
    let (mut honest, mut hashed) = (0, 0);
    for _ in 0..40 {
        let sc = [0.02, 0.05, 0.1, 0.3, 1.0][rnd.below(5) as usize];
        let scales = ErrorScales::uniform(measure(sc), measure(0.0)).unwrap();
        let iv_ns = (1 + rnd.below(40)) * SECOND / 2;
        honest += late_against_known(&reference(iv_ns).with_scales(scales), &mut rnd).unwrap();
        hashed += late_against_known(
            &RefusesByHash {
                inner: reference(iv_ns),
                salt: rnd.below(u64::MAX),
            },
            &mut rnd,
        )
        .unwrap_or(0);
    }
    assert!(honest > 1_000 && hashed > 500);
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn late_against_known(core: &dyn CoupledSolver, random: &mut Random) -> Option<u64> {
    let store = MemoryStore::default();
    let names: [&[u8]; 4] = [b"a", b"b", b"c", b"d"];
    let deliveries = (0..1 + random.below(4))
        .map(|n| {
            let from = at(1).nanoseconds() + random.below(100 * SECOND);
            let to = from + (1 + random.below(30)) * SECOND;
            Delivery {
                id: Box::leak(names[n as usize].to_vec().into_boxed_slice()),
                from: SimTime::from_ns(from),
                to: SimTime::from_ns(to),
                amount: measure(10.0 * (1 + from % 50) as f64),
            }
        })
        .collect();
    let case = delivering(deliveries, 120);
    let mut known = case.admit(core, &store).unwrap();
    let mut rows = vec![(
        known.record().accepted().time(),
        known.record().seal(),
        known.record().earliest_stamp(),
    )];
    while known.record().accepted().time() < case.end() {
        let mut att = known.step();
        known = loop {
            att = match att {
                Step::Accepted(s, _) => break s,
                Step::Refused(s) => s.retry(),
                Step::Faulted(_) => return None,
            };
        };
        rows.push((
            known.record().accepted().time(),
            known.record().seal(),
            known.record().earliest_stamp(),
        ));
    }
    let mut arrivals: Vec<(u64, BoundaryEvent)> = case
        .events()
        .unwrap()
        .into_iter()
        .map(|ev| {
            let last = rows.iter().rposition(|r| r.2 < ev.at()).unwrap_or(0) as u64;
            (random.below(last + 1), ev)
        })
        .collect();
    arrivals.sort_by_key(|a| a.0);
    let mut late = case.admit_withheld(core, &store).unwrap();
    let mut seen = vec![(late.record().accepted().time(), late.record().seal())];
    for (rev, ev) in arrivals {
        while late.record().revision() < rev {
            late = advance(late);
            seen.push((late.record().accepted().time(), late.record().seal()));
        }
        late.enqueue(auth_event(ev)).unwrap();
    }
    while late.record().accepted().time() < case.end() {
        late = advance(late);
        seen.push((late.record().accepted().time(), late.record().seal()));
    }
    assert_eq!(seen, rows.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>());
    assert_eq!(late.record().digests(), known.record().digests());
    Some(rows.len() as u64)
}

macro_rules! follows {
    ($laws:ident, $gain:ident, $wave:ident, $name:literal, $unit:ty, |$k:ident| $read:expr) => {
        let slot = $laws.algebraic::<$unit>($name, Admissible::finite());
        let res = $laws.kernel(|mut $k| {
            let (val, g, now) = ($read, $k.parameter(&$gain), $k.algebraic(&slot));
            let target = $k.scale(val, g);
            let diff = $k.subtract(now, target);
            $k.finish(diff, $laws.every_mode(), $wave)
        });
        $laws.residual(&slot, res);
    };
}

fn eaten<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    wave: RateClass,
) -> Result<(), AdmissionError> {
    let BoundaryRoute { route, drive } = ports.route::<Q>(name)?;
    let rate = laws.kernel(|mut k| {
        let v = k.read(&drive);
        k.finish(v, laws.every_mode(), wave)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn day_body() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let orig = || Position::new(measure(0.0), measure(0.0), measure(0.0));
    let root = map.site::<TissueSite>("body", orig());
    let gut = map.site::<VesselSegment>("gut", orig());
    map.contain(root.id(), gut.id());
    let gut = gut.id();
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>("gut water", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    sc.pool::<Sodium>(gut, Space::Lumen)?;
    sc.boundary::<Sodium>("gut sodium", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    sc.pool::<Glucose>(gut, Space::Lumen)?;
    sc.boundary::<Glucose>("gut glucose", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    sc.pool::<Iron>(gut, Space::Lumen)?;
    sc.boundary::<Iron>("gut iron", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    assemble(sc, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        eaten::<Water>(&mut laws, &ports, "gut water", wave)?;
        eaten::<Sodium>(&mut laws, &ports, "gut sodium", wave)?;
        eaten::<Glucose>(&mut laws, &ports, "gut glucose", wave)?;
        eaten::<Iron>(&mut laws, &ports, "gut iron", wave)?;
        body.add(laws.finish());
        let (mut laws, _) = body.nervous()?.parts();
        let gain = laws.parameter::<Dimensionless>(ParameterKey::new("ns.gain"), Admissible::positive());
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
        follows!(laws, gain, wave, "clock cosine", Dimensionless, |k| k.clock().0);
        follows!(laws, gain, wave, "clock sine", Dimensionless, |k| k.clock().1);
        follows!(laws, gain, wave, "sleep", Dimensionless, |k| k.asleep());
        follows!(laws, gain, wave, "void", Dimensionless, |k| k.voiding());
        follows!(laws, gain, wave, "air", Temperature, |k| k.room_air());
        follows!(laws, gain, wave, "radiant", Temperature, |k| k.room_radiant());
        follows!(laws, gain, wave, "humidity", Dimensionless, |k| k.room_humidity());
        follows!(laws, gain, wave, "air speed", Dimensionless, |k| k
            .room_air_speed());
        follows!(laws, gain, wave, "pressure", Pressure, |k| k.room_pressure());
        follows!(laws, gain, wave, "oxygen", Dimensionless, |k| k.inspired_oxygen());
        follows!(laws, gain, wave, "carbon dioxide", Dimensionless, |k| k
            .inspired_carbon_dioxide());
        follows!(laws, gain, wave, "clothing", Dimensionless, |k| k.clothing());
        let lag = laws.state::<Dimensionless>("lag", Admissible::finite());
        let rate = laws.kernel(|mut k| {
            let (cos, g, now, sp) = (
                k.clock().0,
                k.parameter(&gain),
                k.state(&lag),
                k.parameter(&speed),
            );
            let target = k.scale(cos, g);
            let r = k.relax(target, now, sp);
            k.finish(r, laws.every_mode(), wave)
        });
        laws.memory_rate(&lag, rate);
        body.add(laws.finish());
        body.compile()
    })
}

fn room(v: [f64; 8]) -> BoundaryInput {
    BoundaryInput::Room(Room {
        air: measure(v[0]),
        radiant: measure(v[1]),
        humidity: measure(v[2]),
        air_speed: measure(v[3]),
        pressure: measure(v[4]),
        oxygen: measure(v[5]),
        carbon_dioxide: measure(v[6]),
        clothing: measure(v[7]),
    })
}

fn lasting(id: &[u8], s: u64, p: BoundaryInput) -> BoundaryEvent {
    BoundaryEvent::new(input_id(id), at(s), p)
}

struct DayInputs {
    body: CompiledBody,
    in_the_packet: bool,
}
impl DayInputs {
    fn new(in_the_packet: bool) -> Self {
        Self {
            body: day_body().unwrap(),
            in_the_packet,
        }
    }
    fn stated() -> Vec<BoundaryEvent> {
        vec![
            lasting(
                b"clock at six",
                0,
                BoundaryInput::Clock(Clock {
                    since_midnight_ns: 6 * HOUR,
                }),
            ),
            lasting(b"awake", 0, BoundaryInput::Sleep(Sleep::Awake)),
            lasting(b"shut", 0, BoundaryInput::Void(Gate::Shut)),
            lasting(b"room", 0, room([307.0, 308.0, 0.15, 2.0, 765.0, 0.4, 0.03, 0.9])),
        ]
    }
    fn packet(&self) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
        let mut p = ParameterPacket::new();
        p.synthetic(
            ParameterKey::new("ns.gain"),
            Binding::Body,
            measure::<Dimensionless>(1.0),
            "s",
        )?;
        p.synthetic(
            ParameterKey::new("ns.speed"),
            Binding::Body,
            measure::<Rate<Dimensionless>>(0.05),
            "s",
        )?;
        let slot = |local| RowKind::Algebraic(LawName { owner: "NS", local }.into());
        for (local, val) in STATED {
            match local {
                "air" | "radiant" => p.start(slot(local), measure::<Temperature>(val), "s")?,
                "pressure" => p.start(slot(local), measure::<Pressure>(val), "s")?,
                _ => p.start(slot(local), measure::<Dimensionless>(val), "s")?,
            }
        }
        p.start(
            RowKind::Memory(
                LawName {
                    owner: "NS",
                    local: "lag",
                }
                .into(),
            ),
            measure::<Dimensionless>(0.5),
            "s",
        )?;
        let gut = self
            .body
            .rows()
            .iter()
            .find_map(|r| match r.kind() {
                RowKind::Amount { site, .. } => Some(site),
                _ => None,
            })
            .unwrap();
        let amt = |species| RowKind::Amount {
            site: gut,
            space: Space::Lumen,
            species,
        };
        p.start(amt(Species::Water), measure::<Water>(100.0), "s")?;
        p.start(amt(Species::Sodium), measure::<Sodium>(14.0), "s")?;
        p.start(amt(Species::Glucose), measure::<Glucose>(5.0), "s")?;
        p.start(amt(Species::Iron), measure::<Iron>(0.01), "s")?;
        Ok(p)
    }
}
impl ReplayCase for DayInputs {
    fn body(&self) -> &CompiledBody {
        &self.body
    }
    fn end(&self) -> SimTime {
        at(210)
    }
    fn events(&self) -> Result<Vec<BoundaryEvent>, AdmissionError> {
        let meal = Meal::new(at(140))
            .with(measure::<Water>(60.0))
            .with(measure::<Sodium>(6.0))
            .with(measure::<Glucose>(3.0))
            .with(measure::<Iron>(0.6));
        Ok(vec![
            lasting(b"asleep", 40, BoundaryInput::Sleep(Sleep::Nrem)),
            lasting(
                b"warmer",
                50,
                room([305.0, 303.0, 0.7, 6.0, 770.0, 0.3, 0.06, 0.2]),
            ),
            lasting(b"open", 70, BoundaryInput::Void(Gate::Open)),
            lasting(b"shut again", 100, BoundaryInput::Void(Gate::Shut)),
            lasting(b"lunch", 80, BoundaryInput::Meal(meal)),
            lasting(
                b"clock before midnight",
                130,
                BoundaryInput::Clock(Clock {
                    since_midnight_ns: 24 * HOUR - 10 * SECOND,
                }),
            ),
        ])
    }
    fn admit<'m>(
        &'m self,
        core: &'m dyn CoupledSolver,
        store: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        let mut events = Self::stated();
        events.extend(self.events()?);
        let mut pkt = self.packet()?;
        if self.in_the_packet {
            pkt.day(Day::new(events)?)?;
            return admit_fixture(&self.body, pkt, BoundaryPort::new(Vec::new())?, core, store);
        }
        admit_fixture(&self.body, pkt, BoundaryPort::new(events)?, core, store)
    }
    fn admit_withheld<'m>(
        &'m self,
        core: &'m dyn CoupledSolver,
        store: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        admit_fixture(
            &self.body,
            self.packet()?,
            BoundaryPort::new(Self::stated())?,
            core,
            store,
        )
    }
}

fn state_bits(s: &Session<'_, Running>) -> [Digest; 6] {
    let d = s.record().digests();
    [d.state, d.continuation, d.segment, d.modes, d.streams, d.applied]
}

#[test]
fn day_inputs_meal_packet_and_minute_boundary_laws() {
    let live = DayInputs::new(false);
    let clk = script();
    let pl = plan(&clk);
    for g in [ReplayGate::LateAdmission, ReplayGate::Pace, ReplayGate::Resume] {
        assert!(
            replay_gate(g, &live, &|| reference(8 * SECOND), &pl)
                .unwrap()
                .runs()
                .len()
                >= 2
        );
    }

    let (c8, ms) = (reference(8 * SECOND), MemoryStore::default());
    let mut sess = live.admit(&c8, &ms).unwrap();
    let edges = [60, 120, 140, 200].map(at);
    let mut steps = 0;
    while sess.record().accepted().time() < live.end() {
        let t0 = sess.record().accepted().time();
        sess = advance(sess);
        let t1 = sess.record().accepted().time();
        assert!(!edges.iter().any(|e| t0 < *e && *e < t1));
        steps += 1;
    }
    assert!(steps > edges.len());

    let pkt_day = DayInputs::new(true);
    assert!(
        run_gate(ReplayGate::Resume, &pkt_day, &ref8)
            .unwrap()
            .runs()
            .len()
            >= 2
    );

    let (kc, ks) = (reference(8 * SECOND), MemoryStore::default());
    let mut known = pkt_day.admit(&kc, &ks).unwrap();
    let mut rows = vec![(known.record().accepted().time(), state_bits(&known))];
    let mut stamps = vec![known.record().earliest_stamp()];
    while known.record().accepted().time() < pkt_day.end() {
        known = advance(known);
        rows.push((known.record().accepted().time(), state_bits(&known)));
        stamps.push(known.record().earliest_stamp());
    }
    let mut arrivals: Vec<(usize, BoundaryEvent)> = pkt_day
        .events()
        .unwrap()
        .into_iter()
        .map(|ev| (stamps.iter().rposition(|st| *st < ev.at()).unwrap_or(0), ev))
        .collect();
    arrivals.sort_by_key(|a| a.0);
    assert!(arrivals.iter().any(|a| a.0 > 0));

    let (lc, ls) = (reference(8 * SECOND), MemoryStore::default());
    let mut late = pkt_day.admit_withheld(&lc, &ls).unwrap();
    let mut seen = vec![(late.record().accepted().time(), state_bits(&late))];
    for (rev, ev) in arrivals {
        while seen.len() <= rev {
            late = advance(late);
            seen.push((late.record().accepted().time(), state_bits(&late)));
        }
        late.enqueue(auth_event(ev)).unwrap();
    }
    while late.record().accepted().time() < pkt_day.end() {
        late = advance(late);
        seen.push((late.record().accepted().time(), state_bits(&late)));
    }
    assert_eq!(seen, rows);
    assert_eq!(late.record().digests().waiting, known.record().digests().waiting);
    assert_ne!(late.record().seal(), known.record().seal());
}
