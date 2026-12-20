use ng_contract::{Space::*, *};

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn slow() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Hours, 3_600_000_000_000)
}

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    AnatomyBuilder::new().site::<C>(key, at().expect("finite")).id()
}

fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}

fn defect(found: CompileDefect) -> AdmissionError {
    AdmissionError::Compile(found)
}
fn omitted(o: &'static str, l: &'static str) -> Result<ModelHash, AdmissionError> {
    Err(defect(CompileDefect::OmittedLaw { law: law(o, l) }))
}
fn unk_bound(name: &'static str) -> Result<ModelHash, AdmissionError> {
    Err(AdmissionError::UnknownBoundary { name })
}
fn crossed(
    l1: (&'static str, &'static str),
    l2: (&'static str, &'static str),
    bed: &'static str,
) -> Result<ModelHash, AdmissionError> {
    Err(defect(CompileDefect::CrossedTwice {
        laws: [law(l1.0, l1.1), law(l2.0, l2.1)],
        site: site::<CapillaryBed>(bed),
    }))
}
fn owned_twice(
    l1: (&'static str, &'static str),
    l2: (&'static str, &'static str),
    bed: &'static str,
) -> Result<ModelHash, AdmissionError> {
    Err(defect(CompileDefect::ReactionOwnedTwice {
        laws: [law(l1.0, l1.1), law(l2.0, l2.1)],
        site: site::<CapillaryBed>(bed),
    }))
}
fn hash_res(r: Result<CompiledBody, AdmissionError>) -> Result<ModelHash, AdmissionError> {
    r.map(|b| b.model_hash())
}
fn starling_water(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let (mut fl, ports) = body.fluids()?.parts();
    let st = ports.starling(&mut fl);
    still(&mut fl, &st)?;
    let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
    still(&mut fl, &w)?;
    body.add(fl.finish());
    Ok(())
}

fn lone() -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at()?);
    Schema::new(map.finish()?)
}

fn enclosed(cards: &[&'static str], fluid: bool) -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    map.contain(root.id(), vessel.id());
    for (&card, (bed, space)) in cards.iter().zip([("bed", "space"), ("bed two", "space two")]) {
        let bed = map.site::<CapillaryBed>(bed, at()?);
        let space = map.site::<EnclosedSpace>(space, at()?);
        map.contain(root.id(), bed.id());
        map.contain(root.id(), space.id());
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
        map.enclose(&space, &[bed.id()], Compliance::Held { card });
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Cells, "bench");
    if !fluid {
        sc.leave_out(Space::Fluid, "bench");
    }
    Ok(sc)
}

fn heart<'b>(body: &mut Assembly<'b>) -> Result<FragmentBuilder<'b, Cardiovascular>, AdmissionError> {
    let class = slow()?;
    let (mut cv, ports) = body.cardiovascular()?.parts();
    let route = ports.circulation(&mut cv);
    let still = cv.edge_kernel(|mut k| {
        let z = k.zero::<Rate<Water>>();
        k.finish(z, cv.every_mode(), class)
    });
    cv.transfer_along(&route, still);
    Ok(cv)
}

fn circulation(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let cv = heart(body)?;
    body.add(cv.finish());
    Ok(())
}

fn fluids(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let class = slow()?;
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
    Ok(())
}

fn organs(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    circulation(body)?;
    fluids(body)
}

fn pressure<'b, O: Owner>(
    laws: &mut FragmentBuilder<'b, O>,
    output: &Output<'b, O, PerSite<EnclosedSpace, Pressure>>,
) -> Result<(), AdmissionError> {
    let held = laws.parameter::<Pressure>(ParameterKey::new("space.pressure"), Admissible::finite());
    let class = slow()?;
    let val = laws.site_kernel(|mut k| {
        let v = k.parameter(&held);
        k.finish(v, laws.every_mode(), class)
    });
    laws.define_at(output, val);
    Ok(())
}

fn serve<'b, O: Owner, Q: Substance>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &Pair<'b, O, Q>,
) -> Result<(), AdmissionError> {
    let class = slow()?;
    let rate = laws.kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(route, rate));
    Ok(())
}

fn still<'b, O: Owner, C: SiteSet, Q: Substance>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &SiteRoute<'b, O, C, Q>,
) -> Result<(), AdmissionError> {
    let class = slow()?;
    let rate = laws.site_kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer_at(route, rate);
    Ok(())
}

fn still_along<'b, O: Owner, Q: Substance, E: EdgeKind>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &EdgeRoute<'b, O, Q, E>,
) -> Result<(), AdmissionError> {
    let class = slow()?;
    let rate = laws.edge_kernel::<E, _, _>(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer_along(route, rate);
    Ok(())
}

fn built(schema: Schema, beside_held: bool) -> Result<CompiledBody, AdmissionError> {
    assemble(schema, |mut body| {
        organs(&mut body)?;
        if beside_held {
            let bc = body.hold(HeldDeclaration::<BloodChemistry>::new(vec![], vec![], "a bench"))?;
            body.add(bc.parts().0.finish());
        }
        let (mut rs, ports) = body.respiratory(None)?.parts();
        pressure(&mut rs, &ports.enclosure_pressure)?;
        body.add(rs.finish());
        body.compile()
    })
}

fn gut(handed: bool, feces: bool) -> Result<CompiledBody, AdmissionError> {
    let mut sc = enclosed(&[Gastrointestinal::CARD], true)?;
    let vessel = site::<VesselSegment>("vessel");
    sc.boundary::<Water>("gut water", BoundaryDirection::IntoBody, vessel, Space::Lumen)?;
    if feces {
        sc.process::<Feces<Water>>(vessel, Space::Lumen)?;
    }
    assemble(sc, |mut body| {
        organs(&mut body)?;
        let mut gi = body.hold(HeldDeclaration::<Gastrointestinal>::new(
            vec!["gut water"],
            vec![],
            "a bench",
        ))?;
        let (laws, held) = gi.stand_ins();
        pressure(laws, &held.enclosure_pressure)?;
        serve(laws, &held.route::<Water>("gut water")?.route)?;
        let laws = if handed {
            let (mut laws, ports) = body.gastrointestinal(Some(gi))?.parts();
            if feces {
                serve(&mut laws, &ports.boundary::<Feces<Water>>()?.route)?;
            }
            laws
        } else {
            gi.parts().0
        };
        body.add(laws.finish());
        body.compile()
    })
}

fn hormones(
    place: impl FnOnce(&mut Schema, SiteId) -> Result<(), AdmissionError>,
) -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let veins = map.site::<VesselSegment>("veins", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    map.contain(root.id(), veins.id());
    map.contain(root.id(), bed.id());
    map.connect(Network::Vascular, veins.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), veins.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Interstitium, "bench");
    sc.leave_out(Space::Cells, "bench");
    sc.carry::<Insulin, Blood>(Space::Plasma);
    sc.carry::<Insulin, Blood>(Space::Lumen);
    place(&mut sc, veins.id())?;
    Ok(sc)
}

fn insulin_both(sc: &mut Schema, veins: SiteId) -> Result<(), AdmissionError> {
    sc.process::<Secretion<Insulin>>(veins, Space::Lumen)?;
    sc.process::<Clearance<Insulin>>(veins, Space::Lumen)
}

