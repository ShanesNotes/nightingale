use core::fmt::Write;
use core::num::{NonZeroU32, NonZeroU64};
use expect_test::expect;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const ELASTANCE: f64 = 1.3;
const PARTIAL_VOLUME: f64 = 0.8;
const OPERATORS: [&str; 19] = [
    "Input",
    "Zero",
    "Add",
    "Subtract",
    "Multiply",
    "Divide",
    "AsDimension",
    "Scale",
    "SmoothMax",
    "SmoothMin",
    "Exp",
    "Expm1",
    "Logistic",
    "Ln",
    "Deviation",
    "Relax",
    "ConductanceFlow",
    "Volume",
    "Upwind",
];

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn origin() -> Position {
    Position::new(m(0.0), m(0.0), m(0.0))
}
fn memory(local: &'static str) -> RowKind {
    RowKind::Memory(LawName { owner: "NS", local }.into())
}
fn algebraic(local: &'static str) -> RowKind {
    RowKind::Algebraic(LawName { owner: "NS", local }.into())
}
fn hex(d: Digest) -> String {
    d.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn operators(body: &CompiledBody) -> Vec<String> {
    let mut names = Vec::new();
    for prog in body.programs() {
        let s = format!("{prog:?}");
        let start = s.find("ops: [").expect("ops") + "ops: [".len();
        let (mut depth, mut nm) = (0, String::new());
        for c in s[start..].chars() {
            match c {
                '(' | '[' if depth == 0 => {
                    names.push(core::mem::take(&mut nm));
                    depth += 1;
                }
                '(' | '[' => depth += 1,
                ')' | ']' if depth == 0 => break,
                ')' | ']' => depth -= 1,
                c if depth == 0 && c.is_alphanumeric() => nm.push(c),
                _ => {}
            }
        }
    }
    names.sort_unstable();
    names.dedup();
    names
}

fn every_operator() -> Result<(CompiledBody, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", origin()),
        map.site::<VesselSegment>("a", origin()),
        map.site::<VesselSegment>("b", origin()),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    map.connect(Network::Vascular, b.id(), a.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(m(PARTIAL_VOLUME))?;
    sc.carry::<Albumin, Blood>(Space::Lumen);
    let body = assemble(sc, |mut body| {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let e = cv.end_parameter::<Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
        let g =
            cv.edge_parameter::<_, Conductance<Water>>(ParameterKey::new("cv.g"), Admissible::nonnegative());
        let flow = cv.edge_kernel(|mut k| {
            let (up, dn) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
            let (up, dn) = (k.volume(up), k.volume(dn));
            let (eu, ed) = (k.upstream_parameter(&e), k.downstream_parameter(&e));
            let (up, dn) = (k.multiply(eu, up), k.multiply(ed, dn));
            let (up, dn) = (
                k.as_dimension::<_, Pressure>(up),
                k.as_dimension::<_, Pressure>(dn),
            );
            let (hd, cond) = (k.subtract(up, dn), k.edge_parameter(&g));
            let f = k.conductance_flow(cond, hd);
            k.finish(f, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, flow);
        body.add(cv.finish());

        let (mut ns, _) = body.nervous()?.parts();
        let (first, second) = (
            ns.state::<Dimensionless>("first", Admissible::finite()),
            ns.state::<Dimensionless>("second", Admissible::finite()),
        );
        let (third, pace) = (
            ns.algebraic::<Pressure>("third", Admissible::finite()),
            ns.algebraic::<Rate<Dimensionless>>("pace", Admissible::finite()),
        );
        let set_point = ns.set_point::<Dimensionless>("set point", Admissible::finite());
        let speed =
            ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
        let reach = ns.parameter::<Pressure>(ParameterKey::new("ns.reach"), Admissible::positive());
        let dev_w = ns.parameter::<Deviation<Dimensionless>>(
            ParameterKey::new("ns.deviation-width"),
            Admissible::positive(),
        );
        let num = ns.parameter::<Pressure>(ParameterKey::new("ns.numerator"), Admissible::positive());
        let width = ns.parameter::<Dimensionless>(ParameterKey::new("ns.width"), Admissible::positive());
        let r1 = ns.kernel(|mut k| {
            let (x, y, w) = (k.state(&first), k.state(&second), k.parameter(&width));
            let sh = k.logistic(y);
            let w = k.scale(w, sh);
            let (hi, lo) = (k.smooth_max(x, y, w), k.smooth_min(x, y, w));
            let sum = k.add(hi, lo);
            let tilted = k.add(sum, hi);
            let (ex, y2) = (k.exp(tilted), k.state(&second));
            let em = k.expm1(y2);
            let lg = k.logistic(em);
            let (tgt, x2, rt) = (k.scale(ex, lg), k.state(&first), k.algebraic(&pace));
            let out = k.relax(tgt, x2, rt);
            k.finish(out, ns.every_mode(), wave)
        });
        ns.memory_rate(&first, r1);
        let r2 = ns.kernel(|mut k| {
            let (p, r) = (k.algebraic(&third), k.parameter(&num));
            let q = k.divide(r, p);
            let q = k.as_dimension::<_, Dimensionless>(q);
            let (log, ms, rf, dw) = (k.ln(q), k.state(&first), k.state(&set_point), k.parameter(&dev_w));
            let err = k.deviation(ms, rf);
            let eq = k.divide(err, dw);
            let er: Expr<'_, '_, _, Dimensionless> = k.as_dimension(eq);
            let (tgt, y, sp) = (k.subtract(log, er), k.state(&second), k.parameter(&speed));
            let out = k.relax(tgt, y, sp);
            k.finish(out, ns.every_mode(), wave)
        });
        ns.memory_rate(&second, r2);
        let res3 = ns.kernel(|mut k| {
            let (p, t) = (k.algebraic(&third), k.parameter(&reach));
            let g = k.subtract(p, t);
            k.finish(g, ns.every_mode(), wave)
        });
        ns.residual(&third, res3);
        let resp = ns.kernel(|mut k| {
            let (n, d) = (k.algebraic(&pace), k.parameter(&speed));
            let g = k.subtract(n, d);
            k.finish(g, ns.every_mode(), wave)
        });
        ns.residual(&pace, resp);
        let rsp = ns.kernel(|mut k| {
            let z = k.zero::<Rate<Reference<Dimensionless>>>();
            k.finish(z, ns.every_mode(), wave)
        });
        ns.memory_rate(&set_point, rsp);
        body.add(ns.finish());
        body.compile()
    })?;
    Ok((body, a.id()))
}

fn packet(
    body: &CompiledBody,
    a: SiteId,
    cycle: Option<Cycle>,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut p = cycle.map_or_else(ParameterPacket::new, ParameterPacket::periodic);
    let vasc = Binding::Network(Network::Vascular);
    p.synthetic(
        ParameterKey::new("cv.e"),
        vasc,
        m::<Elastance>(ELASTANCE),
        "synthetic",
    )?;
    p.synthetic(
        ParameterKey::new("cv.g"),
        vasc,
        m::<Conductance<Water>>(0.25),
        "synthetic",
    )?;
    for (k, v) in [("ns.reach", 1.5), ("ns.numerator", 2.0)] {
        p.synthetic(ParameterKey::new(k), Binding::Body, m::<Pressure>(v), "synthetic")?;
    }
    p.synthetic(
        ParameterKey::new("ns.speed"),
        Binding::Body,
        m::<Rate<Dimensionless>>(0.7),
        "synthetic",
    )?;
    p.synthetic(
        ParameterKey::new("ns.width"),
        Binding::Body,
        m::<Dimensionless>(0.3),
        "synthetic",
    )?;
    p.synthetic(
        ParameterKey::new("ns.deviation-width"),
        Binding::Body,
        m::<Deviation<Dimensionless>>(0.3),
        "synthetic",
    )?;
    let starts = [
        (memory("first"), 0.4),
        (memory("second"), -0.2),
        (memory("set point"), 0.1),
        (algebraic("third"), 1.5),
        (algebraic("pace"), 0.7),
    ];
    p.start_rest(
        body,
        |kind| match kind {
            RowKind::Amount {
                site,
                species: Species::Water,
                ..
            } => [1.0, 4.0][usize::from(site == a)],
            RowKind::Amount { site, .. } => [0.3, 2.0][usize::from(site == a)],
            RowKind::Algebraic(Slot {
                law: LawName { owner: "CV", .. },
                at: Context::Edge { from, .. },
            }) => {
                let [h, t] = if from == a { [4.0, 1.0] } else { [1.0, 4.0] };
                0.25 * (ELASTANCE * (h * PARTIAL_VOLUME) - ELASTANCE * (t * PARTIAL_VOLUME))
            }
            k => starts.iter().find(|(r, _)| *r == k).expect("start").1,
        },
        "synthetic",
    )?;
    Ok(p)
}

#[test]
fn operator_coverage_and_pinned_value_bits() {
    let (body, a) = every_operator().expect("compiled");
    let ran = operators(&body);
    let mut every = OPERATORS.map(String::from).to_vec();
    every.sort_unstable();
    assert_eq!(ran, every);
    assert!(
        operators(&arena_body().expect("compiled"))
            .iter()
            .all(|n| ran.contains(n))
    );

    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(SECOND / 2));
    let port = BoundaryPort::new(Vec::new()).expect("empty");
    let sess = admit_fixture(&body, packet(&body, a, None).expect("pkt"), port, &core, &store).expect("adm");
    let sess = run_until(sess, SimTime::from_ns(4 * SECOND)).unwrap_or_else(|e| panic!("{:?}", e.fault()));
    let rec = sess.record();
    let view = rec.accepted();
    let mut trace = String::new();
    writeln!(trace, "identity {}", hex(rec.identity().digest())).unwrap();
    writeln!(
        trace,
        "revision {} at {} ns, seal {}",
        rec.revision(),
        view.time().nanoseconds(),
        hex(rec.seal().digest())
    )
    .unwrap();
    for row in body.rows() {
        let [hi, lo] = view.value(row.id()).bits();
        writeln!(trace, "{hi:016x} {lo:016x}  {:?}", row.kind()).unwrap();
    }
    expect![[r#"
        identity fa4c571b30bd3009ba47109b1c7b9907107bcc63e6a3d005abceec7c798287bb
        revision 8 at 4000000000 ns, seal 67e5411157e0b8a582bf066450f8c9d34cb0536eca3243805e07e6148ea02f79
        40044c1e7011589f bcacc00000000000  Amount { site: SiteId { key: "a", class: VesselSegment }, space: Lumen, species: Water }
        3ff44c1e7011589f bc9cc00000000000  Amount { site: SiteId { key: "a", class: VesselSegment }, space: Lumen, species: Albumin }
        4003b3e18feea761 3cacc00000000000  Amount { site: SiteId { key: "b", class: VesselSegment }, space: Lumen, species: Water }
        3ff080ae5cbb742e 3c89800000000000  Amount { site: SiteId { key: "b", class: VesselSegment }, space: Lumen, species: Albumin }
        3fd986e211b010c4 0000000000000000  Memory(Slot { law: LawName { owner: "NS", local: "first" }, at: Body })
        bfea56af772bb263 0000000000000000  Memory(Slot { law: LawName { owner: "NS", local: "second" }, at: Body })
        3fb999999999999a 0000000000000000  Memory(Slot { law: LawName { owner: "NS", local: "set point" }, at: Body })
        3fe6666666666666 0000000000000000  Algebraic(Slot { law: LawName { owner: "NS", local: "pace" }, at: Body })
        3ff8000000000000 0000000000000000  Algebraic(Slot { law: LawName { owner: "NS", local: "third" }, at: Body })
        3f93ca794c30a433 0000000000000000  Algebraic(Slot { law: LawName { owner: "CV", local: "circulation" }, at: Edge { from: SiteId { key: "a", class: VesselSegment }, to: SiteId { key: "b", class: VesselSegment } } })
        bf93ca794c30a433 0000000000000000  Algebraic(Slot { law: LawName { owner: "CV", local: "circulation" }, at: Edge { from: SiteId { key: "b", class: VesselSegment }, to: SiteId { key: "a", class: VesselSegment } } })
    "#]].assert_eq(&trace);
}

#[test]
fn every_operators_slope_stays_on_the_bits_of_a_rings_matrix() {
    let (body, a) = every_operator().expect("compiled");
    let two = Cycle::new(NonZeroU64::new(SECOND).unwrap(), NonZeroU32::new(2).unwrap()).unwrap();
    let params = body.bind(packet(&body, a, Some(two)).unwrap()).unwrap();
    let ring = body
        .initialization(
            params,
            BoundaryPort::new(Vec::new()).unwrap(),
            InitializationRequest::at(SimTime::from_ns(0)),
        )
        .unwrap();
    let mat = ring.linearize(&ring.workspace()).unwrap();
    let slopes = mat.view().values();
    let bits: Vec<u8> = slopes.iter().flat_map(|s| s.to_bits().to_be_bytes()).collect();
    let trace = format!(
        "ring slopes {} over {} entries",
        hex(Digest::of_canonical(&bits)),
        slopes.len()
    );
    expect!["ring slopes d71a80384215b0a89853b51f8d0a358ae83ba9cac7acc4a506d13e04207e7814 over 252 entries"]
        .assert_eq(&trace);
}
