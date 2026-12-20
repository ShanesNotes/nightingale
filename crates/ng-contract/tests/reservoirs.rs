use ng_contract::*;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}
fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}

#[derive(Clone, Copy, PartialEq)]
enum Defect {
    None,
    NoBoundaryScope,
    InflowIntoCells,
    InflowAtUndeclaredSite,
    InflowNamedTwice,
    UnknownBoundaryName,
    BoundarySlotNamedLikeInflow,
    LumenLeftOut,
}

fn reservoirs(defect: Defect) -> Result<(SiteId, SiteId, CompiledBody), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", at()?),
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let mut sc = Schema::new(map.finish()?)?;
    let (site, space) = match defect {
        Defect::InflowIntoCells => (a.id(), Space::Cells),
        Defect::InflowAtUndeclaredSite => (
            AnatomyBuilder::new().site::<VesselSegment>("c", at()?).id(),
            Space::Lumen,
        ),
        _ => (a.id(), Space::Lumen),
    };
    sc.boundary::<Water>("inflow", BoundaryDirection::IntoBody, site, space)?;
    if defect == Defect::InflowNamedTwice {
        sc.boundary::<Water>("inflow", BoundaryDirection::OutOfBody, b.id(), Space::Lumen)?;
    }
    if defect == Defect::LumenLeftOut {
        sc.leave_out(Space::Lumen, "defect");
    }
    sc.partial_volume(Measure::new(1.0)?)?;
    let body = assemble(sc, |mut b| {
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let e = cv.end_parameter::<Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
        let g =
            cv.edge_parameter::<_, Conductance<Water>>(ParameterKey::new("cv.g"), Admissible::nonnegative());
        let flow = cv.edge_kernel(|mut k| {
            let (up, dn) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
            let (up, dn, ue, de) = (
                k.volume(up),
                k.volume(dn),
                k.upstream_parameter(&e),
                k.downstream_parameter(&e),
            );
            let (up, dn) = (k.multiply(ue, up), k.multiply(de, dn));
            let (up, dn) = (
                k.as_dimension::<_, Pressure>(up),
                k.as_dimension::<_, Pressure>(dn),
            );
            let (hd, cond) = (k.subtract(up, dn), k.edge_parameter(&g));
            let f = k.conductance_flow(cond, hd);
            k.finish(f, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, flow);
        b.add(cv.finish());
        if defect != Defect::NoBoundaryScope {
            let (mut bd, ports) = b.boundary()?.parts();
            let nm = if defect == Defect::UnknownBoundaryName {
                "outflow"
            } else {
                "inflow"
            };
            let BoundaryRoute { route: pair, drive } = ports.route::<Water>(nm)?;
            if defect == Defect::BoundarySlotNamedLikeInflow {
                bd.state::<Dimensionless>("inflow", Admissible::finite());
            }
            let rate = bd.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, bd.every_mode(), wave)
            });
            bd.transfer(Transfer::new(&pair, rate));
            b.add(bd.finish());
        }
        b.compile()
    })?;
    Ok((a.id(), b.id(), body))
}

fn one_end(upstream: bool) -> Result<(SiteId, SiteId, CompiledBody), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", at()?),
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    let body = assemble(sc, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let e = cv.end_parameter::<Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
        let g =
            cv.edge_parameter::<_, Conductance<Water>>(ParameterKey::new("cv.g"), Admissible::nonnegative());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let flow = cv.edge_kernel(|mut k| {
            let el = if upstream {
                k.upstream_parameter(&e)
            } else {
                k.downstream_parameter(&e)
            };
            let amt = k.at_edge(&route.from_amount());
            let vol = k.volume(amt);
            let pr = k.multiply(el, vol);
            let (hd, cond) = (k.as_dimension::<_, Pressure>(pr), k.edge_parameter(&g));
            let f = k.conductance_flow(cond, hd);
            k.finish(f, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, flow);
        b.add(cv.finish());
        b.compile()
    })?;
    Ok((a.id(), b.id(), body))
}

