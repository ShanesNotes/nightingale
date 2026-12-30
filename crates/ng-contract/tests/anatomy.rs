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
    for s in [organ.id(), vessel.id(), space.id(), segment.id()] {
        map.contain(body.id(), s);
    }
    for s in [first.id(), second.id(), junction.id()] {
        map.contain(organ.id(), s);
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
    for s in [organ.id(), vessel.id(), near.id(), far.id()] {
        map.contain(body.id(), s);
    }
    map.contain(organ.id(), bed.id());
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    declare(&mut map, organ.id(), bed.id(), [near, far]);
    Ok(map.finish())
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
    for &seg in sampled {
        map.sample(if seg == "artery" { &artery } else { &upper });
    }
    Ok((map, bed))
}

fn ring(tissue: bool, veins: &[&str], sampled: &[&str]) -> Result<Digest, AdmissionError> {
    Ok(ring_map(tissue, veins, sampled)?.0.finish()?.digest())
}

fn number(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(&n.to_be_bytes());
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
        for &idx in pairs {
            number(&mut out, idx);
        }
    }
    for _ in 0..5 {
        number(&mut out, 0);
    }
    number(&mut out, 4);
    for key in ["artery", "bed", "lower vein", "upper vein"] {
        site_id(
            &mut out,
            key,
            if key == "bed" {
                Class::CapillaryBed
            } else {
                Class::VesselSegment
            },
        );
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
fn anatomy_digest_invariants_regions_and_water_pools() -> Result<(), AdmissionError> {
    let before = manufactured()?.map.finish()?.digest();
    assert_eq!(manufactured()?.map.finish()?.digest(), before);

    let mut rev = AnatomyBuilder::new();
    let segment = rev.site::<NerveSegment>("segment", at(3.0)?);
    let space = rev.site::<EnclosedSpace>("space", at(1.0)?);
    let junction = rev.site::<Junction>("junction", at(1.0)?);
    let second = rev.site::<CapillaryBed>("bed 2", at(1.0)?);
    let first = rev.site::<CapillaryBed>("bed 1", at(1.0)?);
    let vessel = rev.site::<VesselSegment>("vessel", at(2.0)?);
    let organ = rev.site::<TissueSite>("organ", at(1.0)?);
    let body = rev.site::<TissueSite>("body", at(0.0)?);
    for _ in 0..2 {
        rev.region("organ", organ.id());
        rev.served_by(first.id(), &segment, Afferent::Stretch);
        rev.enclose(&space, &[second.id(), second.id()], Compliance::Rigid);
        for (fr, to) in [
            (second.id(), vessel.id()),
            (first.id(), second.id()),
            (vessel.id(), first.id()),
        ] {
            rev.connect(Network::Vascular, fr, to);
        }
        for s in [junction.id(), second.id(), first.id()] {
            rev.contain(organ.id(), s);
        }
        for s in [segment.id(), space.id(), vessel.id(), organ.id()] {
            rev.contain(body.id(), s);
        }
    }
    assert_eq!(rev.finish()?.digest(), before);

    let mut grown = manufactured()?;
    let extra = grown.map.site::<TissueSite>("extra", at(1.0)?);
    grown.map.contain(grown.body.id(), extra.id());
    assert_ne!(grown.map.finish()?.digest(), before);

    let mut related = manufactured()?;
    related
        .map
        .served_by(related.second.id(), &related.segment, Afferent::Nociceptive);
    assert_ne!(related.map.finish()?.digest(), before);

    let pos_digest = |lat: f64| -> Result<Digest, AdmissionError> {
        let mut m = AnatomyBuilder::new();
        m.site::<TissueSite>(
            "body",
            Position::new(Measure::new(0.0)?, Measure::new(lat)?, Measure::new(0.0)?),
        );
        Ok(m.finish()?.digest())
    };
    assert_eq!(pos_digest(-0.0)?, pos_digest(0.0)?);
    assert_ne!(pos_digest(0.5)?, pos_digest(0.0)?);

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
    assert_eq!(
        anatomy.members(region),
        Some(&[organ.id(), first.id(), second.id(), junction.id()][..])
    );
    assert_eq!(anatomy.members(whole).map(<[SiteId]>::len), Some(8));

    let mut m2 = manufactured()?.map;
    let third = m2.site::<CapillaryBed>("bed 3", at(1.0)?);
    m2.contain(organ.id(), third.id());
    m2.connect(Network::Vascular, vessel.id(), third.id());
    m2.connect(Network::Vascular, third.id(), vessel.id());
    assert_eq!(
        m2.finish()?.members(region),
        Some(&[organ.id(), first.id(), second.id(), third.id(), junction.id()][..])
    );

    let mut elsewhere = AnatomyBuilder::new();
    let r0 = elsewhere.site::<TissueSite>("root", at(0.0)?);
    let foreign = elsewhere.region("elsewhere", r0.id());
    assert_eq!(manufactured()?.map.finish()?.members(foreign), None);

    let mf = manufactured()?;
    let pools: Vec<_> = Schema::new(mf.map.finish()?)?
        .pools()
        .map(|(s, sp, _)| (s, sp))
        .collect();
    assert_eq!(
        pools,
        [
            (mf.first.id(), Space::Plasma),
            (mf.first.id(), Space::Interstitium),
            (mf.first.id(), Space::Cells),
            (mf.second.id(), Space::Plasma),
            (mf.second.id(), Space::Interstitium),
            (mf.second.id(), Space::Cells),
            (mf.space.id(), Space::Fluid),
            (mf.vessel.id(), Space::Lumen),
        ]
    );

    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            Measure::<Length>::new(v),
            Err(AdmissionError::NonFinite)
        ));
    }

    let mut no_beds = AnatomyBuilder::new();
    let b0 = no_beds.site::<TissueSite>("body", at(0.0)?);
    let res = no_beds.site::<VesselSegment>("reservoir", at(1.0)?);
    no_beds.contain(b0.id(), res.id());
    assert!(no_beds.finish().is_ok());
    assert!(AnatomyBuilder::new().finish().is_ok());

    let served = |n: usize| -> Result<Digest, AdmissionError> {
        let mut mf = manufactured()?;
        for _ in 0..n {
            mf.map.serves(&mf.first, Tissue::Liver);
        }
        Ok(mf.map.finish()?.digest())
    };
    assert_ne!(served(1)?, served(0)?);
    assert_eq!(served(2)?, served(1)?);

    let marked = |n: usize| -> Result<Digest, AdmissionError> {
        let mut mf = manufactured()?;
        for _ in 0..n {
            mf.map.vein(&mf.vessel);
        }
        Ok(mf.map.finish()?.digest())
    };
    assert_ne!(marked(1)?, marked(0)?);
    assert_eq!(marked(2)?, marked(1)?);
    Ok(())
}

