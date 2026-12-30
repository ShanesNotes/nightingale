use ng_contract::{Space::*, *};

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

fn zero_circ<'b>(
    cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ports: &CardiovascularPorts<'b>,
    class: RateClass,
) {
    let route = ports.circulation(cv);
    zero_edge(cv, &route, class);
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
fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}
fn site<C: SiteClass>(key: &'static str) -> SiteId {
    AnatomyBuilder::new().site::<C>(key, at().unwrap()).id()
}
fn no_read(owner: &'static str, local: &'static str) -> Option<AdmissionError> {
    Some(AdmissionError::Compile(CompileDefect::NoSuchRead {
        law: law(owner, local),
    }))
}
fn unsupplied(owner: &'static str, local: &'static str, site: SiteId) -> Option<AdmissionError> {
    Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
        law: law(owner, local),
        site,
    }))
}
fn no_supply(owner: &'static str, local: &'static str, site: SiteId) -> Option<AdmissionError> {
    Some(AdmissionError::Compile(CompileDefect::NoSupply {
        law: law(owner, local),
        site,
    }))
}
fn wrong_net(site: &'static str) -> Option<AdmissionError> {
    Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork { site }))
}

#[derive(Clone, Copy, PartialEq)]
enum Nerve {
    Supplied,
    Stated,
    Lost,
    NoReceptor,
    Bare,
}

#[derive(Clone, Copy, PartialEq)]
enum Spelling {
    Plain,
    Accepting,
}

#[derive(Clone, Copy, PartialEq)]
enum Reader {
    Site,
    Edge,
    Sum,
    Guard,
    Whole,
    OverItself,
    Twice,
    Discarded,
}

fn felt<'b, 'k, S>(
    k: &mut Kernel<'b, 'k, Cardiovascular, S>,
    port: &ReadPort<'b, Cardiovascular, PerSite<Junction, Dimensionless>>,
    spelling: Spelling,
) -> Expr<'b, 'k, Cardiovascular, Dimensionless> {
    match spelling {
        Spelling::Plain => k.at_junction(port),
        Spelling::Accepting => k.at_junction_if_supplied(port),
    }
}

fn read_in(reader: Reader, nerve: Nerve, spelling: Spelling) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    let junction = map.site::<Junction>("junction", at()?);
    for s in [a.id(), b.id(), junction.id()] {
        map.contain(root.id(), s);
    }
    map.connect(Network::Vascular, a.id(), b.id());
    map.connect(Network::Vascular, b.id(), a.id());
    match nerve {
        Nerve::Lost => map.supply(&junction, &[a.id()]),
        Nerve::Stated | Nerve::NoReceptor => {
            map.supply(&junction, &[a.id()]);
            map.unsupplied(&[b.id()]);
        }
        Nerve::Supplied => map.supply(&junction, &[a.id(), b.id()]),
        Nerve::Bare => map.unsupplied(&[a.id(), b.id()]),
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    if nerve != Nerve::NoReceptor {
        sc.carry::<Norepinephrine, Junction>(Space::Cleft);
        sc.carry::<Norepinephrine, Junction>(Space::Bound);
    }
    assemble(sc, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let alpha = ports.effect::<Norepinephrine>();
        let flow = cv.edge_kernel(|mut k| {
            let rate = if reader == Reader::Edge {
                let (ef, z) = (felt(&mut k, &alpha, spelling), k.zero::<Rate<Water>>());
                k.scale(z, ef)
            } else {
                k.zero()
            };
            k.finish(rate, cv.every_mode(), class)
        });
        cv.transfer_along(&route, flow);
        match reader {
            Reader::Site => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let val = cv.site_kernel(|mut k| {
                    let ef = felt(&mut k, &alpha, spelling);
                    k.finish(ef, cv.every_mode(), class)
                });
                cv.define_at(&row, val);
            }
            Reader::Edge => {}
            Reader::Sum => {
                let total = cv.algebraic::<Dimensionless>("total", Admissible::finite());
                let own = cv.kernel(|mut k| {
                    let v = k.algebraic(&total);
                    k.finish(v, cv.every_mode(), class)
                });
                let each = cv.site_kernel::<Blood, _, _>(|mut k| {
                    let ef = felt(&mut k, &alpha, spelling);
                    k.finish(ef, cv.every_mode(), class)
                });
                cv.sum_at(&total, own, each);
            }
            Reader::Guard => {
                let [on, off] = cv.modes_along(&route, "switch", ["on", "off"]);
                let gap = cv.edge_kernel::<VascularEdge, _, _>(|mut k| {
                    let ef = felt(&mut k, &alpha, spelling);
                    k.finish(ef, on.only(), class)
                });
                cv.event(Guard::new(gap, Crossing::Rising, on.to(&off)?));
            }
            Reader::OverItself => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let val = cv.site_kernel(|mut k| {
                    let (ov, un) = (felt(&mut k, &alpha, spelling), k.at_junction(&alpha));
                    let ratio = k.divide(ov, un);
                    let one = k.as_dimension(ratio);
                    k.finish(one, cv.every_mode(), class)
                });
                cv.define_at(&row, val);
            }
            Reader::Twice => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let val = cv.site_kernel(|mut k| {
                    let (f, s) = (felt(&mut k, &alpha, spelling), k.at_junction(&alpha));
                    let both = k.add(f, s);
                    k.finish(both, cv.every_mode(), class)
                });
                cv.define_at(&row, val);
            }
            Reader::Discarded => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let val = cv.site_kernel(|mut k| {
                    felt(&mut k, &alpha, spelling);
                    let z = k.zero();
                    k.finish(z, cv.every_mode(), class)
                });
                cv.define_at(&row, val);
            }
            Reader::Whole => {
                let mark = cv.algebraic::<Dimensionless>("marked", Admissible::finite());
                let held = cv.kernel(|mut k| {
                    let (ef, own) = (felt(&mut k, &alpha, spelling), k.algebraic(&mark));
                    let gap = k.subtract(own, ef);
                    k.finish(gap, cv.every_mode(), class)
                });
                cv.residual(&mark, held);
            }
        }
        body.add(cv.finish());
        if nerve != Nerve::NoReceptor {
            let (mut laws, ports) = body.receptor()?.parts();
            let binding = ports.binding::<Junction, Norepinephrine>(&mut laws);
            let none = laws.site_kernel(|mut k| {
                let z = k.zero::<Rate<Norepinephrine>>();
                k.finish(z, laws.every_mode(), class)
            });
            laws.transfer_at(&binding, none);
            let output = ports.effect::<Junction, Norepinephrine>(&mut laws);
            let share = laws.site_parameter::<Junction, Dimensionless>(
                ParameterKey::new("re.share"),
                Admissible::finite(),
            );
            let ef = laws.site_kernel(|mut k| {
                let v = k.site_parameter(&share);
                k.finish(v, laws.every_mode(), class)
            });
            laws.define_at(&output, ef);
            body.add(laws.finish());
        }
        body.compile()
    })
}

