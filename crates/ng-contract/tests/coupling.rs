use ng_contract::catalog::{
    BaroreceptorAfferents, CapillaryAndVenousPressure, CoreTemperature, Defines, Reads, ShiverDrive,
};
use ng_contract::*;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}
fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}
fn wave() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Wave, 3_600_000_000_000)
}

fn beds() -> Result<(Schema, SiteId, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, v, a, b) = (
        map.site::<TissueSite>("body", at()?),
        map.site::<VesselSegment>("vessel", at()?),
        map.site::<CapillaryBed>("a", at()?),
        map.site::<CapillaryBed>("b", at()?),
    );
    for s in [v.id(), a.id(), b.id()] {
        map.contain(root.id(), s);
    }
    for (f, t) in [(v.id(), a.id()), (a.id(), b.id()), (b.id(), v.id())] {
        map.connect(Network::Vascular, f, t);
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Lumen, "no circulation in this bench");
    sc.leave_out(Space::Cells, "no cell water in this bench");
    Ok((sc, a.id(), b.id()))
}

#[derive(Clone, Copy, PartialEq)]
enum Defect {
    None,
    NoSender,
    OneFieldUndefined,
    DefinedTwice,
    EmittedTwice,
    PlainSlotUnderTheName,
}

fn pr_law<'b>(
    laws: &FragmentBuilder<'b, Cardiovascular>,
    val: &SiteParameter<'b, Cardiovascular, CapillaryBed, Pressure>,
) -> Result<PureKernel<'b, Cardiovascular, Pressure, CapillaryBed>, AdmissionError> {
    let cls = wave()?;
    Ok(laws.site_kernel(|mut k| {
        let v = k.site_parameter(val);
        k.finish(v, laws.every_mode(), cls)
    }))
}

fn compiled(defect: Defect) -> Result<CompiledBody, AdmissionError> {
    assemble(beds()?.0, |mut b| {
        if defect == Defect::PlainSlotUnderTheName {
            let (mut cv, _) = b.cardiovascular()?.parts();
            let plain = cv.algebraic::<Pressure>("capillary_pressure", Admissible::finite());
            let cls = wave()?;
            let res = cv.kernel(|mut k| {
                let s = k.algebraic(&plain);
                k.finish(s, cv.every_mode(), cls)
            });
            cv.residual(&plain, res);
            b.add(cv.finish());
        } else if defect != Defect::NoSender {
            let (mut cv, _) = b.cardiovascular()?.parts();
            let flds: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = cv.emit();
            let val = cv.site_parameter::<CapillaryBed, Pressure>(
                ParameterKey::new("cv.bed-pressure"),
                Admissible::finite(),
            );
            cv.define_at(&flds.capillary_pressure, pr_law(&cv, &val)?);
            if defect == Defect::DefinedTwice {
                cv.define_at(&flds.capillary_pressure, pr_law(&cv, &val)?);
            }
            if defect != Defect::OneFieldUndefined {
                cv.define_at(&flds.venous_pressure, pr_law(&cv, &val)?);
            }
            if defect == Defect::EmittedTwice {
                let _: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = cv.emit();
            }
            b.add(cv.finish());
        }
        let (mut fl, ports) = b.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let flds: CapillaryAndVenousPressure<Reads<'_, Fluids>> = fl.receive();
        let kf = fl.parameter::<Conductance<Water>>(ParameterKey::new("fl.kf"), Admissible::nonnegative());
        let cls = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
        let flow = fl.site_kernel(|mut k| {
            let (ins, cond) = (k.at_site(&flds.capillary_pressure), k.parameter(&kf));
            let f = k.conductance_flow(cond, ins);
            k.finish(f, fl.every_mode(), cls)
        });
        fl.transfer_at(&route, flow);
        b.add(fl.finish());
        b.compile()
    })
}

fn both_arrows(cap_first: bool) -> Result<ModelHash, AdmissionError> {
    Ok(assemble(beds()?.0, |mut b| {
        let (mut cv, _) = b.cardiovascular()?.parts();
        let (aff, prs): (
            BaroreceptorAfferents<Defines<'_, Cardiovascular>>,
            CapillaryAndVenousPressure<Defines<'_, Cardiovascular>>,
        ) = if cap_first {
            let p = cv.emit();
            (cv.emit(), p)
        } else {
            let a = cv.emit();
            (a, cv.emit())
        };
        let st = cv.parameter::<Dimensionless>(ParameterKey::new("cv.stretch"), Admissible::finite());
        let val = cv.site_parameter::<CapillaryBed, Pressure>(
            ParameterKey::new("cv.bed-pressure"),
            Admissible::finite(),
        );
        let cls = wave()?;
        for out in [&aff.carotid_sinus_stretch, &aff.aortic_arch_stretch] {
            let l = cv.kernel(|mut k| {
                let v = k.parameter(&st);
                k.finish(v, cv.every_mode(), cls)
            });
            cv.define(out, l);
        }
        cv.define_at(&prs.venous_pressure, pr_law(&cv, &val)?);
        cv.define_at(&prs.capillary_pressure, pr_law(&cv, &val)?);
        b.add(cv.finish());
        let (mut fl, ports) = b.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let z_k = fl.site_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, fl.every_mode(), cls)
        });
        fl.transfer_at(&route, z_k);
        b.add(fl.finish());
        b.compile()
    })?
    .model_hash())
}

