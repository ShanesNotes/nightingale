use ng_contract::*;

type Heart<'b> = FragmentBuilder<'b, Cardiovascular>;

fn name(local: &'static str) -> LawName {
    LawName { owner: "CV", local }
}
fn key(n: &'static str) -> ParameterKey {
    ParameterKey::new(n)
}
fn beat() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Beat, 100_000_000)
}
fn defect(out: Result<CompiledBody, AdmissionError>) -> Option<CompileDefect> {
    match out {
        Err(AdmissionError::Compile(d)) => Some(d),
        _ => None,
    }
}

fn two_vessels() -> Result<Schema, AdmissionError> {
    let z = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let (root, a, b) = (
        map.site::<TissueSite>("body", z()?),
        map.site::<VesselSegment>("a", z()?),
        map.site::<VesselSegment>("b", z()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    Schema::new(map.finish()?)
}

fn declared(
    f: impl for<'b> FnOnce(&mut Heart<'b>) -> Result<(), AdmissionError>,
) -> Result<CompiledBody, AdmissionError> {
    assemble(two_vessels()?, |mut b| {
        let (mut laws, ports) = b.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let flow = laws.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, laws.every_mode(), wave)
        });
        laws.transfer_along(&route, flow);
        f(&mut laws)?;
        b.add(laws.finish());
        b.compile()
    })
}

fn plain_rate<'b>(
    laws: &Heart<'b>,
) -> Result<PureKernel<'b, Cardiovascular, Rate<Dimensionless>>, AdmissionError> {
    let cls = beat()?;
    Ok(laws.kernel(|mut k| {
        let r = k.zero::<Rate<Dimensionless>>();
        k.finish(r, laws.every_mode(), cls)
    }))
}

fn forced(laws: &mut Heart<'_>, nm: &'static str, cls: RateClass) -> Result<(), AdmissionError> {
    let wobble = laws.forcing(nm, key("fixture.t"), key("fixture.a"));
    let slot = laws.state::<Dimensionless>("memory", Admissible::finite());
    let rate = laws.kernel(|mut k| {
        let (z, v) = (k.zero::<Rate<Dimensionless>>(), k.forcing(&wobble));
        let r = k.scale(z, v);
        k.finish(r, laws.every_mode(), cls)
    });
    laws.memory_rate(&slot, rate);
    Ok(())
}

fn hazard_body(extra: impl for<'b> FnOnce(&mut Heart<'b>) -> Result<(), AdmissionError>) -> CompiledBody {
    declared(|laws| {
        let dice = laws.stream("dice");
        let intg = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
        let [a, b] = laws.modes("rhythm", ["a", "b"]);
        laws.hazard(HazardGuard::new(&intg, &dice, a.to(&b)?));
        let r = plain_rate(laws)?;
        laws.memory_rate(&intg, r);
        extra(laws)
    })
    .unwrap()
}