fn held_routes(body: &CompiledBody) -> Vec<(&'static str, &'static str)> {
    body.conserved_basis()
        .coverage()
        .held_routes()
        .iter()
        .map(|r| (r.card(), r.name()))
        .collect()
}

const THREE_BEDS: [(&str, Tissue); 3] = [
    ("bone bed", Tissue::Bone),
    ("liver bed", Tissue::Liver),
    ("muscle bed", Tissue::Muscle),
];
const MUSCLE_BED: [(&str, Tissue); 1] = [("muscle bed", Tissue::Muscle)];
const BOTH_BEDS: [(&str, Tissue); 2] = [("liver bed", Tissue::Liver), ("muscle bed", Tissue::Muscle)];

fn tissues(beds: &[(&'static str, Tissue)], left_out: &[Space]) -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    map.contain(root.id(), vessel.id());
    for &(key, tissue) in beds {
        let bed = map.site::<CapillaryBed>(key, at()?);
        map.contain(root.id(), bed.id());
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
        map.serves(&bed, tissue);
    }
    let mut sc = Schema::new(map.finish()?)?;
    for &sp in left_out {
        sc.leave_out(sp, "bench");
    }
    Ok(sc)
}

fn liver_glucose(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let (mut hp, ports) = body.hepatic(None)?.parts();
    let route = ports.fuel_into_cells::<Glucose>(&mut hp);
    still(&mut hp, &route)?;
    body.add(hp.finish());
    Ok(())
}

fn fluids_and_liver(liver_first: bool) -> Result<CompiledBody, AdmissionError> {
    let mut sc = tissues(&THREE_BEDS, &[Space::Plasma, Space::Lumen])?;
    sc.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    sc.carry::<Glucose, CapillaryBed>(Space::Cells);
    assemble(sc, |mut body| {
        if liver_first {
            liver_glucose(&mut body)?;
        }
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.cell_membrane::<CapillaryBed, Glucose>(&mut fl);
        still(&mut fl, &route)?;
        body.add(fl.finish());
        if !liver_first {
            liver_glucose(&mut body)?;
        }
        body.compile()
    })
}

fn fat_stored<Q: Substance>(
    crossing: impl for<'b> FnOnce(
        &mut FragmentBuilder<'b, Fluids>,
        &FluidsPorts<'b>,
    ) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    let mut sc = tissues(&MUSCLE_BED, &[Space::Lumen])?;
    for sp in [Space::Plasma, Space::Interstitium, Space::Cells] {
        sc.carry::<Triglyceride, CapillaryBed>(sp);
        sc.carry::<Q, CapillaryBed>(sp);
    }
    assemble(sc, |mut body| {
        let (mut fl, ports) = body.fluids()?.parts();
        let r = ports.starling(&mut fl);
        still(&mut fl, &r)?;
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        crossing(&mut fl, &ports)?;
        body.add(fl.finish());
        let (mut mt, ports) = body.metabolism(None)?.parts();
        let r = ports.fat_into_cells::<Beds<Muscle>>(&mut mt);
        still(&mut mt, &r)?;
        body.add(mt.finish());
        body.compile()
    })
}

fn react<'b, O: ReactsAt<C>, C: SiteSet, Q: Reactant, const N: u32>(
    laws: &mut FragmentBuilder<'b, O>,
    name: &'static str,
    proportions: Proportions<Q, N>,
) -> Result<(), AdmissionError> {
    let made = laws.reaction::<C, Q, N>(name, proportions);
    let class = slow()?;
    let rate = laws.site_kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.react_at(&made, rate);
    Ok(())
}

fn stored<const N: u32>() -> Proportions<Glucose, N> {
    Proportions::<Glucose, N>::using(Space::Cells)
        .makes::<Glycogen, N>(Space::Cells)
        .makes::<Water, N>(Space::Cells)
        .energy_into(Space::Thermal)
}

fn burned_in(space: Space) -> Proportions<Glucose> {
    Proportions::<Glucose>::using(space)
        .uses::<Oxygen, 6>(space)
        .makes::<CarbonDioxide, 6>(space)
        .makes::<Water, 6>(space)
        .energy_into(Space::Thermal)
}

fn chemistry(
    mut sc: Schema,
    glycogen_at: &[&'static str],
    cards: impl for<'b> FnOnce(&mut Assembly<'b>) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    for sp in [Space::Interstitium, Space::Cells] {
        sc.carry::<Glucose, CapillaryBed>(sp);
    }
    sc.carry::<Oxygen, CapillaryBed>(Space::Cells);
    sc.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    for &key in glycogen_at {
        sc.pool::<Glycogen>(site::<CapillaryBed>(key), Space::Cells)?;
    }
    sc.energy_content::<Glucose>(Measure::new(1_000.0)?)?;
    sc.energy_content::<Glycogen>(Measure::new(900.0)?)?;
    assemble(sc, |mut body| {
        let (mut fl, ports) = body.fluids()?.parts();
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        body.add(fl.finish());
        cards(&mut body)?;
        body.compile()
    })
}

