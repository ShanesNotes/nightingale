use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const FIRST: usize = 0;
const LOW: usize = 1;
const HEAT: &str = "heat";
const FIT: ParameterKey = ParameterKey::new("sample offset");
const SAMPLE: AnchorId = AnchorId::new("sample");

type Packet = ParameterPacket<SyntheticFixture>;
type PacketResult = Result<Packet, AdmissionError>;
type Model = Result<CompiledBody, AdmissionError>;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn origin() -> Position {
    Position::new(m(0.0), m(0.0), m(0.0))
}
fn one_site() -> Schema {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    Schema::new(map.finish().unwrap()).unwrap()
}
fn wave() -> RateClass {
    RateClass::new(RateBand::Wave, 3_600_000_000_000).unwrap()
}
fn lens(body: &CompiledBody, kind: RowKind) -> ObservationLens {
    body.lens(
        vec![ChannelSpec::new("a synthetic gauge", kind)],
        NonZeroU64::new(SECOND).unwrap(),
    )
    .unwrap()
}
fn cycle(points: u32) -> Packet {
    ParameterPacket::periodic(
        Cycle::new(NonZeroU64::new(SECOND).unwrap(), NonZeroU32::new(points).unwrap()).unwrap(),
    )
}
fn named(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}
fn owner<O: Owner>(local: &'static str) -> LawName {
    LawName {
        owner: O::CARD,
        local,
    }
}
fn law<'b, O: Owner, U: Dimension>(
    laws: &FragmentBuilder<'b, O>,
    modes: ModeSet<'b, O>,
    expr: impl for<'k> FnOnce(&mut Kernel<'b, 'k, O>) -> Expr<'b, 'k, O, U>,
) -> PureKernel<'b, O, U> {
    laws.kernel(|mut k| {
        let v = expr(&mut k);
        k.finish(v, modes, wave())
    })
}
fn bp<U: Dimension>(p: &mut Packet, key: &'static str, v: f64) -> Result<(), AdmissionError> {
    p.synthetic(ParameterKey::new(key), Binding::Body, m::<U>(v), "synthetic")
}
fn memory_row(body: &CompiledBody, name: LawName) -> RowId {
    body.rows()
        .iter()
        .find(|r| r.kind() == RowKind::Memory(name.into()))
        .unwrap()
        .id()
}
fn ok_run(
    s: ng_record::Session<'_, ng_record::Running>,
    at: SimTime,
) -> ng_record::Session<'_, ng_record::Running> {
    run_until(s, at).unwrap_or_else(|e| panic!("{:?}", e.fault()))
}

fn two_guards(chained: bool) -> CompiledBody {
    assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let (ms, y) = (
            laws.state::<Dimensionless>("m", Admissible::finite()),
            laws.state::<Dimensionless>("y", Admissible::finite()),
        );
        let [low, first, second] = laws.modes("state", ["low", "first", "second"]);
        let (fast, slow) = (
            laws.parameter(ParameterKey::new("ns.fast"), Admissible::finite()),
            laws.parameter(ParameterKey::new("ns.slow"), Admissible::finite()),
        );
        let rising = law(&laws, laws.every_mode(), |k| k.parameter(&fast));
        laws.memory_rate(&ms, rising);
        for (mode, sp) in [(&low, &fast), (&first, &fast), (&second, &slow)] {
            let r = law(&laws, mode.only(), |k| k.parameter(sp));
            laws.memory_rate(&y, r);
        }
        let src = if chained { &first } else { &low };
        for (s, t) in [(&low, &first), (src, &second)] {
            let z = law(&laws, s.only(), |k| k.state(&ms));
            laws.event(Guard::new(z, Crossing::Rising, s.to(t)?));
        }
        body.add(laws.finish());
        body.compile()
    })
    .unwrap()
}

fn run_and_ring(body: &CompiledBody, start: f64) -> (usize, f64) {
    let mk_pkt = |mut pkt: Packet, st: f64| {
        for (k, v) in [("ns.fast", 1.0), ("ns.slow", 3.0)] {
            bp::<Rate<Dimensionless>>(&mut pkt, k, v).unwrap();
        }
        for (l, v) in [("m", st), ("y", 0.0)] {
            pkt.start(RowKind::Memory(named(l).into()), m::<Dimensionless>(v), "s")
                .unwrap();
        }
        pkt.start_mode(named("state"), "low", "s").unwrap();
        pkt
    };
    let (store, core1) = (MemoryStore::default(), ReferenceIntegrator::new(SECOND));
    let sess = admit_fixture(
        body,
        mk_pkt(Packet::new(), start),
        BoundaryPort::new(Vec::new()).unwrap(),
        &core1,
        &store,
    )
    .unwrap();
    let mode = ok_run(sess, SimTime::from_ns(1)).record().accepted().modes()[0];

    let mut pkt = mk_pkt(cycle(2), 1.0);
    pkt.within(admission_tolerance());
    let y = RowKind::Memory(named("y").into());
    let gauge = lens(body, y);
    let sys = body
        .initialization(
            body.bind(pkt).unwrap(),
            BoundaryPort::new(Vec::new()).unwrap(),
            InitializationRequest::at(SimTime::from_ns(0)).reading(&gauge),
        )
        .unwrap();
    let mut ws = sys.workspace();
    let after = ws.legs_of(1)[0];
    assert_eq!(sys.settle(&mut ws, after), Ok(true));
    let (res, _) = sys.stage(&ws, after).unwrap();
    (mode, res[body.rows().iter().position(|r| r.kind() == y).unwrap()])
}

