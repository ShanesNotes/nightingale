//! What a wrong map does to a law that names no site: each read resolves at compile or is refused by name, because a
//! read that came back as nothing would pass every count and lose a feedback loop.

use ng_contract::*;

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

fn wall_law(nerve: Nerve, spelling: Spelling) -> Result<CompiledBody, AdmissionError> {
    read_in(Reader::Site, nerve, spelling)
}

fn read_in(reader: Reader, nerve: Nerve, spelling: Spelling) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<VesselSegment>("a", at()?);
    let b = map.site::<VesselSegment>("b", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    for site in [a.id(), b.id(), junction.id()] {
        map.contain(root.id(), site);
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
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    if nerve != Nerve::NoReceptor {
        schema.carry::<Norepinephrine, Junction>(Space::Cleft);
        schema.carry::<Norepinephrine, Junction>(Space::Bound);
    }
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let alpha = ports.effect::<Norepinephrine>();
        let flow = cv.edge_kernel(|mut k| {
            let rate = if reader == Reader::Edge {
                let effect = felt(&mut k, &alpha, spelling);
                let zero = k.zero::<Rate<Water>>();
                k.scale(zero, effect)
            } else {
                k.zero()
            };
            k.finish(rate, cv.every_mode(), class)
        });
        cv.transfer_along(&route, flow);
        match reader {
            Reader::Site => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let value = cv.site_kernel(|mut k| {
                    let effect = felt(&mut k, &alpha, spelling);
                    k.finish(effect, cv.every_mode(), class)
                });
                cv.define_at(&row, value);
            }
            Reader::Edge => {}
            Reader::Sum => {
                let total = cv.algebraic::<Dimensionless>("total", Admissible::finite());
                let own = cv.kernel(|mut k| {
                    let value = k.algebraic(&total);
                    k.finish(value, cv.every_mode(), class)
                });
                let each = cv.site_kernel::<Blood, _, _>(|mut k| {
                    let effect = felt(&mut k, &alpha, spelling);
                    k.finish(effect, cv.every_mode(), class)
                });
                cv.sum_at(&total, own, each);
            }
            Reader::Guard => {
                let [on, off] = cv.modes_along(&route, "switch", ["on", "off"]);
                let gap = cv.edge_kernel::<VascularEdge, _, _>(|mut k| {
                    let effect = felt(&mut k, &alpha, spelling);
                    k.finish(effect, on.only(), class)
                });
                cv.event(Guard::new(gap, Crossing::Rising, on.to(&off)?));
            }
            Reader::OverItself => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let value = cv.site_kernel(|mut k| {
                    let (over, under) = (felt(&mut k, &alpha, spelling), k.at_junction(&alpha));
                    let ratio = k.divide(over, under);
                    let one = k.as_dimension(ratio);
                    k.finish(one, cv.every_mode(), class)
                });
                cv.define_at(&row, value);
            }
            Reader::Twice => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let value = cv.site_kernel(|mut k| {
                    let (first, second) = (felt(&mut k, &alpha, spelling), k.at_junction(&alpha));
                    let both = k.add(first, second);
                    k.finish(both, cv.every_mode(), class)
                });
                cv.define_at(&row, value);
            }
            Reader::Discarded => {
                let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
                let value = cv.site_kernel(|mut k| {
                    felt(&mut k, &alpha, spelling);
                    let zero = k.zero();
                    k.finish(zero, cv.every_mode(), class)
                });
                cv.define_at(&row, value);
            }
            Reader::Whole => {
                let mark = cv.algebraic::<Dimensionless>("marked", Admissible::finite());
                let held = cv.kernel(|mut k| {
                    let effect = felt(&mut k, &alpha, spelling);
                    let own = k.algebraic(&mark);
                    let gap = k.subtract(own, effect);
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
                let zero = k.zero::<Rate<Norepinephrine>>();
                k.finish(zero, laws.every_mode(), class)
            });
            laws.transfer_at(&binding, none);
            let output = ports.effect::<Junction, Norepinephrine>(&mut laws);
            let share = laws.site_parameter::<Junction, Dimensionless>(
                ParameterKey::new("re.share"),
                Admissible::finite(),
            );
            let effect = laws.site_kernel(|mut k| {
                let value = k.site_parameter(&share);
                k.finish(value, laws.every_mode(), class)
            });
            laws.define_at(&output, effect);
            body.add(laws.finish());
        }
        body.compile()
    })
}

#[test]
fn a_site_a_law_reads_a_junction_at_must_be_supplied_or_stated_bare() -> Result<(), AdmissionError> {
    assert!(wall_law(Nerve::Supplied, Spelling::Plain).is_ok());
    assert!(wall_law(Nerve::Supplied, Spelling::Accepting).is_ok());
    assert!(wall_law(Nerve::Stated, Spelling::Accepting).is_ok());
    let site = AnatomyBuilder::new().site::<VesselSegment>("b", at()?).id();
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    for spelling in [Spelling::Plain, Spelling::Accepting] {
        assert_eq!(
            wall_law(Nerve::Lost, spelling).err(),
            Some(AdmissionError::Compile(CompileDefect::NoSupply { law, site }))
        );
    }
    Ok(())
}

#[test]
fn a_read_a_law_discards_is_refused_as_one_it_keeps() {
    let nerves = [
        Nerve::Supplied,
        Nerve::Stated,
        Nerve::Lost,
        Nerve::NoReceptor,
        Nerve::Bare,
    ];
    for nerve in nerves {
        for spelling in [Spelling::Plain, Spelling::Accepting] {
            assert_eq!(
                read_in(Reader::Discarded, nerve, spelling).err(),
                read_in(Reader::Site, nerve, spelling).err(),
            );
        }
    }
}

fn an_effect_written_in<U: Dimension>() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let other = map.site::<VesselSegment>("other", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    for site in [vessel.id(), other.id(), junction.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), other.id());
    map.connect(Network::Vascular, other.id(), vessel.id());
    map.supply(&junction, &[vessel.id(), other.id()]);
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Lumen, "a bench of fields alone");
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut receptor, _) = body.receptor()?.parts();
        let (output, _) = receptor.site_field::<Junction, U>("effect norepinephrine", Admissible::finite());
        let value = receptor.site_kernel(|mut k| {
            let zero = k.zero::<U>();
            k.finish(zero, receptor.every_mode(), class)
        });
        receptor.define_at(&output, value);
        body.add(receptor.finish());
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let (output, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
        let alpha = ports.effect::<Norepinephrine>();
        let value = cv.site_kernel(|mut k| {
            let value = k.at_junction(&alpha);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&output, value);
        body.add(cv.finish());
        body.compile()
    })
}