fn cell_schema(beds: &[(&'static str, Tissue)]) -> Result<Schema, AdmissionError> {
    tissues(beds, &[Space::Plasma, Space::Lumen])
}

fn metabolism<'b>(
    body: &mut Assembly<'b>,
    reactions: impl FnOnce(&mut FragmentBuilder<'b, Metabolism>) -> Result<(), AdmissionError>,
) -> Result<(), AdmissionError> {
    let (mut mt, ports) = body.metabolism(None)?.parts();
    let r = ports.fuel_into_cells::<Glucose>(&mut mt);
    still(&mut mt, &r)?;
    reactions(&mut mt)?;
    body.add(mt.finish());
    Ok(())
}

fn hepatic<'b>(
    body: &mut Assembly<'b>,
    reactions: impl FnOnce(&mut FragmentBuilder<'b, Hepatic>) -> Result<(), AdmissionError>,
) -> Result<(), AdmissionError> {
    let (mut hp, ports) = body.hepatic(None)?.parts();
    let r = ports.fuel_into_cells::<Glucose>(&mut hp);
    still(&mut hp, &r)?;
    reactions(&mut hp)?;
    body.add(hp.finish());
    Ok(())
}

fn musculoskeletal<'b, const N: u32>(
    body: &mut Assembly<'b>,
    made: Proportions<Glucose, N>,
) -> Result<(), AdmissionError> {
    let (mut ms, _) = body.musculoskeletal(None)?.parts();
    react::<_, Beds<Muscle>, _, N>(&mut ms, "glycogen made", made)?;
    body.add(ms.finish());
    Ok(())
}

fn stores_and_burns(mt: &mut FragmentBuilder<'_, Metabolism>) -> Result<(), AdmissionError> {
    react::<_, CapillaryBed, _, 1>(mt, "glycogen made", stored())?;
    react::<_, CapillaryBed, _, 1>(mt, "burn", burned_in(Space::Cells))
}

fn burns(mt: &mut FragmentBuilder<'_, Metabolism>) -> Result<(), AdmissionError> {
    react::<_, CapillaryBed, _, 1>(mt, "burn", burned_in(Space::Cells))
}

fn glycolysis() -> Proportions<Glucose> {
    Proportions::<Glucose>::using(Space::Cells).makes::<Lactate, 2>(Space::Cells)
}

fn beside_glycolysis<Q: Reactant, const N: u32>(
    made: Proportions<Q, N>,
) -> Result<CompiledBody, AdmissionError> {
    let mut sc = cell_schema(&BOTH_BEDS)?;
    sc.carry::<Lactate, CapillaryBed>(Space::Cells);
    sc.energy_content::<Lactate>(Measure::new(400.0)?)?;
    chemistry(sc, &[], |body| {
        metabolism(body, |mt| {
            burns(mt)?;
            react::<_, CapillaryBed, _, 1>(mt, "glycolysis", glycolysis().energy_into(Space::Thermal))
        })?;
        hepatic(body, |hp| {
            react::<_, Beds<Liver>, _, N>(hp, "glucose from lactate", made)
        })
    })
}

fn burns_in_two_spaces(mt_sp: Space, ms_sp: Space) -> Result<(), AdmissionError> {
    let mut sc = cell_schema(&MUSCLE_BED)?;
    sc.carry::<Oxygen, CapillaryBed>(Space::Interstitium);
    sc.carry::<CarbonDioxide, CapillaryBed>(Space::Interstitium);
    let found = chemistry(sc, &[], |body| {
        let (mut mt, ports) = body.metabolism(None)?.parts();
        let g = ports.fuel_into_cells::<Glucose>(&mut mt);
        still(&mut mt, &g)?;
        let ox = ports.gas_into_cells::<Oxygen>(&mut mt);
        still(&mut mt, &ox)?;
        let co2 = ports.gas_into_cells::<CarbonDioxide>(&mut mt);
        still(&mut mt, &co2)?;
        react::<_, CapillaryBed, _, 1>(&mut mt, "burn", burned_in(mt_sp))?;
        body.add(mt.finish());
        let (mut ms, _) = body.musculoskeletal(None)?.parts();
        react::<_, Beds<Muscle>, _, 1>(&mut ms, "burn", burned_in(ms_sp))?;
        body.add(ms.finish());
        Ok(())
    });
    assert_eq!(
        hash_res(found),
        owned_twice(("MS", "burn"), ("MT", "burn"), "muscle bed")
    );
    Ok(())
}

fn moves(body: &CompiledBody, owner: &str) -> Vec<String> {
    let pool = |row: RowId| match body.rows()[row.index()].kind() {
        RowKind::Amount { site, space, species } => (species, format!("{} {space:?}", site.key())),
        other => panic!("amount, not {other:?}"),
    };
    let mut found: Vec<String> = body
        .columns()
        .iter()
        .filter(|c| c.origin().owner == owner)
        .map(|c| {
            let ((cargo, from), (moved, to)) = match c.terms() {
                [(from, -1), (to, 1)] | [(to, 1), (from, -1)] => (pool(*from), pool(*to)),
                terms => panic!("terms {terms:?}"),
            };
            assert_eq!(cargo, moved);
            format!("{}: {cargo:?} {from} -> {to}", c.origin().local)
        })
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn scopes_extra_card_and_reaction_cases() -> Result<(), AdmissionError> {
    macro_rules! add_all {
        ($b:ident, $($m:ident),+) => {
            $( {
                let s = $b.$m(None)?.parts().0.finish();
                $b.add(s);
            } )+
        };
    }
    let all_scopes = assemble(lone()?, |mut b| {
        add_all!(
            b,
            respiratory,
            hepatic,
            gastrointestinal,
            endocrine,
            blood_chemistry,
            hematology,
            immune,
            metabolism,
            musculoskeletal
        );
        b.compile()
    })?;
    assert_eq!(all_scopes.held().count(), 0);

    let no_pr = assemble(enclosed(&[Gastrointestinal::CARD], false)?, |mut b| {
        organs(&mut b)?;
        let s = b.gastrointestinal(None)?.parts().0.finish();
        b.add(s);
        b.compile()
    });
    assert_eq!(hash_res(no_pr), omitted("GI", "enclosure_pressure"));

    let unclaimed_pr = assemble(enclosed(&[Gastrointestinal::CARD], true)?, |mut b| {
        organs(&mut b)?;
        let (mut gi, held) = b
            .hold(HeldDeclaration::<Gastrointestinal>::new(vec![], vec![], "s"))?
            .parts();
        pressure(&mut gi, &held.enclosure_pressure)?;
        b.add(gi.finish());
        let (mut rs, ports) = b.respiratory(None)?.parts();
        pressure(&mut rs, &ports.enclosure_pressure)?;
        b.add(rs.finish());
        b.compile()
    });
    assert_eq!(
        hash_res(unclaimed_pr),
        Err(defect(CompileDefect::UnclaimedLaw {
            law: law("RS", "enclosure_pressure")
        }))
    );

    let kept_rs = assemble(enclosed(&[Respiratory::CARD], true)?, |mut b| {
        organs(&mut b)?;
        let rs = b.hold(HeldDeclaration::<Respiratory>::new(vec![], vec![], "pleural"))?;
        let (mut laws, ports) = b.respiratory(Some(rs))?.parts();
        pressure(&mut laws, &ports.enclosure_pressure)?;
        b.add(laws.finish());
        b.compile()
    })?;
    assert_eq!(kept_rs.held().collect::<Vec<_>>(), ["RS"]);
    let pools: Vec<_> = kept_rs
        .conserved_basis()
        .coverage()
        .pools()
        .iter()
        .map(|p| (p.card(), kept_rs.rows()[p.row().index()].kind()))
        .collect();
    assert_eq!(
        pools,
        [(
            "RS",
            RowKind::Amount {
                site: site::<EnclosedSpace>("space"),
                space: Fluid,
                species: Species::Water
            }
        )]
    );

    let mut bl_map = AnatomyBuilder::new();
    let (bl_r, bl) = (
        bl_map.site::<TissueSite>("body", at()?),
        bl_map.site::<VesselSegment>("bladder", at()?),
    );
    bl_map.contain(bl_r.id(), bl.id());
    let mut bl_sc = Schema::new(bl_map.finish()?)?;
    bl_sc.process::<Urine>(bl.id(), Lumen)?;
    let bl_body = assemble(bl_sc, |mut b| {
        let (mut rn, ports) = b.renal()?.parts();
        serve(&mut rn, &ports.boundary::<Urine>()?.route)?;
        b.add(rn.finish());
        b.compile()
    })?;
    assert!(bl_body.rows().iter().any(|r| r.kind()
        == RowKind::Algebraic(Slot {
            law: law("RN", "urine"),
            at: Context::Body
        })));

    let gut_feces = gut(true, true)?;
    assert_eq!(held_routes(&gut_feces), [("GI", "gut water")]);
    assert_eq!(
        gut_feces
            .columns()
            .iter()
            .find(|c| c.origin() == law("GI", "feces water"))
            .and_then(|c| c.receipt())
            .map(|r| r.boundary()),
        Some("feces water")
    );

    assert_eq!(
        hash_res(fluids_and_liver(true)),
        crossed(
            ("FL", "cell membrane glucose"),
            ("HP", "cell membrane glucose"),
            "liver bed"
        )
    );

    fat_stored::<Glucose>(|fl, ports| {
        let w = ports.exchange::<Glucose>(fl);
        still(fl, &w)?;
        let m = ports.cell_membrane::<CapillaryBed, Glucose>(fl);
        still(fl, &m)
    })?;

    let mut ox_sc = tissues(&MUSCLE_BED, &[Lumen])?;
    for sp in [Plasma, Interstitium, Cells] {
        ox_sc.carry::<Oxygen, CapillaryBed>(sp);
    }
    assemble(ox_sc, |mut b| {
        starling_water(&mut b)?;
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let wall = ports.gas_exchange::<Oxygen>(&mut mt);
        still(&mut mt, &wall)?;
        let mem = ports.gas_into_cells::<Oxygen>(&mut mt);
        still(&mut mt, &mem)?;
        b.add(mt.finish());
        b.compile()
    })?;

    let hp_burn = chemistry(cell_schema(&BOTH_BEDS)?, &["muscle bed"], |b| {
        metabolism(b, burns)?;
        hepatic(b, |hp| {
            react::<_, Beds<Liver>, _, 1>(hp, "storage burn", burned_in(Cells))
        })?;
        musculoskeletal(b, stored::<1>())
    });
    assert_eq!(
        hash_res(hp_burn),
        owned_twice(("HP", "storage burn"), ("MT", "burn"), "liver bed")
    );

    chemistry(cell_schema(&BOTH_BEDS)?, &["liver bed"], |b| {
        metabolism(b, burns)?;
        hepatic(b, |hp| {
            react::<_, Beds<Liver>, _, 1>(hp, "glycogen made", stored())
        })
    })?;
    chemistry(cell_schema(&BOTH_BEDS)?, &["liver bed", "muscle bed"], |b| {
        metabolism(b, burns)?;
        hepatic(b, |hp| {
            react::<_, Beds<Liver>, _, 1>(hp, "glycogen made", stored())
        })?;
        musculoskeletal(b, stored::<1>())
    })?;

    burns_in_two_spaces(Space::Interstitium, Space::Cells)?;

    let fwd = Proportions::<Glucose>::making(Space::Cells)
        .uses::<Lactate, 3>(Space::Cells)
        .uses::<Oxygen, 3>(Space::Cells)
        .makes::<CarbonDioxide, 3>(Space::Cells)
        .makes::<Water, 3>(Space::Cells)
        .energy_into(Space::Thermal);
    beside_glycolysis(fwd)?;
    Ok(())
}

#[test]
fn a_card_outside_the_slice_is_issued_once_held_or_built() -> Result<(), AdmissionError> {
    let decl = || HeldDeclaration::<Respiratory>::new(vec![], vec![], "a bench");
    for found in [
        assemble(lone()?, |mut b| {
            b.respiratory(None)?;
            b.respiratory(None)?;
            b.compile()
        }),
        assemble(lone()?, |mut b| {
            b.hold(decl())?;
            b.respiratory(None)?;
            b.compile()
        }),
        assemble(lone()?, |mut b| {
            b.respiratory(None)?;
            b.hold(decl())?;
            b.compile()
        }),
    ] {
        assert_eq!(
            found.map(|b| b.model_hash()),
            Err(AdmissionError::ScopeIssuedTwice { owner: "RS" })
        );
    }
    Ok(())
}

#[test]
fn a_built_respiratory_card_defines_its_enclosures_pressure_and_holds_no_fluid() -> Result<(), AdmissionError>
{
    assert_eq!(
        built(enclosed(&[Respiratory::CARD], false)?, false)?
            .held()
            .count(),
        0
    );
    assert_eq!(
        built(enclosed(&[Respiratory::CARD], false)?, true)?
            .held()
            .collect::<Vec<_>>(),
        ["BC"]
    );
    Ok(())
}

#[test]
fn a_built_cards_enclosure_fluid_that_nothing_moves_is_an_orphan() -> Result<(), AdmissionError> {
    for beside in [false, true] {
        assert_eq!(
            built(enclosed(&[Respiratory::CARD], true)?, beside).map(|b| b.model_hash()),
            Err(defect(CompileDefect::OrphanPool {
                site: site::<EnclosedSpace>("space"),
                space: Space::Fluid
            }))
        );
    }
    Ok(())
}

#[test]
fn another_cards_owed_pressure_does_not_cover_an_enclosure_whose_card_owes_none() -> Result<(), AdmissionError>
{
    assert_eq!(
        hash_res(built(
            enclosed(&[Respiratory::CARD, Cardiovascular::CARD], false)?,
            false
        )),
        omitted("CV", "enclosure_pressure")
    );
    Ok(())
}

#[test]
fn a_field_named_like_the_enclosure_pressure_is_not_the_pressure_an_enclosure_is_owed()
-> Result<(), AdmissionError> {
    let found = assemble(enclosed(&[Cardiovascular::CARD], false)?, |mut b| {
        let mut cv = heart(&mut b)?;
        let (field, _) = cv.site_field::<EnclosedSpace, Pressure>("enclosure_pressure", Admissible::finite());
        pressure(&mut cv, &field)?;
        b.add(cv.finish());
        fluids(&mut b)?;
        b.compile()
    });
    assert_eq!(hash_res(found), omitted("CV", "enclosure_pressure"));
    Ok(())
}

#[test]
fn handing_a_held_scope_to_its_cards_scope_moves_no_byte() -> Result<(), AdmissionError> {
    let (kept, handed) = (gut(false, false)?, gut(true, false)?);
    assert_eq!(kept.model_hash(), handed.model_hash());
    assert_eq!(kept.conserved_basis().digest(), handed.conserved_basis().digest());
    Ok(())
}

#[test]
fn a_card_serves_its_own_boundary_processes_through_its_ports() -> Result<(), AdmissionError> {
    let body = assemble(hormones(insulin_both)?, |mut b| {
        circulation(&mut b)?;
        let (mut en, ports) = b.endocrine(None)?.parts();
        serve(&mut en, &ports.boundary::<Secretion<Insulin>>()?.route)?;
        serve(&mut en, &ports.boundary::<Clearance<Insulin>>()?.route)?;
        b.add(en.finish());
        b.compile()
    })?;
    let served: Vec<_> = body
        .columns()
        .iter()
        .filter(|c| c.origin().owner == "EN")
        .map(|c| {
            (
                c.origin(),
                c.receipt().map(|r| r.boundary()),
                c.terms().iter().map(|t| t.1).collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(
        served,
        [
            (
                law("EN", "insulin clearance"),
                Some("insulin clearance"),
                vec![-1]
            ),
            (law("EN", "insulin secretion"), Some("insulin secretion"), vec![1]),
        ]
    );
    assert!(held_routes(&body).is_empty());
    Ok(())
}

#[test]
fn a_port_refuses_a_process_the_schema_does_not_place() -> Result<(), AdmissionError> {
    let found = assemble(hormones(insulin_both)?, |mut b| {
        circulation(&mut b)?;
        let (en, ports) = b.endocrine(None)?.parts();
        ports.boundary::<Secretion<Glucagon>>()?;
        b.add(en.finish());
        b.compile()
    });
    assert_eq!(hash_res(found), unk_bound("glucagon secretion"));
    Ok(())
}

#[test]
fn a_held_card_cannot_supply_another_cards_process() -> Result<(), AdmissionError> {
    let found = assemble(hormones(insulin_both)?, |mut b| {
        b.hold(HeldDeclaration::<Hepatic>::new(
            vec!["insulin secretion"],
            vec![],
            "s",
        ))?;
        b.compile()
    });
    assert_eq!(
        hash_res(found),
        Err(AdmissionError::BoundaryNamedTwice {
            name: "insulin secretion"
        })
    );
    Ok(())
}

#[test]
fn the_boundary_scope_cannot_serve_a_cards_process() -> Result<(), AdmissionError> {
    let found = assemble(hormones(insulin_both)?, |mut b| {
        b.boundary()?.parts().1.route::<Insulin>("insulin secretion")?;
        b.compile()
    });
    assert_eq!(hash_res(found), unk_bound("insulin secretion"));
    Ok(())
}

#[test]
fn a_held_stand_in_serves_its_own_process_only_when_its_declaration_supplies_it() -> Result<(), AdmissionError>
{
    let run = |supplies: Vec<&'static str>| {
        assemble(hormones(insulin_both)?, |mut b| {
            circulation(&mut b)?;
            let (mut en, ports) = b
                .hold(HeldDeclaration::<Endocrine>::new(supplies, vec![], "s"))?
                .parts();
            for name in ["insulin secretion", "insulin clearance"] {
                serve(&mut en, &ports.route::<Insulin>(name)?.route)?;
            }
            b.add(en.finish());
            b.compile()
        })
    };
    assert_eq!(hash_res(run(vec![])), unk_bound("insulin secretion"));
    let body = run(vec!["insulin secretion", "insulin clearance"])?;
    assert_eq!(
        held_routes(&body),
        [("EN", "insulin clearance"), ("EN", "insulin secretion")]
    );
    Ok(())
}

#[test]
fn a_process_whose_card_has_no_scope_is_omitted_under_that_card() -> Result<(), AdmissionError> {
    let found = assemble(hormones(insulin_both)?, |mut b| {
        circulation(&mut b)?;
        b.compile()
    });
    assert_eq!(hash_res(found), omitted("EN", "insulin clearance"));
    Ok(())
}

#[test]
fn a_kept_cards_ports_leave_the_routes_its_stand_ins_supply() -> Result<(), AdmissionError> {
    for another_held in [false, true] {
        let body = assemble(hormones(insulin_both)?, |mut b| {
            circulation(&mut b)?;
            if another_held {
                let gi = b.hold(HeldDeclaration::<Gastrointestinal>::new(vec![], vec![], "s"))?;
                b.add(gi.parts().0.finish());
            }
            let mut en = b.hold(HeldDeclaration::<Endocrine>::new(
                vec!["insulin secretion"],
                vec![],
                "s",
            ))?;
            let (laws, held) = en.stand_ins();
            serve(laws, &held.route::<Insulin>("insulin secretion")?.route)?;
            let (mut laws, ports) = b.endocrine(Some(en))?.parts();
            assert_eq!(
                ports.boundary::<Secretion<Insulin>>().err(),
                Some(AdmissionError::UnknownBoundary {
                    name: "insulin secretion"
                })
            );
            serve(&mut laws, &ports.boundary::<Clearance<Insulin>>()?.route)?;
            b.add(laws.finish());
            b.compile()
        })?;
        assert_eq!(held_routes(&body), [("EN", "insulin secretion")]);
    }
    Ok(())
}

#[test]
fn the_card_a_process_names_enters_the_model_hash() -> Result<(), AdmissionError> {
    let run = |typed: bool| -> Result<ModelHash, AdmissionError> {
        let sc = hormones(|s, v| {
            if typed {
                s.process::<Secretion<Insulin>>(v, Space::Lumen)
            } else {
                s.boundary::<Insulin>("insulin secretion", BoundaryDirection::IntoBody, v, Space::Lumen)
            }
        })?;
        Ok(assemble(sc, |mut b| {
            circulation(&mut b)?;
            let (mut en, held) = b
                .hold(HeldDeclaration::<Endocrine>::new(
                    vec!["insulin secretion"],
                    vec![],
                    "s",
                ))?
                .parts();
            serve(&mut en, &held.route::<Insulin>("insulin secretion")?.route)?;
            b.add(en.finish());
            b.compile()
        })?
        .model_hash())
    };
    assert_ne!(run(true)?, run(false)?);
    Ok(())
}

#[test]
fn a_process_at_a_pool_the_body_lacks_is_named_under_its_card() -> Result<(), AdmissionError> {
    let found = assemble(
        hormones(|s, v| s.process::<Secretion<Insulin>>(v, Space::Gas))?,
        |mut b| {
            circulation(&mut b)?;
            b.compile()
        },
    );
    assert_eq!(
        found.map(|b| b.model_hash()),
        Err(defect(CompileDefect::BoundaryEndpoint {
            law: law("EN", "insulin secretion")
        }))
    );
    Ok(())
}

#[test]
fn two_cards_crossing_one_wall_with_one_species_at_one_bed_is_refused() {
    assert_eq!(
        hash_res(fluids_and_liver(false)),
        crossed(
            ("FL", "cell membrane glucose"),
            ("HP", "cell membrane glucose"),
            "liver bed"
        )
    );
}

#[test]
fn the_metabolism_card_and_fluids_cannot_both_move_oxygen_across_the_capillary_wall()
-> Result<(), AdmissionError> {
    let mut sc = tissues(&THREE_BEDS, &[Lumen, Cells])?;
    sc.carry::<Oxygen, CapillaryBed>(Plasma);
    sc.carry::<Oxygen, CapillaryBed>(Interstitium);
    let found = assemble(sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let r = ports.exchange::<Oxygen>(&mut fl);
        still(&mut fl, &r)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let r = ports.gas_exchange::<Oxygen>(&mut mt);
        still(&mut mt, &r)?;
        b.add(mt.finish());
        b.compile()
    });
    assert_eq!(
        hash_res(found),
        crossed(("FL", "exchange oxygen"), ("MT", "exchange oxygen"), "bone bed")
    );
    Ok(())
}

#[test]
fn disjoint_sets_of_one_wall_and_species_take_two_cards() -> Result<(), AdmissionError> {
    let mut sc = tissues(&THREE_BEDS, &[Space::Plasma, Space::Lumen])?;
    for sp in [Space::Interstitium, Space::Cells] {
        sc.carry::<Glucose, CapillaryBed>(sp);
        sc.carry::<Phosphate, CapillaryBed>(sp);
    }
    assemble(sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        let ph = ports.cell_membrane::<Besides<Bone>, Phosphate>(&mut fl);
        still(&mut fl, &ph)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let r = ports.fuel_into_cells::<Glucose>(&mut mt);
        still(&mut mt, &r)?;
        b.add(mt.finish());
        liver_glucose(&mut b)?;
        let (mut ms, ports) = b.musculoskeletal(None)?.parts();
        let r = ports.bone::<Phosphate>(&mut ms);
        still(&mut ms, &r)?;
        b.add(ms.finish());
        b.compile()
    })?;
    Ok(())
}

#[test]
fn the_endothelial_route_crosses_the_capillary_wall_another_card_crosses() {
    let found = fat_stored::<Triglyceride>(|fl, ports| {
        let r = ports.exchange::<Triglyceride>(fl);
        still(fl, &r)
    });
    assert_eq!(
        hash_res(found),
        crossed(
            ("FL", "exchange triglyceride"),
            ("MT", "endothelium triglyceride"),
            "muscle bed"
        )
    );
}

#[test]
fn the_endothelial_route_crosses_the_cell_membrane_another_card_crosses() {
    let found = fat_stored::<Triglyceride>(|fl, ports| {
        let r = ports.cell_membrane::<Beds<Muscle>, Triglyceride>(fl);
        still(fl, &r)
    });
    assert_eq!(
        hash_res(found),
        crossed(
            ("FL", "cell membrane triglyceride"),
            ("MT", "endothelium triglyceride"),
            "muscle bed"
        )
    );
}

#[test]
fn oxygen_crosses_the_gas_exchange_surface_and_the_capillary_wall_of_one_lung_bed_by_two_cards()
-> Result<(), AdmissionError> {
    let mut sc = tissues(&[("lung bed", Tissue::Lung)], &[Space::Lumen, Space::Cells])?;
    for sp in [Space::Gas, Space::Plasma, Space::Interstitium] {
        sc.carry::<Oxygen, CapillaryBed>(sp);
    }
    assemble(sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let r = ports.starling(&mut fl);
        still(&mut fl, &r)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let r = ports.gas_exchange::<Oxygen>(&mut mt);
        still(&mut mt, &r)?;
        b.add(mt.finish());
        let (mut rs, ports) = b.respiratory(None)?.parts();
        let r = ports.alveolar::<Oxygen>(&mut rs);
        still(&mut rs, &r)?;
        b.add(rs.finish());
        b.compile()
    })?;
    Ok(())
}

#[test]
fn water_and_oxygen_cross_one_cell_membrane_by_two_cards() -> Result<(), AdmissionError> {
    let mut sc = tissues(&MUSCLE_BED, &[Space::Lumen, Space::Plasma])?;
    for sp in [Space::Interstitium, Space::Cells] {
        sc.carry::<Oxygen, CapillaryBed>(sp);
    }
    assemble(sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let r = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &r)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let r = ports.gas_into_cells::<Oxygen>(&mut mt);
        still(&mut mt, &r)?;
        b.add(mt.finish());
        b.compile()
    })?;
    Ok(())
}

