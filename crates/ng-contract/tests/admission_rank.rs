use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn schema() -> Schema {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    Schema::new(map.finish().unwrap()).unwrap()
}
fn rate_class() -> RateClass {
    RateClass::new(RateBand::Wave, 1_000_000_000).unwrap()
}
fn history() -> MethodHistory {
    MethodHistory::new(
        Digest::of_canonical(b"review synthetic start"),
        SimTime::from_ns(0),
        Vec::new(),
    )
}

fn heat_schema() -> (SiteId, Schema) {
    let site = AnatomyBuilder::new().site::<TissueSite>("body", origin()).id();
    let mut sc = schema();
    sc.pool::<Energy>(site, Space::Thermal).unwrap();
    sc.boundary::<Energy>("heat", BoundaryDirection::OutOfBody, site, Space::Thermal)
        .unwrap();
    (site, sc)
}

#[test]
fn rank_deficiencies_and_instant_memory_stage() -> Result<(), InitializationFailure> {
    let (site, sc1) = heat_schema();
    let b1 = assemble(sc1, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let route = ports.route::<Energy>("heat")?.route;
        let spd = laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::finite());
        let rate = laws.kernel(|mut k| {
            let (o, oth, s) = (
                k.read(&route.amount::<Energy>()),
                k.read(&route.amount::<Energy>()),
                k.parameter(&spd),
            );
            let z = k.relax(o, oth, s);
            k.finish(z, laws.every_mode(), rate_class())
        });
        laws.transfer(Transfer::new(&route, rate));
        b.add(laws.finish());
        b.compile()
    })?;
    let mut p1 = ParameterPacket::periodic(Cycle::new(
        NonZeroU64::new(1_000_000_000).unwrap(),
        NonZeroU32::new(1).unwrap(),
    )?);
    p1.synthetic(
        ParameterKey::new("bd.speed"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(1.0),
        "s",
    )?;
    let therm_row = RowKind::Amount {
        site,
        space: Space::Thermal,
        species: Species::Energy,
    };
    p1.start(therm_row, measure::<Energy>(1.0), "s")?;
    let sys1 = b1.initialization(
        b1.bind(p1)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let mut ws1 = sys1.workspace();
    ws1.unknowns_mut().fill(7.0);
    assert!(matches!(
        sys1.admit(ws1, history()).err(),
        Some(InitializationFailure::NoRank { .. })
    ));

    let b2 = assemble(schema(), |mut b| {
        let (mut laws, _) = b.nervous()?.parts();
        let (x, y) = (
            laws.algebraic::<Dimensionless>("x", Admissible::finite()),
            laws.algebraic::<Dimensionless>("y", Admissible::finite()),
        );
        let (ap, bp, cp) = (
            laws.parameter::<Dimensionless>(ParameterKey::new("ns.a"), Admissible::finite()),
            laws.parameter::<Dimensionless>(ParameterKey::new("ns.b"), Admissible::finite()),
            laws.parameter::<Dimensionless>(ParameterKey::new("ns.c"), Admissible::finite()),
        );
        for (row, scaled) in [(&x, false), (&y, true)] {
            let res = laws.kernel(|mut k| {
                let (xv, yv, av, bv) = (
                    k.algebraic(&x),
                    k.algebraic(&y),
                    k.parameter(&ap),
                    k.parameter(&bp),
                );
                let (ax, by) = (k.scale(xv, av), k.scale(yv, bv));
                let sm = k.add(ax, by);
                let v = if scaled {
                    let cv = k.parameter(&cp);
                    k.scale(sm, cv)
                } else {
                    sm
                };
                k.finish(v, laws.every_mode(), rate_class())
            });
            laws.residual(row, res);
        }
        b.add(laws.finish());
        b.compile()
    })?;
    let mut p2 = ParameterPacket::new();
    for (k, v) in [("ns.a", 3.0), ("ns.b", 7.0), ("ns.c", 0.1)] {
        p2.synthetic(
            ParameterKey::new(k),
            Binding::Body,
            measure::<Dimensionless>(v),
            "s",
        )?;
    }
    for (l, v) in [("x", 7.0), ("y", -3.0)] {
        p2.start(
            RowKind::Algebraic(
                LawName {
                    owner: "NS",
                    local: l,
                }
                .into(),
            ),
            measure::<Dimensionless>(v),
            "s",
        )?;
    }
    let sys2 = b2.initialization(
        b2.bind(p2)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let ws2 = sys2.workspace();
    assert!(matches!(
        sys2.admit(ws2, history()).err(),
        Some(InitializationFailure::NoRank { .. })
    ));

    let (_, sc3) = heat_schema();
    let b3 = assemble(sc3, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let route = ports.route::<Energy>("heat")?.route;
        let rdg = laws.algebraic::<Energy>("reading", Admissible::finite());
        let (ap, bp) = (
            laws.parameter::<Energy>(ParameterKey::new("bd.a"), Admissible::finite()),
            laws.parameter::<Energy>(ParameterKey::new("bd.b"), Admissible::finite()),
        );
        let cls = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
        let rate = laws.kernel(|mut k| {
            let z = k.zero();
            k.finish(z, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&route, rate));
        let res = laws.kernel(|mut k| {
            let (amt, av, bv, rd) = (
                k.read(&route.amount::<Energy>()),
                k.parameter(&ap),
                k.parameter(&bp),
                k.algebraic(&rdg),
            );
            let sm = k.add(av, bv);
            let tgt = k.add(amt, sm);
            let v = k.subtract(rd, tgt);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.residual(&rdg, res);
        b.add(laws.finish());
        b.compile()
    })?;
    let mut p3 = ParameterPacket::new();
    let rdg_k = RowKind::Algebraic(
        LawName {
            owner: "Boundary",
            local: "reading",
        }
        .into(),
    );
    p3.start(therm_row, measure::<Energy>(1.0), "s")?;
    p3.start(rdg_k, measure::<Energy>(6.0), "s")?;
    for (k, anch, g) in [("bd.a", "anchor-a", 2.0), ("bd.b", "anchor-b", 3.0)] {
        let aid = AnchorId::new(anch);
        p3.anchor(Synthetic::new(
            aid,
            Snapshot::new(rdg_k, "gauge", AnchorStatistic::Instant, measure::<Energy>(6.0)),
            "s",
        ))?;
        p3.calibrated(ParameterKey::new(k), Binding::Body, measure::<Energy>(g), aid)?;
    }
    let lens3 = b3.lens(
        vec![ChannelSpec::new("gauge", rdg_k)],
        NonZeroU64::new(1_000_000_000).unwrap(),
    )?;
    let sys3 = b3.initialization(
        b3.bind(p3)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)).reading(&lens3),
    )?;
    let ws3 = sys3.workspace();
    assert!(matches!(
        sys3.admit(ws3, history()).err(),
        Some(InitializationFailure::NoRank { .. })
    ));

    let b4 = assemble(schema(), |mut b| {
        let (mut ns, _) = b.nervous()?.parts();
        let held = ns.state::<Dimensionless>("held", Admissible::finite());
        let st = ns.kernel(|mut k| {
            let z = k.zero::<Rate<Dimensionless>>();
            k.finish(z, ns.every_mode(), rate_class())
        });
        ns.memory_rate(&held, st);
        b.add(ns.finish());
        b.compile()
    })?;
    let mut p4 = ParameterPacket::new();
    p4.start_rest(&b4, |_| 1.0, "s")?;
    let sys4 = b4.initialization(
        b4.bind(p4)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let ws4 = sys4.workspace();
    assert_eq!(sys4.stage(&ws4, ws4.legs_of(0)[0])?.1.view().values()[0], 1.0);
    Ok(())
}
