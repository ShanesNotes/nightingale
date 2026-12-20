use ng_contract::catalog::{BaroreceptorAfferents, CapillaryAndVenousPressure, Defines, Reads};
use ng_contract::*;

fn anatomy() -> Result<Schema, AdmissionError> {
    let at = |ax: f64| -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(ax)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let (body, kid, heart) = (
        map.site::<TissueSite>("body", at(0.0)?),
        map.site::<TissueSite>("kidney", at(0.5)?),
        map.site::<VesselSegment>("heart", at(1.0)?),
    );
    let (glom, peri, lung) = (
        map.site::<CapillaryBed>("glomerular bed", at(0.5)?),
        map.site::<CapillaryBed>("peritubular bed", at(0.5)?),
        map.site::<CapillaryBed>("pulmonary bed", at(1.2)?),
    );
    let (pleura, thor) = (
        map.site::<EnclosedSpace>("pleural space", at(1.2)?),
        map.site::<NerveSegment>("thoracic segment", at(1.1)?),
    );
    for s in [kid.id(), heart.id(), lung.id(), pleura.id(), thor.id()] {
        map.contain(body.id(), s);
    }
    map.contain(kid.id(), glom.id());
    map.contain(kid.id(), peri.id());
    for (f, t) in [
        (heart.id(), glom.id()),
        (glom.id(), peri.id()),
        (peri.id(), heart.id()),
        (heart.id(), lung.id()),
        (lung.id(), heart.id()),
    ] {
        map.connect(Network::Vascular, f, t);
    }
    map.enclose(
        &pleura,
        &[lung.id()],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );
    map.served_by(lung.id(), &thor, Afferent::Nociceptive);
    let _ = map.region("kidney", kid.id());
    Schema::new(map.finish()?)
}