#[test]
fn a_field_read_in_another_dimension_than_its_own_is_refused_by_name() -> Result<(), AdmissionError> {
    an_effect_written_in::<Dimensionless>()?;
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    let field = LawName {
        owner: "Receptor",
        local: "effect norepinephrine",
    };
    assert_eq!(
        an_effect_written_in::<Pressure>().err(),
        Some(AdmissionError::Compile(CompileDefect::FieldDimension {
            law,
            field
        }))
    );
    Ok(())
}

#[test]
fn a_junction_with_no_such_receptor_is_refused_not_read_as_nothing() -> Result<(), AdmissionError> {
    let junction = AnatomyBuilder::new().site::<Junction>("junction", at()?).id();
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    for spelling in [Spelling::Plain, Spelling::Accepting] {
        assert_eq!(
            wall_law(Nerve::NoReceptor, spelling).err(),
            Some(AdmissionError::Compile(CompileDefect::NoReceptor {
                law,
                junction
            }))
        );
    }
    Ok(())
}

#[test]
fn a_plain_read_of_a_nerve_no_site_has_is_refused_wherever_the_law_stands() -> Result<(), AdmissionError> {
    let site = AnatomyBuilder::new().site::<VesselSegment>("b", at()?).id();
    for (reader, local) in [
        (Reader::Site, "felt"),
        (Reader::Edge, "circulation"),
        (Reader::Sum, "total"),
        (Reader::Guard, "switch"),
    ] {
        let law = LawName { owner: "CV", local };
        assert_eq!(
            read_in(reader, Nerve::Stated, Spelling::Plain).err(),
            Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
                law,
                site
            }))
        );
        assert!(read_in(reader, Nerve::Stated, Spelling::Accepting).is_ok());
    }
    Ok(())
}

#[test]
fn a_whole_body_law_has_no_site_for_either_read() {
    let law = LawName {
        owner: "CV",
        local: "marked",
    };
    for spelling in [Spelling::Plain, Spelling::Accepting] {
        assert_eq!(
            read_in(Reader::Whole, Nerve::Supplied, spelling).err(),
            Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
        );
    }
}

fn felt_residuals<const N: usize>(
    body: &CompiledBody,
    share: Binding,
    sites: [SiteId; N],
) -> Result<[f64; N], InitializationFailure> {
    let mut packet = ParameterPacket::new();
    let value = Measure::<Dimensionless>::new(0.25)?;
    packet.synthetic(ParameterKey::new("re.share"), share, value, "synthetic")?;
    let start = |row| match row {
        RowKind::Algebraic(Slot { law, .. }) if law.owner == "Receptor" => 0.25,
        _ => 0.0,
    };
    packet.start_rest(body, start, "synthetic")?;
    let port = BoundaryPort::new(Vec::new())?;
    let request = InitializationRequest::at(SimTime::from_ns(0));
    let system = body.initialization(body.bind(packet)?, port, request)?;
    let residuals = system.evaluate(&system.workspace())?;
    Ok(sites.map(|site| {
        let law = LawName {
            owner: "CV",
            local: "felt",
        };
        let row = RowKind::Algebraic(Slot {
            law,
            at: Context::Site(site),
        });
        let found = (body.rows().iter()).find(|known| known.kind() == row);
        residuals[found.expect("a row at each blood site").id().index()]
    }))
}

#[test]
fn an_accepting_read_is_its_junctions_entry_or_zero() -> Result<(), InitializationFailure> {
    let body = wall_law(Nerve::Stated, Spelling::Accepting)?;
    let junction = AnatomyBuilder::new().site::<Junction>("junction", at()?).id();
    let vessel = |key| Ok::<_, AdmissionError>(AnatomyBuilder::new().site::<VesselSegment>(key, at()?).id());
    let residuals = felt_residuals(&body, Binding::Site(junction), [vessel("a")?, vessel("b")?])?;
    assert_eq!(residuals, [-0.25, 0.0]);
    Ok(())
}

fn a_read_beside_a_row(spelling: Spelling) -> Result<(CompiledBody, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    map.contain(root.id(), vessel.id());
    map.contain(root.id(), bed.id());
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    map.unsupplied(&[vessel.id(), bed.id()]);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    schema.leave_out(Space::Cells, "a bench with no tissue");
    schema.carry::<Vasopressin, Blood>(Space::Plasma);
    schema.carry::<Vasopressin, Blood>(Space::Lumen);
    schema.pool::<Vasopressin>(bed.id(), Space::Bound)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let port = ports.effect::<Vasopressin>();
        let (row, _) = cv.site_field::<Blood, Dimensionless>("felt", Admissible::finite());
        let value = cv.site_kernel(|mut k| {
            let effect = felt(&mut k, &port, spelling);
            k.finish(effect, cv.every_mode(), class)
        });
        cv.define_at(&row, value);
        body.add(cv.finish());
        let (mut laws, ports) = body.receptor()?.parts();
        let binding = ports.binding::<Blood, Vasopressin>(&mut laws);
        let none = laws.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Vasopressin>>();
            k.finish(zero, laws.every_mode(), class)
        });
        laws.transfer_at(&binding, none);
        let output = ports.effect::<Blood, Vasopressin>(&mut laws);
        let share =
            laws.site_parameter::<Blood, Dimensionless>(ParameterKey::new("re.share"), Admissible::finite());
        let effect = laws.site_kernel(|mut k| {
            let value = k.site_parameter(&share);
            k.finish(value, laws.every_mode(), class)
        });
        laws.define_at(&output, effect);
        body.add(laws.finish());
        body.compile()
    })?;
    Ok((body, bed.id()))
}

#[test]
fn a_row_of_that_name_at_the_reads_own_site_is_no_junctions_entry() -> Result<(), InitializationFailure> {
    let site = AnatomyBuilder::new().site::<CapillaryBed>("bed", at()?).id();
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    assert_eq!(
        a_read_beside_a_row(Spelling::Plain).err(),
        Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
            law,
            site
        }))
    );
    let (body, bed) = a_read_beside_a_row(Spelling::Accepting)?;
    assert_eq!(felt_residuals(&body, Binding::Site(bed), [bed])?, [0.0]);
    Ok(())
}

