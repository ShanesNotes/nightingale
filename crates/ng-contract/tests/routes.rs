use ng_contract::{Space::*, Species as Sp, *};

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    AnatomyBuilder::new().site::<C>(key, at().expect("finite")).id()
}

fn wave() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Wave, 1_000_000_000)
}

const BEDS: [&str; 5] = ["bare bed", "gut bed", "liver bed", "lung bed", "skin bed"];

fn whole_body() -> Result<Anatomy, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at()?);
    let airway = map.site::<TissueSite>("conducting airway", at()?);
    let skin = map.site::<TissueSite>("skin heat site", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let stomach = map.site::<VesselSegment>("stomach", at()?);
    let intestine = map.site::<VesselSegment>("small intestine", at()?);
    let lung = map.site::<CapillaryBed>("lung bed", at()?);
    let liver = map.site::<CapillaryBed>("liver bed", at()?);
    let gut = map.site::<CapillaryBed>("gut bed", at()?);
    let skin_bed = map.site::<CapillaryBed>("skin bed", at()?);
    let bare = map.site::<CapillaryBed>("bare bed", at()?);
    for s in [airway.id(), skin.id(), vessel.id(), stomach.id(), intestine.id()] {
        map.contain(body.id(), s);
    }
    for bed in [lung.id(), liver.id(), gut.id(), skin_bed.id(), bare.id()] {
        map.contain(
            if bed == skin_bed.id() {
                skin.id()
            } else {
                body.id()
            },
            bed,
        );
        map.connect(Network::Vascular, vessel.id(), bed);
        map.connect(Network::Vascular, bed, vessel.id());
    }
    for (b, t) in [
        (&lung, Tissue::Lung),
        (&liver, Tissue::Liver),
        (&gut, Tissue::Gut),
        (&skin_bed, Tissue::Skin),
    ] {
        map.serves(b, t);
    }
    map.connect(Network::Airway, airway.id(), lung.id());
    map.connect(Network::Gut, stomach.id(), intestine.id());
    map.connect(Network::Gut, intestine.id(), gut.id());
    map.finish()
}

fn watery_spaces_left_out(schema: &mut Schema) {
    for sp in [Space::Plasma, Space::Interstitium, Space::Cells, Space::Lumen] {
        schema.leave_out(sp, "a bench of energy alone");
    }
}

fn vessel_root_anatomy(with_heat_site: bool) -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let aorta = map.site::<VesselSegment>("aorta", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?).id();
    if with_heat_site {
        let hs = map.site::<TissueSite>("skin heat site", at()?);
        map.contain(aorta.id(), hs.id());
        map.contain(hs.id(), bed);
    } else {
        map.contain(aorta.id(), bed);
    }
    map.connect(Network::Vascular, aorta.id(), bed);
    map.connect(Network::Vascular, bed, aorta.id());
    let mut sc = Schema::new(map.finish()?)?;
    watery_spaces_left_out(&mut sc);
    if with_heat_site {
        sc.pool::<Energy>(site::<TissueSite>("skin heat site"), Space::Thermal)?;
    } else {
        sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    }
    Ok(sc)
}

type Placed = (Context, Option<&'static str>, Vec<(&'static str, Space, i64)>);

fn columns(compiled: &CompiledBody, local: &str) -> Vec<Placed> {
    compiled
        .columns()
        .iter()
        .filter(|c| c.origin().local == local)
        .map(|c| {
            let mut ends: Vec<_> = c
                .terms()
                .iter()
                .map(|&(row, coeff)| match compiled.rows()[row.index()].kind() {
                    RowKind::Amount { site, space, .. } => (site.key(), space, coeff),
                    other => panic!("amount row, not {other:?}"),
                })
                .collect();
            ends.sort_by_key(|e| e.2);
            (c.context(), c.receipt().map(|r| r.boundary()), ends)
        })
        .collect()
}

fn zero_site<'b, O: Owner, C: SiteSet, Q: Substance>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &SiteRoute<'b, O, C, Q>,
    class: RateClass,
) {
    let still = laws.site_kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer_at(route, still);
}

fn zero_edge<'b, O: Owner, E: EdgeKind, Q: Substance>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &EdgeRoute<'b, O, Q, E>,
    class: RateClass,
) {
    let still = laws.edge_kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer_along(route, still);
}