#[test]
fn a_guard_a_firing_arms_waits_for_the_next_step_on_the_ring_and_in_a_run() {
    assert_eq!(run_and_ring(&two_guards(true), 1.0), (FIRST, -0.5));
}

#[test]
fn of_two_guards_on_one_variable_only_the_first_fires() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let body = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let ms = laws.state::<Dimensionless>("m", Admissible::finite());
        let rows = ["one", "other"].map(|l| laws.state::<Dimensionless>(l, Admissible::finite()));
        let [low, first, second] = laws.modes("state", ["low", "first", "second"]);
        let speed = laws.parameter(ParameterKey::new("ns.speed"), Admissible::finite());
        let rising = law(&laws, laws.every_mode(), |k| k.parameter(&speed));
        laws.memory_rate(&ms, rising);
        for row in &rows {
            let still = law(&laws, laws.every_mode(), |k| k.zero::<Rate<Dimensionless>>());
            laws.memory_rate(row, still);
        }
        for (target, row) in [(&first, &rows[0]), (&second, &rows[1])] {
            let z = law(&laws, low.only(), |k| k.state(&ms));
            laws.event(Guard::new(z, Crossing::Rising, low.to(target)?).resetting(row));
        }
        body.add(laws.finish());
        body.compile()
    })?;
    let mut pkt = Packet::new();
    bp::<Rate<Dimensionless>>(&mut pkt, "ns.speed", 1.0)?;
    for (l, v) in [("m", -0.5), ("one", 1.0), ("other", 1.0)] {
        pkt.start(RowKind::Memory(named(l).into()), m::<Dimensionless>(v), "s")?;
    }
    pkt.start_mode(named("state"), "low", "s")?;
    let core1 = ReferenceIntegrator::new(SECOND);
    let sess = ok_run(
        admit_fixture(&body, pkt, BoundaryPort::new(Vec::new())?, &core1, &store)?,
        SimTime::from_ns(SECOND),
    );
    let rd = |l| f64::from_bits(sess.record().accepted().value(memory_row(&body, named(l))).bits()[0]);
    assert_eq!(rd("one") + rd("other"), 1.0);
    Ok(())
}

#[derive(Clone, Copy)]
enum SampleAt {
    Crossing,
    Draw,
    Periodic(RateClass, RateClass),
    PeriodicDraw(RateClass, RateClass),
    SleepEdge,
}

#[derive(Clone, Copy)]
enum SampleValue {
    Sum,
    Difference,
    Square,
    HeldRead,
}

fn sampling_body(edge: SampleAt, reverse: bool, formula: SampleValue) -> Model {
    let mut map = AnatomyBuilder::new();
    let tank = map.site::<VesselSegment>("synthetic tank", origin());
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>("fill", BoundaryDirection::IntoBody, tank.id(), Space::Lumen)?;
    let held_read = matches!(formula, SampleValue::HeldRead);
    if held_read {
        sc.carry::<Sodium, VesselSegment>(Space::Lumen);
    }
    assemble(sc, |mut body| {
        if held_read {
            let h = HeldDeclaration::<BloodChemistry>::new(vec![], vec![], "s")
                .pool::<Sodium, VesselSegment>(Space::Lumen);
            let held_f = body.hold(h)?.parts().0.finish();
            body.add(held_f);
        }
        let (mut laws, ports) = body.boundary()?.parts();
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let [sample, copy] = ["sample", "copy"].map(|n| laws.latched(n, Admissible::nonnegative()));
        let [before, after] = laws.modes("switch", ["before", "after"]);
        let (rate, fill, gain) = (
            laws.parameter(ParameterKey::new("rate"), Admissible::positive()),
            laws.parameter(ParameterKey::new("fill rate"), Admissible::positive()),
            laws.parameter(ParameterKey::new("offset"), Admissible::positive()),
        );
        let offset = laws.algebraic::<Dimensionless>("offset", Admissible::positive());
        let eq = law(&laws, laws.every_mode(), |k| {
            let (n, t) = (k.algebraic(&offset), k.parameter(&gain));
            k.subtract(n, t)
        });
        laws.residual(&offset, eq);
        let BoundaryRoute { route, drive } = ports.route::<Water>("fill")?;
        let cycling = !matches!(edge, SampleAt::Crossing | SampleAt::Draw);
        let adv = law(&laws, laws.every_mode(), |k| {
            let sp = k.parameter(&rate);
            if !cycling {
                return sp;
            }
            let (n, sl) = (k.state(&phase), k.asleep());
            k.relax(sl, n, sp)
        });
        laws.memory_rate(&phase, adv);
        let water = law(&laws, laws.every_mode(), |k| {
            if cycling {
                return k.read(&drive);
            }
            let (r, sc) = (k.parameter(&fill), k.latched(&copy));
            k.scale(r, sc)
        });
        laws.transfer(Transfer::new(&route, water));
        let fitted = laws.parameter::<Water>(FIT, Admissible::positive());
        let (rising, falling, draw) = match edge {
            SampleAt::Periodic(r, f) => (r, f, false),
            SampleAt::PeriodicDraw(r, f) => (r, f, true),
            _ => (wave(), wave(), matches!(edge, SampleAt::Draw)),
        };
        for (from, to, crossing, class, dr) in [
            (&before, &after, Crossing::Rising, rising, draw),
            (&after, &before, Crossing::Falling, falling, false),
        ]
        .into_iter()
        .take(1 + usize::from(cycling))
        {
            let rd = laws.kernel(|mut k| {
                let val = if cycling {
                    let (f, mw) = (k.parameter(&fitted), k.read(&route.amount::<Water>()));
                    let q = k.divide(f, mw);
                    k.as_dimension(q)
                } else {
                    let (ph, off) = (k.state(&phase), k.algebraic(&offset));
                    match formula {
                        SampleValue::Sum => k.add(ph, off),
                        SampleValue::Difference => k.subtract(ph, off),
                        SampleValue::Square => k.scale(ph, ph),
                        SampleValue::HeldRead => {
                            let _ = k.read(&route.amount::<Sodium>());
                            k.zero()
                        }
                    }
                };
                k.finish(val, from.only(), class)
            });
            laws.validity(&rd, ValidityRange::new(m(100.0), m(101.0), Basis::Fixture("s"))?);
            let old = law(&laws, from.only(), |k| {
                if !cycling {
                    return k.latched(&sample);
                }
                let (z, g) = (k.zero(), k.parameter(&gain));
                let neg = k.subtract(z, g);
                k.scale(z, neg)
            });
            let tr = from.to(to)?;
            if dr {
                let st = laws.stream("clock");
                laws.hazard(
                    HazardGuard::new(&phase, &st, tr)
                        .latching(&sample, rd)
                        .latching(&copy, old),
                );
            } else {
                let gap = law(&laws, from.only(), |k| {
                    let lvl = if matches!(edge, SampleAt::SleepEdge) {
                        k.asleep()
                    } else {
                        k.state(&phase)
                    };
                    let th = k.algebraic(&offset);
                    k.subtract(lvl, th)
                });
                let g = Guard::new(gap, crossing, tr);
                let g = if cycling { g } else { g.resetting(&phase) };
                laws.event(if reverse {
                    g.latching(&copy, old).latching(&sample, rd)
                } else {
                    g.latching(&sample, rd).latching(&copy, old)
                });
            }
        }
        body.add(laws.finish());
        body.compile()
    })
}

