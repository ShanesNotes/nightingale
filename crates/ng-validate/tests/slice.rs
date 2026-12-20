use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::catalog::{
    BaroreceptorAfferents, CapillaryAndVenousPressure, CoreTemperature, Defines, Reads, ShiverDrive,
};
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const KF: f64 = 2.0;
const CAPILLARY: f64 = 11.0;
const START: f64 = 100.0;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn origin() -> Position {
    Position::new(m(0.0), m(0.0), m(0.0))
}
fn site<C: SiteClass>(key: &'static str) -> SiteId {
    AnatomyBuilder::new().site::<C>(key, origin()).id()
}
fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, b: Binding, v: f64) {
    p.synthetic(ParameterKey::new(k), b, m::<U>(v), "s").unwrap();
}
fn sorted(mut s: Vec<SiteId>) -> Vec<SiteId> {
    s.sort_unstable();
    s
}
fn at_adm(s: &ng_record::Session<'_, ng_record::Running>, body: &CompiledBody, kind: RowKind) -> f64 {
    let row = body.rows().iter().find(|r| r.kind() == kind).unwrap();
    f64::from_bits(s.record().accepted().value(row.id()).bits()[0])
}

#[test]
fn slice_map_compile_columns_and_held_anchors() -> Result<(), AdmissionError> {
    let (anat, body_site) = (arena_anatomy()?, site::<TissueSite>("body"));
    let named = |k| {
        anat.members(AnatomyBuilder::new().region(k, body_site))
            .map(<[SiteId]>::to_vec)
    };
    let mut every: Vec<SiteId> = ["body", "heart", "kidney", "carotid sinus", "aortic arch"]
        .into_iter()
        .map(site::<TissueSite>)
        .collect();
    every.extend(
        [
            "right atrium",
            "right ventricle",
            "left atrium",
            "left ventricle",
            "pulmonary artery",
            "pulmonary vein",
            "systemic arteries",
            "central veins",
            "splanchnic veins",
            "leg veins",
            "renal tubule",
            "collecting duct",
            "bladder",
        ]
        .into_iter()
        .map(site::<VesselSegment>),
    );
    every.extend(
        [
            "pulmonary bed",
            "splanchnic bed",
            "leg bed",
            "glomerular bed",
            "peritubular bed",
        ]
        .into_iter()
        .map(site::<CapillaryBed>),
    );
    every.extend(
        ["pleural space", "abdominal space"]
            .into_iter()
            .map(site::<EnclosedSpace>),
    );
    every.extend(
        [
            "sinoatrial junction",
            "myocardial junction",
            "arteriolar junction",
            "venous junction",
            "renal junction",
        ]
        .into_iter()
        .map(site::<Junction>),
    );
    every.push(site::<NerveSegment>("cranial segment"));
    assert_eq!(named("body").map(sorted), Some(sorted(every)));
    let kidney = vec![
        site::<TissueSite>("kidney"),
        site::<CapillaryBed>("glomerular bed"),
        site::<CapillaryBed>("peritubular bed"),
        site::<Junction>("renal junction"),
        site::<VesselSegment>("renal tubule"),
        site::<VesselSegment>("collecting duct"),
    ];
    assert_eq!(named("kidney").map(sorted), Some(sorted(kidney)));

    let mut sc = arena_schema()?;
    sc.boundary::<Water>(
        "unclaimed water",
        BoundaryDirection::IntoBody,
        site::<VesselSegment>("splanchnic veins"),
        Space::Lumen,
    )?;
    let bad = assemble(sc, |mut b| {
        hold_outside_slice(&mut b)?;
        arena_organs(&mut b)?;
        b.compile()
    });
    assert_eq!(
        bad.err(),
        Some(AdmissionError::Compile(CompileDefect::OmittedLaw {
            law: LawName {
                owner: "Boundary",
                local: "unclaimed water"
            }
        }))
    );

    let body = arena_body()?;
    assert_eq!(body.held().count(), OUTSIDE_SLICE);
    let cols = |l| body.columns().iter().filter(|c| c.origin().local == l).count();
    assert_eq!(
        (
            cols("circulation"),
            cols("valves"),
            cols("starling"),
            cols("lymph")
        ),
        (72, 30, 25, 25)
    );

    let (leg, id) = (site::<CapillaryBed>("leg bed"), AnchorId::new("bench.pool"));
    let bound = |space| -> Result<Option<AdmissionError>, AdmissionError> {
        let row = RowKind::Amount {
            site: leg,
            space,
            species: Species::Water,
        };
        let mut pkt = arena_packet(&body)?;
        pkt.anchor(Synthetic::new(
            id,
            Snapshot::new(row, "g", AnchorStatistic::Instant, m::<Water>(START)),
            "s",
        ))?;
        Ok(body.bind(pkt).err())
    };
    assert_eq!(
        bound(Space::Cells)?,
        Some(AdmissionError::AnchorOnParameters { anchor: id })
    );
    assert_eq!(
        bound(Space::Interstitium)?,
        Some(AdmissionError::InstantOnPulsatile { anchor: id })
    );
    let enc = RowKind::Algebraic(Slot {
        law: LawName {
            owner: "GI",
            local: "enclosure_pressure",
        },
        at: Context::Site(site::<EnclosedSpace>("abdominal space")),
    });
    let mut pkt = arena_packet(&body)?;
    pkt.anchor(Synthetic::new(
        id,
        Snapshot::new(enc, "g", AnchorStatistic::Instant, m::<Pressure>(START)),
        "s",
    ))?;
    assert_eq!(
        body.bind(pkt).err(),
        Some(AdmissionError::AnchorOnParameters { anchor: id })
    );
    Ok(())
}

