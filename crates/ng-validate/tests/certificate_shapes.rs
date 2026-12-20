mod certificate_oracle;

use certificate_oracle::{Ledger, certified};
use core::cell::RefCell;
use ng_contract::*;
use ng_record::{CheckpointError, HistoryStore, Running, Session};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const HOUR: u64 = 3_600 * SECOND;
const STEP: u64 = 100 * MILLISECOND;
const PAIR_PRECISION: f64 = f64::EPSILON * f64::EPSILON / 2.0;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}

fn to<'m>(session: Session<'m, Running>, end: SimTime) -> Session<'m, Running> {
    run_until(session, end).unwrap_or_else(|s| panic!("{:?}", s.fault()))
}

fn start_of(failure: &CertificateFailure) -> u64 {
    failure.window().expect("window").start().nanoseconds()
}

fn delivery(id: &'static [u8], from: u64, to: u64, amount: f64) -> Delivery {
    Delivery {
        id,
        from: SimTime::from_ns(from),
        to: SimTime::from_ns(to),
        amount: m(amount),
    }
}

fn drifts_then_opens() -> TwoReservoirs {
    let held = 1e18;
    let d = vec![
        delivery(b"bulk", 0, 600 * SECOND, 600.0),
        delivery(
            b"below the pair's precision",
            2 * HOUR,
            4 * HOUR,
            held * PAIR_PRECISION / 4.0,
        ),
    ];
    TwoReservoirs::delivering([m(held), m(held)], d).expect("body")
}

#[derive(Default)]
struct Damaged {
    kept: MemoryStore,
    lost: RefCell<Vec<Digest>>,
    altered: RefCell<Vec<Digest>>,
}

impl HistoryStore for Damaged {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        if self.lost.borrow().contains(seal) {
            return None;
        }
        let mut link = self.kept.resolve(seal)?;
        if self.altered.borrow().contains(seal) {
            let last = link.len() - 1;
            link[last] ^= 1;
        }
        Some(link)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

#[test]
fn a_closure_failure_outranks_an_earlier_drift_failure() {
    let (case, store) = (drifts_then_opens(), MemoryStore::default());
    let core = ReferenceIntegrator::new(60 * SECOND);
    let sess = to(
        case.admit(&core, &store).expect("adm"),
        SimTime::from_ns(4 * HOUR),
    );
    let view = sess.conservation();
    let chk = |abs| {
        let e = certified(
            &view,
            &Ledger::sliding(view.basis(), HOUR, 4 * HOUR, abs, 1e-9, 1.0),
        )
        .unwrap_err();
        (e.check(), start_of(&e))
    };
    assert_eq!(chk(1e300), (CertificateCheck::Drift, 0));
    assert_eq!(chk(1e-24), (CertificateCheck::Closure, HOUR + 60 * SECOND));
}

#[test]
fn of_equal_worst_windows_the_earliest_is_kept() {
    let case = TwoReservoirs::delivering([m(1_000.0), m(1_000.0)], Vec::new()).expect("body");
    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(60 * SECOND));
    let sess = to(
        case.admit(&core, &store).expect("adm"),
        SimTime::from_ns(4 * HOUR),
    );
    let view = sess.conservation();
    let cert = certified(
        &view,
        &Ledger::sliding(view.basis(), HOUR, 4 * HOUR, 1e-24, 1e-9, 1e-6),
    )
    .expect("ok");
    let (res, zero) = (cert.results()[0], Compensated::ZERO.bits());
    assert_eq!(
        (res.worst_closure().bits(), res.worst_drift().bits()),
        (zero, zero)
    );
    let first = Interval::new(SimTime::from_ns(0), SimTime::from_ns(HOUR)).expect("hour");
    assert_eq!((res.closure_window(), res.drift_window()), (first, first));
}