#[test]
fn glucose_crosses_the_capillary_wall_by_fluids_and_each_beds_cell_membrane_by_its_own_card()
-> Result<(), AdmissionError> {
    let mut sc = tissues(&THREE_BEDS, &[Space::Lumen])?;
    for sp in [Space::Plasma, Space::Interstitium, Space::Cells] {
        sc.carry::<Glucose, CapillaryBed>(sp);
    }
    assemble(sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let st = ports.starling(&mut fl);
        still(&mut fl, &st)?;
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        let g = ports.exchange::<Glucose>(&mut fl);
        still(&mut fl, &g)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let r = ports.fuel_into_cells::<Glucose>(&mut mt);
        still(&mut mt, &r)?;
        b.add(mt.finish());
        liver_glucose(&mut b)?;
        b.compile()
    })?;
    Ok(())
}

#[test]
fn a_reaction_that_takes_its_glucose_across_the_cell_membrane_is_refused_naming_both_spaces()
-> Result<(), AdmissionError> {
    let run = |glucose: Space| -> Result<CompiledBody, AdmissionError> {
        let mut sc = tissues(&MUSCLE_BED, &[Space::Plasma, Space::Lumen])?;
        for sp in [Space::Interstitium, Space::Cells] {
            sc.carry::<Glucose, CapillaryBed>(sp);
        }
        sc.carry::<Glycogen, CapillaryBed>(Space::Cells);
        sc.carry::<Energy, CapillaryBed>(Space::Thermal);
        sc.energy_content::<Glucose>(Measure::new(1_000.0)?)?;
        sc.energy_content::<Glycogen>(Measure::new(900.0)?)?;
        assemble(sc, |mut b| {
            let (mut fl, ports) = b.fluids()?.parts();
            let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
            still(&mut fl, &w)?;
            b.add(fl.finish());
            let (mut mt, ports) = b.metabolism(None)?.parts();
            let r = ports.fuel_into_cells::<Glucose>(&mut mt);
            still(&mut mt, &r)?;
            b.add(mt.finish());
            let (mut ms, _) = b.musculoskeletal(None)?.parts();
            let prop = Proportions::<Glucose>::using(glucose)
                .makes::<Glycogen, 1>(Space::Cells)
                .makes::<Water, 1>(Space::Cells)
                .energy_into(Space::Thermal);
            react::<_, Beds<Muscle>, _, 1>(&mut ms, "glycogen made", prop)?;
            b.add(ms.finish());
            b.compile()
        })
    };
    run(Space::Cells)?;
    assert_eq!(
        run(Space::Interstitium).map(|b| b.model_hash()),
        Err(defect(CompileDefect::ReactionInTwoSpaces {
            law: law("MS", "glycogen made"),
            spaces: [Space::Interstitium, Space::Cells],
        }))
    );
    Ok(())
}