#[test]
fn two_reservoir_incidence_elastance_bindings_sparsity_and_boundary_defects() -> Result<(), AdmissionError> {
    let (a, b, body) = reservoirs(Defect::None)?;
    let lum = |site| RowKind::Amount {
        site,
        space: Space::Lumen,
        species: Species::Water,
    };
    assert_eq!(
        body.rows().iter().map(Row::kind).collect::<Vec<_>>(),
        [lum(a), lum(b)]
    );
    assert_eq!(body.columns().len(), 2);
    let col = |orig| body.columns().iter().find(|c| c.origin() == orig).unwrap();
    let coeffs = |c: &Column| {
        (0..2)
            .map(|r| c.terms().iter().find(|t| t.0.index() == r).map_or(0, |t| t.1))
            .collect::<Vec<_>>()
    };
    let circ = col(law("CV", "circulation"));
    assert_eq!(
        (circ.context(), coeffs(circ), circ.receipt()),
        (Context::Edge { from: a, to: b }, vec![-1, 1], None)
    );
    let inf = col(law("Boundary", "inflow"));
    assert_eq!(
        (
            inf.context(),
            coeffs(inf),
            inf.receipt().map(|r| (r.boundary(), r.coefficient()))
        ),
        (Context::Body, vec![1, 0], Some(("inflow", -1)))
    );
    let basis: Vec<_> = body
        .conserved_basis()
        .combinations()
        .iter()
        .map(|c| {
            (
                c.book(),
                c.terms().iter().map(|t| (t.0.index(), t.1)).collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(basis, [(Book::Of(Species::Water), vec![(0, 1), (1, 1)])]);

    let net = Some(Binding::Network(Network::Vascular));
    let (ek, gk) = (ParameterKey::new("cv.e"), ParameterKey::new("cv.g"));
    let slots = |c: &CompiledBody| -> Vec<_> {
        c.parameters()
            .iter()
            .map(|s| (s.key(), s.binding(), s.default_binding()))
            .collect()
    };
    assert_eq!(
        slots(&body),
        [
            (ek, Binding::Site(a), net),
            (ek, Binding::Site(b), net),
            (gk, Binding::Edge { from: a, to: b }, net)
        ]
    );
    let fl_inst = body
        .instances()
        .iter()
        .find(|i| i.context() == Context::Edge { from: a, to: b })
        .unwrap();
    let mut read_p: Vec<usize> = fl_inst.parameters().iter().map(|id| id.index()).collect();
    read_p.sort_unstable();
    assert_eq!(read_p, [0, 1, 2]);

    let sp = body.sparsity();
    assert_eq!(sp.row_offsets(), [0, 2, 4]);
    assert_eq!(
        sp.unknowns().iter().map(|u| u.index()).collect::<Vec<_>>(),
        [0, 1, 0, 1]
    );
    let blocks: Vec<_> = body
        .blocks()
        .iter()
        .map(|bl| {
            (
                bl.rows().iter().map(|r| r.index()).collect::<Vec<_>>(),
                bl.rate_class().band(),
                bl.rate_class().maximum_ns(),
            )
        })
        .collect();
    assert_eq!(blocks, [(vec![0, 1], RateBand::Wave, 3_600_000_000_000)]);

    let ep = AdmissionError::Compile(CompileDefect::BoundaryEndpoint {
        law: law("Boundary", "inflow"),
    });
    for (d, want) in [
        (
            Defect::NoBoundaryScope,
            AdmissionError::Compile(CompileDefect::OmittedLaw {
                law: law("Boundary", "inflow"),
            }),
        ),
        (Defect::InflowIntoCells, ep),
        (Defect::InflowAtUndeclaredSite, ep),
        (
            Defect::InflowNamedTwice,
            AdmissionError::BoundaryNamedTwice { name: "inflow" },
        ),
        (
            Defect::UnknownBoundaryName,
            AdmissionError::UnknownBoundary { name: "outflow" },
        ),
        (
            Defect::BoundarySlotNamedLikeInflow,
            AdmissionError::Compile(CompileDefect::NamedTwice {
                law: law("Boundary", "inflow"),
            }),
        ),
        (
            Defect::LumenLeftOut,
            AdmissionError::Compile(CompileDefect::LeftOutTouched {
                law: law("Boundary", "inflow"),
                site: a,
                space: Space::Lumen,
            }),
        ),
    ] {
        assert_eq!(reservoirs(d).err(), Some(want));
    }

    for up in [true, false] {
        let (oa, ob, obody) = one_end(up)?;
        let st = if up { oa } else { ob };
        assert_eq!(
            slots(&obody),
            [
                (ek, Binding::Site(st), net),
                (gk, Binding::Edge { from: oa, to: ob }, net)
            ]
        );
    }
    Ok(())
}
