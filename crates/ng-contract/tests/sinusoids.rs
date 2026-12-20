use ng_contract::*;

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
    AnatomyBuilder::new().site::<C>(key, at().unwrap()).id()
}
fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}
fn edge(from: SiteId, to: SiteId) -> Context {
    Context::Edge { from, to }
}
fn sorted(mut cs: Vec<Context>) -> Vec<Context> {
    cs.sort_unstable();
    cs.dedup();
    cs
}
fn columns_of(body: &CompiledBody, origin: LawName) -> Vec<Context> {
    sorted(
        body.columns()
            .iter()
            .filter(|c| c.origin() == origin)
            .map(Column::context)
            .collect(),
    )
}

fn circuit(liver: bool, lymph: Option<Tissue>, with_interstitium: bool) -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, art, vn, l_bed, m_bed) = (
        map.site::<TissueSite>("body", at()?),
        map.site::<VesselSegment>("artery", at()?),
        map.site::<VesselSegment>("vein", at()?),
        map.site::<CapillaryBed>("liver bed", at()?),
        map.site::<CapillaryBed>("muscle bed", at()?),
    );
    for c in [art.id(), vn.id(), l_bed.id(), m_bed.id()] {
        map.contain(root.id(), c);
    }
    for (f, t) in [
        (art.id(), l_bed.id()),
        (l_bed.id(), vn.id()),
        (art.id(), m_bed.id()),
        (m_bed.id(), vn.id()),
        (vn.id(), art.id()),
    ] {
        map.connect(Network::Vascular, f, t);
    }
    match lymph {
        Some(Tissue::Liver) => map.connect(Network::Lymph, l_bed.id(), vn.id()),
        Some(_) => map.connect(Network::Lymph, m_bed.id(), vn.id()),
        None => {}
    }
    if liver {
        map.serves(&l_bed, Tissue::Liver);
        map.serves(&m_bed, Tissue::Muscle);
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Cells, "bench");
    if !with_interstitium {
        sc.leave_out(Space::Interstitium, "bench");
    } else {
        sc.carry::<Sodium, CapillaryBed>(Space::Interstitium);
    }
    sc.carry::<Sodium, Blood>(Space::Plasma);
    sc.carry::<Sodium, Blood>(Space::Lumen);
    Ok(sc)
}

#[derive(Clone, Copy, PartialEq)]
enum Liver {
    Unstated,
    Built,
    Held,
}

