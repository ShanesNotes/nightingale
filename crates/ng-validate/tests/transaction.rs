mod certificate_oracle;
mod cores;

use certificate_oracle::{Ledger, certified};
use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use cores::forced_refusal::{ForcedRefusal, Refuser};
use cores::must_fail::{
    AlwaysHalves, EarlierAttempt, ForeignBody, ForeignHistory, ForeignProposal, ForeignRefusal,
    ForeignWorkspace, KeptHistory, MisplacedStage, NeverConverges, OneSample, OtherValues, PoisonedPoint,
    ProposesThroughAnotherBody, ReadsItsTicket, ShortWorkspace, ShowsTheDoubledSet, Spans, StaleIncrement,
    StaleProposal, SwappedTicket, TrialOutside, UnevenWeights, UnfitWeights, UnreachedStage, WrongWeight,
};
use cores::stages::{ForwardEuler, Heun, KeepsItsSpan};
use ng_contract::*;
use ng_record::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const HOUR: u64 = 3600 * SECOND;
const DAY: u64 = 24 * HOUR;
const CV_CIRC: LawName = LawName {
    owner: "CV",
    local: "circulation",
};

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn scales(abs: f64, rel: f64) -> ErrorScales {
    ErrorScales::uniform(measure(abs), measure(rel)).expect("positive")
}
fn stepped() -> TwoReservoirs {
    TwoReservoirs::stepped_inflow().expect("body")
}
fn reference(ns: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(ns)
}
fn euler(ns: u64) -> ForwardEuler {
    ForwardEuler { interval_ns: ns }
}
fn no_events() -> BoundaryPort {
    BoundaryPort::new(Vec::new()).expect("no event")
}
fn ns_law(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}
fn ns_mem(local: &'static str) -> RowKind {
    RowKind::Memory(ns_law(local).into())
}
fn ns_alg(local: &'static str) -> RowKind {
    RowKind::Algebraic(ns_law(local).into())
}
fn syn_d(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(
        ParameterKey::new(k),
        Binding::Body,
        measure::<Dimensionless>(v),
        "s",
    )
    .unwrap();
}
fn syn_r(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(
        ParameterKey::new(k),
        Binding::Body,
        measure::<Rate<Dimensionless>>(v),
        "s",
    )
    .unwrap();
}
fn start_d(p: &mut ParameterPacket<SyntheticFixture>, r: RowKind, v: f64) {
    p.start(r, measure::<Dimensionless>(v), "s").unwrap();
}
fn to(s: Session<'_, Running>, end: SimTime) -> Session<'_, Running> {
    run_until(s, end).unwrap_or_else(|st| panic!("{:?}", st.fault()))
}
fn accepted(step: Step<'_>) -> (Session<'_, Running>, StepReceipt) {
    match step {
        Step::Accepted(s, r) => (s, r),
        Step::Refused(s) => panic!("refused: {:?}", s.refused()),
        Step::Faulted(s) => panic!("faulted: {:?}", s.fault()),
    }
}
fn refused(step: Step<'_>) -> Session<'_, Retrying> {
    match step {
        Step::Refused(s) => s,
        Step::Accepted(..) => panic!("accepted"),
        Step::Faulted(s) => panic!("faulted: {:?}", s.fault()),
    }
}
fn fault_of(step: Step<'_>) -> EngineFault {
    match step {
        Step::Faulted(st) => *st.fault(),
        Step::Accepted(..) => panic!("accepted"),
        Step::Refused(s) => panic!("refused: {:?}", s.refused()),
    }
}
fn exhaust(mut att: Step<'_>) -> Session<'_, Faulted> {
    loop {
        att = match att {
            Step::Refused(s) => s.retry(),
            Step::Faulted(st) => return st,
            Step::Accepted(..) => panic!("accepted"),
        };
    }
}
fn step1_fault(core: &dyn CoupledSolver) -> EngineFaultKind {
    let ms = MemoryStore::default();
    fault_of(stepped().admit(core, &ms).unwrap().step()).kind()
}
fn step2_fault(core: &dyn CoupledSolver) -> EngineFaultKind {
    let ms = MemoryStore::default();
    let c = stepped();
    let (s, _) = accepted(c.admit(core, &ms).unwrap().step());
    fault_of(s.step()).kind()
}
fn hi(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn gate(case: TwoReservoirs) -> AccuracyPolicy {
    let c = vec![AccuracyCase::TwoReservoir(Box::new(case))];
    AccuracyPolicy::new(c, measure(5.0), measure(0.0), 100 * SECOND).unwrap()
}
fn ledger_policy(b: &ConservedBasis, drift: f64) -> Ledger {
    Ledger::sliding(b, DAY, 2 * DAY, 1e-24, 1e-9, drift)
}
fn ledger_policy_with(b: &ConservedBasis, abs: f64, rel: f64, drift: f64) -> Ledger {
    Ledger::sliding(b, DAY, 2 * DAY, abs, rel, drift)
}
fn total_received<S>(s: &Session<'_, S>, col: ColumnId) -> Compensated {
    let view = s.conservation();
    let seg = view.head().unwrap();
    let (f, r) = seg.exchange(col);
    let iv = seg.interval();
    f.on(iv).unwrap()[1].minus(r.on(iv).unwrap()[1])
}
fn delivery(id: &'static [u8], from_s: u64, to_s: u64, rate: f64) -> Delivery {
    let (from, to) = (SimTime::from_ns(from_s * SECOND), SimTime::from_ns(to_s * SECOND));
    Delivery {
        id,
        from,
        to,
        amount: measure(rate * (to_s - from_s) as f64),
    }
}
fn inflow_from(s: u64) -> TwoReservoirs {
    let d = Delivery {
        id: b"inflow",
        from: SimTime::from_ns(s * SECOND),
        to: SimTime::from_ns(100 * SECOND),
        amount: measure(1_000.0),
    };
    TwoReservoirs::delivering([measure(500_500.0), measure(499_500.0)], vec![d]).unwrap()
}
fn always_halves(sc: ErrorScales, fl: u64) -> AlwaysHalves {
    AlwaysHalves {
        interval_ns: 8 * SECOND,
        scales: sc,
        floor_ns: NonZeroU64::new(fl).unwrap(),
    }
}
fn vessel_chain(names: &[&'static str]) -> (Schema, Vec<SiteId>) {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let mut ids = Vec::new();
    for &nm in names {
        let s = map.site::<VesselSegment>(nm, origin());
        map.contain(root.id(), s.id());
        ids.push(s.id());
    }
    for w in ids.windows(2) {
        map.connect(Network::Vascular, w[0], w[1]);
    }
    (Schema::new(map.finish().unwrap()).unwrap(), ids)
}
fn reservoir_packet(body: &CompiledBody, e: f64, g: f64) -> ParameterPacket<SyntheticFixture> {
    let def = Binding::Network(Network::Vascular);
    let mut p = ParameterPacket::new();
    p.synthetic(ParameterKey::new("cv.e"), def, measure::<Elastance>(e), "s")
        .unwrap();
    p.synthetic(
        ParameterKey::new("cv.g"),
        def,
        measure::<Conductance<Water>>(g),
        "s",
    )
    .unwrap();
    for r in body.rows() {
        p.start(r.kind(), measure::<Water>(5.0), "s").unwrap();
    }
    p
}
fn water_event(name: &[u8], boundary: &'static str, from: u64, to: u64, amount: f64) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(name));
    let w = WaterDelivery {
        boundary,
        amount: measure(amount),
        ends: SimTime::from_ns(to),
    };
    BoundaryEvent::new(id, SimTime::from_ns(from), BoundaryInput::Water(w))
}

#[derive(Clone, Copy, PartialEq)]
enum EdgeLaw {
    Divides,
    PublishedDiv,
    TakesTheLog,
    TakesTheLogNearZero,
    Exponentiates,
}

fn refused_amounts(law: EdgeLaw) -> [f64; 2] {
    match law {
        EdgeLaw::Divides | EdgeLaw::TakesTheLog => [1.0, 0.0],
        EdgeLaw::PublishedDiv => [0.0, 1.0],
        EdgeLaw::TakesTheLogNearZero => [1.0, 1e-320],
        EdgeLaw::Exponentiates => [1e6, 1.0],
    }
}

fn edge_law_body_from(law: EdgeLaw, start: [f64; 2]) -> (CompiledBody, ParameterPacket<SyntheticFixture>) {
    let (mut sc, ids) = vessel_chain(&["a", "b"]);
    sc.partial_volume(measure(1.0)).unwrap();
    let (ck, hk, rk) = (
        ParameterKey::new("cv.g"),
        ParameterKey::new("cv.head"),
        ParameterKey::new("cv.reach"),
    );
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.cardiovascular()?.parts();
        let rt = ports.circulation(&mut laws);
        let g = laws.edge_parameter::<_, Conductance<Water>>(ck, Admissible::nonnegative());
        let h = laws.edge_parameter::<_, Pressure>(hk, Admissible::finite());
        let c = laws.edge_parameter::<_, Volume>(rk, Admissible::positive());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let flow = laws.edge_kernel(|mut k| {
            let (ua, da, rc) = (
                k.at_edge(&rt.from_amount()),
                k.at_edge(&rt.to_amount()),
                k.edge_parameter(&c),
            );
            let (up, dn) = (k.volume(ua), k.volume(da));
            let fac = match law {
                EdgeLaw::Divides => {
                    let q = k.divide(up, dn);
                    k.as_dimension::<_, Dimensionless>(q)
                }
                EdgeLaw::PublishedDiv => {
                    let q = k.divide(dn, up);
                    k.as_dimension::<_, Dimensionless>(q)
                }
                EdgeLaw::TakesTheLog | EdgeLaw::TakesTheLogNearZero => {
                    let q = k.divide(dn, rc);
                    let d = k.as_dimension::<_, Dimensionless>(q);
                    k.ln(d)
                }
                EdgeLaw::Exponentiates => {
                    let q = k.divide(up, rc);
                    let d = k.as_dimension::<_, Dimensionless>(q);
                    k.exp(d)
                }
            };
            let (gv, hv) = (k.edge_parameter(&g), k.edge_parameter(&h));
            let hd = k.scale(hv, fac);
            let fl = k.conductance_flow(gv, hd);
            k.finish(fl, laws.every_mode(), wave)
        });
        laws.transfer_along(&rt, flow);
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();
    let def = Binding::Network(Network::Vascular);
    let mut p = ParameterPacket::new();
    p.synthetic(ck, def, measure::<Conductance<Water>>(1.0), "s")
        .unwrap();
    p.synthetic(hk, def, measure::<Pressure>(1.0), "s").unwrap();
    if !matches!(law, EdgeLaw::Divides | EdgeLaw::PublishedDiv) {
        p.synthetic(rk, def, measure::<Volume>(1.0), "s").unwrap();
    }
    for (site, val) in [(ids[0], start[0]), (ids[1], start[1])] {
        let rk = RowKind::Amount {
            site,
            space: Space::Lumen,
            species: Species::Water,
        };
        p.start(rk, measure::<Water>(val), "s").unwrap();
    }
    (body, p)
}

fn refused_source_at_the_floor(law: EdgeLaw) -> RefusalSource {
    let ms = MemoryStore::default();
    let (body, pkt) = edge_law_body_from(law, [1.0, 1.0]);
    let inner = reference(4 * MILLISECOND);
    let cr = TrialOutside {
        inner: &inner,
        amounts: refused_amounts(law),
    };
    let st = exhaust(admit_fixture(&body, pkt, no_events(), &cr, &ms).unwrap().step());
    assert_eq!(
        (st.fault().kind(), st.refusals().len()),
        (EngineFaultKind::NoAdmissibleStep, 2)
    );
    let Some(NumericalRefusal::TrialDomain { source }) = st.fault().last_refusal() else {
        panic!("domain")
    };
    body.refusal_sources()[source.index()]
}

#[derive(Clone, Copy)]
enum NsKind {
    FilterOnly,
    Filter,
    UndefinedDiv,
    PositiveReading,
    RootSquare,
    TwoSlot,
    Singular,
    AlreadySolved,
}

fn ns_body(kind: NsKind) -> CompiledBody {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let sc = Schema::new(map.finish().unwrap()).unwrap();
    assemble(sc, |mut b| {
        let (mut laws, _) = b.nervous()?.parts();
        let reflex = RateClass::new(RateBand::Reflex, 3_600_000_000_000)?;
        let reflex1 = RateClass::new(RateBand::Reflex, SECOND)?;
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        match kind {
            NsKind::FilterOnly => {
                let fl = laws.state::<Dimensionless>("filter", Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let z = k.zero::<Rate<Dimensionless>>();
                    k.finish(z, laws.every_mode(), reflex)
                });
                laws.memory_rate(&fl, r);
            }
            NsKind::Filter => {
                let fl = laws.state::<Dimensionless>("filter", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let sp = laws
                    .parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
                let tg =
                    laws.parameter::<Dimensionless>(ParameterKey::new("ns.target"), Admissible::finite());
                let gn = laws.parameter::<Dimensionless>(ParameterKey::new("ns.gain"), Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let (t, m, s) = (k.parameter(&tg), k.state(&fl), k.parameter(&sp));
                    let v = k.relax(t, m, s);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.memory_rate(&fl, r);
                let cl = laws.kernel(|mut k| {
                    let (x, g, m) = (k.algebraic(&rd), k.parameter(&gn), k.state(&fl));
                    let gm = k.scale(g, m);
                    let v = k.subtract(x, gm);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsKind::UndefinedDiv => {
                let lv = laws.algebraic::<Pressure>("level", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let lo = laws.parameter::<Pressure>(ParameterKey::new("ns.low"), Admissible::finite());
                let un = laws.parameter::<Pressure>(ParameterKey::new("ns.unit"), Admissible::positive());
                let h = laws.kernel(|mut k| {
                    let (m, l) = (k.algebraic(&lv), k.parameter(&lo));
                    let v = k.subtract(m, l);
                    k.finish(v, laws.every_mode(), wave)
                });
                laws.residual(&lv, h);
                let cl = laws.kernel(|mut k| {
                    let (x, u, m) = (k.algebraic(&rd), k.parameter(&un), k.algebraic(&lv));
                    let q = k.divide(u, m);
                    let rt = k.as_dimension::<_, Dimensionless>(q);
                    let v = k.subtract(x, rt);
                    k.finish(v, laws.every_mode(), wave)
                });
                laws.residual(&rd, cl);
            }
            NsKind::PositiveReading => {
                let fl = laws.state::<Dimensionless>("filter", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::positive());
                let gn = laws.parameter::<Dimensionless>(ParameterKey::new("ns.gain"), Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let z = k.zero::<Rate<Dimensionless>>();
                    k.finish(z, laws.every_mode(), reflex)
                });
                laws.memory_rate(&fl, r);
                let cl = laws.kernel(|mut k| {
                    let (x, g, m) = (k.algebraic(&rd), k.parameter(&gn), k.state(&fl));
                    let gm = k.scale(g, m);
                    let v = k.subtract(x, gm);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsKind::RootSquare => {
                let mem = laws.state::<Dimensionless>("memory", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let rt = laws
                    .parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.rate"), Admissible::positive());
                let r = laws.kernel(|mut k| {
                    let v = k.parameter(&rt);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.memory_rate(&mem, r);
                let cl = laws.kernel(|mut k| {
                    let (x1, x2, m) = (k.algebraic(&rd), k.algebraic(&rd), k.state(&mem));
                    let sq = k.scale(x1, x2);
                    let v = k.subtract(sq, m);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsKind::TwoSlot => {
                for nm in ["first", "second"] {
                    let sl = laws.algebraic::<Dimensionless>(nm, Admissible::finite());
                    let cl = laws.kernel(|mut k| {
                        let v = k.algebraic(&sl);
                        k.finish(v, laws.every_mode(), wave)
                    });
                    laws.residual(&sl, cl);
                }
            }
            NsKind::Singular => {
                let mem = laws.state::<Dimensionless>("memory", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let rt = laws
                    .parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.rate"), Admissible::positive());
                let hd = laws.parameter::<Dimensionless>(ParameterKey::new("ns.held"), Admissible::finite());
                let fs = laws.parameter::<Dimensionless>(ParameterKey::new("ns.first"), Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let v = k.parameter(&rt);
                    k.finish(v, laws.every_mode(), reflex1)
                });
                laws.memory_rate(&mem, r);
                let cl = laws.kernel(|mut k| {
                    let (x, m1, c, m2, f) = (
                        k.algebraic(&rd),
                        k.state(&mem),
                        k.parameter(&hd),
                        k.state(&mem),
                        k.parameter(&fs),
                    );
                    let off = k.subtract(m1, c);
                    let sc = k.scale(x, off);
                    let mv = k.subtract(m2, f);
                    let v = k.add(sc, mv);
                    k.finish(v, laws.every_mode(), reflex1)
                });
                laws.residual(&rd, cl);
            }
            NsKind::AlreadySolved => {
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let mem = laws.state::<Dimensionless>("memory", Admissible::finite());
                let cl = laws.kernel(|mut k| {
                    let (x1, x2, m) = (k.algebraic(&rd), k.algebraic(&rd), k.state(&mem));
                    let d = k.subtract(x2, m);
                    let v = k.scale(x1, d);
                    k.finish(v, laws.every_mode(), wave)
                });
                laws.residual(&rd, cl);
                let sp = laws
                    .parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
                let r = laws.kernel(|mut k| {
                    let (z, s) = (k.zero::<Rate<Dimensionless>>(), k.parameter(&sp));
                    let v = k.subtract(z, s);
                    k.finish(v, laws.every_mode(), wave)
                });
                laws.memory_rate(&mem, r);
            }
        }
        b.add(laws.finish());
        b.compile()
    })
    .unwrap()
}

fn filter_only_packet() -> ParameterPacket<SyntheticFixture> {
    let mut p = ParameterPacket::new();
    start_d(&mut p, ns_mem("filter"), 1.0);
    p
}

fn filter_packet_with(sp: f64, tg: f64, gn: f64, m0: f64, x0: f64) -> ParameterPacket<SyntheticFixture> {
    let mut p = ParameterPacket::new();
    syn_r(&mut p, "ns.speed", sp);
    syn_d(&mut p, "ns.target", tg);
    syn_d(&mut p, "ns.gain", gn);
    start_d(&mut p, ns_mem("filter"), m0);
    start_d(&mut p, ns_alg("reading"), x0);
    p
}

fn boundary_vessel_body(
    dir: BoundaryDirection,
    backward: bool,
    rate_v: f64,
) -> (CompiledBody, ParameterPacket<SyntheticFixture>) {
    let (mut sc, ids) = vessel_chain(&["a", "b"]);
    sc.boundary::<Water>("exterior", dir, ids[0], Space::Lumen)
        .unwrap();
    let leak = ParameterKey::new("boundary.leak");
    let body = assemble(sc, |mut b| {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, cports) = b.cardiovascular()?.parts();
        let rt = cports.circulation(&mut cv);
        let fl = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), wave)
        });
        cv.transfer_along(&rt, fl);
        b.add(cv.finish());
        let (mut bd, bports) = b.boundary()?.parts();
        let BoundaryRoute { route: pair, .. } = bports.route::<Water>("exterior")?;
        let adm = if backward {
            Admissible::positive()
        } else {
            Admissible::nonnegative()
        };
        let rk = bd.parameter::<Rate<Water>>(leak, adm);
        let tr = bd.kernel(|mut k| {
            let rv = k.parameter(&rk);
            let v = if backward {
                let z = k.zero::<Rate<Water>>();
                k.subtract(z, rv)
            } else {
                rv
            };
            k.finish(v, bd.every_mode(), wave)
        });
        bd.transfer(Transfer::new(&pair, tr));
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let mut p = ParameterPacket::new();
    p.synthetic(leak, Binding::Body, measure::<Rate<Water>>(rate_v), "s")
        .unwrap();
    for r in body.rows() {
        p.start(r.kind(), measure::<Water>(100.0), "s").unwrap();
    }
    (body, p)
}

#[test]
fn forward_euler_past_rc_closes_every_ledger_and_fails_the_accuracy_gate() {
    let store = MemoryStore::default();
    let case = stepped();
    let core = euler(case.relaxation_ns() * 102 / 100);
    let mut session = case.admit(&core, &store).unwrap();
    while session.record().accepted().time() < SimTime::from_ns(48 * HOUR) {
        (session, _) = accepted(session.step());
    }
    let view = session.conservation();
    certified(&view, &ledger_policy(view.basis(), 1e12)).unwrap();
    let Err(AccuracyFailure::Exceeded { at, .. }) = accuracy(&core, &gate(stepped())) else {
        panic!("acc")
    };
    assert_eq!(at, SimTime::from_ns(100 * SECOND));
    let (first, _) = accepted(case.admit(&core, &store).unwrap().step());
    for row in case.rows() {
        assert!(!first.record().accepted().value(row).at_most(Compensated::ZERO));
    }
}

#[test]
fn a_forced_refusal_changes_nothing_and_the_retry_applies_the_delivery_once() {
    let store = MemoryStore::default();
    for by in [Refuser::Record, Refuser::Core] {
        let case = stepped();
        let (instant, deliv) = case.delivery().unwrap();
        let inner = reference(8 * SECOND);
        let core = ForcedRefusal {
            inner: &inner,
            at: instant,
            by,
        };
        let s0 = to(case.admit(&core, &store).unwrap(), instant);
        let (before, seal) = (s0.record().digests(), s0.record().seal());
        let sr = refused(s0.step());
        let ok = match by {
            Refuser::Record => matches!(sr.refused().reason(), NumericalRefusal::StageResidual { .. }),
            Refuser::Core => sr.refused().reason() == NumericalRefusal::IterationLimit,
        };
        assert!(ok);
        assert_eq!((sr.record().digests(), sr.record().seal()), (before, seal));
        let (s1, rc1) = accepted(sr.retry());
        assert_eq!(rc1.applied(), [deliv]);
        let (s2, rc2) = accepted(s1.step());
        assert_eq!(rc2.applied(), []);
        let s_end = to(s2, SimTime::from_ns(7_000 * SECOND));
        assert!((hi(total_received(&s_end, case.exterior().unwrap())) - 20_000.0).abs() < 1e-7);
    }
}

#[test]
fn a_core_that_books_one_sample_while_its_endpoint_came_from_other_stages_faults() {
    let store = MemoryStore::default();
    let case = stepped();
    let core = OneSample {
        interval_ns: 8 * SECOND,
    };
    let s = case.admit(&core, &store).unwrap();
    let before = s.record().digests();
    let Step::Faulted(st) = s.step() else {
        panic!("not faulted")
    };
    assert_eq!(
        (st.fault().kind(), st.record().digests()),
        (EngineFaultKind::MethodMismatch, before)
    );
}

#[test]
fn a_history_kept_across_a_posture_faults_with_method_mismatch() {
    let store = MemoryStore::default();
    let case = TwoReservoirs::closed().unwrap();
    let turn = SimTime::from_ns(40 * SECOND);
    let port = || {
        let seated = Posture::new(measure(1.0), Legs::SeatedDependent).unwrap();
        let ev = BoundaryEvent::new(
            InputId::new(Digest::of_canonical(b"sits up")),
            turn,
            BoundaryInput::Posture(seated),
        );
        BoundaryPort::new(vec![ev]).unwrap()
    };
    let honest = euler(8 * SECOND);
    let (_, rc) = accepted(
        to(
            admit_fixture(case.body(), case.packet().unwrap(), port(), &honest, &store).unwrap(),
            turn,
        )
        .step(),
    );
    assert!(rc.after_breakpoint());
    let core = KeptHistory {
        inner: euler(8 * SECOND),
        keeps_after: SimTime::from_ns(0),
    };
    let flt = fault_of(
        to(
            admit_fixture(case.body(), case.packet().unwrap(), port(), &core, &store).unwrap(),
            turn,
        )
        .step(),
    );
    assert_eq!((flt.kind(), flt.at()), (EngineFaultKind::MethodMismatch, turn));
}

#[test]
fn an_evaluation_from_an_earlier_attempt_is_a_binding_mismatch() {
    let store = MemoryStore::default();
    let case = stepped();
    let core = EarlierAttempt {
        inner: euler(8 * SECOND),
        kept: RefCell::new(None),
    };
    let s = refused(case.admit(&core, &store).unwrap().step());
    assert_eq!(fault_of(s.retry()).kind(), EngineFaultKind::BindingMismatch);
}

#[test]
fn an_estimate_above_one_at_the_floor_faults_and_never_publishes() {
    let store = MemoryStore::default();
    let case = stepped();
    let core = reference(8 * SECOND)
        .with_scales(scales(1e-3, 0.0))
        .with_floor(NonZeroU64::new(4 * SECOND).expect("a floor"));
    let s = case.admit(&core, &store).unwrap();
    let before = s.record().digests();
    let st = exhaust(s.step());
    let flt = st.fault();
    assert_eq!(
        (st.refusals().len(), flt.kind()),
        (1, EngineFaultKind::NoAdmissibleStep)
    );
    assert!(matches!(
        flt.last_refusal(),
        Some(NumericalRefusal::Accuracy { .. })
    ));
    assert_eq!(
        (flt.at(), flt.attempted_ns(), st.record().digests()),
        (SimTime::from_ns(0), 4 * SECOND, before)
    );
}

#[test]
fn a_halved_core_that_shows_the_doubled_set_on_a_continuing_ticket_faults_with_method_mismatch() {
    let store = MemoryStore::default();
    let case = inflow_from(0);
    let core = ShowsTheDoubledSet {
        inner: reference(8 * SECOND),
    };
    let (s, _) = accepted(case.admit(&core, &store).unwrap().step());
    let before = s.record().digests();
    let Step::Faulted(st) = s.step() else {
        panic!("not faulted")
    };
    assert_eq!(
        (st.fault().kind(), st.fault().at(), st.record().digests()),
        (
            EngineFaultKind::MethodMismatch,
            SimTime::from_ns(8 * SECOND),
            before
        )
    );
}

#[test]
fn a_halved_core_that_keeps_its_halves_after_a_breakpoint_faults_with_method_mismatch() {
    let store = MemoryStore::default();
    let case = inflow_from(16);
    let core = always_halves(scales(1.0, 1e-5), MILLISECOND);
    let s = to(case.admit(&core, &store).unwrap(), SimTime::from_ns(16 * SECOND));
    let before = s.record().digests();
    let Step::Faulted(st) = s.step() else {
        panic!("not faulted")
    };
    assert_eq!(
        (st.fault().kind(), st.fault().at(), st.record().digests()),
        (
            EngineFaultKind::MethodMismatch,
            SimTime::from_ns(16 * SECOND),
            before
        )
    );
}

#[test]
fn a_second_difference_above_one_at_the_floor_faults_and_never_publishes() {
    let store = MemoryStore::default();
    let case = stepped();
    let core = always_halves(scales(1e-3, 0.0), 4 * SECOND);
    let s = case.admit(&core, &store).unwrap();
    let before = s.record().digests();
    let st = exhaust(s.step());
    let flt = st.fault();
    assert_eq!(
        (st.refusals().len(), flt.kind()),
        (1, EngineFaultKind::NoAdmissibleStep)
    );
    assert!(matches!(
        flt.last_refusal(),
        Some(NumericalRefusal::Accuracy { .. })
    ));
    assert_eq!(
        (flt.at(), flt.attempted_ns(), st.record().digests()),
        (SimTime::from_ns(0), 4 * SECOND, before)
    );
}

#[test]
fn the_refusal_sources_list_each_rows_set_and_each_laws_operators() {
    let (body, _) = edge_law_body_from(EdgeLaw::Divides, [1.0, 1.0]);
    let rows: Vec<_> = body
        .rows()
        .iter()
        .map(|r| RefusalSource::Row { row: r.id() })
        .collect();
    assert_eq!(
        body.refusal_sources(),
        [
            rows[0],
            rows[1],
            RefusalSource::Divisor { law: CV_CIRC },
            RefusalSource::NonFinite { law: CV_CIRC }
        ]
    );
    let (log_body, _) = edge_law_body_from(EdgeLaw::TakesTheLog, [1.0, 1.0]);
    assert!(
        log_body
            .refusal_sources()
            .contains(&RefusalSource::LogarithmArgument { law: CV_CIRC })
    );
}

#[test]
fn closure_holds_over_every_window_and_drift_tells_a_closed_body_from_an_open_one() {
    let store = MemoryStore::default();
    let core = reference(60 * SECOND);
    let cl = TwoReservoirs::closed().unwrap();
    let s_cl = to(cl.admit(&core, &store).unwrap(), SimTime::from_ns(48 * HOUR));
    let view = s_cl.conservation();
    let pol = ledger_policy(view.basis(), 1e-6);
    let cert = certified(&view, &pol).unwrap();
    assert_eq!(
        (cert.pieces(), cert.seal(), cert.basis(), cert.policy()),
        (1440, view.seal(), view.basis().digest(), pol.digest())
    );
    let res = cert.results()[0];
    assert_eq!(
        (res.quantity(), res.closure_window().length_ns()),
        (view.basis().ids().next().unwrap(), 24 * HOUR)
    );
    assert!(
        res.worst_closure()
            .at_most(Compensated::of(&measure::<Water>(1e-24)))
    );
    assert!(
        res.worst_drift()
            .at_most(Compensated::of(&measure::<Water>(1e-6)))
    );

    let open = stepped();
    let s_op = to(open.admit(&core, &store).unwrap(), SimTime::from_ns(48 * HOUR));
    let v_op = s_op.conservation();
    certified(&v_op, &ledger_policy(v_op.basis(), 1e12)).unwrap();
    let fail = certified(&v_op, &ledger_policy(v_op.basis(), 1.0)).unwrap_err();
    assert_eq!(fail.check(), CertificateCheck::Drift);
    assert!(fail.window().is_some() && fail.quantity().is_some() && hi(fail.residual()) > 1.0);
}

#[test]
fn the_worst_window_can_start_inside_a_segment() {
    let store = MemoryStore::default();
    let d = vec![
        delivery(b"baseline", 0, 96_400, 1.0),
        delivery(b"high", 96_400, 116_400, 5.0),
    ];
    let case = TwoReservoirs::delivering([measure(500_500.0), measure(499_500.0)], d).unwrap();
    let c70 = reference(70 * SECOND);
    let s = to(case.admit(&c70, &store).unwrap(), SimTime::from_ns(48 * HOUR));
    let view = s.conservation();
    let res = certified(&view, &ledger_policy(view.basis(), 1e12))
        .unwrap()
        .results()[0];
    assert_eq!(res.drift_window().start(), SimTime::from_ns(30_000 * SECOND));
    assert!((hi(res.worst_drift()) - 166_400.0).abs() < 1e-3);
}

fn one_hour_of_a_steady_delivery(past_s: u64, drift: f64) -> Result<Certificate, CertificateFailure> {
    let store = MemoryStore::default();
    let d = vec![
        delivery(b"steady", 0, 3_600, 1.0),
        delivery(b"faster past the hour", 3_600, 3_720, 5.0),
    ];
    let case = TwoReservoirs::delivering([measure(1_000.0), measure(1_000.0)], d).unwrap();
    let c60 = reference(60 * SECOND);
    let s = to(
        case.admit(&c60, &store).unwrap(),
        SimTime::from_ns(HOUR + past_s * SECOND),
    );
    let view = s.conservation();
    certified(
        &view,
        &Ledger::sliding(view.basis(), HOUR, HOUR, 1e-24, 1e-9, drift),
    )
}

#[test]
fn a_history_one_window_long_is_certified_on_its_one_window() {
    let cert = one_hour_of_a_steady_delivery(0, 1e12).unwrap();
    let hour = Interval::new(SimTime::from_ns(0), SimTime::from_ns(HOUR)).unwrap();
    assert_eq!((cert.pieces(), cert.span()), (1, hour));
    let res = cert.results()[0];
    assert_eq!((res.closure_window(), res.drift_window()), (hour, hour));
    assert!(
        res.worst_closure()
            .at_most(Compensated::of(&measure::<Water>(1e-24)))
    );
    assert!((hi(res.worst_drift()) - 3_600.0).abs() < 1e-6);
    let fail = one_hour_of_a_steady_delivery(0, 3_599.0).unwrap_err();
    assert_eq!(
        (fail.check(), fail.window()),
        (CertificateCheck::Drift, Some(hour))
    );
}

#[test]
fn a_coverage_of_one_window_is_the_window_from_admission_however_far_the_history_runs() {
    let cert = one_hour_of_a_steady_delivery(120, 3_700.0).unwrap();
    let hour = Interval::new(SimTime::from_ns(0), SimTime::from_ns(HOUR)).unwrap();
    assert_eq!(cert.pieces(), 1);
    let res = cert.results()[0];
    assert_eq!((res.closure_window(), res.drift_window()), (hour, hour));
    assert!((hi(res.worst_drift()) - 3_600.0).abs() < 1e-6);
}

#[test]
fn coverage_under_48_hours_and_a_policy_of_another_basis_fail() {
    let store = MemoryStore::default();
    let core = reference(60 * SECOND);
    let case = stepped();
    let s30 = to(case.admit(&core, &store).unwrap(), SimTime::from_ns(30 * HOUR));
    let v30 = s30.conservation();
    assert_eq!(
        certified(&v30, &ledger_policy(v30.basis(), 1e12))
            .unwrap_err()
            .check(),
        CertificateCheck::Coverage
    );

    let s0 = case.admit(&core, &store).unwrap();
    let v0 = s0.conservation();
    assert_eq!(
        certified(&v0, &ledger_policy(v0.basis(), 1e12))
            .unwrap_err()
            .check(),
        CertificateCheck::Coverage
    );

    let (sc3, _) = vessel_chain(&["a", "b", "c"]);
    let three = assemble(sc3, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let rt = ports.circulation(&mut cv);
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let fl = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), wave)
        });
        cv.transfer_along(&rt, fl);
        b.add(cv.finish());
        b.compile()
    })
    .unwrap();
    let s48 = to(case.admit(&core, &store).unwrap(), SimTime::from_ns(48 * HOUR));
    let v48 = s48.conservation();
    assert_eq!(
        certified(&v48, &ledger_policy(three.conserved_basis(), 1e12))
            .unwrap_err()
            .check(),
        CertificateCheck::Coverage
    );
}

#[test]
fn mismatch_refusal_domain_and_retry_laws() {
    let ms = MemoryStore::default();
    let case = stepped();

    let heun = Heun {
        interval_ns: 8 * SECOND,
    };
    let s_heun = to(case.admit(&heun, &ms).unwrap(), SimTime::from_ns(80 * SECOND));
    assert_eq!(s_heun.record().accepted().time(), SimTime::from_ns(80 * SECOND));

    assert_eq!(
        step1_fault(&MisplacedStage {
            interval_ns: 8 * SECOND
        }),
        EngineFaultKind::MethodMismatch
    );
    assert_eq!(
        step1_fault(&WrongWeight {
            interval_ns: 8 * SECOND
        }),
        EngineFaultKind::MethodMismatch
    );
    assert_eq!(
        step1_fault(&ForeignHistory {
            inner: euler(8 * SECOND)
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step1_fault(&UnevenWeights {
            interval_ns: 8 * SECOND
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step1_fault(&UnfitWeights {
            interval_ns: 8 * SECOND
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&StaleProposal {
            inner: euler(8 * SECOND),
            kept: RefCell::new(None)
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&StaleIncrement {
            inner: euler(SECOND),
            kept: RefCell::new(None)
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&SwappedTicket {
            inner: euler(8 * SECOND),
            kept: RefCell::new(None)
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&ForeignRefusal {
            inner: euler(8 * SECOND),
            kept: RefCell::new(None)
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&Spans {
            inner: euler(8 * SECOND),
            then_ns: 0
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step2_fault(&Spans {
            inner: euler(8 * SECOND),
            then_ns: u64::MAX
        }),
        EngineFaultKind::BindingMismatch
    );

    let vals = case.other_values().unwrap();
    let inner8 = reference(8 * SECOND);
    let rid = RunIdentity::new(
        case.body().model_hash(),
        vals.packet_hash(),
        Seed::new([0; 4]),
        inner8.resolution(),
    );
    assert_eq!(
        step1_fault(&OtherValues {
            body: case.body(),
            values: &vals,
            identity: &rid,
            inner: inner8
        }),
        EngineFaultKind::MethodMismatch
    );

    let (d_start, _) = case.delivery().unwrap();
    for (ka, bp) in [
        (SimTime::from_ns(0), d_start),
        (d_start, SimTime::from_ns(6_000 * SECOND)),
    ] {
        let cr = KeptHistory {
            inner: euler(8 * SECOND),
            keeps_after: ka,
        };
        let flt = fault_of(to(case.admit(&cr, &ms).unwrap(), bp).step());
        assert_eq!((flt.kind(), flt.at()), (EngineFaultKind::MethodMismatch, bp));
    }

    let eu8 = euler(8 * SECOND);
    let nc12 = NeverConverges {
        interval_ns: 8 * SECOND,
        budget: 12,
    };
    let s_ref = refused(case.admit(&nc12, &ms).unwrap().step());
    let (moved, _) = accepted(case.admit(&eu8, &ms).unwrap().step());
    let Err(TrialFailure::EngineFault(flt)) = moved
        .record()
        .attempt(&eu8, Attempt::After(s_ref.refused()))
        .map(|_| ())
    else {
        panic!("fault");
    };
    assert_eq!(flt.kind(), EngineFaultKind::BindingMismatch);

    let closed = TwoReservoirs::closed().unwrap();
    let host_cl = closed.admit(&eu8, &ms).unwrap();
    let cl_vals = closed.other_values().unwrap();
    assert_eq!(
        step1_fault(&ForeignBody {
            inner: euler(8 * SECOND),
            body: closed.body(),
            values: &cl_vals,
            identity: host_cl.record().identity(),
            accepted: host_cl.record().accepted(),
        }),
        EngineFaultKind::BindingMismatch
    );
    assert_eq!(
        step1_fault(&ForeignProposal {
            inner: euler(8 * SECOND),
            body: closed.body(),
            values: &cl_vals,
            identity: host_cl.record().identity(),
            accepted: host_cl.record().accepted(),
        }),
        EngineFaultKind::BindingMismatch
    );

    let lone = ns_body(NsKind::FilterOnly);
    let host_l = admit_fixture(&lone, filter_only_packet(), no_events(), &eu8, &ms).unwrap();
    let l_vals = lone.bind(filter_only_packet()).unwrap();
    assert_eq!(
        step1_fault(&ForeignWorkspace {
            inner: euler(8 * SECOND),
            body: &lone,
            values: &l_vals,
            identity: host_l.record().identity(),
            accepted: host_l.record().accepted(),
        }),
        EngineFaultKind::BindingMismatch
    );

    let eu1 = euler(SECOND);
    let host_c1 = closed.admit(&eu1, &ms).unwrap();
    let fb = ns_body(NsKind::Filter);
    let prop_short = ProposesThroughAnotherBody {
        inner: euler(SECOND),
        foreign: closed.body(),
        values: &cl_vals,
        identity: host_c1.record().identity(),
        accepted: host_c1.record().accepted(),
        stash: None,
    };
    let s_ps = admit_fixture(
        &fb,
        filter_packet_with(0.01, 2.0, 3.0, 1.0, 3.0),
        no_events(),
        &prop_short,
        &ms,
    )
    .unwrap();
    assert_eq!(fault_of(s_ps.step()).kind(), EngineFaultKind::BindingMismatch);

    let ts = ns_body(NsKind::TwoSlot);
    let ts_pkt = || {
        let mut p = ParameterPacket::new();
        start_d(&mut p, ns_alg("first"), 0.0);
        start_d(&mut p, ns_alg("second"), 0.0);
        p
    };
    let host_ts = admit_fixture(&ts, ts_pkt(), no_events(), &eu1, &ms).unwrap();
    let ts_vals = ts.bind(ts_pkt()).unwrap();
    let prop_stash = ProposesThroughAnotherBody {
        inner: euler(SECOND),
        foreign: &ts,
        values: &ts_vals,
        identity: host_ts.record().identity(),
        accepted: host_ts.record().accepted(),
        stash: Some([1234.5, 6789.25]),
    };
    assert_eq!(
        fault_of(closed.admit(&prop_stash, &ms).unwrap().step()).kind(),
        EngineFaultKind::BindingMismatch
    );

    let small_s = admit_fixture(&lone, filter_only_packet(), no_events(), &eu1, &ms).unwrap();
    let sw_core = ShortWorkspace {
        inner: euler(SECOND),
        body: closed.body(),
        values: &cl_vals,
        identity: host_c1.record().identity(),
        accepted: small_s.record().accepted(),
    };
    assert_eq!(
        fault_of(closed.admit(&sw_core, &ms).unwrap().step()).kind(),
        EngineFaultKind::BindingMismatch
    );

    let rt_core = ReadsItsTicket {
        inner: euler(8 * SECOND),
        reads: RefCell::new(Vec::new()),
    };
    accepted(case.admit(&rt_core, &ms).unwrap().step());
    let bm = Some(EngineFaultKind::BindingMismatch);
    assert_eq!(*rt_core.reads.borrow(), [(None, bm, bm)]);

    for c_acc in [
        &reference(8 * SECOND).with_scales(scales(0.01, 0.0)) as &dyn CoupledSolver,
        &always_halves(scales(0.01, 0.0), MILLISECOND),
    ] {
        let sr = refused(case.admit(c_acc, &ms).unwrap().step());
        assert!(matches!(sr.refused().reason(), NumericalRefusal::Accuracy { .. }));
        assert_eq!(sr.refused().retry_ns(), 4 * SECOND);
        assert_eq!(
            accepted(sr.retry()).0.record().accepted().time(),
            SimTime::from_ns(4 * SECOND)
        );
    }

    let nc3 = NeverConverges {
        interval_ns: 8 * SECOND,
        budget: 3,
    };
    let st3 = exhaust(case.admit(&nc3, &ms).unwrap().step());
    assert_eq!(
        (
            st3.fault().kind(),
            st3.fault().last_refusal(),
            st3.refusals().len()
        ),
        (
            EngineFaultKind::NoAdmissibleStep,
            Some(NumericalRefusal::IterationLimit),
            3
        )
    );
    let nc2 = NeverConverges {
        interval_ns: 8 * SECOND,
        budget: 2,
    };
    let st2 = exhaust(case.admit(&nc2, &ms).unwrap().step());
    assert_eq!(
        (
            st2.refusals().len(),
            st2.refusals()[0].attempted_ns(),
            st2.refusals()[1].attempted_ns(),
            st2.refusals()[1].at()
        ),
        (2, 8 * SECOND, 4 * SECOND, SimTime::from_ns(0))
    );

    let unreached = UnreachedStage {
        inner: reference(8 * SECOND),
    };
    let sr_u = refused(case.admit(&unreached, &ms).unwrap().step());
    assert!(matches!(
        sr_u.refused().reason(),
        NumericalRefusal::StageResidual { .. }
    ));

    let neg_c = TwoReservoirs::delivering([measure(500_500.0), measure(499_500.0)], Vec::new()).unwrap();
    let eu20 = euler(20 * neg_c.relaxation_ns());
    let (s_n1, _) = accepted(neg_c.admit(&eu20, &ms).unwrap().step());
    let sr_n2 = refused(s_n1.step());
    let NumericalRefusal::TrialDomain { source: sn } = sr_n2.refused().reason() else {
        panic!("domain")
    };
    assert_eq!(
        neg_c.body().refusal_sources()[sn.index()],
        RefusalSource::Row { row: neg_c.rows()[1] }
    );

    let poisoned = PoisonedPoint {
        inner: euler(8 * SECOND),
    };
    let sr_p = refused(case.admit(&poisoned, &ms).unwrap().step());
    let NumericalRefusal::TrialDomain { source: sp } = sr_p.refused().reason() else {
        panic!("domain")
    };
    assert_eq!(
        case.body().refusal_sources()[sp.index()],
        RefusalSource::Row { row: case.rows()[1] }
    );

    for (law, exp) in [
        (EdgeLaw::Divides, RefusalSource::Divisor { law: CV_CIRC }),
        (
            EdgeLaw::TakesTheLog,
            RefusalSource::LogarithmArgument { law: CV_CIRC },
        ),
        (EdgeLaw::Exponentiates, RefusalSource::NonFinite { law: CV_CIRC }),
        (
            EdgeLaw::TakesTheLogNearZero,
            RefusalSource::NonFinite { law: CV_CIRC },
        ),
    ] {
        assert_eq!(refused_source_at_the_floor(law), exp);
    }

    let (b_ln0, p_ln0) = edge_law_body_from(EdgeLaw::TakesTheLogNearZero, [1.0, 1e-320]);
    assert_eq!(
        admit_fixture(&b_ln0, p_ln0, no_events(), &reference(4 * MILLISECOND), &ms).err(),
        Some(InitializationFailure::Undefined { law: CV_CIRC })
    );

    let (b_exp, p_exp) = edge_law_body_from(EdgeLaw::Exponentiates, [1.0, 1.0]);
    let eu4ms = euler(4 * MILLISECOND);
    let tr_exp = TrialOutside {
        inner: &eu4ms,
        amounts: refused_amounts(EdgeLaw::Exponentiates),
    };
    let sr_exp = refused(
        admit_fixture(&b_exp, p_exp, no_events(), &tr_exp, &ms)
            .unwrap()
            .step(),
    );
    let NumericalRefusal::TrialDomain { source: s_exp } = sr_exp.refused().reason() else {
        panic!("domain")
    };
    assert_eq!(
        b_exp.refusal_sources()[s_exp.index()],
        RefusalSource::NonFinite { law: CV_CIRC }
    );

    let (b_pd, p_pd) = edge_law_body_from(EdgeLaw::PublishedDiv, [1.0, 1.0]);
    let sr_pd = refused(admit_fixture(&b_pd, p_pd, no_events(), &eu1, &ms).unwrap().step());
    let NumericalRefusal::TrialDomain { source: s_pd } = sr_pd.refused().reason() else {
        panic!("domain")
    };
    assert_eq!(
        b_pd.refusal_sources()[s_pd.index()],
        RefusalSource::Divisor { law: CV_CIRC }
    );
    assert_eq!(
        accepted(sr_pd.retry()).0.record().accepted().time(),
        SimTime::from_ns(SECOND / 2)
    );

    for el in [EdgeLaw::Divides, EdgeLaw::TakesTheLog, EdgeLaw::Exponentiates] {
        let (b, p) = edge_law_body_from(el, refused_amounts(el));
        assert_eq!(
            admit_fixture(&b, p, no_events(), &reference(SECOND), &ms).err(),
            Some(InitializationFailure::Undefined { law: CV_CIRC })
        );
    }
}

struct ForwardEulerWithScale {
    inner: ForwardEuler,
    scales: ErrorScales,
}
impl CoupledSolver for ForwardEulerWithScale {
    fn resolution(&self) -> DeclaredResolution {
        DeclaredResolution::new(
            Digest::of_canonical(b"forward euler, tight"),
            NonZeroU64::new(MILLISECOND).unwrap(),
            12,
            ArithmeticProfile::contract_v1(),
            StageScheme::forward_euler(),
            self.scales,
        )
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(p, t)
    }
}

fn newton_reaches_the_root(rate: f64, interval_ns: u64) {
    let ms = MemoryStore::default();
    let body = ns_body(NsKind::RootSquare);
    let mut p = ParameterPacket::new();
    syn_r(&mut p, "ns.rate", rate);
    start_d(&mut p, ns_mem("memory"), 1.0);
    start_d(&mut p, ns_alg("reading"), 1.0);
    let cr = reference(interval_ns)
        .with_floor(NonZeroU64::MIN)
        .with_scales(scales(1e-14, 0.0));
    let (s, _) = accepted(admit_fixture(&body, p, no_events(), &cr, &ms).unwrap().step());
    let root = (1.0 + rate * interval_ns as f64 / 1e9).sqrt();
    assert!((hi(s.record().accepted().value(body.rows()[1].id())) - root).abs() < 1e-12);
}

#[test]
fn binding_packet_timeline_identity_and_newton_laws() {
    let ms = MemoryStore::default();
    let (sc_m, _) = vessel_chain(&["a", "b"]);
    let mode_body = assemble(sc_m, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let rt = ports.circulation(&mut cv);
        let _ = cv.modes("valve", ["open", "shut"]);
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let fl = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), wave)
        });
        cv.transfer_along(&rt, fl);
        b.add(cv.finish());
        b.compile()
    })
    .unwrap();
    let valve = LawName {
        owner: "CV",
        local: "valve",
    }
    .into();
    assert_eq!(
        mode_body.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::ModesNotYetRun { variable: valve })
    );

    let case = stepped();
    let body = case.body();
    let bound = body.bind(reservoir_packet(body, 1.0, 0.5)).unwrap();
    let def = Binding::Network(Network::Vascular);
    let mut rev = ParameterPacket::new();
    for r in body.rows().iter().map(Row::kind).rev() {
        rev.start(r, measure::<Water>(5.0), "s").unwrap();
    }
    rev.synthetic(
        ParameterKey::new("cv.g"),
        def,
        measure::<Conductance<Water>>(0.5),
        "s",
    )
    .unwrap();
    rev.synthetic(ParameterKey::new("cv.e"), def, measure::<Elastance>(1.0), "s")
        .unwrap();
    assert_eq!(body.bind(rev).unwrap().packet_hash(), bound.packet_hash());
    assert_ne!(
        body.bind(reservoir_packet(body, 1.0, 0.25))
            .unwrap()
            .packet_hash(),
        bound.packet_hash()
    );

    let site_b = body
        .parameters()
        .iter()
        .find(|s| s.key() == ParameterKey::new("cv.e"))
        .unwrap()
        .binding();
    let mut p_ov = reservoir_packet(body, 1.0, 0.5);
    p_ov.synthetic(ParameterKey::new("cv.e"), site_b, measure::<Elastance>(2.0), "s")
        .unwrap();
    assert_ne!(body.bind(p_ov).unwrap().packet_hash(), bound.packet_hash());

    let (ek, gk, sk) = (
        ParameterKey::new("cv.e"),
        ParameterKey::new("cv.g"),
        ParameterKey::new("cv.stray"),
    );
    let bind_err = |p| body.bind(p).err().unwrap();
    let mut unb = ParameterPacket::new();
    unb.synthetic(ek, def, measure::<Elastance>(1.0), "s").unwrap();
    assert!(matches!(bind_err(unb), AdmissionError::UnboundParameter { key, .. } if key == gk));
    let mut unk = reservoir_packet(body, 1.0, 0.5);
    unk.synthetic(sk, def, measure::<Elastance>(1.0), "s").unwrap();
    assert_eq!(
        bind_err(unk),
        AdmissionError::UnknownParameter {
            key: sk,
            binding: def
        }
    );
    let mut dup_p = reservoir_packet(body, 1.0, 0.5);
    assert_eq!(
        dup_p.synthetic(ek, def, measure::<Elastance>(2.0), "s"),
        Err(AdmissionError::DuplicateParameter {
            key: ek,
            binding: def
        })
    );
    assert!(
        matches!(bind_err(reservoir_packet(body, -1.0, 0.5)), AdmissionError::ParameterOutsideSet { key, .. } if key == ek)
    );
    let mut wr_d = ParameterPacket::new();
    wr_d.synthetic(ek, def, measure::<Pressure>(1.0), "s").unwrap();
    wr_d.synthetic(gk, def, measure::<Conductance<Water>>(1.0), "s")
        .unwrap();
    assert!(matches!(bind_err(wr_d), AdmissionError::ParameterDimension { key, .. } if key == ek));

    let rks: Vec<_> = body.rows().iter().map(Row::kind).collect();
    let base_eg = || {
        let mut p = ParameterPacket::new();
        p.synthetic(ek, def, measure::<Elastance>(1.0), "s").unwrap();
        p.synthetic(gk, def, measure::<Conductance<Water>>(1.0), "s")
            .unwrap();
        p
    };
    assert_eq!(bind_err(base_eg()), AdmissionError::MissingStart { row: rks[0] });
    let mut unk_r = reservoir_packet(body, 1.0, 0.5);
    start_d(&mut unk_r, ns_mem("nothing"), 0.0);
    assert_eq!(
        bind_err(unk_r),
        AdmissionError::UnknownStart {
            row: ns_mem("nothing")
        }
    );
    let mut dup_r = reservoir_packet(body, 1.0, 0.5);
    assert_eq!(
        dup_r.start(rks[0], measure::<Water>(1.0), "s"),
        Err(AdmissionError::DuplicateStart { row: rks[0] })
    );
    let mut pr_r = base_eg();
    pr_r.start(rks[0], measure::<Pressure>(1.0), "s").unwrap();
    pr_r.start(rks[1], measure::<Water>(1.0), "s").unwrap();
    assert_eq!(bind_err(pr_r), AdmissionError::StartDimension { row: rks[0] });
    let mut neg_r = base_eg();
    neg_r.start(rks[0], measure::<Water>(-1.0), "s").unwrap();
    neg_r.start(rks[1], measure::<Water>(1.0), "s").unwrap();
    assert_eq!(bind_err(neg_r), AdmissionError::StartOutsideSet { row: rks[0] });

    let xid = InputId::new(Digest::of_canonical(b"x"));
    for (evs, err) in [
        (
            vec![water_event(b"x", "exterior", 5, 5, 1.0)],
            AdmissionError::EmptyDelivery { id: xid },
        ),
        (
            vec![water_event(b"x", "exterior", 5, 4, 1.0)],
            AdmissionError::EmptyDelivery { id: xid },
        ),
        (
            vec![water_event(b"x", "exterior", 5, 6, -1.0)],
            AdmissionError::NegativeDelivery { id: xid },
        ),
        (
            vec![
                water_event(b"x", "exterior", 5, 6, 1.0),
                water_event(b"x", "exterior", 5, 6, 2.0),
            ],
            AdmissionError::InputConflict { id: xid },
        ),
    ] {
        assert_eq!(BoundaryPort::new(evs).err(), Some(err));
    }
    let bp_unk = BoundaryPort::new(vec![water_event(b"x", "outflow", 5, 6, 1.0)]).unwrap();
    assert_eq!(
        body.initialization(
            body.bind(reservoir_packet(body, 1.0, 0.5)).unwrap(),
            bp_unk,
            InitializationRequest::at(SimTime::from_ns(0))
        )
        .err(),
        Some(AdmissionError::UnknownBoundary { name: "outflow" })
    );
    let bp_early = BoundaryPort::new(vec![water_event(b"x", "exterior", 5, 6, 1.0)]).unwrap();
    assert_eq!(
        body.initialization(
            body.bind(reservoir_packet(body, 1.0, 0.5)).unwrap(),
            bp_early,
            InitializationRequest::at(SimTime::from_ns(6))
        )
        .err(),
        Some(AdmissionError::EventBeforeHead { id: xid })
    );
    let ov_id = InputId::new(Digest::of_canonical(b"overflow"));
    assert_eq!(
        BoundaryPort::new(vec![water_event(b"overflow", "exterior", 0, 1, 1e300)]).err(),
        Some(AdmissionError::UnboundedDelivery { id: ov_id })
    );

    let open10 = TwoReservoirs::delivering([measure(10.0), measure(10.0)], Vec::new()).unwrap();
    let bp_dup = BoundaryPort::new(vec![
        water_event(b"x", "exterior", SECOND, 2 * SECOND, 3.0),
        water_event(b"x", "exterior", SECOND, 2 * SECOND, 3.0),
    ])
    .unwrap();
    let c1 = reference(SECOND);
    let s_dup = to(
        admit_fixture(
            open10.body(),
            reservoir_packet(open10.body(), 1.0, 0.001),
            bp_dup,
            &c1,
            &ms,
        )
        .unwrap(),
        SimTime::from_ns(3 * SECOND),
    );
    assert!((hi(total_received(&s_dup, open10.exterior().unwrap())) - 3.0).abs() < 1e-12);

    let closed = TwoReservoirs::closed().unwrap();
    let t0 = SimTime::from_ns(0);
    let hist = || MethodHistory::new(Digest::of_canonical(b"a schema"), t0, Vec::new());
    fn mk_sys(b: &CompiledBody, g: f64) -> InitializationSystem<'_> {
        b.initialization(
            b.bind(reservoir_packet(b, 1.0, g)).unwrap(),
            no_events(),
            InitializationRequest::at(SimTime::from_ns(0)),
        )
        .unwrap()
    }
    let sys0 = mk_sys(body, 0.5);
    let mut ws_mv = sys0.workspace();
    ws_mv.unknowns_mut()[1] += 1.0;
    assert_eq!(
        sys0.admit(ws_mv, hist()).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(body.rows()[1].id())
        })
    );
    let sys_cl = mk_sys(closed.body(), 0.5);
    assert_eq!(
        mk_sys(body, 0.5).admit(sys_cl.workspace(), hist()).err(),
        Some(InitializationFailure::Admission(AdmissionError::ForeignWorkspace))
    );
    let cl_bound = closed
        .body()
        .bind(reservoir_packet(closed.body(), 1.0, 0.5))
        .unwrap();
    assert_eq!(
        body.initialization(cl_bound, no_events(), InitializationRequest::at(t0))
            .err(),
        Some(AdmissionError::ForeignParameters)
    );

    let c8 = reference(8 * SECOND);
    let mk_rev = |b: &CompiledBody, g: f64| {
        let s = mk_sys(b, g);
        let ws = s.workspace();
        s.admit(ws, MethodHistory::new(c8.resolution().policy(), t0, Vec::new()))
            .unwrap()
    };
    let seed = Seed::new([1, 2, 3, 4]);
    let o_case = mk_rev(body, 0.5);
    let ph = o_case.packet_hash();
    assert_eq!(
        Session::admit(
            body,
            &c8,
            o_case,
            RunIdentity::new(closed.body().model_hash(), ph, seed, c8.resolution()),
            &ms
        )
        .err(),
        Some(AdmissionError::IdentityMismatch)
    );
    let o_cl = mk_rev(closed.body(), 0.5);
    let cl_ph = o_cl.packet_hash();
    assert_eq!(
        Session::admit(
            body,
            &c8,
            o_cl,
            RunIdentity::new(body.model_hash(), cl_ph, seed, c8.resolution()),
            &ms
        )
        .err(),
        Some(AdmissionError::IdentityMismatch)
    );
    let for_ph = mk_rev(body, 0.25).packet_hash();
    assert_ne!(for_ph, ph);
    assert_eq!(
        Session::admit(
            body,
            &c8,
            mk_rev(body, 0.5),
            RunIdentity::new(body.model_hash(), for_ph, seed, c8.resolution()),
            &ms
        )
        .err(),
        Some(AdmissionError::IdentityMismatch)
    );
    assert_eq!(
        Session::admit(
            body,
            &c8,
            mk_rev(body, 0.5),
            RunIdentity::new(body.model_hash(), ph, seed, reference(4 * SECOND).resolution()),
            &ms
        )
        .err(),
        Some(AdmissionError::IdentityMismatch)
    );

    assert_ne!(
        reference(2 * SECOND).resolution().digest(),
        c8.resolution().digest()
    );
    assert_ne!(
        reference(8 * SECOND)
            .with_scales(scales(1e-3, 0.0))
            .resolution()
            .digest(),
        c8.resolution().digest()
    );
    assert_ne!(
        reference(8 * SECOND)
            .with_floor(NonZeroU64::new(SECOND).unwrap())
            .resolution()
            .digest(),
        c8.resolution().digest()
    );
    let rid_of = |sd| RunIdentity::new(body.model_hash(), bound.packet_hash(), sd, c8.resolution()).digest();
    assert_ne!(rid_of(Seed::new([1, 2, 3, 4])), rid_of(Seed::new([1, 2, 3, 5])));

    let (inst, _) = case.delivery().unwrap();
    let c7 = reference(7 * SECOND);
    let s7 = to(case.admit(&c7, &ms).unwrap(), inst);
    assert_eq!(
        s7.record()
            .accepted()
            .last_segment()
            .interval()
            .unwrap()
            .length_ns(),
        2_000 * SECOND % (7 * SECOND)
    );
    let (s7_n, _) = accepted(s7.step());
    assert_eq!(
        s7_n.record()
            .accepted()
            .last_segment()
            .interval()
            .unwrap()
            .length_ns(),
        7 * SECOND
    );
    assert_eq!(
        to(s7_n, SimTime::from_ns(6_000 * SECOND))
            .record()
            .accepted()
            .time(),
        SimTime::from_ns(6_000 * SECOND)
    );

    let bp_ns = 7 * SECOND + 1;
    let end_ns = bp_ns + 3 * SECOND;
    let (f1, f2, f3) = (7.000000001, 30.0, 1e-9);
    let mk_d = |id, a, b, amt| Delivery {
        id,
        from: SimTime::from_ns(a),
        to: SimTime::from_ns(b),
        amount: measure(amt),
    };
    let c_3d = TwoReservoirs::delivering(
        [measure(100.0), measure(100.0)],
        vec![
            mk_d(b"slow", 0, bp_ns, f1),
            mk_d(b"fast", bp_ns, end_ns, f2),
            mk_d(b"one nanosecond", end_ns, end_ns + 1, f3),
        ],
    )
    .unwrap();
    let c2 = reference(2 * SECOND);
    let fr_c = ForcedRefusal {
        inner: &c2,
        at: SimTime::from_ns(6 * SECOND),
        by: Refuser::Core,
    };
    let ext = c_3d.exterior().unwrap();
    let s_b1 = to(c_3d.admit(&fr_c, &ms).unwrap(), SimTime::from_ns(bp_ns));
    assert!((hi(total_received(&s_b1, ext)) - f1).abs() < 1e-12);
    let s_b2 = to(s_b1, SimTime::from_ns(end_ns));
    assert!((hi(total_received(&s_b2, ext)) - (f1 + f2)).abs() < 1e-12);
    let (s_b3, rc_b3) = accepted(s_b2.step());
    assert_eq!(
        (s_b3.record().accepted().time(), rc_b3.applied().len()),
        (SimTime::from_ns(end_ns + 1), 1)
    );
    assert!((hi(total_received(&s_b3, ext)) - (f1 + f2 + f3)).abs() < 1e-12);

    let fb = ns_body(NsKind::Filter);
    let err_fb = |iv| {
        let cr = reference(iv);
        let s = to(
            admit_fixture(
                &fb,
                filter_packet_with(0.01, 2.0, 3.0, 1.0, 3.0),
                no_events(),
                &cr,
                &ms,
            )
            .unwrap(),
            SimTime::from_ns(100 * SECOND),
        );
        let acc = s.record().accepted();
        let (v0, v1) = (hi(acc.value(fb.rows()[0].id())), hi(acc.value(fb.rows()[1].id())));
        assert!((v1 - 3.0 * v0).abs() < 1e-9);
        (v0 - (2.0 - exp(-1.0))).abs()
    };
    let (ec, ef) = (err_fb(2 * SECOND), err_fb(SECOND));
    assert!(ef < 1.2 * (0.25 * 1e-4 * 100.0 * exp(-1.0)) && ec / ef > 1.8 && ec / ef < 2.2);

    let fes = ForwardEulerWithScale {
        inner: euler(SECOND),
        scales: scales(1e-3, 0.0),
    };
    let sr_fes = refused(
        admit_fixture(
            &fb,
            filter_packet_with(0.01, 2.0, 3.0, 1.0, 3.0),
            no_events(),
            &fes,
            &ms,
        )
        .unwrap()
        .step(),
    );
    assert_eq!(
        sr_fes.refused().reason(),
        NumericalRefusal::StageResidual {
            row: fb.rows()[1].id()
        }
    );

    assert_eq!(
        admit_fixture(
            &fb,
            filter_packet_with(0.01, 2.0, 3.0, 1.0, 4.0),
            no_events(),
            &reference(SECOND),
            &ms
        )
        .err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(fb.rows()[1].id())
        })
    );

    let ub = ns_body(NsKind::UndefinedDiv);
    let mut up = ParameterPacket::new();
    up.synthetic(
        ParameterKey::new("ns.low"),
        Binding::Body,
        measure::<Pressure>(0.0),
        "s",
    )
    .unwrap();
    up.synthetic(
        ParameterKey::new("ns.unit"),
        Binding::Body,
        measure::<Pressure>(1.0),
        "s",
    )
    .unwrap();
    up.start(ns_alg("level"), measure::<Pressure>(0.0), "s").unwrap();
    start_d(&mut up, ns_alg("reading"), 1.0);
    assert_eq!(
        admit_fixture(&ub, up, no_events(), &reference(SECOND), &ms).err(),
        Some(InitializationFailure::Undefined {
            law: ns_law("reading")
        })
    );

    let pb = ns_body(NsKind::PositiveReading);
    let mut pp = ParameterPacket::new();
    syn_d(&mut pp, "ns.gain", -3.0);
    start_d(&mut pp, ns_mem("filter"), 1.0);
    start_d(&mut pp, ns_alg("reading"), 1.0);
    let psys = pb
        .initialization(pb.bind(pp).unwrap(), no_events(), InitializationRequest::at(t0))
        .unwrap();
    let mut pws = psys.workspace();
    pws.unknowns_mut()[1] = -3.0;
    assert_eq!(
        psys.admit(pws, hist()).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(pb.rows()[1].id())
        })
    );

    let exc_of = |lo, hi_v| {
        let rng = ValidityRange::new(measure(lo), measure(hi_v), Basis::Fixture("s")).unwrap();
        let c = TwoReservoirs::trusted_within(rng).unwrap();
        accepted(c.admit(&c8, &ms).unwrap().step())
            .1
            .excursions()
            .to_vec()
    };
    let ab = exc_of(-1.0, 0.5);
    assert_eq!(
        (ab.len(), ab[0].side(), ab[0].law(), ab[0].at()),
        (1, ExcursionSide::Above, CV_CIRC, SimTime::from_ns(8 * SECOND))
    );
    assert!(
        matches!(ab[0].context(), Context::Edge { .. }) && hi(ab[0].value()) > 0.9 && hi(ab[0].value()) < 1.0
    );
    assert_eq!(exc_of(2.0, 3.0)[0].side(), ExcursionSide::Below);
    assert_eq!(exc_of(0.0, 2.0), []);

    newton_reaches_the_root(0.001, MILLISECOND);
    newton_reaches_the_root(2.8e6, 1);
    for r in 15..36 {
        newton_reaches_the_root(f64::from(r), SECOND);
    }

    let sb = ns_body(NsKind::Singular);
    let mut sp = ParameterPacket::new();
    syn_r(&mut sp, "ns.rate", 0.5);
    syn_d(&mut sp, "ns.held", 1.5);
    syn_d(&mut sp, "ns.first", 1.0);
    start_d(&mut sp, ns_mem("memory"), 1.0);
    start_d(&mut sp, ns_alg("reading"), 0.0);
    let scr = reference(SECOND).with_floor(NonZeroU64::new(SECOND).unwrap());
    let sst = exhaust(admit_fixture(&sb, sp, no_events(), &scr, &ms).unwrap().step());
    assert_eq!(sst.fault().kind(), EngineFaultKind::NoAdmissibleStep);
    assert!(matches!(
        sst.fault().last_refusal(),
        Some(NumericalRefusal::StageResidual { .. })
    ));

    let (db1, dp1) = boundary_vessel_body(BoundaryDirection::IntoBody, false, 0.0);
    let bp_m0 = BoundaryPort::new(vec![water_event(b"meal", "exterior", 0, 10 * SECOND, 30.0)]).unwrap();
    assert_eq!(
        admit_fixture(&db1, dp1, bp_m0, &reference(SECOND), &ms).err(),
        Some(InitializationFailure::Admission(AdmissionError::DriveNotRead {
            name: "exterior"
        }))
    );
    let (db2, dp2) = boundary_vessel_body(BoundaryDirection::IntoBody, false, 0.0);
    let mut ds2 = admit_fixture(&db2, dp2, no_events(), &c1, &ms).unwrap();
    let ev_m1 = water_event(b"meal", "exterior", SECOND, 10 * SECOND, 30.0);
    assert_eq!(
        ds2.enqueue(AuthorizedInput::from_command_receipt(
            Digest::of_canonical(b"a command"),
            ev_m1
        ))
        .err(),
        Some(AdmissionError::DriveNotRead { name: "exterior" })
    );

    let tiny_p = filter_packet_with(1e6, 1.000_000_000_000_001, 1.0, 1.0, 1.0);
    accepted(
        admit_fixture(
            &fb,
            tiny_p,
            no_events(),
            &reference(MILLISECOND).with_scales(scales(1e-14, 0.0)),
            &ms,
        )
        .unwrap()
        .step(),
    );

    let as_b = ns_body(NsKind::AlreadySolved);
    let mut as_p = ParameterPacket::new();
    syn_r(&mut as_p, "ns.speed", 1.0);
    start_d(&mut as_p, ns_alg("reading"), 0.0);
    start_d(&mut as_p, ns_mem("memory"), 1.0);
    accepted(
        admit_fixture(&as_b, as_p, no_events(), &reference(SECOND), &ms)
            .unwrap()
            .step(),
    );
}

#[derive(Default)]
struct Forgets {
    kept: MemoryStore,
    lost: Cell<Option<Digest>>,
}
impl HistoryStore for Forgets {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        (self.lost.get() != Some(*seal)).then(|| self.kept.resolve(seal))?
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

#[derive(Default)]
struct GivesOnce {
    kept: MemoryStore,
    once: RefCell<Vec<Digest>>,
    gone: RefCell<Vec<Digest>>,
}
impl HistoryStore for GivesOnce {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        if self.gone.borrow().contains(seal) {
            return None;
        }
        let link = self.kept.resolve(seal)?;
        let mut once = self.once.borrow_mut();
        if let Some(idx) = once.iter().position(|m| m == seal) {
            once.remove(idx);
            self.gone.borrow_mut().push(*seal);
        }
        Some(link)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

fn step_recording_seals(mut s: Session<'_, Running>, steps: u64) -> (Session<'_, Running>, Vec<Digest>) {
    let mut seals = Vec::with_capacity(steps as usize);
    for _ in 0..steps {
        let rc;
        (s, rc) = accepted(s.step());
        seals.push(rc.seal().digest());
    }
    (s, seals)
}

fn overflowing() -> (TwoReservoirs, ReferenceIntegrator) {
    let d = Delivery {
        id: b"large",
        from: SimTime::from_ns(0),
        to: SimTime::from_ns(48 * HOUR),
        amount: measure(1e300),
    };
    (
        TwoReservoirs::delivering([measure(1e290), measure(1e290)], vec![d]).unwrap(),
        reference(5_000 * SECOND).with_scales(scales(1e295, 0.1)),
    )
}

#[test]
fn accuracy_order_certificate_ledger_and_overflow_laws() {
    let ms = MemoryStore::default();
    let case = stepped();

    let err_iv = |iv| accuracy(&reference(iv), &gate(stepped())).unwrap();
    let (coarse, medium, fine) = (err_iv(16 * SECOND), err_iv(8 * SECOND), err_iv(4 * SECOND));
    assert_eq!(coarse.policy(), gate(stepped()).digest());
    assert!(fine.worst()[0].at_most(medium.worst()[0]) && medium.worst()[0].at_most(coarse.worst()[0]));
    observed_order([&coarse, &medium, &fine], measure(1.9), measure(2.1)).unwrap();
    assert!(matches!(
        observed_order([&fine, &medium, &coarse], measure(1.9), measure(2.1)),
        Err(AccuracyFailure::Order { .. })
    ));
    assert!(matches!(
        observed_order([&coarse, &medium, &fine], measure(1.7e308), measure(1.79e308)),
        Err(AccuracyFailure::Order {
            case: 0,
            refinement: 0
        })
    ));

    let short_cl = TwoReservoirs::closed()
        .unwrap()
        .until(SimTime::from_ns(1_000 * SECOND));
    let wider = AccuracyPolicy::new(
        vec![
            AccuracyCase::TwoReservoir(Box::new(stepped())),
            AccuracyCase::TwoReservoir(Box::new(short_cl)),
        ],
        measure(5.0),
        measure(0.0),
        100 * SECOND,
    )
    .unwrap();
    let med_w = accuracy(&reference(8 * SECOND), &wider).unwrap();
    assert!(matches!(
        observed_order([&coarse, &med_w, &fine], measure(1.9), measure(2.1)),
        Err(AccuracyFailure::MixedEvidence { refinement: 0 })
    ));

    let exact_iv = |iv| {
        let st = TwoReservoirs::delivering([measure(5e5), measure(5e5)], Vec::new())
            .unwrap()
            .until(SimTime::from_ns(1_000 * SECOND));
        accuracy(&reference(iv), &gate(st)).unwrap()
    };
    let (ec, em, ef) = (exact_iv(16 * SECOND), exact_iv(8 * SECOND), exact_iv(4 * SECOND));
    assert_eq!(hi(ec.worst()[0]), 0.0);
    assert!(matches!(
        observed_order([&ec, &em, &ef], measure(1.9), measure(2.1)),
        Err(AccuracyFailure::Order {
            case: 0,
            refinement: 0
        })
    ));

    let start_pair = [measure(500_500.0), measure(499_500.0)];
    let dr_c = TwoReservoirs::draining(start_pair, vec![delivery(b"drain", 0, 100, 1.0)])
        .unwrap()
        .until(SimTime::from_ns(1_000 * SECOND));
    accuracy(&reference(16 * SECOND), &gate(dr_c)).unwrap();
    let start_pair2 = [measure(500_500.0), measure(499_500.0)];
    let rep_c = TwoReservoirs::delivering(
        start_pair2,
        vec![delivery(b"once", 0, 100, 1.0), delivery(b"once", 0, 100, 1.0)],
    )
    .unwrap()
    .until(SimTime::from_ns(1_000 * SECOND));
    accuracy(&reference(16 * SECOND), &gate(rep_c)).unwrap();

    let quiet = || TwoReservoirs::delivering([measure(500_500.0), measure(499_500.0)], Vec::new()).unwrap();
    assert_eq!(gate(quiet()).digest(), gate(quiet()).digest());
    assert_ne!(
        gate(quiet()).digest(),
        gate(TwoReservoirs::delivering([measure(500_000.0), measure(500_000.0)], Vec::new()).unwrap())
            .digest()
    );
    assert_ne!(
        gate(quiet()).digest(),
        gate(
            TwoReservoirs::delivering(
                [measure(500_500.0), measure(499_500.0)],
                vec![delivery(b"fed", 0, 100, 1.0)]
            )
            .unwrap()
        )
        .digest()
    );
    let same_d = Delivery {
        id: b"stepped inflow",
        from: SimTime::from_ns(2_000 * SECOND),
        to: SimTime::from_ns(6_000 * SECOND),
        amount: measure(20_000.0),
    };
    assert_ne!(
        gate(stepped()).digest(),
        gate(TwoReservoirs::delivering([measure(500_500.0), measure(499_500.0)], vec![same_d]).unwrap())
            .digest()
    );

    let c1 = reference(SECOND);
    let c8 = reference(8 * SECOND);
    let c60 = reference(60 * SECOND);
    const RATE: f64 = 1e-18;
    const STEP_S: u64 = 60;
    const STEPS: u64 = 48 * 3600 / STEP_S;
    let d_tiny = Delivery {
        id: b"tiny",
        from: SimTime::from_ns(0),
        to: SimTime::from_ns(48 * HOUR),
        amount: measure(RATE * (STEPS * STEP_S) as f64),
    };
    let c_tiny = TwoReservoirs::delivering([measure(1.0), measure(1.0)], vec![d_tiny]).unwrap();
    let s_tiny = to(c_tiny.admit(&c60, &ms).unwrap(), SimTime::from_ns(48 * HOUR));
    let v_tiny = s_tiny.conservation();
    assert!(
        certified(&v_tiny, &ledger_policy(v_tiny.basis(), 1.0))
            .unwrap()
            .pieces()
            > 0
    );
    let (mut inv, mut exch) = (2.0_f64, 0.0_f64);
    for _ in 0..STEPS {
        inv += RATE * STEP_S as f64;
        exch += RATE * STEP_S as f64;
    }
    assert!(((inv - 2.0) - exch).abs() > 1e-24 + 1e-9 * exch);
    certified(&v_tiny, &ledger_policy_with(v_tiny.basis(), 1e-40, 1e-9, 1.0)).unwrap();
    assert_eq!(
        certified(&v_tiny, &ledger_policy_with(v_tiny.basis(), 1e-40, 0.0, 1.0))
            .unwrap_err()
            .check(),
        CertificateCheck::Closure
    );

    let below_p = || {
        vec![
            delivery(b"bulk", 0, 3_600, 1.0),
            Delivery {
                id: b"below the pair's precision",
                from: SimTime::from_ns(3_600 * SECOND),
                to: SimTime::from_ns(48 * HOUR),
                amount: measure(1e-18 * 169_200.0),
            },
        ]
    };
    let c_open_l = TwoReservoirs::delivering([measure(1e18), measure(1e18)], below_p()).unwrap();
    let s_open_l = to(c_open_l.admit(&c60, &ms).unwrap(), SimTime::from_ns(48 * HOUR));
    let v_open_l = s_open_l.conservation();
    let fl_cl = certified(&v_open_l, &ledger_policy(v_open_l.basis(), 0.0)).unwrap_err();
    assert!(fl_cl.check() == CertificateCheck::Closure && fl_cl.window().is_some());

    let walk_cases = [
        (
            TwoReservoirs::delivering([measure(1_000.0), measure(1_000.0)], Vec::new()).unwrap(),
            3_600,
        ),
        (
            TwoReservoirs::delivering(
                [measure(1_000.0), measure(1_000.0)],
                vec![delivery(b"steady", 0, 180_000, 1.0)],
            )
            .unwrap(),
            600,
        ),
        (
            TwoReservoirs::delivering(
                [measure(500_500.0), measure(499_500.0)],
                vec![
                    delivery(b"baseline", 0, 96_400, 1.0),
                    delivery(b"high", 96_400, 116_400, 5.0),
                ],
            )
            .unwrap(),
            70,
        ),
        (
            TwoReservoirs::delivering([measure(1e18), measure(1e18)], below_p()).unwrap(),
            60,
        ),
    ];
    let limits = [
        (1e-24, 1e-9, 1e12),
        (1e-24, 1e-9, 1.0),
        (0.0, 0.0, 0.0),
        (1e300, 1.0, 1e300),
    ];
    for (wc, step_s) in walk_cases {
        let cr = reference(step_s * SECOND);
        let sw = to(
            wc.admit(&cr, &ms).unwrap(),
            SimTime::from_ns(48 * HOUR + 1_234 * SECOND),
        );
        let vw = sw.conservation();
        for (a, r, d) in limits {
            let _ = certified(&vw, &ledger_policy_with(vw.basis(), a, r, d));
        }
        let sw6 = to(wc.admit(&cr, &ms).unwrap(), SimTime::from_ns(6 * HOUR));
        let vw6 = sw6.conservation();
        for (a, r, d) in limits {
            let _ = certified(&vw6, &Ledger::sliding(vw6.basis(), 6 * HOUR, 6 * HOUR, a, r, d));
        }
    }

    let fg = Forgets::default();
    let s_fg1 = to(case.admit(&c60, &fg).unwrap(), SimTime::from_ns(24 * HOUR));
    let lost = s_fg1.record().seal().digest();
    let s_fg2 = to(s_fg1, SimTime::from_ns(48 * HOUR));
    fg.lost.set(Some(lost));
    let v_fg = s_fg2.conservation();
    assert_eq!(
        certified(&v_fg, &ledger_policy(v_fg.basis(), 1e12))
            .unwrap_err()
            .check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: lost })
    );

    let closed = TwoReservoirs::closed().unwrap();
    let go1 = GivesOnce::default();
    let (s_g1, sls1) = step_recording_seals(closed.admit(&c1, &go1).unwrap(), 66);
    go1.once.borrow_mut().push(sls1[64]);
    let vg1 = s_g1.conservation();
    assert_eq!(
        certify(
            &vg1,
            &Ledger::sliding(vg1.basis(), SECOND, SECOND, 1e-24, 1e-9, 1.0).policy
        )
        .unwrap()
        .pieces(),
        1
    );
    assert!(go1.gone.borrow().contains(&sls1[64]));

    let go2 = GivesOnce::default();
    let (s_g2, sls2) = step_recording_seals(closed.admit(&c60, &go2).unwrap(), 2);
    go2.once.borrow_mut().push(sls2[0]);
    let vg2 = s_g2.conservation();
    assert_eq!(
        certify(
            &vg2,
            &Ledger::sliding(vg2.basis(), 120 * SECOND, 120 * SECOND, 1e-24, 1e-9, 1.0).policy
        )
        .unwrap_err()
        .check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: sls2[0] })
    );

    let go3 = GivesOnce::default();
    let (s_g3, sls3) = step_recording_seals(closed.admit(&c1, &go3).unwrap(), 129);
    go3.once.borrow_mut().extend([sls3[63], sls3[127]]);
    let vg3 = s_g3.conservation();
    assert_eq!(
        certify(
            &vg3,
            &Ledger::sliding(vg3.basis(), 10 * SECOND, 129 * SECOND, 1e-24, 1e-9, 1.0).policy
        )
        .unwrap_err()
        .check(),
        CertificateCheck::History(CheckpointError::HistoryMissing { seal: sls3[63] })
    );
    assert!(go3.gone.borrow().contains(&sls3[63]) && go3.gone.borrow().contains(&sls3[127]));

    let basis = case.body().conserved_basis();
    let qid = basis.ids().next().unwrap();
    assert_eq!(
        QuantityPolicy::new::<Sodium>(qid, measure(1.0), measure(0.0), measure(1.0)).err(),
        Some(AdmissionError::QuantityDimension { quantity: qid })
    );
    assert_eq!(
        QuantityPolicy::charge(qid, measure(1.0), measure(0.0)).err(),
        Some(AdmissionError::QuantityDimension { quantity: qid })
    );
    let day_nz = NonZeroU64::new(24 * HOUR).unwrap();
    assert_eq!(
        CertificatePolicy::new(
            basis,
            Vec::new(),
            ExpectedDrift::Zero,
            SlidingWindows::new(day_nz, 48 * HOUR).unwrap()
        )
        .err(),
        Some(AdmissionError::PolicyCoverage)
    );
    assert!(SlidingWindows::new(day_nz, 24 * HOUR).is_ok());
    assert_eq!(
        SlidingWindows::new(day_nz, 24 * HOUR - 1).err(),
        Some(AdmissionError::ShortCoverage)
    );

    assert_eq!(
        AccuracyPolicy::new(Vec::new(), measure(5.0), measure(0.0), SECOND).err(),
        Some(AdmissionError::EmptyAccuracyPolicy)
    );
    assert_eq!(
        AccuracyPolicy::new(
            vec![AccuracyCase::TwoReservoir(Box::new(stepped()))],
            measure(5.0),
            measure(0.0),
            0
        )
        .err(),
        Some(AdmissionError::EmptyAccuracyPolicy)
    );
    let pol_abs = |a| {
        AccuracyPolicy::new(
            vec![AccuracyCase::TwoReservoir(Box::new(stepped()))],
            measure(a),
            measure(0.0),
            SECOND,
        )
        .unwrap()
        .digest()
    };
    assert_eq!(pol_abs(5.0), pol_abs(5.0));
    assert_ne!(pol_abs(5.0), pol_abs(6.0));
    assert!(matches!(
        accuracy(
            &NeverConverges {
                interval_ns: 8 * SECOND,
                budget: 2
            },
            &gate(stepped())
        ),
        Err(AccuracyFailure::Faulted(_))
    ));

    let rev_c = TwoReservoirs::delivering([measure(400.0), measure(600.0)], Vec::new()).unwrap();
    let (s_rv, _) = accepted(rev_c.admit(&c1, &ms).unwrap().step());
    let circ_col = rev_c
        .body()
        .instances()
        .iter()
        .find_map(|i| match (i.context(), i.target()) {
            (Context::Edge { .. }, Target::Column(c)) => Some(c),
            _ => None,
        })
        .unwrap();
    let v_rv = s_rv.conservation();
    let seg_rv = v_rv.head().unwrap();
    let pc_rv = seg_rv.interval();
    let (fwd, bwd) = seg_rv.exchange(circ_col);
    assert_eq!(fwd.on(pc_rv).unwrap()[1], Compensated::ZERO);
    let mv = hi(bwd.on(pc_rv).unwrap()[1]);
    assert!(mv > 0.19 && mv < 0.2);
    let [ra, rb] = rev_c.rows().map(|r| hi(s_rv.record().accepted().value(r)));
    assert!((ra - (400.0 + mv)).abs() < 1e-12 && (rb - (600.0 - mv)).abs() < 1e-12);
    let q_rv = v_rv.basis().ids().next().unwrap();
    assert_eq!(
        (
            seg_rv.inflow(q_rv).on(pc_rv).unwrap()[1],
            seg_rv.outflow(q_rv).on(pc_rv).unwrap()[1]
        ),
        (Compensated::ZERO, Compensated::ZERO)
    );

    let c_dr = TwoReservoirs::draining(
        [measure(100.0), measure(100.0)],
        vec![delivery(b"drain", 0, 100, 0.3)],
    )
    .unwrap();
    let s_dr = to(c_dr.admit(&c8, &ms).unwrap(), SimTime::from_ns(120 * SECOND));
    let v_dr = s_dr.conservation();
    let q_dr = v_dr.basis().ids().next().unwrap();
    let seg_dr = v_dr.head().unwrap();
    let pc_dr = seg_dr.interval();
    assert!((hi(seg_dr.outflow(q_dr).on(pc_dr).unwrap()[1]) - 30.0).abs() < 1e-9);
    assert_eq!(seg_dr.inflow(q_dr).on(pc_dr).unwrap()[1], Compensated::ZERO);
    assert!((hi(seg_dr.inventory(q_dr).on(pc_dr).unwrap()[1]) - 170.0).abs() < 1e-9);

    for (dir, gn, ls) in [
        (BoundaryDirection::IntoBody, 0.0, 5.0),
        (BoundaryDirection::OutOfBody, 5.0, 0.0),
    ] {
        let (bb, bp) = boundary_vessel_body(dir, true, 0.5);
        let sb = to(
            admit_fixture(&bb, bp, no_events(), &c1, &ms).unwrap(),
            SimTime::from_ns(10 * SECOND),
        );
        let vb = sb.conservation();
        let qb = vb.basis().ids().next().unwrap();
        let seg_b = vb.head().unwrap();
        let pc_b = seg_b.interval();
        assert_eq!(hi(seg_b.inflow(qb).on(pc_b).unwrap()[1]), gn);
        assert_eq!(hi(seg_b.outflow(qb).on(pc_b).unwrap()[1]), ls);
        assert_eq!(hi(seg_b.inventory(qb).on(pc_b).unwrap()[1]), 200.0 + gn - ls);
    }

    let s_sm = case.admit(&c8, &ms).unwrap();
    let row0 = case.rows()[0];
    assert_eq!(
        (
            s_sm.record().accepted().last_segment().interval(),
            s_sm.record()
                .accepted()
                .last_segment()
                .sample(row0, SimTime::from_ns(0))
        ),
        (None, None)
    );
    let (s_sm1, _) = accepted(s_sm.step());
    let seg_sm = s_sm1.record().accepted().last_segment();
    let st0 = Compensated::of(&measure::<Water>(500_500.0));
    let end8 = s_sm1.record().accepted().value(row0);
    assert_eq!(
        (
            seg_sm.sample(row0, SimTime::from_ns(0)),
            seg_sm.sample(row0, SimTime::from_ns(8 * SECOND))
        ),
        (Some(st0), Some(end8))
    );
    let half = seg_sm.sample(row0, SimTime::from_ns(4 * SECOND)).unwrap();
    assert!(!st0.at_most(half) && !half.at_most(end8));
    assert_eq!(seg_sm.sample(row0, SimTime::from_ns(8 * SECOND + 1)), None);
    let v_sm = s_sm1.conservation();
    let hd_sm = v_sm.head().unwrap();
    let cv_sm = hd_sm.inventory(v_sm.basis().ids().next().unwrap());
    let iv_s = |a, b| Interval::new(SimTime::from_ns(a * SECOND), SimTime::from_ns(b * SECOND)).unwrap();
    assert!(
        cv_sm.on(iv_s(0, 8)).is_some() && cv_sm.on(iv_s(8, 9)).is_none() && cv_sm.on(iv_s(1, 9)).is_none()
    );

    let rel_p = |r| {
        AccuracyPolicy::new(
            vec![AccuracyCase::TwoReservoir(Box::new(stepped()))],
            measure(1e-300),
            measure(r),
            100 * SECOND,
        )
        .unwrap()
    };
    accuracy(&c8, &rel_p(1e-2)).unwrap();
    assert!(matches!(
        accuracy(&c8, &rel_p(1e-9)),
        Err(AccuracyFailure::Exceeded { .. })
    ));
    let Err(AccuracyFailure::Exceeded { at: at_ex, .. }) = accuracy(&c8, &rel_p(1e-4)) else {
        panic!("exch")
    };
    assert_eq!(at_ex, SimTime::from_ns(8 * SECOND));

    let run64 = || {
        let c = stepped();
        let c64 = reference(64 * SECOND);
        let s = to(c.admit(&c64, &ms).unwrap(), c.end());
        (s.record().digests(), s.record().seal())
    };
    assert_eq!(run64(), run64());

    let (ov_c, ov_cr) = overflowing();
    let s_ov = to(ov_c.admit(&ov_cr, &ms).unwrap(), SimTime::from_ns(48 * HOUR));
    let v_ov = s_ov.conservation();
    assert_eq!(
        certified(&v_ov, &ledger_policy_with(v_ov.basis(), 1e280, 0.0, 0.0))
            .unwrap_err()
            .check(),
        CertificateCheck::Closure
    );
    let (ov_c2, ov_cr2) = overflowing();
    let ov_pol = AccuracyPolicy::new(
        vec![AccuracyCase::TwoReservoir(Box::new(ov_c2))],
        measure(1e299),
        measure(0.0),
        100 * SECOND,
    )
    .unwrap();
    assert!(matches!(
        accuracy(&ov_cr2, &ov_pol),
        Err(AccuracyFailure::Exceeded { .. })
    ));

    let sp_c = TwoReservoirs::delivering([measure(1e301), measure(1e301)], Vec::new()).unwrap();
    let (s_sp, _) = accepted(sp_c.admit(&c1, &ms).unwrap().step());
    let v_sp = s_sp.conservation();
    let seg_sp = v_sp.head().unwrap();
    let tot_sp = Compensated::of(&measure::<Water>(2e301));
    assert_eq!(
        seg_sp
            .inventory(v_sp.basis().ids().next().unwrap())
            .on(seg_sp.interval()),
        Some(vec![tot_sp, tot_sp])
    );

    let hi_c = TwoReservoirs::delivering([measure(1.5e308), measure(1.5e308)], Vec::new()).unwrap();
    let st_hi = exhaust(hi_c.admit(&c1, &ms).unwrap().step());
    assert_eq!(
        (
            st_hi.fault().kind(),
            st_hi.fault().last_refusal(),
            st_hi.record().revision()
        ),
        (
            EngineFaultKind::NoAdmissibleStep,
            Some(NumericalRefusal::LedgerOverflow),
            0
        )
    );

    let ks_core = KeepsItsSpan { first_ns: SECOND };
    let mut s_ks = closed.admit(&ks_core, &ms).unwrap();
    for sp in [SECOND, 2 * SECOND, 4 * SECOND] {
        s_ks = accepted(s_ks.step()).0;
        assert_eq!(
            s_ks.record()
                .accepted()
                .last_segment()
                .interval()
                .unwrap()
                .length_ns(),
            sp
        );
    }

    let (s_bw, _) = accepted(closed.admit(&c1, &ms).unwrap().step());
    let v_bw = s_bw.conservation();
    let qids: Vec<_> = v_bw.basis().ids().collect();
    assert_eq!(
        v_bw.basis()
            .combinations()
            .iter()
            .map(Combination::id)
            .collect::<Vec<_>>(),
        qids
    );
    let seg_bw = v_bw.head().unwrap();
    assert_eq!(seg_bw.basis().family(), BasisFamily::Bernstein);
    assert_eq!(
        seg_bw.inventory(qids[0]).on(seg_bw.interval()).unwrap().len(),
        usize::from(seg_bw.basis().degree()) + 1
    );
}
