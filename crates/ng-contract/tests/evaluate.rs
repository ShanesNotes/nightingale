use core::num::NonZeroU64;
use ng_contract::catalog::{CapillaryAndVenousPressure, Defines, Reads};
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn at() -> Position {
    Position::new(m(0.0), m(0.0), m(0.0))
}
fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, b: Binding, v: f64) {
    p.synthetic(ParameterKey::new(k), b, m::<U>(v), "s").unwrap();
}
fn st<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, r: RowKind, v: f64) {
    p.start(r, m::<U>(v), "s").unwrap();
}
fn memory(local: &'static str) -> RowKind {
    RowKind::Memory(LawName { owner: "NS", local }.into())
}
fn alg(local: &'static str) -> RowKind {
    RowKind::Algebraic(LawName { owner: "NS", local }.into())
}

fn resolution(scheme: StageScheme) -> Result<DeclaredResolution, AdmissionError> {
    let scales = ErrorScales::uniform(Measure::new(1.0)?, Measure::new(0.0)?)?;
    let id = Digest::of_canonical(b"evaluator test");
    Ok(DeclaredResolution::new(
        id,
        NonZeroU64::MIN,
        4,
        ArithmeticProfile::contract_v1(),
        scheme,
        scales,
    ))
}

struct Bench {
    body: CompiledBody,
    parts: ImageParts,
    identity: RunIdentity,
}

impl Bench {
    fn admitted(
        body: CompiledBody,
        pkt: ParameterPacket<SyntheticFixture>,
        port: BoundaryPort,
    ) -> Result<Self, InitializationFailure> {
        let sys = body.initialization(
            body.bind(pkt)?,
            port,
            InitializationRequest::at(SimTime::from_ns(0)),
        )?;
        let hist = MethodHistory::new(
            Digest::of_canonical(b"evaluator test"),
            SimTime::from_ns(0),
            Vec::new(),
        );
        let ws = sys.workspace();
        let rev = sys.admit(ws, hist)?;
        let res = resolution(StageScheme::backward_euler_doubled())?;
        let identity = RunIdentity::new(body.model_hash(), rev.packet_hash(), Seed::new([1, 2, 3, 4]), res);
        Ok(Self {
            body,
            parts: rev.into_parts(),
            identity,
        })
    }
    fn declaring(self, scheme: StageScheme) -> Result<Self, AdmissionError> {
        let identity = RunIdentity::new(
            self.body.model_hash(),
            self.parts.parameters().packet_hash(),
            Seed::new([1, 2, 3, 4]),
            resolution(scheme)?,
        );
        Ok(Self {
            body: self.body,
            parts: self.parts,
            identity,
        })
    }
    fn problem(&self) -> CoupledProblem<'_> {
        let p = &self.parts;
        let acc = AcceptedStateView::new(p.time, &p.state, &p.continuation, &p.dense);
        CoupledProblem::new(
            &self.body,
            p.parameters(),
            &self.identity,
            acc,
            Digest::of_canonical(b"base"),
        )
    }
    fn ticket(&self, span_ns: u64) -> Result<StepTicket, TrialFailure> {
        let mut issued = None;
        let refused = self
            .parts
            .pending
            .attempt(&self.problem(), Attempt::First { span_ns }, |t| {
                issued = Some(t.clone());
                Err::<(VerifiedStep, ()), _>(t.mismatch().into())
            });
        match (issued, refused) {
            (Some(t), _) => Ok(t),
            (None, Err(f)) => Err(f),
            (None, Ok(_)) => panic!("no ticket"),
        }
    }
}

fn dense(view: SparseView<'_>, rows: usize) -> Vec<Vec<f64>> {
    let mut out = vec![vec![0.0; rows]; rows];
    for (row, cells) in out.iter_mut().enumerate() {
        for e in view.row_offsets()[row]..view.row_offsets()[row + 1] {
            cells[view.columns()[e].index()] = view.values()[e];
        }
    }
    out
}

fn delivery(name: &[u8], from: u64, to: u64, boundary: &'static str, amount: f64) -> BoundaryEvent {
    let w = WaterDelivery {
        boundary,
        amount: m(amount),
        ends: SimTime::from_ns(to),
    };
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(name)),
        SimTime::from_ns(from),
        BoundaryInput::Water(w),
    )
}

