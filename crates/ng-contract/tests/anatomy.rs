use ng_contract::*;

fn at(axial: f64) -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(axial)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

struct Manufactured {
    map: AnatomyBuilder,
    body: Site<TissueSite>,
    organ: Site<TissueSite>,
    vessel: Site<VesselSegment>,
    first: Site<CapillaryBed>,
    second: Site<CapillaryBed>,
    junction: Site<Junction>,
    space: Site<EnclosedSpace>,
    segment: Site<NerveSegment>,
    region: RegionId,
}

fn manufactured() -> Result<Manufactured, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let organ = map.site::<TissueSite>("organ", at(1.0)?);
    let vessel = map.site::<VesselSegment>("vessel", at(2.0)?);
    let first = map.site::<CapillaryBed>("bed 1", at(1.0)?);
    let second = map.site::<CapillaryBed>("bed 2", at(1.0)?);
    let junction = map.site::<Junction>("junction", at(1.0)?);
    let space = map.site::<EnclosedSpace>("space", at(1.0)?);
    let segment = map.site::<NerveSegment>("segment", at(3.0)?);
    for site in [organ.id(), vessel.id(), space.id(), segment.id()] {
        map.contain(body.id(), site);
    }
    for site in [first.id(), second.id(), junction.id()] {
        map.contain(organ.id(), site);
    }
    for (from, to) in [
        (vessel.id(), first.id()),
        (first.id(), second.id()),
        (second.id(), vessel.id()),
    ] {
        map.connect(Network::Vascular, from, to);
    }
    map.enclose(&space, &[second.id()], Compliance::Rigid);
    map.served_by(first.id(), &segment, Afferent::Stretch);
    let region = map.region("organ", organ.id());
    Ok(Manufactured {
        map,
        body,
        organ,
        vessel,
        first,
        second,
        junction,
        space,
        segment,
        region,
    })
}

fn refused(defect: AnatomyDefect) -> Option<AdmissionError> {
    Some(AdmissionError::Anatomy(defect))
}

#[test]
fn the_manufactured_anatomy_builds_and_hashes() -> Result<(), AdmissionError> {
    let once = manufactured()?.map.finish()?.digest();
    assert_eq!(manufactured()?.map.finish()?.digest(), once);
    Ok(())
}

#[test]
fn declaration_order_and_repeated_facts_leave_the_digest_unchanged() -> Result<(), AdmissionError> {
    let before = manufactured()?.map.finish()?.digest();
    let mut map = AnatomyBuilder::new();
    let segment = map.site::<NerveSegment>("segment", at(3.0)?);
    let space = map.site::<EnclosedSpace>("space", at(1.0)?);
    let junction = map.site::<Junction>("junction", at(1.0)?);
    let second = map.site::<CapillaryBed>("bed 2", at(1.0)?);
    let first = map.site::<CapillaryBed>("bed 1", at(1.0)?);
    let vessel = map.site::<VesselSegment>("vessel", at(2.0)?);
    let organ = map.site::<TissueSite>("organ", at(1.0)?);
    let body = map.site::<TissueSite>("body", at(0.0)?);
    for _ in 0..2 {
        map.region("organ", organ.id());
        map.served_by(first.id(), &segment, Afferent::Stretch);
        map.enclose(&space, &[second.id(), second.id()], Compliance::Rigid);
        for (from, to) in [
            (second.id(), vessel.id()),
            (first.id(), second.id()),
            (vessel.id(), first.id()),
        ] {
            map.connect(Network::Vascular, from, to);
        }
        for site in [junction.id(), second.id(), first.id()] {
            map.contain(organ.id(), site);
        }
        for site in [segment.id(), space.id(), vessel.id(), organ.id()] {
            map.contain(body.id(), site);
        }
    }
    assert_eq!(map.finish()?.digest(), before);
    Ok(())
}

