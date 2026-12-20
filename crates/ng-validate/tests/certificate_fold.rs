mod certificate_oracle;

use certificate_oracle::{Ledger, certified};
use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{
    AuthorizedInput, BranchId, CheckpointError, ConservationRefusal, HistoryStore, Running, Session, Step,
    StepReceipt,
};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const HOUR: u64 = 3_600 * SECOND;
const DAY: u64 = 24 * HOUR;
const PAIR_PRECISION: f64 = f64::EPSILON * f64::EPSILON / 2.0;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}
fn iv(from: u64, to: u64) -> Interval {
    Interval::new(at(from), at(to)).unwrap()
}
fn branch(tag: &[u8]) -> BranchId {
    BranchId::new(Digest::of_canonical(tag))
}
fn delivery(id: &'static [u8], from_s: u64, to_s: u64, rate: f64) -> Delivery {
    Delivery {
        id,
        from: at(from_s * SECOND),
        to: at(to_s * SECOND),
        amount: measure(rate * (to_s - from_s) as f64),
    }
}
fn ldg_std(basis: &ConservedBasis, win: u64, cov: u64, drift: f64) -> Ledger {
    Ledger::sliding(basis, win, cov, 1e-24, 1e-9, drift)
}

fn accepted(step: Step<'_>) -> (Session<'_, Running>, StepReceipt) {
    match step {
        Step::Accepted(s, r) => (s, r),
        Step::Refused(s) => panic!("refused: {:?}", s.refused()),
        Step::Faulted(s) => panic!("faulted: {:?}", s.fault()),
    }
}

fn step_folding<'m>(
    mut s: Session<'m, Running>,
    end: SimTime,
    folds: &mut [&mut CertificateFold<'m, '_>],
) -> Session<'m, Running> {
    while s.record().accepted().time() < end {
        let mut att = s.step();
        s = loop {
            match att {
                Step::Accepted(next, _) => {
                    for f in folds.iter_mut() {
                        f.advance(&next).unwrap();
                    }
                    break next;
                }
                Step::Refused(r) => att = r.retry(),
                Step::Faulted(st) => panic!("faulted: {:?}", st.fault()),
            }
        };
    }
    s
}

fn step_folding_peak<'m>(
    mut s: Session<'m, Running>,
    end: SimTime,
    fold: &mut CertificateFold<'m, '_>,
) -> (Session<'m, Running>, usize) {
    let mut peak = fold.memory_bytes();
    while s.record().accepted().time() < end {
        let mut att = s.step();
        s = loop {
            match att {
                Step::Accepted(next, _) => {
                    fold.advance(&next).unwrap();
                    peak = peak.max(fold.memory_bytes());
                    break next;
                }
                Step::Refused(r) => att = r.retry(),
                Step::Faulted(st) => panic!("faulted: {:?}", st.fault()),
            }
        };
    }
    (s, peak)
}

fn chk_fold(s: &Session<'_, Running>, fold: &CertificateFold<'_, '_>, ledger: &Ledger) {
    match (fold.certificate(), certified(&s.conservation(), ledger)) {
        (Ok(g), Ok(w)) => assert_eq!(format!("{g:?}"), format!("{w:?}")),
        (Err(g), Err(w)) => assert_eq!(
            (
                g.check(),
                g.quantity(),
                g.window(),
                g.residual().bits(),
                g.allowance().map(Compensated::bits)
            ),
            (
                w.check(),
                w.quantity(),
                w.window(),
                w.residual().bits(),
                w.allowance().map(Compensated::bits)
            )
        ),
        (g, w) => panic!("fold {g:?} vs certify {w:?}"),
    }
}

fn drifts_then_opens() -> TwoReservoirs {
    let held = 1e18;
    let bulk = Delivery {
        id: b"bulk",
        from: at(0),
        to: at(600 * SECOND),
        amount: measure(600.0),
    };
    let tiny = Delivery {
        id: b"below the pair's precision",
        from: at(2 * HOUR),
        to: at(4 * HOUR),
        amount: measure(held * PAIR_PRECISION / 4.0),
    };
    TwoReservoirs::delivering([measure(held), measure(held)], vec![bulk, tiny]).unwrap()
}

fn breathing_body() -> CompiledBody {
    let pos = || Position::new(measure(0.0), measure(0.0), measure(0.0));
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", pos()).id();
    let vessel = map.site::<VesselSegment>("vessel", pos()).id();
    let bed = map.site::<CapillaryBed>("bed", pos()).id();
    map.contain(root, vessel);
    map.contain(root, bed);
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let mut sc = Schema::new(map.finish().unwrap()).unwrap();
    for sp in [Space::Plasma, Space::Cells, Space::Lumen, Space::Interstitium] {
        sc.leave_out(sp, "gas only");
    }
    sc.carry::<NitrogenGas, CapillaryBed>(Space::Gas);
    sc.boundary::<NitrogenGas>("nitrogen", BoundaryDirection::IntoBody, bed, Space::Gas)
        .unwrap();
    let cls = RateClass::new(RateBand::Wave, 3_600 * SECOND).unwrap();
    assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let pace =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.pace"), Admissible::positive());
        let rate = laws.kernel(|mut k| {
            let v = k.parameter(&pace);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.memory_rate(&phase, rate);
        let thr = laws.parameter::<Dimensionless>(ParameterKey::new("bd.threshold"), Admissible::positive());
        let [tick, tock] = laws.modes("beat", ["tick", "tock"]);
        for (from, to) in [(&tick, &tock), (&tock, &tick)] {
            let past = laws.kernel(|mut k| {
                let (n, t) = (k.state(&phase), k.parameter(&thr));
                let g = k.subtract(n, t);
                k.finish(g, from.only(), cls)
            });
            laws.event(Guard::new(past, Crossing::Rising, from.to(to)?).resetting(&phase));
        }
        laws.rhythm(&phase);
        let route = ports.route::<NitrogenGas>("nitrogen")?.route;
        let drift = laws.parameter::<Rate<NitrogenGas>>(ParameterKey::new("bd.drift"), Admissible::finite());
        let leak = laws.kernel(|mut k| {
            let v = k.parameter(&drift);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&route, leak));
        b.add(laws.finish());
        b.compile()
    })
    .unwrap()
}