fn sampling_packet(mut pkt: Packet, body: &CompiledBody, offset: f64, copy_start: f64) -> PacketResult {
    bp::<Rate<Dimensionless>>(&mut pkt, "rate", 4.0)?;
    bp::<Rate<Water>>(&mut pkt, "fill rate", 1.0)?;
    bp::<Dimensionless>(&mut pkt, "offset", offset)?;
    pkt.start_mode(owner::<Boundary>("switch"), "before", "s")?;
    pkt.start_rest(
        body,
        |r| match r {
            RowKind::Amount { .. } => 18_014_398_509_481_984.0,
            RowKind::Memory(s) if s.law.local == "sample" => 4.0,
            RowKind::Memory(s) if s.law.local == "copy" => copy_start,
            RowKind::Algebraic(_) => offset,
            _ => 0.0,
        },
        "s",
    )?;
    Ok(pkt)
}

fn checkpoint_on_sample(edge: SampleAt, formula: SampleValue) -> Result<(), InitializationFailure> {
    use ng_record::{Session, Step};
    let (draw, refuses) = (
        matches!(edge, SampleAt::Draw),
        matches!(formula, SampleValue::Difference),
    );
    let body = sampling_body(edge, false, formula)?;
    let (offset, copy_start) = (
        if refuses { 64.0 } else { 0.5 },
        if draw && !refuses { 4.0 } else { 2.0 },
    );
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(25_000_000));
    let mut sess = admit_fixture(
        &body,
        sampling_packet(Packet::new(), &body, offset, copy_start)?,
        BoundaryPort::new(vec![])?,
        &core,
        &store,
    )?;
    let modes = sess.record().accepted().modes().to_vec();
    let [phase, sample, copy] = ["phase", "sample", "copy"].map(|s| memory_row(&body, owner::<Boundary>(s)));
    let bits = |x: f64| [x.to_bits(), 0];
    loop {
        let seal = sess.record().seal();
        let mut step = sess.step();
        let receipt;
        (sess, receipt) = loop {
            step = match step {
                Step::Accepted(next, r) => break (next, r),
                Step::Refused(r) if refuses => {
                    assert_eq!(
                        r.refused().reason(),
                        NumericalRefusal::TrialDomain {
                            source: body.row_source(sample)
                        }
                    );
                    let st = r.record().accepted();
                    assert_eq!(
                        (
                            r.record().seal(),
                            st.modes(),
                            st.value(copy).bits(),
                            st.value(sample).bits()
                        ),
                        (seal, &modes[..], bits(copy_start), bits(4.0))
                    );
                    return Ok(());
                }
                Step::Refused(r) => r.retry(),
                Step::Faulted(f) => panic!("{:?}", f.fault()),
            };
        };
        let view = sess.record().accepted();
        let at = view.time();
        assert!(at.nanoseconds() < 20 * SECOND);
        if receipt.latched().is_empty() {
            assert!(
                receipt.excursions().is_empty()
                    && receipt.fired().is_empty()
                    && view.value(sample).bits() == bits(4.0)
            );
            continue;
        }
        assert!(!refuses);
        let left = |r| view.last_segment().sample(r, at).unwrap().bits();
        assert_eq!((left(sample), left(copy)), (bits(4.0), bits(copy_start)));
        let sampled = bits(f64::from_bits(left(phase)[0]) + 0.5);
        assert_eq!(
            (
                view.value(phase).bits(),
                view.value(sample).bits(),
                view.value(copy).bits()
            ),
            (bits(0.0), sampled, bits(4.0))
        );
        assert_eq!(
            (receipt.fired().len(), receipt.latched().len()),
            (usize::from(draw), 2)
        );
        let [range] = receipt.excursions() else {
            panic!("excursion")
        };
        assert_eq!(
            (
                range.law(),
                range.context(),
                range.side(),
                range.at(),
                range.value().bits()
            ),
            (
                owner::<Boundary>("sample"),
                Context::Body,
                ExcursionSide::Below,
                at,
                sampled
            )
        );
        let seg = sess.conservation().newest_first().next().unwrap().unwrap();
        for w in receipt.latched() {
            assert_eq!(
                (
                    w.at(),
                    body.latch_targets().nth(w.setter()),
                    view.value(w.row()).bits(),
                    seg.latched(w.setter()).unwrap().bits()
                ),
                (at, Some(w.row()), w.value().bits(), w.value().bits())
            );
        }
        assert_ne!(view.value(body.rows()[0].id()).bits()[1], 0);
        break;
    }
    let (saved, id, fresh) = (
        sess.checkpoint().unwrap(),
        sess.record().identity(),
        ng_solver::Core::new(25_000_000),
    );
    assert_eq!(
        Session::resume(
            &saved,
            id,
            &sampling_body(edge, false, SampleValue::Difference)?,
            &fresh,
            &store
        )
        .err(),
        Some(ng_record::CheckpointError::IdentityMismatch)
    );
    let resumed = Session::resume(&saved, id, &body, &fresh, &store).unwrap();
    assert_eq!(saved.as_bytes(), resumed.checkpoint().unwrap().as_bytes());
    let end = SimTime::from_ns(sess.record().accepted().time().nanoseconds() + 125_000_000);
    let (live, resumed) = (ok_run(sess, end), ok_run(resumed, end));
    assert_eq!(
        (live.record().seal(), live.record().accepted().value(copy).bits()),
        (resumed.record().seal(), bits(4.0))
    );
    assert_eq!(
        live.checkpoint().unwrap().as_bytes(),
        resumed.checkpoint().unwrap().as_bytes()
    );
    Ok(())
}