#[test]
fn the_musculoskeletal_card_making_metabolisms_glycogen_at_the_muscle_bed_is_refused_naming_both_laws_and_the_bed()
-> Result<(), AdmissionError> {
    let found = chemistry(cell_schema(&MUSCLE_BED)?, &["muscle bed"], |b| {
        metabolism(b, stores_and_burns)?;
        musculoskeletal(b, stored::<1>())
    });
    assert_eq!(
        hash_res(found),
        owned_twice(("MS", "glycogen made"), ("MT", "glycogen made"), "muscle bed")
    );
    Ok(())
}

#[test]
fn a_copy_with_every_count_doubled_is_the_same_chemistry_and_is_refused() -> Result<(), AdmissionError> {
    let found = chemistry(cell_schema(&MUSCLE_BED)?, &["muscle bed"], |b| {
        metabolism(b, stores_and_burns)?;
        musculoskeletal(b, stored::<2>())
    });
    assert_eq!(
        hash_res(found),
        owned_twice(("MS", "glycogen made"), ("MT", "glycogen made"), "muscle bed")
    );
    Ok(())
}

#[test]
fn one_card_declaring_one_chemistry_under_two_names_compiles() -> Result<(), AdmissionError> {
    chemistry(cell_schema(&MUSCLE_BED)?, &["muscle bed"], |b| {
        metabolism(b, |mt| {
            stores_and_burns(mt)?;
            react::<_, CapillaryBed, _, 2>(mt, "glycogen kept", stored())
        })
    })?;
    Ok(())
}