#[test]
fn a_history_error_outranks_a_closure_failure_and_the_newer_of_two_bad_links_is_reported() {
    let (case, store) = (drifts_then_opens(), Damaged::default());
    let core = ReferenceIntegrator::new(60 * SECOND);
    let sess = to(case.admit(&core, &store).expect("adm"), SimTime::from_ns(HOUR));
    let early = sess.record().seal().digest();
    let sess = to(sess, SimTime::from_ns(3 * HOUR));
    let late = sess.record().seal().digest();
    let sess = to(sess, SimTime::from_ns(4 * HOUR));
    let view = sess.conservation();
    let ledger = Ledger::sliding(view.basis(), HOUR, 4 * HOUR, 1e-24, 1e-9, 1.0);
    assert_eq!(
        certified(&view, &ledger).unwrap_err().check(),
        CertificateCheck::Closure
    );
    let damaged = |lost: Digest, alt: Option<Digest>| {
        *store.lost.borrow_mut() = vec![lost];
        *store.altered.borrow_mut() = alt.into_iter().collect();
        certified(&view, &ledger).unwrap_err().check()
    };
    let miss = |seal| CertificateCheck::History(CheckpointError::HistoryMissing { seal });
    let alt = |seal| CertificateCheck::History(CheckpointError::HistoryAltered { seal });
    assert_eq!(damaged(late, None), miss(late));
    assert_eq!(damaged(late, Some(early)), miss(late));
    assert_eq!(damaged(early, Some(late)), alt(late));
}

#[test]
fn a_history_shorter_than_its_coverage_fails_coverage_before_a_bad_link_is_read() {
    let (case, store) = (drifts_then_opens(), Damaged::default());
    let core = ReferenceIntegrator::new(60 * SECOND);
    let sess = to(case.admit(&core, &store).expect("adm"), SimTime::from_ns(HOUR));
    let lost = sess.record().seal().digest();
    let sess = to(sess, SimTime::from_ns(4 * HOUR));
    let view = sess.conservation();
    *store.lost.borrow_mut() = vec![lost];
    let cov = |c| {
        certified(&view, &Ledger::sliding(view.basis(), HOUR, c, 1e-24, 1e-9, 1.0))
            .unwrap_err()
            .check()
    };
    assert_eq!(
        cov(4 * HOUR),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: lost })
    );
    assert_eq!(cov(5 * HOUR), CertificateCheck::Coverage);
}

fn certify_rounded(case: &TwoReservoirs, sess: &Session<'_, Running>, len: u64, span: u64) -> Certificate {
    let view = sess.conservation();
    let mut ledger = Ledger::sliding(view.basis(), len, span, 0.0, 1e-12, 1e9);
    ledger.policy = ledger
        .policy
        .admitting_row_rounding(case.body(), 7)
        .expect("policy");
    ledger.admit_row_rounding(case.body(), 7);
    certified(&view, &ledger).expect("rounded")
}

#[test]
fn a_shared_start_is_judged_by_both_of_its_pieces_and_the_earlier_ones_steps_are_reported() {
    let (span, len) = (6 * HOUR, 3 * HOUR + STEP / 2);
    let case = TwoReservoirs::delivering([m(600.0), m(424.0)], Vec::new())
        .expect("b")
        .until(SimTime::from_ns(span));
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(STEP));
    let sess = to(case.admit(&core, &store).expect("adm"), case.end());
    let water = certify_rounded(&case, &sess, len, span).results()[0];
    let worst = water.closure_window();
    let mut segs: Vec<Interval> = sess
        .conservation()
        .newest_first()
        .map(|s| s.expect("ok").interval())
        .collect();
    segs.reverse();
    let hold = |t: SimTime, eq: bool| {
        segs.iter()
            .position(|s| if eq { t <= s.end() } else { t < s.end() })
            .unwrap() as u64
    };
    let steps = |eq| hold(worst.end(), eq) - hold(worst.start(), eq) + 1;
    assert_ne!(steps(true), steps(false));
    assert_eq!(water.closure_last_places(), 7 * 3 * steps(true));
}

#[test]
fn the_worst_closure_reports_the_place_of_its_own_windows_closing_total() {
    let (span, len, from, start) = (6 * HOUR, 2 * HOUR, 10_200 * SECOND, [600.0, 424.0]);
    let d = vec![delivery(b"inflow", from, span, f64::from(1 << 20))];
    let case = TwoReservoirs::delivering(start.map(m), d)
        .expect("b")
        .until(SimTime::from_ns(span));
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(STEP));
    let sess = to(case.admit(&core, &store).expect("adm"), case.end());
    let water = certify_rounded(&case, &sess, len, span).results()[0];
    let end = water.closure_window().end().nanoseconds();
    let total =
        start[0] + start[1] + f64::from(1 << 20) * (end.saturating_sub(from) as f64 / (span - from) as f64);
    assert!(total >= 2_048.0);
    assert_eq!(
        water.closure_place().bits()[0],
        ((total.to_bits() >> 52) - 105) << 52
    );
}