fn reservoir_bench(amounts: [f64; 2], events: Vec<BoundaryEvent>) -> Result<Bench, InitializationFailure> {
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", at()),
        map.site::<VesselSegment>("a", at()),
        map.site::<VesselSegment>("b", at()),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>("inflow", BoundaryDirection::IntoBody, a.id(), Space::Lumen)?;
    sc.partial_volume(m(3.0))?;
    let body = assemble(sc, |mut body| {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let e = laws.end_parameter::<Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
        let g = laws
            .edge_parameter::<_, Conductance<Water>>(ParameterKey::new("cv.g"), Admissible::nonnegative());
        let flow = laws.edge_kernel(|mut k| {
            let (up, dn) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
            let (up, dn, eu, ed) = (
                k.volume(up),
                k.volume(dn),
                k.upstream_parameter(&e),
                k.downstream_parameter(&e),
            );
            let (up, dn) = (k.multiply(eu, up), k.multiply(ed, dn));
            let (up, dn) = (
                k.as_dimension::<_, Pressure>(up),
                k.as_dimension::<_, Pressure>(dn),
            );
            let (hd, cond) = (k.subtract(up, dn), k.edge_parameter(&g));
            let f = k.conductance_flow(cond, hd);
            k.finish(f, laws.every_mode(), wave)
        });
        laws.transfer_along(&route, flow);
        body.add(laws.finish());
        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route: pair, drive } = ports.route::<Water>("inflow")?;
        let rate = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.transfer(Transfer::new(&pair, rate));
        body.add(laws.finish());
        body.compile()
    })?;
    let (net, mut pkt) = (Binding::Network(Network::Vascular), ParameterPacket::new());
    syn::<Elastance>(&mut pkt, "cv.e", net, 2.0);
    syn::<Conductance<Water>>(&mut pkt, "cv.g", net, 0.5);
    for (site, amt) in [(a.id(), amounts[0]), (b.id(), amounts[1])] {
        st::<Water>(
            &mut pkt,
            RowKind::Amount {
                site,
                space: Space::Lumen,
                species: Species::Water,
            },
            amt,
        );
    }
    Bench::admitted(body, pkt, BoundaryPort::new(events)?)
}

fn differences_agree(bench: &Bench, tangent: &[f64]) -> Vec<Vec<f64>> {
    let (pr, tk, rows) = (
        bench.problem(),
        bench.ticket(SECOND).unwrap(),
        bench.body.rows().len(),
    );
    let (time, shift) = (tk.at(SECOND).unwrap(), tk.shift(SECOND).unwrap());
    let mut ws = pr.workspace();
    ws.derivative_mut().copy_from_slice(tangent);
    let start = ws.unknowns_mut().to_vec();
    let analytic = dense(pr.linearize(&ws.point(time), shift).unwrap().view(), rows);
    const STEP: f64 = 1e-6;
    for unk in 0..rows {
        let mut res_at = |off: f64| -> Vec<f64> {
            ws.unknowns_mut().copy_from_slice(&start);
            ws.derivative_mut().copy_from_slice(tangent);
            ws.unknowns_mut()[unk] += off;
            ws.derivative_mut()[unk] += off;
            pr.evaluate(&ws.point(time)).unwrap().residuals().to_vec()
        };
        let (up, dn) = (res_at(STEP), res_at(-STEP));
        for (row, cells) in analytic.iter().enumerate() {
            let (est, exact) = ((up[row] - dn[row]) / (2.0 * STEP), cells[unk]);
            assert!((est - exact).abs() < 1e-7 * (1.0 + exact.abs()));
        }
    }
    analytic
}

const STREAMS: [(&str, &str, &str, &str); 2] = [
    ("first dice", "first wobble", "first integral", "ns.first"),
    ("second dice", "second wobble", "second integral", "ns.second"),
];

