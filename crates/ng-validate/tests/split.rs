use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{Running, Session, Step, StepReceipt};
use ng_validate::*;

const ONE_MILLISECOND: u64 = 1_000_000;
const SECOND: u64 = 1_000_000_000;
const MUTED: f64 = 1e12;
const REFERENCE_STEP: u64 = 8 * SECOND;
const OFF_STEP: u64 = 7 * SECOND;

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn every(ns: u64) -> NonZeroU64 {
    NonZeroU64::new(ns).expect("not zero")
}

fn scales(absolute: f64) -> ErrorScales {
    ErrorScales::uniform(measure(absolute), measure(0.0)).expect("positive")
}

fn budget(families: [f64; 4], share: f64) -> SplitBudget {
    let [st, ex, ob, ev] = families;
    SplitBudget::new(scales(st), scales(ex), scales(ob), measure(ev), measure(share)).expect("share")
}

fn gauge(body: &CompiledBody, row: RowId) -> ObservationLens {
    let kind = body.rows().iter().find(|c| c.id() == row).expect("row").kind();
    body.lens(vec![ChannelSpec::new("a synthetic gauge", kind)], every(SECOND))
        .expect("lens")
}

fn stepped() -> TwoReservoirs {
    TwoReservoirs::stepped_inflow().expect("case")
}

fn off_step_grid() -> TraceGrid {
    TraceGrid::new(SimTime::from_ns(0), every(OFF_STEP), 1_000).expect("grid")
}

fn reference() -> ReferenceIntegrator {
    ReferenceIntegrator::new(REFERENCE_STEP)
}

fn trace(
    case: &dyn ReplayCase,
    core: &dyn CoupledSolver,
    lens: &ObservationLens,
    grid: TraceGrid,
) -> SplitTrace {
    draw_split_trace(case, core, lens, grid).expect("trace")
}

fn qualified(
    split: &dyn CoupledSolver,
    families: [f64; 4],
    share: f64,
) -> Result<SplitQualification, SplitFailure> {
    let case = stepped();
    let lens = gauge(case.body(), case.rows()[0]);
    split_gate(
        &case,
        split,
        &reference(),
        &lens,
        off_step_grid(),
        budget(families, share),
    )
}

fn refused_with(failure: SplitFailure) -> SplitAssessment {
    match failure {
        SplitFailure::Rejected(SplitRejected::OverBudget(a))
        | SplitFailure::Rejected(SplitRejected::ReferenceTooCoarse(a)) => a,
        other => panic!("not measured refusal: {other:?}"),
    }
}

fn accepted(mut attempt: Step<'_>) -> (Session<'_, Running>, StepReceipt) {
    loop {
        match attempt {
            Step::Accepted(s, r) => return (s, r),
            Step::Refused(s) => attempt = s.retry(),
            Step::Faulted(s) => panic!("faulted: {:?}", s.fault()),
        }
    }
}

fn read_alone<F: MetricFamily>(split: &dyn CoupledSolver, families: [f64; 4]) -> (Compensated, Compensated) {
    let a = refused_with(qualified(split, families, 0.99).expect_err("over budget"));
    (a.maximum::<F>(), a.reference_error())
}

fn about_thrice((split, own): (Compensated, Compensated)) -> bool {
    own.times(&measure(2.9)).at_most(split) && split.at_most(own.times(&measure(3.1)))
}

fn drawn_from<'m>(
    mut session: Session<'m, Running>,
    draw: &mut TraceDraw,
    until: SimTime,
) -> Session<'m, Running> {
    while session.record().accepted().time() < until {
        let (next, receipt) = accepted(session.step());
        next.record()
            .split_trace(draw, Some(&receipt))
            .expect("next head");
        session = next;
    }
    session
}

fn first_firing(case: &ChanceCase, core: &ReferenceIntegrator) -> SimTime {
    let store = MemoryStore::default();
    let mut session = case.admit(core, &store).expect("admitted");
    loop {
        let (next, receipt) = accepted(session.step());
        session = next;
        if let Some(f) = receipt.fired().first() {
            return f.at();
        }
    }
}