fn a_junction_reading_itself<U: Dimension, F>(read: F) -> Result<CompiledBody, AdmissionError>
where
    F: for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Nervous, Junction>,
        &ReadPort<'b, Nervous, PerSite<Junction, Dimensionless>>,
        &ReadPort<'b, Nervous, PerSite<Junction, Norepinephrine>>,
    ) -> Expr<'b, 'k, Nervous, U>,
{
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    map.contain(root.id(), junction.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Norepinephrine>(junction.id(), Space::Vesicle)?;
    schema.pool::<Norepinephrine>(junction.id(), Space::Cleft)?;
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut ns, ports) = body.nervous()?.parts();
        let release = ports.release::<Norepinephrine>(&mut ns);
        let still = ns.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Norepinephrine>>();
            k.finish(zero, ns.every_mode(), class)
        });
        ns.transfer_at(&release, still);
        let (own, entry) = ns.site_field::<Junction, Dimensionless>("own", Admissible::finite());
        let quiet = ns.site_kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, ns.every_mode(), class)
        });
        ns.define_at(&own, quiet);
        let (copy, _) = ns.site_field::<Junction, U>("copy", Admissible::finite());
        let held = release.from_amount::<Norepinephrine>();
        let value = ns.site_kernel(|mut k| {
            let value = read(&mut k, &entry, &held);
            k.finish(value, ns.every_mode(), class)
        });
        ns.define_at(&copy, value);
        body.add(ns.finish());
        body.compile()
    })
}

#[test]
fn a_junction_reads_its_own_entry_with_at_site_not_at_junction() -> Result<(), AdmissionError> {
    assert!(a_junction_reading_itself(|k, entry, _| k.at_site(entry)).is_ok());
    let site = AnatomyBuilder::new().site::<Junction>("junction", at()?).id();
    let law = LawName {
        owner: "NS",
        local: "copy",
    };
    assert_eq!(
        a_junction_reading_itself(|k, entry, _| k.at_junction(entry)).err(),
        Some(AdmissionError::Compile(CompileDefect::NoSupply { law, site }))
    );
    Ok(())
}

#[test]
fn a_junction_read_of_a_routes_amount_is_refused_by_name() {
    assert!(a_junction_reading_itself(|k, _, held| k.at_site(held)).is_ok());
    let law = LawName {
        owner: "NS",
        local: "copy",
    };
    assert_eq!(
        a_junction_reading_itself(|k, _, held| k.at_junction(held)).err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
}

/// A spelling is a statement the compiler checks and nothing a run does, so it must not reach a run's identity or the
/// order guards fire in, which follows their sealed bytes.
#[test]
fn both_spellings_of_a_supplied_read_are_one_model() -> Result<(), AdmissionError> {
    for reader in [Reader::Site, Reader::Edge, Reader::Sum, Reader::Guard] {
        let plain = read_in(reader, Nerve::Supplied, Spelling::Plain)?;
        let accepting = read_in(reader, Nerve::Supplied, Spelling::Accepting)?;
        assert_eq!(plain.model_hash(), accepting.model_hash());
        assert_eq!(plain.programs(), accepting.programs());
    }
    Ok(())
}

#[test]
fn a_spelling_cannot_hide_an_entry_over_itself() -> Result<(), AdmissionError> {
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    for spelling in [Spelling::Plain, Spelling::Accepting] {
        let body = read_in(Reader::OverItself, Nerve::Supplied, spelling)?;
        assert_eq!(
            body.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
            Some(AdmissionError::UnbackedConstant { law })
        );
    }
    Ok(())
}

#[test]
fn a_read_that_accepts_no_nerve_says_nothing_of_the_read_beside_it() -> Result<(), AdmissionError> {
    let site = AnatomyBuilder::new().site::<VesselSegment>("a", at()?).id();
    let law = LawName {
        owner: "CV",
        local: "felt",
    };
    assert_eq!(
        read_in(Reader::Twice, Nerve::Bare, Spelling::Accepting).err(),
        Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
            law,
            site
        }))
    );
    Ok(())
}

#[test]
fn a_site_supplied_and_stated_bare_is_refused() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<VesselSegment>("a", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    map.contain(root.id(), a.id());
    map.contain(root.id(), junction.id());
    map.connect(Network::Vascular, a.id(), a.id());
    map.supply(&junction, &[a.id()]);
    map.unsupplied(&[a.id()]);
    assert_eq!(
        map.finish().err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::SuppliedTwice {
            site: "a"
        }))
    );
    Ok(())
}

#[test]
fn a_network_edge_of_the_wrong_classes_and_a_landmark_placed_twice_are_refused() -> Result<(), AdmissionError>
{
    let build = |twice: bool| -> Result<Result<Anatomy, AdmissionError>, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at()?);
        let (a, b) = (
            map.site::<VesselSegment>("a", at()?),
            map.site::<VesselSegment>("b", at()?),
        );
        map.contain(root.id(), a.id());
        map.contain(root.id(), b.id());
        map.connect(Network::Vascular, a.id(), b.id());
        map.connect(Network::Vascular, b.id(), a.id());
        if twice {
            map.landmark(Landmark::CarotidSinus, a.id(), a.id());
            map.landmark(Landmark::CarotidSinus, b.id(), b.id());
        } else {
            map.connect(Network::Lymph, a.id(), b.id());
        }
        Ok(map.finish())
    };
    assert_eq!(
        build(false)?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork { site: "a" }))
    );
    assert_eq!(
        build(true)?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::LandmarkTwice {
            site: "a"
        }))
    );
    Ok(())
}

struct GasAndGut {
    map: AnatomyBuilder,
    airway: SiteId,
    vessel: SiteId,
    bed: SiteId,
}

fn gas_and_gut() -> Result<GasAndGut, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let airway = map.site::<TissueSite>("airway", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    for site in [airway.id(), vessel.id(), bed.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    Ok(GasAndGut {
        map,
        airway: airway.id(),
        vessel: vessel.id(),
        bed: bed.id(),
    })
}

fn joined(
    network: Network,
    ends: fn(&GasAndGut) -> (SiteId, SiteId),
) -> Result<Result<Anatomy, AdmissionError>, AdmissionError> {
    let mut sites = gas_and_gut()?;
    let (from, to) = ends(&sites);
    sites.map.connect(network, from, to);
    Ok(sites.map.finish())
}

#[test]
fn an_airway_edge_out_of_a_vessel_segment_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Airway, |sites| (sites.airway, sites.bed))?.is_ok());
    assert_eq!(
        joined(Network::Airway, |sites| (sites.vessel, sites.bed))?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork {
            site: "vessel"
        }))
    );
    Ok(())
}

#[test]
fn a_gut_edge_into_a_tissue_site_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Gut, |sites| (sites.vessel, sites.bed))?.is_ok());
    assert_eq!(
        joined(Network::Gut, |sites| (sites.vessel, sites.airway))?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork {
            site: "vessel"
        }))
    );
    Ok(())
}

