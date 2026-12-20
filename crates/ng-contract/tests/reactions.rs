use ng_contract::*;

fn at_origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    AnatomyBuilder::new()
        .site::<C>(key, at_origin().expect("finite"))
        .id()
}

fn anatomy(beds: &[&'static str]) -> Result<Anatomy, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at_origin()?);
    let vessel = map.site::<VesselSegment>("vessel", at_origin()?);
    map.contain(root.id(), vessel.id());
    for &key in beds {
        let bed = map.site::<CapillaryBed>(key, at_origin()?);
        map.contain(root.id(), bed.id());
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
    }
    map.finish()
}

fn content(value: f64) -> Measure<Quotient<Energy, Glucose>> {
    Measure::new(value).expect("finite")
}

fn thousand<U>() -> Measure<U> {
    Measure::new(1_000.0).expect("finite")
}

const BURN: LawName = LawName {
    owner: <Metabolism as Owner>::CARD,
    local: "burn",
};

fn burn() -> Proportions<Glucose> {
    Proportions::<Glucose>::using(Space::Interstitium)
        .uses::<Oxygen, 6>(Space::Interstitium)
        .makes::<CarbonDioxide, 6>(Space::Interstitium)
        .makes::<Water, 6>(Space::Interstitium)
        .energy_into(Space::Thermal)
}

fn interstitial(beds: &[&'static str]) -> Result<Schema, AdmissionError> {
    let mut s = Schema::new(anatomy(beds)?)?;
    for space in [Space::Plasma, Space::Cells, Space::Lumen] {
        s.leave_out(space, "the burn draws on the interstitium alone");
    }
    s.carry::<Oxygen, CapillaryBed>(Space::Interstitium);
    s.carry::<CarbonDioxide, CapillaryBed>(Space::Interstitium);
    Ok(s)
}

fn burning_schema(beds: &[&'static str]) -> Result<Schema, AdmissionError> {
    let mut s = interstitial(beds)?;
    s.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    s.carry::<Energy, CapillaryBed>(Space::Thermal);
    s.energy_content::<Glucose>(content(1_000.0))?;
    Ok(s)
}

fn burning<Q: Reactant>(
    schema: Schema,
    holds: Vec<Space>,
    proportions: Proportions<Q>,
    rates: impl for<'b> FnOnce(
        &mut FragmentBuilder<'b, Metabolism>,
        &Reaction<'b, Metabolism, CapillaryBed, Q>,
    ) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    assemble(schema, |mut body| {
        let held = HeldDeclaration::<Metabolism>::new(Vec::new(), holds, "bench: synthetic");
        let (mut laws, _) = body.hold(held)?.parts();
        let rxn = laws.reaction::<CapillaryBed, Q, _>("burn", proportions);
        rates(&mut laws, &rxn)?;
        body.add(laws.finish());
        body.compile()
    })
}

fn paced_in<'b, Q: Reactant>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    rxn: &Reaction<'b, Metabolism, CapillaryBed, Q>,
    modes: ModeSet<'b, Metabolism>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
    let speed = laws.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
        ParameterKey::new("mt.burn-speed"),
        Admissible::nonnegative(),
    );
    let reference = rxn.amount::<Q>();
    let rate = laws.site_kernel(|mut k| {
        let (amount, zero, speed) = (k.at_site(&reference), k.zero(), k.site_parameter(&speed));
        let rate = k.relax(amount, zero, speed);
        k.finish(rate, modes, class)
    });
    laws.react_at(rxn, rate);
    Ok(())
}

fn paced<'b, Q: Reactant>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    rxn: &Reaction<'b, Metabolism, CapillaryBed, Q>,
) -> Result<(), AdmissionError> {
    let every = laws.every_mode();
    paced_in(laws, rxn, every)
}

fn refused(compiled: Result<CompiledBody, AdmissionError>) -> CompileDefect {
    match compiled {
        Err(AdmissionError::Compile(defect)) => defect,
        Err(other) => panic!("refused outside the compile: {other:?}"),
        Ok(_) => panic!("compiled"),
    }
}

fn combinations(compiled: &CompiledBody) -> Vec<(Book, Vec<(usize, i64)>)> {
    compiled
        .conserved_basis()
        .combinations()
        .iter()
        .map(|c| (c.book(), c.terms().iter().map(|&(r, w)| (r.index(), w)).collect()))
        .collect()
}

