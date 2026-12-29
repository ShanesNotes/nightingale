use ng_contract::*;

const EFFECT: f64 = 0.25;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn fast() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Wave, 3_600_000_000_000)
}

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, at()?).id())
}

fn still(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let class = fast()?;
    let (mut cv, ports) = body.cardiovascular()?.parts();
    let route = ports.circulation(&mut cv);
    let none = cv.edge_kernel(|mut k| {
        let zero = k.zero::<Rate<Water>>();
        k.finish(zero, cv.every_mode(), class)
    });
    cv.transfer_along(&route, none);
    body.add(cv.finish());
    Ok(())
}

fn receptor<C: SiteSet, Q: Substance>(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let class = fast()?;
    let (mut laws, ports) = body.receptor()?.parts();
    let binding = ports.binding::<C, Q>(&mut laws);
    let none = laws.site_kernel(|mut k| {
        let zero = k.zero::<Rate<Q>>();
        k.finish(zero, laws.every_mode(), class)
    });
    laws.transfer_at(&binding, none);
    let output = ports.effect::<C, Q>(&mut laws);
    let share = laws.site_parameter::<C, Dimensionless>(ParameterKey::new("rc.share"), Admissible::finite());
    let effect = laws.site_kernel(|mut k| {
        let value = k.site_parameter(&share);
        k.finish(value, laws.every_mode(), class)
    });
    laws.define_at(&output, effect);
    body.add(laws.finish());
    Ok(())
}

fn reading<'b, O: Owner, C: SiteSet, U: Dimension>(
    laws: &mut FragmentBuilder<'b, O>,
    name: &'static str,
    landmark: Landmark,
    port: &ReadPort<'b, O, PerSite<C, U>>,
) -> Result<(), AdmissionError> {
    let class = fast()?;
    let row = laws.algebraic::<U>(name, Admissible::finite());
    let gap = laws.kernel(|mut k| {
        let (held, read) = (k.algebraic(&row), k.at_landmark(landmark, port));
        let gap = k.subtract(held, read);
        k.finish(gap, laws.every_mode(), class)
    });
    laws.residual(&row, gap);
    Ok(())
}

fn amount(site: SiteId, space: Space, species: Species) -> f64 {
    let of_species = match species {
        Species::Water => 2.0,
        Species::Sodium => 3.0,
        Species::Potassium => 5.0,
        _ => 7.0,
    };
    let of_space = if space == Space::Bound { 4.0 } else { 0.0 };
    let of_site = if site.key() == "bed" { 0.5 } else { 0.0 };
    of_species + of_space + of_site
}

fn residual(
    body: &CompiledBody,
    receptor: SiteId,
    law: LawName,
    at: Context,
) -> Result<f64, InitializationFailure> {
    let mut packet = ParameterPacket::new();
    let share = Measure::<Dimensionless>::new(EFFECT)?;
    packet.synthetic(
        ParameterKey::new("rc.share"),
        Binding::Site(receptor),
        share,
        "synthetic",
    )?;
    let start = |row| match row {
        RowKind::Amount { site, space, species } => amount(site, space, species),
        RowKind::Algebraic(Slot { law, .. }) if law.owner == "Receptor" => EFFECT,
        _ => 0.0,
    };
    packet.start_rest(body, start, "synthetic")?;
    let port = BoundaryPort::new(Vec::new())?;
    let request = InitializationRequest::at(SimTime::from_ns(0));
    let system = body.initialization(body.bind(packet)?, port, request)?;
    let residuals = system.evaluate(&system.workspace())?;
    let row = RowKind::Algebraic(Slot { law, at });
    let found = (body.rows().iter()).find(|known| known.kind() == row);
    Ok(residuals[found.expect("the reading's own row").id().index()])
}

#[derive(Clone, Copy, PartialEq)]
enum Reader {
    Nobody,
    EndocrineAmount,
    EndocrineEffect,
    NervousAmount,
}

#[derive(Clone, Copy, PartialEq)]
enum Marks {
    OnBlood,
    OffBlood,
}

#[derive(Clone, Copy, PartialEq)]
enum Ligand {
    FreeAndBound,
    BoundAlone,
}

