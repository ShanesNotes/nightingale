use ng_contract::*;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

const ROUTE: &str = "gut water";
const SECOND_ROUTE: &str = "second route";
const THIRD_ROUTE: &str = "third route";
const SENSOR: &str = "sensor";
const PRESSURE: &str = "enclosure_pressure";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    None,
    RouteOmitted,
    RouteUnserved,
    BoundaryLawOnHeldRoute,
    RouteUnknown,
    RouteOfTwoCards,
    SlotNamedLikeRoute,
    NoPressureLaw,
    TwoPressureLaws,
    CardNotHeld,
    SliceCardNamed,
    ThePressureOfAnotherCard,
    CellsUnheld,
    MovedSpaceHeld,
    ElasticEnclosure,
    RigidEnclosure,
    OtherValidity,
    OtherRoutes,
    OtherHolds,
    Reversed,
    LiverHoldsCells,
    LiverHoldsNothing,
    LiverAlsoHoldsCells,
    LiverHoldsEnclosureFluid,
    NamedCardListsItsFluid,
    PortNamesNoRoute,
    CellsLeftOut,
    FluidLeftOut,
    LiverReadsTheGutsDrive,
    OneRouteReadsAnother,
    OneRouteDiscardsAnothers,
    OnlyARowReadsTheDrive,
    ARowAlsoReadsTheDrive,
    RouteOutOfBody,
}

struct Sites {
    vessel: SiteId,
    bed: SiteId,
    belly: SiteId,
}

fn schema(defect: Defect) -> Result<(Schema, Sites), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let belly = map.site::<EnclosedSpace>("belly", at()?);
    for site in [vessel.id(), bed.id(), belly.id()] {
        map.contain(root.id(), site);
    }
    for (from, to) in [(vessel.id(), bed.id()), (bed.id(), vessel.id())] {
        map.connect(Network::Vascular, from, to);
    }
    let compliance = match defect {
        Defect::SliceCardNamed => Compliance::Held {
            card: Cardiovascular::CARD,
        },
        Defect::ThePressureOfAnotherCard => Compliance::Held {
            card: Respiratory::CARD,
        },
        Defect::ElasticEnclosure => Compliance::Elastic {
            elastance: ParameterKey::new("belly.elastance"),
            unstressed: ParameterKey::new("belly.unstressed"),
        },
        Defect::RigidEnclosure => Compliance::Rigid,
        _ => Compliance::Held {
            card: Gastrointestinal::CARD,
        },
    };
    map.enclose(&belly, &[bed.id()], compliance);
    let mut sc = Schema::new(map.finish()?)?;
    let dir = if defect == Defect::RouteOutOfBody {
        BoundaryDirection::OutOfBody
    } else {
        BoundaryDirection::IntoBody
    };
    sc.boundary::<Water>(ROUTE, dir, vessel.id(), Space::Lumen)?;
    if matches!(
        defect,
        Defect::ElasticEnclosure | Defect::RigidEnclosure | Defect::FluidLeftOut
    ) {
        sc.leave_out(Space::Fluid, "a bench whose enclosure no card holds");
    }
    if defect == Defect::CellsLeftOut {
        sc.leave_out(Space::Cells, "a bench with no cell water");
    }
    if matches!(
        defect,
        Defect::OneRouteReadsAnother | Defect::OneRouteDiscardsAnothers
    ) {
        for r in [SECOND_ROUTE, THIRD_ROUTE] {
            sc.boundary::<Water>(r, BoundaryDirection::IntoBody, vessel.id(), Space::Lumen)?;
        }
    }
    Ok((
        sc,
        Sites {
            vessel: vessel.id(),
            bed: bed.id(),
            belly: belly.id(),
        },
    ))
}

fn slow() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Hours, 3_600_000_000_000)
}

fn pressure_law<'b, S: OutsideSlice>(
    laws: &FragmentBuilder<'b, S>,
    held: &Parameter<'b, S, Pressure>,
) -> Result<PureKernel<'b, S, Pressure, EnclosedSpace>, AdmissionError> {
    let class = slow()?;
    Ok(laws.site_kernel(|mut k| {
        let val = k.parameter(held);
        k.finish(val, laws.every_mode(), class)
    }))
}