#[derive(Clone, Copy)]
enum LatchCase {
    SelfRead,
    AlgebraicRead,
    Concurrent,
    Twice,
    WrongMode,
    Uninitialized,
    HeldTarget,
    Alias(bool),
}

fn latch_refusal(case: LatchCase) -> Model {
    assemble(one_site(), |mut body| {
        let mut held = body.hold(HeldDeclaration::<Respiratory>::new(vec![], vec![], "s"))?;
        let stand_in = held.stand_ins().0.latched("stand-in", Admissible::finite());
        let (mut laws, _) = body.respiratory(Some(held))?.parts();
        let (active, other) = (
            laws.latched::<Dimensionless>("last", Admissible::finite()),
            laws.latched("other", Admissible::finite()),
        );
        let (slot, source) = match case {
            LatchCase::HeldTarget => (&stand_in, &other),
            LatchCase::Alias(false) => (&other, &active),
            LatchCase::Alias(true) => (&active, &active),
            _ => (&active, &other),
        };
        let alias = laws.algebraic::<Dimensionless>("alias", Admissible::finite());
        let term = laws.site_term::<TissueSite, Dimensionless, _>("local sample", |mut k| {
            let v = k.latched(source);
            k.finish_term(v)
        });
        let row = law(&laws, laws.every_mode(), |k| {
            let _ = k.latched(&other);
            let bal = k.algebraic(&alias);
            if matches!(case, LatchCase::AlgebraicRead) {
                let wr = k.latched(slot);
                return k.subtract(bal, wr);
            }
            bal
        });
        let at_site = laws.site_kernel(|mut k| {
            let z = k.zero();
            let v = k.add_from(z, &term);
            k.finish(v, laws.every_mode(), wave())
        });
        laws.only_at::<TissueSite, _>(&alias, row, at_site);
        let [a, b] = laws.modes("state", ["a", "b"]);
        let gap = law(&laws, a.only(), |k| k.algebraic(&alias));
        let mode = if matches!(case, LatchCase::WrongMode) {
            b.only()
        } else {
            a.only()
        };
        let val = law(&laws, mode, |k| {
            if matches!(case, LatchCase::SelfRead) {
                k.latched(slot)
            } else {
                k.algebraic(&alias)
            }
        });
        let mut guard = Guard::new(gap, Crossing::Rising, a.to(&b)?).latching(slot, val);
        match case {
            LatchCase::Twice => guard = guard.latching(slot, law(&laws, a.only(), |k| k.zero())),
            LatchCase::Concurrent => {
                let [c, d] = laws.modes("competing", ["c", "d"]);
                let haz = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
                laws.memory_rate(&haz, law(&laws, laws.every_mode(), |k| k.zero()));
                let die = laws.stream("die");
                laws.hazard(
                    HazardGuard::new(&haz, &die, c.to(&d)?)
                        .latching(slot, law(&laws, c.only(), |k| k.zero())),
                );
            }
            _ => {}
        }
        laws.event(guard);
        body.add(laws.finish());
        body.compile()
    })
}

fn sample_anchor(body: &CompiledBody, local: &'static str, stat: AnchorStatistic) -> PacketResult {
    let mut pkt = cycle(4);
    pkt.anchor(Synthetic::new(
        SAMPLE,
        Snapshot::new(
            RowKind::Memory(owner::<Boundary>(local).into()),
            "gauge",
            stat,
            m::<Dimensionless>(2.0),
        ),
        "s",
    ))?;
    pkt.calibrated(FIT, Binding::Body, m::<Water>(1.0), SAMPLE)?;
    bp::<Rate<Dimensionless>>(&mut pkt, "rate", 2.0)?;
    bp::<Dimensionless>(&mut pkt, "offset", 0.5)?;
    pkt.start_mode(owner::<Boundary>("switch"), "after", "s")?;
    pkt.start_rest(body, |_| 1.0, "s")?;
    pkt.within(admission_tolerance());
    Ok(pkt)
}