fn zero_body<'b, O: Owner, Q: Substance>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &Pair<'b, O, Q>,
    class: RateClass,
) {
    let still = laws.kernel(|mut k| {
        let z = k.zero::<Rate<Q>>();
        k.finish(z, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(route, still));
}

fn post_paid_pumps(body: &mut Assembly<'_>, class: RateClass) -> Result<(), AdmissionError> {
    let (mut fl, ports) = body.fluids()?.parts();
    let pumps = ports.paid_pump_work(&mut fl);
    let still = fl.site_kernel(|mut k| {
        let z = k.zero::<Rate<Energy>>();
        k.finish(z, fl.every_mode(), class)
    });
    pumps.post(&mut fl, still);
    body.add(fl.finish());
    Ok(())
}

fn post_heat_car(body: &mut Assembly<'_>, class: RateClass) -> Result<(), AdmissionError> {
    let (mut cv, ports) = body.cardiovascular()?.parts();
    let car = ports.heat_carried(&mut cv);
    let still = cv.site_kernel(|mut k| {
        let z = k.zero::<Rate<Energy>>();
        k.finish(z, cv.every_mode(), class)
    });
    car.post(&mut cv, still);
    body.add(cv.finish());
    Ok(())
}

fn thermal_beds(core: bool, paid: bool) -> Result<Schema, AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    watery_spaces_left_out(&mut sc);
    sc.carry::<Energy, CapillaryBed>(Thermal);
    if core {
        sc.pool::<Energy>(site::<TissueSite>("body"), Thermal)?;
    }
    if paid {
        sc.pay_pumps()?;
    }
    Ok(sc)
}

fn paid_work(payers: &[(Work, &'static str)], requested: bool) -> Result<CompiledBody, AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    watery_spaces_left_out(&mut sc);
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    if requested {
        sc.pool::<Energy>(site::<TissueSite>("body"), Space::Elastic)?;
    }
    for &(w, b) in payers {
        sc.pay_work(w, site::<CapillaryBed>(b))?;
    }
    let class = wave()?;
    assemble(sc, |mut body| {
        if requested {
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let stroke = ports.stroke_work(&mut cv);
            zero_site(&mut cv, &stroke, class);
            let walls = ports.wall_work(&mut cv);
            zero_body(&mut cv, &walls, class);
            body.add(cv.finish());
        }
        let (mut fl, ports) = body.fluids()?.parts();
        let pumps = ports.pump_work(&mut fl);
        zero_site(&mut fl, &pumps, class);
        body.add(fl.finish());
        body.compile()
    })
}

fn every_route_anatomy() -> Result<Anatomy, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at()?);
    let airway = map.site::<TissueSite>("conducting airway", at()?);
    let skin = map.site::<TissueSite>("skin heat site", at()?);
    let unheated = map.site::<TissueSite>("unheated tissue", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let stomach = map.site::<VesselSegment>("stomach", at()?);
    let intestine = map.site::<VesselSegment>("small intestine", at()?);
    let tubule = map.site::<VesselSegment>("tubule", at()?);
    let lung = map.site::<CapillaryBed>("lung bed", at()?);
    let liver = map.site::<CapillaryBed>("liver bed", at()?);
    let gut = map.site::<CapillaryBed>("gut bed", at()?);
    let fat = map.site::<CapillaryBed>("fat bed", at()?);
    let skin_bed = map.site::<CapillaryBed>("skin bed", at()?);
    let bare = map.site::<CapillaryBed>("bare bed", at()?);
    let sa = map.site::<Junction>("sinoatrial junction", at()?);
    let other_j = map.site::<Junction>("other junction", at()?);
    for child in [
        airway.id(),
        skin.id(),
        unheated.id(),
        vessel.id(),
        stomach.id(),
        intestine.id(),
        tubule.id(),
        sa.id(),
        other_j.id(),
    ] {
        map.contain(body.id(), child);
    }
    for bed in [
        lung.id(),
        liver.id(),
        gut.id(),
        fat.id(),
        skin_bed.id(),
        bare.id(),
    ] {
        map.contain(
            if bed == skin_bed.id() {
                skin.id()
            } else {
                body.id()
            },
            bed,
        );
        map.connect(Network::Vascular, vessel.id(), bed);
        map.connect(Network::Vascular, bed, vessel.id());
    }
    for (b, t) in [
        (&lung, Tissue::Lung),
        (&liver, Tissue::Liver),
        (&gut, Tissue::Gut),
        (&fat, Tissue::Fat),
        (&skin_bed, Tissue::Skin),
    ] {
        map.serves(b, t);
    }
    map.connect(Network::Airway, airway.id(), lung.id());
    map.connect(Network::Gut, stomach.id(), intestine.id());
    map.connect(Network::Gut, intestine.id(), gut.id());
    map.connect(Network::Urinary, bare.id(), tubule.id());
    map.connect(Network::Reclaim, tubule.id(), bare.id());
    map.finish()
}

fn route_defect(
    configure: fn(&mut Schema) -> Result<(), AdmissionError>,
    build: fn(&mut Assembly<'_>, RateClass) -> Result<(), AdmissionError>,
) -> CompileDefect {
    let mut sc = Schema::new(every_route_anatomy().expect("anatomy")).expect("schema");
    watery_spaces_left_out(&mut sc);
    configure(&mut sc).expect("setup");
    let class = wave().expect("class");
    match assemble(sc, |mut body| {
        build(&mut body, class)?;
        body.compile()
    }) {
        Err(AdmissionError::Compile(d)) => d,
        other => panic!("expected compile defect, got {:?}", other.err()),
    }
}

fn ep(
    owner: &'static str,
    local: &'static str,
    site: SiteId,
    space: Space,
    species: Species,
) -> CompileDefect {
    CompileDefect::RouteEndpoint {
        law: LawName { owner, local },
        site: Some(site),
        space,
        species,
    }
}
fn ep_v(o: &'static str, l: &'static str, k: &'static str, sp: Space, q: Species) -> CompileDefect {
    ep(o, l, site::<VesselSegment>(k), sp, q)
}
fn ep_b(o: &'static str, l: &'static str, k: &'static str, sp: Space, q: Species) -> CompileDefect {
    ep(o, l, site::<CapillaryBed>(k), sp, q)
}
fn ep_t(o: &'static str, l: &'static str, k: &'static str, sp: Space, q: Species) -> CompileDefect {
    ep(o, l, site::<TissueSite>(k), sp, q)
}
fn ep_j(o: &'static str, l: &'static str, k: &'static str, sp: Space, q: Species) -> CompileDefect {
    ep(o, l, site::<Junction>(k), sp, q)
}

#[test]
fn each_site_set_holds_the_sites_the_map_places_on_it() -> Result<(), AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    sc.carry::<Glucose, Alimentary>(Space::Lumen);
    sc.carry::<NitrogenGas, Airway>(Space::Gas);
    sc.carry::<Glycogen, Beds<Liver>>(Space::Cells);
    sc.carry::<BodyProtein, Besides<Liver>>(Space::Cells);
    let holders = |sp: Species| -> Vec<_> {
        sc.pools()
            .filter(|p| p.2 == sp)
            .map(|(s, space, _)| (s.key(), space))
            .collect()
    };
    assert_eq!(
        holders(Species::Glucose),
        [("small intestine", Space::Lumen), ("stomach", Space::Lumen)]
    );
    assert_eq!(
        holders(Species::NitrogenGas),
        [("conducting airway", Space::Gas), ("lung bed", Space::Gas)]
    );
    assert_eq!(holders(Species::Glycogen), [("liver bed", Space::Cells)]);
    assert_eq!(
        holders(Species::BodyProtein),
        [
            ("bare bed", Space::Cells),
            ("gut bed", Space::Cells),
            ("lung bed", Space::Cells),
            ("skin bed", Space::Cells),
        ]
    );
    Ok(())
}

fn breathed<Q: Substance>() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", at()?);
    let airway = map.site::<TissueSite>("conducting airway", at()?).id();
    map.contain(body.id(), airway);
    let mut sc = Schema::new(map.finish()?)?;
    let class = wave()?;
    sc.pool::<Q>(airway, Gas)?;
    sc.boundary::<Q>("inspired", BoundaryDirection::IntoBody, airway, Gas)?;
    assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        zero_body(&mut laws, &ports.route::<Q>("inspired")?.route, class);
        b.add(laws.finish());
        b.compile()
    })
}