fn settling_bed() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, vessel, bed, belly) = (
        map.site::<TissueSite>("body", origin()),
        map.site::<VesselSegment>("vessel", origin()),
        map.site::<CapillaryBed>("bed", origin()),
        map.site::<EnclosedSpace>("belly", origin()),
    );
    for at in [vessel.id(), bed.id(), belly.id()] {
        map.contain(root.id(), at);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    map.enclose(
        &belly,
        &[bed.id()],
        Compliance::Held {
            card: Gastrointestinal::CARD,
        },
    );
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Lumen, "no circulation");
    sc.partial_volume(m(1.0))?;
    assemble(sc, |mut b| {
        let (fast, slow) = (
            RateClass::new(RateBand::Wave, 3_600_000_000_000)?,
            RateClass::new(RateBand::Hours, 3_600_000_000_000)?,
        );
        let (mut gi, gi_p) = b
            .hold(HeldDeclaration::<Gastrointestinal>::new(vec![], vec![], "s"))?
            .parts();
        let held_p =
            gi.parameter::<Pressure>(ParameterKey::new("gi.abdominal-pressure"), Admissible::finite());
        let enc_k = gi.site_kernel(|mut k| {
            let v = k.parameter(&held_p);
            k.finish(v, gi.every_mode(), slow)
        });
        gi.define_at(&gi_p.enclosure_pressure, enc_k);
        b.add(gi.finish());
        let held_bc = b
            .hold(HeldDeclaration::<BloodChemistry>::new(
                vec![],
                vec![Space::Cells],
                "s",
            ))?
            .parts()
            .0
            .finish();
        b.add(held_bc);

        let (mut cv, _) = b.cardiovascular()?.parts();
        let prs: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = cv.emit();
        let cap_p = cv.site_parameter::<CapillaryBed, Pressure>(
            ParameterKey::new("bench.capillary"),
            Admissible::finite(),
        );
        for out in [&prs.capillary_pressure, &prs.venous_pressure] {
            let def = cv.site_kernel(|mut k| {
                let v = k.site_parameter(&cap_p);
                k.finish(v, cv.every_mode(), fast)
            });
            cv.define_at(out, def);
        }
        b.add(cv.finish());

        let (mut fl, ports) = b.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let prs: CapillaryAndVenousPressure<Reads<'_, Fluids>> = fl.receive();
        let e = fl
            .site_parameter::<CapillaryBed, Elastance>(ParameterKey::new("bench.e"), Admissible::positive());
        let kf = fl.site_parameter::<CapillaryBed, Conductance<Water>>(
            ParameterKey::new("bench.kf"),
            Admissible::positive(),
        );
        let flow = fl.site_kernel(|mut k| {
            let (pl, it) = (k.at_site(&route.from_amount()), k.at_site(&route.to_amount()));
            let (pl, it, s1, s2) = (
                k.volume(pl),
                k.volume(it),
                k.site_parameter(&e),
                k.site_parameter(&e),
            );
            let (ins, outs) = (k.multiply(s1, pl), k.multiply(s2, it));
            let (ins, outs) = (
                k.as_dimension::<_, Pressure>(ins),
                k.as_dimension::<_, Pressure>(outs),
            );
            let (walls, cap, ar) = (
                k.subtract(ins, outs),
                k.at_site(&prs.capillary_pressure),
                k.at_site(&ports.extravascular_pressure),
            );
            let drv = k.subtract(cap, ar);
            let (hd, cond) = (k.add(walls, drv), k.site_parameter(&kf));
            let f = k.conductance_flow(cond, hd);
            k.finish(f, fl.every_mode(), fast)
        });
        fl.transfer_at(&route, flow);
        b.add(fl.finish());
        b.compile()
    })
}