#[test]
fn adding_a_site_or_a_relation_changes_the_digest() -> Result<(), AdmissionError> {
    let before = manufactured()?.map.finish()?.digest();
    let mut grown = manufactured()?;
    let extra = grown.map.site::<TissueSite>("extra", at(1.0)?);
    grown.map.contain(grown.body.id(), extra.id());
    assert_ne!(grown.map.finish()?.digest(), before);
    let mut related = manufactured()?;
    related
        .map
        .served_by(related.second.id(), &related.segment, Afferent::Nociceptive);
    assert_ne!(related.map.finish()?.digest(), before);
    Ok(())
}

#[test]
fn a_position_enters_the_digest_by_value() -> Result<(), AdmissionError> {
    let digest = |lateral: f64| -> Result<Digest, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let position = Position::new(Measure::new(0.0)?, Measure::new(lateral)?, Measure::new(0.0)?);
        map.site::<TissueSite>("body", position);
        Ok(map.finish()?.digest())
    };
    assert_eq!(digest(-0.0)?, digest(0.0)?);
    assert_ne!(digest(0.5)?, digest(0.0)?);
    Ok(())
}

#[test]
fn a_regions_members_are_its_containment_subtree() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        body,
        organ,
        vessel,
        first,
        second,
        junction,
        region,
        ..
    } = manufactured()?;
    let whole = map.region("whole", body.id());
    let anatomy = map.finish()?;
    let organ_members = [organ.id(), first.id(), second.id(), junction.id()];
    assert_eq!(anatomy.members(region), Some(&organ_members[..]));
    assert_eq!(anatomy.members(whole).map(<[SiteId]>::len), Some(8));

    let Manufactured { mut map, .. } = manufactured()?;
    let third = map.site::<CapillaryBed>("bed 3", at(1.0)?);
    map.contain(organ.id(), third.id());
    map.connect(Network::Vascular, vessel.id(), third.id());
    map.connect(Network::Vascular, third.id(), vessel.id());
    let grown = [organ.id(), first.id(), second.id(), third.id(), junction.id()];
    assert_eq!(map.finish()?.members(region), Some(&grown[..]));
    Ok(())
}

#[test]
fn a_region_this_anatomy_does_not_name_has_no_members() -> Result<(), AdmissionError> {
    let mut elsewhere = AnatomyBuilder::new();
    let root = elsewhere.site::<TissueSite>("root", at(0.0)?);
    let foreign = elsewhere.region("elsewhere", root.id());
    assert_eq!(manufactured()?.map.finish()?.members(foreign), None);
    Ok(())
}

#[test]
fn the_registry_holds_a_water_pool_for_each_space() -> Result<(), AdmissionError> {
    let Manufactured {
        map,
        vessel,
        first,
        second,
        space,
        ..
    } = manufactured()?;
    let schema = Schema::new(map.finish()?)?;
    let pools: Vec<(SiteId, Space)> = schema.pools().map(|(site, space, _)| (site, space)).collect();
    let expected = [
        (first.id(), Space::Plasma),
        (first.id(), Space::Interstitium),
        (first.id(), Space::Cells),
        (second.id(), Space::Plasma),
        (second.id(), Space::Interstitium),
        (second.id(), Space::Cells),
        (space.id(), Space::Fluid),
        (vessel.id(), Space::Lumen),
    ];
    assert_eq!(pools, expected);
    Ok(())
}

#[test]
fn a_measure_refuses_a_value_that_is_not_finite() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            Measure::<Length>::new(value),
            Err(AdmissionError::NonFinite)
        ));
    }
}

#[test]
fn an_unreachable_bed_is_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        organ,
        vessel,
        ..
    } = manufactured()?;
    let third = map.site::<CapillaryBed>("bed 3", at(1.0)?);
    map.contain(organ.id(), third.id());
    map.connect(Network::Vascular, third.id(), vessel.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::UnreachableBed { bed: "bed 3" })
    );
    Ok(())
}