fn gut<'b>(body: &mut Assembly<'b>, defect: Defect) -> Result<(), AdmissionError> {
    let supplies = match defect {
        Defect::RouteOmitted => vec![],
        Defect::RouteUnknown => vec!["no such route"],
        Defect::OtherRoutes => vec![ROUTE, ROUTE],
        _ => vec![ROUTE],
    };
    let validity = if defect == Defect::OtherValidity {
        "another stand-in"
    } else {
        "a synthetic bench"
    };
    let holds = if defect == Defect::NamedCardListsItsFluid {
        vec![Space::Fluid]
    } else {
        vec![]
    };
    let (mut laws, ports) = body
        .hold(HeldDeclaration::<Gastrointestinal>::new(
            supplies, holds, validity,
        ))?
        .parts();
    let held = laws.parameter::<Pressure>(ParameterKey::new("gi.pressure"), Admissible::finite());
    if !matches!(
        defect,
        Defect::NoPressureLaw | Defect::ElasticEnclosure | Defect::RigidEnclosure
    ) {
        laws.define_at(&ports.enclosure_pressure, pressure_law(&laws, &held)?);
    }
    if defect == Defect::TwoPressureLaws {
        laws.define_at(&ports.enclosure_pressure, pressure_law(&laws, &held)?);
    }
    if defect == Defect::SlotNamedLikeRoute {
        laws.state::<Dimensionless>(ROUTE, Admissible::finite());
    }
    if defect != Defect::RouteUnserved {
        let name = if defect == Defect::PortNamesNoRoute {
            "no such route"
        } else {
            ROUTE
        };
        let BoundaryRoute { route, drive } = ports.route::<Water>(name)?;
        let class = slow()?;
        let rate = laws.kernel(|mut k| {
            let val = if defect == Defect::OnlyARowReadsTheDrive {
                k.zero::<Rate<Water>>()
            } else {
                k.read(&drive)
            };
            k.finish(val, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&route, rate));
        if matches!(
            defect,
            Defect::OnlyARowReadsTheDrive | Defect::ARowAlsoReadsTheDrive
        ) {
            let sensor = laws.algebraic::<Rate<Water>>(SENSOR, Admissible::finite());
            let residual = laws.kernel(|mut k| {
                let (seen, val) = (k.algebraic(&sensor), k.read(&drive));
                let gap = k.subtract(seen, val);
                k.finish(gap, laws.every_mode(), class)
            });
            laws.residual(&sensor, residual);
        }
    }
    body.add(laws.finish());
    Ok(())
}

fn cell_water<'b>(body: &mut Assembly<'b>, defect: Defect) -> Result<(), AdmissionError> {
    let holds = match defect {
        Defect::CellsUnheld | Defect::LiverHoldsCells => vec![],
        Defect::MovedSpaceHeld => vec![Space::Cells, Space::Plasma],
        Defect::OtherHolds => vec![Space::Cells, Space::Cells],
        _ => vec![Space::Cells],
    };
    let (laws, _ports) = body
        .hold(HeldDeclaration::<BloodChemistry>::new(
            vec![],
            holds,
            "a synthetic bench",
        ))?
        .parts();
    body.add(laws.finish());
    Ok(())
}