fn circulate(liver: Liver) -> Result<CompiledBody, AdmissionError> {
    let mut sc = circuit(liver != Liver::Unstated, None, false)?;
    sc.pool::<Energy>(site::<TissueSite>("body"), Space::Elastic)?;
    assemble(sc, |mut b| {
        let cls = slow()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let (pr, _) = ports.blood_pressure(&mut cv);
        let held =
            cv.site_parameter::<Blood, Pressure>(ParameterKey::new("cv.pressure"), Admissible::finite());
        let val = cv.site_kernel(|mut k| {
            let v = k.site_parameter(&held);
            k.finish(v, cv.every_mode(), cls)
        });
        cv.define_at(&pr, val);
        let route = ports.circulation(&mut cv);
        let st = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.transfer_along(&route, st);
        let fallen = ports.gravity_work(&mut cv);
        let paid = cv.edge_kernel(|mut k| {
            let _ = k.edge_flow();
            let z = k.zero::<Rate<Energy>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.transfer_along(&fallen, paid);
        b.add(cv.finish());
        match liver {
            Liver::Unstated => {}
            Liver::Built => {
                let (mut hp, ports) = b.hepatic(None)?.parts();
                let (route, pr) = (ports.sinusoids(&mut hp), ports.blood_pressure());
                let st = hp.edge_kernel(|mut k| {
                    let (_, _) = (k.upstream(&pr), k.downstream(&pr));
                    let z = k.zero::<Rate<Water>>();
                    k.finish(z, hp.every_mode(), cls)
                });
                hp.transfer_along(&route, st);
                b.add(hp.finish());
            }
            Liver::Held => {
                let mut held = b.hold(HeldDeclaration::<Hepatic>::new(vec![], vec![], "stand-in"))?;
                let (si, _) = held.stand_ins();
                let st = si.edge_kernel(|mut k| {
                    let z = k.zero::<Rate<Water>>();
                    k.finish(z, si.every_mode(), cls)
                });
                let (mut hp, ports) = b.hepatic(Some(held))?.parts();
                let route = ports.sinusoids(&mut hp);
                hp.transfer_along(&route, st);
                b.add(hp.finish());
            }
        }
        b.compile()
    })
}

fn drained(sinusoids: bool, lymph: Option<Tissue>) -> Result<CompiledBody, AdmissionError> {
    assemble(circuit(true, lymph, true)?, |mut b| {
        let cls = slow()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let st = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.transfer_along(&route, st);
        b.add(cv.finish());
        if sinusoids {
            let (mut hp, ports) = b.hepatic(None)?.parts();
            let route = ports.sinusoids(&mut hp);
            let st = hp.edge_kernel(|mut k| {
                let z = k.zero::<Rate<Water>>();
                k.finish(z, hp.every_mode(), cls)
            });
            hp.transfer_along(&route, st);
            b.add(hp.finish());
        }
        let (mut fl, ports) = b.fluids()?.parts();
        let wall = ports.starling(&mut fl);
        let st = fl.site_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, fl.every_mode(), cls)
        });
        fl.transfer_at(&wall, st);
        if lymph.is_some() {
            let route = ports.lymph(&mut fl);
            let rd = fl.edge_kernel(|mut k| {
                let _ = k.edge_flow();
                let z = k.zero::<Rate<Water>>();
                k.finish(z, fl.every_mode(), cls)
            });
            fl.transfer_along(&route, rd);
        }
        b.add(fl.finish());
        b.compile()
    })
}

fn switch<'b, O: Owner>(
    laws: &mut FragmentBuilder<'b, O>,
    route: &EdgeRoute<'b, O, Water>,
) -> Result<(), AdmissionError> {
    let cls = slow()?;
    let [on, off] = laws.modes_along(route, "switch", ["on", "off"]);
    let flow = laws.edge_kernel::<VascularEdge, _, _>(|mut k| {
        let f = k.edge_flow();
        k.finish(f, on.only(), cls)
    });
    laws.event(Guard::new(flow, Crossing::Falling, on.to(&off)?));
    Ok(())
}

fn switched(hepatic: bool) -> Result<CompiledBody, AdmissionError> {
    assemble(circuit(true, None, false)?, |mut b| {
        let cls = slow()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let st = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.transfer_along(&route, st);
        if !hepatic {
            switch(&mut cv, &route)?;
        }
        b.add(cv.finish());
        let (mut hp, ports) = b.hepatic(None)?.parts();
        let route = ports.sinusoids(&mut hp);
        let st = hp.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, hp.every_mode(), cls)
        });
        hp.transfer_along(&route, st);
        if hepatic {
            switch(&mut hp, &route)?;
        }
        b.add(hp.finish());
        b.compile()
    })
}

#[test]
fn every_plain_vascular_edge_is_reached_by_circulation_or_the_sinusoids_and_never_both()
-> Result<(), AdmissionError> {
    let (art, vn, lb, mb) = (
        site::<VesselSegment>("artery"),
        site::<VesselSegment>("vein"),
        site::<CapillaryBed>("liver bed"),
        site::<CapillaryBed>("muscle bed"),
    );
    let (le, oe) = (
        vec![edge(art, lb), edge(lb, vn)],
        vec![edge(art, mb), edge(mb, vn), edge(vn, art)],
    );
    let body = circulate(Liver::Built)?;
    assert_eq!(columns_of(&body, law("CV", "circulation")), sorted(oe.clone()));
    assert_eq!(columns_of(&body, law("HP", "sinusoids")), sorted(le.clone()));
    assert_eq!(
        columns_of(&circulate(Liver::Unstated)?, law("CV", "circulation")),
        sorted([le.clone(), oe].concat())
    );

    let held_b = circulate(Liver::Held)?;
    assert_eq!(held_b.held().collect::<Vec<_>>(), ["HP"]);
    assert_eq!(columns_of(&held_b, law("HP", "sinusoids")), sorted(le));
    Ok(())
}