#[test]
fn route_placements_secretion_absent_pools_and_payers_hash() -> Result<(), AdmissionError> {
    breathed::<Oxygen>()?;
    assert_eq!(
        breathed::<Glucose>().err(),
        Some(AdmissionError::Compile(CompileDefect::OutOfPlace {
            site: site::<TissueSite>("conducting airway"),
            space: Gas,
            species: Sp::Glucose,
        }))
    );

    let class = wave()?;
    let mut cm_sc = Schema::new(whole_body()?)?;
    cm_sc.leave_out(Plasma, "bench");
    cm_sc.leave_out(Lumen, "bench");
    let cm_body = assemble(cm_sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let r = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        zero_site(&mut fl, &r, class);
        b.add(fl.finish());
        b.compile()
    })?;
    assert_eq!(
        columns(&cm_body, "cell membrane water"),
        BEDS.map(|bed| (
            Context::Site(site::<CapillaryBed>(bed)),
            None,
            vec![(bed, Interstitium, -1), (bed, Cells, 1)],
        ))
    );

    let pw_body = assemble(thermal_beds(false, false)?, |mut b| {
        b_pumps(&mut b, class)?;
        b.compile()
    })?;
    assert_eq!(
        columns(&pw_body, "pump work"),
        BEDS.map(|bed| (
            Context::Site(site::<CapillaryBed>(bed)),
            Some("chemical energy"),
            vec![(bed, Thermal, 1)],
        ))
    );

    let mut hc_sc = Schema::new(whole_body()?)?;
    watery_spaces_left_out(&mut hc_sc);
    for hs in ["body", "skin heat site"] {
        hc_sc.pool::<Energy>(site::<TissueSite>(hs), Thermal)?;
    }
    let hc_body = assemble(hc_sc, |mut b| {
        post_heat_car(&mut b, class)?;
        b.compile()
    })?;
    assert_eq!(
        columns(&hc_body, "heat carried by blood"),
        [(
            Context::Site(site::<CapillaryBed>("skin bed")),
            None,
            vec![("body", Thermal, -1), ("skin heat site", Thermal, 1)],
        )]
    );

    let mut sec_map = AnatomyBuilder::new();
    let root = sec_map.site::<TissueSite>("body", at()?);
    let tubule = sec_map.site::<VesselSegment>("tubule", at()?).id();
    let pbed = sec_map.site::<CapillaryBed>("peritubular bed", at()?).id();
    sec_map.contain(root.id(), tubule);
    sec_map.contain(root.id(), pbed);
    sec_map.connect(Network::Vascular, tubule, pbed);
    sec_map.connect(Network::Vascular, pbed, tubule);
    sec_map.connect(Network::Reclaim, tubule, pbed);
    let mut sec_sc = Schema::new(sec_map.finish()?)?;
    sec_sc.leave_out(Space::Plasma, "bench");
    sec_sc.leave_out(Space::Interstitium, "bench");
    let sec_body = assemble(sec_sc, |mut b| {
        let (mut rn, ports) = b.renal()?.parts();
        let r = ports.secretion::<Water>(&mut rn);
        zero_edge(&mut rn, &r, class);
        b.add(rn.finish());
        b.compile()
    })?;
    assert_eq!(
        columns(&sec_body, "secrete water"),
        [(
            Context::Edge {
                from: tubule,
                to: pbed
            },
            None,
            vec![("peritubular bed", Space::Cells, -1), ("tubule", Space::Lumen, 1)],
        )]
    );

    let dup_wall = assemble(Schema::new(whole_body()?)?, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        ports.cell_membrane::<Beds<Liver>, Water>(&mut fl);
        ports.cell_membrane::<Besides<Liver>, Water>(&mut fl);
        b.add(fl.finish());
        b.compile()
    });
    assert_eq!(
        dup_wall.err(),
        Some(AdmissionError::Compile(CompileDefect::NamedTwice {
            law: LawName {
                owner: <Fluids as Owner>::CARD,
                local: "cell membrane water"
            },
        }))
    );

    let unnamed = paid_work(&[], false)?;
    let named = paid_work(&[(Work::Stroke, "liver bed")], false)?;
    assert_eq!(named.rows().len(), unnamed.rows().len());
    assert_eq!(columns(&named, "pump work"), columns(&unnamed, "pump work"));
    assert_eq!(named.columns().len(), unnamed.columns().len());
    let hashes = [
        unnamed.model_hash(),
        named.model_hash(),
        paid_work(&[(Work::Stroke, "gut bed")], false)?.model_hash(),
        paid_work(&[(Work::Walls, "liver bed")], false)?.model_hash(),
    ];
    for (i, h) in hashes.iter().enumerate() {
        assert!(hashes[i + 1..].iter().all(|o| o != h));
    }

    let vr_stroke = assemble(
        vessel_root_anatomy(false)?.tap_pay(Work::Stroke, site::<CapillaryBed>("bed"))?,
        |mut b| {
            let (mut cv, ports) = b.cardiovascular()?.parts();
            let r = ports.stroke_work(&mut cv);
            zero_site(&mut cv, &r, class);
            b.add(cv.finish());
            b.compile()
        },
    );
    assert_eq!(
        vr_stroke.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::PaidWorkHasNoStore {
            work: Work::Stroke
        }))
    );

    let mut abs_sc = Schema::new(every_route_anatomy()?)?;
    abs_sc.leave_out(Space::Lumen, "bench");
    let sa = site::<Junction>("sinoatrial junction");
    for sp in [Space::Vesicle, Space::Cleft, Space::Bound] {
        abs_sc.pool::<Acetylcholine>(sa, sp)?;
    }
    abs_sc.pool::<Vasopressin>(site::<CapillaryBed>("bare bed"), Space::Plasma)?;
    abs_sc.pool::<Vasopressin>(site::<CapillaryBed>("bare bed"), Space::Bound)?;
    abs_sc.pool::<Vasopressin>(site::<CapillaryBed>("skin bed"), Space::Plasma)?;
    for b in ["gut bed", "liver bed"] {
        abs_sc.pool::<Iron>(site::<CapillaryBed>(b), Space::Interstitium)?;
        abs_sc.pool::<Iron>(site::<CapillaryBed>(b), Space::Cells)?;
    }
    abs_sc.pool::<Iron>(site::<CapillaryBed>("fat bed"), Space::Interstitium)?;
    abs_sc.pool::<Energy>(site::<TissueSite>("body"), Space::Thermal)?;
    abs_sc.pool::<Energy>(site::<TissueSite>("skin heat site"), Space::Thermal)?;
    let abs_body = assemble(abs_sc, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let st = ports.starling(&mut fl);
        st.keeps_back::<Vasopressin>(&mut fl);
        st.keeps_back::<Iron>(&mut fl);
        zero_site(&mut fl, &st, class);
        let w = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        zero_site(&mut fl, &w, class);
        b.add(fl.finish());
        let (mut ns, ports) = b.nervous()?.parts();
        let rel = ports.release::<Acetylcholine>(&mut ns);
        zero_site(&mut ns, &rel, class);
        let reu = ports.reuptake::<Acetylcholine>(&mut ns);
        zero_site(&mut ns, &reu, class);
        b.add(ns.finish());
        let (mut rc, ports) = b.receptor()?.parts();
        let ach = ports.binding::<Junction, Acetylcholine>(&mut rc);
        zero_site(&mut rc, &ach, class);
        let avp = ports.binding::<Blood, Vasopressin>(&mut rc);
        zero_site(&mut rc, &avp, class);
        b.add(rc.finish());
        let (mut hc, ports) = b.hematology(None)?.parts();
        let ir = ports.iron_into_cells(&mut hc);
        zero_site(&mut hc, &ir, class);
        b.add(hc.finish());
        b_cond(&mut b, class)?;
        post_heat_car(&mut b, class)?;
        let decl = HeldDeclaration::<Endocrine>::new(Vec::new(), Vec::new(), "synthetic")
            .pool::<Vasopressin, Beds<Skin>>(Plasma)
            .pool::<Iron, Beds<Fat>>(Interstitium);
        let (held, _) = b.hold(decl)?.parts();
        b.add(held.finish());
        b.compile()
    })?;
    for (name, cnt) in [
        ("release acetylcholine", 1),
        ("reuptake acetylcholine", 1),
        ("binding acetylcholine", 1),
        ("binding vasopressin", 1),
        ("cell membrane iron", 2),
        ("conduction", 1),
        ("heat carried by blood", 1),
    ] {
        assert_eq!(columns(&abs_body, name).len(), cnt, "{name}");
    }

    let dropped = assemble(thermal_beds(true, true)?, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let _d = ports.paid_pump_work(&mut fl);
        b.add(fl.finish());
        b.compile()
    });
    assert_eq!(
        dropped.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::OmittedLaw {
            law: LawName {
                owner: "FL",
                local: "paid pump work"
            },
        }))
    );
    Ok(())
}