fn breathing_packet(period_s: f64, drift: f64) -> ParameterPacket<SyntheticFixture> {
    let pos = Position::new(measure(0.0), measure(0.0), measure(0.0));
    let bed = AnatomyBuilder::new().site::<CapillaryBed>("bed", pos).id();
    let mut p = ParameterPacket::new();
    p.synthetic(
        ParameterKey::new("bd.pace"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(1.0 / period_s),
        "s",
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("bd.threshold"),
        Binding::Body,
        measure::<Dimensionless>(1.0),
        "s",
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("bd.drift"),
        Binding::Body,
        measure::<Rate<NitrogenGas>>(drift),
        "s",
    )
    .unwrap();
    let row = RowKind::Amount {
        site: bed,
        space: Space::Gas,
        species: Species::NitrogenGas,
    };
    p.start(row, measure::<NitrogenGas>(4_000.0), "s").unwrap();
    let law = |local| LawName {
        owner: "Boundary",
        local,
    };
    p.start(
        RowKind::Memory(law("phase").into()),
        measure::<Dimensionless>(0.0),
        "s",
    )
    .unwrap();
    p.start_mode(law("beat"), "tick", "s").unwrap();
    p
}

#[derive(Default)]
struct DroppingStore {
    kept: MemoryStore,
    lost: RefCell<Vec<Digest>>,
}
impl HistoryStore for DroppingStore {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        if self.lost.borrow().contains(seal) {
            None
        } else {
            self.kept.resolve(seal)
        }
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

#[derive(Default)]
struct GivesOnce {
    kept: MemoryStore,
    once: RefCell<Vec<Digest>>,
    lost: RefCell<Vec<Digest>>,
    reads: Cell<usize>,
}
impl HistoryStore for GivesOnce {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        if self.lost.borrow().contains(seal) {
            return None;
        }
        if self.once.borrow().contains(seal) {
            self.lost.borrow_mut().push(*seal);
        }
        self.kept.resolve(seal)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

#[test]
fn the_fold_matches_certify_at_every_intermediate_head_including_rhythm_tail_rollback() {
    let body = breathing_body();
    let clock = Slot::from(LawName {
        owner: "Boundary",
        local: "phase",
    });
    let (core, store) = (
        ReferenceIntegrator::new(250 * MILLISECOND),
        MemoryStore::default(),
    );
    let s = admit_fixture(
        &body,
        breathing_packet(4.0, 1.0),
        BoundaryPort::new(Vec::new()).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let basis = s.conservation().basis();
    let n2 = basis.ids().next().unwrap();
    let mk_l = |cov| {
        Ledger::sliding(basis, 10 * SECOND, cov, 1e-6, 1e-9, 1e9).between_edges(
            clock,
            (12 * SECOND, 10 * SECOND, 10 * SECOND),
            &[(n2, 5.0, None)],
        )
    };
    let (ledger, one_win) = (mk_l(16 * SECOND), mk_l(10 * SECOND));
    let mut fold = CertificateFold::open(&s, &ledger.policy).unwrap();
    let mut f_one = CertificateFold::open(&s, &one_win.policy).unwrap();

    let s = step_folding(s, at(16 * SECOND), &mut [&mut fold, &mut f_one]);
    let stopped = fold.certificate().unwrap_err();
    assert_eq!(
        (stopped.check(), stopped.window()),
        (CertificateCheck::RhythmStopped, Some(iv(0, 16 * SECOND)))
    );
    chk_fold(&s, &fold, &ledger);
    chk_fold(&s, &f_one, &one_win);

    let s = step_folding(s, at(24 * SECOND), &mut [&mut fold, &mut f_one]);
    let passed = fold.certificate().unwrap();
    let rhy = passed.rhythm().unwrap();
    assert_eq!(
        (rhy.last_close(), rhy.widest(), rhy.judged()),
        (Some(at(24 * SECOND)), iv(0, 4 * SECOND), 1)
    );
    chk_fold(&s, &fold, &ledger);
    chk_fold(&s, &f_one, &one_win);

    let s = step_folding(s, at(32 * SECOND), &mut [&mut fold, &mut f_one]);
    chk_fold(&s, &fold, &ledger);
    chk_fold(&s, &f_one, &one_win);
    assert_eq!(f_one.pieces(), 1);

    // Window shapes + row-rounding + arena slice parity.
    let rested = || [measure(1_000.0), measure(1_000.0)];
    let shifted = TwoReservoirs::delivering(
        [measure(500_500.0), measure(499_500.0)],
        vec![
            delivery(b"baseline", 0, 96_400, 1.0),
            delivery(b"high", 96_400, 116_400, 5.0),
        ],
    )
    .unwrap();
    for (case, step_ns, win_ns, cov_ns, end_ns) in [
        (
            TwoReservoirs::delivering(rested(), Vec::new()).unwrap(),
            60 * SECOND,
            HOUR,
            4 * HOUR,
            4 * HOUR,
        ),
        (
            TwoReservoirs::delivering(
                rested(),
                vec![delivery(b"a", 0, 3_600, 1.0), delivery(b"b", 3_600, 3_720, 5.0)],
            )
            .unwrap(),
            60 * SECOND,
            HOUR,
            HOUR,
            HOUR + 120 * SECOND,
        ),
        (shifted, 70 * SECOND, DAY, 2 * DAY, 2 * DAY),
        (drifts_then_opens(), 60 * SECOND, HOUR, 4 * HOUR, 4 * HOUR),
    ] {
        let (c, st) = (ReferenceIntegrator::new(step_ns), MemoryStore::default());
        let sess = case.admit(&c, &st).unwrap();
        let b = sess.conservation().basis();
        let (loose, tight, d_only) = (
            ldg_std(b, win_ns, cov_ns, 1e12),
            ldg_std(b, win_ns, cov_ns, 1.0),
            Ledger::sliding(b, win_ns, cov_ns, 1e300, 1e-9, 1.0),
        );
        let mut fl = CertificateFold::open(&sess, &loose.policy).unwrap();
        let mut ft = CertificateFold::open(&sess, &tight.policy).unwrap();
        let mut fd = CertificateFold::open(&sess, &d_only.policy).unwrap();
        let sess = step_folding(sess, at(end_ns), &mut [&mut fl, &mut ft, &mut fd]);
        chk_fold(&sess, &fl, &loose);
        chk_fold(&sess, &ft, &tight);
        chk_fold(&sess, &fd, &d_only);
    }

    let (span, len) = (6 * HOUR, 3 * HOUR + 50 * MILLISECOND);
    let rr_case = TwoReservoirs::delivering([measure(600.0), measure(424.0)], Vec::new())
        .unwrap()
        .until(at(span));
    let (rr_c, rr_s) = (ng_solver::Core::new(100 * MILLISECOND), MemoryStore::default());
    let rr_sess = rr_case.admit(&rr_c, &rr_s).unwrap();
    let mut rr_l = Ledger::sliding(rr_sess.conservation().basis(), len, span, 0.0, 1e-12, 1e9);
    rr_l.policy = rr_l.policy.admitting_row_rounding(rr_case.body(), 7).unwrap();
    rr_l.admit_row_rounding(rr_case.body(), 7);
    let mut rr_f = CertificateFold::open(&rr_sess, &rr_l.policy).unwrap();
    let rr_sess = step_folding(rr_sess, rr_case.end(), &mut [&mut rr_f]);
    chk_fold(&rr_sess, &rr_f, &rr_l);
}

#[test]
fn the_fold_refuses_a_foreign_run_a_foreign_branch_a_skipped_step_and_a_repeated_step() {
    let case = TwoReservoirs::closed().unwrap();
    let (core, store) = (ReferenceIntegrator::new(60 * SECOND), MemoryStore::default());
    let sa = case.admit(&core, &store).unwrap();
    let sb = admit_seeded(
        case.body(),
        case.packet().unwrap(),
        BoundaryPort::new(Vec::new()).unwrap(),
        &core,
        Seed::new([9, 9, 9, 9]),
        &store,
    )
    .unwrap();
    let ledger = ldg_std(sa.conservation().basis(), 120 * SECOND, 180 * SECOND, 1.0);
    let mut fold = CertificateFold::open(&sa, &ledger.policy).unwrap();
    let origin = sa.record().seal().digest();

    let (sb, _) = accepted(sb.step());
    assert_eq!(fold.advance(&sb), Err(ConservationRefusal::OtherRun));
    assert_eq!(fold.seal().base, origin);

    let (sa1, r1) = accepted(sa.step());
    let saved1 = sa1.checkpoint().unwrap();
    let (sa2, _) = accepted(sa1.step());
    assert_eq!(
        fold.advance(&sa2),
        Err(ConservationRefusal::Gap {
            expected: origin,
            found: Some(r1.seal().digest()),
        })
    );

    let sa = Session::resume(&saved1, sa2.record().identity(), case.body(), &core, &store).unwrap();
    fold.advance(&sa).unwrap();
    let seal1 = sa.record().seal().digest();
    assert_eq!(
        fold.advance(&sa),
        Err(ConservationRefusal::Gap {
            expected: seal1,
            found: Some(origin),
        })
    );

    let (br_c, br_s) = (branch(b"child-branch"), branch(b"sibling-branch"));
    let child = sa.rewind(&saved1, br_c).unwrap();
    let mut c_fold = CertificateFold::open(&child, &ledger.policy).unwrap();
    let (sib, _) = accepted(sa.rewind(&saved1, br_s).unwrap().step());
    assert_eq!(c_fold.advance(&sib), Err(ConservationRefusal::OtherRun));
    let (cb, _) = accepted(sb.rewind(&sb.checkpoint().unwrap(), br_c).unwrap().step());
    assert_eq!(c_fold.advance(&cb), Err(ConservationRefusal::OtherRun));
    let (child, _) = accepted(child.step());
    assert_eq!(fold.advance(&child), Err(ConservationRefusal::OtherRun));

    let (sa, _) = accepted(sa.step());
    fold.advance(&sa).unwrap();
    let (sa, _) = accepted(sa.step());
    fold.advance(&sa).unwrap();
    chk_fold(&sa, &fold, &ledger);
}

#[test]
fn resume_rewind_and_recover_rebuild_the_fold_from_the_verified_prefix_and_isolate_child_branches() {
    struct FaultsAt<'c> {
        inner: &'c ReferenceIntegrator,
        at: SimTime,
        armed: Cell<bool>,
    }
    impl CoupledSolver for FaultsAt<'_> {
        fn resolution(&self) -> DeclaredResolution {
            self.inner.resolution()
        }
        fn next_step(&self, a: AcceptedStateView<'_>) -> u64 {
            self.inner.next_step(a)
        }
        fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
            if self.armed.get() && t.interval().start() == self.at {
                return Err(t.refuse(NumericalRefusal::IterationLimit));
            }
            self.inner.solve(p, t)
        }
    }

    let case = TwoReservoirs::closed().unwrap();
    let core = ReferenceIntegrator::new(60 * SECOND).with_floor(NonZeroU64::new(30 * SECOND).unwrap());
    let store = MemoryStore::default();
    let s = case.admit(&core, &store).unwrap();
    let ledger = ldg_std(s.conservation().basis(), HOUR, 4 * HOUR, 10.0);
    let mut pf = CertificateFold::open(&s, &ledger.policy).unwrap();
    let parent = step_folding(s, at(2 * HOUR), &mut [&mut pf]);
    let (ck2, id) = (parent.checkpoint().unwrap(), parent.record().identity().clone());
    drop(parent);
    let res = Session::resume(&ck2, &id, case.body(), &core, &store).unwrap();
    let mut rf = CertificateFold::open(&res, &ledger.policy).unwrap();
    let res = step_folding(res, at(4 * HOUR), &mut [&mut rf]);
    chk_fold(&res, &rf, &ledger);

    let open = TwoReservoirs::delivering([measure(1_000.0), measure(1_000.0)], Vec::new()).unwrap();
    let os = open.admit(&core, &store).unwrap();
    let o_ldg = ldg_std(os.conservation().basis(), HOUR, 4 * HOUR, 10.0);
    let mut opf = CertificateFold::open(&os, &o_ldg.policy).unwrap();
    let mut op = step_folding(os, at(2 * HOUR), &mut [&mut opf]);
    let sv2 = op.checkpoint().unwrap();
    let late = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"parent-drift")),
        op.record().earliest_stamp(),
        BoundaryInput::Water(WaterDelivery {
            boundary: "exterior",
            amount: measure(500.0),
            ends: at(3 * HOUR),
        }),
    );
    op.enqueue(AuthorizedInput::from_command_receipt(
        Digest::of_canonical(b"cmd"),
        late,
    ))
    .unwrap();
    let op = step_folding(op, at(4 * HOUR), &mut [&mut opf]);
    assert_eq!(opf.certificate().unwrap_err().check(), CertificateCheck::Drift);
    chk_fold(&op, &opf, &o_ldg);

    let ch = op.rewind(&sv2, branch(b"clean-child")).unwrap();
    let mut cf = CertificateFold::open(&ch, &o_ldg.policy).unwrap();
    let ch = step_folding(ch, at(4 * HOUR), &mut [&mut cf]);
    assert!(cf.certificate().is_ok());
    chk_fold(&ch, &cf, &o_ldg);

    let early = TwoReservoirs::delivering(
        [measure(1_000.0), measure(1_000.0)],
        vec![delivery(b"early", 0, 1_800, 1.0)],
    )
    .unwrap();
    let es = early.admit(&core, &store).unwrap();
    let e_ldg = ldg_std(es.conservation().basis(), HOUR, 4 * HOUR, 10.0);
    let mut ef = CertificateFold::open(&es, &e_ldg.policy).unwrap();
    let ep = step_folding(es, at(2 * HOUR), &mut [&mut ef]);
    let esv = ep.checkpoint().unwrap();
    let ep = step_folding(ep, at(3 * HOUR), &mut [&mut ef]);
    let ech = ep.rewind(&esv, branch(b"inherits-drift")).unwrap();
    let mut ecf = CertificateFold::open(&ech, &e_ldg.policy).unwrap();
    let ech = step_folding(ech, at(4 * HOUR), &mut [&mut ecf]);
    let fail = ecf.certificate().unwrap_err();
    assert_eq!(
        (fail.check(), fail.window()),
        (CertificateCheck::Drift, Some(iv(0, HOUR)))
    );
    chk_fold(&ech, &ecf, &e_ldg);

    let faulting = FaultsAt {
        inner: &core,
        at: at(2 * HOUR),
        armed: Cell::new(true),
    };
    let fs = open.admit(&faulting, &store).unwrap();
    let mut ff = CertificateFold::open(&fs, &o_ldg.policy).unwrap();
    let fs = step_folding(fs, at(2 * HOUR), &mut [&mut ff]);
    let mut att = fs.step();
    let mut stopped = loop {
        match att {
            Step::Refused(r) => att = r.retry(),
            Step::Faulted(st) => break st,
            Step::Accepted(..) => panic!("expected fault"),
        }
    };
    let rep = stopped.export().unwrap();
    faulting.armed.set(false);
    let rec = stopped
        .recover(rep.last_accepted(), branch(b"recovered-branch"))
        .unwrap();
    let mut rec_f = CertificateFold::open(&rec, &o_ldg.policy).unwrap();
    let rec = step_folding(rec, at(4 * HOUR), &mut [&mut rec_f]);
    assert!(rec_f.certificate().is_ok());
    chk_fold(&rec, &rec_f, &o_ldg);
}