fn two_pool_body() -> (CompiledBody, [SiteId; 2]) {
    let origin = || Position::new(m(0.0), m(0.0), m(0.0));
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let first = map.site::<VesselSegment>("first", origin());
    let second = map.site::<VesselSegment>("second", origin());
    map.contain(root.id(), first.id());
    map.contain(root.id(), second.id());
    let mut schema = Schema::new(map.finish().expect("anat")).expect("schema");
    for (n, s) in [("first-in", first.id()), ("second-in", second.id())] {
        schema
            .boundary::<Water>(n, BoundaryDirection::IntoBody, s, Space::Lumen)
            .expect("b");
    }
    let body = assemble(schema, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let class = RateClass::new(RateBand::Wave, 3_600 * SECOND)?;
        for n in ["first-in", "second-in"] {
            let BoundaryRoute { route, drive } = ports.route::<Water>(n)?;
            let rate = laws.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
        }
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    (body, [first.id(), second.id()])
}

fn water_event(boundary: &'static str, id: &[u8], from: u64, to: u64, amount: f64) -> BoundaryEvent {
    let w = WaterDelivery {
        boundary,
        amount: m(amount),
        ends: SimTime::from_ns(to),
    };
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(id)),
        SimTime::from_ns(from),
        BoundaryInput::Water(w),
    )
}

#[test]
fn among_windows_judged_together_a_later_closure_outranks_an_earlier_drift_and_an_earlier_closure_wins() {
    let (body, [first, second]) = two_pool_body();
    let (held, step) = (1e18, 60 * SECOND);
    let (tiny, span) = (held * PAIR_PRECISION / 4.0, HOUR + step);
    let win = |a, b| Some(Interval::new(SimTime::from_ns(a), SimTime::from_ns(b)).expect("win"));
    let lumen = |site| RowKind::Amount {
        site,
        space: Space::Lumen,
        species: Species::Water,
    };
    let qty_of = |site: SiteId| {
        body.conserved_basis()
            .combinations()
            .iter()
            .find(|c| {
                c.terms()
                    .iter()
                    .any(|&(r, _)| body.rows()[r.index()].kind() == lumen(site))
            })
            .expect("basis")
            .id()
    };
    let (fq, sq) = (qty_of(first), qty_of(second));
    assert!(fq.index() < sq.index());

    let run_pools = |starts: [f64; 2], evs: Vec<BoundaryEvent>, specs: &[(f64, f64, f64)]| {
        let mut p = ParameterPacket::new();
        p.start(lumen(first), m::<Water>(starts[0]), "synthetic")
            .expect("once");
        p.start(lumen(second), m::<Water>(starts[1]), "synthetic")
            .expect("once");
        let (core, store) = (ReferenceIntegrator::new(step), MemoryStore::default());
        let port = BoundaryPort::new(evs).expect("port");
        let sess = to(
            admit_fixture(&body, p, port, &core, &store).expect("adm"),
            SimTime::from_ns(span),
        );
        let view = sess.conservation();
        specs
            .iter()
            .map(|&(abs, rel, sc)| {
                let e =
                    certified(&view, &Ledger::sliding(view.basis(), HOUR, span, abs, rel, sc)).unwrap_err();
                (e.check(), e.quantity(), e.window())
            })
            .collect::<Vec<_>>()
    };

    for first_opens in [true, false] {
        let starts = if first_opens {
            [held, 1_000.0]
        } else {
            [1_000.0, held]
        };
        let (oi, di, oq, dq) = if first_opens {
            ("first-in", "second-in", fq, sq)
        } else {
            ("second-in", "first-in", sq, fq)
        };
        let evs = vec![
            water_event(oi, b"fill", 0, step, 10.0),
            water_event(oi, b"tiny", HOUR, span, tiny),
            water_event(di, b"drift", 0, HOUR, 600.0),
        ];
        let got = run_pools(starts, evs, &[(1e300, 1e-9, 100.0), (1e-24, 1e-9, 100.0)]);
        assert_eq!(got[0], (CertificateCheck::Drift, Some(dq), win(0, HOUR)));
        assert_eq!(
            got[1],
            (CertificateCheck::Closure, Some(oq), win(step, HOUR + step))
        );
    }

    let evs = vec![
        water_event("first-in", b"f-fill", 0, step, 10.0),
        water_event("first-in", b"f-tiny", HOUR, span, tiny),
        water_event("second-in", b"s-fill", 0, step, 10.0),
        water_event("second-in", b"s-tiny", step, HOUR, tiny),
    ];
    assert_eq!(
        run_pools([held, held], evs, &[(1e-24, 0.0, 1e9)])[0],
        (CertificateCheck::Closure, Some(sq), win(0, HOUR))
    );
}