fn felt_residuals<const N: usize>(
    body: &CompiledBody,
    share: Binding,
    sites: [SiteId; N],
) -> Result<[f64; N], InitializationFailure> {
    let mut pkt = ParameterPacket::new();
    pkt.synthetic(
        ParameterKey::new("re.share"),
        share,
        Measure::<Dimensionless>::new(0.25)?,
        "s",
    )?;
    pkt.start_rest(
        body,
        |r| match r {
            RowKind::Algebraic(Slot { law, .. }) if law.owner == "Receptor" => 0.25,
            _ => 0.0,
        },
        "s",
    )?;
    let sys = body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let res = sys.evaluate(&sys.workspace())?;
    Ok(sites.map(|site| {
        let row = RowKind::Algebraic(Slot {
            law: LawName {
                owner: "CV",
                local: "felt",
            },
            at: Context::Site(site),
        });
        res[body
            .rows()
            .iter()
            .find(|k| k.kind() == row)
            .expect("row")
            .id()
            .index()]
    }))
}

struct GasAndGut {
    map: AnatomyBuilder,
    airway: SiteId,
    vessel: SiteId,
    bed: SiteId,
}

fn joined(
    network: Network,
    ends: fn(&GasAndGut) -> (SiteId, SiteId),
) -> Result<Result<Anatomy, AdmissionError>, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let airway = map.site::<TissueSite>("airway", at()?).id();
    let vessel = map.site::<VesselSegment>("vessel", at()?).id();
    let bed = map.site::<CapillaryBed>("bed", at()?).id();
    for s in [airway, vessel, bed] {
        map.contain(root.id(), s);
    }
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let gg = GasAndGut {
        map,
        airway,
        vessel,
        bed,
    };
    let (from, to) = ends(&gg);
    let mut m = gg.map;
    m.connect(network, from, to);
    Ok(m.finish())
}

#[test]
fn an_airway_edge_out_of_a_vessel_segment_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Airway, |s| (s.airway, s.bed))?.is_ok());
    assert_eq!(
        joined(Network::Airway, |s| (s.vessel, s.bed))?.err(),
        wrong_net("vessel")
    );
    Ok(())
}

#[test]
fn a_gut_edge_into_a_tissue_site_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Gut, |s| (s.vessel, s.bed))?.is_ok());
    assert_eq!(
        joined(Network::Gut, |s| (s.vessel, s.airway))?.err(),
        wrong_net("vessel")
    );
    Ok(())
}

#[test]
fn an_airway_edge_into_a_vessel_segment_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Airway, |s| (s.airway, s.bed))?.is_ok());
    assert_eq!(
        joined(Network::Airway, |s| (s.airway, s.vessel))?.err(),
        wrong_net("airway")
    );
    Ok(())
}

#[test]
fn a_gut_edge_out_of_a_bed_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Gut, |s| (s.vessel, s.bed))?.is_ok());
    assert_eq!(
        joined(Network::Gut, |s| (s.bed, s.vessel))?.err(),
        wrong_net("bed")
    );
    Ok(())
}

fn cargo(tissue_holds: bool, kept_back: bool) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    map.contain(root.id(), vessel.id());
    map.contain(root.id(), bed.id());
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    sc.leave_out(Space::Cells, "bench");
    sc.carry::<Albumin, Blood>(Space::Plasma);
    sc.carry::<Albumin, Blood>(Space::Lumen);
    if tissue_holds {
        sc.carry::<Albumin, CapillaryBed>(Space::Interstitium);
    }
    assemble(sc, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        body.add(cv.finish());
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut fl);
        if kept_back {
            route.keeps_back::<Albumin>(&mut fl);
        }
        let none = fl.site_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, fl.every_mode(), class)
        });
        fl.transfer_at(&route, none);
        body.add(fl.finish());
        body.compile()
    })
}

#[test]
fn a_species_one_end_of_a_route_lacks_is_refused_until_the_route_keeps_it_back() {
    let law = LawName {
        owner: "FL",
        local: "starling",
    };
    assert_eq!(
        cargo(false, false).err(),
        Some(AdmissionError::Compile(CompileDefect::CargoStranded {
            law,
            species: Species::Albumin,
        }))
    );
    let crossing = |b: &CompiledBody| {
        b.columns()
            .iter()
            .filter(|c| c.origin().local == "starling")
            .count()
    };
    assert_eq!(crossing(&cargo(false, true).expect("kept")), 1);
    assert_eq!(crossing(&cargo(true, false).expect("both")), 2);
}

#[test]
fn a_binding_stands_only_on_its_own_set_of_sites() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    for s in [vessel.id(), bed.id(), junction.id()] {
        map.contain(root.id(), s);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Cells, "bench");
    sc.leave_out(Space::Interstitium, "bench");
    for (s, sp) in [(bed.id(), Space::Plasma), (junction.id(), Space::Cleft)] {
        sc.pool::<Norepinephrine>(s, sp)?;
        sc.pool::<Norepinephrine>(s, Space::Bound)?;
    }
    let into = BoundaryDirection::IntoBody;
    sc.boundary::<Water>("blood", into, bed.id(), Space::Plasma)?;
    sc.boundary::<Water>("lumen", into, vessel.id(), Space::Lumen)?;
    sc.boundary::<Norepinephrine>("free", into, bed.id(), Space::Plasma)?;
    sc.boundary::<Norepinephrine>("bound", into, bed.id(), Space::Bound)?;
    let body = assemble(sc, |mut b| {
        let class = fast()?;
        let (mut laws, ports) = b.boundary()?.parts();
        for name in ["blood", "lumen"] {
            zero_body(&mut laws, &ports.route::<Water>(name)?.route, class);
        }
        for name in ["free", "bound"] {
            zero_body(&mut laws, &ports.route::<Norepinephrine>(name)?.route, class);
        }
        b.add(laws.finish());
        let (mut laws, ports) = b.receptor()?.parts();
        let route = ports.binding::<Junction, Norepinephrine>(&mut laws);
        zero_site(&mut laws, &route, class);
        b.add(laws.finish());
        b.compile()
    })?;
    let bindings: Vec<_> = body
        .columns()
        .iter()
        .filter(|c| c.origin().owner == "Receptor")
        .collect();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].context(), Context::Site(junction.id()));
    Ok(())
}

