use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}

fn ns_body(
    build: impl FnOnce(&mut FragmentBuilder<'_, Nervous>, RateClass) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>(
        "synthetic body",
        Position::new(measure(0.0), measure(0.0), measure(0.0)),
    );
    assemble(Schema::new(map.finish()?)?, |mut b| {
        let (mut ns, _) = b.nervous()?.parts();
        build(&mut ns, RateClass::new(RateBand::Reflex, 1_000_000_000)?)?;
        b.add(ns.finish());
        b.compile()
    })
}

fn ring_cycle() -> Result<Cycle, AdmissionError> {
    Cycle::new(
        NonZeroU64::new(2_000_000_000).unwrap(),
        NonZeroU32::new(2).unwrap(),
    )
}

fn stage_factors(
    body: &CompiledBody,
    keys: &[&'static str],
    start: f64,
) -> Result<bool, InitializationFailure> {
    let mut pkt = ParameterPacket::periodic(ring_cycle()?);
    for &k in keys {
        pkt.synthetic(
            ParameterKey::new(k),
            Binding::Body,
            measure::<Dimensionless>(0.5),
            "synthetic",
        )?;
    }
    pkt.start_rest(body, |_| start, "synthetic")?;
    let sys = body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let ws = sys.workspace();
    let (_, block) = sys.stage(&ws, ws.legs_of(0)[0])?;
    Ok(sys.factor(&block).is_ok())
}

fn admit_fixed_zero(periodic: bool) -> Result<(), InitializationFailure> {
    let body = ns_body(|ns, _| {
        let x = ns.algebraic::<Dimensionless>("x", Admissible::finite());
        let y = ns.algebraic::<Dimensionless>("y", Admissible::finite());
        let p = ns.parameter::<Dimensionless>(ParameterKey::new("synthetic p"), Admissible::finite());
        let cls = RateClass::new(RateBand::Minutes, 1_000_000_000)?;
        for (row, other) in [(&x, &y), (&y, &x)] {
            let res = ns.kernel(|mut k| {
                let (own, oth, c) = (k.algebraic(row), k.algebraic(other), k.parameter(&p));
                let sc = k.scale(oth, c);
                let v = k.add(own, sc);
                k.finish(v, ns.every_mode(), cls)
            });
            ns.residual(row, res);
        }
        Ok(())
    })?;
    let mut pkt = if periodic {
        ParameterPacket::periodic(ring_cycle()?)
    } else {
        ParameterPacket::new()
    };
    pkt.synthetic(
        ParameterKey::new("synthetic p"),
        Binding::Body,
        measure::<Dimensionless>(0.0),
        "s",
    )?;
    pkt.start_rest(&body, |_| 0.0, "s")?;
    let sys = body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(vec![])?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let ws = sys.workspace();
    assert!(sys.evaluate(&ws)?.iter().all(|v| *v == 0.0));
    let jac = sys.linearize(&ws)?;
    let vw = jac.view();
    let sz = vw.row_offsets().len() - 1;
    let mut dense = vec![vec![0.0; sz + 1]; sz];
    for (r, entries) in dense.iter_mut().enumerate() {
        for idx in vw.row_offsets()[r]..vw.row_offsets()[r + 1] {
            entries[vw.columns()[idx].index()] += vw.values()[idx];
        }
    }
    assert_eq!(eliminate(dense).unwrap(), vec![0.0; sz]);
    sys.admit(
        ws,
        MethodHistory::new(Digest::of_canonical(b"h"), SimTime::from_ns(0), vec![]),
    )?;
    Ok(())
}

fn two_closed_rows(shared: bool, second_first: bool) -> Result<CompiledBody, AdmissionError> {
    ns_body(|ns, cls| {
        let (e1, e2) = (
            ns.state::<Dimensionless>("e1", Admissible::finite()),
            ns.state::<Dimensionless>("e2", Admissible::finite()),
        );
        let (p1, p2) = (
            ns.algebraic::<Rate<Dimensionless>>("p1", Admissible::finite()),
            ns.algebraic::<Rate<Dimensionless>>("p2", Admissible::finite()),
        );
        let (t1, t2) = (
            ns.parameter::<Dimensionless>(ParameterKey::new("t1"), Admissible::finite()),
            ns.parameter::<Dimensionless>(ParameterKey::new("t2"), Admissible::finite()),
        );
        let first = ns.kernel(|mut k| {
            let (o, t, z) = (k.algebraic(&p1), k.algebraic(&p2), k.zero());
            let both = k.add(o, t);
            let out = k.subtract(z, both);
            k.finish(out, ns.every_mode(), cls)
        });
        ns.memory_rate(&e1, first);
        let second = ns.kernel(|mut k| {
            let (t, z) = (k.algebraic(&p2), k.zero());
            let out = k.subtract(z, t);
            k.finish(out, ns.every_mode(), cls)
        });
        ns.memory_rate(&e2, second);
        let h1 = ns.kernel(|mut k| {
            let (h, g) = (k.state(&e1), k.parameter(&t1));
            let gap = k.subtract(h, g);
            k.finish(gap, ns.every_mode(), cls)
        });
        let h2 = ns.kernel(|mut k| {
            let (o, t, g) = (k.state(&e1), k.state(&e2), k.parameter(&t2));
            let h = if shared { k.add(o, t) } else { t };
            let gap = k.subtract(h, g);
            k.finish(gap, ns.every_mode(), cls)
        });
        if second_first {
            ns.closes(&p2, h2);
            ns.closes(&p1, h1);
        } else {
            ns.closes(&p1, h1);
            ns.closes(&p2, h2);
        }
        Ok(())
    })
}

fn crossed(second_first: bool) -> Result<CompiledBody, AdmissionError> {
    ns_body(|ns, cls| {
        let (e1, e2) = (
            ns.state::<Dimensionless>("e1", Admissible::finite()),
            ns.state::<Dimensionless>("e2", Admissible::finite()),
        );
        let (p1, p2) = (
            ns.algebraic::<Rate<Dimensionless>>("p1", Admissible::finite()),
            ns.algebraic::<Rate<Dimensionless>>("p2", Admissible::finite()),
        );
        let (t1, t2) = (
            ns.parameter::<Dimensionless>(ParameterKey::new("t1"), Admissible::finite()),
            ns.parameter::<Dimensionless>(ParameterKey::new("t2"), Admissible::finite()),
        );
        for (st, apart) in [(&e1, false), (&e2, true)] {
            let pays = ns.kernel(|mut k| {
                let (o, t, z) = (k.algebraic(&p1), k.algebraic(&p2), k.zero());
                let out = if apart { k.subtract(t, o) } else { k.add(o, t) };
                let out = if apart { out } else { k.subtract(z, out) };
                k.finish(out, ns.every_mode(), cls)
            });
            ns.memory_rate(st, pays);
        }
        let h1 = ns.kernel(|mut k| {
            let (o, t, g) = (k.state(&e1), k.state(&e2), k.parameter(&t1));
            let h = k.add(o, t);
            let gap = k.subtract(h, g);
            k.finish(gap, ns.every_mode(), cls)
        });
        let h2 = ns.kernel(|mut k| {
            let (o, t, g) = (k.state(&e1), k.state(&e2), k.parameter(&t2));
            let h = k.subtract(o, t);
            let gap = k.subtract(h, g);
            k.finish(gap, ns.every_mode(), cls)
        });
        if second_first {
            ns.closes(&p2, h2);
            ns.closes(&p1, h1);
        } else {
            ns.closes(&p1, h1);
            ns.closes(&p2, h2);
        }
        Ok(())
    })
}

#[test]
fn two_closed_rows_that_read_one_store_factor_over_the_bodys_elimination() -> Result<(), InitializationFailure>
{
    for (shared, sf) in [(false, false), (false, true), (true, false), (true, true)] {
        let body = two_closed_rows(shared, sf)?;
        assert_eq!(body.model_hash(), two_closed_rows(shared, false)?.model_hash());
        assert!(stage_factors(&body, &["t1", "t2"], 1.0)?);
    }
    Ok(())
}

#[test]
fn fixed_path_zeros_crossed_stores_and_closed_row_singularity_matrix() -> Result<(), InitializationFailure> {
    admit_fixed_zero(false)?;
    admit_fixed_zero(true)?;

    let (fwd, bwd) = (crossed(false)?, crossed(true)?);
    assert_eq!(fwd.model_hash(), bwd.model_hash());
    assert!(stage_factors(&fwd, &["t1", "t2"], 1.0)? && stage_factors(&bwd, &["t1", "t2"], 1.0)?);

    let sing = |local| {
        Some(AdmissionError::Compile(CompileDefect::StructuralSingularity {
            law: LawName { owner: "NS", local },
        }))
    };

    let one_store = ns_body(|ns, cls| {
        let e = ns.state::<Dimensionless>("e", Admissible::finite());
        let (p1, p2) = (
            ns.algebraic::<Rate<Dimensionless>>("p1", Admissible::finite()),
            ns.algebraic::<Rate<Dimensionless>>("p2", Admissible::finite()),
        );
        let pays = ns.kernel(|mut k| {
            let (o, t, z) = (k.algebraic(&p1), k.algebraic(&p2), k.zero());
            let both = k.add(o, t);
            let out = k.subtract(z, both);
            k.finish(out, ns.every_mode(), cls)
        });
        ns.memory_rate(&e, pays);
        for (row, key) in [(&p1, "t1"), (&p2, "t2")] {
            let g = ns.parameter::<Dimensionless>(ParameterKey::new(key), Admissible::finite());
            let h = ns.kernel(|mut k| {
                let (held, gl) = (k.state(&e), k.parameter(&g));
                let gap = k.subtract(held, gl);
                k.finish(gap, ns.every_mode(), cls)
            });
            ns.closes(row, h);
        }
        Ok(())
    });
    assert_eq!(one_store.err(), sing("p2"));

    let no_store = ns_body(|ns, cls| {
        let (p, q) = (
            ns.algebraic::<Dimensionless>("p", Admissible::finite()),
            ns.algebraic::<Dimensionless>("q", Admissible::finite()),
        );
        let both = ns.kernel(|mut k| {
            let (o, t) = (k.algebraic(&p), k.algebraic(&q));
            let s = k.add(o, t);
            k.finish(s, ns.every_mode(), cls)
        });
        ns.closes(&p, both);
        let one = ns.kernel(|mut k| {
            let v = k.algebraic(&p);
            k.finish(v, ns.every_mode(), cls)
        });
        ns.residual(&q, one);
        Ok(())
    });
    assert_eq!(no_store.err(), sing("p"));

    let keeps_own = ns_body(|ns, cls| {
        let e = ns.state::<Dimensionless>("e", Admissible::finite());
        let (p, q) = (
            ns.algebraic::<Dimensionless>("p", Admissible::finite()),
            ns.algebraic::<Dimensionless>("q", Admissible::finite()),
        );
        let s = ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("s"), Admissible::positive());
        let pays = ns.kernel(|mut k| {
            let (sp, h) = (k.parameter(&s), k.algebraic(&p));
            let r = k.scale(sp, h);
            k.finish(r, ns.every_mode(), cls)
        });
        ns.memory_rate(&e, pays);
        let hold = ns.kernel(|mut k| {
            let (st, oth) = (k.state(&e), k.algebraic(&q));
            let sm = k.add(st, oth);
            k.finish(sm, ns.every_mode(), cls)
        });
        ns.closes(&p, hold);
        let fol = ns.kernel(|mut k| {
            let (own, h) = (k.algebraic(&q), k.algebraic(&p));
            let gap = k.subtract(own, h);
            k.finish(gap, ns.every_mode(), cls)
        });
        ns.residual(&q, fol);
        Ok(())
    })?;
    let mut k_pkt = ParameterPacket::periodic(ring_cycle()?);
    k_pkt.synthetic(
        ParameterKey::new("s"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(0.5),
        "s",
    )?;
    k_pkt.start_rest(&keeps_own, |_| 0.0, "s")?;
    let k_sys = keeps_own.initialization(
        keeps_own.bind(k_pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let k_ws = k_sys.workspace();
    assert!(k_sys.factor(&k_sys.stage(&k_ws, k_ws.legs_of(0)[0])?.1).is_ok());

    let through_alg = |read_p: bool| {
        ns_body(|ns, cls| {
            let e = ns.state::<Dimensionless>("e", Admissible::finite());
            let (p, q) = (
                ns.algebraic::<Rate<Dimensionless>>("p", Admissible::finite()),
                ns.algebraic::<Rate<Dimensionless>>("q", Admissible::finite()),
            );
            let pays = ns.kernel(|mut k| {
                let f = k.algebraic(&q);
                k.finish(f, ns.every_mode(), cls)
            });
            ns.memory_rate(&e, pays);
            let q_law = ns.kernel(|mut k| {
                let own = k.algebraic(&q);
                let v = if read_p {
                    let h = k.algebraic(&p);
                    k.subtract(own, h)
                } else {
                    own
                };
                k.finish(v, ns.every_mode(), cls)
            });
            ns.residual(&q, q_law);
            let hold = ns.kernel(|mut k| {
                let st = k.state(&e);
                k.finish(st, ns.every_mode(), cls)
            });
            ns.closes(&p, hold);
            Ok(())
        })
    };
    let adm_b = through_alg(true)?;
    let mut a_pkt = ParameterPacket::periodic(ring_cycle()?);
    a_pkt.start_rest(&adm_b, |_| 0.0, "s")?;
    let a_sys = adm_b.initialization(
        adm_b.bind(a_pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let a_ws = a_sys.workspace();
    assert!(a_sys.evaluate(&a_ws)?.iter().all(|v| *v == 0.0));
    a_sys.admit(
        a_ws,
        MethodHistory::new(Digest::of_canonical(b"h"), SimTime::from_ns(0), vec![]),
    )?;
    assert_eq!(through_alg(false).err(), sing("p"));

    let two_hops = ns_body(|ns, cls| {
        let (e, f) = (
            ns.state::<Dimensionless>("e", Admissible::finite()),
            ns.state::<Dimensionless>("f", Admissible::finite()),
        );
        let p = ns.algebraic::<Rate<Dimensionless>>("p", Admissible::finite());
        let s = ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("s"), Admissible::positive());
        let fol = ns.kernel(|mut k| {
            let (sp, oth) = (k.parameter(&s), k.state(&f));
            let r = k.scale(sp, oth);
            k.finish(r, ns.every_mode(), cls)
        });
        ns.memory_rate(&e, fol);
        let pays = ns.kernel(|mut k| {
            let fl = k.algebraic(&p);
            k.finish(fl, ns.every_mode(), cls)
        });
        ns.memory_rate(&f, pays);
        let hold = ns.kernel(|mut k| {
            let st = k.state(&e);
            k.finish(st, ns.every_mode(), cls)
        });
        ns.closes(&p, hold);
        Ok(())
    });
    assert_eq!(two_hops.err(), sing("p"));
    Ok(())
}