#[test]
fn a_window_at_24h_lag_is_judged_on_the_step_that_holds_its_end() {
    let step = 60 * SECOND;
    let case = TwoReservoirs::delivering(
        [measure(1_000.0), measure(1_000.0)],
        vec![delivery(
            b"late-burst",
            (36 * HOUR - step) / SECOND,
            (36 * HOUR) / SECOND,
            10.0,
        )],
    )
    .unwrap();
    let (core, store) = (ReferenceIntegrator::new(step), MemoryStore::default());
    let s = case.admit(&core, &store).unwrap();
    let basis = s.conservation().basis();
    let (one_d, s_25h, pass_2d) = (
        ldg_std(basis, DAY, DAY, 100.0),
        ldg_std(basis, DAY, 25 * HOUR, 100.0),
        ldg_std(basis, DAY, 2 * DAY, 1e6),
    );
    let mut f1 = CertificateFold::open(&s, &one_d.policy).unwrap();
    let mut fm = CertificateFold::open(&s, &s_25h.policy).unwrap();
    let mut fp = CertificateFold::open(&s, &pass_2d.policy).unwrap();

    let s = step_folding(s, at(DAY - step), &mut [&mut f1, &mut fm, &mut fp]);
    assert_eq!((f1.pieces(), fm.pieces()), (0, 0));
    assert_eq!(f1.certificate().unwrap_err().check(), CertificateCheck::Coverage);

    let (s, _) = accepted(s.step());
    assert_eq!(s.record().accepted().time(), at(DAY));
    for f in [&mut f1, &mut fm, &mut fp] {
        f.advance(&s).unwrap();
    }
    assert!(f1.pieces() == 1 && f1.certificate().is_ok());
    chk_fold(&s, &f1, &one_d);

    let (s, _) = accepted(s.step());
    for f in [&mut f1, &mut fm, &mut fp] {
        f.advance(&s).unwrap();
    }
    assert_eq!((fm.pieces(), f1.pieces()), (1, 1));

    let s = step_folding(s, at(36 * HOUR - step), &mut [&mut f1, &mut fm, &mut fp]);
    assert!(fm.certificate().is_ok());

    let s = step_folding(s, at(36 * HOUR), &mut [&mut f1, &mut fm, &mut fp]);
    let dr = fm.certificate().unwrap_err();
    let win = dr.window().unwrap();
    assert_eq!((dr.check(), win.length_ns()), (CertificateCheck::Drift, DAY));
    assert!(win.end() <= at(36 * HOUR) && win.start() >= at(12 * HOUR - step));
    chk_fold(&s, &fm, &s_25h);

    let s = step_folding(s, at(2 * DAY), &mut [&mut f1, &mut fm, &mut fp]);
    chk_fold(&s, &fm, &s_25h);
    chk_fold(&s, &fp, &pass_2d);
}