fn compiled(defect: Defect) -> Result<CompiledBody, AdmissionError> {
    assemble(schema(defect)?.0, |mut body| {
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let class = slow()?;
        let still = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let kf = fl.site_parameter::<CapillaryBed, Conductance<Water>>(
            ParameterKey::new("fl.kf"),
            Admissible::nonnegative(),
        );
        let flow = fl.site_kernel(|mut k| {
            let (z, out) = (k.zero::<Pressure>(), k.at_site(&ports.extravascular_pressure));
            let head = k.subtract(z, out);
            let g = k.site_parameter(&kf);
            let f = k.conductance_flow(g, head);
            k.finish(f, fl.every_mode(), class)
        });
        fl.transfer_at(&route, flow);
        body.add(fl.finish());
        if defect == Defect::Reversed {
            cell_water(&mut body, defect)?;
        }
        if defect != Defect::CardNotHeld {
            gut(&mut body, defect)?;
        }
        if defect != Defect::Reversed {
            cell_water(&mut body, defect)?;
        }
        match defect {
            Defect::BoundaryLawOnHeldRoute => {
                let (mut laws, ports) = body.boundary()?.parts();
                let BoundaryRoute { route, drive } = ports.route::<Water>(ROUTE)?;
                let rate = laws.kernel(|mut k| {
                    let v = k.read(&drive);
                    k.finish(v, laws.every_mode(), class)
                });
                laws.transfer(Transfer::new(&route, rate));
                body.add(laws.finish());
            }
            Defect::OneRouteReadsAnother => {
                let (mut laws, ports) = body.boundary()?.parts();
                let BoundaryRoute { route: second, .. } = ports.route::<Water>(SECOND_ROUTE)?;
                let BoundaryRoute { route: third, drive } = ports.route::<Water>(THIRD_ROUTE)?;
                for r in [&second, &third] {
                    let rate = laws.kernel(|mut k| {
                        let v = k.read(&drive);
                        k.finish(v, laws.every_mode(), class)
                    });
                    laws.transfer(Transfer::new(r, rate));
                }
                body.add(laws.finish());
            }
            Defect::OneRouteDiscardsAnothers => {
                let (mut laws, ports) = body.boundary()?.parts();
                let BoundaryRoute { route: second, .. } = ports.route::<Water>(SECOND_ROUTE)?;
                let BoundaryRoute { route: third, drive } = ports.route::<Water>(THIRD_ROUTE)?;
                let discarding = laws.kernel(|mut k| {
                    k.read(&drive);
                    let z = k.zero();
                    k.finish(z, laws.every_mode(), class)
                });
                laws.transfer(Transfer::new(&second, discarding));
                let own = laws.kernel(|mut k| {
                    let v = k.read(&drive);
                    k.finish(v, laws.every_mode(), class)
                });
                laws.transfer(Transfer::new(&third, own));
                body.add(laws.finish());
            }
            Defect::LiverReadsTheGutsDrive => {
                let (mut laws, ports) = body
                    .hold(HeldDeclaration::<Hepatic>::new(
                        vec![],
                        vec![],
                        "a synthetic bench",
                    ))?
                    .parts();
                let BoundaryRoute { drive, .. } = ports.route::<Water>(ROUTE)?;
                let tap = laws.algebraic::<Rate<Water>>(ROUTE, Admissible::finite());
                let residual = laws.kernel(|mut k| {
                    let (seen, val) = (k.algebraic(&tap), k.read(&drive));
                    let gap = k.subtract(seen, val);
                    k.finish(gap, laws.every_mode(), class)
                });
                laws.residual(&tap, residual);
                body.add(laws.finish());
            }
            Defect::RouteOfTwoCards => {
                let (laws, _) = body
                    .hold(HeldDeclaration::<Hepatic>::new(
                        vec![ROUTE],
                        vec![],
                        "a synthetic bench",
                    ))?
                    .parts();
                body.add(laws.finish());
            }
            Defect::LiverHoldsCells
            | Defect::LiverHoldsNothing
            | Defect::LiverAlsoHoldsCells
            | Defect::LiverHoldsEnclosureFluid => {
                let holds = match defect {
                    Defect::LiverHoldsNothing => vec![],
                    Defect::LiverHoldsEnclosureFluid => vec![Space::Fluid],
                    _ => vec![Space::Cells],
                };
                let (laws, _) = body
                    .hold(HeldDeclaration::<Hepatic>::new(
                        vec![],
                        holds,
                        "a synthetic bench",
                    ))?
                    .parts();
                body.add(laws.finish());
            }
            Defect::ThePressureOfAnotherCard => {
                let (mut laws, ports) = body
                    .hold(HeldDeclaration::<Respiratory>::new(
                        vec![],
                        vec![],
                        "a synthetic bench",
                    ))?
                    .parts();
                let held = laws.parameter::<Pressure>(ParameterKey::new("rs.pressure"), Admissible::finite());
                laws.define_at(&ports.enclosure_pressure, pressure_law(&laws, &held)?);
                body.add(laws.finish());
            }
            _ => {}
        }
        body.compile()
    })
}

fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}

fn refused(defect: Defect) -> AdmissionError {
    match compiled(defect) {
        Ok(c) => panic!("compiled to {:?}", c.model_hash()),
        Err(e) => e,
    }
}

fn defect(found: CompileDefect) -> AdmissionError {
    AdmissionError::Compile(found)
}
fn omitted(owner: &'static str, local: &'static str) -> AdmissionError {
    defect(CompileDefect::OmittedLaw {
        law: law(owner, local),
    })
}
fn unclaimed(owner: &'static str, local: &'static str) -> AdmissionError {
    defect(CompileDefect::UnclaimedLaw {
        law: law(owner, local),
    })
}
fn other_drive(owner: &'static str, local: &'static str, route: &'static str) -> AdmissionError {
    defect(CompileDefect::DriveOfAnotherRoute {
        law: law(owner, local),
        route,
    })
}
fn unk_bound(name: &'static str) -> AdmissionError {
    AdmissionError::UnknownBoundary { name }
}
fn no_enc_pr(space: SiteId) -> AdmissionError {
    defect(CompileDefect::NoEnclosurePressure {
        law: law("FL", "starling"),
        space,
    })
}
fn held_twice(cards: [&'static str; 2], site: SiteId, space: Space, species: Species) -> AdmissionError {
    defect(CompileDefect::PoolHeldTwice {
        cards,
        site,
        space,
        species,
    })
}
fn held_none(card: &'static str, space: Space, species: Option<Species>) -> AdmissionError {
    defect(CompileDefect::HeldNothing { card, space, species })
}
fn orphan(site: SiteId, space: Space) -> AdmissionError {
    defect(CompileDefect::OrphanPool { site, space })
}
fn one_body_schema() -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at()?);
    Schema::new(map.finish()?)
}