#[test]
fn an_undrained_bed_is_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        organ,
        vessel,
        ..
    } = manufactured()?;
    let third = map.site::<CapillaryBed>("bed 3", at(1.0)?);
    map.contain(organ.id(), third.id());
    map.connect(Network::Vascular, vessel.id(), third.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::UndrainedBed { bed: "bed 3" })
    );
    Ok(())
}

#[test]
fn a_bed_on_a_second_loop_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, organ, .. } = manufactured()?;
    let loose = map.site::<VesselSegment>("loose vessel", at(1.0)?);
    let third = map.site::<CapillaryBed>("bed 3", at(1.0)?);
    for site in [loose.id(), third.id()] {
        map.contain(organ.id(), site);
    }
    map.connect(Network::Vascular, loose.id(), third.id());
    map.connect(Network::Vascular, third.id(), loose.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::UnreachableBed { bed: "bed 3" })
    );
    Ok(())
}

#[test]
fn a_loop_of_beds_alone_is_no_circulation() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let first = map.site::<CapillaryBed>("bed a", at(1.0)?);
    let second = map.site::<CapillaryBed>("bed b", at(1.0)?);
    for site in [first.id(), second.id()] {
        map.contain(body.id(), site);
    }
    map.connect(Network::Vascular, first.id(), second.id());
    map.connect(Network::Vascular, second.id(), first.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::UnreachableBed { bed: "bed a" })
    );
    Ok(())
}

#[test]
fn a_bed_fed_with_no_circulation_to_return_to_is_undrained() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let inlet = map.site::<VesselSegment>("inlet", at(1.0)?);
    let bed = map.site::<CapillaryBed>("bed", at(1.0)?);
    let outlet = map.site::<VesselSegment>("outlet", at(1.0)?);
    for site in [inlet.id(), bed.id(), outlet.id()] {
        map.contain(body.id(), site);
    }
    map.connect(Network::Vascular, inlet.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), outlet.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::UndrainedBed { bed: "bed" })
    );
    Ok(())
}

#[test]
fn an_anatomy_without_beds_needs_no_circulation() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let reservoir = map.site::<VesselSegment>("reservoir", at(1.0)?);
    map.contain(body.id(), reservoir.id());
    assert!(map.finish().is_ok());
    assert!(AnatomyBuilder::new().finish().is_ok());
    Ok(())
}

fn organ_bed(
    declare: impl FnOnce(&mut AnatomyBuilder, SiteId, SiteId, [Site<EnclosedSpace>; 2]),
) -> Result<Result<Anatomy, AdmissionError>, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let organ = map.site::<TissueSite>("organ", at(1.0)?);
    let vessel = map.site::<VesselSegment>("vessel", at(1.0)?);
    let bed = map.site::<CapillaryBed>("bed", at(1.0)?);
    let near = map.site::<EnclosedSpace>("near", at(1.0)?);
    let far = map.site::<EnclosedSpace>("far", at(1.0)?);
    for site in [organ.id(), vessel.id(), near.id(), far.id()] {
        map.contain(body.id(), site);
    }
    map.contain(organ.id(), bed.id());
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    declare(&mut map, organ.id(), bed.id(), [near, far]);
    Ok(map.finish())
}

#[test]
fn a_bed_inside_an_enclosed_tissue_site_has_to_be_named() -> Result<(), AdmissionError> {
    let found = organ_bed(|map, organ, _, [near, far]| {
        map.enclose(&near, &[organ], Compliance::Rigid);
        map.enclose(&far, &[], Compliance::Rigid);
    })?;
    assert_eq!(
        found.err(),
        refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
    );
    let named = organ_bed(|map, organ, bed, [near, far]| {
        map.enclose(&near, &[organ, bed], Compliance::Rigid);
        map.enclose(&far, &[], Compliance::Rigid);
    })?;
    assert!(named.is_ok());
    Ok(())
}