#[test]
fn the_fold_reproduces_coverage_before_a_lost_link_and_lost_link_during_run_rules() {
    let (case, store, core) = (
        drifts_then_opens(),
        DroppingStore::default(),
        ReferenceIntegrator::new(60 * SECOND),
    );
    let s = case.admit(&core, &store).unwrap();
    let b = s.conservation().basis();
    let (c4, c5) = (ldg_std(b, HOUR, 4 * HOUR, 1.0), ldg_std(b, HOUR, 5 * HOUR, 1.0));
    let mut f4 = CertificateFold::open(&s, &c4.policy).unwrap();
    let mut f5 = CertificateFold::open(&s, &c5.policy).unwrap();
    let s = step_folding(s, at(HOUR), &mut [&mut f4, &mut f5]);
    let lost = s.record().seal().digest();
    store.lost.borrow_mut().push(lost);
    let s = step_folding(s, at(4 * HOUR), &mut [&mut f4, &mut f5]);
    let miss_err = CertificateCheck::History(CheckpointError::HistoryMissing { seal: lost });
    assert_eq!(f4.certificate().unwrap_err().check(), miss_err);
    assert_eq!(f5.certificate().unwrap_err().check(), CertificateCheck::Coverage);
    assert_eq!(
        CertificateFold::open(&s, &c4.policy)
            .unwrap()
            .certificate()
            .unwrap_err()
            .check(),
        miss_err
    );
    assert_eq!(
        CertificateFold::open(&s, &c5.policy)
            .unwrap()
            .certificate()
            .unwrap_err()
            .check(),
        CertificateCheck::Coverage
    );

    let (c_cl, st_cl) = (TwoReservoirs::closed().unwrap(), DroppingStore::default());
    let mut s_cl = c_cl.admit(&core, &st_cl).unwrap();
    let l_cl = ldg_std(s_cl.conservation().basis(), HOUR, 4 * HOUR, 1.0);
    let mut f_cl = CertificateFold::open(&s_cl, &l_cl.policy).unwrap();
    let mut early = Vec::new();
    while s_cl.record().accepted().time() < at(2 * HOUR + 5 * 60 * SECOND) {
        let r;
        (s_cl, r) = accepted(s_cl.step());
        f_cl.advance(&s_cl).unwrap();
        if r.revision() <= 64 {
            early.push(r.seal().digest());
        }
    }
    st_cl.lost.borrow_mut().extend(early);
    let s_cl = step_folding(s_cl, at(4 * HOUR), &mut [&mut f_cl]);
    let live_cert = f_cl.certificate().unwrap();
    let clean_s = MemoryStore::default();
    let clean = run_until(c_cl.admit(&core, &clean_s).unwrap(), at(4 * HOUR))
        .ok()
        .unwrap();
    assert_eq!(
        format!("{live_cert:?}"),
        format!("{:?}", certify(&clean.conservation(), &l_cl.policy).unwrap())
    );
    drop(s_cl);

    let (c_pg, st_pg, c_1s) = (
        TwoReservoirs::closed().unwrap(),
        DroppingStore::default(),
        ReferenceIntegrator::new(SECOND),
    );
    let mut s_pg = c_pg.admit(&c_1s, &st_pg).unwrap();
    let l_pg = ldg_std(s_pg.conservation().basis(), 150 * SECOND, 300 * SECOND, 1.0);
    let mut f_pg = CertificateFold::open(&s_pg, &l_pg.policy).unwrap();
    let mut seals = Vec::new();
    for _ in 0..130 {
        let r;
        (s_pg, r) = accepted(s_pg.step());
        f_pg.advance(&s_pg).unwrap();
        seals.push(r.seal().digest());
    }
    st_pg.lost.borrow_mut().extend([seals[63], seals[127]]);
    let _ = step_folding(s_pg, at(300 * SECOND), &mut [&mut f_pg]);
    assert_eq!(
        f_pg.certificate().unwrap_err().check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: seals[63] })
    );

    // Resumed store switch + flaky keep recovery.
    struct FlakyKeep(MemoryStore, Cell<usize>);
    impl HistoryStore for FlakyKeep {
        fn resolve(&self, s: &Digest) -> Option<Vec<u8>> {
            self.0.resolve(s)
        }
        fn keep(&self, s: Digest, l: &[u8]) -> Result<(), CheckpointError> {
            let left = self.1.get();
            if left > 0 {
                self.1.set(left - 1);
                return Err(CheckpointError::HistoryMissing { seal: s });
            }
            self.0.keep(s, l)
        }
    }
    let (sa_st, sb_st) = (MemoryStore::default(), MemoryStore::default());
    let sa = c_pg.admit(&c_1s, &sa_st).unwrap();
    let l_sw = ldg_std(sa.conservation().basis(), 2 * SECOND, 4 * SECOND, 1.0);
    let mut f_sw = CertificateFold::open(&sa, &l_sw.policy).unwrap();
    let mut sb = Session::resume(
        &sa.checkpoint().unwrap(),
        sa.record().identity(),
        c_pg.body(),
        &c_1s,
        &sb_st,
    )
    .unwrap();
    for _ in 0..4 {
        (sb, _) = accepted(sb.step());
        f_sw.advance(&sb).unwrap();
    }
    chk_fold(&sb, &f_sw, &l_sw);

    let flaky = FlakyKeep(MemoryStore::default(), Cell::new(3));
    let mut sf = c_pg.admit(&c_1s, &flaky).unwrap();
    let (c2s, c4s) = (
        ldg_std(sf.conservation().basis(), 2 * SECOND, 2 * SECOND, 1.0),
        ldg_std(sf.conservation().basis(), 2 * SECOND, 4 * SECOND, 1.0),
    );
    let mut fl2 = CertificateFold::open(&sf, &c2s.policy).unwrap();
    let mut fl4 = CertificateFold::open(&sf, &c4s.policy).unwrap();
    let mut r2_seal = Digest::of_canonical(b"");
    for i in 1..=3 {
        let r;
        (sf, r) = accepted(sf.step());
        if i == 2 {
            r2_seal = r.seal().digest();
        }
        fl2.advance(&sf).unwrap();
        fl4.advance(&sf).unwrap();
    }
    assert_eq!(
        fl2.certificate().unwrap_err().check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: r2_seal })
    );
    chk_fold(&sf, &fl2, &c2s);
    assert_eq!(fl4.certificate().unwrap_err().check(), CertificateCheck::Coverage);
    chk_fold(&sf, &fl4, &c4s);
    let (sf, _) = accepted(sf.step());
    fl2.advance(&sf).unwrap();
    fl4.advance(&sf).unwrap();
    assert!(fl2.certificate().is_ok() && fl4.certificate().is_ok());
    chk_fold(&sf, &fl2, &c2s);
    chk_fold(&sf, &fl4, &c4s);
}