#[test]
fn an_airway_edge_into_a_vessel_segment_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Airway, |sites| (sites.airway, sites.bed))?.is_ok());
    assert_eq!(
        joined(Network::Airway, |sites| (sites.airway, sites.vessel))?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork {
            site: "airway"
        }))
    );
    Ok(())
}

#[test]
fn a_gut_edge_out_of_a_bed_is_refused() -> Result<(), AdmissionError> {
    assert!(joined(Network::Gut, |sites| (sites.vessel, sites.bed))?.is_ok());
    assert_eq!(
        joined(Network::Gut, |sites| (sites.bed, sites.vessel))?.err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork {
            site: "bed"
        }))
    );
    Ok(())
}

/// A tissue has no lumen, so a route from one would lose its flow with nothing said.
#[test]
fn a_urinary_edge_out_of_a_site_with_no_lumen_is_refused() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let tract = map.site::<VesselSegment>("tract", at()?);
    map.contain(root.id(), tract.id());
    map.connect(Network::Urinary, root.id(), tract.id());
    assert_eq!(
        map.finish().err(),
        Some(AdmissionError::Anatomy(AnatomyDefect::WrongNetwork {
            site: "body"
        }))
    );
    Ok(())
}

#[test]
fn water_in_an_energy_store_is_refused_so_no_route_turns_it_to_energy() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    map.region("whole", root.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Water>(root.id(), Space::Elastic)?;
    schema.pool::<Energy>(root.id(), Space::Thermal)?;
    let compiled = assemble(schema, |mut body| {
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.dissipation(&mut cv);
        let power = cv.parameter::<Rate<Energy>>(ParameterKey::new("power"), Admissible::positive());
        let class = RateClass::new(RateBand::Wave, 1_000_000_000)?;
        let law = cv.kernel(|mut k| {
            let value = k.parameter(&power);
            k.finish(value, cv.every_mode(), class)
        });
        cv.transfer(Transfer::new(&route, law));
        body.add(cv.finish());
        body.compile()
    });
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::OutOfPlace {
            site: root.id(),
            space: Space::Elastic,
            species: Species::Water,
        }))
    );
    Ok(())
}

fn water_only_tubule(self_read: Option<bool>) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let tubule = map.site::<VesselSegment>("tubule", at()?);
    let duct = map.site::<VesselSegment>("duct", at()?);
    for site in [vessel.id(), bed.id(), tubule.id(), duct.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    map.connect(Network::Urinary, bed.id(), tubule.id());
    map.connect(Network::Urinary, tubule.id(), duct.id());
    map.connect(Network::Reclaim, duct.id(), bed.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Interstitium, "a bench of water alone");
    schema.leave_out(Space::Cells, "a bench of water alone");
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut rn, ports) = body.renal()?.parts();
        let tubular = ports.tubular(&mut rn);
        let still = rn.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.transfer_along(&tubular, still);
        if let Some(discard) = self_read {
            let slot = rn.latched::<Rate<Water>>("filtration", Admissible::finite());
            let [off, on] = rn.modes_along(&tubular, "switch", ["off", "on"]);
            let gap = rn.edge_kernel::<TubuleEdge, _, _>(|mut k| {
                let zero = k.zero::<Dimensionless>();
                k.finish(zero, off.only(), class)
            });
            let read = rn.edge_kernel::<TubuleEdge, _, _>(|mut k| {
                let inflow = k.inflow();
                let value = if discard { k.zero() } else { inflow };
                k.finish(value, off.only(), class)
            });
            rn.event(Guard::new(gap, Crossing::Rising, off.to(&on)?).latching(&slot, read));
            body.add(rn.finish());
            return body.compile();
        }
        let filter = ports.filtration(&mut rn);
        let still = rn.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.transfer_along(&filter, still);
        let reclaim = ports.reclaim::<Water>(&mut rn);
        let incoming = rn.edge_kernel(|mut k| {
            let value = k.inflow();
            k.finish(value, rn.every_mode(), class)
        });
        rn.transfer_along(&reclaim, incoming);
        body.add(rn.finish());
        body.compile()
    })
}

#[test]
fn tubular_inflow_without_a_flow_row_is_refused_by_name() {
    let name = |local| LawName {
        owner: Renal::CARD,
        local,
    };
    let missing = CompileDefect::NoSuchRead {
        law: name("reclaim water"),
    };
    assert_eq!(water_only_tubule(None).err(), Some(missing.into()));
    let slot = name("filtration").into();
    for discard in [true, false] {
        let refused = water_only_tubule(Some(discard)).err();
        assert_eq!(refused, Some(CompileDefect::SelfReadingLatch { slot }.into()));
    }
}

#[test]
fn a_reclaim_law_that_reads_a_nerve_at_a_bed_no_nerve_reaches_is_refused_by_name()
-> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let filter = map.site::<CapillaryBed>("filter", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let tubule = map.site::<VesselSegment>("tubule", at()?);
    let duct = map.site::<VesselSegment>("duct", at()?);
    let renal = map.site::<Junction>("renal", at()?);
    for site in [
        vessel.id(),
        filter.id(),
        bed.id(),
        tubule.id(),
        duct.id(),
        renal.id(),
    ] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), filter.id());
    map.connect(Network::Vascular, filter.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    map.connect(Network::Urinary, filter.id(), tubule.id());
    map.connect(Network::Urinary, tubule.id(), duct.id());
    map.connect(Network::Reclaim, duct.id(), bed.id());
    map.supply(&renal, &[filter.id()]);
    map.unsupplied(&[bed.id()]);
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Interstitium, "a bench of water alone");
    schema.leave_out(Space::Cells, "a bench of water alone");
    let compiled = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut rn, ports) = body.renal()?.parts();
        let filtered = ports.filtration(&mut rn);
        let still = rn.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.transfer_along(&filtered, still);
        let tubular = ports.tubular(&mut rn);
        let still = rn.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.transfer_along(&tubular, still);
        let (drive, nerve) = rn.site_field::<Junction, Dimensionless>("drive", Admissible::finite());
        let quiet = rn.site_kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.define_at(&drive, quiet);
        let reclaim = ports.reclaim::<Water>(&mut rn);
        let driven = rn.edge_kernel(|mut k| {
            let nerve = k.at_junction(&nerve);
            let zero = k.zero::<Rate<Water>>();
            let rate = k.scale(zero, nerve);
            k.finish(rate, rn.every_mode(), class)
        });
        rn.transfer_along(&reclaim, driven);
        body.add(rn.finish());
        body.compile()
    });
    let law = LawName {
        owner: "RN",
        local: "reclaim water",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::UnsuppliedRead {
            law,
            site: bed.id()
        }))
    );
    Ok(())
}