#[test]
fn guard_crossings_ring_regulation_and_mode_refusal_tables() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let cross_body = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let (x, slope) = (
            laws.state::<Dimensionless>("x", Admissible::finite()),
            laws.parameter(ParameterKey::new("ns.slope"), Admissible::finite()),
        );
        laws.memory_rate(&x, law(&laws, laws.every_mode(), |k| k.parameter(&slope)));
        let [before, after] = laws.modes("state", ["before", "after"]);
        let q = laws.parameter::<Dimensionless>(ParameterKey::new("ns.quarter"), Admissible::finite());
        let z = law(&laws, before.only(), |k| {
            let (o1, o2, r) = (k.state(&x), k.state(&x), k.parameter(&q));
            let sq = k.scale(o1, o2);
            k.subtract(r, sq)
        });
        laws.event(Guard::new(z, Crossing::Rising, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })?;
    let mut c_pkt = Packet::new();
    bp::<Rate<Dimensionless>>(&mut c_pkt, "ns.slope", 2.0)?;
    bp::<Dimensionless>(&mut c_pkt, "ns.quarter", 0.25)?;
    c_pkt.start(RowKind::Memory(named("x").into()), m::<Dimensionless>(-1.0), "s")?;
    c_pkt.start_mode(named("state"), "before", "s")?;
    let c_core = ReferenceIntegrator::new(SECOND).with_floor(NonZeroU64::new(SECOND / 1024).unwrap());
    let c_sess = ok_run(
        admit_fixture(
            &cross_body,
            c_pkt,
            BoundaryPort::new(Vec::new())?,
            &c_core,
            &store,
        )?,
        SimTime::from_ns(SECOND),
    );
    assert_eq!(c_sess.record().accepted().modes(), &[0]);
    assert!(
        c_sess
            .conservation()
            .newest_first()
            .last()
            .unwrap()
            .unwrap()
            .interval()
            .end()
            .nanoseconds()
            .abs_diff(SECOND / 4)
            <= SECOND / 512
    );

    let (winner, res) = run_and_ring(&two_guards(false), -0.5);
    assert!(winner != LOW && res == -0.5 * if winner == FIRST { 1.0 } else { 3.0 });

    let mut sr_sc = one_site();
    let sr_site = AnatomyBuilder::new().site::<TissueSite>("body", origin()).id();
    sr_sc.pool::<Energy>(sr_site, Space::Thermal)?;
    sr_sc.boundary::<Energy>(HEAT, BoundaryDirection::OutOfBody, sr_site, Space::Thermal)?;
    let sr_body = assemble(sr_sc, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let route = ports.route::<Energy>(HEAT)?.route;
        let (speed, loss) = (
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::finite()),
            laws.parameter::<Rate<Energy>>(ParameterKey::new("bd.loss"), Admissible::finite()),
        );
        let rate = law(&laws, laws.every_mode(), |k| {
            let (o1, o2, p, lk) = (
                k.read(&route.amount::<Energy>()),
                k.read(&route.amount::<Energy>()),
                k.parameter(&speed),
                k.parameter(&loss),
            );
            let nothing = k.relax(o1, o2, p);
            k.add(nothing, lk)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());
        body.compile()
    })?;
    let try_store = |loss: f64| {
        let mut pkt = cycle(100);
        pkt.within(ErrorScales::uniform(m(1e-3), m(1e-12)).unwrap());
        bp::<Rate<Dimensionless>>(&mut pkt, "bd.speed", 1.0).unwrap();
        bp::<Rate<Energy>>(&mut pkt, "bd.loss", loss).unwrap();
        let st_row = RowKind::Amount {
            site: sr_site,
            space: Space::Thermal,
            species: Species::Energy,
        };
        pkt.start(st_row, m::<Energy>(1.0), "s").unwrap();
        let g = lens(&sr_body, st_row);
        let sys = sr_body
            .initialization(
                sr_body.bind(pkt).unwrap(),
                BoundaryPort::new(Vec::new()).unwrap(),
                InitializationRequest::at(SimTime::from_ns(0)).reading(&g),
            )
            .unwrap();
        let mut prop = sys.workspace();
        prop.unknowns_mut().fill(7.0);
        sys.admit(
            prop,
            MethodHistory::new(Digest::of_canonical(b"t"), SimTime::from_ns(0), Vec::new()),
        )
        .err()
    };
    assert!(matches!(
        try_store(0.0),
        Some(InitializationFailure::NoRank { .. })
    ));
    assert!(matches!(
        try_store(0.09),
        Some(InitializationFailure::NetBoundaryFlow { .. })
    ));

    let sw_body = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let p = laws.state::<Dimensionless>("p", Admissible::finite());
        laws.memory_rate(&p, law(&laws, laws.every_mode(), |k| k.zero()));
        let [before, after] = laws.modes("state", ["before", "after"]);
        laws.event(Guard::new(
            law(&laws, before.only(), |k| k.state(&p)),
            Crossing::Rising,
            before.to(&after)?,
        ));
        let back = law(&laws, after.only(), |k| {
            let (z0, v) = (k.zero(), k.state(&p));
            k.subtract(z0, v)
        });
        laws.event(Guard::new(back, Crossing::Rising, after.to(&before)?));
        body.add(laws.finish());
        body.compile()
    })?;
    let mut sw_pkt = cycle(4);
    sw_pkt.within(admission_tolerance());
    let p_row = RowKind::Memory(named("p").into());
    sw_pkt.start(p_row, m::<Dimensionless>(1.0), "s")?;
    sw_pkt.start_mode(named("state"), "before", "s")?;
    let sw_g = lens(&sw_body, p_row);
    let sw_sys = sw_body.initialization(
        sw_body.bind(sw_pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)).reading(&sw_g),
    )?;
    let sw_ws = sw_sys.workspace();
    assert!(matches!(
        sw_sys
            .admit(
                sw_ws,
                MethodHistory::new(Digest::of_canonical(b"t"), SimTime::from_ns(0), Vec::new())
            )
            .err(),
        Some(InitializationFailure::GuardSweep { .. })
    ));

    assert!(
        Posture::new(m(1.5), Legs::Standing).err() == Some(AdmissionError::PostureOutOfRange)
            && Posture::new(m(-1.0), Legs::Horizontal).is_ok()
    );

    for both in [false, true] {
        let mut map = AnatomyBuilder::new();
        let (r, v) = (
            map.site::<TissueSite>("body", origin()),
            map.site::<VesselSegment>("tank", origin()),
        );
        map.contain(r.id(), v.id());
        map.connect(Network::Vascular, v.id(), v.id());
        let mut sc = Schema::new(map.finish()?)?;
        sc.partial_volume(m(1.0))?;
        sc.boundary::<Water>("intake", BoundaryDirection::IntoBody, v.id(), Space::Lumen)?;
        let b = assemble(sc, |mut body| {
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let route = ports.circulation(&mut cv);
            let still = cv.edge_kernel(|mut k| {
                let z = k.zero::<Rate<Water>>();
                k.finish(z, cv.every_mode(), wave())
            });
            cv.transfer_along(&route, still);
            body.add(cv.finish());
            let (mut laws, ports) = body.boundary()?.parts();
            let BoundaryRoute { route, drive } = ports.route::<Water>("intake")?;
            let m_st = laws.state::<Dimensionless>("m", Admissible::finite());
            laws.memory_rate(&m_st, law(&laws, laws.every_mode(), |k| k.zero()));
            let [a, b_m] = laws.modes("state", ["a", "b"]);
            laws.transfer(Transfer::new(&route, law(&laws, a.only(), |k| k.read(&drive))));
            laws.transfer(Transfer::new(
                &route,
                law(
                    &laws,
                    b_m.only(),
                    |k| if both { k.read(&drive) } else { k.zero() },
                ),
            ));
            for (fr, to) in [(&a, &b_m), (&b_m, &a)] {
                laws.event(Guard::new(
                    law(&laws, fr.only(), |k| k.state(&m_st)),
                    Crossing::Rising,
                    fr.to(to)?,
                ));
            }
            body.add(laws.finish());
            body.compile()
        })?;
        let mut pkt = Packet::new();
        pkt.start(
            RowKind::Amount {
                site: v.id(),
                space: Space::Lumen,
                species: Species::Water,
            },
            m::<Water>(1.0),
            "s",
        )?;
        pkt.start(
            RowKind::Memory(
                LawName {
                    owner: "Boundary",
                    local: "m",
                }
                .into(),
            ),
            m::<Dimensionless>(-1.0),
            "s",
        )?;
        pkt.start_mode(
            LawName {
                owner: "Boundary",
                local: "state",
            },
            "a",
            "s",
        )?;
        let ev = BoundaryEvent::new(
            InputId::new(Digest::of_canonical(b"d")),
            SimTime::from_ns(0),
            BoundaryInput::Water(WaterDelivery {
                boundary: "intake",
                amount: m(1.0),
                ends: SimTime::from_ns(SECOND),
            }),
        );
        let res = admit_fixture(
            &b,
            pkt,
            BoundaryPort::new(vec![ev])?,
            &ReferenceIntegrator::new(SECOND),
            &store,
        )
        .err();
        assert_eq!(
            res,
            if both {
                None
            } else {
                Some(InitializationFailure::Admission(AdmissionError::DriveNotRead {
                    name: "intake",
                }))
            }
        );
    }

    let mut dry_m = AnatomyBuilder::new();
    let (dr_r, da, db) = (
        dry_m.site::<TissueSite>("body", origin()),
        dry_m.site::<VesselSegment>("a", origin()),
        dry_m.site::<VesselSegment>("b", origin()),
    );
    dry_m.contain(dr_r.id(), da.id());
    dry_m.contain(dr_r.id(), db.id());
    dry_m.connect(Network::Vascular, da.id(), db.id());
    dry_m.connect(Network::Vascular, db.id(), da.id());
    let mut dry_sc = Schema::new(dry_m.finish()?)?;
    dry_sc.partial_volume(m(1.0))?;
    dry_sc.carry::<Sodium, Blood>(Space::Lumen);
    let dry_body = assemble(dry_sc, |mut body| {
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), wave())
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        body.compile()
    })?;
    let mut dry_pkt = Packet::new();
    dry_pkt.start_rest(
        &dry_body,
        |r| match r {
            RowKind::Amount { site, .. } if site == da.id() => 0.0,
            RowKind::Amount { .. } => 1.0,
            _ => 0.0,
        },
        "s",
    )?;
    let core1 = ReferenceIntegrator::new(SECOND);
    assert!(
        run_until(
            admit_fixture(&dry_body, dry_pkt, BoundaryPort::new(Vec::new())?, &core1, &store)?,
            SimTime::from_ns(SECOND)
        )
        .is_ok()
    );

    let alg_draw = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let (intg, rd, st) = (
            laws.state::<Dimensionless>("integral", Admissible::nonnegative()),
            laws.algebraic::<Dimensionless>("reading", Admissible::finite()),
            laws.stream("draw"),
        );
        let [before, after] = laws.modes("state", ["before", "after"]);
        laws.memory_rate(&intg, law(&laws, laws.every_mode(), |k| k.zero()));
        let eq = law(&laws, laws.every_mode(), |k| {
            let (v, d) = (k.algebraic(&rd), k.draw(&st));
            k.subtract(v, d)
        });
        laws.residual(&rd, eq);
        laws.hazard(HazardGuard::new(&intg, &st, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })?;
    assert_eq!(
        alg_draw.bind(Packet::new()).err(),
        Some(AdmissionError::ModesNotYetRun {
            variable: named("state").into()
        })
    );

    let pos_reset = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("positive", Admissible::positive());
        laws.memory_rate(&x, law(&laws, laws.every_mode(), |k| k.zero()));
        let [before, after] = laws.modes("state", ["before", "after"]);
        laws.event(
            Guard::new(
                law(&laws, before.only(), |k| k.state(&x)),
                Crossing::Rising,
                before.to(&after)?,
            )
            .resetting(&x),
        );
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(
        pos_reset.err(),
        Some(AdmissionError::Compile(CompileDefect::ResetOutsideSet {
            law: named("state")
        }))
    );

    let tight = SECOND / 100;
    let g_cls = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("x", Admissible::finite());
        let (sl, mid, rch) = (
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("slope"), Admissible::positive()),
            laws.parameter::<Dimensionless>(ParameterKey::new("middle"), Admissible::positive()),
            laws.parameter::<Dimensionless>(ParameterKey::new("reach"), Admissible::positive()),
        );
        let (slow_c, fast_c) = (
            RateClass::new(RateBand::Reflex, SECOND)?,
            RateClass::new(RateBand::Wave, tight)?,
        );
        let r = laws.kernel(|mut k| {
            let v = k.parameter(&sl);
            k.finish(v, laws.every_mode(), slow_c)
        });
        laws.memory_rate(&x, r);
        let [before, after] = laws.modes("state", ["before", "after"]);
        let win = laws.kernel(|mut k| {
            let (v, md, rc) = (k.state(&x), k.parameter(&mid), k.parameter(&rch));
            let off = k.subtract(v, md);
            let sq = k.scale(off, off);
            let gap = k.subtract(rc, sq);
            k.finish(gap, before.only(), fast_c)
        });
        laws.event(Guard::new(win, Crossing::Rising, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })?;
    assert_eq!(g_cls.longest_step_ns(), tight);
    let mut g_pkt = Packet::new();
    bp::<Rate<Dimensionless>>(&mut g_pkt, "slope", 1.0)?;
    bp::<Dimensionless>(&mut g_pkt, "middle", 0.15)?;
    bp::<Dimensionless>(&mut g_pkt, "reach", 0.0025)?;
    g_pkt.start(RowKind::Memory(named("x").into()), m::<Dimensionless>(0.0), "s")?;
    g_pkt.start_mode(named("state"), "before", "s")?;
    let g_core = ReferenceIntegrator::new(SECOND).with_floor(NonZeroU64::new(1_000).unwrap());
    let g_sess = admit_fixture(&g_cls, g_pkt, BoundaryPort::new(Vec::new())?, &g_core, &store)?;
    let started = g_sess.record().accepted().modes()[0];
    assert_ne!(
        ok_run(g_sess, SimTime::from_ns(SECOND / 4))
            .record()
            .accepted()
            .modes()[0],
        started
    );
    Ok(())
}