fn blood(reader: Reader, marks: Marks, ligand: Ligand) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let aside = map.site::<Junction>("aside", at()?);
    for site in [vessel.id(), bed.id(), aside.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    let (at_vessel, at_bed) = match marks {
        Marks::OnBlood => (vessel.id(), bed.id()),
        Marks::OffBlood => (aside.id(), aside.id()),
    };
    map.landmark(Landmark::Adrenal, at_vessel, at_vessel);
    map.landmark(Landmark::VolumeReceptor, at_vessel, at_vessel);
    map.landmark(Landmark::Osmoreceptor, at_bed, at_bed);
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    schema.leave_out(Space::Cells, "a bench with no tissue");
    for space in [Space::Plasma, Space::Lumen] {
        schema.carry::<Sodium, Blood>(space);
        schema.carry::<Potassium, Blood>(space);
        if ligand == Ligand::FreeAndBound {
            schema.carry::<AngiotensinII, Blood>(space);
        }
    }
    schema.pool::<AngiotensinII>(vessel.id(), Space::Bound)?;
    assemble(schema, |mut body| {
        still(&mut body)?;
        receptor::<Blood, AngiotensinII>(&mut body)?;
        match reader {
            Reader::Nobody => {}
            Reader::EndocrineAmount => {
                let (mut en, ports) = body.endocrine(None)?.parts();
                reading(
                    &mut en,
                    "adrenal",
                    Landmark::Adrenal,
                    &ports.amount::<Potassium>(),
                )?;
                body.add(en.finish());
            }
            Reader::EndocrineEffect => {
                let (mut en, ports) = body.endocrine(None)?.parts();
                reading(
                    &mut en,
                    "adrenal",
                    Landmark::Adrenal,
                    &ports.effect::<AngiotensinII>(),
                )?;
                body.add(en.finish());
            }
            Reader::NervousAmount => {
                let (mut ns, ports) = body.nervous()?.parts();
                reading(
                    &mut ns,
                    "osmoreceptor",
                    Landmark::Osmoreceptor,
                    &ports.amount::<Sodium>(),
                )?;
                reading(
                    &mut ns,
                    "volume receptor",
                    Landmark::VolumeReceptor,
                    &ports.amount::<Water>(),
                )?;
                body.add(ns.finish());
            }
        }
        body.compile()
    })
}

fn read_at_a_mark(
    reader: Reader,
    owner: &'static str,
    local: &'static str,
) -> Result<f64, InitializationFailure> {
    let body = blood(reader, Marks::OnBlood, Ligand::FreeAndBound)?;
    let law = LawName { owner, local };
    residual(&body, site::<VesselSegment>("vessel")?, law, Context::Body)
}

fn refused_off_blood(reader: Reader, owner: &'static str, local: &'static str) {
    let law = LawName { owner, local };
    assert_eq!(
        blood(reader, Marks::OffBlood, Ligand::FreeAndBound).err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
}

#[test]
fn a_binding_at_a_vessel_segment_moves_its_ligand_from_the_lumen_to_the_bound_pool()
-> Result<(), AdmissionError> {
    let body = blood(Reader::Nobody, Marks::OnBlood, Ligand::FreeAndBound)?;
    let vessel = site::<VesselSegment>("vessel")?;
    let pool = |row: RowId| match body.rows()[row.index()].kind() {
        RowKind::Amount { site, space, species } => (site, space, species),
        other => panic!("a binding moves amounts, not {other:?}"),
    };
    let bound = |column: &&Column| column.origin().owner == "Receptor";
    let bindings: Vec<_> = body.columns().iter().filter(bound).collect();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].context(), Context::Site(vessel));
    let (from, to) = match bindings[0].terms() {
        [(from, -1), (to, 1)] | [(to, 1), (from, -1)] => (pool(*from), pool(*to)),
        terms => panic!("a binding has two ends, not {terms:?}"),
    };
    assert_eq!(from, (vessel, Space::Lumen, Species::AngiotensinII));
    assert_eq!(to, (vessel, Space::Bound, Species::AngiotensinII));
    Ok(())
}