#[test]
fn the_fold_holds_bounded_memory_over_48_hours_and_does_not_grow_after_one_window() {
    let case = TwoReservoirs::closed().unwrap();
    let (core, store) = (ReferenceIntegrator::new(60 * SECOND), MemoryStore::default());
    let s = case.admit(&core, &store).unwrap();
    let b = s.conservation().basis();
    let (sliding, one) = (ldg_std(b, DAY, 2 * DAY, 1.0), ldg_std(b, DAY, DAY, 1.0));
    let mut fs = CertificateFold::open(&s, &sliding.policy).unwrap();
    let mut fo = CertificateFold::open(&s, &one.policy).unwrap();
    let s = step_folding(s, at(DAY), &mut [&mut fs, &mut fo]);
    let one_mem = fo.memory_bytes();
    let (s, pk1) = step_folding_peak(s, at(30 * HOUR), &mut fs);
    let (s, pk2) = step_folding_peak(s, at(2 * DAY), &mut fs);
    assert!(pk2 <= pk1 && pk2 < 64 * 1024 && one_mem < 4 * 1024);
    chk_fold(&s, &fs, &sliding);

    let (dc, ds) = (ng_solver::Core::new(100 * MILLISECOND), MemoryStore::default());
    let dsess = case.admit(&dc, &ds).unwrap();
    let dense = ldg_std(dsess.conservation().basis(), 60 * SECOND, 300 * SECOND, 1.0);
    let mut fd = CertificateFold::open(&dsess, &dense.policy).unwrap();
    let (dsess, _) = step_folding_peak(dsess, at(60 * SECOND), &mut fd);
    let (dsess, dpk1) = step_folding_peak(dsess, at(120 * SECOND), &mut fd);
    let (dsess, dpk2) = step_folding_peak(dsess, at(300 * SECOND), &mut fd);
    assert!(dpk2 <= dpk1 && dpk2 < 64 * 1024);
    chk_fold(&dsess, &fd, &dense);

    let a_body = arena_body().unwrap();
    let a_lens = arena_lens(&a_body).unwrap();
    let (ac, ast, orig) = (
        ng_solver::Core::new(10 * MILLISECOND),
        MemoryStore::default(),
        anchor_moment(),
    );
    let asess = admit_at(
        &a_body,
        arena_packet(&a_body).unwrap(),
        BoundaryPort::new(Vec::new()).unwrap(),
        &ac,
        &a_lens,
        orig,
        &ast,
    )
    .unwrap()
    .session;
    let ab = asess.conservation().basis();
    let sl_pol = Ledger::sliding(ab, SECOND, 3 * SECOND, 0.0, 1e-12, 1e4);
    let one_pol = Ledger::sliding(ab, 2 * SECOND, 2 * SECOND, 0.0, 1e-12, 1e4);
    let mut f_sl = CertificateFold::open(&asess, &sl_pol.policy).unwrap();
    let mut f_a1 = CertificateFold::open(&asess, &one_pol.policy).unwrap();
    let (asess, _) = step_folding_peak(asess, at(orig.nanoseconds() + SECOND), &mut f_sl);
    let (asess, spk2) = step_folding_peak(asess, at(orig.nanoseconds() + 2 * SECOND), &mut f_sl);
    for r in 1..=asess.record().revision() {
        let _ = r;
    }
    let f_a1_rebuilt = CertificateFold::open(&asess, &one_pol.policy).unwrap();
    chk_fold(&asess, &f_a1_rebuilt, &one_pol);
    let _ = &mut f_a1;
    let (asess, spk3) = step_folding_peak(asess, at(orig.nanoseconds() + 3 * SECOND), &mut f_sl);
    assert!(spk3 <= spk2 && spk3 < 3 * 1024 * 1024);
    chk_fold(&asess, &f_sl, &sl_pol);
}