fn reading_chance(entries: &[usize]) -> Result<Bench, InitializationFailure> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at());
    let body = assemble(Schema::new(map.finish()?)?, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let [a, b] = laws.modes("rhythm", ["a", "b"]);
        let pace = laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.pace"), Admissible::finite());
        for &e in entries {
            let (stream, forcing, intg, key) = STREAMS[e];
            let dice = laws.stream(stream);
            let wob = laws.forcing(forcing, ParameterKey::new(key), ParameterKey::new("ns.amplitude"));
            let slot = laws.state::<Dimensionless>(intg, Admissible::nonnegative());
            let rate = laws.kernel(|mut k| {
                let (dr, fc, p) = (k.draw(&dice), k.forcing(&wob), k.parameter(&pace));
                let pd = k.scale(p, dr);
                let r = k.scale(pd, fc);
                k.finish(r, laws.every_mode(), wave)
            });
            laws.memory_rate(&slot, rate);
            laws.hazard(HazardGuard::new(&slot, &dice, a.to(&b)?));
        }
        body.add(laws.finish());
        body.compile()
    })?;
    let mut pkt = ParameterPacket::new();
    syn::<Rate<Dimensionless>>(&mut pkt, "ns.pace", Binding::Body, 1.0);
    syn::<Dimensionless>(&mut pkt, "ns.amplitude", Binding::Body, 0.5);
    for &e in entries {
        syn::<Time>(&mut pkt, STREAMS[e].3, Binding::Body, 1.0);
        st::<Dimensionless>(&mut pkt, memory(STREAMS[e].2), 0.0);
    }
    pkt.start_mode(
        LawName {
            owner: "NS",
            local: "rhythm",
        },
        "a",
        "s",
    )?;
    Bench::admitted(body, pkt, BoundaryPort::new(Vec::new())?)
}

#[test]
fn reservoir_evaluation_drives_and_verified_step() -> Result<(), InitializationFailure> {
    let bench = reservoir_bench([10.0, 4.0], vec![delivery(b"on", 0, 7 * SECOND, "inflow", 14.0)])?;
    let (pr, tk) = (bench.problem(), bench.ticket(SECOND).unwrap());
    let mut ws = pr.workspace();
    ws.derivative_mut().copy_from_slice(&[1.0, 2.0]);
    let pt = ws.point(tk.at(SECOND).unwrap());
    assert_eq!(pr.evaluate(&pt).unwrap().residuals(), [17.0, -16.0]);
    assert_eq!(
        dense(
            pr.linearize(&pt, tk.shift(SECOND / 2).unwrap()).unwrap().view(),
            2
        ),
        [[5.0, -3.0], [-3.0, 5.0]]
    );

    let left = reservoir_bench(
        [5.0, 5.0],
        vec![
            delivery(b"f", 0, 2 * SECOND, "inflow", 2.0),
            delivery(b"s", 2 * SECOND, 4 * SECOND, "inflow", 20.0),
        ],
    )?;
    let (lp, lt) = (left.problem(), left.ticket(100 * SECOND).unwrap());
    assert_eq!(lt.length_ns(), 2 * SECOND);
    let lws = lp.workspace();
    assert_eq!(
        lp.evaluate(&lws.point(lt.at(lt.length_ns()).unwrap()))
            .unwrap()
            .residuals()[0],
        -1.0
    );

    for (evs, exp) in [
        (
            vec![
                delivery(b"l", 0, 10 * SECOND, "inflow", 10.0),
                delivery(b"sh", 0, 5 * SECOND, "inflow", 15.0),
            ],
            -4.0,
        ),
        (Vec::new(), 0.0),
    ] {
        let b = reservoir_bench([5.0, 5.0], evs)?;
        let (p, t) = (b.problem(), b.ticket(SECOND).unwrap());
        let w = p.workspace();
        assert_eq!(
            p.evaluate(&w.point(t.at(0).unwrap())).unwrap().residuals()[0],
            exp
        );
    }

    let sb = reservoir_bench([10.0, 4.0], vec![delivery(b"on", 0, 7 * SECOND, "inflow", 14.0)])?
        .declaring(StageScheme::forward_euler())?;
    let step = (|| -> Result<VerifiedStep, TrialFailure> {
        let (p, t) = (sb.problem(), sb.ticket(SECOND / 4)?);
        let (mut w, t0) = (p.workspace(), t.at(0)?);
        let rates: Vec<f64> = p.evaluate(&w.point(t0))?.residuals().iter().map(|r| -r).collect();
        w.derivative_mut().copy_from_slice(&rates);
        let stg = p.evaluate(&w.point(t0))?;
        let mut q = p.quadrature(&t);
        q.add(&stg, Ratio::ONE)?;
        p.propose(&t, q.finish()?, &w, sb.parts.continuation.clone())
            .verify(&p)
    })()
    .unwrap();
    let rows: Vec<RowId> = sb.body.rows().iter().map(Row::id).collect();
    assert_eq!(
        (step.value(rows[0]), step.value(rows[1])),
        (
            Compensated::of(&m::<Water>(6.0)),
            Compensated::of(&m::<Water>(8.5))
        )
    );
    let gross: Vec<_> = step.gross().collect();
    let circ = sb
        .body
        .columns()
        .iter()
        .position(|c| c.terms().len() == 2)
        .unwrap();
    assert_eq!(
        (gross[circ].0, gross[circ ^ 1].0, step.applied().len()),
        (
            Compensated::of(&m::<Water>(4.5)),
            Compensated::of(&m::<Water>(0.5)),
            1
        )
    );
    Ok(())
}