fn two_burns<Q: Reactant>() -> Result<CompiledBody, AdmissionError> {
    let mut schema = Schema::new(anatomy(&["bed"])?)?;
    for space in [Space::Cells, Space::Lumen] {
        schema.leave_out(space, "two burns in two spaces alone");
    }
    for space in [Space::Plasma, Space::Interstitium] {
        schema.carry::<Oxygen, CapillaryBed>(space);
        schema.carry::<CarbonDioxide, CapillaryBed>(space);
        schema.carry::<Glucose, CapillaryBed>(space);
    }
    schema.carry::<Energy, CapillaryBed>(Space::Thermal);
    schema.energy_content::<Glucose>(content(1_000.0))?;
    let class = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
    assemble(schema, |mut body| {
        let held = HeldDeclaration::<Metabolism>::new(Vec::new(), Vec::new(), "bench: synthetic");
        let (mut laws, _) = body.hold(held)?.parts();
        let inter = laws.reaction::<CapillaryBed, Glucose, _>("burn", burn());
        paced(&mut laws, &inter)?;
        let pl_prop = Proportions::<Glucose>::using(Space::Plasma)
            .uses::<Oxygen, 6>(Space::Plasma)
            .makes::<CarbonDioxide, 6>(Space::Plasma)
            .makes::<Water, 6>(Space::Plasma)
            .energy_into(Space::Thermal);
        let pl = laws.reaction::<CapillaryBed, Glucose, _>("burn in plasma", pl_prop);
        paced(&mut laws, &pl)?;
        body.add(laws.finish());
        let (mut laws, ports) = body.fluids()?.parts();
        let wall = ports.exchange::<Q>(&mut laws);
        let speed = laws.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
            ParameterKey::new("fl.wall-speed"),
            Admissible::nonnegative(),
        );
        let rate = laws.site_kernel(|mut k| {
            let (inside, outside) = (
                k.at_site(&wall.from_amount::<Q>()),
                k.at_site(&wall.to_amount::<Q>()),
            );
            let speed = k.site_parameter(&speed);
            let rate = k.relax(inside, outside, speed);
            k.finish(rate, laws.every_mode(), class)
        });
        laws.transfer_at(&wall, rate);
        body.add(laws.finish());
        body.compile()
    })
}