#[test]
fn the_fold_checks_basis_and_undeclared_rhythm_before_any_step() {
    let body = breathing_body();
    let (core, store) = (
        ReferenceIntegrator::new(250 * MILLISECOND),
        MemoryStore::default(),
    );
    let s = admit_fixture(
        &body,
        breathing_packet(4.0, 1.0),
        BoundaryPort::new(Vec::new()).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let basis = s.conservation().basis();
    let miss_clk = Slot::from(LawName {
        owner: "Boundary",
        local: "other",
    });
    let undecl = Ledger::sliding(basis, 10 * SECOND, 10 * SECOND, 1e-6, 1e-9, 1e9).between_edges(
        miss_clk,
        (0, 10 * SECOND, 15 * SECOND),
        &[],
    );
    assert_eq!(
        CertificateFold::open(&s, &undecl.policy).err().map(|f| f.check()),
        Some(CertificateCheck::UndeclaredRhythm)
    );
    let other_c = TwoReservoirs::closed().unwrap();
    let other_p = Ledger::sliding(
        other_c.body().conserved_basis(),
        10 * SECOND,
        10 * SECOND,
        1e-6,
        1e-9,
        1e9,
    );
    assert_eq!(
        CertificateFold::open(&s, &other_p.policy)
            .err()
            .map(|f| f.check()),
        Some(CertificateCheck::Coverage)
    );
    let valid = Ledger::sliding(basis, 10 * SECOND, 10 * SECOND, 1e-6, 1e-9, 1e9);
    let fold = CertificateFold::open(&s, &valid.policy).unwrap();
    assert_eq!(
        (fold.span(), fold.certificate().unwrap_err().check()),
        (None, CertificateCheck::Coverage)
    );

    // Max windows, rebuilt missing link page order, prefix shrink memory constancy, and policy-before-walk.
    let c1s = ReferenceIntegrator::new(SECOND);
    let st_max = MemoryStore::default();
    let e_lens = other_c
        .body()
        .lens(Vec::new(), NonZeroU64::new(SECOND).unwrap())
        .unwrap();
    let adm = admit_at(
        other_c.body(),
        other_c.packet().unwrap(),
        BoundaryPort::new(Vec::new()).unwrap(),
        &c1s,
        &e_lens,
        at(2 * SECOND),
        &st_max,
    )
    .unwrap();
    let max_p = ldg_std(adm.session.conservation().basis(), u64::MAX, u64::MAX, 1.0);
    let mut f_max = CertificateFold::open(&adm.session, &max_p.policy).unwrap();
    let (s_max, _) = accepted(adm.session.step());
    f_max.advance(&s_max).unwrap();
    assert_eq!(
        f_max.certificate().unwrap_err().check(),
        CertificateCheck::Coverage
    );
    chk_fold(&s_max, &f_max, &max_p);

    let st_once = GivesOnce::default();
    let mut so = other_c.admit(&c1s, &st_once).unwrap();
    let mut seals = Vec::new();
    for _ in 0..129 {
        let r;
        (so, r) = accepted(so.step());
        seals.push(r.seal().digest());
    }
    st_once.once.borrow_mut().extend([seals[63], seals[127]]);
    let p100 = ldg_std(so.conservation().basis(), 100 * SECOND, 129 * SECOND, 1.0);
    assert_eq!(
        CertificateFold::open(&so, &p100.policy)
            .unwrap()
            .certificate()
            .unwrap_err()
            .check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: seals[63] })
    );

    let st_mem = MemoryStore::default();
    let mut sm = other_c.admit(&c1s, &st_mem).unwrap();
    let p1s = ldg_std(sm.conservation().basis(), SECOND, 2 * SECOND, 1.0);
    let mut mems = [0usize; 3];
    for rev in 1..=4_097 {
        (sm, _) = accepted(sm.step());
        for (idx, target) in [(0, 65), (1, 2_049), (2, 4_097)] {
            if rev == target {
                mems[idx] = CertificateFold::open(&sm, &p1s.policy).unwrap().memory_bytes();
            }
        }
    }
    assert_eq!((mems[1], mems[2]), (mems[0], mems[0]));

    let st_pol = GivesOnce::default();
    let sp = other_c.admit(&c1s, &st_pol).unwrap();
    let (sp, r1) = accepted(sp.step());
    let (sp, _) = accepted(sp.step());
    st_pol.once.borrow_mut().push(r1.seal().digest());
    st_pol.reads.set(0);
    let wrong_b = ldg_std(body.conserved_basis(), SECOND, 2 * SECOND, 1.0);
    assert_eq!(
        CertificateFold::open(&sp, &wrong_b.policy)
            .err()
            .map(|f| f.check()),
        Some(CertificateCheck::Coverage)
    );
    assert_eq!(st_pol.reads.get(), 0);
    let und_sp = ldg_std(sp.conservation().basis(), SECOND, 2 * SECOND, 1.0).between_edges(
        miss_clk,
        (0, SECOND, 2 * SECOND),
        &[],
    );
    assert_eq!(
        CertificateFold::open(&sp, &und_sp.policy)
            .err()
            .map(|f| f.check()),
        Some(CertificateCheck::UndeclaredRhythm)
    );
    assert_eq!(st_pol.reads.get(), 0);
}