trait SchemaTap {
    fn tap_pay(self, work: Work, payer: SiteId) -> Result<Self, AdmissionError>
    where
        Self: Sized;
}
impl SchemaTap for Schema {
    fn tap_pay(mut self, work: Work, payer: SiteId) -> Result<Self, AdmissionError> {
        self.pay_work(work, payer)?;
        Ok(self)
    }
}

#[test]
fn a_named_bed_pays_the_heart_and_the_walls_from_its_heat_and_the_pumps_keep_their_receipt()
-> Result<(), AdmissionError> {
    let unnamed = paid_work(&[], true)?;
    let named = paid_work(&[(Work::Stroke, "liver bed"), (Work::Walls, "gut bed")], true)?;
    let elastic = ("body", Space::Elastic, 1);
    let receipt = Some("chemical energy");
    let stroke = columns(&unnamed, "stroke work");
    assert!(!stroke.is_empty());
    for (ctx, paid, ends) in &stroke {
        assert!(matches!(ctx, Context::Site(_)));
        assert_eq!((*paid, ends.as_slice()), (receipt, [elastic].as_slice()));
    }
    let from_liver: Vec<_> = stroke
        .iter()
        .map(|(ctx, ..)| (*ctx, None, vec![("liver bed", Space::Thermal, -1), elastic]))
        .collect();
    assert_eq!(columns(&named, "stroke work"), from_liver);
    assert_eq!(
        columns(&unnamed, "wall work"),
        [(Context::Body, receipt, vec![elastic])]
    );
    assert_eq!(
        columns(&named, "wall work"),
        [(
            Context::Body,
            None,
            vec![("gut bed", Space::Thermal, -1), elastic]
        )]
    );
    assert_eq!(columns(&named, "pump work"), columns(&unnamed, "pump work"));
    assert_eq!(columns(&named, "pump work").len(), BEDS.len());
    Ok(())
}

#[test]
fn a_payer_must_be_a_bed_on_the_map_named_once_for_each_work_and_hold_heat() -> Result<(), AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    let (off, vessel) = (
        site::<CapillaryBed>("no such bed"),
        site::<VesselSegment>("vessel"),
    );
    let (liver, gut) = (site::<CapillaryBed>("liver bed"), site::<CapillaryBed>("gut bed"));
    assert_eq!(
        sc.pay_work(Work::Stroke, off),
        Err(AdmissionError::SiteOffTheMap { site: off })
    );
    assert_eq!(
        sc.pay_work(Work::Stroke, vessel),
        Err(AdmissionError::PayerNotABed { site: vessel })
    );
    sc.pay_work(Work::Stroke, liver)?;
    assert_eq!(
        sc.pay_work(Work::Stroke, gut),
        Err(AdmissionError::WorkPaidTwice { work: Work::Stroke })
    );
    sc.pay_work(Work::Walls, liver)?;
    watery_spaces_left_out(&mut sc);
    sc.pool::<Energy>(site::<TissueSite>("body"), Space::Elastic)?;
    let class = wave()?;
    let compiled = assemble(sc, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let walls = ports.wall_work(&mut cv);
        zero_body(&mut cv, &walls, class);
        b.add(cv.finish());
        b.compile()
    });
    assert_eq!(
        compiled.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::PayerHoldsNoHeat {
            site: liver
        }))
    );
    Ok(())
}

#[test]
fn the_same_bed_named_twice_for_one_work_is_refused() -> Result<(), AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    let liver = site::<CapillaryBed>("liver bed");
    sc.pay_work(Work::Stroke, liver)?;
    assert_eq!(
        sc.pay_work(Work::Stroke, liver),
        Err(AdmissionError::WorkPaidTwice { work: Work::Stroke })
    );
    Ok(())
}