#[test]
fn a_pool_at_a_site_the_map_does_not_hold_is_refused() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("root", at()?);
    map.region("whole", root.id());
    let mut schema = Schema::new(map.finish()?)?;
    let elsewhere = AnatomyBuilder::new()
        .site::<VesselSegment>("a misspelled vein", at()?)
        .id();
    assert_eq!(
        schema.pool::<Sodium>(elsewhere, Space::Lumen).err(),
        Some(AdmissionError::SiteOffTheMap { site: elsewhere })
    );
    Ok(())
}

#[test]
fn a_pool_in_a_space_its_site_has_not_is_refused() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<VesselSegment>("a", at()?);
    map.contain(root.id(), a.id());
    map.connect(Network::Vascular, a.id(), a.id());
    let mut schema = Schema::new(map.finish()?)?;
    assert_eq!(
        schema.pool::<Norepinephrine>(a.id(), Space::Vesicle).err(),
        Some(AdmissionError::SpaceOfAnotherClass {
            site: a.id(),
            space: Space::Vesicle
        })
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
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.leave_out(Space::Cells, "no cell-water law in this bench");
    schema.carry::<Albumin, Blood>(Space::Plasma);
    schema.carry::<Albumin, Blood>(Space::Lumen);
    if tissue_holds {
        schema.carry::<Albumin, CapillaryBed>(Space::Interstitium);
    }
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut fl, ports) = body.fluids()?.parts();
        let route = ports.starling(&mut fl);
        if kept_back {
            route.keeps_back::<Albumin>(&mut fl);
        }
        let none = fl.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, fl.every_mode(), class)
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
            species: Species::Albumin
        }))
    );
    let kept = cargo(false, true).expect("a stated wall");
    let crossing = |body: &CompiledBody| {
        (body.columns().iter())
            .filter(|column| column.origin().local == "starling")
            .count()
    };
    assert_eq!(
        crossing(&kept),
        1,
        "water alone crosses a wall that keeps albumin back"
    );
    assert_eq!(crossing(&cargo(true, false).expect("both ends hold it")), 2);
}

#[test]
fn a_landmark_the_map_does_not_place_is_refused_by_the_law_that_reads_it() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<VesselSegment>("a", at()?);
    map.contain(root.id(), a.id());
    map.connect(Network::Vascular, a.id(), a.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    let compiled = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let (row, read) = cv.site_field::<Blood, Pressure>("inside", Admissible::finite());
        let zero = cv.site_kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.define_at(&row, zero);
        let mark = cv.algebraic::<Pressure>("marked", Admissible::finite());
        let held = cv.kernel(|mut k| {
            let at_mark = k.at_landmark(Landmark::CarotidSinus, &read);
            let own = k.algebraic(&mark);
            let residual = k.subtract(at_mark, own);
            k.finish(residual, cv.every_mode(), class)
        });
        cv.residual(&mark, held);
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "marked",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn a_kernel_that_holds_by_a_valves_mode_at_a_body_row_is_refused() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    map.valve(b.id(), a.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    let compiled = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let valves = ports.valves(&mut cv);
        let flow = valves.flow_memory();
        let [open, shut] = cv.modes_along(&valves, "valve", ["open", "shut"]);
        let rate = cv.edge_kernel::<ValveEdge, _, _>(|mut k| {
            let zero = k.zero::<Rate<Rate<Water>>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.memory_rate(&flow, rate);
        let mark = cv.algebraic::<Dimensionless>("marked", Admissible::finite());
        let held = cv.kernel(|mut k| {
            let value = k.algebraic(&mark);
            k.finish(value, open.only(), class)
        });
        cv.residual(&mark, held);
        let other = cv.kernel(|mut k| {
            let value = k.algebraic(&mark);
            k.finish(value, shut.only(), class)
        });
        cv.residual(&mark, other);
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "valve",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::ModeOfAnotherPlace { law }))
    );
    Ok(())
}

fn with_a_valve<F>(extra: F) -> Result<CompiledBody, AdmissionError>
where
    F: for<'b> FnOnce(
        &mut FragmentBuilder<'b, Cardiovascular>,
        &StateSlot<'b, Cardiovascular, Rate<Water>>,
    ) -> Result<(), AdmissionError>,
{
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    map.valve(b.id(), a.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let valves = ports.valves(&mut cv);
        let flow = valves.flow_memory();
        let rate = cv.edge_kernel::<ValveEdge, _, _>(|mut k| {
            let zero = k.zero::<Rate<Rate<Water>>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.memory_rate(&flow, rate);
        extra(&mut cv, &flow)?;
        body.add(cv.finish());
        body.compile()
    })
}

#[test]
fn a_body_law_that_reads_an_edges_memory_is_refused_by_name() -> Result<(), AdmissionError> {
    let compiled = with_a_valve(|cv, flow| {
        let class = fast()?;
        let mark = cv.algebraic::<Rate<Water>>("marked", Admissible::finite());
        let held = cv.kernel(|mut k| {
            let (value, read) = (k.algebraic(&mark), k.state(flow));
            let gap = k.subtract(value, read);
            k.finish(gap, cv.every_mode(), class)
        });
        cv.residual(&mark, held);
        Ok(())
    });
    let law = LawName {
        owner: "CV",
        local: "marked",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn a_body_guard_that_resets_an_edges_memory_is_refused_by_name() -> Result<(), AdmissionError> {
    let compiled = with_a_valve(|cv, flow| {
        let class = fast()?;
        let [on, off] = cv.modes("switch", ["on", "off"]);
        let zero = cv.parameter::<Dimensionless>(ParameterKey::new("zero"), Admissible::finite());
        let gap = cv.kernel(|mut k| {
            let value = k.parameter(&zero);
            k.finish(value, on.only(), class)
        });
        cv.event(Guard::new(gap, Crossing::Rising, on.to(&off)?).resetting(flow));
        Ok(())
    });
    let law = LawName {
        owner: "CV",
        local: "switch",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn a_read_of_a_route_that_does_not_reach_a_site_is_refused_by_name() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let holding = map.site::<Junction>("holding", at()?);
    let bare = map.site::<Junction>("bare", at()?);
    map.contain(root.id(), holding.id());
    map.contain(root.id(), bare.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Norepinephrine>(holding.id(), Space::Vesicle)?;
    schema.pool::<Norepinephrine>(holding.id(), Space::Cleft)?;
    let compiled = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut ns, ports) = body.nervous()?.parts();
        let release = ports.release::<Norepinephrine>(&mut ns);
        let still = ns.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Norepinephrine>>();
            k.finish(zero, ns.every_mode(), class)
        });
        ns.transfer_at(&release, still);
        let (row, _) = ns.site_field::<Junction, Norepinephrine>("stored", Admissible::finite());
        let value = ns.site_kernel(|mut k| {
            let held = k.at_site(&release.from_amount::<Norepinephrine>());
            k.finish(held, ns.every_mode(), class)
        });
        ns.define_at(&row, value);
        body.add(ns.finish());
        body.compile()
    });
    let law = LawName {
        owner: "NS",
        local: "stored",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

/// A binding declared for junctions must not run at a bed that happens to hold its species free and bound: a
/// cleft's law on plasma would pass every orphan check.
#[test]
fn a_binding_stands_only_on_its_own_set_of_sites() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let bed = map.site::<CapillaryBed>("bed", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    for site in [vessel.id(), bed.id(), junction.id()] {
        map.contain(root.id(), site);
    }
    map.connect(Network::Vascular, vessel.id(), bed.id());
    map.connect(Network::Vascular, bed.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Cells, "a bench with no tissue");
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    for (site, space) in [(bed.id(), Space::Plasma), (junction.id(), Space::Cleft)] {
        schema.pool::<Norepinephrine>(site, space)?;
        schema.pool::<Norepinephrine>(site, Space::Bound)?;
    }
    let into = BoundaryDirection::IntoBody;
    schema.boundary::<Water>("blood", into, bed.id(), Space::Plasma)?;
    schema.boundary::<Water>("lumen", into, vessel.id(), Space::Lumen)?;
    schema.boundary::<Norepinephrine>("free", into, bed.id(), Space::Plasma)?;
    schema.boundary::<Norepinephrine>("bound", into, bed.id(), Space::Bound)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut laws, ports) = body.boundary()?.parts();
        for name in ["blood", "lumen"] {
            let route = ports.route::<Water>(name)?.route;
            let rate = laws.kernel(|mut k| {
                let zero = k.zero();
                k.finish(zero, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
        }
        for name in ["free", "bound"] {
            let route = ports.route::<Norepinephrine>(name)?.route;
            let rate = laws.kernel(|mut k| {
                let zero = k.zero();
                k.finish(zero, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
        }
        body.add(laws.finish());
        let (mut laws, ports) = body.receptor()?.parts();
        let route = ports.binding::<Junction, Norepinephrine>(&mut laws);
        let rate = laws.site_kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, laws.every_mode(), class)
        });
        laws.transfer_at(&route, rate);
        body.add(laws.finish());
        body.compile()
    })?;
    let bound = |column: &&Column| column.origin().owner == "Receptor";
    let bindings: Vec<_> = body.columns().iter().filter(bound).collect();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].context(), Context::Site(junction.id()));
    Ok(())
}