#[test]
fn anatomy_defect_table() -> Result<(), AdmissionError> {
    type DefectCase = (fn(&mut Manufactured), AnatomyDefect);
    let cases: &[DefectCase] = &[
        (
            |m| {
                let b3 = m.map.site::<CapillaryBed>("bed 3", at(1.0).expect("pos"));
                m.map.contain(m.organ.id(), b3.id());
                m.map.connect(Network::Vascular, b3.id(), m.vessel.id());
            },
            AnatomyDefect::UnreachableBed { bed: "bed 3" },
        ),
        (
            |m| {
                let b3 = m.map.site::<CapillaryBed>("bed 3", at(1.0).expect("pos"));
                m.map.contain(m.organ.id(), b3.id());
                m.map.connect(Network::Vascular, m.vessel.id(), b3.id());
            },
            AnatomyDefect::UndrainedBed { bed: "bed 3" },
        ),
        (
            |m| {
                let lv = m.map.site::<VesselSegment>("loose vessel", at(1.0).expect("pos"));
                let b3 = m.map.site::<CapillaryBed>("bed 3", at(1.0).expect("pos"));
                m.map.contain(m.organ.id(), lv.id());
                m.map.contain(m.organ.id(), b3.id());
                m.map.connect(Network::Vascular, lv.id(), b3.id());
                m.map.connect(Network::Vascular, b3.id(), lv.id());
            },
            AnatomyDefect::UnreachableBed { bed: "bed 3" },
        ),
        (
            |m| {
                let other = m.map.site::<EnclosedSpace>("space 2", at(1.0).expect("pos"));
                m.map.contain(m.body.id(), other.id());
                m.map.enclose(&other, &[m.second.id()], Compliance::Rigid);
            },
            AnatomyDefect::EnclosedTwice { site: "bed 2" },
        ),
        (
            |m| {
                let unplaced = AnatomyBuilder::new().site::<CapillaryBed>("bed 9", at(1.0).expect("pos"));
                m.map.contain(m.organ.id(), unplaced.id());
            },
            AnatomyDefect::Undeclared { site: "bed 9" },
        ),
        (
            |m| {
                let other_cls = AnatomyBuilder::new().site::<CapillaryBed>("junction", at(1.0).expect("pos"));
                m.map.contain(m.organ.id(), other_cls.id());
            },
            AnatomyDefect::Undeclared { site: "junction" },
        ),
        (
            |m| {
                let a = m.map.site::<TissueSite>("loop a", at(1.0).expect("pos"));
                let b = m.map.site::<TissueSite>("loop b", at(1.0).expect("pos"));
                m.map.contain(a.id(), b.id());
                m.map.contain(b.id(), a.id());
            },
            AnatomyDefect::ContainmentCycle { site: "loop a" },
        ),
        (
            |m| {
                m.map.site::<TissueSite>("stray", at(1.0).expect("pos"));
            },
            AnatomyDefect::OrphanSite { site: "stray" },
        ),
        (
            |m| {
                m.map.site::<TissueSite>("organ", at(1.0).expect("pos"));
            },
            AnatomyDefect::DeclaredTwice { site: "organ" },
        ),
        (
            |m| {
                m.map.region("organ", m.body.id());
            },
            AnatomyDefect::RegionTwice { region: "organ" },
        ),
        (
            |m| {
                m.map.connect(Network::Vascular, m.vessel.id(), m.junction.id());
            },
            AnatomyDefect::WrongRelation { site: "junction" },
        ),
        (
            |m| {
                m.map.contain(m.body.id(), m.first.id());
            },
            AnatomyDefect::ContainedTwice { site: "bed 1" },
        ),
        (
            |m| {
                m.map
                    .enclose(&m.space, &[], Compliance::Held { card: "held card" });
            },
            AnatomyDefect::ComplianceTwice { space: "space" },
        ),
        (
            |m| {
                let other = m.map.site::<EnclosedSpace>("space 2", at(1.0).expect("pos"));
                m.map.contain(m.body.id(), other.id());
            },
            AnatomyDefect::NoCompliance { space: "space 2" },
        ),
        (
            |m| {
                let other = m.map.site::<EnclosedSpace>("space 2", at(1.0).expect("pos"));
                m.map.contain(m.body.id(), other.id());
                m.map.enclose(&other, &[m.space.id()], Compliance::Rigid);
                m.map.enclose(&m.space, &[other.id()], Compliance::Rigid);
            },
            AnatomyDefect::EnclosureCycle { space: "space" },
        ),
        (
            |m| {
                let ew = AnatomyBuilder::new().site::<VesselSegment>("elsewhere", at(0.0).expect("pos"));
                m.map.sample(&ew);
            },
            AnatomyDefect::Undeclared { site: "elsewhere" },
        ),
        (
            |m| {
                let ew = AnatomyBuilder::new().site::<VesselSegment>("elsewhere", at(0.0).expect("pos"));
                m.map.vein(&ew);
            },
            AnatomyDefect::Undeclared { site: "elsewhere" },
        ),
    ];
    for &(mutate, expected) in cases {
        let mut mf = manufactured()?;
        mutate(&mut mf);
        assert_eq!(mf.map.finish().err(), refused(expected), "{expected:?}");
    }

    let mut beds_only = AnatomyBuilder::new();
    let b0 = beds_only.site::<TissueSite>("body", at(0.0)?);
    let ba = beds_only.site::<CapillaryBed>("bed a", at(1.0)?);
    let bb = beds_only.site::<CapillaryBed>("bed b", at(1.0)?);
    beds_only.contain(b0.id(), ba.id());
    beds_only.contain(b0.id(), bb.id());
    beds_only.connect(Network::Vascular, ba.id(), bb.id());
    beds_only.connect(Network::Vascular, bb.id(), ba.id());
    assert_eq!(
        beds_only.finish().err(),
        refused(AnatomyDefect::UnreachableBed { bed: "bed a" })
    );

    let mut open_line = AnatomyBuilder::new();
    let b0 = open_line.site::<TissueSite>("body", at(0.0)?);
    let inl = open_line.site::<VesselSegment>("inlet", at(1.0)?);
    let bd = open_line.site::<CapillaryBed>("bed", at(1.0)?);
    let outl = open_line.site::<VesselSegment>("outlet", at(1.0)?);
    for s in [inl.id(), bd.id(), outl.id()] {
        open_line.contain(b0.id(), s);
    }
    open_line.connect(Network::Vascular, inl.id(), bd.id());
    open_line.connect(Network::Vascular, bd.id(), outl.id());
    assert_eq!(
        open_line.finish().err(),
        refused(AnatomyDefect::UndrainedBed { bed: "bed" })
    );

    let mut cyc = AnatomyBuilder::new();
    let mut ts = |k| cyc.site::<TissueSite>(k, at(0.0).expect("pos")).id();
    let (ca, cb, cc, cx, cy) = (ts("a"), ts("b"), ts("c"), ts("x"), ts("y"));
    for (p, c) in [(cx, ca), (cy, cx), (cx, cy), (cc, cb), (cb, cc)] {
        cyc.contain(p, c);
    }
    assert_eq!(
        cyc.finish().err(),
        refused(AnatomyDefect::ContainmentCycle { site: "b" })
    );

    let mut orp = AnatomyBuilder::new();
    orp.site::<TissueSite>("a stray", at(1.0)?);
    let ob = orp.site::<TissueSite>("body", at(0.0)?);
    let oo = orp.site::<TissueSite>("organ", at(1.0)?);
    orp.contain(ob.id(), oo.id());
    assert_eq!(
        orp.finish().err(),
        refused(AnatomyDefect::OrphanSite { site: "a stray" })
    );

    assert_eq!(
        organ_bed(|m, organ, _, [near, far]| {
            m.enclose(&near, &[organ], Compliance::Rigid);
            m.enclose(&far, &[], Compliance::Rigid);
        })?
        .err(),
        refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
    );
    assert!(
        organ_bed(|m, organ, bed, [near, far]| {
            m.enclose(&near, &[organ, bed], Compliance::Rigid);
            m.enclose(&far, &[], Compliance::Rigid);
        })?
        .is_ok()
    );
    assert_eq!(
        organ_bed(|m, organ, bed, [near, far]| {
            m.enclose(&near, &[bed], Compliance::Rigid);
            m.enclose(&far, &[organ], Compliance::Rigid);
        })?
        .err(),
        refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
    );
    assert!(
        organ_bed(|m, organ, bed, [near, far]| {
            m.enclose(&near, &[bed], Compliance::Rigid);
            m.enclose(&far, &[organ, near.id()], Compliance::Rigid);
        })?
        .is_ok()
    );

    for encloses in [false, true] {
        let mut m = AnatomyBuilder::new();
        let b0 = m.site::<TissueSite>("body", at(0.0)?);
        let v = m.site::<VesselSegment>("vessel", at(1.0)?);
        let bd = m.site::<CapillaryBed>("bed", at(1.0)?);
        let sp = m.site::<EnclosedSpace>("space", at(1.0)?);
        m.contain(b0.id(), v.id());
        m.contain(b0.id(), sp.id());
        m.contain(sp.id(), bd.id());
        m.connect(Network::Vascular, v.id(), bd.id());
        m.connect(Network::Vascular, bd.id(), v.id());
        let enc = [bd.id()];
        m.enclose(&sp, if encloses { &enc } else { &[] }, Compliance::Rigid);
        let res = m.finish();
        if encloses {
            assert!(res.is_ok());
        } else {
            assert_eq!(
                res.err(),
                refused(AnatomyDefect::TwoEnclosureChains { site: "bed" })
            );
        }
    }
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

fn off_vascular_check(
    mark: impl Fn(&mut AnatomyBuilder, &Site<VesselSegment>),
    expected: AnatomyDefect,
) -> Result<(), AdmissionError> {
    for network in [None, Some(Network::Urinary), Some(Network::Gut)] {
        for marked in [false, true] {
            let Manufactured {
                mut map, body, first, ..
            } = manufactured()?;
            let stray = map.site::<VesselSegment>("stray", at(0.0)?);
            let lumen = map.site::<VesselSegment>("lumen", at(0.0)?);
            map.contain(body.id(), stray.id());
            map.contain(body.id(), lumen.id());
            match network {
                Some(Network::Urinary) => map.connect(Network::Urinary, first.id(), stray.id()),
                Some(net) => map.connect(net, stray.id(), lumen.id()),
                None => {}
            }
            if marked {
                mark(&mut map, &stray);
                assert_eq!(map.finish().err(), refused(expected), "{network:?}");
            } else {
                assert!(map.finish().is_ok(), "{network:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_vein_off_the_vascular_network_is_refused() -> Result<(), AdmissionError> {
    off_vascular_check(
        |map, s| map.vein(s),
        AnatomyDefect::VeinOffVascularNetwork { site: "stray" },
    )
}

#[test]
fn a_sampled_segment_off_the_vascular_network_is_refused() -> Result<(), AdmissionError> {
    off_vascular_check(
        |map, s| map.sample(s),
        AnatomyDefect::SampledOffVascularNetwork { site: "stray" },
    )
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
    assert_eq!(
        ring(true, &["upper vein"], &["upper vein", "artery"])?,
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
fn a_map_that_marks_no_vein_keeps_the_digest_it_had_before_veins() -> Result<(), AdmissionError> {
    let digest = manufactured()?.map.finish()?.digest();
    let hex: String = digest.as_bytes().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "8a829560b4b67915e7ae30543902f322c1a1c03a5b7dee9fbca3d7ce5b25263b"
    );
    Ok(())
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

#[test]
fn a_map_seals_its_contracting_segments_after_its_collapsible_beds_and_refuses_strays()
-> Result<(), AdmissionError> {
    for (with_bed, with_chamber) in [(false, false), (true, true)] {
        let (mut map, bed) = ring_map(true, &["upper vein"], &["artery"])?;
        let mut by_hand = ring_bytes(true, &["upper vein"], &["artery"]);
        if with_bed {
            map.collapsible_bed(&bed);
            number(&mut by_hand, u64::MAX - 3);
            number(&mut by_hand, 1);
            site_id(&mut by_hand, "bed", Class::CapillaryBed);
        }
        if with_chamber {
            let artery = AnatomyBuilder::new().site::<VesselSegment>("artery", at(0.0)?);
            map.contracting(&artery);
            number(&mut by_hand, u64::MAX - 4);
            number(&mut by_hand, 1);
            site_id(&mut by_hand, "artery", Class::VesselSegment);
        }
        assert_eq!(map.finish()?.digest(), Digest::of_canonical(&by_hand));
    }
    let Manufactured { mut map, organ, .. } = manufactured()?;
    let stray = map.site::<VesselSegment>("stray", at(1.0)?);
    map.contain(organ.id(), stray.id());
    map.contracting(&stray);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::ContractingOffVascularNetwork { site: "stray" })
    );
    let Manufactured { mut map, .. } = manufactured()?;
    let first = map.finish()?.digest();
    let Manufactured { mut map, artery, .. } = manufactured()?;
    map.contracting(&artery);
    let one = map.finish()?.digest();
    let Manufactured { mut map, artery, .. } = manufactured()?;
    map.contracting(&artery);
    map.contracting(&artery);
    assert_ne!(one, first);
    assert_eq!(map.finish()?.digest(), one);
    let Manufactured { mut map, .. } = manufactured()?;
    let elsewhere = AnatomyBuilder::new().site::<VesselSegment>("elsewhere", at(0.0)?);
    map.contracting(&elsewhere);
    assert_eq!(
        map.finish().err(),
        refused(AnatomyDefect::Undeclared { site: "elsewhere" })
    );
    Ok(())
}