#[test]
fn a_payer_with_no_heat_beside_a_work_with_no_store_is_refused_for_the_heat() -> Result<(), AdmissionError> {
    let mut sc = Schema::new(whole_body()?)?;
    watery_spaces_left_out(&mut sc);
    let liver = site::<CapillaryBed>("liver bed");
    sc.pay_work(Work::Stroke, liver)?;
    sc.pay_work(Work::Walls, liver)?;
    let class = wave()?;
    let compiled = assemble(sc, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let stroke = ports.stroke_work(&mut cv);
        zero_site(&mut cv, &stroke, class);
        let walls = ports.wall_work(&mut cv);
        zero_body(&mut cv, &walls, class);
        b.add(cv.finish());
        b.compile()
    });
    assert_eq!(
        compiled.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::PayerHoldsNoHeat {
            site: liver
        }))
    );
    Ok(())
}

#[test]
fn named_work_without_an_elastic_store_is_refused_instead_of_dropped() -> Result<(), AdmissionError> {
    let payers = [(Work::Stroke, "liver bed"), (Work::Walls, "gut bed")];
    let complete = paid_work(&payers, true)?;
    assert!(!columns(&complete, "stroke work").is_empty());
    assert_eq!(columns(&complete, "wall work").len(), 1);

    let mut sc = Schema::new(whole_body()?)?;
    watery_spaces_left_out(&mut sc);
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    for &(w, b) in &payers {
        sc.pay_work(w, site::<CapillaryBed>(b))?;
    }
    let class = wave()?;
    let compiled = assemble(sc, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let stroke = ports.stroke_work(&mut cv);
        zero_site(&mut cv, &stroke, class);
        let walls = ports.wall_work(&mut cv);
        zero_body(&mut cv, &walls, class);
        b.add(cv.finish());
        let (mut fl, ports) = b.fluids()?.parts();
        let pumps = ports.pump_work(&mut fl);
        zero_site(&mut fl, &pumps, class);
        b.add(fl.finish());
        b.compile()
    });
    assert_eq!(
        compiled.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::PaidWorkHasNoStore {
            work: Work::Stroke
        }))
    );
    Ok(())
}

#[test]
fn either_order_of_naming_the_payers_compiles_one_body() -> Result<(), AdmissionError> {
    let fwd = paid_work(&[(Work::Stroke, "liver bed"), (Work::Walls, "gut bed")], true)?;
    let bwd = paid_work(&[(Work::Walls, "gut bed"), (Work::Stroke, "liver bed")], true)?;
    assert_eq!(fwd.model_hash(), bwd.model_hash());
    Ok(())
}

#[test]
fn every_payer_is_checked_for_heat_whichever_work_it_pays() -> Result<(), AdmissionError> {
    let (liver, gut) = (site::<CapillaryBed>("liver bed"), site::<CapillaryBed>("gut bed"));
    let class = wave()?;
    for (stroke, walls, cold) in [(liver, gut, gut), (gut, liver, gut)] {
        let mut sc = Schema::new(whole_body()?)?;
        watery_spaces_left_out(&mut sc);
        sc.pool::<Energy>(liver, Space::Thermal)?;
        sc.pool::<Energy>(site::<TissueSite>("body"), Space::Elastic)?;
        sc.pay_work(Work::Stroke, stroke)?;
        sc.pay_work(Work::Walls, walls)?;
        let compiled = assemble(sc, |mut b| {
            let (mut cv, ports) = b.cardiovascular()?.parts();
            let w = ports.wall_work(&mut cv);
            zero_body(&mut cv, &w, class);
            b.add(cv.finish());
            b.compile()
        });
        assert_eq!(
            compiled.map(|_| ()),
            Err(AdmissionError::Compile(CompileDefect::PayerHoldsNoHeat {
                site: cold
            }))
        );
    }
    Ok(())
}

#[test]
fn blood_carries_heat_into_the_nearest_tissue_heat_store_above_each_bed() -> Result<(), AdmissionError> {
    type NearestCase = (
        &'static str,
        &'static [&'static str],
        &'static [(&'static str, &'static str)],
    );
    let cases: &[NearestCase] = &[
        (
            "two beds in one store",
            &[],
            &[("bare bed", "skin heat site"), ("skin bed", "skin heat site")],
        ),
        (
            "a site with no heat pool between",
            &[],
            &[("bare bed", "skin heat site"), ("skin bed", "skin heat site")],
        ),
        (
            "a store inside a store",
            &["inner store"],
            &[("bare bed", "skin heat site"), ("skin bed", "inner store")],
        ),
        (
            "a bed under a bed",
            &[],
            &[("bare bed", "skin heat site"), ("skin bed", "skin heat site")],
        ),
        ("each bed's nearest store is the core store", &[], &[]),
    ];
    let class = wave()?;
    for &(case, more, carried) in cases {
        let mut map = AnatomyBuilder::new();
        let body = map.site::<TissueSite>("body", at()?);
        let airway = map.site::<TissueSite>("conducting airway", at()?);
        let skin = map.site::<TissueSite>("skin heat site", at()?);
        let group = map.site::<TissueSite>("unheated group", at()?);
        let inner = map.site::<TissueSite>("inner store", at()?);
        let vessel = map.site::<VesselSegment>("vessel", at()?);
        let skin_bed = map.site::<CapillaryBed>("skin bed", at()?);
        let bare = map.site::<CapillaryBed>("bare bed", at()?);
        for s in [airway.id(), skin.id(), vessel.id()] {
            map.contain(body.id(), s);
        }
        map.contain(skin.id(), group.id());
        map.contain(skin.id(), inner.id());
        let (sh, bh) = match case {
            "two beds in one store" => (skin.id(), skin.id()),
            "a site with no heat pool between" => (group.id(), skin.id()),
            "a store inside a store" => (inner.id(), skin.id()),
            "a bed under a bed" => (bare.id(), skin.id()),
            _ => (body.id(), body.id()),
        };
        map.contain(bh, bare.id());
        map.contain(sh, skin_bed.id());
        for b in [skin_bed.id(), bare.id()] {
            map.connect(Network::Vascular, vessel.id(), b);
            map.connect(Network::Vascular, b, vessel.id());
        }
        map.serves(&skin_bed, Tissue::Skin);
        let mut sc = Schema::new(map.finish()?)?;
        watery_spaces_left_out(&mut sc);
        let stores = ["body", "skin heat site", "conducting airway"];
        for &st in stores.iter().chain(more) {
            sc.pool::<Energy>(site::<TissueSite>(st), Space::Thermal)?;
        }
        let compiled = assemble(sc, |mut b| {
            post_heat_car(&mut b, class)?;
            b_cond(&mut b, class)?;
            b.compile()
        })?;
        let ends = |local| -> Vec<(&str, &str)> {
            let mut out: Vec<_> = columns(&compiled, local)
                .into_iter()
                .map(|(ctx, _, e)| {
                    let Context::Site(at_s) = ctx else {
                        panic!("{case}")
                    };
                    assert_eq!((e[0].0, e[0].2), ("body", -1), "{case}");
                    assert_eq!((e[1].1, e[1].2), (Space::Thermal, 1), "{case}");
                    (at_s.key(), e[1].0)
                })
                .collect();
            out.sort_unstable();
            out
        };
        assert_eq!(ends("heat carried by blood"), carried, "{case}");
        let mut conducted: Vec<_> = stores[1..].iter().chain(more).map(|&s| (s, s)).collect();
        conducted.sort_unstable();
        assert_eq!(ends("conduction"), conducted, "{case}");
    }
    Ok(())
}