fn delivered(def: Defect) -> Result<(), InitializationFailure> {
    let body = compiled(def)?;
    let mut pkt = ParameterPacket::<SyntheticFixture>::new();
    pkt.synthetic(
        ParameterKey::new("gi.pressure"),
        Binding::Body,
        Measure::<Pressure>::new(3.0)?,
        "s",
    )?;
    pkt.synthetic(
        ParameterKey::new("fl.kf"),
        Binding::Class(Class::CapillaryBed),
        Measure::<Conductance<Water>>::new(1.0)?,
        "s",
    )?;
    for row in body.rows() {
        match row.kind() {
            RowKind::Algebraic(Slot { law, .. }) if law.local == SENSOR => {
                pkt.start(row.kind(), Measure::<Rate<Water>>::new(0.0)?, "s")?
            }
            RowKind::Algebraic(_) => pkt.start(row.kind(), Measure::<Pressure>::new(3.0)?, "s")?,
            kind => pkt.start(kind, Measure::<Water>::new(1.0)?, "s")?,
        }
    }
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"held delivery")),
        SimTime::from_ns(1_000_000_000),
        BoundaryInput::Water(WaterDelivery {
            boundary: ROUTE,
            amount: Measure::new(1.0)?,
            ends: SimTime::from_ns(2_000_000_000),
        }),
    );
    body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(vec![ev])?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    Ok(())
}

#[test]
fn a_held_route_its_declaration_omits_is_refused_at_compile() {
    assert_eq!(refused(Defect::RouteOmitted), unclaimed("GI", ROUTE));
}

#[test]
fn a_pool_no_law_moves_and_no_declaration_holds_is_an_orphan() -> Result<(), AdmissionError> {
    let (_, sites) = schema(Defect::None)?;
    assert_eq!(refused(Defect::CellsUnheld), orphan(sites.bed, Space::Cells));
    Ok(())
}

#[test]
fn a_space_a_law_moves_cannot_be_held() -> Result<(), AdmissionError> {
    let (_, sites) = schema(Defect::None)?;
    assert_eq!(
        refused(Defect::MovedSpaceHeld),
        defect(CompileDefect::HeldPoolMoved {
            card: "BC",
            site: sites.bed,
            space: Space::Plasma
        })
    );
    Ok(())
}