fn a_lumen_read_at_a_mark(on_tract: bool) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    if on_tract {
        map.connect(Network::Urinary, vessel.id(), vessel.id());
    }
    map.landmark(Landmark::MaculaDensa, vessel.id(), vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    let into = BoundaryDirection::IntoBody;
    schema.boundary::<Water>("water", into, vessel.id(), Space::Lumen)?;
    assemble(schema, |mut body| {
        let class = fast()?;
        let (mut laws, ports) = body.boundary()?.parts();
        let route = ports.route::<Water>("water")?.route;
        let rate = laws.kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());
        let (mut rn, ports) = body.renal()?.parts();
        let lumen = ports.lumen::<Water>();
        let row = rn.algebraic::<Water>("reading", Admissible::finite());
        let residual = rn.kernel(|mut k| {
            let (read, held) = (k.at_landmark(Landmark::MaculaDensa, &lumen), k.algebraic(&row));
            let gap = k.subtract(held, read);
            k.finish(gap, rn.every_mode(), class)
        });
        rn.residual(&row, residual);
        body.add(rn.finish());
        body.compile()
    })
}

/// A mark off the urinary network would feed the kidney's feedback another space's sodium, so the port's own set refuses it.
#[test]
fn a_landmark_off_a_ports_set_is_refused_by_name() -> Result<(), AdmissionError> {
    assert!(a_lumen_read_at_a_mark(true).is_ok());
    let law = LawName {
        owner: "RN",
        local: "reading",
    };
    assert_eq!(
        a_lumen_read_at_a_mark(false).err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn a_drain_takes_a_delivery_its_own_law_reads() -> Result<(), InitializationFailure> {
    let mut map = AnatomyBuilder::new();
    let vessel = map.site::<VesselSegment>("vessel", at()?);
    let mut schema = Schema::new(map.finish()?)?;
    schema.drain("outlet", vessel.id(), Space::Lumen)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route, drive } = ports.route::<Water>("outlet")?;
        let rate = laws.kernel(|mut k| {
            let value = k.read(&drive);
            k.finish(value, laws.every_mode(), class)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());
        body.compile()
    })?;
    let mut packet = ParameterPacket::new();
    packet.start_rest(&body, |_| 1.0, "synthetic")?;
    let parameters = body.bind(packet)?;
    let water = BoundaryInput::Water(Delivered {
        boundary: "outlet",
        amount: Measure::new(1.0)?,
        ends: SimTime::from_ns(1_000_000_000),
    });
    let id = InputId::new(Digest::of_canonical(b"withdrawal"));
    let event = BoundaryEvent::new(id, SimTime::from_ns(0), water);
    let request = InitializationRequest::at(SimTime::from_ns(0));
    body.initialization(parameters, BoundaryPort::new(vec![event])?, request)?;
    Ok(())
}

fn a_small_loop() -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", at()?),
        map.site::<VesselSegment>("b", at()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    map.connect(Network::Vascular, b.id(), a.id());
    Schema::new(map.finish()?)
}