#[test]
fn a_grant_shared_where_one_chemistry_has_no_pools_is_no_second_owner() -> Result<(), AdmissionError> {
    let found = chemistry(cell_schema(&BOTH_BEDS)?, &["liver bed"], |b| {
        metabolism(b, stores_and_burns)?;
        hepatic(b, |_| Ok(()))?;
        musculoskeletal(b, stored::<1>())
    });
    assert_eq!(
        found.map(|b| b.model_hash()),
        Err(defect(CompileDefect::ReactionNowhere {
            law: law("MS", "glycogen made")
        }))
    );
    Ok(())
}

#[test]
fn the_musculoskeletal_cards_burn_in_the_muscle_beds_interstitium_beside_metabolisms_in_its_cells_is_refused()
-> Result<(), AdmissionError> {
    burns_in_two_spaces(Space::Cells, Space::Interstitium)
}

#[test]
fn the_hepatic_card_writing_metabolisms_glycolysis_in_reverse_at_the_liver_bed_is_refused_naming_both_laws_and_the_bed()
-> Result<(), AdmissionError> {
    let rev = Proportions::<Glucose>::making(Cells)
        .uses::<Lactate, 2>(Cells)
        .energy_into(Thermal);
    assert_eq!(
        hash_res(beside_glycolysis(rev)),
        owned_twice(("HP", "glucose from lactate"), ("MT", "glycolysis"), "liver bed")
    );
    Ok(())
}