fn admitted_elsewhere(case: &TwoReservoirs, core: &ReferenceIntegrator) -> InitialRevision {
    let origin = SimTime::from_ns(0);
    let system = case
        .body()
        .initialization(
            case.other_values().expect("bound"),
            BoundaryPort::new(Vec::new()).expect("no event"),
            InitializationRequest::at(origin),
        )
        .expect("system");
    let solved = system.workspace();
    system
        .admit(
            solved,
            MethodHistory::new(core.resolution().policy(), origin, Vec::new()),
        )
        .expect("admitted")
}

fn settle(
    case: &TwoReservoirs,
    core: &ReferenceIntegrator,
    head: &AcceptedHead,
    identity: &RunIdentity,
) -> NextHead {
    let base = Digest::of_canonical(b"a synthetic base");
    let mut refusal: Option<Refused> = None;
    loop {
        let attempt = match &refusal {
            None => Attempt::First {
                span_ns: core.next_step(head.view()),
            },
            Some(r) => Attempt::After(r),
        };
        match head.attempt(
            case.body(),
            identity,
            base,
            attempt,
            |p, t| core.solve(p, t),
            |_| Ok(()),
        ) {
            Ok((next, ())) => return next,
            Err(TrialFailure::Refused(r)) => refusal = Some(r),
            Err(TrialFailure::EngineFault(f)) => panic!("faulted: {f:?}"),
        }
    }
}

fn run_of(case: &TwoReservoirs, core: &ReferenceIntegrator, words: [u64; 4]) -> RunIdentity {
    RunIdentity::new(
        case.body().model_hash(),
        admitted_elsewhere(case, core).packet_hash(),
        Seed::new(words),
        core.resolution(),
    )
}