#[test]
fn a_bed_cannot_sit_in_one_enclosure_inside_a_site_in_another() -> Result<(), AdmissionError> {
    let found = organ_bed(|map, organ, bed, [near, far]| {
        map.enclose(&near, &[bed], Compliance::Rigid);
        map.enclose(&far, &[organ], Compliance::Rigid);
    })?;
    assert_eq!(
        found.err(),
        refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
    );
    let nested = organ_bed(|map, organ, bed, [near, far]| {
        map.enclose(&near, &[bed], Compliance::Rigid);
        map.enclose(&far, &[organ, near.id()], Compliance::Rigid);
    })?;
    assert!(nested.is_ok());
    Ok(())
}

#[test]
fn a_space_that_contains_a_bed_has_to_enclose_it() -> Result<(), AdmissionError> {
    let spaced = |encloses: bool| -> Result<Result<Anatomy, AdmissionError>, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let body = map.site::<TissueSite>("body", at(0.0)?);
        let vessel = map.site::<VesselSegment>("vessel", at(1.0)?);
        let bed = map.site::<CapillaryBed>("bed", at(1.0)?);
        let space = map.site::<EnclosedSpace>("space", at(1.0)?);
        for site in [vessel.id(), space.id()] {
            map.contain(body.id(), site);
        }
        map.contain(space.id(), bed.id());
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
        let inside = if encloses { vec![bed.id()] } else { vec![] };
        map.enclose(&space, &inside, Compliance::Rigid);
        Ok(map.finish())
    };
    assert_eq!(
        spaced(false)?.err(),
        refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
    );
    assert!(spaced(true)?.is_ok());
    Ok(())
}

#[test]
fn a_site_enclosed_twice_is_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        body,
        second,
        ..
    } = manufactured()?;
    let other = map.site::<EnclosedSpace>("space 2", at(1.0)?);
    map.contain(body.id(), other.id());
    map.enclose(&other, &[second.id()], Compliance::Rigid);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::EnclosedTwice { site: "bed 2" })
    );
    Ok(())
}

#[test]
fn a_site_this_anatomy_does_not_declare_is_refused() -> Result<(), AdmissionError> {
    let mut elsewhere = AnatomyBuilder::new();
    let unplaced = elsewhere.site::<CapillaryBed>("bed 9", at(1.0)?);
    let Manufactured { mut map, organ, .. } = manufactured()?;
    map.contain(organ.id(), unplaced.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "bed 9" })
    );

    let other_class = elsewhere.site::<CapillaryBed>("junction", at(1.0)?);
    let Manufactured { mut map, organ, .. } = manufactured()?;
    map.contain(organ.id(), other_class.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "junction" })
    );
    Ok(())
}

#[test]
fn a_containment_cycle_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    let a = map.site::<TissueSite>("loop a", at(1.0)?);
    let b = map.site::<TissueSite>("loop b", at(1.0)?);
    map.contain(a.id(), b.id());
    map.contain(b.id(), a.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ContainmentCycle { site: "loop a" })
    );

    let mut map = AnatomyBuilder::new();
    let mut tissue =
        |key| -> Result<SiteId, AdmissionError> { Ok(map.site::<TissueSite>(key, at(0.0)?).id()) };
    let (a, b, c, x, y) = (
        tissue("a")?,
        tissue("b")?,
        tissue("c")?,
        tissue("x")?,
        tissue("y")?,
    );
    for (parent, child) in [(x, a), (y, x), (x, y), (c, b), (b, c)] {
        map.contain(parent, child);
    }
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ContainmentCycle { site: "b" })
    );
    Ok(())
}

#[test]
fn an_orphan_site_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    map.site::<TissueSite>("stray", at(1.0)?);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::OrphanSite { site: "stray" })
    );
    Ok(())
}

#[test]
fn the_orphan_named_does_not_depend_on_declaration_order() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("a stray", at(1.0)?);
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let organ = map.site::<TissueSite>("organ", at(1.0)?);
    map.contain(body.id(), organ.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::OrphanSite { site: "a stray" })
    );
    Ok(())
}