#[test]
fn held_defects_enclosures_deliveries_and_ledger_basis() -> Result<(), InitializationFailure> {
    use {Defect::*, Space::*, Species as Sp};
    let (_, sites) = schema(Defect::None)?;
    let cases: &[(Defect, AdmissionError)] = &[
        (RouteUnserved, omitted("GI", ROUTE)),
        (BoundaryLawOnHeldRoute, unclaimed("Boundary", ROUTE)),
        (LiverReadsTheGutsDrive, other_drive("HP", ROUTE, ROUTE)),
        (
            OneRouteReadsAnother,
            other_drive("Boundary", SECOND_ROUTE, THIRD_ROUTE),
        ),
        (
            OneRouteDiscardsAnothers,
            other_drive("Boundary", SECOND_ROUTE, THIRD_ROUTE),
        ),
        (RouteUnknown, unk_bound("no such route")),
        (PortNamesNoRoute, unk_bound("no such route")),
        (
            RouteOfTwoCards,
            AdmissionError::BoundaryNamedTwice { name: ROUTE },
        ),
        (
            SlotNamedLikeRoute,
            defect(CompileDefect::NamedTwice {
                law: law("GI", ROUTE),
            }),
        ),
        (NoPressureLaw, omitted("GI", PRESSURE)),
        (CardNotHeld, omitted("GI", PRESSURE)),
        (SliceCardNamed, omitted("CV", PRESSURE)),
        (ThePressureOfAnotherCard, unclaimed("GI", PRESSURE)),
        (ElasticEnclosure, no_enc_pr(sites.belly)),
        (RigidEnclosure, no_enc_pr(sites.belly)),
        (
            LiverAlsoHoldsCells,
            held_twice(["BC", "HP"], sites.bed, Cells, Sp::Water),
        ),
        (
            LiverHoldsEnclosureFluid,
            held_twice(["GI", "HP"], sites.belly, Fluid, Sp::Water),
        ),
        (CellsLeftOut, held_none("BC", Cells, Option::None)),
        (FluidLeftOut, held_none("GI", Fluid, Option::None)),
    ];
    for &(def, ref expected) in cases {
        assert_eq!(&refused(def), expected, "{def:?}");
    }
    assert!(matches!(
        refused(TwoPressureLaws),
        AdmissionError::Compile(CompileDefect::SecondOwner { law: l, .. }) if l == law("GI", PRESSURE)
    ));
    compiled(LiverHoldsCells)?;
    compiled(NamedCardListsItsFluid)?;

    let twice = assemble(schema(Defect::None)?.0, |mut body| {
        body.hold(HeldDeclaration::<Hepatic>::new(vec![], vec![], "s"))?;
        body.hold(HeldDeclaration::<Hepatic>::new(vec![], vec![], "s"))?;
        body.compile()
    });
    assert_eq!(
        twice.map(|b| b.model_hash()),
        Err(AdmissionError::ScopeIssuedTwice { owner: "HP" })
    );

    let plain_def = assemble(one_body_schema()?, |mut body| {
        let (mut laws, ports) = body
            .hold(HeldDeclaration::<Hepatic>::new(vec![], vec![], "s"))?
            .parts();
        laws.algebraic::<Pressure>(PRESSURE, Admissible::finite());
        let held = laws.site_parameter::<EnclosedSpace, Pressure>(
            ParameterKey::new("hp.pressure"),
            Admissible::finite(),
        );
        let class = slow()?;
        let val = laws.site_kernel(|mut k| {
            let v = k.site_parameter(&held);
            k.finish(v, laws.every_mode(), class)
        });
        laws.define_at(&ports.enclosure_pressure, val);
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(plain_def.err(), Some(unclaimed("HP", PRESSURE)));

    let no_lumen_res = assemble(one_body_schema()?, |mut body| {
        let (laws, _) = body
            .hold(HeldDeclaration::<Hepatic>::new(vec![], vec![Lumen], "s"))?
            .parts();
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(no_lumen_res.err(), Some(held_none("HP", Lumen, Option::None)));

    delivered(Defect::None)?;
    delivered(ARowAlsoReadsTheDrive)?;
    assert_eq!(
        delivered(OnlyARowReadsTheDrive).err(),
        Some(InitializationFailure::Admission(AdmissionError::DriveNotRead {
            name: ROUTE
        }))
    );

    let ok_body = compiled(Defect::None)?;
    let amt_row = |site, space| {
        ok_body
            .rows()
            .iter()
            .find(|r| {
                r.kind()
                    == RowKind::Amount {
                        site,
                        space,
                        species: Sp::Water,
                    }
            })
            .map(Row::id)
    };
    let col = ok_body.columns().iter().find(|c| c.receipt().is_some()).unwrap();
    assert_eq!(col.origin(), law("GI", ROUTE));
    assert_eq!(
        col.terms().first().copied(),
        amt_row(sites.vessel, Lumen).map(|r| (r, 1))
    );
    assert_eq!(col.receipt().map(|r| r.boundary()), Some(ROUTE));

    for (site, space) in [(sites.bed, Cells), (sites.belly, Fluid)] {
        let row = amt_row(site, space).unwrap();
        assert!(
            ok_body
                .conserved_basis()
                .combinations()
                .iter()
                .any(|s| s.terms() == [(row, 1)])
        );
        assert!(
            !ok_body
                .columns()
                .iter()
                .any(|c| c.terms().iter().any(|t| t.0 == row))
        );
    }
    assert_eq!(ok_body.held().collect::<Vec<_>>(), ["BC", "GI"]);

    let out_of = compiled(RouteOutOfBody)?;
    let crossing = |b: &CompiledBody| {
        b.conserved_basis()
            .coverage()
            .held_routes()
            .iter()
            .map(|r| (r.name(), r.forward()))
            .collect::<Vec<_>>()
    };
    assert_eq!(crossing(&ok_body), [(ROUTE, BoundaryDirection::IntoBody)]);
    assert_eq!(crossing(&out_of), [(ROUTE, BoundaryDirection::OutOfBody)]);
    assert_eq!(
        ok_body.conserved_basis().combinations(),
        out_of.conserved_basis().combinations()
    );
    assert_ne!(
        ok_body.conserved_basis().digest(),
        out_of.conserved_basis().digest()
    );

    let base_hash = ok_body.model_hash();
    assert_ne!(compiled(OtherValidity)?.model_hash(), base_hash);
    for eq_def in [OtherRoutes, OtherHolds, Reversed] {
        assert_eq!(compiled(eq_def)?.model_hash(), base_hash);
    }
    assert_ne!(
        compiled(LiverHoldsCells)?.model_hash(),
        compiled(LiverHoldsNothing)?.model_hash()
    );

    let mut enc_map = AnatomyBuilder::new();
    let (root, vessel) = (
        enc_map.site::<TissueSite>("body", at()?),
        enc_map.site::<VesselSegment>("vessel", at()?),
    );
    let [inner_bed, open_bed] =
        ["inner bed", "open bed"].map(|k| enc_map.site::<CapillaryBed>(k, at().unwrap()));
    let [outer, inner] = ["outer", "inner"].map(|k| enc_map.site::<EnclosedSpace>(k, at().unwrap()));
    for s in [vessel.id(), inner_bed.id(), open_bed.id(), outer.id(), inner.id()] {
        enc_map.contain(root.id(), s);
    }
    for b in [inner_bed.id(), open_bed.id()] {
        enc_map.connect(Network::Vascular, vessel.id(), b);
        enc_map.connect(Network::Vascular, b, vessel.id());
    }
    enc_map.enclose(&outer, &[inner.id()], Compliance::Rigid);
    enc_map.enclose(
        &inner,
        &[inner_bed.id()],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );
    let mut enc_sc = Schema::new(enc_map.finish()?)?;
    enc_sc.leave_out(Lumen, "bench");
    enc_sc.leave_out(Cells, "bench");
    let enc_body = assemble(enc_sc, |mut body| {
        let (mut laws, ports) = body
            .hold(HeldDeclaration::<Respiratory>::new(vec![], vec![Fluid], "s"))?
            .parts();
        let held = laws.parameter::<Pressure>(ParameterKey::new("rs.pressure"), Admissible::finite());
        laws.define_at(&ports.enclosure_pressure, pressure_law(&laws, &held)?);
        body.add(laws.finish());
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let class = slow()?;
        let flow = fl.site_kernel(|mut k| {
            let (out, g) = (
                k.at_site(&ports.extravascular_pressure),
                k.zero::<Conductance<Water>>(),
            );
            let f = k.conductance_flow(g, out);
            k.finish(f, fl.every_mode(), class)
        });
        fl.transfer_at(&route, flow);
        body.add(fl.finish());
        body.compile()
    })?;
    let unk = |kind: RowKind| {
        enc_body
            .rows()
            .iter()
            .find(|r| r.kind() == kind)
            .unwrap()
            .unknown()
    };
    let pr_unk = unk(RowKind::Algebraic(Slot {
        law: law("RS", PRESSURE),
        at: Context::Site(inner.id()),
    }));
    let reads_pr = |site| {
        let at_idx = unk(RowKind::Amount {
            site,
            space: Interstitium,
            species: Sp::Water,
        })
        .index();
        let sp = enc_body.sparsity();
        sp.unknowns()[sp.row_offsets()[at_idx]..sp.row_offsets()[at_idx + 1]].contains(&pr_unk)
    };
    assert!(reads_pr(inner_bed.id()) && !reads_pr(open_bed.id()));

    let mut f_map = AnatomyBuilder::new();
    let (f_root, chest) = (
        f_map.site::<TissueSite>("body", at()?),
        f_map.site::<EnclosedSpace>("chest", at()?),
    );
    f_map.contain(f_root.id(), chest.id());
    f_map.enclose(
        &chest,
        &[],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );
    let f_body = assemble(Schema::new(f_map.finish()?)?, |mut body| {
        let (mut laws, ports) = body
            .hold(HeldDeclaration::<Respiratory>::new(vec![], vec![], "s"))?
            .parts();
        let mean = laws.parameter::<Pressure>(ParameterKey::new("rs.pressure"), Admissible::finite());
        let breath = laws.forcing(
            "breath",
            ParameterKey::new("rs.period"),
            ParameterKey::new("rs.amplitude"),
        );
        let class = slow()?;
        let pr = laws.site_kernel(|mut k| {
            let (m, b) = (k.parameter(&mean), k.forcing(&breath));
            let v = k.scale(m, b);
            k.finish(v, laws.every_mode(), class)
        });
        laws.define_at(&ports.enclosure_pressure, pr);
        body.add(laws.finish());
        body.compile()
    })?;
    assert_eq!(f_body.programs().len(), 1);
    Ok(())
}

fn three_beds() -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    map.contain(root.id(), vessel.id());
    for (key, tissue) in [
        ("muscle bed", Tissue::Muscle),
        ("fat bed", Tissue::Fat),
        ("brain bed", Tissue::Brain),
    ] {
        let bed = map.site::<CapillaryBed>(key, at()?);
        map.contain(root.id(), bed.id());
        map.serves(&bed, tissue);
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
    }
    let mut sc = Schema::new(map.finish()?)?;
    for sp in [Space::Lumen, Space::Plasma, Space::Interstitium] {
        sc.leave_out(sp, "a bench of cells");
    }
    sc.carry::<Potassium, CapillaryBed>(Space::Cells);
    sc.carry::<CellAnion, CapillaryBed>(Space::Cells);
    Ok(sc)
}

fn bed_at(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<CapillaryBed>(key, at()?).id())
}

fn held_by(
    cards: impl for<'b> FnOnce(&mut Assembly<'b>) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    assemble(three_beds()?, |mut body| {
        cards(&mut body)?;
        body.compile()
    })
}

fn hold<S: OutsideSlice>(
    body: &mut Assembly<'_>,
    declaration: HeldDeclaration<S>,
) -> Result<(), AdmissionError> {
    let (laws, _) = body.hold(declaration)?.parts();
    body.add(laws.finish());
    Ok(())
}

fn bc() -> HeldDeclaration<BloodChemistry> {
    HeldDeclaration::new(vec![], vec![], "a synthetic bench")
}

fn mt() -> HeldDeclaration<Metabolism> {
    HeldDeclaration::new(vec![], vec![], "a synthetic bench")
}

fn water_and_anion() -> HeldDeclaration<BloodChemistry> {
    bc().pool::<Water, CapillaryBed>(Space::Cells)
        .pool::<CellAnion, CapillaryBed>(Space::Cells)
}

#[test]
fn a_hold_by_species_holds_that_species_and_leaves_the_others_of_its_space_orphaned()
-> Result<(), AdmissionError> {
    let each = held_by(|b| hold(b, water_and_anion().pool::<Potassium, CapillaryBed>(Space::Cells)))?;
    assert_eq!(each.conserved_basis().coverage().pools().len(), 9);
    assert!(
        each.conserved_basis()
            .coverage()
            .pools()
            .iter()
            .all(|p| p.card() == "BC")
    );
    assert_eq!(
        held_by(|b| hold(b, water_and_anion())).err(),
        Some(orphan(bed_at("brain bed")?, Space::Cells))
    );
    Ok(())
}

#[test]
fn a_hold_by_site_set_holds_its_species_only_at_the_sites_of_its_set() -> Result<(), AdmissionError> {
    assert_eq!(
        held_by(|b| hold(b, water_and_anion().pool::<Potassium, Beds<Muscle>>(Space::Cells))).err(),
        Some(orphan(bed_at("brain bed")?, Space::Cells))
    );
    let disjoint = held_by(|b| {
        hold(
            b,
            water_and_anion().pool::<Potassium, Besides<Muscle>>(Space::Cells),
        )?;
        hold(b, mt().pool::<Potassium, Beds<Muscle>>(Space::Cells))
    })?;
    let mut holders: Vec<_> = disjoint
        .conserved_basis()
        .coverage()
        .pools()
        .iter()
        .filter_map(|p| match disjoint.rows()[p.row().index()].kind() {
            RowKind::Amount {
                site,
                species: Species::Potassium,
                ..
            } => Some((p.card(), site)),
            _ => None,
        })
        .collect();
    holders.sort_unstable_by_key(|h| h.1.key());
    assert_eq!(
        holders,
        [
            ("BC", bed_at("brain bed")?),
            ("BC", bed_at("fat bed")?),
            ("MT", bed_at("muscle bed")?)
        ]
    );

    let manifest = held_by(|b| {
        hold(
            b,
            bc().pool::<CellAnion, CapillaryBed>(Space::Cells)
                .pool::<Potassium, Besides<Muscle>>(Space::Cells)
                .pool::<Water, CapillaryBed>(Space::Cells),
        )?;
        hold(b, mt().pool::<Potassium, Beds<Muscle>>(Space::Cells))
    })?;
    let cards: Vec<_> = manifest
        .conserved_basis()
        .coverage()
        .declarations()
        .iter()
        .map(|c| {
            (
                c.card(),
                c.spaces().to_vec(),
                c.species()
                    .iter()
                    .map(|h| (h.space(), h.species(), h.sites()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        cards,
        [
            (
                "BC",
                vec![],
                vec![
                    (Space::Cells, Species::Water, CapillaryBed::SET),
                    (Space::Cells, Species::Potassium, Besides::<Muscle>::SET),
                    (Space::Cells, Species::CellAnion, CapillaryBed::SET),
                ],
            ),
            (
                "MT",
                vec![],
                vec![(Space::Cells, Species::Potassium, Beds::<Muscle>::SET)]
            ),
        ]
    );
    Ok(())
}

#[test]
fn two_cards_cannot_hold_one_species_where_their_site_sets_overlap() -> Result<(), AdmissionError> {
    let found = held_by(|b| {
        hold(b, water_and_anion().pool::<Potassium, CapillaryBed>(Space::Cells))?;
        hold(b, mt().pool::<Potassium, Beds<Muscle>>(Space::Cells))
    });
    assert_eq!(
        found.err(),
        Some(held_twice(
            ["BC", "MT"],
            bed_at("muscle bed")?,
            Space::Cells,
            Species::Potassium
        ))
    );
    Ok(())
}

#[test]
fn a_species_hold_cannot_share_a_pool_with_another_cards_whole_space_hold_in_either_order()
-> Result<(), AdmissionError> {
    let bc_whole = held_by(|b| {
        hold(
            b,
            HeldDeclaration::<BloodChemistry>::new(vec![], vec![Space::Cells], "a synthetic bench"),
        )?;
        hold(b, mt().pool::<Potassium, Beds<Muscle>>(Space::Cells))
    });
    let mt_whole = held_by(|b| {
        hold(b, bc().pool::<Potassium, Beds<Muscle>>(Space::Cells))?;
        hold(
            b,
            HeldDeclaration::<Metabolism>::new(vec![], vec![Space::Cells], "a synthetic bench"),
        )
    });
    let twice = Some(held_twice(
        ["BC", "MT"],
        bed_at("muscle bed")?,
        Space::Cells,
        Species::Potassium,
    ));
    assert_eq!(bc_whole.err(), twice);
    assert_eq!(mt_whole.err(), twice);
    Ok(())
}

#[test]
fn a_species_hold_that_names_no_pool_is_refused_and_named() {
    let every = || water_and_anion().pool::<Potassium, CapillaryBed>(Space::Cells);
    let nothing = |space, sp| Some(held_none("BC", space, Some(sp)));
    assert_eq!(
        held_by(|b| hold(b, every().pool::<Iron, CapillaryBed>(Space::Cells))).err(),
        nothing(Space::Cells, Species::Iron)
    );
    assert_eq!(
        held_by(|b| hold(b, every().pool::<Potassium, Beds<Liver>>(Space::Cells))).err(),
        nothing(Space::Cells, Species::Potassium)
    );
    assert_eq!(
        held_by(|b| hold(b, every().pool::<Potassium, CapillaryBed>(Space::Plasma))).err(),
        nothing(Space::Plasma, Species::Potassium)
    );
}

#[test]
fn a_species_hold_written_twice_seals_as_one() -> Result<(), AdmissionError> {
    let once = held_by(|b| hold(b, water_and_anion().pool::<Potassium, CapillaryBed>(Space::Cells)))?;
    let twice = held_by(|b| {
        hold(
            b,
            water_and_anion()
                .pool::<Potassium, CapillaryBed>(Space::Cells)
                .pool::<Potassium, CapillaryBed>(Space::Cells),
        )
    })?;
    assert_eq!(once.model_hash(), twice.model_hash());
    Ok(())
}

#[test]
fn the_model_hash_seals_each_species_hold_and_not_the_order_they_are_written_in() -> Result<(), AdmissionError>
{
    let written = held_by(|b| hold(b, water_and_anion().pool::<Potassium, CapillaryBed>(Space::Cells)))?;
    let reversed = held_by(|b| {
        hold(
            b,
            bc().pool::<Potassium, CapillaryBed>(Space::Cells)
                .pool::<CellAnion, CapillaryBed>(Space::Cells)
                .pool::<Water, CapillaryBed>(Space::Cells),
        )
    })?;
    assert_eq!(written.model_hash(), reversed.model_hash());
    let by_muscle = held_by(|b| {
        hold(
            b,
            water_and_anion().pool::<Potassium, Besides<Muscle>>(Space::Cells),
        )?;
        hold(b, mt().pool::<Potassium, Beds<Muscle>>(Space::Cells))
    })?;
    let by_fat = held_by(|b| {
        hold(b, water_and_anion().pool::<Potassium, Besides<Fat>>(Space::Cells))?;
        hold(b, mt().pool::<Potassium, Beds<Fat>>(Space::Cells))
    })?;
    assert_eq!(
        by_muscle.conserved_basis().combinations(),
        by_fat.conserved_basis().combinations()
    );
    assert_ne!(by_muscle.model_hash(), by_fat.model_hash());
    Ok(())
}