#[test]
fn the_hepatic_card_writing_metabolisms_glycolysis_in_reverse_from_lactate_is_refused()
-> Result<(), AdmissionError> {
    let rev = Proportions::<Lactate, 2>::using(Cells)
        .makes::<Glucose, 1>(Cells)
        .energy_into(Thermal);
    assert_eq!(
        hash_res(beside_glycolysis(rev)),
        owned_twice(("HP", "glucose from lactate"), ("MT", "glycolysis"), "liver bed")
    );
    Ok(())
}

#[test]
fn two_cards_with_one_chemistry_that_leaves_no_energy_are_refused_though_only_one_names_an_energy_space()
-> Result<(), AdmissionError> {
    let mut sc = cell_schema(&MUSCLE_BED)?;
    sc.carry::<Lactate, CapillaryBed>(Cells);
    sc.energy_content::<Lactate>(Measure::new(500.0)?)?;
    let found = chemistry(sc, &[], |b| {
        metabolism(b, |mt| {
            burns(mt)?;
            react::<_, CapillaryBed, _, 1>(mt, "glycolysis", glycolysis().energy_into(Thermal))
        })?;
        let (mut ms, _) = b.musculoskeletal(None)?.parts();
        react::<_, Beds<Muscle>, _, 1>(&mut ms, "glycolysis", glycolysis())?;
        b.add(ms.finish());
        Ok(())
    });
    assert_eq!(
        hash_res(found),
        owned_twice(("MS", "glycolysis"), ("MT", "glycolysis"), "muscle bed")
    );
    Ok(())
}