#[test]
fn a_site_declared_twice_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    map.site::<TissueSite>("organ", at(1.0)?);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::DeclaredTwice { site: "organ" })
    );
    Ok(())
}

#[test]
fn a_region_key_on_two_roots_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, body, .. } = manufactured()?;
    map.region("organ", body.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::RegionTwice { region: "organ" })
    );
    Ok(())
}

#[test]
fn a_vascular_edge_at_a_site_that_carries_no_blood_is_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        vessel,
        junction,
        ..
    } = manufactured()?;
    map.connect(Network::Vascular, vessel.id(), junction.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::WrongRelation { site: "junction" })
    );
    Ok(())
}

#[test]
fn a_site_contained_twice_is_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map, body, first, ..
    } = manufactured()?;
    map.contain(body.id(), first.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ContainedTwice { site: "bed 1" })
    );
    Ok(())
}

#[test]
fn a_space_given_two_compliances_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, space, .. } = manufactured()?;
    map.enclose(&space, &[], Compliance::Held { card: "held card" });
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ComplianceTwice { space: "space" })
    );
    Ok(())
}

#[test]
fn a_space_with_no_compliance_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, body, .. } = manufactured()?;
    let other = map.site::<EnclosedSpace>("space 2", at(1.0)?);
    map.contain(body.id(), other.id());
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::NoCompliance { space: "space 2" })
    );
    Ok(())
}

#[test]
fn spaces_that_enclose_each_other_are_refused() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map, body, space, ..
    } = manufactured()?;
    let other = map.site::<EnclosedSpace>("space 2", at(1.0)?);
    map.contain(body.id(), other.id());
    map.enclose(&other, &[space.id()], Compliance::Rigid);
    map.enclose(&space, &[other.id()], Compliance::Rigid);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::EnclosureCycle { space: "space" })
    );
    Ok(())
}

#[test]
fn a_bed_that_serves_two_tissues_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, first, .. } = manufactured()?;
    map.serves(&first, Tissue::Liver);
    map.serves(&first, Tissue::Gut);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ServesTwice { site: "bed 1" })
    );
    Ok(())
}

#[test]
fn a_tissue_enters_the_digest_and_its_repeat_is_one_fact() -> Result<(), AdmissionError> {
    let served = |times: usize| -> Result<Digest, AdmissionError> {
        let Manufactured { mut map, first, .. } = manufactured()?;
        for _ in 0..times {
            map.serves(&first, Tissue::Liver);
        }
        Ok(map.finish()?.digest())
    };
    assert_ne!(served(1)?, served(0)?);
    assert_eq!(served(2)?, served(1)?);
    Ok(())
}

#[test]
fn a_vein_enters_the_digest_and_its_repeat_is_one_fact() -> Result<(), AdmissionError> {
    let marked = |times: usize| -> Result<Digest, AdmissionError> {
        let Manufactured { mut map, vessel, .. } = manufactured()?;
        for _ in 0..times {
            map.vein(&vessel);
        }
        Ok(map.finish()?.digest())
    };
    assert_ne!(marked(1)?, marked(0)?);
    assert_eq!(marked(2)?, marked(1)?);
    Ok(())
}

#[test]
fn a_vein_off_the_vascular_network_is_refused() -> Result<(), AdmissionError> {
    for network in [None, Some(Network::Urinary), Some(Network::Gut)] {
        let map_with = |marked: bool| -> Result<AnatomyBuilder, AdmissionError> {
            let Manufactured {
                mut map, body, first, ..
            } = manufactured()?;
            let stray = map.site::<VesselSegment>("stray", at(0.0)?);
            let lumen = map.site::<VesselSegment>("lumen", at(0.0)?);
            map.contain(body.id(), stray.id());
            map.contain(body.id(), lumen.id());
            match network {
                Some(Network::Urinary) => map.connect(Network::Urinary, first.id(), stray.id()),
                Some(network) => map.connect(network, stray.id(), lumen.id()),
                None => {}
            }
            if marked {
                map.vein(&stray);
            }
            Ok(map)
        };
        assert!(map_with(false)?.finish().is_ok(), "{network:?}");
        assert_eq!(
            map_with(true)?.finish().err(),
            refused(AnatomyDefect::VeinOffVascularNetwork { site: "stray" }),
            "{network:?}"
        );
    }
    Ok(())
}