#[test]
fn a_site_rate_on_a_body_memory_is_refused_by_name() -> Result<(), AdmissionError> {
    let compiled = assemble(a_small_loop()?, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let memory = cv.state::<Dimensionless>("memory", Admissible::finite());
        let pace = cv
            .site_parameter::<Blood, Rate<Dimensionless>>(ParameterKey::new("pace"), Admissible::positive());
        let rate = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&pace);
            k.finish(value, cv.every_mode(), class)
        });
        cv.memory_rate(&memory, rate);
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "memory",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn an_edge_guard_on_a_body_mode_is_refused_by_name() -> Result<(), AdmissionError> {
    let compiled = assemble(a_small_loop()?, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let [first, second] = cv.modes("switch", ["first", "second"]);
        let threshold = cv
            .edge_parameter::<VascularEdge, Pressure>(ParameterKey::new("threshold"), Admissible::positive());
        let zero = cv.edge_kernel(|mut k| {
            let value = k.edge_parameter(&threshold);
            k.finish(value, first.only(), class)
        });
        cv.event(Guard::new(zero, Crossing::Rising, first.to(&second)?));
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "switch",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

#[test]
fn a_hazard_on_a_routes_mode_is_refused_by_name() -> Result<(), AdmissionError> {
    let compiled = assemble(a_small_loop()?, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let [first, second] = cv.modes_along(&route, "switch", ["first", "second"]);
        let integral = cv.state::<Dimensionless>("integral", Admissible::nonnegative());
        let stream = cv.stream("draw");
        let rate = cv.kernel(|mut k| {
            let zero = k.zero::<Rate<Dimensionless>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.memory_rate(&integral, rate);
        cv.hazard(HazardGuard::new(&integral, &stream, first.to(&second)?));
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "switch",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::ModeOfAnotherPlace { law }))
    );
    Ok(())
}

#[test]
fn a_field_read_at_a_mark_off_its_ports_set_is_refused_by_name() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let junction = map.site::<Junction>("junction", at()?);
    map.contain(root.id(), junction.id());
    map.landmark(Landmark::MaculaDensa, junction.id(), junction.id());
    let compiled = assemble(Schema::new(map.finish()?)?, |mut body| {
        let class = fast()?;
        let (mut rn, ports) = body.renal()?.parts();
        let blood = ports.blood_pressure();
        let row = rn.algebraic::<Pressure>("reading", Admissible::finite());
        let residual = rn.kernel(|mut k| {
            let (read, held) = (k.at_landmark(Landmark::MaculaDensa, &blood), k.algebraic(&row));
            let gap = k.subtract(held, read);
            k.finish(gap, rn.every_mode(), class)
        });
        rn.residual(&row, residual);
        body.add(rn.finish());
        body.compile()
    });
    let law = LawName {
        owner: "RN",
        local: "reading",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
    Ok(())
}

fn a_sum<'b, O: Owner>(laws: &mut FragmentBuilder<'b, O>, name: &'static str) -> Result<(), AdmissionError> {
    let row = laws.algebraic::<Dimensionless>(name, Admissible::finite());
    let class = fast()?;
    let own = laws.kernel(|mut k| {
        let value = k.algebraic(&row);
        k.finish(value, laws.every_mode(), class)
    });
    let each = laws.site_kernel::<TissueSite, _, _>(|mut k| {
        let zero = k.zero();
        k.finish(zero, laws.every_mode(), class)
    });
    laws.sum_at(&row, own, each);
    Ok(())
}

#[test]
fn two_systems_may_each_hold_a_sum_of_one_name() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at()?);
    let body = assemble(Schema::new(map.finish()?)?, |mut body| {
        let (mut cv, _) = body.cardiovascular()?.parts();
        a_sum(&mut cv, "total")?;
        body.add(cv.finish());
        let (mut ns, _) = body.nervous()?.parts();
        a_sum(&mut ns, "total")?;
        body.add(ns.finish());
        body.compile()
    })?;
    assert_eq!(body.rows().len(), 2);
    Ok(())
}

/// In a body that carries water alone a plain edge's flow is its column and no row, so a read of it is
/// refused by name.
#[test]
fn a_read_of_a_flow_that_is_no_row_is_refused_by_name() -> Result<(), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let a = map.site::<VesselSegment>("a", at()?);
    map.contain(root.id(), a.id());
    map.connect(Network::Vascular, a.id(), a.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.pool::<Energy>(root.id(), Space::Elastic)?;
    let compiled = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let fallen = ports.gravity_work(&mut cv);
        let head = cv.parameter::<Pressure>(ParameterKey::new("cv.head"), Admissible::finite());
        let power = cv.edge_kernel(|mut k| {
            let (head, flow) = (k.parameter(&head), k.edge_flow());
            let moved = k.volume_flow(flow);
            let product = k.multiply(head, moved);
            let power = k.as_dimension(product);
            k.finish(power, cv.every_mode(), class)
        });
        cv.transfer_along(&fallen, power);
        body.add(cv.finish());
        body.compile()
    });
    let law = LawName {
        owner: "CV",
        local: "gravity work",
    };
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::NoSuchRead { law }))
    );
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
    for (at, &site) in sites.iter().enumerate() {
        map.contain(root.id(), site);
        map.connect(Network::Vascular, site, sites[(at + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    for vein in [&upper, &lower].into_iter().take(marks) {
        map.vein(vein);
    }
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    schema.leave_out(Space::Cells, "a bench with no tissue");
    Ok((schema, sites))
}

fn laws_across_sets(marks: usize) -> Result<(CompiledBody, [SiteId; 4]), AdmissionError> {
    let (schema, sites) = two_veins(marks)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let share =
            cv.site_parameter::<Blood, Dimensionless>(ParameterKey::new("cv.share"), Admissible::finite());
        let (level, read) = cv.site_field::<Blood, Dimensionless>("level", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&share);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&level, held);
        let (vein, _) = cv.site_field::<Veins, Dimensionless>("vein", Admissible::finite());
        let in_vein = cv.site_kernel(|mut k| {
            let entry = k.at_site_in(&read);
            let knob = k.site_parameter_in(&share);
            let value = k.add(entry, knob);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&vein, in_vein);
        let (bed, _) = cv.site_field::<CapillaryBed, Dimensionless>("bed", Admissible::finite());
        let in_bed = cv.site_kernel(|mut k| {
            let entry = k.at_site_in(&read);
            let knob = k.site_parameter_in(&share);
            let value = k.add(entry, knob);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&bed, in_bed);
        body.add(cv.finish());
        body.compile()
    })?;
    Ok((body, sites))
}

fn rows_of(body: &CompiledBody, local: &'static str) -> Vec<SiteId> {
    let named = LawName { owner: "CV", local };
    let mut sites: Vec<SiteId> = (body.rows().iter())
        .filter_map(|row| match row.kind() {
            RowKind::Algebraic(Slot {
                law,
                at: Context::Site(site),
            }) if law == named => Some(site),
            _ => None,
        })
        .collect();
    sites.sort_unstable();
    sites
}

fn residuals(
    body: &CompiledBody,
    [artery, bed, upper, lower]: [SiteId; 4],
) -> Result<Vec<(&'static str, SiteId, f64)>, InitializationFailure> {
    let mut packet = ParameterPacket::new();
    let share = ParameterKey::new("cv.share");
    for (binding, value) in [
        (Binding::Network(Network::Vascular), 64.0),
        (Binding::Site(upper), 16.0),
        (Binding::Site(lower), 32.0),
    ] {
        packet.synthetic(share, binding, Measure::<Dimensionless>::new(value)?, "synthetic")?;
    }
    let level = LawName {
        owner: "CV",
        local: "level",
    };
    let levels = [(upper, 1.0), (lower, 2.0), (artery, 4.0), (bed, 8.0)];
    let start = |row| match row {
        RowKind::Algebraic(Slot {
            law,
            at: Context::Site(site),
        }) if law == level => (levels.iter())
            .find(|entry| entry.0 == site)
            .map_or(0.0, |entry| entry.1),
        _ => 0.0,
    };
    packet.start_rest(body, start, "synthetic")?;
    let port = BoundaryPort::new(Vec::new())?;
    let request = InitializationRequest::at(SimTime::from_ns(0));
    let system = body.initialization(body.bind(packet)?, port, request)?;
    let values = system.evaluate(&system.workspace())?;
    Ok((body.rows().iter())
        .filter_map(|row| match row.kind() {
            RowKind::Algebraic(Slot {
                law,
                at: Context::Site(site),
            }) => Some((law.local, site, values[row.id().index()])),
            _ => None,
        })
        .collect())
}

#[test]
fn a_law_on_the_veins_stands_at_the_segments_the_map_marks() -> Result<(), AdmissionError> {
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
    Ok(())
}

#[test]
fn a_law_on_a_set_reads_at_its_own_site_the_entry_and_parameter_of_a_set_that_includes_it()
-> Result<(), InitializationFailure> {
    let (body, sites) = laws_across_sets(2)?;
    let [artery, bed, upper, lower] = sites;
    let found = residuals(&body, sites)?;
    let at = |law: &str, site: SiteId| {
        (found.iter())
            .find(|row| row.0 == law && row.1 == site)
            .map(|row| row.2)
    };
    assert_eq!(at("vein", upper), Some(-17.0));
    assert_eq!(at("vein", lower), Some(-34.0));
    assert_eq!(at("bed", bed), Some(-72.0));
    assert_eq!(at("level", upper), Some(-15.0));
    assert_eq!(at("level", artery), Some(-60.0));
    Ok(())
}

fn a_parameter_on_the_veins(marks: usize) -> Result<(CompiledBody, [SiteId; 4]), AdmissionError> {
    let (schema, sites) = two_veins(marks)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let share = cv
            .site_parameter::<Veins, Dimensionless>(ParameterKey::new("cv.vein-share"), Admissible::finite());
        let (vein, _) = cv.site_field::<Veins, Dimensionless>("vein", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&share);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&vein, held);
        body.add(cv.finish());
        body.compile()
    })?;
    Ok((body, sites))
}