#[test]
fn energy_content_rules_and_model_hash() -> Result<(), AdmissionError> {
    let mut s = Schema::new(anatomy(&["bed"])?)?;
    assert_eq!(s.energy_content::<Glucose>(content(1_000.0)), Ok(()));
    assert_eq!(s.energy_content::<Glucose>(content(1_000.0)), Ok(()));
    assert_eq!(
        s.energy_content::<Glucose>(content(1_001.0)),
        Err(AdmissionError::EnergyContent {
            species: Species::Glucose
        })
    );

    let err_g = Err(AdmissionError::EnergyContent {
        species: Species::Glucose,
    });
    for val in [0.0, -1_000.0, 2.5, 9_007_199_254_740_994.0] {
        let mut sc = Schema::new(anatomy(&["bed"])?)?;
        assert_eq!(sc.energy_content::<Glucose>(content(val)), err_g, "{val}");
    }
    for val in [1.0, 9_007_199_254_740_992.0] {
        let mut sc = Schema::new(anatomy(&["bed"])?)?;
        assert_eq!(sc.energy_content::<Glucose>(content(val)), Ok(()));
    }

    let mut nf = Schema::new(anatomy(&["bed"])?)?;
    assert_eq!(
        nf.energy_content::<Water>(thousand()),
        Err(AdmissionError::EnergyContent {
            species: Species::Water
        })
    );
    assert_eq!(
        nf.energy_content::<Oxygen>(thousand()),
        Err(AdmissionError::EnergyContent {
            species: Species::Oxygen
        })
    );
    assert_eq!(
        nf.energy_content::<CarbonDioxide>(thousand()),
        Err(AdmissionError::EnergyContent {
            species: Species::CarbonDioxide
        })
    );
    assert_eq!(
        nf.energy_content::<Sodium>(thousand()),
        Err(AdmissionError::EnergyContent {
            species: Species::Sodium
        })
    );
    assert_eq!(
        nf.energy_content::<Energy>(thousand()),
        Err(AdmissionError::EnergyContent {
            species: Species::Energy
        })
    );
    assert_eq!(
        nf.pool::<Energy>(site::<CapillaryBed>("bed"), Space::Thermal),
        Ok(())
    );

    let water_hash = |stated: Option<f64>| -> Result<ModelHash, AdmissionError> {
        let mut sc = Schema::new(anatomy(&[])?)?;
        sc.boundary::<Water>(
            "inflow",
            BoundaryDirection::IntoBody,
            site::<VesselSegment>("vessel"),
            Space::Lumen,
        )?;
        if let Some(v) = stated {
            sc.energy_content::<Glucose>(content(v))?;
        }
        let class = RateClass::new(RateBand::Wave, u64::MAX)?;
        Ok(assemble(sc, |mut body| {
            let (mut laws, ports) = body.boundary()?.parts();
            let BoundaryRoute { route, .. } = ports.route::<Water>("inflow")?;
            let supply =
                laws.parameter::<Rate<Water>>(ParameterKey::new("bench.inflow"), Admissible::nonnegative());
            let rate = laws.kernel(|mut k| {
                let value = k.parameter(&supply);
                k.finish(value, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
            body.add(laws.finish());
            body.compile()
        })?
        .model_hash())
    };
    assert_eq!(water_hash(None)?, water_hash(None)?);
    assert_ne!(water_hash(None)?, water_hash(Some(1_000.0))?);
    assert_ne!(water_hash(Some(1_000.0))?, water_hash(Some(1_001.0))?);
    Ok(())
}

#[test]
fn the_core_store_is_the_roots_whatever_tissue_store_sorts_first() {
    let compiled = (|| -> Result<CompiledBody, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at_origin()?).id();
        let skin = map.site::<TissueSite>("a skin heat site", at_origin()?).id();
        let vessel = map.site::<VesselSegment>("vessel", at_origin()?).id();
        let bed = map.site::<CapillaryBed>("a-bed", at_origin()?).id();
        for s in [skin, vessel, bed] {
            map.contain(root, s);
        }
        map.connect(Network::Vascular, vessel, bed);
        map.connect(Network::Vascular, bed, vessel);
        let mut sc = Schema::new(map.finish()?)?;
        for sp in [Space::Plasma, Space::Interstitium, Space::Cells, Space::Lumen] {
            sc.leave_out(sp, "a bench of energy alone");
        }
        for (st, sp) in [
            (root, Space::Elastic),
            (root, Space::Thermal),
            (bed, Space::Thermal),
            (skin, Space::Thermal),
        ] {
            sc.pool::<Energy>(st, sp)?;
        }
        sc.boundary::<Energy>("bed heat", BoundaryDirection::OutOfBody, bed, Space::Thermal)?;
        sc.boundary::<Energy>("skin heat", BoundaryDirection::OutOfBody, skin, Space::Thermal)?;
        let class = RateClass::new(RateBand::Wave, u64::MAX)?;
        assemble(sc, |mut body| {
            let (mut laws, ports) = body.cardiovascular()?.parts();
            let pair = ports.dissipation(&mut laws);
            let speed = laws
                .parameter::<Rate<Energy>>(ParameterKey::new("cv.dissipation"), Admissible::nonnegative());
            let rate = laws.kernel(|mut k| {
                let value = k.parameter(&speed);
                k.finish(value, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&pair, rate));
            body.add(laws.finish());
            let (mut laws, ports) = body.boundary()?.parts();
            for (name, key) in [("bed heat", "bench.bed-heat"), ("skin heat", "bench.skin-heat")] {
                let BoundaryRoute { route, .. } = ports.route::<Energy>(name)?;
                let loss = laws.parameter::<Rate<Energy>>(ParameterKey::new(key), Admissible::nonnegative());
                let rate = laws.kernel(|mut k| {
                    let value = k.parameter(&loss);
                    k.finish(value, laws.every_mode(), class)
                });
                laws.transfer(Transfer::new(&route, rate));
            }
            body.add(laws.finish());
            body.compile()
        })
    })()
    .expect("compiled");
    let root = site::<TissueSite>("body");
    let dissipation = compiled
        .columns()
        .iter()
        .find(|c| c.origin().local == "dissipation")
        .expect("dissipation");
    let ends: Vec<_> = dissipation
        .terms()
        .iter()
        .map(|&(row, coeff)| match compiled.rows()[row.index()].kind() {
            RowKind::Amount { site, space, .. } => (site, space, coeff),
            other => panic!("amount row, not {other:?}"),
        })
        .collect();
    assert_eq!(ends, [(root, Space::Elastic, -1), (root, Space::Thermal, 1)]);
}

#[test]
fn reaction_compile_defects_and_valid_basis() {
    let sc = || burning_schema(&["bed"]).expect("schema");
    let bed = site::<CapillaryBed>("bed");

    assert_eq!(
        refused(burning(
            sc(),
            Vec::new(),
            burn().makes::<Oxygen, 1>(Space::Interstitium),
            paced
        )),
        CompileDefect::SpeciesTwice {
            law: BURN,
            species: Species::Oxygen
        }
    );

    let mut unstated = interstitial(&["bed"]).expect("schema");
    unstated.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    unstated.carry::<Energy, CapillaryBed>(Space::Thermal);
    assert_eq!(
        refused(burning(unstated, Vec::new(), burn(), paced)),
        CompileDefect::UnstatedEnergy {
            law: BURN,
            species: Species::Glucose
        }
    );

    let seven = Proportions::<Glucose>::using(Space::Interstitium)
        .uses::<Oxygen, 6>(Space::Interstitium)
        .makes::<CarbonDioxide, 7>(Space::Interstitium)
        .makes::<Water, 6>(Space::Interstitium)
        .energy_into(Space::Thermal);
    assert_eq!(
        refused(burning(sc(), Vec::new(), seven, paced)),
        CompileDefect::UnbalancedReaction {
            law: BURN,
            book: Book::Element(Element::Carbon)
        }
    );

    let cold = Proportions::<Glucose>::using(Space::Interstitium)
        .uses::<Oxygen, 6>(Space::Interstitium)
        .makes::<CarbonDioxide, 6>(Space::Interstitium)
        .makes::<Water, 6>(Space::Interstitium);
    assert_eq!(
        refused(burning(sc(), Vec::new(), cold, paced)),
        CompileDefect::UnbalancedReaction {
            law: BURN,
            book: Book::Energy
        }
    );

    let mut rich = interstitial(&["bed"]).expect("schema");
    rich.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    rich.carry::<Energy, CapillaryBed>(Space::Thermal);
    rich.energy_content::<Glucose>(content(9_007_199_254_740_992.0))
        .expect("max content");
    let doubled = Proportions::<Oxygen>::using(Space::Interstitium)
        .uses::<Glucose, 2>(Space::Interstitium)
        .makes::<CarbonDioxide, 12>(Space::Interstitium)
        .makes::<Water, 12>(Space::Interstitium)
        .energy_into(Space::Thermal);
    assert_eq!(
        refused(burning(rich, Vec::new(), doubled, paced)),
        CompileDefect::ConservationOverflow { law: Some(BURN) }
    );

    let mut no_fuel = interstitial(&["bed"]).expect("schema");
    no_fuel.carry::<Energy, CapillaryBed>(Space::Thermal);
    no_fuel
        .energy_content::<Glucose>(content(1_000.0))
        .expect("content");
    assert_eq!(
        refused(burning(no_fuel, Vec::new(), burn(), paced)),
        CompileDefect::ReactionNowhere { law: BURN }
    );

    let mut no_store = interstitial(&["bed"]).expect("schema");
    no_store.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    no_store
        .energy_content::<Glucose>(content(1_000.0))
        .expect("content");
    assert_eq!(
        refused(burning(no_store, Vec::new(), burn(), paced)),
        CompileDefect::ReactionEndpoint {
            law: BURN,
            site: bed,
            space: Space::Thermal
        }
    );

    assert_eq!(
        refused(burning(sc(), Vec::new(), burn(), |_, _| Ok(()))),
        CompileDefect::OmittedLaw { law: BURN }
    );
    assert_eq!(
        refused(burning(sc(), Vec::new(), burn(), |laws, rxn| {
            paced(laws, rxn)?;
            paced(laws, rxn)
        })),
        CompileDefect::SecondOwner {
            law: BURN,
            first: Predicate::EveryMode,
            second: Predicate::EveryMode
        }
    );
    assert_eq!(
        refused(burning(sc(), Vec::new(), burn(), |laws, rxn| {
            let [fast, _slow] = laws.modes("pace", ["fast", "slow"]);
            paced_in(laws, rxn, fast.only())
        })),
        CompileDefect::UncoveredMode {
            law: BURN,
            mode: ModeValue {
                variable: "pace",
                value: "slow"
            }
        }
    );
    assert_eq!(
        refused(burning(sc(), Vec::new(), burn(), |laws, rxn| {
            let _ = laws.state::<Dimensionless>("burn", Admissible::finite());
            paced(laws, rxn)
        })),
        CompileDefect::NamedTwice { law: BURN }
    );
    assert_eq!(
        refused(burning(sc(), Vec::new(), burn(), |laws, rxn| {
            let class = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
            let speed = laws.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
                ParameterKey::new("mt.burn-speed"),
                Admissible::nonnegative(),
            );
            let (lactate, fuel) = (rxn.amount::<Lactate>(), rxn.amount::<Glucose>());
            let rate = laws.site_kernel(|mut k| {
                let _ = k.at_site(&lactate);
                let (fuel, zero, speed) = (k.at_site(&fuel), k.zero(), k.site_parameter(&speed));
                let rate = k.relax(fuel, zero, speed);
                k.finish(rate, laws.every_mode(), class)
            });
            laws.react_at(rxn, rate);
            Ok(())
        })),
        CompileDefect::NoSuchRead { law: BURN }
    );

    let mut without = sc();
    without.leave_out(Space::Interstitium, "left out");
    assert_eq!(
        refused(burning(without, Vec::new(), burn(), paced)),
        CompileDefect::LeftOutTouched {
            law: BURN,
            site: bed,
            space: Space::Interstitium
        }
    );
    assert_eq!(
        refused(burning(sc(), vec![Space::Interstitium], burn(), paced)),
        CompileDefect::HeldPoolMoved {
            card: <Metabolism as Owner>::CARD,
            site: bed,
            space: Space::Interstitium
        }
    );

    let compiled = burning(sc(), Vec::new(), burn(), paced).expect("compiled");
    assert_eq!(
        combinations(&compiled),
        [
            (Book::Element(Element::Hydrogen), vec![(0, 2), (3, 12)]),
            (
                Book::Element(Element::Oxygen),
                vec![(0, 1), (1, 2), (2, 2), (3, 6)]
            ),
            (Book::Element(Element::Carbon), vec![(2, 1), (3, 6)]),
            (Book::Energy, vec![(3, 1_000), (4, 1)]),
        ]
    );
    assert!(
        !compiled
            .conserved_basis()
            .combinations()
            .iter()
            .any(Combination::regulated)
    );

    let two = burning(
        burning_schema(&["bed a", "bed b"]).expect("schema"),
        Vec::new(),
        burn(),
        paced,
    )
    .expect("compiled");
    let burns: Vec<_> = two
        .columns()
        .iter()
        .filter(|c| c.origin() == BURN)
        .map(|c| {
            assert_eq!(c.receipt(), None);
            (
                c.context(),
                c.terms()
                    .iter()
                    .map(|&(r, cnt)| (r.index(), cnt))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let bed_terms = |f: usize| vec![(f, 6), (f + 1, -6), (f + 2, 6), (f + 3, -1), (f + 4, 1_000)];
    assert_eq!(
        burns,
        [
            (Context::Site(site::<CapillaryBed>("bed a")), bed_terms(0)),
            (Context::Site(site::<CapillaryBed>("bed b")), bed_terms(5)),
        ]
    );

    let rxn_hash = |stated: f64, name: &'static str| {
        let mut s = interstitial(&["bed"]).expect("schema");
        s.carry::<Glucose, CapillaryBed>(Space::Interstitium);
        s.carry::<Energy, CapillaryBed>(Space::Thermal);
        s.energy_content::<Glucose>(content(stated)).expect("content");
        assemble(s, |mut body| {
            let held = HeldDeclaration::<Metabolism>::new(Vec::new(), Vec::new(), "bench: synthetic");
            let (mut laws, _) = body.hold(held)?.parts();
            let rxn = laws.reaction::<CapillaryBed, Glucose, _>(name, burn());
            paced(&mut laws, &rxn)?;
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled")
        .model_hash()
    };
    assert_eq!(rxn_hash(1_000.0, "burn"), rxn_hash(1_000.0, "burn"));
    assert_ne!(rxn_hash(1_000.0, "burn"), rxn_hash(2_000.0, "burn"));
    assert_ne!(rxn_hash(1_000.0, "burn"), rxn_hash(1_000.0, "oxidation"));
}

#[test]
fn a_quantity_splits_where_its_own_columns_do_not_join_its_rows() {
    let compiled = two_burns::<Oxygen>().expect("compiled");
    assert_eq!(
        combinations(&compiled),
        [
            (Book::Element(Element::Hydrogen), vec![(0, 2), (3, 12)]),
            (
                Book::Element(Element::Oxygen),
                vec![(0, 1), (1, 2), (2, 2), (3, 6), (4, 1), (5, 2), (6, 2), (7, 6)]
            ),
            (Book::Element(Element::Carbon), vec![(2, 1), (3, 6)]),
            (Book::Energy, vec![(3, 1_000), (7, 1_000), (8, 1)]),
            (Book::Element(Element::Hydrogen), vec![(4, 2), (7, 12)]),
            (Book::Element(Element::Carbon), vec![(6, 1), (7, 6)]),
        ]
    );
}

#[test]
fn two_burns_joined_only_by_water_leave_a_conserved_direction_unnamed() {
    assert_eq!(
        refused(two_burns::<Water>()),
        CompileDefect::UnnamedConservedQuantity { law: BURN }
    );
}