#[test]
fn a_vein_that_only_receives_blood_is_admitted() -> Result<(), AdmissionError> {
    let Manufactured {
        mut map,
        body,
        vessel,
        ..
    } = manufactured()?;
    let blind = map.site::<VesselSegment>("blind", at(0.0)?);
    map.contain(body.id(), blind.id());
    map.connect(Network::Vascular, vessel.id(), blind.id());
    map.vein(&blind);
    assert!(map.finish().is_ok());
    Ok(())
}

fn ring_map(
    tissue: bool,
    veins: &[&str],
    sampled: &[&str],
) -> Result<(AnatomyBuilder, Site<CapillaryBed>), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at(0.0)?);
    let artery = map.site::<VesselSegment>("artery", at(0.0)?);
    let bed = map.site::<CapillaryBed>("bed", at(0.0)?);
    let upper = map.site::<VesselSegment>("upper vein", at(0.0)?);
    let lower = map.site::<VesselSegment>("lower vein", at(0.0)?);
    let sites = [artery.id(), bed.id(), upper.id(), lower.id()];
    for (next, &site) in sites.iter().enumerate() {
        map.contain(body.id(), site);
        map.connect(Network::Vascular, site, sites[(next + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    if tissue {
        map.serves(&bed, Tissue::Muscle);
    }
    for &vein in veins {
        map.vein(if vein == "upper vein" { &upper } else { &lower });
    }
    for &segment in sampled {
        map.sample(if segment == "artery" { &artery } else { &upper });
    }
    Ok((map, bed))
}

fn ring(tissue: bool, veins: &[&str], sampled: &[&str]) -> Result<Digest, AdmissionError> {
    Ok(ring_map(tissue, veins, sampled)?.0.finish()?.digest())
}

fn number(out: &mut Vec<u8>, number: u64) {
    out.extend_from_slice(&number.to_be_bytes());
}

fn site_id(out: &mut Vec<u8>, key: &str, class: Class) {
    number(out, key.len() as u64);
    out.extend_from_slice(key.as_bytes());
    number(out, class as u64);
}

fn ring_bytes(tissue: bool, veins: &[&str], sampled: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    let tag = "ng-contract anatomy 1";
    number(&mut out, tag.len() as u64);
    out.extend_from_slice(tag.as_bytes());
    let sites = [
        ("artery", Class::VesselSegment),
        ("bed", Class::CapillaryBed),
        ("body", Class::TissueSite),
        ("lower vein", Class::VesselSegment),
        ("upper vein", Class::VesselSegment),
    ];
    number(&mut out, sites.len() as u64);
    for (key, class) in sites {
        site_id(&mut out, key, class);
        for _ in 0..3 {
            number(&mut out, 0);
        }
    }
    let contains: &[u64] = &[0, 2, 1, 2, 3, 2, 4, 2];
    let vascular: &[u64] = &[0, 1, 1, 4, 3, 0, 4, 3];
    let none: &[u64] = &[];
    for (count, pairs) in [(4, contains), (0, none), (0, none), (4, vascular)] {
        number(&mut out, count);
        for &index in pairs {
            number(&mut out, index);
        }
    }
    for _ in 0..5 {
        number(&mut out, 0);
    }
    number(&mut out, 4);
    for key in ["artery", "bed", "lower vein", "upper vein"] {
        let class = if key == "bed" {
            Class::CapillaryBed
        } else {
            Class::VesselSegment
        };
        site_id(&mut out, key, class);
    }
    number(&mut out, 0);
    if tissue {
        number(&mut out, u64::MAX);
        number(&mut out, 1);
        site_id(&mut out, "bed", Class::CapillaryBed);
        number(&mut out, Tissue::Muscle as u64);
    }
    if !veins.is_empty() {
        number(&mut out, u64::MAX - 1);
        number(&mut out, veins.len() as u64);
        for key in veins {
            site_id(&mut out, key, Class::VesselSegment);
        }
    }
    if !sampled.is_empty() {
        number(&mut out, u64::MAX - 2);
        number(&mut out, sampled.len() as u64);
        for key in sampled {
            site_id(&mut out, key, Class::VesselSegment);
        }
    }
    out
}

fn ring_by_hand(tissue: bool, veins: &[&str], sampled: &[&str]) -> Digest {
    Digest::of_canonical(&ring_bytes(tissue, veins, sampled))
}

#[test]
fn a_marked_map_seals_its_veins_in_key_order_after_its_tissues() -> Result<(), AdmissionError> {
    assert_eq!(
        ring(true, &["upper vein", "lower vein"], &[])?,
        ring_by_hand(true, &["lower vein", "upper vein"], &[])
    );
    assert_eq!(ring(true, &[], &[])?, ring_by_hand(true, &[], &[]));
    assert_eq!(
        ring(false, &["upper vein"], &[])?,
        ring_by_hand(false, &["upper vein"], &[])
    );
    assert_eq!(
        ring(false, &["lower vein"], &[])?,
        ring_by_hand(false, &["lower vein"], &[])
    );
    assert_ne!(
        ring(false, &["upper vein"], &[])?,
        ring(false, &["lower vein"], &[])?
    );
    Ok(())
}

#[test]
fn a_sampled_map_seals_its_samples_in_key_order_after_its_veins() -> Result<(), AdmissionError> {
    let both = ["upper vein", "artery"];
    assert_eq!(
        ring(true, &["upper vein"], &both)?,
        ring_by_hand(true, &["upper vein"], &["artery", "upper vein"])
    );
    assert_eq!(
        ring(false, &[], &["artery"])?,
        ring_by_hand(false, &[], &["artery"])
    );
    assert_eq!(
        ring(false, &[], &["artery", "artery"])?,
        ring(false, &[], &["artery"])?
    );
    assert_ne!(ring(false, &[], &["artery"])?, ring(false, &[], &[])?);
    assert_ne!(
        ring(false, &["upper vein"], &[])?,
        ring(false, &[], &["upper vein"])?
    );
    Ok(())
}

#[test]
fn a_sampled_segment_off_the_vascular_network_is_refused() -> Result<(), AdmissionError> {
    for network in [None, Some(Network::Urinary), Some(Network::Gut)] {
        let map_with = |sampled: bool| -> Result<AnatomyBuilder, AdmissionError> {
            let Manufactured {
                mut map, body, first, ..
            } = manufactured()?;
            let stray = map.site::<VesselSegment>("stray", at(0.0)?);
            let lumen = map.site::<VesselSegment>("lumen", at(0.0)?);
            map.contain(body.id(), stray.id());
            map.contain(body.id(), lumen.id());
            match network {
                Some(Network::Urinary) => map.connect(Network::Urinary, first.id(), stray.id()),
                Some(network) => map.connect(network, stray.id(), lumen.id()),
                None => {}
            }
            if sampled {
                map.sample(&stray);
            }
            Ok(map)
        };
        assert!(map_with(false)?.finish().is_ok(), "{network:?}");
        assert_eq!(
            map_with(true)?.finish().err(),
            refused(AnatomyDefect::SampledOffVascularNetwork { site: "stray" }),
            "{network:?}"
        );
    }
    Ok(())
}

#[test]
fn a_sample_this_anatomy_does_not_declare_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    let elsewhere = AnatomyBuilder::new().site::<VesselSegment>("elsewhere", at(0.0)?);
    map.sample(&elsewhere);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "elsewhere" })
    );
    Ok(())
}