macro_rules! b_fn {
    ($fn_name:ident, $scope:ident $( ( $arg:expr ) )?, $helper:ident, |$s:ident, $p:ident| $route:expr) => {
        fn $fn_name(b: &mut Assembly<'_>, c: RateClass) -> Result<(), AdmissionError> {
            let (mut $s, $p) = b.$scope($($arg)?)?.parts();
            let r = $route;
            $helper(&mut $s, &r, c);
            b.add($s.finish());
            Ok(())
        }
    };
}
b_fn!(b_reclaim, renal, zero_edge, |s, p| p.reclaim::<Sodium>(&mut s));
b_fn!(b_exch_na, fluids, zero_site, |s, p| p.exchange::<Sodium>(&mut s));
b_fn!(b_stroke, cardiovascular, zero_site, |s, p| p.stroke_work(&mut s));
b_fn!(b_grav, cardiovascular, zero_edge, |s, p| p.gravity_work(&mut s));
b_fn!(b_wall, cardiovascular, zero_body, |s, p| p.wall_work(&mut s));
b_fn!(b_diss, cardiovascular, zero_body, |s, p| p.dissipation(&mut s));
b_fn!(b_cm_na, fluids, zero_site, |s, p| p
    .cell_membrane::<CapillaryBed, Sodium>(&mut s));
b_fn!(b_cm_fe, fluids, zero_site, |s, p| p
    .cell_membrane::<CapillaryBed, Iron>(&mut s));
b_fn!(b_alv_o2, respiratory(None), zero_site, |s, p| p
    .alveolar::<Oxygen>(&mut s));
b_fn!(b_lining, respiratory(None), zero_site, |s, p| p.lining(&mut s));
b_fn!(b_fat, metabolism(None), zero_site, |s, p| p
    .fat_into_cells::<Beds<Fat>>(&mut s));
b_fn!(b_airway, respiratory(None), zero_edge, |s, p| p
    .airway::<Oxygen>(&mut s));
b_fn!(b_transit, gastrointestinal(None), zero_edge, |s, p| p
    .transit::<Sodium>(&mut s));
b_fn!(b_absorb, gastrointestinal(None), zero_edge, |s, p| p
    .absorption::<Glucose>(&mut s));
b_fn!(b_chyle, gastrointestinal(None), zero_edge, |s, p| p.chyle(&mut s));
b_fn!(b_shed, gastrointestinal(None), zero_edge, |s, p| p
    .shedding(&mut s));
b_fn!(b_sec_nh4, renal, zero_edge, |s, p| p
    .secretion::<Ammonium>(&mut s));
b_fn!(b_bed_heat, metabolism(None), zero_site, |s, p| p.bed_heat(&mut s));
b_fn!(b_pumps, fluids, zero_site, |s, p| p.pump_work(&mut s));
b_fn!(b_ach, receptor, zero_site, |s, p| p
    .binding::<Junction, Acetylcholine>(&mut s));
b_fn!(b_avp, receptor, zero_site, |s, p| p
    .binding::<Blood, Vasopressin>(&mut s));
b_fn!(b_cond, metabolism(None), zero_site, |s, p| p.conduction(&mut s));

fn c_none(_: &mut Schema) -> Result<(), AdmissionError> {
    Ok(())
}
macro_rules! c_carry {
    ($name:ident, $q:ty, $set:ty, $sp:expr) => {
        fn $name(s: &mut Schema) -> Result<(), AdmissionError> {
            s.carry::<$q, $set>($sp);
            Ok(())
        }
    };
}
c_carry!(c_na_pl, Sodium, CapillaryBed, Plasma);
c_carry!(c_na_in, Sodium, CapillaryBed, Interstitium);
c_carry!(c_o2_pl, Oxygen, CapillaryBed, Plasma);
c_carry!(c_glc_al, Glucose, Alimentary, Lumen);
c_carry!(c_tg_al, Triglyceride, Alimentary, Lumen);
c_carry!(c_fe_al, Iron, Alimentary, Lumen);
c_carry!(c_en_th, Energy, CapillaryBed, Thermal);
fn c_el_body(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Energy>(site::<TissueSite>("body"), Elastic)
}
fn c_tg_fat(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Triglyceride>(site::<CapillaryBed>("fat bed"), Plasma)
}
fn c_nh4_bare(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Ammonium>(site::<CapillaryBed>("bare bed"), Cells)
}
fn c_ach_sa(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Acetylcholine>(site::<Junction>("sinoatrial junction"), Bound)
}
fn c_avp_bare(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Vasopressin>(site::<CapillaryBed>("bare bed"), Bound)
}
fn c_skin_th(s: &mut Schema) -> Result<(), AdmissionError> {
    s.pool::<Energy>(site::<TissueSite>("skin heat site"), Thermal)
}