#[test]
fn a_vessel_segments_bound_pool_holds_its_ligand_and_no_water() -> Result<(), AdmissionError> {
    let body = blood(Reader::Nobody, Marks::OnBlood, Ligand::FreeAndBound)?;
    let vessel = site::<VesselSegment>("vessel")?;
    let held = |row: &Row| match row.kind() {
        RowKind::Amount {
            site,
            space: Space::Bound,
            species,
        } if site == vessel => Some(species),
        _ => None,
    };
    let bound: Vec<Species> = body.rows().iter().filter_map(held).collect();
    assert_eq!(bound, [Species::AngiotensinII]);
    Ok(())
}

#[test]
fn a_binding_at_a_vessel_segment_whose_lumen_lacks_its_ligand_is_refused_by_name()
-> Result<(), AdmissionError> {
    let law = LawName {
        owner: "Receptor",
        local: "binding angiotensin II",
    };
    assert_eq!(
        blood(Reader::Nobody, Marks::OnBlood, Ligand::BoundAlone).err(),
        Some(AdmissionError::Compile(CompileDefect::RouteEndpoint {
            law,
            site: Some(site::<VesselSegment>("vessel")?),
            space: Space::Lumen,
            species: Species::AngiotensinII,
        }))
    );
    Ok(())
}

#[test]
fn a_vessel_segment_takes_a_bound_pool_and_a_tissue_site_refuses_one() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    map.contain(root.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    assert_eq!(schema.pool::<AngiotensinII>(vessel.id(), Space::Bound), Ok(()));
    assert_eq!(
        schema.pool::<AngiotensinII>(root.id(), Space::Bound).err(),
        Some(AdmissionError::SpaceOfAnotherClass {
            site: root.id(),
            space: Space::Bound
        })
    );
    Ok(())
}

/// Every space. The match leaves none out, so a new space fails to compile here until the chain names it.
fn spaces() -> impl Iterator<Item = Space> {
    core::iter::successors(Some(Space::Plasma), |space| match space {
        Space::Plasma => Some(Space::Interstitium),
        Space::Interstitium => Some(Space::Cells),
        Space::Cells => Some(Space::Lumen),
        Space::Lumen => Some(Space::Fluid),
        Space::Fluid => Some(Space::Vesicle),
        Space::Vesicle => Some(Space::Cleft),
        Space::Cleft => Some(Space::Bound),
        Space::Bound => Some(Space::Elastic),
        Space::Elastic => Some(Space::Thermal),
        Space::Thermal => Some(Space::Gas),
        Space::Gas => None,
    })
}