fn two_veins(marks: usize) -> Result<(Schema, [SiteId; 4]), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let artery = map.site::<VesselSegment>("artery", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let upper = map.site::<VesselSegment>("upper vein", at()?);
    let lower = map.site::<VesselSegment>("lower vein", at()?);
    let sites = [artery.id(), bed.id(), upper.id(), lower.id()];
    for (i, &s) in sites.iter().enumerate() {
        map.contain(root.id(), s);
        map.connect(Network::Vascular, s, sites[(i + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    for v in [&upper, &lower].into_iter().take(marks) {
        map.vein(v);
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    sc.leave_out(Space::Interstitium, "bench");
    sc.leave_out(Space::Cells, "bench");
    Ok((sc, sites))
}

fn laws_across_sets(marks: usize) -> Result<(CompiledBody, [SiteId; 4]), AdmissionError> {
    let (sc, sites) = two_veins(marks)?;
    let body = assemble(sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let share =
            cv.site_parameter::<Blood, Dimensionless>(ParameterKey::new("cv.share"), Admissible::finite());
        let (level, read) = cv.site_field::<Blood, Dimensionless>("level", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let v = k.site_parameter(&share);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&level, held);
        let (vein, _) = cv.site_field::<Veins, Dimensionless>("vein", Admissible::finite());
        let in_vein = cv.site_kernel(|mut k| {
            let (e, kn) = (k.at_site_in(&read), k.site_parameter_in(&share));
            let v = k.add(e, kn);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&vein, in_vein);
        let (bed, _) = cv.site_field::<CapillaryBed, Dimensionless>("bed", Admissible::finite());
        let in_bed = cv.site_kernel(|mut k| {
            let (e, kn) = (k.at_site_in(&read), k.site_parameter_in(&share));
            let v = k.add(e, kn);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&bed, in_bed);
        b.add(cv.finish());
        b.compile()
    })?;
    Ok((body, sites))
}

fn rows_of(body: &CompiledBody, local: &'static str) -> Vec<SiteId> {
    let named = LawName { owner: "CV", local };
    let mut sites: Vec<SiteId> = body
        .rows()
        .iter()
        .filter_map(|r| match r.kind() {
            RowKind::Algebraic(Slot {
                law,
                at: Context::Site(s),
            }) if law == named => Some(s),
            _ => None,
        })
        .collect();
    sites.sort_unstable();
    sites
}

#[test]
fn a_law_on_a_set_reads_at_its_own_site_the_entry_and_parameter_of_a_set_that_includes_it()
-> Result<(), InitializationFailure> {
    for marks in 0..=2 {
        let (body, [artery, bed, upper, lower]) = laws_across_sets(marks)?;
        let mut veins: Vec<SiteId> = [upper, lower].into_iter().take(marks).collect();
        veins.sort_unstable();
        assert_eq!(rows_of(&body, "vein"), veins);
        assert_eq!(rows_of(&body, "bed"), vec![bed]);
        let mut blood = vec![artery, bed, upper, lower];
        blood.sort_unstable();
        assert_eq!(rows_of(&body, "level"), blood);
    }
    let (body, sites) = laws_across_sets(2)?;
    let [artery, bed, upper, lower] = sites;
    let mut pkt = ParameterPacket::new();
    let share = ParameterKey::new("cv.share");
    for (bind, val) in [
        (Binding::Network(Network::Vascular), 64.0),
        (Binding::Site(upper), 16.0),
        (Binding::Site(lower), 32.0),
    ] {
        pkt.synthetic(share, bind, Measure::<Dimensionless>::new(val)?, "s")?;
    }
    let levels = [(upper, 1.0), (lower, 2.0), (artery, 4.0), (bed, 8.0)];
    pkt.start_rest(
        &body,
        |r| match r {
            RowKind::Algebraic(Slot {
                law:
                    LawName {
                        owner: "CV",
                        local: "level",
                    },
                at: Context::Site(s),
            }) => levels.iter().find(|e| e.0 == s).map_or(0.0, |e| e.1),
            _ => 0.0,
        },
        "s",
    )?;
    let sys = body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let vals = sys.evaluate(&sys.workspace())?;
    let at_res = |local: &str, site: SiteId| {
        body.rows().iter().find_map(|r| match r.kind() {
            RowKind::Algebraic(Slot {
                law,
                at: Context::Site(s),
            }) if law.local == local && s == site => Some(vals[r.id().index()]),
            _ => None,
        })
    };
    assert_eq!(at_res("vein", upper), Some(-17.0));
    assert_eq!(at_res("vein", lower), Some(-34.0));
    assert_eq!(at_res("bed", bed), Some(-72.0));
    assert_eq!(at_res("level", upper), Some(-15.0));
    assert_eq!(at_res("level", artery), Some(-60.0));
    Ok(())
}

#[test]
fn a_parameter_on_the_veins_defaults_from_the_vascular_network() -> Result<(), InitializationFailure> {
    let (sc, [_, _, upper, _]) = two_veins(1)?;
    let key = ParameterKey::new("cv.vein-share");
    let body = assemble(sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let share = cv.site_parameter::<Veins, Dimensionless>(key, Admissible::finite());
        let (vein, _) = cv.site_field::<Veins, Dimensionless>("vein", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let v = k.site_parameter(&share);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&vein, held);
        b.add(cv.finish());
        b.compile()
    })?;
    let slots: Vec<_> = body
        .parameters()
        .iter()
        .filter(|s| s.key() == key)
        .map(|s| (s.binding(), s.default_binding()))
        .collect();
    assert_eq!(
        slots,
        vec![(Binding::Site(upper), Some(Binding::Network(Network::Vascular)))]
    );
    let mut pkt = ParameterPacket::new();
    pkt.synthetic(
        key,
        Binding::Network(Network::Vascular),
        Measure::<Dimensionless>::new(0.25)?,
        "s",
    )?;
    pkt.start_rest(&body, |_| 0.0, "s")?;
    body.bind(pkt)?;
    Ok(())
}

fn collapsible_beds_body(marks: usize) -> Result<(CompiledBody, [SiteId; 4]), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let artery = map.site::<VesselSegment>("artery", at()?);
    let upper = map.site::<CapillaryBed>("upper bed", at()?);
    let lower = map.site::<CapillaryBed>("lower bed", at()?);
    let vein = map.site::<VesselSegment>("vein", at()?);
    let sites = [artery.id(), upper.id(), lower.id(), vein.id()];
    for (i, &s) in sites.iter().enumerate() {
        map.contain(root.id(), s);
        map.connect(Network::Vascular, s, sites[(i + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    for b in [&upper, &lower].into_iter().take(marks) {
        map.collapsible_bed(b);
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    sc.leave_out(Space::Interstitium, "bench");
    sc.leave_out(Space::Cells, "bench");
    let body = assemble(sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let share = cv.site_parameter::<CollapsibleBeds, Dimensionless>(
            ParameterKey::new("cv.bed-share"),
            Admissible::finite(),
        );
        let (bed, _) =
            cv.site_field::<CollapsibleBeds, Dimensionless>("collapsible bed", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let v = k.site_parameter(&share);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&bed, held);
        b.add(cv.finish());
        b.compile()
    })?;
    Ok((body, sites))
}

#[test]
fn a_law_on_the_collapsible_beds_stands_at_the_beds_the_map_marks() -> Result<(), AdmissionError> {
    for marks in 0..=2 {
        let (body, [_, upper, lower, _]) = collapsible_beds_body(marks)?;
        let mut beds: Vec<SiteId> = [upper, lower].into_iter().take(marks).collect();
        beds.sort_unstable();
        assert_eq!(rows_of(&body, "collapsible bed"), beds, "{marks}");
    }
    Ok(())
}

#[test]
fn a_parameter_on_the_collapsible_beds_defaults_from_the_vascular_network()
-> Result<(), InitializationFailure> {
    let (body, [_, upper, _, _]) = collapsible_beds_body(1)?;
    let key = ParameterKey::new("cv.bed-share");
    let slots: Vec<_> = body
        .parameters()
        .iter()
        .filter(|s| s.key() == key)
        .map(|s| (s.binding(), s.default_binding()))
        .collect();
    assert_eq!(
        slots,
        vec![(Binding::Site(upper), Some(Binding::Network(Network::Vascular)))]
    );
    let mut pkt = ParameterPacket::new();
    pkt.synthetic(
        key,
        Binding::Network(Network::Vascular),
        Measure::<Dimensionless>::new(0.25)?,
        "s",
    )?;
    pkt.start_rest(&body, |_| 0.0, "s")?;
    body.bind(pkt)?;
    Ok(())
}

#[test]
fn a_law_on_contracting_segments_stands_only_at_marked_segments_and_defaults_from_vascular()
-> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let ventricle = map.site::<VesselSegment>("ventricle", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let vein = map.site::<VesselSegment>("vein", at()?);
    let sites = [ventricle.id(), bed.id(), vein.id()];
    for (i, &s) in sites.iter().enumerate() {
        map.contain(root.id(), s);
        map.connect(Network::Vascular, s, sites[(i + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    map.contracting(&ventricle);
    let mut sc = Schema::new(map.finish()?)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    sc.leave_out(Space::Interstitium, "bench");
    sc.leave_out(Space::Cells, "bench");
    let body = assemble(sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let gain = cv.site_parameter::<Contracting, Dimensionless>(
            ParameterKey::new("cv.contract-gain"),
            Admissible::finite(),
        );
        let (field, _) =
            cv.site_field::<Contracting, Dimensionless>("contracting field", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let v = k.site_parameter(&gain);
            k.finish(v, cv.every_mode(), class)
        });
        cv.define_at(&field, held);
        b.add(cv.finish());
        b.compile()
    })?;
    assert_eq!(rows_of(&body, "contracting field"), vec![ventricle.id()]);
    let key = ParameterKey::new("cv.contract-gain");
    let slots: Vec<_> = body
        .parameters()
        .iter()
        .filter(|s| s.key() == key)
        .map(|s| (s.binding(), s.default_binding()))
        .collect();
    assert_eq!(
        slots,
        vec![(
            Binding::Site(ventricle.id()),
            Some(Binding::Network(Network::Vascular)),
        )]
    );
    Ok(())
}

#[test]
fn junction_supply_spellings_and_dimension_checks() -> Result<(), InitializationFailure> {
    assert!(read_in(Reader::Site, Nerve::Supplied, Spelling::Plain).is_ok());
    assert!(read_in(Reader::Site, Nerve::Supplied, Spelling::Accepting).is_ok());
    assert!(read_in(Reader::Site, Nerve::Stated, Spelling::Accepting).is_ok());
    let (site_a, site_b, junc) = (
        site::<VesselSegment>("a"),
        site::<VesselSegment>("b"),
        site::<Junction>("junction"),
    );
    let cv_felt = law("CV", "felt");

    for sp in [Spelling::Plain, Spelling::Accepting] {
        assert_eq!(
            read_in(Reader::Site, Nerve::Lost, sp).err(),
            no_supply("CV", "felt", site_b)
        );
        assert_eq!(
            read_in(Reader::Site, Nerve::NoReceptor, sp).err(),
            Some(AdmissionError::Compile(CompileDefect::NoReceptor {
                law: cv_felt,
                junction: junc
            }))
        );
        assert_eq!(
            read_in(Reader::Whole, Nerve::Supplied, sp).err(),
            no_read("CV", "marked")
        );
        let over_self = read_in(Reader::OverItself, Nerve::Supplied, sp)?;
        assert_eq!(
            over_self.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
            Some(AdmissionError::UnbackedConstant { law: cv_felt })
        );
    }

    for nv in [
        Nerve::Supplied,
        Nerve::Stated,
        Nerve::Lost,
        Nerve::NoReceptor,
        Nerve::Bare,
    ] {
        for sp in [Spelling::Plain, Spelling::Accepting] {
            assert_eq!(
                read_in(Reader::Discarded, nv, sp).err(),
                read_in(Reader::Site, nv, sp).err()
            );
        }
    }

    for (reader, local) in [
        (Reader::Site, "felt"),
        (Reader::Edge, "circulation"),
        (Reader::Sum, "total"),
        (Reader::Guard, "switch"),
    ] {
        assert_eq!(
            read_in(reader, Nerve::Stated, Spelling::Plain).err(),
            unsupplied("CV", local, site_b)
        );
        assert!(read_in(reader, Nerve::Stated, Spelling::Accepting).is_ok());
        let plain = read_in(reader, Nerve::Supplied, Spelling::Plain)?;
        let accepting = read_in(reader, Nerve::Supplied, Spelling::Accepting)?;
        assert_eq!(plain.model_hash(), accepting.model_hash());
        assert_eq!(plain.programs(), accepting.programs());
    }

    assert_eq!(
        read_in(Reader::Twice, Nerve::Bare, Spelling::Accepting).err(),
        unsupplied("CV", "felt", site_a)
    );

    let acc_body = read_in(Reader::Site, Nerve::Stated, Spelling::Accepting)?;
    assert_eq!(
        felt_residuals(&acc_body, Binding::Site(junc), [site_a, site_b])?,
        [-0.25, 0.0]
    );

    let effect_dim = |wrong_dim: bool| -> Result<CompiledBody, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at()?);
        let (v, o, j) = (
            map.site::<VesselSegment>("vessel", at()?),
            map.site::<VesselSegment>("other", at()?),
            map.site::<Junction>("junction", at()?),
        );
        for s in [v.id(), o.id(), j.id()] {
            map.contain(root.id(), s);
        }
        map.connect(Network::Vascular, v.id(), o.id());
        map.connect(Network::Vascular, o.id(), v.id());
        map.supply(&j, &[v.id(), o.id()]);
        let mut sc = Schema::new(map.finish()?)?;
        sc.leave_out(Space::Lumen, "bench");
        assemble(sc, |mut b| {
            let class = fast()?;
            let (mut rc, _) = b.receptor()?.parts();
            if wrong_dim {
                let (out, _) =
                    rc.site_field::<Junction, Pressure>("effect norepinephrine", Admissible::finite());
                let val = rc.site_kernel(|mut k| {
                    let z = k.zero::<Pressure>();
                    k.finish(z, rc.every_mode(), class)
                });
                rc.define_at(&out, val);
            } else {
                let (out, _) =
                    rc.site_field::<Junction, Dimensionless>("effect norepinephrine", Admissible::finite());
                let val = rc.site_kernel(|mut k| {
                    let z = k.zero::<Dimensionless>();
                    k.finish(z, rc.every_mode(), class)
                });
                rc.define_at(&out, val);
            }
            b.add(rc.finish());
            let (mut cv, ports) = b.cardiovascular()?.parts();
            let (out, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
            let alpha = ports.effect::<Norepinephrine>();
            let val = cv.site_kernel(|mut k| {
                let v = k.at_junction(&alpha);
                k.finish(v, cv.every_mode(), class)
            });
            cv.define_at(&out, val);
            b.add(cv.finish());
            b.compile()
        })
    };
    effect_dim(false)?;
    assert_eq!(
        effect_dim(true).err(),
        Some(AdmissionError::Compile(CompileDefect::FieldDimension {
            law: cv_felt,
            field: LawName {
                owner: "Receptor",
                local: "effect norepinephrine"
            },
        }))
    );

    let beside_row = |sp: Spelling| -> Result<(CompiledBody, SiteId), AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at()?);
        let vessel = map.site::<VesselSegment>("vessel", at()?);
        let bed = map.site::<CapillaryBed>("bed", at()?);
        map.contain(root.id(), vessel.id());
        map.contain(root.id(), bed.id());
        map.connect(Network::Vascular, vessel.id(), bed.id());
        map.connect(Network::Vascular, bed.id(), vessel.id());
        map.unsupplied(&[vessel.id(), bed.id()]);
        let mut sc = Schema::new(map.finish()?)?;
        sc.partial_volume(Measure::new(1.0)?)?;
        sc.leave_out(Space::Interstitium, "bench");
        sc.leave_out(Space::Cells, "bench");
        sc.carry::<Vasopressin, Blood>(Space::Plasma);
        sc.carry::<Vasopressin, Blood>(Space::Lumen);
        sc.pool::<Vasopressin>(bed.id(), Space::Bound)?;
        let body = assemble(sc, |mut b| {
            let class = fast()?;
            let (mut cv, ports) = b.cardiovascular()?.parts();
            zero_circ(&mut cv, &ports, class);
            let port = ports.effect::<Vasopressin>();
            let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
            let val = cv.site_kernel(|mut k| {
                let ef = felt(&mut k, &port, sp);
                k.finish(ef, cv.every_mode(), class)
            });
            cv.define_at(&row, val);
            b.add(cv.finish());
            let (mut rc, ports) = b.receptor()?.parts();
            let bind = ports.binding::<Blood, Vasopressin>(&mut rc);
            zero_site(&mut rc, &bind, class);
            let out = ports.effect::<Blood, Vasopressin>(&mut rc);
            let sh = rc
                .site_parameter::<Blood, Dimensionless>(ParameterKey::new("re.share"), Admissible::finite());
            let ef = rc.site_kernel(|mut k| {
                let v = k.site_parameter(&sh);
                k.finish(v, rc.every_mode(), class)
            });
            rc.define_at(&out, ef);
            b.add(rc.finish());
            b.compile()
        })?;
        Ok((body, bed.id()))
    };
    assert_eq!(
        beside_row(Spelling::Plain).err(),
        unsupplied("CV", "felt", site::<CapillaryBed>("bed"))
    );
    let (br_body, br_bed) = beside_row(Spelling::Accepting)?;
    assert_eq!(felt_residuals(&br_body, Binding::Site(br_bed), [br_bed])?, [0.0]);
    Ok(())
}

#[test]
fn map_reads_self_reads_tubules_valves_landmarks_and_context_mismatches() -> Result<(), InitializationFailure>
{
    let junc_self = |mode: u8| -> Result<CompiledBody, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let (root, j) = (
            map.site::<TissueSite>("body", at()?),
            map.site::<Junction>("junction", at()?),
        );
        map.contain(root.id(), j.id());
        let mut sc = Schema::new(map.finish()?)?;
        sc.pool::<Norepinephrine>(j.id(), Vesicle)?;
        sc.pool::<Norepinephrine>(j.id(), Cleft)?;
        assemble(sc, |mut b| {
            let class = fast()?;
            let (mut ns, ports) = b.nervous()?.parts();
            let rel = ports.release::<Norepinephrine>(&mut ns);
            zero_site(&mut ns, &rel, class);
            let (own, entry) = ns.site_field::<Junction, Dimensionless>("own", Admissible::finite());
            let q = ns.site_kernel(|mut k| {
                let z = k.zero();
                k.finish(z, ns.every_mode(), class)
            });
            ns.define_at(&own, q);
            let held = rel.from_amount::<Norepinephrine>();
            match mode {
                0 | 1 => {
                    let (cp, _) = ns.site_field::<Junction, Dimensionless>("copy", Admissible::finite());
                    let val = ns.site_kernel(|mut k| {
                        let v = if mode == 0 {
                            k.at_site(&entry)
                        } else {
                            k.at_junction(&entry)
                        };
                        k.finish(v, ns.every_mode(), class)
                    });
                    ns.define_at(&cp, val);
                }
                _ => {
                    let (cp, _) = ns.site_field::<Junction, Norepinephrine>("copy", Admissible::finite());
                    let val = ns.site_kernel(|mut k| {
                        let v = if mode == 2 {
                            k.at_site(&held)
                        } else {
                            k.at_junction(&held)
                        };
                        k.finish(v, ns.every_mode(), class)
                    });
                    ns.define_at(&cp, val);
                }
            }
            b.add(ns.finish());
            b.compile()
        })
    };
    assert!(junc_self(0).is_ok() && junc_self(2).is_ok());
    assert_eq!(
        junc_self(1).err(),
        no_supply("NS", "copy", site::<Junction>("junction"))
    );
    assert_eq!(junc_self(3).err(), no_read("NS", "copy"));

    let mut sup_twice = AnatomyBuilder::new();
    let (r0, a0, j0) = (
        sup_twice.site::<TissueSite>("body", at()?),
        sup_twice.site::<VesselSegment>("a", at()?),
        sup_twice.site::<Junction>("junction", at()?),
    );
    sup_twice.contain(r0.id(), a0.id());
    sup_twice.contain(r0.id(), j0.id());
    sup_twice.connect(Network::Vascular, a0.id(), a0.id());
    sup_twice.supply(&j0, &[a0.id()]);
    sup_twice.unsupplied(&[a0.id()]);
    assert_eq!(
        sup_twice.finish().err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::SuppliedTwice {
            site: "a"
        }))
    );

    for twice in [false, true] {
        let mut m = AnatomyBuilder::new();
        let r = m.site::<TissueSite>("body", at()?);
        let [va, vb] = ["a", "b"].map(|k| m.site::<VesselSegment>(k, at().unwrap()));
        m.contain(r.id(), va.id());
        m.contain(r.id(), vb.id());
        m.connect(Network::Vascular, va.id(), vb.id());
        m.connect(Network::Vascular, vb.id(), va.id());
        if twice {
            m.landmark(Landmark::CarotidSinus, va.id(), va.id());
            m.landmark(Landmark::CarotidSinus, vb.id(), vb.id());
            assert_eq!(
                m.finish().err(),
                Some(AdmissionError::Anatomy(AnatomyDefect::LandmarkTwice {
                    site: "a"
                }))
            );
        } else {
            m.connect(Network::Lymph, va.id(), vb.id());
            assert_eq!(m.finish().err(), wrong_net("a"));
        }
    }

    let mut ur_map = AnatomyBuilder::new();
    let (ur_r, ur_t) = (
        ur_map.site::<TissueSite>("body", at()?),
        ur_map.site::<VesselSegment>("tract", at()?),
    );
    ur_map.contain(ur_r.id(), ur_t.id());
    ur_map.connect(Network::Urinary, ur_r.id(), ur_t.id());
    assert_eq!(ur_map.finish().err(), wrong_net("body"));

    let mut w_el = AnatomyBuilder::new();
    let wr = w_el.site::<TissueSite>("body", at()?);
    w_el.region("whole", wr.id());
    let mut w_sc = Schema::new(w_el.finish()?)?;
    w_sc.pool::<Water>(wr.id(), Space::Elastic)?;
    w_sc.pool::<Energy>(wr.id(), Space::Thermal)?;
    let w_res = assemble(w_sc, |mut b| {
        let (mut cv, ports) = b.cardiovascular()?.parts();
        let r = ports.dissipation(&mut cv);
        let p = cv.parameter::<Rate<Energy>>(ParameterKey::new("power"), Admissible::positive());
        let c = RateClass::new(RateBand::Wave, 1_000_000_000)?;
        let law = cv.kernel(|mut k| {
            let v = k.parameter(&p);
            k.finish(v, cv.every_mode(), c)
        });
        cv.transfer(Transfer::new(&r, law));
        b.add(cv.finish());
        b.compile()
    });
    assert_eq!(
        w_res.err(),
        Some(AdmissionError::Compile(CompileDefect::OutOfPlace {
            site: wr.id(),
            space: Space::Elastic,
            species: Species::Water,
        }))
    );

    let tubule_test = |self_read: Option<bool>| -> Result<CompiledBody, AdmissionError> {
        let mut m = AnatomyBuilder::new();
        let r = m.site::<TissueSite>("body", at()?);
        let v = m.site::<VesselSegment>("vessel", at()?);
        let bd = m.site::<CapillaryBed>("bed", at()?);
        let tb = m.site::<VesselSegment>("tubule", at()?);
        let dc = m.site::<VesselSegment>("duct", at()?);
        for s in [v.id(), bd.id(), tb.id(), dc.id()] {
            m.contain(r.id(), s);
        }
        m.connect(Network::Vascular, v.id(), bd.id());
        m.connect(Network::Vascular, bd.id(), v.id());
        m.connect(Network::Urinary, bd.id(), tb.id());
        m.connect(Network::Urinary, tb.id(), dc.id());
        m.connect(Network::Reclaim, dc.id(), bd.id());
        let mut sc = Schema::new(m.finish()?)?;
        sc.leave_out(Space::Interstitium, "bench");
        sc.leave_out(Space::Cells, "bench");
        assemble(sc, |mut b| {
            let class = fast()?;
            let (mut cv, ports) = b.cardiovascular()?.parts();
            zero_circ(&mut cv, &ports, class);
            b.add(cv.finish());
            let (mut rn, ports) = b.renal()?.parts();
            let tub = ports.tubular(&mut rn);
            zero_edge(&mut rn, &tub, class);
            if let Some(discard) = self_read {
                let slot = rn.latched::<Rate<Water>>("filtration", Admissible::finite());
                let [off, on] = rn.modes_along(&tub, "switch", ["off", "on"]);
                let gap = rn.edge_kernel::<TubuleEdge, _, _>(|mut k| {
                    let z = k.zero::<Dimensionless>();
                    k.finish(z, off.only(), class)
                });
                let rd = rn.edge_kernel::<TubuleEdge, _, _>(|mut k| {
                    let inf = k.inflow();
                    let v = if discard { k.zero() } else { inf };
                    k.finish(v, off.only(), class)
                });
                rn.event(Guard::new(gap, Crossing::Rising, off.to(&on)?).latching(&slot, rd));
                b.add(rn.finish());
                return b.compile();
            }
            let filt = ports.filtration(&mut rn);
            zero_edge(&mut rn, &filt, class);
            let rec = ports.reclaim::<Water>(&mut rn);
            let inc = rn.edge_kernel(|mut k| {
                let v = k.inflow();
                k.finish(v, rn.every_mode(), class)
            });
            rn.transfer_along(&rec, inc);
            b.add(rn.finish());
            b.compile()
        })
    };
    assert_eq!(tubule_test(None).err(), no_read(Renal::CARD, "reclaim water"));
    for disc in [true, false] {
        assert_eq!(
            tubule_test(Some(disc)).err(),
            Some(
                CompileDefect::SelfReadingLatch {
                    slot: law(Renal::CARD, "filtration").into()
                }
                .into()
            )
        );
    }

    let mut rec_m = AnatomyBuilder::new();
    let (rr, rv, rj) = (
        rec_m.site::<TissueSite>("body", at()?),
        rec_m.site::<VesselSegment>("vessel", at()?),
        rec_m.site::<Junction>("renal", at()?),
    );
    let [rf, rb] = ["filter", "bed"].map(|k| rec_m.site::<CapillaryBed>(k, at().unwrap()));
    let [rt, rd] = ["tubule", "duct"].map(|k| rec_m.site::<VesselSegment>(k, at().unwrap()));
    for s in [rv.id(), rf.id(), rb.id(), rt.id(), rd.id(), rj.id()] {
        rec_m.contain(rr.id(), s);
    }
    for (fr, to) in [(rv.id(), rf.id()), (rf.id(), rb.id()), (rb.id(), rv.id())] {
        rec_m.connect(Network::Vascular, fr, to);
    }
    rec_m.connect(Network::Urinary, rf.id(), rt.id());
    rec_m.connect(Network::Urinary, rt.id(), rd.id());
    rec_m.connect(Network::Reclaim, rd.id(), rb.id());
    rec_m.supply(&rj, &[rf.id()]);
    rec_m.unsupplied(&[rb.id()]);
    let mut rec_sc = Schema::new(rec_m.finish()?)?;
    rec_sc.leave_out(Interstitium, "bench");
    rec_sc.leave_out(Cells, "bench");
    let rec_res = assemble(rec_sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        b.add(cv.finish());
        let (mut rn, ports) = b.renal()?.parts();
        let f_rt = ports.filtration(&mut rn);
        zero_edge(&mut rn, &f_rt, class);
        let t_rt = ports.tubular(&mut rn);
        zero_edge(&mut rn, &t_rt, class);
        let (drv, nv) = rn.site_field::<Junction, Dimensionless>("drive", Admissible::finite());
        let q = rn.site_kernel(|mut k| {
            let z = k.zero();
            k.finish(z, rn.every_mode(), class)
        });
        rn.define_at(&drv, q);
        let rec = ports.reclaim::<Water>(&mut rn);
        let driven = rn.edge_kernel(|mut k| {
            let (n, z) = (k.at_junction(&nv), k.zero::<Rate<Water>>());
            let r = k.scale(z, n);
            k.finish(r, rn.every_mode(), class)
        });
        rn.transfer_along(&rec, driven);
        b.add(rn.finish());
        b.compile()
    });
    assert_eq!(rec_res.err(), unsupplied("RN", "reclaim water", rb.id()));

    let mut off_m = AnatomyBuilder::new();
    let off_r = off_m.site::<TissueSite>("root", at()?);
    off_m.region("whole", off_r.id());
    let mut off_sc = Schema::new(off_m.finish()?)?;
    let ew = site::<VesselSegment>("a misspelled vein");
    assert_eq!(
        off_sc.pool::<Sodium>(ew, Lumen).err(),
        Some(AdmissionError::SiteOffTheMap { site: ew })
    );

    let mut sp_m = AnatomyBuilder::new();
    let (sp_r, sp_a) = (
        sp_m.site::<TissueSite>("body", at()?),
        sp_m.site::<VesselSegment>("a", at()?),
    );
    sp_m.contain(sp_r.id(), sp_a.id());
    sp_m.connect(Network::Vascular, sp_a.id(), sp_a.id());
    let mut sp_sc = Schema::new(sp_m.finish()?)?;
    assert_eq!(
        sp_sc.pool::<Norepinephrine>(sp_a.id(), Vesicle).err(),
        Some(AdmissionError::SpaceOfAnotherClass {
            site: sp_a.id(),
            space: Vesicle
        })
    );

    sp_sc.partial_volume(Measure::new(1.0)?)?;
    let no_lm = assemble(sp_sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let (row, rd) = cv.site_field::<Blood, Pressure>("inside", Admissible::finite());
        let z = cv.site_kernel(|mut k| {
            let z = k.zero();
            k.finish(z, cv.every_mode(), class)
        });
        cv.define_at(&row, z);
        let mark = cv.algebraic::<Pressure>("marked", Admissible::finite());
        let held = cv.kernel(|mut k| {
            let (am, own) = (k.at_landmark(Landmark::CarotidSinus, &rd), k.algebraic(&mark));
            let res = k.subtract(am, own);
            k.finish(res, cv.every_mode(), class)
        });
        cv.residual(&mark, held);
        b.add(cv.finish());
        b.compile()
    });
    assert_eq!(no_lm.err(), no_read("CV", "marked"));

    let valve_case = |which: u8| -> Result<CompiledBody, AdmissionError> {
        let mut m = AnatomyBuilder::new();
        let r = m.site::<TissueSite>("body", at()?);
        let (va, vb) = (
            m.site::<VesselSegment>("a", at()?),
            m.site::<VesselSegment>("b", at()?),
        );
        m.contain(r.id(), va.id());
        m.contain(r.id(), vb.id());
        m.connect(Network::Vascular, va.id(), vb.id());
        m.valve(vb.id(), va.id());
        let mut sc = Schema::new(m.finish()?)?;
        sc.partial_volume(Measure::new(1.0)?)?;
        assemble(sc, |mut b| {
            let class = fast()?;
            let (mut cv, ports) = b.cardiovascular()?.parts();
            zero_circ(&mut cv, &ports, class);
            let valves = ports.valves(&mut cv);
            let flow = valves.flow_memory();
            let rate = cv.edge_kernel::<ValveEdge, _, _>(|mut k| {
                let z = k.zero::<Rate<Rate<Water>>>();
                k.finish(z, cv.every_mode(), class)
            });
            cv.memory_rate(&flow, rate);
            match which {
                0 => {
                    let [open, shut] = cv.modes_along(&valves, "valve", ["open", "shut"]);
                    let mark = cv.algebraic::<Dimensionless>("marked", Admissible::finite());
                    for m_set in [open.only(), shut.only()] {
                        let held = cv.kernel(|mut k| {
                            let v = k.algebraic(&mark);
                            k.finish(v, m_set, class)
                        });
                        cv.residual(&mark, held);
                    }
                }
                1 => {
                    let mark = cv.algebraic::<Rate<Water>>("marked", Admissible::finite());
                    let held = cv.kernel(|mut k| {
                        let (v, rd) = (k.algebraic(&mark), k.state(&flow));
                        let gap = k.subtract(v, rd);
                        k.finish(gap, cv.every_mode(), class)
                    });
                    cv.residual(&mark, held);
                }
                _ => {
                    let [on, off] = cv.modes("switch", ["on", "off"]);
                    let zero = cv.parameter::<Dimensionless>(ParameterKey::new("zero"), Admissible::finite());
                    let gap = cv.kernel(|mut k| {
                        let v = k.parameter(&zero);
                        k.finish(v, on.only(), class)
                    });
                    cv.event(Guard::new(gap, Crossing::Rising, on.to(&off)?).resetting(&flow));
                }
            }
            b.add(cv.finish());
            b.compile()
        })
    };
    assert_eq!(
        valve_case(0).err(),
        Some(AdmissionError::Compile(CompileDefect::ModeOfAnotherPlace {
            law: law("CV", "valve")
        }))
    );
    assert_eq!(valve_case(1).err(), no_read("CV", "marked"));
    assert_eq!(valve_case(2).err(), no_read("CV", "switch"));

    let mut bare_j = AnatomyBuilder::new();
    let br = bare_j.site::<TissueSite>("body", at()?);
    let [bh, bb] = ["holding", "bare"].map(|k| bare_j.site::<Junction>(k, at().unwrap()));
    bare_j.contain(br.id(), bh.id());
    bare_j.contain(br.id(), bb.id());
    let mut bj_sc = Schema::new(bare_j.finish()?)?;
    bj_sc.pool::<Norepinephrine>(bh.id(), Vesicle)?;
    bj_sc.pool::<Norepinephrine>(bh.id(), Cleft)?;
    let bj_res = assemble(bj_sc, |mut b| {
        let class = fast()?;
        let (mut ns, ports) = b.nervous()?.parts();
        let rel = ports.release::<Norepinephrine>(&mut ns);
        zero_site(&mut ns, &rel, class);
        let (row, _) = ns.site_field::<Junction, Norepinephrine>("stored", Admissible::finite());
        let val = ns.site_kernel(|mut k| {
            let h = k.at_site(&rel.from_amount::<Norepinephrine>());
            k.finish(h, ns.every_mode(), class)
        });
        ns.define_at(&row, val);
        b.add(ns.finish());
        b.compile()
    });
    assert_eq!(bj_res.err(), no_read("NS", "stored"));

    for on_tract in [true, false] {
        let mut m = AnatomyBuilder::new();
        let v = m.site::<VesselSegment>("vessel", at()?);
        if on_tract {
            m.connect(Network::Urinary, v.id(), v.id());
        }
        m.landmark(Landmark::MaculaDensa, v.id(), v.id());
        let mut sc = Schema::new(m.finish()?)?;
        sc.boundary::<Water>("water", BoundaryDirection::IntoBody, v.id(), Lumen)?;
        let res = assemble(sc, |mut b| {
            let class = fast()?;
            let (mut laws, ports) = b.boundary()?.parts();
            zero_body(&mut laws, &ports.route::<Water>("water")?.route, class);
            b.add(laws.finish());
            let (mut rn, ports) = b.renal()?.parts();
            let lumen = ports.lumen::<Water>();
            let row = rn.algebraic::<Water>("reading", Admissible::finite());
            let res = rn.kernel(|mut k| {
                let (rd, h) = (k.at_landmark(Landmark::MaculaDensa, &lumen), k.algebraic(&row));
                let gap = k.subtract(h, rd);
                k.finish(gap, rn.every_mode(), class)
            });
            rn.residual(&row, res);
            b.add(rn.finish());
            b.compile()
        });
        if on_tract {
            assert!(res.is_ok());
        } else {
            assert_eq!(res.err(), no_read("RN", "reading"));
        }
    }

    let mut dr_m = AnatomyBuilder::new();
    let dr_v = dr_m.site::<VesselSegment>("vessel", at()?);
    let mut dr_sc = Schema::new(dr_m.finish()?)?;
    dr_sc.drain("outlet", dr_v.id(), Space::Lumen)?;
    let dr_body = assemble(dr_sc, |mut b| {
        let class = fast()?;
        let (mut laws, ports) = b.boundary()?.parts();
        let BoundaryRoute { route, drive } = ports.route::<Water>("outlet")?;
        let rate = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&route, rate));
        b.add(laws.finish());
        b.compile()
    })?;
    let mut dr_pkt = ParameterPacket::new();
    dr_pkt.start_rest(&dr_body, |_| 1.0, "s")?;
    let dr_ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"withdrawal")),
        SimTime::from_ns(0),
        BoundaryInput::Water(Delivered {
            boundary: "outlet",
            amount: Measure::new(1.0)?,
            ends: SimTime::from_ns(1_000_000_000),
        }),
    );
    dr_body.initialization(
        dr_body.bind(dr_pkt)?,
        BoundaryPort::new(vec![dr_ev])?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;

    let small_loop = || -> Result<Schema, AdmissionError> {
        let mut m = AnatomyBuilder::new();
        let r = m.site::<TissueSite>("body", at()?);
        let (va, vb) = (
            m.site::<VesselSegment>("a", at()?),
            m.site::<VesselSegment>("b", at()?),
        );
        m.contain(r.id(), va.id());
        m.contain(r.id(), vb.id());
        m.connect(Network::Vascular, va.id(), vb.id());
        m.connect(Network::Vascular, vb.id(), va.id());
        Schema::new(m.finish()?)
    };
    for which in 0..3 {
        let res = assemble(small_loop()?, |mut b| {
            let class = fast()?;
            let (mut cv, ports) = b.cardiovascular()?.parts();
            let route = ports.circulation(&mut cv);
            zero_edge(&mut cv, &route, class);
            match which {
                0 => {
                    let mem = cv.state::<Dimensionless>("memory", Admissible::finite());
                    let pace = cv.site_parameter::<Blood, Rate<Dimensionless>>(
                        ParameterKey::new("pace"),
                        Admissible::positive(),
                    );
                    let rate = cv.site_kernel(|mut k| {
                        let v = k.site_parameter(&pace);
                        k.finish(v, cv.every_mode(), class)
                    });
                    cv.memory_rate(&mem, rate);
                }
                1 => {
                    let [f, s] = cv.modes("switch", ["first", "second"]);
                    let th = cv.edge_parameter::<VascularEdge, Pressure>(
                        ParameterKey::new("threshold"),
                        Admissible::positive(),
                    );
                    let z = cv.edge_kernel(|mut k| {
                        let v = k.edge_parameter(&th);
                        k.finish(v, f.only(), class)
                    });
                    cv.event(Guard::new(z, Crossing::Rising, f.to(&s)?));
                }
                _ => {
                    let [f, s] = cv.modes_along(&route, "switch", ["first", "second"]);
                    let intg = cv.state::<Dimensionless>("integral", Admissible::nonnegative());
                    let st = cv.stream("draw");
                    let rate = cv.kernel(|mut k| {
                        let z = k.zero::<Rate<Dimensionless>>();
                        k.finish(z, cv.every_mode(), class)
                    });
                    cv.memory_rate(&intg, rate);
                    cv.hazard(HazardGuard::new(&intg, &st, f.to(&s)?));
                }
            }
            b.add(cv.finish());
            b.compile()
        });
        let expected = match which {
            0 => no_read("CV", "memory"),
            1 => no_read("CV", "switch"),
            _ => Some(AdmissionError::Compile(CompileDefect::ModeOfAnotherPlace {
                law: law("CV", "switch"),
            })),
        };
        assert_eq!(res.err(), expected);
    }

    let mut md_m = AnatomyBuilder::new();
    let (mdr, mdj) = (
        md_m.site::<TissueSite>("body", at()?),
        md_m.site::<Junction>("junction", at()?),
    );
    md_m.contain(mdr.id(), mdj.id());
    md_m.landmark(Landmark::MaculaDensa, mdj.id(), mdj.id());
    let md_res = assemble(Schema::new(md_m.finish()?)?, |mut b| {
        let class = fast()?;
        let (mut rn, ports) = b.renal()?.parts();
        let blood = ports.blood_pressure();
        let row = rn.algebraic::<Pressure>("reading", Admissible::finite());
        let res = rn.kernel(|mut k| {
            let (rd, h) = (k.at_landmark(Landmark::MaculaDensa, &blood), k.algebraic(&row));
            let gap = k.subtract(h, rd);
            k.finish(gap, rn.every_mode(), class)
        });
        rn.residual(&row, res);
        b.add(rn.finish());
        b.compile()
    });
    assert_eq!(md_res.err(), no_read("RN", "reading"));

    let mut sum_m = AnatomyBuilder::new();
    sum_m.site::<TissueSite>("body", at()?);
    let sum_body = assemble(Schema::new(sum_m.finish()?)?, |mut b| {
        let class = fast()?;
        let (mut cv, _) = b.cardiovascular()?.parts();
        let r1 = cv.algebraic::<Dimensionless>("total", Admissible::finite());
        let o1 = cv.kernel(|mut k| {
            let v = k.algebraic(&r1);
            k.finish(v, cv.every_mode(), class)
        });
        let e1 = cv.site_kernel::<TissueSite, _, _>(|mut k| {
            let z = k.zero();
            k.finish(z, cv.every_mode(), class)
        });
        cv.sum_at(&r1, o1, e1);
        b.add(cv.finish());
        let (mut ns, _) = b.nervous()?.parts();
        let r2 = ns.algebraic::<Dimensionless>("total", Admissible::finite());
        let o2 = ns.kernel(|mut k| {
            let v = k.algebraic(&r2);
            k.finish(v, ns.every_mode(), class)
        });
        let e2 = ns.site_kernel::<TissueSite, _, _>(|mut k| {
            let z = k.zero();
            k.finish(z, ns.every_mode(), class)
        });
        ns.sum_at(&r2, o2, e2);
        b.add(ns.finish());
        b.compile()
    })?;
    assert_eq!(sum_body.rows().len(), 2);

    let mut fl_m = AnatomyBuilder::new();
    let fl_r = fl_m.site::<TissueSite>("body", at()?);
    let fl_a = fl_m.site::<VesselSegment>("a", at()?);
    fl_m.contain(fl_r.id(), fl_a.id());
    fl_m.connect(Network::Vascular, fl_a.id(), fl_a.id());
    let mut fl_sc = Schema::new(fl_m.finish()?)?;
    fl_sc.partial_volume(Measure::new(1.0)?)?;
    fl_sc.pool::<Energy>(fl_r.id(), Space::Elastic)?;
    let fl_res = assemble(fl_sc, |mut b| {
        let class = fast()?;
        let (mut cv, ports) = b.cardiovascular()?.parts();
        zero_circ(&mut cv, &ports, class);
        let fallen = ports.gravity_work(&mut cv);
        let head = cv.parameter::<Pressure>(ParameterKey::new("cv.head"), Admissible::finite());
        let pwr = cv.edge_kernel(|mut k| {
            let (h, fl) = (k.parameter(&head), k.edge_flow());
            let mv = k.volume_flow(fl);
            let pr = k.multiply(h, mv);
            let p = k.as_dimension(pr);
            k.finish(p, cv.every_mode(), class)
        });
        cv.transfer_along(&fallen, pwr);
        b.add(cv.finish());
        b.compile()
    });
    assert_eq!(fl_res.err(), no_read("CV", "gravity work"));
    Ok(())
}