#[test]
fn every_required_family_refuses_a_missing_endpoint_pool() {
    type Case = (
        fn(&mut Schema) -> Result<(), AdmissionError>,
        fn(&mut Assembly<'_>, RateClass) -> Result<(), AdmissionError>,
        CompileDefect,
    );
    const AIR: &str = "conducting airway";
    let cases: &[Case] = &[
        (
            c_none,
            b_reclaim,
            ep_v("RN", "reclaim sodium", "tubule", Lumen, Sp::Sodium),
        ),
        (
            c_na_pl,
            b_exch_na,
            ep_b("FL", "exchange sodium", "bare bed", Interstitium, Sp::Sodium),
        ),
        (
            c_none,
            b_stroke,
            ep_t("CV", "stroke work", "body", Elastic, Sp::Energy),
        ),
        (
            c_none,
            b_grav,
            ep_t("CV", "gravity work", "body", Elastic, Sp::Energy),
        ),
        (
            c_none,
            b_wall,
            ep_t("CV", "wall work", "body", Elastic, Sp::Energy),
        ),
        (
            c_el_body,
            b_diss,
            ep_t("CV", "dissipation", "body", Thermal, Sp::Energy),
        ),
        (
            c_na_in,
            b_cm_na,
            ep_b("FL", "cell membrane sodium", "bare bed", Cells, Sp::Sodium),
        ),
        (
            c_o2_pl,
            b_alv_o2,
            ep_b("RS", "alveolar oxygen", "lung bed", Gas, Sp::Oxygen),
        ),
        (
            c_none,
            b_lining,
            ep_b("RS", "lining water", "lung bed", Gas, Sp::Water),
        ),
        (
            c_tg_fat,
            b_fat,
            ep_b(
                "MT",
                "endothelium triglyceride",
                "fat bed",
                Cells,
                Sp::Triglyceride,
            ),
        ),
        (
            c_none,
            b_airway,
            ep_t("RS", "airway oxygen", AIR, Gas, Sp::Oxygen),
        ),
        (
            c_none,
            b_transit,
            ep_v("GI", "transit sodium", "stomach", Lumen, Sp::Sodium),
        ),
        (
            c_glc_al,
            b_absorb,
            ep_b("GI", "absorb glucose", "gut bed", Plasma, Sp::Glucose),
        ),
        (
            c_tg_al,
            b_chyle,
            ep_b(
                "GI",
                "chyle triglyceride",
                "gut bed",
                Interstitium,
                Sp::Triglyceride,
            ),
        ),
        (
            c_fe_al,
            b_shed,
            ep_b("GI", "shed iron", "gut bed", Cells, Sp::Iron),
        ),
        (
            c_nh4_bare,
            b_sec_nh4,
            ep_v("RN", "secrete ammonium", "tubule", Lumen, Sp::Ammonium),
        ),
        (
            c_en_th,
            b_bed_heat,
            ep_t("MT", "bed heat", "body", Thermal, Sp::Energy),
        ),
        (
            c_none,
            b_pumps,
            ep_b("FL", "pump work", "bare bed", Thermal, Sp::Energy),
        ),
    ];
    for (cfg, bld, expected) in cases {
        assert_eq!(&route_defect(*cfg, *bld), expected, "{expected:?}");
    }
}

#[test]
fn body_energy_families_refuse_a_map_without_a_tissue_root() -> Result<(), AdmissionError> {
    let class = wave()?;
    type VrEnergyCase = (
        fn(&mut Assembly<'_>, RateClass) -> Result<(), AdmissionError>,
        &'static str,
        &'static str,
        Space,
    );
    let cases: &[VrEnergyCase] = &[
        (b_stroke, "CV", "stroke work", Elastic),
        (b_grav, "CV", "gravity work", Elastic),
        (b_wall, "CV", "wall work", Elastic),
        (b_diss, "CV", "dissipation", Elastic),
        (b_bed_heat, "MT", "bed heat", Thermal),
    ];
    for &(bld, owner, local, space) in cases {
        let res = assemble(vessel_root_anatomy(false)?, |mut b| {
            bld(&mut b, class)?;
            b.compile()
        });
        assert_eq!(
            res.err(),
            Some(AdmissionError::Compile(CompileDefect::RouteEndpoint {
                law: LawName { owner, local },
                site: None,
                space,
                species: Sp::Energy,
            }))
        );
    }
    Ok(())
}

#[test]
fn selector_families_refuse_a_missing_partner_when_selected() -> Result<(), AdmissionError> {
    const SA: &str = "sinoatrial junction";
    type Case = (
        fn(&mut Schema) -> Result<(), AdmissionError>,
        fn(&mut Assembly<'_>, RateClass) -> Result<(), AdmissionError>,
        CompileDefect,
    );
    let cases: &[Case] = &[
        (
            c_ach_sa,
            b_ach,
            ep_j("Receptor", "binding acetylcholine", SA, Cleft, Sp::Acetylcholine),
        ),
        (
            c_avp_bare,
            b_avp,
            ep_b(
                "Receptor",
                "binding vasopressin",
                "bare bed",
                Plasma,
                Sp::Vasopressin,
            ),
        ),
        (
            c_skin_th,
            b_cond,
            ep_t("MT", "conduction", "body", Thermal, Sp::Energy),
        ),
        (
            c_skin_th,
            post_heat_car,
            ep_t("CV", "heat carried by blood", "body", Thermal, Sp::Energy),
        ),
    ];
    for (cfg, bld, expected) in cases {
        assert_eq!(&route_defect(*cfg, *bld), expected);
    }

    let class = wave()?;
    type VrHeatCase = (
        fn(&mut Assembly<'_>, RateClass) -> Result<(), AdmissionError>,
        &'static str,
        &'static str,
    );
    let vr_cases: &[VrHeatCase] = &[
        (b_cond, "MT", "conduction"),
        (post_heat_car, "CV", "heat carried by blood"),
    ];
    for &(bld, owner, local) in vr_cases {
        let res = assemble(vessel_root_anatomy(true)?, |mut b| {
            bld(&mut b, class)?;
            b.compile()
        });
        assert_eq!(
            res.err(),
            Some(AdmissionError::Compile(CompileDefect::RouteEndpoint {
                law: LawName { owner, local },
                site: None,
                space: Thermal,
                species: Sp::Energy,
            }))
        );
    }
    Ok(())
}

#[test]
fn fluids_cell_membrane_iron_refuses_a_missing_endpoint_pool() {
    let cfg = |s: &mut Schema| {
        for b in ["gut bed", "liver bed"] {
            let id = site::<CapillaryBed>(b);
            s.pool::<Iron>(id, Interstitium)?;
            s.pool::<Iron>(id, Cells)?;
        }
        Ok(())
    };
    assert_eq!(
        route_defect(cfg, b_cm_fe),
        ep_b("FL", "cell membrane iron", "bare bed", Interstitium, Sp::Iron)
    );
}

#[test]
fn route_endpoint_refusal_is_invariant_to_port_declaration_order() {
    let expected = ep_t("CV", "dissipation", "body", Elastic, Sp::Energy);
    let wall_then_diss = |b: &mut Assembly<'_>, c: RateClass| {
        let (mut cv, p) = b.cardiovascular()?.parts();
        let (w, d) = (p.wall_work(&mut cv), p.dissipation(&mut cv));
        zero_body(&mut cv, &w, c);
        zero_body(&mut cv, &d, c);
        b.add(cv.finish());
        Ok(())
    };
    let diss_then_wall = |b: &mut Assembly<'_>, c: RateClass| {
        let (mut cv, p) = b.cardiovascular()?.parts();
        let (d, w) = (p.dissipation(&mut cv), p.wall_work(&mut cv));
        zero_body(&mut cv, &d, c);
        zero_body(&mut cv, &w, c);
        b.add(cv.finish());
        Ok(())
    };
    assert_eq!(route_defect(c_none, wall_then_diss), expected);
    assert_eq!(route_defect(c_none, diss_then_wall), expected);
}

#[test]
fn paid_pump_work_transfers_each_beds_heat_to_the_core_store_with_no_chemical_energy_receipt()
-> Result<(), AdmissionError> {
    let class = wave()?;
    let compiled = assemble(thermal_beds(true, true)?, |mut body| {
        post_paid_pumps(&mut body, class)?;
        let (mut mt, ports) = body.metabolism(None)?.parts();
        let read_pumps = ports.pump_work();
        let (out, _) = mt.site_field::<CapillaryBed, Rate<Energy>>("pump read", Admissible::finite());
        let val = mt.site_kernel(|mut k| {
            let w = read_pumps.at_bed(&mut k);
            k.finish(w, mt.every_mode(), class)
        });
        mt.define_at(&out, val);
        body.add(mt.finish());
        body.compile()
    })?;
    let cols = columns(&compiled, "paid pump work");
    assert_eq!(cols.len(), BEDS.len());
    for (ctx, receipt, ends) in &cols {
        let Context::Site(bed) = *ctx else { panic!("bed") };
        assert_eq!(*receipt, None);
        let mut sorted = ends.clone();
        sorted.sort_unstable();
        let mut exp = vec![(bed.key(), Thermal, -1), ("body", Thermal, 1)];
        exp.sort_unstable();
        assert_eq!(sorted, exp);
    }
    assert!(
        compiled
            .columns()
            .iter()
            .all(|c| c.receipt().is_none_or(|r| r.boundary() != "chemical energy"))
    );
    let pump_rows = compiled
        .rows()
        .iter()
        .filter(|r| {
            matches!(
                r.kind(),
                RowKind::Algebraic(Slot {
                    law: LawName {
                        owner: "FL",
                        local: "paid pump work"
                    },
                    at: Context::Site(_)
                })
            )
        })
        .count();
    assert_eq!(pump_rows, BEDS.len());

    let unnamed = paid_work(&[], false)?;
    let with_flag = assemble(thermal_beds(false, true)?, |mut b| {
        b_pumps(&mut b, class)?;
        b.compile()
    })?;
    assert_ne!(with_flag.model_hash(), unnamed.model_hash());
    Ok(())
}

#[test]
fn schema_pay_pumps_refuses_duplicate_single_bed_missing_bed_heat_missing_core_store_and_unpaid_request()
-> Result<(), AdmissionError> {
    let (liver, gut) = (site::<CapillaryBed>("liver bed"), site::<CapillaryBed>("gut bed"));
    let class = wave()?;

    let mut sc = Schema::new(whole_body()?)?;
    assert_eq!(
        sc.pay_work(Work::Pumps, liver),
        Err(AdmissionError::PerBedWorkTakesNoBed { work: Work::Pumps })
    );
    sc.pay_pumps()?;
    assert_eq!(
        sc.pay_pumps(),
        Err(AdmissionError::WorkPaidTwice { work: Work::Pumps })
    );

    let run_pumps = |s: Schema| {
        assemble(s, |mut b| {
            post_paid_pumps(&mut b, class)?;
            b.compile()
        })
        .map(|_| ())
    };

    assert_eq!(
        run_pumps(thermal_beds(true, false)?),
        Err(AdmissionError::Compile(CompileDefect::UnpaidWork {
            work: Work::Pumps
        }))
    );

    for missing in [liver, gut] {
        let mut cold = Schema::new(whole_body()?)?;
        watery_spaces_left_out(&mut cold);
        cold.pool::<Energy>(site::<TissueSite>("body"), Thermal)?;
        for name in BEDS {
            let bed = site::<CapillaryBed>(name);
            if bed != missing {
                cold.pool::<Energy>(bed, Thermal)?;
            }
        }
        cold.pay_pumps()?;
        assert_eq!(
            run_pumps(cold),
            Err(AdmissionError::Compile(CompileDefect::PayerHoldsNoHeat {
                site: missing
            }))
        );
    }

    for bad in [thermal_beds(false, true)?, {
        let mut vr = vessel_root_anatomy(false)?;
        vr.pay_pumps()?;
        vr
    }] {
        assert_eq!(
            run_pumps(bad),
            Err(AdmissionError::Compile(CompileDefect::PaidWorkHasNoStore {
                work: Work::Pumps
            }))
        );
    }

    let both_res = assemble(thermal_beds(true, true)?, |mut b| {
        let (mut fl, ports) = b.fluids()?.parts();
        let receipt = ports.pump_work(&mut fl);
        zero_site(&mut fl, &receipt, class);
        let paid = ports.paid_pump_work(&mut fl);
        let still = fl.site_kernel(|mut k| {
            let z = k.zero::<Rate<Energy>>();
            k.finish(z, fl.every_mode(), class)
        });
        paid.post(&mut fl, still);
        b.add(fl.finish());
        b.compile()
    });
    assert_eq!(
        both_res.map(|_| ()),
        Err(AdmissionError::Compile(CompileDefect::PumpWorkTwice))
    );
    Ok(())
}