#[test]
fn split_qualification_refusal_and_event_convergence_tables() {
    let split = ReferenceIntegrator::new(2 * REFERENCE_STEP);
    let qual = qualified(&split, [10.0, 10.0, 10.0, 1.0], 0.25).expect("qualified");
    let case = stepped();
    assert_eq!(qual.plan(), split.resolution().digest());
    assert_eq!(qual.model(), case.body().model_hash());
    let a = qual.assessment();
    assert!(!a.reference_error().at_most(Compensated::ZERO));
    for f in [
        a.maximum::<StateFamily>(),
        a.maximum::<ExchangeFamily>(),
        a.maximum::<ObservableFamily>(),
    ] {
        assert!(!f.at_most(Compensated::ZERO));
    }
    assert_eq!(a.maximum::<EventTimeFamily>(), Compensated::ZERO);
    assert!(about_thrice(read_alone::<StateFamily>(
        &split,
        [1.0, MUTED, MUTED, MUTED]
    )));
    assert!(about_thrice(read_alone::<ExchangeFamily>(
        &split,
        [MUTED, 1.0, MUTED, MUTED]
    )));
    assert!(about_thrice(read_alone::<ObservableFamily>(
        &split,
        [MUTED, MUTED, 1.0, MUTED]
    )));

    assert!(matches!(
        qualified(
            &ReferenceIntegrator::new(32 * REFERENCE_STEP),
            [10.0, 10.0, 10.0, 1.0],
            0.25
        ),
        Err(SplitFailure::Rejected(SplitRejected::OverBudget(_)))
    ));
    assert!(matches!(
        qualified(&split, [10.0, 10.0, 10.0, 1.0], 0.05),
        Err(SplitFailure::Rejected(SplitRejected::ReferenceTooCoarse(_)))
    ));
    assert!(matches!(
        qualified(
            &ReferenceIntegrator::new(REFERENCE_STEP / 2),
            [10.0, 10.0, 10.0, 1.0],
            0.25
        ),
        Err(SplitFailure::Rejected(SplitRejected::SameRun))
    ));

    let lens = gauge(case.body(), case.rows()[0]);
    let easy = trace(
        &case,
        &ReferenceIntegrator::new(4 * SECOND),
        &lens,
        off_step_grid(),
    );
    let finer = trace(
        &case,
        &ReferenceIntegrator::new(2 * SECOND),
        &lens,
        off_step_grid(),
    );
    let err_other = ReferenceError::self_convergence(&easy, &finer).expect("comparable");
    let expected = trace(&case, &reference(), &lens, off_step_grid());
    let sp_tr = trace(&case, &split, &lens, off_step_grid());
    assert!(matches!(
        SplitMeasurement::new(
            trace(&case, &reference(), &lens, off_step_grid()),
            sp_tr,
            err_other,
            budget([10.0; 4], 0.25),
        ),
        Err(SplitRejected::OtherReference)
    ));

    let half = trace(
        &case,
        &ReferenceIntegrator::new(REFERENCE_STEP / 2),
        &lens,
        off_step_grid(),
    );
    let nearly = trace(
        &case,
        &ReferenceIntegrator::new(REFERENCE_STEP / 2 + 1),
        &lens,
        off_step_grid(),
    );
    ReferenceError::self_convergence(&expected, &half).expect("refined");
    assert!(matches!(
        ReferenceError::self_convergence(&half, &expected),
        Err(SplitRejected::NotRefined)
    ));
    assert!(matches!(
        ReferenceError::self_convergence(&expected, &nearly),
        Err(SplitRejected::NotRefined)
    ));

    let shorter = TraceGrid::new(SimTime::from_ns(0), every(OFF_STEP), 999).expect("grid");
    assert!(matches!(
        ReferenceError::self_convergence(&expected, &trace(&case, &split, &lens, shorter)),
        Err(SplitRejected::OtherGrid)
    ));

    let start = || [measure(500_500.0), measure(499_500.0)];
    let later = Delivery {
        id: b"stepped inflow",
        from: SimTime::from_ns(2_100 * SECOND),
        to: SimTime::from_ns(6_000 * SECOND),
        amount: measure(20_000.0),
    };
    let moved = TwoReservoirs::delivering(start(), vec![later]).expect("case");
    assert!(matches!(
        ReferenceError::self_convergence(&expected, &trace(&moved, &split, &lens, off_step_grid())),
        Err(SplitRejected::OtherSchedule)
    ));

    let intake = |amt| Delivery {
        id: b"a synthetic intake",
        from: SimTime::from_ns(80 * SECOND),
        to: SimTime::from_ns(160 * SECOND),
        amount: measure(amt),
    };
    let p_one = TwoReservoirs::delivering(start(), vec![intake(100.0)]).expect("case");
    let p_other = TwoReservoirs::delivering(start(), vec![intake(200.0)]).expect("case");
    let p_lens = gauge(p_one.body(), p_one.rows()[0]);
    assert!(matches!(
        ReferenceError::self_convergence(
            &trace(&p_one, &reference(), &p_lens, off_step_grid()),
            &trace(&p_other, &split, &p_lens, off_step_grid())
        ),
        Err(SplitRejected::OtherSchedule)
    ));

    let chance = ChanceCase::ectopy()
        .expect("case")
        .until(SimTime::from_ns(60 * SECOND));
    let ch_lens = gauge(chance.body(), chance.rows()[0]);
    let short = TraceGrid::new(SimTime::from_ns(0), every(SECOND), 61).expect("grid");
    let ch_ref = ReferenceIntegrator::new(SECOND / 10);
    let ch_sp = ReferenceIntegrator::new(SECOND / 5);
    let first_ch = trace(&chance, &ch_ref, &ch_lens, short);
    let reseeded = ChanceCase::ectopy()
        .expect("case")
        .seeded(Seed::new([9, 9, 9, 9]));
    let second_ch = trace(&reseeded, &ReferenceIntegrator::new(SECOND / 20), &ch_lens, short);
    assert!(matches!(
        ReferenceError::self_convergence(&first_ch, &second_ch),
        Err(SplitRejected::OtherCourse)
    ));

    let ch_qual = split_gate(
        &chance,
        &ch_sp,
        &ch_ref,
        &ch_lens,
        short,
        budget([1e3, 1e3, 1e3, 1.0], 0.5),
    )
    .expect("within budget");
    assert!(
        !ch_qual
            .assessment()
            .maximum::<EventTimeFamily>()
            .at_most(Compensated::ZERO)
    );

    let firings = |core: &ReferenceIntegrator| -> Vec<SimTime> {
        let store = MemoryStore::default();
        let mut s = chance.admit(core, &store).expect("admitted");
        let mut ts = Vec::new();
        while s.record().accepted().time() < short.end() {
            let (next, r) = accepted(s.step());
            ts.extend(r.fired().iter().map(|f| f.at()));
            s = next;
        }
        ts
    };
    let (exp_f, meas_f) = (firings(&ch_ref), firings(&ch_sp));
    let (t1, t2) = exp_f
        .iter()
        .zip(&meas_f)
        .map(|(a, b)| if a < b { (*a, *b) } else { (*b, *a) })
        .find(|(a, b)| a < b)
        .expect("apart");
    let between =
        TraceGrid::new(SimTime::from_ns(t1.nanoseconds() - SECOND), every(SECOND), 2).expect("grid");
    assert!(t1 <= between.end() && between.end() < t2);
    assert!(matches!(
        ReferenceError::self_convergence(
            &trace(&chance, &ch_ref, &ch_lens, between),
            &trace(&chance, &ch_sp, &ch_lens, between)
        ),
        Err(SplitRejected::OtherEvents)
    ));

    let ectopy = ChanceCase::ectopy().expect("case");
    let ec_lens = gauge(ectopy.body(), ectopy.rows()[0]);
    let loose = || ErrorScales::uniform(measure(1e6), measure(0.0)).expect("positive");
    assert!(matches!(
        split_gate(
            &ectopy,
            &ReferenceIntegrator::new(400 * SECOND).with_scales(loose()),
            &ReferenceIntegrator::new(100 * SECOND).with_scales(loose()),
            &ec_lens,
            short,
            budget([1e-6; 4], 0.5),
        ),
        Err(SplitFailure::Rejected(SplitRejected::NotRefined))
    ));

    let (f_ref, f_finer) = (
        ReferenceIntegrator::new(SECOND / 10),
        ReferenceIntegrator::new(SECOND / 20),
    );
    let (f1, f2) = (first_firing(&ectopy, &f_ref), first_firing(&ectopy, &f_finer));
    assert_ne!(f1, f2);
    let later_f = if f1 < f2 { f2 } else { f1 };
    let f_grid = TraceGrid::new(later_f, every(ONE_MILLISECOND), 2).expect("grid");
    ReferenceError::self_convergence(
        &trace(&ectopy, &f_ref, &ec_lens, f_grid),
        &trace(&ectopy, &f_finer, &ec_lens, f_grid),
    )
    .expect("first instant excluded");
}