fn coupled_loop() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    assemble(Schema::new(map.finish()?)?, |mut b| {
        let fast = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut ns, _) = b.nervous()?.parts();
        let (out, back): (
            ShiverDrive<Defines<'_, Nervous>>,
            CoreTemperature<Reads<'_, Nervous>>,
        ) = (ns.emit(), ns.receive());
        let bp = ns.parameter::<Quotient<Dimensionless, Temperature>>(
            ParameterKey::new("bench.b"),
            Admissible::finite(),
        );
        let drv = ns.kernel(|mut k| {
            let (w, g) = (k.read(&back.core_temperature), k.parameter(&bp));
            let pr = k.multiply(g, w);
            let v = k.as_dimension(pr);
            k.finish(v, ns.every_mode(), fast)
        });
        ns.define(&out.shiver_drive, drv);
        b.add(ns.finish());

        let (mut mt, _) = b
            .hold(HeldDeclaration::<Metabolism>::new(vec![], vec![], "s"))?
            .parts();
        let (out, back): (
            CoreTemperature<Defines<'_, Metabolism>>,
            ShiverDrive<Reads<'_, Metabolism>>,
        ) = (mt.emit(), mt.receive());
        let (ap, deg) = (
            mt.parameter::<Temperature>(ParameterKey::new("bench.a"), Admissible::finite()),
            mt.parameter::<Temperature>(ParameterKey::new("bench.degree"), Admissible::finite()),
        );
        let (slp, clm) = (
            mt.parameter::<Rate<Dimensionless>>(ParameterKey::new("bench.slope"), Admissible::finite()),
            mt.state::<Dimensionless>("climbing", Admissible::finite()),
        );
        let cl_k = mt.kernel(|mut k| {
            let r = k.parameter(&slp);
            k.finish(r, mt.every_mode(), fast)
        });
        mt.memory_rate(&clm, cl_k);
        let wm = mt.kernel(|mut k| {
            let (d, g, dg, cl) = (
                k.read(&back.shiver_drive),
                k.parameter(&ap),
                k.parameter(&deg),
                k.state(&clm),
            );
            let (sc, bs) = (k.scale(g, d), k.scale(dg, cl));
            let v = k.add(sc, bs);
            k.finish(v, mt.every_mode(), fast)
        });
        mt.define(&out.core_temperature, wm);
        b.add(mt.finish());
        b.compile()
    })
}