fn baroreflex(scope: NervousScope<'_>) -> Result<Fragment<'_, Nervous>, AdmissionError> {
    let (mut laws, _) = scope.parts();
    let aff: BaroreceptorAfferents<Reads<'_, Nervous>> = laws.receive();
    let filter = laws.state::<Dimensionless>("afferent-filter", Admissible::unit_interval());
    let set_pt = laws.set_point::<Dimensionless>("stretch-set-point", Admissible::unit_interval());
    let chr = laws.parameter(
        ParameterKey::new("ns.chronic-set-point"),
        Admissible::unit_interval(),
    );
    let inv_tau = laws.parameter(ParameterKey::new("ns.afferent-rate"), Admissible::nonnegative());
    let rst = laws.parameter(ParameterKey::new("ns.resetting-rate"), Admissible::nonnegative());
    let (reflex, slow) = (
        RateClass::new(RateBand::Reflex, 3_600_000_000_000)?,
        RateClass::new(RateBand::Hours, 3_600_000_000_000)?,
    );
    let width = laws.parameter::<Deviation<Dimensionless>>(
        ParameterKey::new("ns.deviation-width"),
        Admissible::positive(),
    );
    let relax = laws.kernel(|mut k| {
        let (st, rf, sc, cur, spd) = (
            k.read(&aff.carotid_sinus_stretch),
            k.state(&set_pt),
            k.parameter(&width),
            k.state(&filter),
            k.parameter(&inv_tau),
        );
        let err = k.deviation(st, rf);
        let q = k.divide(err, sc);
        let drv = k.as_dimension(q);
        let tgt = k.logistic(drv);
        let r = k.relax(tgt, cur, spd);
        k.finish(r, laws.every_mode(), reflex)
    });
    let drift = laws.kernel(|mut k| {
        let (tgt, cur, spd) = (k.parameter(&chr), k.state(&set_pt), k.parameter(&rst));
        let r = k.relax(tgt, cur, spd);
        k.finish(r, laws.every_mode(), slow)
    });
    laws.validity(
        &relax,
        ValidityRange::new(Measure::new(-1.0)?, Measure::new(1.0)?, Basis::Fixture("f"))?,
    );
    laws.memory_rate(&filter, relax);
    laws.memory_rate(&set_pt, drift);
    Ok(laws.finish())
}

fn valve(scope: CardiovascularScope<'_>) -> Result<Fragment<'_, Cardiovascular>, AdmissionError> {
    let (mut laws, ports) = scope.parts();
    let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
    let (ch, outf) = (
        laws.algebraic::<Pressure>("chamber", Admissible::finite()),
        laws.algebraic::<Pressure>("valve-outflow", Admissible::finite()),
    );
    let (up, dn, g) = (
        laws.parameter::<Pressure>(ParameterKey::new("fixture.upstream"), Admissible::finite()),
        laws.parameter::<Pressure>(ParameterKey::new("fixture.downstream"), Admissible::finite()),
        laws.parameter::<Conductance<Water>>(ParameterKey::new("fixture.g"), Admissible::nonnegative()),
    );
    let [shut, open] = laws.modes("valve", ["shut", "open"]);
    let head = |modes| {
        laws.kernel(|mut k| {
            let (u, d) = (k.algebraic(&ch), k.algebraic(&outf));
            let h = k.subtract(u, d);
            k.finish(h, modes, wave)
        })
    };
    let (g_op, g_cl) = (head(shut.only()), head(open.only()));
    laws.event(Guard::new(g_op, Crossing::Rising, shut.to(&open)?));
    laws.event(Guard::new(g_cl, Crossing::Falling, open.to(&shut)?));

    let dice = laws.stream("ectopic-beat");
    let wobble = laws.forcing(
        "hazard-variability",
        ParameterKey::new("cv.hazard-period"),
        ParameterKey::new("cv.hazard-amplitude"),
    );
    let haz = laws.state::<Dimensionless>("ectopy-hazard", Admissible::nonnegative());
    let ceil = laws.parameter(ParameterKey::new("cv.ectopy-ceiling"), Admissible::nonnegative());
    let pace = laws.parameter(ParameterKey::new("cv.ectopy-rate"), Admissible::nonnegative());
    let [sinus, ect] = laws.modes("rhythm", ["sinus", "ectopic"]);
    let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
    let accrue = laws.kernel(|mut k| {
        let (lim, var, cur, spd) = (
            k.parameter(&ceil),
            k.forcing(&wobble),
            k.state(&haz),
            k.parameter(&pace),
        );
        let tgt = k.scale(lim, var);
        let r = k.relax(tgt, cur, spd);
        k.finish(r, laws.every_mode(), beat)
    });
    laws.hazard(HazardGuard::new(&haz, &dice, sinus.to(&ect)?));
    laws.memory_rate(&haz, accrue);

    for (sl, p) in [(&ch, &up), (&outf, &dn)] {
        let res = laws.kernel(|mut k| {
            let (a, t) = (k.algebraic(sl), k.parameter(p));
            let v = k.subtract(a, t);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.residual(sl, res);
    }
    let aff: BaroreceptorAfferents<Defines<'_, Cardiovascular>> = laws.emit();
    let prs: CapillaryAndVenousPressure<Defines<'_, Cardiovascular>> = laws.emit();
    let st = laws.parameter::<Dimensionless>(ParameterKey::new("fixture.stretch"), Admissible::finite());
    let bp = laws.site_parameter::<CapillaryBed, Pressure>(
        ParameterKey::new("fixture.bed-pressure"),
        Admissible::finite(),
    );
    for o in [&aff.carotid_sinus_stretch, &aff.aortic_arch_stretch] {
        let v = laws.kernel(|mut k| {
            let v = k.parameter(&st);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.define(o, v);
    }
    for o in [&prs.capillary_pressure, &prs.venous_pressure] {
        let v = laws.site_kernel(|mut k| {
            let v = k.site_parameter(&bp);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.define_at(o, v);
    }
    let route = ports.circulation(&mut laws);
    let flow = laws.edge_kernel(|mut k| {
        let (p, q, cond) = (k.algebraic(&ch), k.algebraic(&outf), k.parameter(&g));
        let hd = k.subtract(p, q);
        let f = k.conductance_flow(cond, hd);
        k.finish(f, open.only(), wave)
    });
    laws.transfer_along(&route, flow);
    let z_k = laws.edge_kernel(|mut k| {
        let z = k.zero::<Rate<Water>>();
        k.finish(z, shut.only(), wave)
    });
    laws.transfer_along(&route, z_k);
    Ok(laws.finish())
}

macro_rules! hold_empty {
    ($b:ident, $($s:ty),+) => {
        $( {
            let h = $b.hold(HeldDeclaration::<$s>::new(vec![], vec![], "arena fixture"))?.parts().0.finish();
            $b.add(h);
        } )+
    };
}

#[test]
fn walk_anatomy_and_adapted_compile() -> Result<(), AdmissionError> {
    let sc = anatomy()?;
    let c = assemble(sc, |mut b| {
        let (cv, ns) = (valve(b.cardiovascular()?)?, baroreflex(b.nervous()?)?);
        b.add(cv);
        b.add(ns);

        let (mut fl, ports) = b.fluids()?.parts();
        let route = ports.starling(&mut fl);
        let prs: CapillaryAndVenousPressure<Reads<'_, Fluids>> = fl.receive();
        let kf = fl.site_parameter::<CapillaryBed, Conductance<Water>>(
            ParameterKey::new("fl.kf"),
            Admissible::nonnegative(),
        );
        let mins = RateClass::new(RateBand::Minutes, 60_000_000_000)?;
        let filt = fl.site_kernel(|mut k| {
            let (ins, outs, cond) = (
                k.at_site(&prs.capillary_pressure),
                k.at_site(&ports.extravascular_pressure),
                k.site_parameter(&kf),
            );
            let hd = k.subtract(ins, outs);
            let f = k.conductance_flow(cond, hd);
            k.finish(f, fl.every_mode(), mins)
        });
        fl.transfer_at(&route, filt);
        b.add(fl.finish());

        let (mut rs, ports) = b
            .hold(HeldDeclaration::<Respiratory>::new(vec![], vec![], "f"))?
            .parts();
        let pl_p = rs.parameter::<Pressure>(ParameterKey::new("fixture.pleural"), Admissible::finite());
        let hrs = RateClass::new(RateBand::Hours, 3_600_000_000_000)?;
        let pr_k = rs.site_kernel(|mut k| {
            let v = k.parameter(&pl_p);
            k.finish(v, rs.every_mode(), hrs)
        });
        rs.define_at(&ports.enclosure_pressure, pr_k);
        b.add(rs.finish());

        let held_bc = b
            .hold(HeldDeclaration::<BloodChemistry>::new(
                vec![],
                vec![Space::Cells],
                "f",
            ))?
            .parts()
            .0
            .finish();
        b.add(held_bc);
        hold_empty!(
            b,
            Metabolism,
            Musculoskeletal,
            Endocrine,
            Hepatic,
            Gastrointestinal,
            Immune,
            Hematology
        );
        b.compile()
    })?;

    let cnt = |f: fn(&RowKind) -> bool| c.rows().iter().filter(|r| f(&r.kind())).count();
    let cols = |l| c.columns().iter().filter(|col| col.origin().local == l).count();
    assert_eq!(
        (
            cnt(|k| matches!(k, RowKind::Amount { .. })),
            cnt(|k| matches!(k, RowKind::Memory(_))),
            cnt(|k| matches!(k, RowKind::Algebraic(_))),
            cols("circulation"),
            cols("starling"),
            c.programs().len(),
            c.held().count(),
        ),
        (11, 3, 11, 5, 3, 13, OUTSIDE_SLICE)
    );
    Ok(())
}