#[test]
fn operator_derivatives_coupling_smooth_limit_and_chance_streams() -> Result<(), InitializationFailure> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at());
    let op_body = assemble(Schema::new(map.finish()?)?, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let (first, second) = (
            laws.state::<Dimensionless>("first", Admissible::finite()),
            laws.state::<Dimensionless>("second", Admissible::finite()),
        );
        let (third, pace) = (
            laws.algebraic::<Pressure>("third", Admissible::finite()),
            laws.algebraic::<Rate<Dimensionless>>("pace", Admissible::finite()),
        );
        let set_point = laws.set_point::<Dimensionless>("set point", Admissible::finite());
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
        let reach = laws.parameter::<Pressure>(ParameterKey::new("ns.reach"), Admissible::positive());
        let dev_w = laws.parameter::<Deviation<Dimensionless>>(
            ParameterKey::new("ns.deviation-width"),
            Admissible::positive(),
        );
        let div = laws.parameter::<Pressure>(ParameterKey::new("ns.divisor"), Admissible::positive());
        let width = laws.parameter::<Dimensionless>(ParameterKey::new("ns.width"), Admissible::positive());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let r1 = laws.kernel(|mut k| {
            let (x1, y1, w1) = (k.state(&first), k.state(&second), k.parameter(&width));
            let hi = k.smooth_max(x1, y1, w1);
            let (x2, y2, w2) = (k.state(&first), k.state(&second), k.parameter(&width));
            let lo = k.smooth_min(x2, y2, w2);
            let s = k.add(hi, lo);
            let (ex, y3) = (k.exp(s), k.state(&second));
            let lg = k.logistic(y3);
            let (tgt, x3, rp) = (k.scale(ex, lg), k.state(&first), k.algebraic(&pace));
            let r = k.relax(tgt, x3, rp);
            k.finish(r, laws.every_mode(), wave)
        });
        laws.memory_rate(&first, r1);
        let r2 = laws.kernel(|mut k| {
            let (p, r) = (k.algebraic(&third), k.parameter(&div));
            let q = k.divide(p, r);
            let q = k.as_dimension::<_, Dimensionless>(q);
            let (log, ms, rf, w) = (k.ln(q), k.state(&first), k.state(&set_point), k.parameter(&dev_w));
            let err = k.deviation(ms, rf);
            let eq = k.divide(err, w);
            let er: Expr<'_, '_, _, Dimensionless> = k.as_dimension(eq);
            let (tgt, y, sp) = (k.subtract(log, er), k.state(&second), k.parameter(&speed));
            let out = k.relax(tgt, y, sp);
            k.finish(out, laws.every_mode(), wave)
        });
        laws.memory_rate(&second, r2);
        let res3 = laws.kernel(|mut k| {
            let (p, t) = (k.algebraic(&third), k.parameter(&reach));
            let g = k.subtract(p, t);
            k.finish(g, laws.every_mode(), wave)
        });
        laws.residual(&third, res3);
        let resp = laws.kernel(|mut k| {
            let (n, d) = (k.algebraic(&pace), k.parameter(&speed));
            let g = k.subtract(n, d);
            k.finish(g, laws.every_mode(), wave)
        });
        laws.residual(&pace, resp);
        let rsp = laws.kernel(|mut k| {
            let z = k.zero::<Rate<Reference<Dimensionless>>>();
            k.finish(z, laws.every_mode(), wave)
        });
        laws.memory_rate(&set_point, rsp);
        body.add(laws.finish());
        body.compile()
    })?;
    let mut pkt = ParameterPacket::new();
    syn::<Rate<Dimensionless>>(&mut pkt, "ns.speed", Binding::Body, 0.7);
    syn::<Pressure>(&mut pkt, "ns.reach", Binding::Body, 1.5);
    syn::<Pressure>(&mut pkt, "ns.divisor", Binding::Body, 2.0);
    syn::<Dimensionless>(&mut pkt, "ns.width", Binding::Body, 0.3);
    syn::<Deviation<Dimensionless>>(&mut pkt, "ns.deviation-width", Binding::Body, 0.3);
    st::<Dimensionless>(&mut pkt, memory("first"), 0.4);
    st::<Dimensionless>(&mut pkt, memory("second"), -0.2);
    st::<Pressure>(&mut pkt, alg("third"), 1.5);
    st::<Rate<Dimensionless>>(&mut pkt, alg("pace"), 0.7);
    st::<Reference<Dimensionless>>(&mut pkt, memory("set point"), 0.1);
    differences_agree(
        &Bench::admitted(op_body, pkt, BoundaryPort::new(Vec::new())?)?,
        &[0.3, -0.1, 0.2, 0.0, 0.0],
    );

    let mut map2 = AnatomyBuilder::new();
    let (root, ves, a, b) = (
        map2.site::<TissueSite>("body", at()),
        map2.site::<VesselSegment>("vessel", at()),
        map2.site::<CapillaryBed>("a", at()).id(),
        map2.site::<CapillaryBed>("b", at()).id(),
    );
    for s in [ves.id(), a, b] {
        map2.contain(root.id(), s);
    }
    for (fr, to) in [(ves.id(), a), (a, b), (b, ves.id())] {
        map2.connect(Network::Vascular, fr, to);
    }
    let mut sc2 = Schema::new(map2.finish()?)?;
    for sp in [Space::Lumen, Space::Cells] {
        sc2.leave_out(sp, "bench");
    }
    let tb_body = assemble(sc2, |mut body| {
        let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, _) = body.cardiovascular()?.parts();
        let out: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = cv.emit();
        let held =
            cv.site_parameter::<CapillaryBed, Pressure>(ParameterKey::new("pressure"), Admissible::finite());
        for o in [&out.capillary_pressure, &out.venous_pressure] {
            let val = cv.site_kernel(|mut k| {
                let v = k.site_parameter(&held);
                k.finish(v, cv.every_mode(), class)
            });
            cv.define_at(o, val);
        }
        body.add(cv.finish());
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let read: CapillaryAndVenousPressure<Reads<'_, Fluids>> = fl.receive();
        let kf = fl.site_parameter::<CapillaryBed, Conductance<Water>>(
            ParameterKey::new("kf"),
            Admissible::nonnegative(),
        );
        let flow = fl.site_kernel(|mut k| {
            let (pr, g) = (k.at_site(&read.capillary_pressure), k.site_parameter(&kf));
            let f = k.conductance_flow(g, pr);
            k.finish(f, fl.every_mode(), class)
        });
        fl.transfer_at(&route, flow);
        body.add(fl.finish());
        body.compile()
    })?;
    let mut pkt2 = ParameterPacket::new();
    let field = |local, site| {
        RowKind::Algebraic(Slot {
            law: LawName { owner: "CV", local },
            at: Context::Site(site),
        })
    };
    let pool = |site, space| RowKind::Amount {
        site,
        space,
        species: Species::Water,
    };
    for (site, kf_v, pr_v) in [(a, 2.0, 3.0), (b, 5.0, 7.0)] {
        syn::<Conductance<Water>>(&mut pkt2, "kf", Binding::Site(site), kf_v);
        syn::<Pressure>(&mut pkt2, "pressure", Binding::Site(site), pr_v);
        for l in ["capillary_pressure", "venous_pressure"] {
            st::<Pressure>(&mut pkt2, field(l, site), pr_v);
        }
        for sp in [Space::Plasma, Space::Interstitium] {
            st::<Water>(&mut pkt2, pool(site, sp), 100.0);
        }
    }
    let tb = Bench::admitted(tb_body, pkt2, BoundaryPort::new(Vec::new())?)?;
    let idx = |kind| {
        tb.body
            .rows()
            .iter()
            .find(|r| r.kind() == kind)
            .unwrap()
            .unknown()
            .index()
    };
    let jac2 = differences_agree(&tb, &vec![0.0; tb.body.rows().len()]);
    for (site, kf_v) in [(a, 2.0), (b, 5.0)] {
        let cf = idx(field("capillary_pressure", site));
        assert_eq!(
            (
                jac2[idx(pool(site, Space::Plasma))][cf],
                jac2[idx(pool(site, Space::Interstitium))][cf],
                jac2[cf][cf]
            ),
            (kf_v, -kf_v, 1.0)
        );
    }
    assert_eq!(
        (
            jac2[idx(pool(a, Space::Plasma))][idx(field("capillary_pressure", b))],
            jac2[idx(pool(b, Space::Plasma))][idx(field("capillary_pressure", a))]
        ),
        (0.0, 0.0)
    );

    let mut map3 = AnatomyBuilder::new();
    map3.site::<TissueSite>("body", at());
    let sm_body = assemble(Schema::new(map3.finish()?)?, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let first = laws.state::<Dimensionless>("first", Admissible::finite());
        let width = laws.parameter::<Dimensionless>(ParameterKey::new("ns.width"), Admissible::nonnegative());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let rate = laws.kernel(|mut k| {
            let (x, z, w) = (k.state(&first), k.zero::<Dimensionless>(), k.parameter(&width));
            let (lim, x2, sp) = (
                k.smooth_max(x, z, w),
                k.state(&first),
                k.zero::<Rate<Dimensionless>>(),
            );
            let r = k.relax(lim, x2, sp);
            k.finish(r, laws.every_mode(), wave)
        });
        laws.memory_rate(&first, rate);
        body.add(laws.finish());
        body.compile()
    })?;
    let mut pkt3 = ParameterPacket::new();
    syn::<Dimensionless>(&mut pkt3, "ns.width", Binding::Body, 0.0);
    st::<Dimensionless>(&mut pkt3, memory("first"), 0.0);
    let sm = Bench::admitted(sm_body, pkt3, BoundaryPort::new(Vec::new())?)?;
    let (sp, stk) = (sm.problem(), sm.ticket(SECOND).unwrap());
    let (sws, st0) = (sp.workspace(), stk.at(0).unwrap());
    assert_eq!(sp.evaluate(&sws.point(st0)).unwrap().residuals(), [0.0]);
    assert_eq!(
        dense(
            sp.linearize(&sws.point(st0), stk.shift(SECOND).unwrap())
                .unwrap()
                .view(),
            1
        ),
        [[1.0]]
    );

    let rate_of = |b: &Bench, e: usize| -> f64 {
        let (pr, tk) = (b.problem(), b.ticket(SECOND).unwrap());
        let w = pr.workspace();
        let stg = pr.evaluate(&w.point(tk.at(SECOND / 3).unwrap())).unwrap();
        let row = b
            .body
            .rows()
            .iter()
            .position(|r| r.kind() == memory(STREAMS[e].2))
            .unwrap();
        -stg.residuals()[row]
    };
    let both = reading_chance(&[0, 1])?;
    for e in [0, 1] {
        assert_eq!(
            rate_of(&both, e).to_bits(),
            rate_of(&reading_chance(&[e])?, e).to_bits()
        );
    }
    assert_ne!(rate_of(&both, 0).to_bits(), rate_of(&both, 1).to_bits());

    let own = reservoir_bench([10.0, 4.0], Vec::new())?;
    let p = &own.parts;
    let acc = AcceptedStateView::new(p.time, &p.state, &p.continuation, &p.dense);
    assert!(
        CoupledProblem::new(
            &both.body,
            p.parameters(),
            &own.identity,
            acc,
            Digest::of_canonical(b"other")
        )
        .row(0)
        .is_some()
    );
    Ok(())
}