fn bound_rate(
    rate: impl for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Cardiovascular>,
        &Parameter<'b, Cardiovascular, Pressure>,
    ) -> Expr<'b, 'k, Cardiovascular, Rate<Dimensionless>>,
) -> Option<AdmissionError> {
    declared(|laws| {
        let p = laws.parameter::<Pressure>(key("fixture.p"), Admissible::positive());
        let sl = laws.state::<Dimensionless>("memory", Admissible::finite());
        let cls = beat()?;
        let kr = laws.kernel(|mut k| {
            let v = rate(&mut k, &p);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.memory_rate(&sl, kr);
        Ok(())
    })
    .unwrap()
    .bind(ParameterPacket::<SyntheticFixture>::new())
    .err()
}

#[test]
fn stream_forcing_hazard_compile_defects_and_unbacked_constants() {
    assert_eq!(
        defect(declared(|l| {
            let _ = l.stream("dice");
            Ok(())
        })),
        Some(CompileDefect::UndrawnStream { stream: name("dice") })
    );
    assert_eq!(
        defect(declared(|l| {
            let _ = l.forcing("wobble", key("fixture.t"), key("fixture.a"));
            Ok(())
        })),
        Some(CompileDefect::UnreadForcing {
            forcing: name("wobble")
        })
    );
    assert_eq!(
        defect(declared(|l| {
            let dice = l.stream("dice");
            let (f, s) = (
                l.state::<Dimensionless>("first", Admissible::nonnegative()),
                l.state::<Dimensionless>("second", Admissible::nonnegative()),
            );
            let [a, b] = l.modes("rhythm", ["a", "b"]);
            l.hazard(HazardGuard::new(&f, &dice, a.to(&b)?));
            l.hazard(HazardGuard::new(&s, &dice, b.to(&a)?));
            let (r1, r2) = (plain_rate(l)?, plain_rate(l)?);
            l.memory_rate(&f, r1);
            l.memory_rate(&s, r2);
            Ok(())
        })),
        Some(CompileDefect::SecondGuardOnStream { stream: name("dice") })
    );
    assert_eq!(
        defect(declared(|l| {
            let (d1, d2) = (l.stream("dice"), l.stream("more dice"));
            let intg = l.state::<Dimensionless>("integral", Admissible::nonnegative());
            let [a, b] = l.modes("rhythm", ["a", "b"]);
            l.hazard(HazardGuard::new(&intg, &d1, a.to(&b)?));
            l.hazard(HazardGuard::new(&intg, &d2, b.to(&a)?));
            let r = plain_rate(l)?;
            l.memory_rate(&intg, r);
            Ok(())
        })),
        Some(CompileDefect::SecondGuardOnIntegral {
            integral: name("integral")
        })
    );
    for dom in [
        Admissible::positive(),
        Admissible::unit_interval(),
        Admissible::finite(),
    ] {
        assert_eq!(
            defect(declared(|l| {
                let dice = l.stream("dice");
                let intg = l.state::<Dimensionless>("integral", dom);
                let [a, b] = l.modes("rhythm", ["a", "b"]);
                l.hazard(HazardGuard::new(&intg, &dice, a.to(&b)?));
                let r = plain_rate(l)?;
                l.memory_rate(&intg, r);
                Ok(())
            })),
            Some(CompileDefect::HazardSet {
                integral: name("integral")
            })
        );
    }
    assert_eq!(
        defect(declared(|l| {
            let _ = l.stream("twice");
            let sl = l.state::<Dimensionless>("twice", Admissible::finite());
            let r = plain_rate(l)?;
            l.memory_rate(&sl, r);
            Ok(())
        })),
        Some(CompileDefect::NamedTwice { law: name("twice") })
    );
    assert_eq!(
        defect(declared(|l| forced(l, "memory", beat()?))),
        Some(CompileDefect::NamedTwice { law: name("memory") })
    );

    let refused = Some(AdmissionError::UnbackedConstant { law: name("memory") });
    assert_eq!(
        bound_rate(|k, _| {
            let (z, n) = (k.zero::<Dimensionless>(), k.zero::<Rate<Dimensionless>>());
            let o = k.exp(z);
            k.scale(n, o)
        }),
        refused
    );
    assert_eq!(
        bound_rate(|k, _| {
            let (z, n) = (k.zero::<Dimensionless>(), k.zero::<Rate<Dimensionless>>());
            let h = k.logistic(z);
            k.scale(n, h)
        }),
        refused
    );
    assert_eq!(
        bound_rate(|k, _| {
            let (a, b, n) = (
                k.zero::<Dimensionless>(),
                k.zero::<Dimensionless>(),
                k.zero::<Rate<Dimensionless>>(),
            );
            let sm = k.add(a, b);
            let o = k.exp(sm);
            k.scale(n, o)
        }),
        refused
    );
    assert_eq!(
        bound_rate(|k, p| {
            let (a, b, n) = (k.parameter(p), k.parameter(p), k.zero::<Rate<Dimensionless>>());
            let q = k.divide(a, b);
            let o = k.as_dimension::<_, Dimensionless>(q);
            k.scale(n, o)
        }),
        refused
    );
    assert_eq!(
        bound_rate(|k, p| {
            let (a, b, c, d, n) = (
                k.parameter(p),
                k.parameter(p),
                k.parameter(p),
                k.parameter(p),
                k.zero::<Rate<Dimensionless>>(),
            );
            let (gap, wid) = (k.subtract(a, b), k.add(c, d));
            let q = k.divide(gap, wid);
            let rd = k.as_dimension::<_, Dimensionless>(q);
            let gr = k.exp(rd);
            k.scale(n, gr)
        }),
        Some(AdmissionError::UnboundParameter {
            key: key("fixture.p"),
            binding: Binding::Body,
        })
    );
}

#[test]
fn start_mode_validation_algebraic_mode_refusals_and_forcing_model_hash() {
    let body = hazard_body(|_| Ok(()));
    let var = name("rhythm");
    assert_eq!(
        body.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::MissingStartMode { variable: var.into() })
    );
    let mut wrong = ParameterPacket::<SyntheticFixture>::new();
    wrong.start_mode(var, "c", "s").unwrap();
    assert_eq!(
        body.bind(wrong).err(),
        Some(AdmissionError::UnknownStartMode {
            variable: var.into(),
            value: "c",
        })
    );
    let mut oth = ParameterPacket::<SyntheticFixture>::new();
    oth.start_mode(var, "a", "s").unwrap();
    let unk = name("no such variable");
    oth.start_mode(unk, "a", "s").unwrap();
    assert_eq!(
        body.bind(oth).err(),
        Some(AdmissionError::UnknownStartMode {
            variable: unk.into(),
            value: "a",
        })
    );
    let mut twice = ParameterPacket::<SyntheticFixture>::new();
    twice.start_mode(var, "a", "s").unwrap();
    assert_eq!(
        twice.start_mode(var, "b", "s").err(),
        Some(AdmissionError::DuplicateStartMode { variable: var.into() })
    );

    let plain_g = hazard_body(|l| {
        let [sh, op] = l.modes("valve", ["shut", "open"]);
        let cls = beat()?;
        let hd = l.kernel(|mut k| {
            let z = k.zero::<Pressure>();
            k.finish(z, sh.only(), cls)
        });
        l.event(Guard::new(hd, Crossing::Rising, sh.to(&op)?));
        Ok(())
    });
    assert!(matches!(
        plain_g.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::MissingStartMode { .. })
    ));

    let mode_sel = hazard_body(|l| {
        let [off, on] = l.modes("valve", ["off", "on"]);
        let held = l.algebraic::<Dimensionless>("held", Admissible::finite());
        let cls = beat()?;
        for holds in [off.only(), on.only()] {
            let res = l.kernel(|mut k| {
                let s = k.algebraic(&held);
                k.finish(s, holds, cls)
            });
            l.residual(&held, res);
        }
        let hd = l.kernel(|mut k| {
            let z = k.zero::<Pressure>();
            k.finish(z, off.only(), cls)
        });
        l.event(Guard::new(hd, Crossing::Rising, off.to(&on)?));
        Ok(())
    });
    assert_eq!(
        mode_sel.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::ModesNotYetRun {
            variable: name("valve").into(),
        })
    );

    let reads_rst = hazard_body(|l| {
        let [off, on] = l.modes("valve", ["off", "on"]);
        let fl = l.state::<Dimensionless>("flow", Admissible::finite());
        let held = l.algebraic::<Dimensionless>("held", Admissible::finite());
        let cls = beat()?;
        let st = plain_rate(l)?;
        l.memory_rate(&fl, st);
        let res = l.kernel(|mut k| {
            let (s, r) = (k.algebraic(&held), k.state(&fl));
            let g = k.subtract(s, r);
            k.finish(g, l.every_mode(), cls)
        });
        l.residual(&held, res);
        let hd = l.kernel(|mut k| {
            let z = k.zero::<Pressure>();
            k.finish(z, off.only(), cls)
        });
        l.event(Guard::new(hd, Crossing::Rising, off.to(&on)?).resetting(&fl));
        Ok(())
    });
    assert_eq!(
        reads_rst.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::ModesNotYetRun {
            variable: name("valve").into(),
        })
    );

    let reads_int = hazard_body(|l| {
        let dice = l.stream("d2");
        let intg = l.state::<Dimensionless>("i2", Admissible::nonnegative());
        let [a, b] = l.modes("r2", ["a", "b"]);
        l.hazard(HazardGuard::new(&intg, &dice, a.to(&b)?));
        let r = plain_rate(l)?;
        l.memory_rate(&intg, r);
        let held = l.algebraic::<Dimensionless>("held", Admissible::finite());
        let cls = beat()?;
        let res = l.kernel(|mut k| {
            let (s, rd) = (k.algebraic(&held), k.state(&intg));
            let g = k.subtract(s, rd);
            k.finish(g, l.every_mode(), cls)
        });
        l.residual(&held, res);
        Ok(())
    });
    assert_eq!(
        reads_int.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::ModesNotYetRun {
            variable: name("r2").into(),
        })
    );

    let alg_indep = hazard_body(|l| {
        let held = l.algebraic::<Dimensionless>("held", Admissible::finite());
        let cls = beat()?;
        let res = l.kernel(|mut k| {
            let s = k.algebraic(&held);
            k.finish(s, l.every_mode(), cls)
        });
        l.residual(&held, res);
        Ok(())
    });
    assert!(matches!(
        alg_indep.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::MissingStartMode { .. })
    ));

    let (c1, c2) = (
        RateClass::new(RateBand::Beat, 100_000_000).unwrap(),
        RateClass::new(RateBand::Beat, 200_000_000).unwrap(),
    );
    let h_of =
        |f: &dyn Fn(&mut Heart<'_>) -> Result<(), AdmissionError>| declared(|l| f(l)).unwrap().model_hash();
    let base = h_of(&|l| forced(l, "wobble", c1));
    assert_eq!(base, h_of(&|l| forced(l, "wobble", c1)));
    assert!(base != h_of(&|l| forced(l, "another wobble", c1)) && base != h_of(&|l| forced(l, "wobble", c2)));
    let dice_h = |nm: &'static str| {
        declared(move |l| {
            let d = l.stream(nm);
            let intg = l.state::<Dimensionless>("integral", Admissible::nonnegative());
            let [a, b] = l.modes("rhythm", ["a", "b"]);
            l.hazard(HazardGuard::new(&intg, &d, a.to(&b)?));
            let r = plain_rate(l)?;
            l.memory_rate(&intg, r);
            Ok(())
        })
        .unwrap()
        .model_hash()
    };
    assert_ne!(dice_h("dice"), dice_h("other dice"));
}