#[test]
fn latch_sampling_checkpoint_and_periodic_admission_tables() -> Result<(), InitializationFailure> {
    checkpoint_on_sample(SampleAt::Crossing, SampleValue::Sum)?;
    checkpoint_on_sample(SampleAt::Draw, SampleValue::Sum)?;
    checkpoint_on_sample(SampleAt::Draw, SampleValue::Difference)?;

    let s_hash = |rev, f| sampling_body(SampleAt::Crossing, rev, f).map(|b| b.model_hash());
    assert!(
        s_hash(false, SampleValue::Sum)? == s_hash(true, SampleValue::Sum)?
            && s_hash(false, SampleValue::Sum)? != s_hash(false, SampleValue::Difference)?
    );

    let (slot, law_al) = (owner::<Respiratory>("last").into(), owner::<Respiratory>("alias"));
    for (case, def) in [
        (
            LatchCase::Alias(true),
            CompileDefect::AlgebraicReadsLatch { law: law_al, slot },
        ),
        (
            LatchCase::HeldTarget,
            CompileDefect::HeldLatchTarget {
                slot: owner::<Respiratory>("stand-in").into(),
            },
        ),
        (LatchCase::SelfRead, CompileDefect::SelfReadingLatch { slot }),
        (LatchCase::Twice, CompileDefect::ConcurrentLatch { slot }),
        (LatchCase::Concurrent, CompileDefect::ConcurrentLatch { slot }),
        (
            LatchCase::WrongMode,
            CompileDefect::GuardOutsideMode {
                variable: owner::<Respiratory>("state"),
                leaves: "a",
            },
        ),
        (
            LatchCase::AlgebraicRead,
            CompileDefect::AlgebraicReadsLatch { law: law_al, slot },
        ),
    ] {
        assert_eq!(latch_refusal(case).err(), Some(AdmissionError::Compile(def)));
    }
    let mut u_pkt = Packet::new();
    u_pkt.start_mode(owner::<Respiratory>("state"), "a", "s")?;
    assert_eq!(
        latch_refusal(LatchCase::Uninitialized)?.bind(u_pkt).err(),
        Some(CompileDefect::UninitializedLatch { slot }.into())
    );
    assert_eq!(
        sampling_body(SampleAt::Crossing, false, SampleValue::HeldRead).err(),
        Some(
            CompileDefect::HeldLatchRead {
                law: owner::<Boundary>("sample"),
                card: BloodChemistry::CARD
            }
            .into()
        )
    );

    let sq_body = sampling_body(SampleAt::Crossing, false, SampleValue::Square)?;
    let (ph, lt) = (
        memory_row(&sq_body, owner::<Boundary>("phase")),
        memory_row(&sq_body, owner::<Boundary>("sample")),
    );
    let sq_sys = sq_body.initialization(
        sq_body.bind(sampling_packet(cycle(2), &sq_body, 0.5, 2.0)?)?,
        BoundaryPort::new(vec![])?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let mut sq_ws = sq_sys.workspace();
    let (right, prev) = (sq_ws.legs_of(1)[0], sq_ws.endpoint(0).start + ph.index());
    let r_idx = sq_ws.leg_slots(right).start + lt.index();
    sq_ws.unknowns_mut()[prev] = 2.0;
    sq_ws.unknowns_mut()[r_idx] = 1.0;
    assert!(sq_sys.settle(&mut sq_ws, right)? && sq_sys.stage_residuals(&sq_ws, right)?[lt.index()] == -3.0);
    let jac = sq_sys.linearize(&sq_ws)?;
    let vw = jac.view();
    let ent = (vw.row_offsets()[r_idx]..vw.row_offsets()[r_idx + 1])
        .find(|&i| vw.columns()[i].index() == prev)
        .unwrap();
    assert_eq!(vw.values()[ent], -4.0);

    let al_body = latch_refusal(LatchCase::Alias(false))?;
    let mut al_pkt = Packet::new();
    let oth = RowKind::Memory(owner::<Respiratory>("other").into());
    al_pkt.start_rest(&al_body, |r| if r == oth { 0.0 } else { 2.0 }, "s")?;
    al_pkt.start_mode(owner::<Respiratory>("state"), "a", "s")?;
    let (store, core8) = (MemoryStore::default(), ReferenceIntegrator::new(SECOND / 8));
    let al_sess = ok_run(
        admit_fixture(&al_body, al_pkt, BoundaryPort::new(vec![])?, &core8, &store)?,
        SimTime::from_ns(SECOND / 8),
    );
    for l in ["last", "other"] {
        assert_eq!(
            al_sess
                .record()
                .accepted()
                .value(memory_row(&al_body, owner::<Respiratory>(l)))
                .bits(),
            [2.0f64.to_bits(), 0]
        );
    }

    for edge in [SampleAt::Periodic(wave(), wave()), SampleAt::SleepEdge] {
        let p_body = sampling_body(edge, false, SampleValue::Sum)?;
        assert_eq!(
            p_body
                .bind(sample_anchor(&p_body, "copy", AnchorStatistic::CycleMean)?)
                .err(),
            Some(AdmissionError::AnchorOnParameters { anchor: SAMPLE })
        );
        let [s_row, c_row] = ["sample", "copy"].map(|s| memory_row(&p_body, owner::<Boundary>(s)));
        let ch = ChannelSpec::new("gauge", p_body.rows()[s_row.index()].kind())
            .averaged(NonZeroU64::new(4).unwrap());
        let p_lens = p_body.lens(vec![ch], NonZeroU64::new(SECOND / 4).unwrap())?;
        let sl_ev = |ns: u64, v| {
            BoundaryEvent::new(
                InputId::new(Digest::of_canonical(&ns.to_be_bytes())),
                SimTime::from_ns(ns),
                BoundaryInput::Sleep(v),
            )
        };
        let port = BoundaryPort::new(vec![sl_ev(0, Sleep::Awake), sl_ev(SECOND / 2, Sleep::Nrem)])?;
        let core128 = ReferenceIntegrator::new(SECOND / 128);
        let adm = admit_solved(
            &p_body,
            sample_anchor(&p_body, "sample", AnchorStatistic::CycleMean)?,
            port,
            &core128,
            &p_lens,
            &store,
        );
        if matches!(edge, SampleAt::SleepEdge) {
            assert_eq!(
                adm.err(),
                Some(InitializationFailure::Inconsistent {
                    row: AdmissionRow::Body(c_row)
                })
            );
        } else {
            let admitted = adm?;
            let st = admitted.session.record().accepted();
            assert!(
                st.value(s_row).bits() == [2.0f64.to_bits(), 0]
                    && f64::from_bits(st.value(c_row).bits()[0]) == 0.0
            );
        }
    }

    let (fast_w, fall_r) = (
        RateClass::new(RateBand::Wave, 1_000_000)?,
        RateClass::new(RateBand::Reflex, 1_000_000)?,
    );
    for edge in [
        SampleAt::Periodic(fast_w, fast_w),
        SampleAt::Periodic(RateClass::new(RateBand::Beat, 2_000_000)?, fall_r),
        SampleAt::PeriodicDraw(RateClass::new(RateBand::Wave, 2_000_000)?, fall_r),
    ] {
        let b = sampling_body(edge, false, SampleValue::Sum)?;
        assert_eq!(b.longest_step_ns(), 1_000_000);
        assert_eq!(
            b.bind(sample_anchor(&b, "sample", AnchorStatistic::Instant)?)
                .err(),
            Some(AdmissionError::InstantOnPulsatile { anchor: SAMPLE })
        );
    }
    Ok(())
}
