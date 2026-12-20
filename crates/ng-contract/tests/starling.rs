use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

struct Beds {
    schema: Schema,
    a: SiteId,
    b: SiteId,
    vessel: SiteId,
    space: SiteId,
}

fn beds() -> Result<Beds, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<CapillaryBed>("a", at()?);
    let b = map.site::<CapillaryBed>("b", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let space = map.site::<EnclosedSpace>("space", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    let nerve = map.site::<NerveSegment>("nerve", at()?);
    for site in [a.id(), b.id(), vessel.id(), space.id(), junction.id(), nerve.id()] {
        map.contain(root.id(), site);
    }
    for (from, to) in [(vessel.id(), a.id()), (a.id(), b.id()), (b.id(), vessel.id())] {
        map.connect(Network::Vascular, from, to);
    }
    map.enclose(&space, &[b.id()], Compliance::Rigid);
    map.served_by(a.id(), &nerve, Afferent::Stretch);
    Ok(Beds {
        schema: Schema::new(map.finish()?)?,
        a: a.id(),
        b: b.id(),
        vessel: vessel.id(),
        space: space.id(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    None,
    CellsModeled,
    LumenModeled,
    FluidModeled,
    NothingLeftOut,
    InterstitiumLeftOut,
    NoPartialVolume,
    NoStarlingLaw,
    SlotNamedLikeRoute,
    ParameterInTwoContexts,
}

fn starling(defect: Defect) -> Result<CompiledBody, AdmissionError> {
    let mut schema = beds()?.schema;
    if defect != Defect::NoPartialVolume {
        schema.partial_volume(Measure::new(1.0)?)?;
    }
    for (space, reason, modeled) in [
        (
            Space::Cells,
            "no cell-water law in this bench",
            Defect::CellsModeled,
        ),
        (
            Space::Lumen,
            "no circulation law in this bench",
            Defect::LumenModeled,
        ),
        (
            Space::Fluid,
            "no enclosure law in this bench",
            Defect::FluidModeled,
        ),
    ] {
        if defect != modeled && defect != Defect::NothingLeftOut {
            schema.leave_out(space, reason);
        }
    }
    if defect == Defect::InterstitiumLeftOut {
        schema.leave_out(Space::Interstitium, "a defect: the Starling law moves it");
    }
    assemble(schema, |mut body| {
        let (mut laws, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut laws);
        let e =
            laws.site_parameter::<CapillaryBed, Elastance>(ParameterKey::new("fl.e"), Admissible::positive());
        let kf = laws.site_parameter::<CapillaryBed, Conductance<Water>>(
            ParameterKey::new("fl.kf"),
            Admissible::nonnegative(),
        );
        match defect {
            Defect::SlotNamedLikeRoute => {
                laws.state::<Dimensionless>("starling", Admissible::finite());
            }
            Defect::ParameterInTwoContexts => {
                laws.parameter::<Conductance<Water>>(ParameterKey::new("fl.kf"), Admissible::nonnegative());
            }
            _ => {}
        }
        let minutes = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
        let filtration = laws.site_kernel(|mut k| {
            let (plasma, interstitial) = (k.at_site(&route.from_amount()), k.at_site(&route.to_amount()));
            let (pv, iv) = (k.volume(plasma), k.volume(interstitial));
            let (pe, ie) = (k.site_parameter(&e), k.site_parameter(&e));
            let (inside, outside) = (k.multiply(pe, pv), k.multiply(ie, iv));
            let inside = k.as_dimension::<_, Pressure>(inside);
            let outside = k.as_dimension::<_, Pressure>(outside);
            let head = k.subtract(inside, outside);
            let g = k.site_parameter(&kf);
            let flow = k.conductance_flow(g, head);
            k.finish(flow, laws.every_mode(), minutes)
        });
        if defect != Defect::NoStarlingLaw {
            laws.transfer_at(&route, filtration);
        }
        body.add(laws.finish());
        body.compile()
    })
}

fn looped(lumen: Option<&'static str>, reads_amount: bool) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    map.contain(root.id(), vessel.id());
    map.connect(Network::Vascular, vessel.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    if let Some(reason) = lumen {
        schema.leave_out(Space::Lumen, reason);
    }
    assemble(schema, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("cv.speed"), Admissible::nonnegative());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let rate = laws.edge_kernel(|mut k| {
            let rate = if reads_amount {
                let (empty, held, pace) = (
                    k.zero::<Water>(),
                    k.at_edge(&route.from_amount()),
                    k.parameter(&speed),
                );
                k.relax(empty, held, pace)
            } else {
                k.zero::<Rate<Water>>()
            };
            k.finish(rate, laws.every_mode(), wave)
        });
        laws.transfer_along(&route, rate);
        body.add(laws.finish());
        body.compile()
    })
}

#[derive(Clone, Copy)]
enum Declared {
    Reflected,
    Membrane,
    Unreflected,
    WaterReflected,
    WaterMembrane,
}

fn albumin_wall(declared: Declared) -> Result<ModelHash, AdmissionError> {
    let mut schema = beds()?.schema;
    schema.partial_volume(Measure::new(1.0)?)?;
    for space in [Space::Plasma, Space::Interstitium] {
        schema.carry::<Albumin, CapillaryBed>(space);
    }
    for space in [Space::Cells, Space::Lumen, Space::Fluid] {
        schema.leave_out(space, "the Starling wall alone");
    }
    let compiled = assemble(schema, |mut body| {
        let (mut laws, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut laws);
        let (kf, sigma) = (
            ParameterKey::new("fl.kf"),
            ParameterKey::new("fl.albumin-reflection"),
        );
        let (conductance, reflection) = match declared {
            Declared::Reflected => (
                laws.site_parameter::<CapillaryBed, Conductance<Water>>(kf, Admissible::positive()),
                laws.reflect::<Albumin>(&route, sigma),
            ),
            Declared::Membrane => {
                let wall = laws.membrane::<_, _, Albumin, Conductance<Water>>(&route, kf, sigma);
                (wall.conductance, wall.reflection)
            }
            Declared::Unreflected => (
                laws.site_parameter::<CapillaryBed, Conductance<Water>>(kf, Admissible::positive()),
                laws.site_parameter::<CapillaryBed, Dimensionless>(sigma, Admissible::unit_interval()),
            ),
            Declared::WaterReflected => (
                laws.site_parameter::<CapillaryBed, Conductance<Water>>(kf, Admissible::positive()),
                laws.reflect::<Water>(&route, sigma),
            ),
            Declared::WaterMembrane => {
                let wall = laws.membrane::<_, _, Water, Conductance<Water>>(&route, kf, sigma);
                (wall.conductance, wall.reflection)
            }
        };
        let e =
            laws.site_parameter::<CapillaryBed, Elastance>(ParameterKey::new("fl.e"), Admissible::positive());
        let minutes = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
        let filtration = laws.site_kernel(|mut k| {
            let (plasma, interstitial) = (k.at_site(&route.from_amount()), k.at_site(&route.to_amount()));
            let (pv, iv) = (k.volume(plasma), k.volume(interstitial));
            let (pe, ie) = (k.site_parameter(&e), k.site_parameter(&e));
            let inside = k.multiply(pe, pv);
            let outside = k.multiply(ie, iv);
            let inside = k.as_dimension::<_, Pressure>(inside);
            let outside = k.as_dimension::<_, Pressure>(outside);
            let head = k.subtract(inside, outside);
            let s = k.site_parameter(&reflection);
            let held = k.scale(head, s);
            let g = k.site_parameter(&conductance);
            let flow = k.conductance_flow(g, held);
            k.finish(flow, laws.every_mode(), minutes)
        });
        laws.transfer_at(&route, filtration);
        body.add(laws.finish());
        body.compile()
    })?;
    Ok(compiled.model_hash())
}

#[test]
fn starling_valid_layout_parameters_and_sparsity() -> Result<(), AdmissionError> {
    let Beds { a, b, .. } = beds()?;
    let compiled = starling(Defect::None)?;
    let amount = |site, space| RowKind::Amount {
        site,
        space,
        species: Species::Water,
    };
    let kinds: Vec<RowKind> = compiled.rows().iter().map(Row::kind).collect();
    assert_eq!(
        kinds,
        [
            amount(a, Space::Plasma),
            amount(a, Space::Interstitium),
            amount(b, Space::Plasma),
            amount(b, Space::Interstitium),
        ]
    );
    let fl_starling = LawName {
        owner: "FL",
        local: "starling",
    };
    let cols: Vec<_> = compiled
        .columns()
        .iter()
        .map(|c| (c.origin(), c.context()))
        .collect();
    assert_eq!(
        cols,
        [(fl_starling, Context::Site(a)), (fl_starling, Context::Site(b))]
    );
    let amounts = compiled
        .rows()
        .iter()
        .take_while(|r| matches!(r.kind(), RowKind::Amount { .. }))
        .count();
    let incidence: Vec<Vec<i64>> = (0..amounts)
        .map(|r| {
            compiled
                .columns()
                .iter()
                .map(|c| c.terms().iter().find(|t| t.0.index() == r).map_or(0, |t| t.1))
                .collect()
        })
        .collect();
    assert_eq!(incidence, [[-1, 0], [1, 0], [0, -1], [0, 1]]);
    let basis: Vec<_> = compiled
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
    assert_eq!(
        basis,
        [
            (Book::Of(Species::Water), vec![(0, 1), (1, 1)]),
            (Book::Of(Species::Water), vec![(2, 1), (3, 1)]),
        ]
    );

    assert_eq!(compiled.programs().len(), 1);
    let instances = compiled.instances();
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0].program(), instances[1].program());
    let contexts: Vec<_> = instances.iter().map(Instance::context).collect();
    assert_eq!(contexts, [Context::Site(a), Context::Site(b)]);
    let targets: Vec<_> = instances
        .iter()
        .map(|i| match i.target() {
            Target::Column(c) => Some(c.index()),
            Target::Row(_) => None,
        })
        .collect();
    assert_eq!(targets, [Some(0), Some(1)]);
    for (instance, site) in instances.iter().zip([a, b]) {
        let mut read: Vec<_> = instance
            .parameters()
            .iter()
            .map(|id| {
                let slot = &compiled.parameters()[id.index()];
                (slot.key(), slot.binding())
            })
            .collect();
        read.sort_unstable();
        assert_eq!(
            read,
            [
                (ParameterKey::new("fl.e"), Binding::Site(site)),
                (ParameterKey::new("fl.kf"), Binding::Site(site)),
            ]
        );
    }

    let bed_cls = Some(Binding::Class(Class::CapillaryBed));
    let (e, kf) = (ParameterKey::new("fl.e"), ParameterKey::new("fl.kf"));
    let slots: Vec<_> = compiled
        .parameters()
        .iter()
        .map(|s| (s.key(), s.binding(), s.default_binding(), s.admissible()))
        .collect();
    assert_eq!(
        slots,
        [
            (e, Binding::Site(a), bed_cls, AdmissibleSet::Positive),
            (e, Binding::Site(b), bed_cls, AdmissibleSet::Positive),
            (kf, Binding::Site(a), bed_cls, AdmissibleSet::Nonnegative),
            (kf, Binding::Site(b), bed_cls, AdmissibleSet::Nonnegative),
        ]
    );

    let sparsity = compiled.sparsity();
    assert_eq!(sparsity.row_offsets(), [0, 2, 4, 6, 8]);
    let sp_unknowns: Vec<_> = sparsity.unknowns().iter().map(|u| u.index()).collect();
    assert_eq!(sp_unknowns, [0, 1, 0, 1, 2, 3, 2, 3]);
    let blks: Vec<_> = compiled
        .blocks()
        .iter()
        .map(|b| {
            (
                b.rows().iter().map(|r| r.index()).collect::<Vec<_>>(),
                b.rate_class().band(),
            )
        })
        .collect();
    assert_eq!(
        blks,
        [(vec![0, 1], RateBand::Minutes), (vec![2, 3], RateBand::Minutes)]
    );
    Ok(())
}

#[test]
fn starling_defects_partial_volume_and_self_loop_rules() -> Result<(), AdmissionError> {
    let Beds { a, vessel, space, .. } = beds()?;
    let fl_starling = LawName {
        owner: "FL",
        local: "starling",
    };
    let cases: &[(Defect, CompileDefect)] = &[
        (
            Defect::NothingLeftOut,
            CompileDefect::OrphanPool {
                site: a,
                space: Space::Cells,
            },
        ),
        (
            Defect::CellsModeled,
            CompileDefect::OrphanPool {
                site: a,
                space: Space::Cells,
            },
        ),
        (
            Defect::LumenModeled,
            CompileDefect::OrphanPool {
                site: vessel,
                space: Space::Lumen,
            },
        ),
        (
            Defect::FluidModeled,
            CompileDefect::OrphanPool {
                site: space,
                space: Space::Fluid,
            },
        ),
        (
            Defect::InterstitiumLeftOut,
            CompileDefect::LeftOutTouched {
                law: fl_starling,
                site: a,
                space: Space::Interstitium,
            },
        ),
        (
            Defect::NoPartialVolume,
            CompileDefect::MissingPartialVolume { law: fl_starling },
        ),
        (
            Defect::NoStarlingLaw,
            CompileDefect::OmittedLaw { law: fl_starling },
        ),
        (
            Defect::SlotNamedLikeRoute,
            CompileDefect::NamedTwice { law: fl_starling },
        ),
        (
            Defect::ParameterInTwoContexts,
            CompileDefect::ParameterConflict {
                key: ParameterKey::new("fl.kf"),
            },
        ),
    ];
    for &(defect, expected) in cases {
        let found = starling(defect).map(|c| c.model_hash());
        assert_eq!(found, Err(AdmissionError::Compile(expected)), "defect {defect:?}");
    }

    for refused in [0.0, -1.0] {
        let mut s = beds()?.schema;
        assert_eq!(
            s.partial_volume(Measure::new(refused)?),
            Err(AdmissionError::NonPositivePartialVolume)
        );
    }
    let mut s = beds()?.schema;
    s.partial_volume(Measure::new(1.0)?)?;
    assert_eq!(s.partial_volume(Measure::new(1.0)?), Ok(()));
    assert_eq!(
        s.partial_volume(Measure::new(2.0)?),
        Err(AdmissionError::PartialVolumeTwice)
    );

    for sp in [Space::Plasma, Space::Interstitium] {
        let mut s = beds()?.schema;
        s.partial_volume(Measure::new(1.0)?)?;
        for lo in [Space::Cells, Space::Lumen, Space::Fluid, sp] {
            s.leave_out(lo, "bench");
        }
        let res = assemble(s, |mut body| {
            let (mut laws, ports) = body.fluids()?.parts();
            let route = ports.starling(&mut laws);
            let minutes = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
            let still = laws.site_kernel(|mut k| {
                let zero = k.zero::<Rate<Water>>();
                k.finish(zero, laws.every_mode(), minutes)
            });
            laws.transfer_at(&route, still);
            body.add(laws.finish());
            body.compile()
        });
        assert_eq!(
            res.map(|c| c.model_hash()),
            Err(AdmissionError::Compile(CompileDefect::LeftOutTouched {
                law: fl_starling,
                site: a,
                space: sp,
            }))
        );
    }

    let self_loop = looped(Some("the loop moves no water"), false)?;
    assert!(self_loop.rows().is_empty());
    let col_lens: Vec<_> = self_loop.columns().iter().map(|c| c.terms().len()).collect();
    assert_eq!(col_lens, [0]);

    let v_id = AnatomyBuilder::new().site::<VesselSegment>("vessel", at()?).id();
    assert_eq!(
        looped(Some("the loop moves no water"), true).map(|c| c.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::LeftOutTouched {
            law: LawName {
                owner: "CV",
                local: "circulation"
            },
            site: v_id,
            space: Space::Lumen,
        }))
    );
    assert_eq!(
        looped(None, true).map(|c| c.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::OrphanPool {
            site: v_id,
            space: Space::Lumen
        }))
    );

    let reflected = albumin_wall(Declared::Reflected)?;
    assert_eq!(albumin_wall(Declared::Membrane)?, reflected);
    assert_ne!(albumin_wall(Declared::Unreflected)?, reflected);
    Ok(())
}

#[test]
fn an_empty_ring_solves_to_no_update() -> Result<(), InitializationFailure> {
    let body = looped(Some("the loop moves no water"), false)?;
    let cycle = Cycle::new(NonZeroU64::new(2).expect("nz"), NonZeroU32::new(2).expect("nz"))?;
    let packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
    let system = body.initialization(
        body.bind(packet)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let ws = system.workspace();
    let (matrix, right) = (system.linearize(&ws)?, system.evaluate(&ws)?);
    assert_eq!(
        system.solve(&ws, &matrix, &right).map(|u| u.slots().to_vec()),
        Ok(Vec::new())
    );
    Ok(())
}

#[test]
fn a_water_reflection_on_a_starling_route_compiles_without_an_extra_address() -> Result<(), AdmissionError> {
    let unreflected = albumin_wall(Declared::Unreflected)?;
    assert_eq!(albumin_wall(Declared::WaterReflected)?, unreflected);
    assert_eq!(albumin_wall(Declared::WaterMembrane)?, unreflected);
    Ok(())
}