#[test]
fn each_port_moves_its_cargo_between_the_two_pools_its_route_names() -> Result<(), AdmissionError> {
    let perfuse = |map: &mut AnatomyBuilder, root: SiteId, bed: SiteId| -> Result<(), AdmissionError> {
        let v = map.site::<VesselSegment>("vessel", at()?).id();
        map.contain(root, v);
        map.connect(Network::Vascular, v, bed);
        map.connect(Network::Vascular, bed, v);
        Ok(())
    };
    let mut br_m = AnatomyBuilder::new();
    let r = br_m.site::<TissueSite>("body", at()?);
    let aw = br_m.site::<TissueSite>("airway", at()?);
    let lg = br_m.site::<CapillaryBed>("lung bed", at()?);
    br_m.contain(r.id(), aw.id());
    br_m.contain(r.id(), lg.id());
    perfuse(&mut br_m, r.id(), lg.id())?;
    br_m.connect(Network::Airway, aw.id(), lg.id());
    br_m.serves(&lg, Tissue::Lung);
    let mut br_sc = Schema::new(br_m.finish()?)?;
    br_sc.leave_out(Space::Lumen, "bench");
    br_sc.carry::<Oxygen, Airway>(Space::Gas);
    br_sc.carry::<Oxygen, CapillaryBed>(Space::Plasma);
    br_sc.carry::<Oxygen, CapillaryBed>(Space::Interstitium);
    br_sc.carry::<Water, CapillaryBed>(Space::Gas);
    let br_body = assemble(br_sc, |mut b| {
        starling_water(&mut b)?;
        let (mut rs, ports) = b.respiratory(None)?.parts();
        let alv = ports.alveolar::<Oxygen>(&mut rs);
        still(&mut rs, &alv)?;
        let air = ports.airway::<Oxygen>(&mut rs);
        still_along(&mut rs, &air)?;
        let lin = ports.lining(&mut rs);
        still(&mut rs, &lin)?;
        b.add(rs.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&br_body, "RS"),
        [
            "airway oxygen: Oxygen airway Gas -> lung bed Gas",
            "alveolar oxygen: Oxygen lung bed Gas -> lung bed Plasma",
            "lining water: Water lung bed Interstitium -> lung bed Gas",
        ]
    );

    let mut dg_m = AnatomyBuilder::new();
    let r = dg_m.site::<TissueSite>("body", at()?);
    let st = dg_m.site::<VesselSegment>("stomach", at()?);
    let it = dg_m.site::<VesselSegment>("intestine", at()?);
    let gt = dg_m.site::<CapillaryBed>("gut bed", at()?);
    for c in [st.id(), it.id(), gt.id()] {
        dg_m.contain(r.id(), c);
    }
    perfuse(&mut dg_m, r.id(), gt.id())?;
    dg_m.connect(Network::Gut, st.id(), it.id());
    dg_m.connect(Network::Gut, it.id(), gt.id());
    dg_m.serves(&gt, Tissue::Gut);
    let mut dg_sc = Schema::new(dg_m.finish()?)?;
    dg_sc.pool::<Triglyceride>(it.id(), Space::Lumen)?;
    dg_sc.pool::<Triglyceride>(gt.id(), Space::Interstitium)?;
    dg_sc.pool::<Iron>(gt.id(), Space::Cells)?;
    dg_sc.pool::<Iron>(it.id(), Space::Lumen)?;
    let dg_body = assemble(dg_sc, |mut b| {
        circulation(&mut b)?;
        let (mut fl, ports) = b.fluids()?.parts();
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        b.add(fl.finish());
        let (mut gi, ports) = b.gastrointestinal(None)?.parts();
        let tr = ports.transit::<Water>(&mut gi);
        still_along(&mut gi, &tr)?;
        let ab = ports.absorption::<Water>(&mut gi);
        still_along(&mut gi, &ab)?;
        let ch = ports.chyle(&mut gi);
        still_along(&mut gi, &ch)?;
        let sh = ports.shedding(&mut gi);
        still_along(&mut gi, &sh)?;
        b.add(gi.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&dg_body, "GI"),
        [
            "absorb water: Water intestine Lumen -> gut bed Plasma",
            "chyle triglyceride: Triglyceride intestine Lumen -> gut bed Interstitium",
            "shed iron: Iron gut bed Cells -> intestine Lumen",
            "transit water: Water stomach Lumen -> intestine Lumen",
        ]
    );

    let mut cl_sc = tissues(
        &[
            ("bone bed", Tissue::Bone),
            ("gut bed", Tissue::Gut),
            ("liver bed", Tissue::Liver),
        ],
        &[Space::Plasma, Space::Lumen],
    )?;
    for sp in [Space::Interstitium, Space::Cells] {
        cl_sc.carry::<Oxygen, CapillaryBed>(sp);
        cl_sc.carry::<Glucose, CapillaryBed>(sp);
        cl_sc.carry::<Calcium, CapillaryBed>(sp);
        for b in ["gut bed", "liver bed"] {
            cl_sc.pool::<Iron>(site::<CapillaryBed>(b), sp)?;
        }
    }
    let cl_body = assemble(cl_sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        still(&mut fl, &w)?;
        let ca = ports.cell_membrane::<Besides<Bone>, Calcium>(&mut fl);
        still(&mut fl, &ca)?;
        b.add(fl.finish());
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let gas = ports.gas_into_cells::<Oxygen>(&mut mt);
        still(&mut mt, &gas)?;
        let fuel = ports.fuel_into_cells::<Glucose>(&mut mt);
        still(&mut mt, &fuel)?;
        b.add(mt.finish());
        liver_glucose(&mut b)?;
        let (mut ms, ports) = b.musculoskeletal(None)?.parts();
        let min = ports.bone::<Calcium>(&mut ms);
        still(&mut ms, &min)?;
        b.add(ms.finish());
        let (mut hc, ports) = b.hematology(None)?.parts();
        let ir = ports.iron_into_cells(&mut hc);
        still(&mut hc, &ir)?;
        b.add(hc.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&cl_body, "MT"),
        [
            "cell membrane glucose: Glucose bone bed Interstitium -> bone bed Cells",
            "cell membrane glucose: Glucose gut bed Interstitium -> gut bed Cells",
            "cell membrane oxygen: Oxygen bone bed Interstitium -> bone bed Cells",
            "cell membrane oxygen: Oxygen gut bed Interstitium -> gut bed Cells",
            "cell membrane oxygen: Oxygen liver bed Interstitium -> liver bed Cells",
        ]
    );
    assert_eq!(
        moves(&cl_body, "HP"),
        ["cell membrane glucose: Glucose liver bed Interstitium -> liver bed Cells"]
    );
    assert_eq!(
        moves(&cl_body, "MS"),
        ["cell membrane calcium: Calcium bone bed Interstitium -> bone bed Cells"]
    );
    assert_eq!(
        moves(&cl_body, "HC"),
        [
            "cell membrane iron: Iron gut bed Interstitium -> gut bed Cells",
            "cell membrane iron: Iron liver bed Interstitium -> liver bed Cells",
        ]
    );

    let mut wl_sc = tissues(
        &[("muscle bed", Tissue::Muscle), ("skin bed", Tissue::Skin)],
        &[Space::Lumen],
    )?;
    for sp in [Space::Plasma, Space::Interstitium] {
        wl_sc.carry::<Oxygen, CapillaryBed>(sp);
    }
    for sp in [Space::Plasma, Space::Interstitium, Space::Cells] {
        wl_sc.pool::<Triglyceride>(site::<CapillaryBed>("muscle bed"), sp)?;
    }
    let wl_body = assemble(wl_sc, |mut b| {
        starling_water(&mut b)?;
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let gas = ports.gas_exchange::<Oxygen>(&mut mt);
        still(&mut mt, &gas)?;
        let fat = ports.fat_into_cells::<Beds<Muscle>>(&mut mt);
        still(&mut mt, &fat)?;
        b.add(mt.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&wl_body, "MT"),
        [
            "endothelium triglyceride: Triglyceride muscle bed Plasma -> muscle bed Cells",
            "exchange oxygen: Oxygen muscle bed Plasma -> muscle bed Interstitium",
            "exchange oxygen: Oxygen skin bed Plasma -> skin bed Interstitium",
        ]
    );

    let mut ht_m = AnatomyBuilder::new();
    let r = ht_m.site::<TissueSite>("body", at()?);
    let sk = ht_m.site::<TissueSite>("skin", at()?);
    let bd = ht_m.site::<CapillaryBed>("muscle bed", at()?);
    ht_m.contain(r.id(), sk.id());
    ht_m.contain(r.id(), bd.id());
    perfuse(&mut ht_m, r.id(), bd.id())?;
    let mut ht_sc = Schema::new(ht_m.finish()?)?;
    for sp in [Space::Plasma, Space::Interstitium, Space::Cells, Space::Lumen] {
        ht_sc.leave_out(sp, "bench");
    }
    for s in [r.id(), sk.id(), bd.id()] {
        ht_sc.pool::<Energy>(s, Space::Thermal)?;
    }
    let ht_body = assemble(ht_sc, |mut b| {
        let (mut mt, ports) = b.metabolism(None)?.parts();
        let fb = ports.bed_heat(&mut mt);
        still(&mut mt, &fb)?;
        let cd = ports.conduction(&mut mt);
        still(&mut mt, &cd)?;
        b.add(mt.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&ht_body, "MT"),
        [
            "bed heat: Energy muscle bed Thermal -> body Thermal",
            "conduction: Energy body Thermal -> skin Thermal"
        ]
    );

    let mut lf_m = AnatomyBuilder::new();
    let r = lf_m.site::<TissueSite>("body", at()?);
    let ar = lf_m.site::<VesselSegment>("artery", at()?);
    let vn = lf_m.site::<VesselSegment>("vein", at()?);
    let lv = lf_m.site::<CapillaryBed>("liver bed", at()?);
    for c in [ar.id(), vn.id(), lv.id()] {
        lf_m.contain(r.id(), c);
    }
    for (fr, to) in [(ar.id(), lv.id()), (lv.id(), vn.id()), (vn.id(), ar.id())] {
        lf_m.connect(Network::Vascular, fr, to);
    }
    lf_m.serves(&lv, Tissue::Liver);
    let mut lf_sc = Schema::new(lf_m.finish()?)?;
    lf_sc.leave_out(Space::Interstitium, "bench");
    lf_sc.leave_out(Space::Cells, "bench");
    let lf_body = assemble(lf_sc, |mut b| {
        circulation(&mut b)?;
        let (mut hp, ports) = b.hepatic(None)?.parts();
        let sin = ports.sinusoids(&mut hp);
        still_along(&mut hp, &sin)?;
        b.add(hp.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&lf_body, "HP"),
        [
            "sinusoids: Water artery Lumen -> liver bed Plasma",
            "sinusoids: Water liver bed Plasma -> vein Lumen"
        ]
    );
    Ok(())
}

#[test]
fn hematology_crosses_iron_into_cells_only_at_the_beds_whose_cells_hold_iron() -> Result<(), AdmissionError> {
    let mut sc = tissues(
        &[
            ("gut bed", Tissue::Gut),
            ("liver bed", Tissue::Liver),
            ("muscle bed", Tissue::Muscle),
        ],
        &[Space::Lumen],
    )?;
    sc.carry::<Iron, CapillaryBed>(Space::Plasma);
    sc.carry::<Iron, CapillaryBed>(Space::Interstitium);
    for b in ["gut bed", "liver bed"] {
        sc.pool::<Iron>(site::<CapillaryBed>(b), Space::Cells)?;
    }
    let body = assemble(sc, |mut b| {
        starling_water(&mut b)?;
        let (mut hc, ports) = b.hematology(None)?.parts();
        let ir = ports.iron_into_cells(&mut hc);
        still(&mut hc, &ir)?;
        b.add(hc.finish());
        b.compile()
    })?;
    assert_eq!(
        moves(&body, "HC"),
        [
            "cell membrane iron: Iron gut bed Interstitium -> gut bed Cells",
            "cell membrane iron: Iron liver bed Interstitium -> liver bed Cells",
        ]
    );
    Ok(())
}