#[test]
fn the_flow_at_a_liver_bed_edge_is_the_sinusoids_whoever_reads_it() -> Result<(), AdmissionError> {
    let (art, vn, lb) = (
        site::<VesselSegment>("artery"),
        site::<VesselSegment>("vein"),
        site::<CapillaryBed>("liver bed"),
    );
    let body = circulate(Liver::Built)?;
    let rows = body.rows().iter().filter_map(|r| match r.kind() {
        RowKind::Algebraic(Slot { law: f, at }) if f == law("HP", "sinusoids") => Some(at),
        _ => None,
    });
    assert_eq!(sorted(rows.collect()), sorted(vec![edge(art, lb), edge(lb, vn)]));
    Ok(())
}

#[test]
fn the_sinusoids_leave_a_valved_edge_of_the_liver_bed_to_the_valves() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, art, vn, lb) = (
        map.site::<TissueSite>("body", at()?),
        map.site::<VesselSegment>("artery", at()?),
        map.site::<VesselSegment>("vein", at()?),
        map.site::<CapillaryBed>("liver bed", at()?),
    );
    for c in [art.id(), vn.id(), lb.id()] {
        map.contain(root.id(), c);
    }
    map.connect(Network::Vascular, art.id(), lb.id());
    map.valve(lb.id(), vn.id());
    map.connect(Network::Vascular, vn.id(), art.id());
    map.serves(&lb, Tissue::Liver);
    let mut sc = Schema::new(map.finish()?)?;
    for sp in [Space::Interstitium, Space::Cells] {
        sc.leave_out(sp, "bench");
    }
    sc.carry::<Sodium, Blood>(Space::Plasma);
    sc.carry::<Sodium, Blood>(Space::Lumen);
    let body = assemble(sc, |mut b| {
        let cls = slow()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let st = cv.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.transfer_along(&route, st);
        let fl = ports.valves(&mut cv).flow_memory();
        let h = cv.edge_kernel::<ValveEdge, _, _>(|mut k| {
            let z = k.zero::<Rate<Rate<Water>>>();
            k.finish(z, cv.every_mode(), cls)
        });
        cv.memory_rate(&fl, h);
        b.add(cv.finish());
        let (mut hp, ports) = b.hepatic(None)?.parts();
        let route = ports.sinusoids(&mut hp);
        let st = hp.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, hp.every_mode(), cls)
        });
        hp.transfer_along(&route, st);
        b.add(hp.finish());
        b.compile()
    })?;
    assert_eq!(
        columns_of(&body, law("HP", "sinusoids")),
        [edge(
            site::<VesselSegment>("artery"),
            site::<CapillaryBed>("liver bed")
        )]
    );
    Ok(())
}

#[test]
fn a_liver_bed_beside_circulation_owes_the_hepatic_cards_sinusoids() {
    assert_eq!(
        drained(false, None).map(|b| b.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::OmittedLaw {
            law: law("HP", "sinusoids")
        }))
    );
}

#[test]
fn a_lymph_law_reads_no_blood_flow_at_the_liver_bed_as_at_any_other() {
    for bed in [Tissue::Liver, Tissue::Muscle] {
        assert_eq!(
            drained(true, Some(bed)).map(|b| b.model_hash()),
            Err(AdmissionError::Compile(CompileDefect::NoSuchRead {
                law: law("FL", "lymph")
            }))
        );
    }
}

#[test]
fn a_guard_on_a_switch_along_circulation_reads_the_flow_at_its_own_edge() -> Result<(), AdmissionError> {
    switched(false)?;
    Ok(())
}

#[test]
fn the_hepatic_card_reads_the_flow_along_its_own_sinusoids() -> Result<(), AdmissionError> {
    switched(true)?;
    Ok(())
}