#[test]
fn trace_draw_protocol_and_head_validation_tables() {
    let start = || [measure(500_500.0), measure(499_500.0)];
    let intake = |amt| Delivery {
        id: b"a synthetic intake",
        from: SimTime::from_ns(8 * SECOND),
        to: SimTime::from_ns(16 * SECOND),
        amount: measure(amt),
    };
    let one = TwoReservoirs::delivering(start(), vec![intake(100.0)]).expect("case");
    let other = TwoReservoirs::delivering(start(), vec![intake(200.0)]).expect("case");
    let lens = gauge(one.body(), one.rows()[0]);
    let (core, store) = (reference(), MemoryStore::default());
    let s1 = one.admit(&core, &store).expect("admitted");
    let mut draw = TraceDraw::new(one.body(), &lens, off_step_grid()).expect("draw");
    s1.record().split_trace(&mut draw, None).expect("open");
    let s1 = drawn_from(s1, &mut draw, SimTime::from_ns(16 * SECOND));
    let mut parted = other.admit(&core, &store).expect("admitted");
    while parted.record().accepted().time() < SimTime::from_ns(16 * SECOND) {
        parted = accepted(parted.step()).0;
    }
    assert_eq!(
        parted.record().identity().digest(),
        s1.record().identity().digest()
    );
    assert_ne!(parted.record().seal(), s1.record().seal());
    let (parted, r_part) = accepted(parted.step());
    assert_eq!(
        parted
            .record()
            .accepted()
            .last_segment()
            .interval()
            .map(|st| st.start()),
        Some(s1.record().accepted().time())
    );
    assert_eq!(
        parted.record().split_trace(&mut draw, Some(&r_part)),
        Err(SplitRejected::Gap)
    );

    let case = stepped();
    let c_lens = gauge(case.body(), case.rows()[0]);
    let opened = case.admit(&core, &store).expect("admitted");
    let mut d2 = TraceDraw::new(case.body(), &c_lens, off_step_grid()).expect("draw");
    let (first_s, r0) = accepted(opened.step());
    assert_eq!(
        first_s.record().split_trace(&mut d2, Some(&r0)),
        Err(SplitRejected::Gap)
    );
    assert_eq!(
        first_s.record().split_trace(&mut d2, None),
        Err(SplitRejected::NotAdmission)
    );

    let sess = case.admit(&core, &store).expect("admitted");
    sess.record().split_trace(&mut d2, None).expect("open");
    assert_eq!(sess.record().split_trace(&mut d2, None), Err(SplitRejected::Gap));
    let (st1, rec1) = accepted(sess.step());
    let (st2, rec2) = accepted(st1.step());
    assert_eq!(
        st2.record().split_trace(&mut d2, Some(&rec1)),
        Err(SplitRejected::OtherHead)
    );
    assert_eq!(
        st2.record().split_trace(&mut d2, Some(&rec2)),
        Err(SplitRejected::Gap)
    );

    let c_two = ReferenceIntegrator::new(2 * REFERENCE_STEP);
    let (foreign, rec3) = accepted(case.admit(&c_two, &store).expect("a").step());
    assert_eq!(
        foreign.record().split_trace(&mut d2, Some(&rec3)),
        Err(SplitRejected::Gap)
    );

    let (s_run, r_run1) = accepted(case.admit(&core, &store).expect("admitted").step());
    s_run.record().split_trace(&mut d2, Some(&r_run1)).expect("next");
    let s_run = drawn_from(
        s_run,
        &mut d2,
        SimTime::from_ns(off_step_grid().end().nanoseconds() - SECOND),
    );
    assert!(s_run.record().accepted().time() < off_step_grid().end());
    assert!(matches!(d2.finish(), Err(SplitRejected::Unfinished)));

    let ectopy = ChanceCase::ectopy().expect("case");
    let ec_lens = gauge(ectopy.body(), ectopy.rows()[0]);
    assert!(matches!(
        TraceDraw::new(case.body(), &ec_lens, off_step_grid()),
        Err(SplitRejected::OtherBody)
    ));
    let blind = case.body().lens(Vec::new(), every(SECOND)).expect("lens");
    assert!(matches!(
        TraceDraw::new(case.body(), &blind, off_step_grid()),
        Err(SplitRejected::MissingFamily)
    ));
    assert!(matches!(
        TraceGrid::new(SimTime::from_ns(0), every(SECOND), 1),
        Err(AdmissionError::TraceGridOutOfRange)
    ));
    assert!(matches!(
        TraceGrid::new(SimTime::from_ns(u64::MAX - SECOND), every(SECOND), 3),
        Err(AdmissionError::TraceGridOutOfRange)
    ));
    assert!(matches!(
        SplitBudget::new(scales(1.0), scales(1.0), scales(1.0), measure(1.0), measure(1.0)),
        Err(AdmissionError::ReferenceShare)
    ));

    let c_ec = ReferenceIntegrator::new(SECOND / 10);
    let mut ec_sess = ectopy.admit(&c_ec, &store).expect("admitted");
    let fired = loop {
        let (next, r) = accepted(ec_sess.step());
        ec_sess = next;
        if let Some(f) = r.fired().first() {
            break f.at();
        }
    };
    assert_eq!(ec_sess.record().accepted().time(), fired);
    let mut ec_draw = TraceDraw::new(
        ectopy.body(),
        &ec_lens,
        TraceGrid::new(fired, every(SECOND), 2).expect("grid"),
    )
    .expect("draw");
    assert_eq!(
        ec_sess.record().split_trace(&mut ec_draw, None),
        Err(SplitRejected::NotAdmission)
    );

    let s_pkt = case.admit(&core, &store).expect("admitted");
    let id_pkt = s_pkt.record().identity().clone();
    let mut d_pkt = TraceDraw::new(case.body(), &c_lens, off_step_grid()).expect("draw");
    let ew_head = AcceptedHead::admitted(admitted_elsewhere(&case, &core), RecordHash::Blake2b);
    assert_eq!(d_pkt.open(&id_pkt, &ew_head), Err(SplitRejected::NotAdmission));
    let ew_parts = admitted_elsewhere(&case, &core).into_parts();
    let ew_hash = ew_parts.parameters().packet_hash();
    let restored = AcceptedHead::restored(ew_parts, RecordHash::Blake2b);
    let own_id = RunIdentity::new(
        case.body().model_hash(),
        ew_hash,
        Seed::new([1, 2, 3, 4]),
        core.resolution(),
    );
    assert_eq!(d_pkt.open(&own_id, &restored), Err(SplitRejected::NotAdmission));
    s_pkt
        .record()
        .split_trace(&mut d_pkt, None)
        .expect("own admission");

    let (id1, id2) = (
        run_of(&case, &core, [1, 2, 3, 4]),
        run_of(&case, &core, [5, 6, 7, 8]),
    );
    let mk_head = || AcceptedHead::admitted(admitted_elsewhere(&case, &core), RecordHash::Blake2b);
    let mut d_step = TraceDraw::new(case.body(), &c_lens, off_step_grid()).expect("draw");
    let mut h_open = mk_head();
    d_step.open(&id1, &h_open).expect("open");
    let mut h_other = mk_head();
    let ext_other = h_other.install(settle(&case, &core, &h_other, &id2));
    assert_eq!(d_step.read(&h_other, &ext_other), Err(SplitRejected::Gap));
    let mut h_ahead = mk_head();
    let _ = h_ahead.install(settle(&case, &core, &h_ahead, &id1));
    let ext_ahead = h_open.install(settle(&case, &core, &h_ahead, &id1));
    assert_eq!(d_step.read(&h_open, &ext_ahead), Err(SplitRejected::Gap));
    let mut course = mk_head();
    while course.parts().time < off_step_grid().end() {
        let ext = course.install(settle(&case, &core, &course, &id1));
        d_step.read(&course, &ext).expect("next");
    }
    d_step.finish().expect("hand driven trace");

    let closed_other = TwoReservoirs::closed().expect("case");
    let base = Digest::of_canonical(b"a synthetic base");
    let h_bind = mk_head();
    for (b, id) in [
        (closed_other.body(), &id1),
        (case.body(), s_pkt.record().identity()),
    ] {
        let res = h_bind.attempt(
            b,
            id,
            base,
            Attempt::First {
                span_ns: REFERENCE_STEP,
            },
            |p, t| core.solve(p, t),
            |_| Ok(()),
        );
        assert!(
            matches!(&res, Err(TrialFailure::EngineFault(f)) if f.kind() == EngineFaultKind::BindingMismatch)
        );
    }

    let mut d_inp = TraceDraw::new(case.body(), &c_lens, off_step_grid()).expect("draw");
    let h_inp = mk_head();
    d_inp.open(&id1, &h_inp).expect("open");
    let mut h_rest =
        AcceptedHead::restored(admitted_elsewhere(&case, &core).into_parts(), RecordHash::Blake2b);
    assert_eq!(h_rest.image_digest(), h_inp.image_digest());
    let ext_rest = h_rest.install(settle(&case, &core, &h_rest, &id1));
    assert_eq!(d_inp.read(&h_rest, &ext_rest), Err(SplitRejected::Gap));
    let mut h_late = mk_head();
    let next_late = settle(&case, &core, &h_late, &id1);
    h_late
        .admit_input(case.body(), case.events().expect("ev").remove(0))
        .expect("admit");
    let ext_late = h_late.install(next_late);
    assert_eq!(d_inp.read(&h_late, &ext_late), Err(SplitRejected::Gap));

    let a_body = arena_body().expect("compiled");
    let a_lens = arena_lens(&a_body).expect("lens");
    let c_ar = ReferenceIntegrator::new(SECOND / 1_000);
    let a_adm = admit_at(
        &a_body,
        arena_packet(&a_body).expect("pkt"),
        BoundaryPort::new(Vec::new()).expect("port"),
        &c_ar,
        &a_lens,
        anchor_moment(),
        &store,
    )
    .expect("admitted");
    let mut a_draw = TraceDraw::new(
        &a_body,
        &a_lens,
        TraceGrid::new(SimTime::from_ns(0), every(SECOND), 2).expect("grid"),
    )
    .expect("draw");
    assert_eq!(
        a_adm.session.record().split_trace(&mut a_draw, None),
        Err(SplitRejected::PastStart)
    );

    let done_grid = TraceGrid::new(SimTime::from_ns(0), every(REFERENCE_STEP), 2).expect("grid");
    let mut d_done = TraceDraw::new(case.body(), &c_lens, done_grid).expect("draw");
    let s_done = case.admit(&core, &store).expect("admitted");
    s_done.record().split_trace(&mut d_done, None).expect("open");
    assert!(!d_done.done());
    let s_done = drawn_from(s_done, &mut d_done, done_grid.end());
    assert_eq!(s_done.record().accepted().time(), done_grid.end());
    assert!(d_done.done());
    d_done.finish().expect("trace");
}