#[test]
fn a_bed_a_vessel_segment_and_a_junction_take_a_bound_pool_and_no_enclosed_space_or_nerve_segment_takes_one()
-> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let tissue = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    let enclosure = map.site::<EnclosedSpace>("enclosure", at()?);
    let nerve = map.site::<NerveSegment>("nerve", at()?);
    for site in [vessel.id(), bed.id(), junction.id(), enclosure.id(), nerve.id()] {
        map.contain(tissue.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    map.enclose(&enclosure, &[bed.id()], Compliance::Rigid);
    let mut schema = Schema::new(map.finish()?)?;
    let mut table = vec![
        (bed.id(), Space::Bound, true),
        (vessel.id(), Space::Bound, true),
        (junction.id(), Space::Bound, true),
        (tissue.id(), Space::Bound, false),
        (enclosure.id(), Space::Bound, false),
        (nerve.id(), Space::Bound, false),
    ];
    for space in spaces() {
        table.push((enclosure.id(), space, space == Space::Fluid));
        table.push((nerve.id(), space, false));
    }
    for (site, space, admitted) in table {
        let refused = AdmissionError::SpaceOfAnotherClass { site, space };
        let expected = if admitted { Ok(()) } else { Err(refused) };
        assert_eq!(schema.pool::<AngiotensinII>(site, space), expected);
    }
    Ok(())
}

#[test]
fn the_endocrine_card_reads_a_blood_pools_amount_at_a_landmark_on_blood_and_none_off_it()
-> Result<(), InitializationFailure> {
    let potassium_in_the_vessel = 5.0;
    assert_eq!(
        read_at_a_mark(Reader::EndocrineAmount, "EN", "adrenal")?,
        -potassium_in_the_vessel
    );
    refused_off_blood(Reader::EndocrineAmount, "EN", "adrenal");
    Ok(())
}

#[test]
fn the_endocrine_card_reads_a_receptors_effect_at_a_landmark_on_blood_and_none_off_it()
-> Result<(), InitializationFailure> {
    assert_eq!(read_at_a_mark(Reader::EndocrineEffect, "EN", "adrenal")?, -EFFECT);
    refused_off_blood(Reader::EndocrineEffect, "EN", "adrenal");
    Ok(())
}

#[test]
fn the_nervous_card_reads_a_blood_pools_amount_at_a_landmark_on_blood_and_none_off_it()
-> Result<(), InitializationFailure> {
    let (sodium_in_the_bed, water_in_the_vessel) = (3.5, 2.0);
    assert_eq!(
        read_at_a_mark(Reader::NervousAmount, "NS", "osmoreceptor")?,
        -sodium_in_the_bed
    );
    assert_eq!(
        read_at_a_mark(Reader::NervousAmount, "NS", "volume receptor")?,
        -water_in_the_vessel
    );
    refused_off_blood(Reader::NervousAmount, "NS", "osmoreceptor");
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Nerve {
    Supplied,
    NoneReaches,
    NoReceptor,
}

fn kidney(nerve: Nerve) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let glomerular = map.site::<CapillaryBed>("glomerular bed", at()?);
    let renal = map.site::<Junction>("renal junction", at()?);
    for site in [vessel.id(), glomerular.id(), renal.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), glomerular.id());
    map.connect(Network::Vascular, glomerular.id(), vessel.id());
    map.serves(&glomerular, Tissue::Glomerulus);
    match nerve {
        Nerve::Supplied | Nerve::NoReceptor => map.supply(&renal, &[glomerular.id()]),
        Nerve::NoneReaches => map.unsupplied(&[glomerular.id()]),
    }
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    schema.leave_out(Space::Cells, "a bench with no tissue");
    if nerve != Nerve::NoReceptor {
        schema.carry::<Norepinephrine, Junction>(Space::Cleft);
        schema.carry::<Norepinephrine, Junction>(Space::Bound);
    }
    assemble(schema, |mut body| {
        let class = fast()?;
        still(&mut body)?;
        if nerve != Nerve::NoReceptor {
            receptor::<Junction, Norepinephrine>(&mut body)?;
        }
        let (mut rn, ports) = body.renal()?.parts();
        let beta = ports.junction_effect::<Norepinephrine>();
        let (row, _) = rn.site_field::<Beds<Glomerulus>, Dimensionless>("felt", Admissible::finite());
        let value = rn.site_kernel(|mut k| {
            let effect = k.at_junction(&beta);
            k.finish(effect, rn.every_mode(), class)
        });
        rn.define_at(&row, value);
        body.add(rn.finish());
        body.compile()
    })
}

const FELT: LawName = LawName {
    owner: "RN",
    local: "felt",
};

#[test]
fn the_renal_card_reads_a_receptors_effect_at_the_junction_that_supplies_the_glomerular_bed()
-> Result<(), InitializationFailure> {
    let body = kidney(Nerve::Supplied)?;
    let junction = site::<Junction>("renal junction")?;
    let bed = Context::Site(site::<CapillaryBed>("glomerular bed")?);
    assert_eq!(residual(&body, junction, FELT, bed)?, -EFFECT);
    Ok(())
}

#[test]
fn the_renal_cards_junction_read_is_refused_at_a_bed_no_nerve_reaches_and_at_a_junction_with_no_receptor()
-> Result<(), AdmissionError> {
    assert_eq!(
        kidney(Nerve::NoneReaches).err(),
        Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
            law: FELT,
            site: site::<CapillaryBed>("glomerular bed")?,
        }))
    );
    assert_eq!(
        kidney(Nerve::NoReceptor).err(),
        Some(AdmissionError::Compile(CompileDefect::NoReceptor {
            law: FELT,
            junction: site::<Junction>("renal junction")?,
        }))
    );
    Ok(())
}