#[test]
fn a_vein_this_anatomy_does_not_declare_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    let elsewhere = AnatomyBuilder::new().site::<VesselSegment>("elsewhere", at(0.0)?);
    map.vein(&elsewhere);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "elsewhere" })
    );
    Ok(())
}

#[test]
fn a_map_that_marks_no_vein_keeps_the_digest_it_had_before_veins() -> Result<(), AdmissionError> {
    let digest = manufactured()?.map.finish()?.digest();
    let hex: String = (digest.as_bytes().iter())
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hex,
        "8a829560b4b67915e7ae30543902f322c1a1c03a5b7dee9fbca3d7ce5b25263b"
    );
    Ok(())
}

fn collapsible(marks: &[&str]) -> Result<Digest, AdmissionError> {
    let Manufactured {
        mut map,
        first,
        second,
        ..
    } = manufactured()?;
    for &mark in marks {
        map.collapsible_bed(if mark == "bed 1" { &first } else { &second });
    }
    Ok(map.finish()?.digest())
}

#[test]
fn a_collapsible_bed_enters_the_digest_and_its_repeat_is_one_fact() -> Result<(), AdmissionError> {
    assert_ne!(collapsible(&["bed 1"])?, collapsible(&[])?);
    assert_eq!(collapsible(&["bed 1", "bed 1"])?, collapsible(&["bed 1"])?);
    Ok(())
}