#[test]
fn coupling_fields_site_reads_defects_blocks_and_arrow_order() -> Result<(), AdmissionError> {
    let (_, a, b) = beds()?;
    let body = compiled(Defect::None)?;
    let slot = |local, st| {
        RowKind::Algebraic(Slot {
            law: law("CV", local),
            at: Context::Site(st),
        })
    };
    let kinds: Vec<RowKind> = body
        .rows()
        .iter()
        .map(Row::kind)
        .filter(|k| matches!(k, RowKind::Algebraic(_)))
        .collect();
    assert_eq!(
        kinds,
        [
            slot("capillary_pressure", a),
            slot("capillary_pressure", b),
            slot("venous_pressure", a),
            slot("venous_pressure", b)
        ]
    );

    let row_u = |k: RowKind| body.rows().iter().find(|r| r.kind() == k).unwrap().unknown();
    let reads = |site| {
        let idx = row_u(RowKind::Amount {
            site,
            space: Space::Plasma,
            species: Species::Water,
        })
        .index();
        let sp = body.sparsity();
        sp.unknowns()[sp.row_offsets()[idx]..sp.row_offsets()[idx + 1]].to_vec()
    };
    let fld = |s| row_u(slot("capillary_pressure", s));
    assert!(reads(a).contains(&fld(a)) && !reads(a).contains(&fld(b)));
    assert!(reads(b).contains(&fld(b)) && !reads(b).contains(&fld(a)));

    let unemitted = AdmissionError::Compile(CompileDefect::UnemittedField {
        law: law("FL", "starling"),
        field: law("CV", "capillary_pressure"),
    });
    assert_eq!(compiled(Defect::NoSender).err(), Some(unemitted));
    assert_eq!(compiled(Defect::PlainSlotUnderTheName).err(), Some(unemitted));
    assert_eq!(
        compiled(Defect::OneFieldUndefined).err(),
        Some(AdmissionError::Compile(CompileDefect::OmittedLaw {
            law: law("CV", "venous_pressure")
        }))
    );
    assert!(matches!(
        compiled(Defect::DefinedTwice).err(),
        Some(AdmissionError::Compile(CompileDefect::SecondOwner { law: l, .. })) if l == law("CV", "capillary_pressure")
    ));
    assert_eq!(
        compiled(Defect::EmittedTwice).err(),
        Some(AdmissionError::Compile(CompileDefect::NamedTwice {
            law: law("CV", "capillary_pressure")
        }))
    );

    let one_site = || -> Result<Schema, AdmissionError> {
        let mut m = AnatomyBuilder::new();
        m.site::<TissueSite>("body", at()?);
        Schema::new(m.finish()?)
    };
    assemble(one_site()?, |mut b| {
        let (mut ns, _) = b.nervous()?.parts();
        let sp = ns.set_point::<Temperature>("thermostat", Admissible::finite());
        let ph = ns.state::<Phase>("circadian", Admissible::finite());
        let cls = wave()?;
        let r1 = ns.kernel(|mut k| {
            let z = k.zero::<Rate<Reference<Temperature>>>();
            k.finish(z, ns.every_mode(), cls)
        });
        let r2 = ns.kernel(|mut k| {
            let z = k.zero::<Rate<Phase>>();
            k.finish(z, ns.every_mode(), cls)
        });
        ns.memory_rate(&sp, r1);
        ns.memory_rate(&ph, r2);
        b.add(ns.finish());
        b.compile()
    })?;

    let loop_b = assemble(one_site()?, |mut b| {
        let cls = wave()?;
        let (mut ns, _) = b.nervous()?.parts();
        let (out, back): (
            ShiverDrive<Defines<'_, Nervous>>,
            CoreTemperature<Reads<'_, Nervous>>,
        ) = (ns.emit(), ns.receive());
        let per = ns.parameter::<Quotient<Dimensionless, Temperature>>(
            ParameterKey::new("bench.per-degree"),
            Admissible::finite(),
        );
        let drv = ns.kernel(|mut k| {
            let (p, w) = (k.parameter(&per), k.read(&back.core_temperature));
            let pr = k.multiply(p, w);
            let v = k.as_dimension(pr);
            k.finish(v, ns.every_mode(), cls)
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
        let deg = mt.parameter::<Temperature>(ParameterKey::new("bench.degree"), Admissible::finite());
        let wm = mt.kernel(|mut k| {
            let (d, dr) = (k.parameter(&deg), k.read(&back.shiver_drive));
            let v = k.scale(d, dr);
            k.finish(v, mt.every_mode(), cls)
        });
        mt.define(&out.core_temperature, wm);
        b.add(mt.finish());
        b.compile()
    })?;
    assert_eq!(
        (
            loop_b.rows().len(),
            loop_b.blocks().len(),
            loop_b.blocks()[0].rows().len()
        ),
        (2, 1, 2)
    );

    let unread_b = assemble(one_site()?, |mut b| {
        let (mut cv, _) = b.cardiovascular()?.parts();
        let out: BaroreceptorAfferents<Defines<'_, Cardiovascular>> = cv.emit();
        let st = cv.parameter::<Dimensionless>(ParameterKey::new("cv.stretch"), Admissible::finite());
        let cls = wave()?;
        for o in [&out.carotid_sinus_stretch, &out.aortic_arch_stretch] {
            let l = cv.kernel(|mut k| {
                let v = k.parameter(&st);
                k.finish(v, cv.every_mode(), cls)
            });
            cv.define(o, l);
        }
        b.add(cv.finish());
        b.compile()
    })?;
    assert_eq!(unread_b.rows().len(), 2);
    assert_eq!(both_arrows(true)?, both_arrows(false)?);
    Ok(())
}