#[test]
fn the_fold_refuses_another_fork_ancestry_even_with_the_same_branch_id_and_previous_seal() {
    let case = TwoReservoirs::closed().unwrap();
    let (core, store) = (ReferenceIntegrator::new(SECOND), MemoryStore::default());
    let r0 = case.admit(&core, &store).unwrap();
    let ck0 = r0.checkpoint().unwrap();
    let (r1, _) = accepted(r0.step());
    let (ck1, r1_seal) = (r1.checkpoint().unwrap(), r1.record().seal());
    let shared = branch(b"reused-branch");
    let (c0, _) = accepted(r1.rewind(&ck0, shared).unwrap().step());
    let (c1, _) = accepted(r1.rewind(&ck1, shared).unwrap().step());
    assert_eq!((c0.record().seal(), c1.record().revision()), (r1_seal, 2));
    let ledger = ldg_std(c0.conservation().basis(), SECOND, 2 * SECOND, 1.0);
    let mut fold = CertificateFold::open(&c0, &ledger.policy).unwrap();
    assert_eq!(fold.advance(&c1), Err(ConservationRefusal::OtherRun));
    let (c0, _) = accepted(c0.step());
    fold.advance(&c0).unwrap();
    chk_fold(&c0, &fold, &ledger);
}

#[test]
fn prefix_replay_stops_the_trailing_cursor_at_the_replayed_step() {
    let case = TwoReservoirs::closed().unwrap();
    let (core, store) = (ReferenceIntegrator::new(SECOND), MemoryStore::default());
    let s = accepted(accepted(case.admit(&core, &store).unwrap().step()).0.step()).0;
    let mut feed = s.conservation_feed();
    let mut seen = Vec::new();
    feed.take_prefix(at(0), |step| {
        let mut pulled = Vec::new();
        while let Some((rev, seg)) = step.next_trailing().unwrap() {
            pulled.push((rev, seg.interval()));
        }
        seen.push((step.revision(), pulled));
        true
    })
    .unwrap();
    assert_eq!(
        seen,
        vec![
            (1, vec![(1, iv(0, SECOND))]),
            (2, vec![(2, iv(SECOND, 2 * SECOND))])
        ]
    );
}