#[test]
fn settling_bed_validity_range_and_coupled_loop() -> Result<(), InitializationFailure> {
    let (store, body) = (MemoryStore::default(), settling_bed()?);
    let (bed, belly, cls) = (
        site::<CapillaryBed>("bed"),
        site::<EnclosedSpace>("belly"),
        Binding::Class(Class::CapillaryBed),
    );
    let mut pkt = ParameterPacket::periodic(Cycle::new(
        NonZeroU64::new(SECOND).unwrap(),
        NonZeroU32::new(4).unwrap(),
    )?);
    pkt.within(admission_tolerance());
    syn::<Elastance>(&mut pkt, "bench.e", cls, 1.0);
    syn::<Conductance<Water>>(&mut pkt, "bench.kf", cls, KF);
    syn::<Pressure>(&mut pkt, "bench.capillary", cls, CAPILLARY);
    syn::<Pressure>(&mut pkt, "gi.abdominal-pressure", Binding::Body, 5.0);
    for r in body.rows() {
        match r.kind() {
            RowKind::Algebraic(_) => pkt.start(r.kind(), m::<Pressure>(1.0), "s")?,
            k => pkt.start(k, m::<Water>(START), "s")?,
        }
    }
    let amt = |space, site| RowKind::Amount {
        site,
        space,
        species: Species::Water,
    };
    let lens = body.lens(
        vec![ChannelSpec::new("g", amt(Space::Plasma, bed))],
        NonZeroU64::new(SECOND).unwrap(),
    )?;
    let cr_q = ReferenceIntegrator::new(SECOND / 4);
    let s = admit_solved(&body, pkt, BoundaryPort::new(Vec::new())?, &cr_q, &lens, &store)?.session;
    let dr = (CAPILLARY - 5.0) / 2.0;
    assert!((at_adm(&s, &body, amt(Space::Plasma, bed)) - (START - dr)).abs() < 1e-9);
    assert!((at_adm(&s, &body, amt(Space::Interstitium, bed)) - (START + dr)).abs() < 1e-9);
    assert_eq!(
        (
            at_adm(&s, &body, amt(Space::Cells, bed)),
            at_adm(&s, &body, amt(Space::Fluid, belly))
        ),
        (START, START)
    );
    let cap_k = RowKind::Algebraic(Slot {
        law: LawName {
            owner: "CV",
            local: "capillary_pressure",
        },
        at: Context::Site(bed),
    });
    assert!((at_adm(&s, &body, cap_k) - CAPILLARY).abs() < 1e-9);

    let mut v_map = AnatomyBuilder::new();
    v_map.site::<TissueSite>("body", origin());
    let v_body = assemble(Schema::new(v_map.finish()?)?, |mut b| {
        let (mut laws, _) = b.cardiovascular()?.parts();
        let out: BaroreceptorAfferents<Defines<'_, Cardiovascular>> = laws.emit();
        let st = laws.parameter::<Dimensionless>(ParameterKey::new("cv.stretch"), Admissible::finite());
        let fast = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let judged = laws.kernel(|mut k| {
            let v = k.parameter(&st);
            k.finish(v, laws.every_mode(), fast)
        });
        let other = laws.kernel(|mut k| {
            let v = k.parameter(&st);
            k.finish(v, laws.every_mode(), fast)
        });
        laws.validity(&judged, ValidityRange::new(m(0.0), m(1.0), Basis::Fixture("s"))?);
        laws.define(&out.carotid_sinus_stretch, judged);
        laws.define(&out.aortic_arch_stretch, other);
        b.add(laws.finish());
        b.compile()
    })?;
    let mut v_pkt = ParameterPacket::new();
    syn::<Dimensionless>(&mut v_pkt, "cv.stretch", Binding::Body, 4.0);
    for r in v_body.rows() {
        v_pkt.start(r.kind(), m::<Dimensionless>(4.0), "s")?;
    }
    let cr1 = ReferenceIntegrator::new(SECOND);
    let vs = admit_fixture(&v_body, v_pkt, BoundaryPort::new(Vec::new())?, &cr1, &store)?;
    let ng_record::Step::Accepted(_, rc) = vs.step() else {
        panic!()
    };
    assert_eq!(f64::from_bits(rc.excursions()[0].value().bits()[0]), 4.0);

    let c_body = coupled_loop()?;
    let climbing = RowKind::Memory(
        LawName {
            owner: "MT",
            local: "climbing",
        }
        .into(),
    );
    let temp = RowKind::Algebraic(
        LawName {
            owner: "MT",
            local: "core_temperature",
        }
        .into(),
    );
    let drive = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "shiver_drive",
        }
        .into(),
    );
    let mut c_pkt = ParameterPacket::new();
    syn::<Temperature>(&mut c_pkt, "bench.a", Binding::Body, 0.5);
    syn::<Quotient<Dimensionless, Temperature>>(&mut c_pkt, "bench.b", Binding::Body, 0.5);
    syn::<Temperature>(&mut c_pkt, "bench.degree", Binding::Body, 1.0);
    syn::<Rate<Dimensionless>>(&mut c_pkt, "bench.slope", Binding::Body, 3.0);
    for (r, v) in [(climbing, 3.0), (drive, 2.0)] {
        c_pkt.start(r, m::<Dimensionless>(v), "s")?;
    }
    c_pkt.start(temp, m::<Temperature>(4.0), "s")?;
    let cs = run_until(
        admit_fixture(&c_body, c_pkt, BoundaryPort::new(Vec::new())?, &cr1, &store)?,
        SimTime::from_ns(SECOND),
    )
    .unwrap_or_else(|e| panic!("{:?}", e.fault()));
    for (r, exp) in [(climbing, 6.0), (temp, 8.0), (drive, 4.0)] {
        assert!((at_adm(&cs, &c_body, r) - exp).abs() < 1e-9);
    }
    Ok(())
}