#[test]
fn two_collapsible_beds_seal_apart_from_one_and_in_either_order() -> Result<(), AdmissionError> {
    assert_ne!(collapsible(&["bed 1", "bed 2"])?, collapsible(&["bed 1"])?);
    assert_ne!(collapsible(&["bed 1"])?, collapsible(&["bed 2"])?);
    assert_eq!(
        collapsible(&["bed 2", "bed 1"])?,
        collapsible(&["bed 1", "bed 2"])?
    );
    Ok(())
}

#[test]
fn a_map_seals_its_collapsible_beds_after_its_samples_and_no_block_when_it_marks_none()
-> Result<(), AdmissionError> {
    for marked in [false, true] {
        let (mut map, bed) = ring_map(true, &["upper vein"], &["artery"])?;
        let mut by_hand = ring_bytes(true, &["upper vein"], &["artery"]);
        if marked {
            map.collapsible_bed(&bed);
            number(&mut by_hand, u64::MAX - 3);
            number(&mut by_hand, 1);
            site_id(&mut by_hand, "bed", Class::CapillaryBed);
        }
        assert_eq!(map.finish()?.digest(), Digest::of_canonical(&by_hand), "{marked}");
    }
    Ok(())
}

#[test]
fn a_collapsible_bed_this_anatomy_does_not_declare_is_refused() -> Result<(), AdmissionError> {
    let Manufactured { mut map, .. } = manufactured()?;
    let elsewhere = AnatomyBuilder::new().site::<CapillaryBed>("elsewhere", at(0.0)?);
    map.collapsible_bed(&elsewhere);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "elsewhere" })
    );
    Ok(())
}

#[test]
fn a_collapsible_bed_off_the_vascular_network_is_refused_as_any_bed_is() -> Result<(), AdmissionError> {
    for marked in [false, true] {
        let Manufactured { mut map, organ, .. } = manufactured()?;
        let stray = map.site::<CapillaryBed>("stray", at(1.0)?);
        map.contain(organ.id(), stray.id());
        if marked {
            map.collapsible_bed(&stray);
        }
        assert_eq!(
            map.finish().err(),
            refused(AnatomyDefect::UnreachableBed { bed: "stray" }),
            "{marked}"
        );
    }
    Ok(())
}