#[test]
fn a_parameter_on_the_veins_defaults_from_the_vascular_network() -> Result<(), InitializationFailure> {
    let (body, [_, _, upper, _]) = a_parameter_on_the_veins(1)?;
    let key = ParameterKey::new("cv.vein-share");
    let slots: Vec<(Binding, Option<Binding>)> = (body.parameters().iter())
        .filter(|slot| slot.key() == key)
        .map(|slot| (slot.binding(), slot.default_binding()))
        .collect();
    assert_eq!(
        slots,
        vec![(Binding::Site(upper), Some(Binding::Network(Network::Vascular)))]
    );
    let mut packet = ParameterPacket::new();
    let value = Measure::<Dimensionless>::new(0.25)?;
    packet.synthetic(key, Binding::Network(Network::Vascular), value, "synthetic")?;
    packet.start_rest(&body, |_| 0.0, "synthetic")?;
    body.bind(packet)?;
    Ok(())
}

fn two_beds(marks: usize) -> Result<(Schema, [SiteId; 4]), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?);
    let artery = map.site::<VesselSegment>("artery", at()?);
    let upper = map.site::<CapillaryBed>("upper bed", at()?);
    let lower = map.site::<CapillaryBed>("lower bed", at()?);
    let vein = map.site::<VesselSegment>("vein", at()?);
    let sites = [artery.id(), upper.id(), lower.id(), vein.id()];
    for (at, &site) in sites.iter().enumerate() {
        map.contain(root.id(), site);
        map.connect(Network::Vascular, site, sites[(at + 1) % sites.len()]);
    }
    map.unsupplied(&sites);
    for bed in [&upper, &lower].into_iter().take(marks) {
        map.collapsible_bed(bed);
    }
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.leave_out(Space::Interstitium, "a bench with no tissue");
    schema.leave_out(Space::Cells, "a bench with no tissue");
    Ok((schema, sites))
}

fn a_parameter_on_the_collapsible_beds(marks: usize) -> Result<(CompiledBody, [SiteId; 4]), AdmissionError> {
    let (schema, sites) = two_beds(marks)?;
    let body = assemble(schema, |mut body| {
        let class = fast()?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        let share = cv.site_parameter::<CollapsibleBeds, Dimensionless>(
            ParameterKey::new("cv.bed-share"),
            Admissible::finite(),
        );
        let (bed, _) =
            cv.site_field::<CollapsibleBeds, Dimensionless>("collapsible bed", Admissible::finite());
        let held = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&share);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&bed, held);
        body.add(cv.finish());
        body.compile()
    })?;
    Ok((body, sites))
}

#[test]
fn a_law_on_the_collapsible_beds_stands_at_the_beds_the_map_marks() -> Result<(), AdmissionError> {
    for marks in 0..=2 {
        let (body, [_, upper, lower, _]) = a_parameter_on_the_collapsible_beds(marks)?;
        let mut beds: Vec<SiteId> = [upper, lower].into_iter().take(marks).collect();
        beds.sort_unstable();
        assert_eq!(rows_of(&body, "collapsible bed"), beds, "{marks}");
    }
    Ok(())
}

#[test]
fn a_parameter_on_the_collapsible_beds_defaults_from_the_vascular_network()
-> Result<(), InitializationFailure> {
    let (body, [_, upper, _, _]) = a_parameter_on_the_collapsible_beds(1)?;
    let key = ParameterKey::new("cv.bed-share");
    let slots: Vec<(Binding, Option<Binding>)> = (body.parameters().iter())
        .filter(|slot| slot.key() == key)
        .map(|slot| (slot.binding(), slot.default_binding()))
        .collect();
    assert_eq!(
        slots,
        vec![(Binding::Site(upper), Some(Binding::Network(Network::Vascular)))]
    );
    let mut packet = ParameterPacket::new();
    let value = Measure::<Dimensionless>::new(0.25)?;
    packet.synthetic(key, Binding::Network(Network::Vascular), value, "synthetic")?;
    packet.start_rest(&body, |_| 0.0, "synthetic")?;
    body.bind(packet)?;
    Ok(())
}
