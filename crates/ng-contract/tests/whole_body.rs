use ng_contract::*;

fn schema() -> Result<Schema, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>(
        "body",
        Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?),
    );
    Schema::new(map.finish()?)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    None,
    UnattachedSlot,
    UnclosedAlgebraicSlot,
    SecondEveryModeRate,
    LawOnSecondVariable,
    UncoveredValue,
    GuardInOtherValue,
    UnaddedFragment,
    SlotNamedTwice,
    ModeVariableNamedLikeSlot,
    ParameterRedimensioned,
    ParameterResetToOtherSet,
    ParameterRepeated,
    NoModeValues,
    RepeatedModeValue,
    ResidualWithoutUnknown,
    ScopeIssuedTwice,
    TransitionToSameValue,
    TransitionToOtherVariable,
    ZeroRateInterval,
    ReversedValidityRange,
}

fn body(defect: Defect) -> Result<CompiledBody, AdmissionError> {
    assemble(schema()?, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        if defect == Defect::ScopeIssuedTwice {
            body.nervous()?;
        }
        let interval = if defect == Defect::ZeroRateInterval {
            0
        } else {
            1_000_000_000
        };
        let reflex = RateClass::new(RateBand::Reflex, interval)?;
        let target =
            laws.parameter::<Dimensionless>(ParameterKey::new("ns.target"), Admissible::unit_interval());
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::nonnegative());
        let reference = laws.parameter::<Pressure>(ParameterKey::new("ns.pressure"), Admissible::finite());
        let filter = laws.state::<Dimensionless>("filter", Admissible::unit_interval());
        let gate = laws.state::<Dimensionless>("gate", Admissible::unit_interval());
        let pressure = laws.algebraic::<Pressure>("pressure", Admissible::finite());
        let [on, off] = laws.modes("switch", ["on", "off"]);
        let valve = matches!(
            defect,
            Defect::LawOnSecondVariable | Defect::TransitionToOtherVariable
        )
        .then(|| laws.modes("valve", ["shut", "open"]));
        match defect {
            Defect::UnattachedSlot => {
                laws.state::<Dimensionless>("unattached", Admissible::finite());
            }
            Defect::UnclosedAlgebraicSlot => {
                laws.algebraic::<Pressure>("unclosed", Admissible::finite());
            }
            Defect::SlotNamedTwice => {
                laws.state::<Dimensionless>("filter", Admissible::finite());
            }
            Defect::ModeVariableNamedLikeSlot => {
                laws.modes("filter", ["low", "high"]);
            }
            Defect::ParameterRedimensioned => {
                laws.parameter::<Pressure>(ParameterKey::new("ns.target"), Admissible::unit_interval());
            }
            Defect::ParameterResetToOtherSet => {
                laws.parameter::<Dimensionless>(ParameterKey::new("ns.target"), Admissible::finite());
            }
            Defect::ParameterRepeated => {
                laws.parameter::<Dimensionless>(ParameterKey::new("ns.target"), Admissible::unit_interval());
            }
            Defect::NoModeValues => {
                laws.modes("empty", []);
            }
            Defect::RepeatedModeValue => {
                laws.modes("twice", ["level", "level"]);
            }
            _ => {}
        }
        let transition = match (defect, &valve) {
            (Defect::TransitionToSameValue, _) => on.to(&on)?,
            (Defect::TransitionToOtherVariable, Some([_, open])) => on.to(open)?,
            _ => on.to(&off)?,
        };
        let relax = |modes| {
            laws.kernel(|mut k| {
                let (toward, now, pace) = (k.parameter(&target), k.state(&filter), k.parameter(&speed));
                let rate = k.relax(toward, now, pace);
                k.finish(rate, modes, reflex)
            })
        };
        let still = |modes| {
            laws.kernel(|mut k| {
                let zero = k.zero::<Rate<Dimensionless>>();
                k.finish(zero, modes, reflex)
            })
        };
        let gap = |modes| {
            laws.kernel(|mut k| {
                let (actual, wanted) = (k.algebraic(&pressure), k.parameter(&reference));
                let diff = k.subtract(actual, wanted);
                k.finish(diff, modes, reflex)
            })
        };
        let rate = relax(laws.every_mode());
        let again = (defect == Defect::SecondEveryModeRate).then(|| relax(laws.every_mode()));
        let when_on = still(on.only());
        let when_off = (defect != Defect::UncoveredValue).then(|| still(off.only()));
        let when_shut = valve
            .as_ref()
            .filter(|_| defect == Defect::LawOnSecondVariable)
            .map(|[shut, _]| still(shut.only()));
        let residual = if defect == Defect::ResidualWithoutUnknown {
            laws.kernel(|mut k| {
                let zero = k.zero::<Pressure>();
                k.finish(zero, laws.every_mode(), reflex)
            })
        } else {
            gap(laws.every_mode())
        };
        let head = gap(if defect == Defect::GuardInOtherValue {
            off.only()
        } else {
            on.only()
        });
        let (lo, hi) = if defect == Defect::ReversedValidityRange {
            (1.0, -1.0)
        } else {
            (-1.0, 1.0)
        };
        laws.validity(
            &rate,
            ValidityRange::new(Measure::new(lo)?, Measure::new(hi)?, Basis::Fixture("synthetic"))?,
        );
        laws.memory_rate(&filter, rate);
        for r in [Some(when_on), when_off, when_shut].into_iter().flatten() {
            laws.memory_rate(&gate, r);
        }
        if let Some(r) = again {
            laws.memory_rate(&filter, r);
        }
        laws.residual(&pressure, residual);
        laws.event(Guard::new(head, Crossing::Rising, transition));
        if defect != Defect::UnaddedFragment {
            body.add(laws.finish());
        }
        body.compile()
    })
}

fn named(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}

fn blocks(compiled: &CompiledBody) -> Vec<(Vec<usize>, Vec<usize>, RateBand)> {
    compiled
        .blocks()
        .iter()
        .map(|b| {
            (
                b.rows().iter().map(|r| r.index()).collect(),
                b.unknowns().iter().map(|u| u.index()).collect(),
                b.rate_class().band(),
            )
        })
        .collect()
}

#[test]
fn valid_whole_body_layout_parameters_and_sparsity() -> Result<(), AdmissionError> {
    let compiled = body(Defect::None)?;
    let kinds: Vec<RowKind> = compiled.rows().iter().map(Row::kind).collect();
    assert_eq!(
        kinds,
        [
            RowKind::Memory(named("filter").into()),
            RowKind::Memory(named("gate").into()),
            RowKind::Algebraic(named("pressure").into()),
        ]
    );
    let row_unknowns: Vec<usize> = compiled.rows().iter().map(|r| r.unknown().index()).collect();
    assert_eq!(row_unknowns, [0, 1, 2]);
    let sets: Vec<AdmissibleSet> = compiled.rows().iter().map(Row::admissible).collect();
    assert_eq!(
        sets,
        [
            AdmissibleSet::UnitInterval,
            AdmissibleSet::UnitInterval,
            AdmissibleSet::Finite
        ]
    );

    assert_eq!(compiled.programs().len(), 4);
    let row_idx = |t: Target| match t {
        Target::Row(r) => Some(r.index()),
        Target::Column(_) => None,
    };
    let placed: Vec<_> = compiled
        .instances()
        .iter()
        .map(|i| (i.program().index(), i.context(), row_idx(i.target())))
        .collect();
    assert_eq!(
        placed,
        [
            (0, Context::Body, Some(0)),
            (1, Context::Body, Some(1)),
            (2, Context::Body, Some(1)),
            (3, Context::Body, Some(2)),
        ]
    );

    let slots: Vec<_> = compiled
        .parameters()
        .iter()
        .map(|s| (s.key(), s.binding(), s.default_binding(), s.admissible()))
        .collect();
    assert_eq!(
        slots,
        [
            (
                ParameterKey::new("ns.pressure"),
                Binding::Body,
                None,
                AdmissibleSet::Finite
            ),
            (
                ParameterKey::new("ns.speed"),
                Binding::Body,
                None,
                AdmissibleSet::Nonnegative
            ),
            (
                ParameterKey::new("ns.target"),
                Binding::Body,
                None,
                AdmissibleSet::UnitInterval
            ),
        ]
    );
    let filter_keys: Vec<_> = compiled.instances()[0]
        .parameters()
        .iter()
        .map(|id| compiled.parameters()[id.index()].key())
        .collect();
    assert_eq!(
        filter_keys,
        [ParameterKey::new("ns.target"), ParameterKey::new("ns.speed")]
    );

    let sparsity = compiled.sparsity();
    assert_eq!(sparsity.row_offsets(), [0, 1, 2, 3]);
    let sp_unknowns: Vec<usize> = sparsity.unknowns().iter().map(|u| u.index()).collect();
    assert_eq!(sp_unknowns, [0, 1, 2]);

    let repeated = body(Defect::ParameterRepeated)?;
    assert_eq!(repeated.parameters().len(), 3);
    assert_eq!(repeated.model_hash(), compiled.model_hash());
    Ok(())
}

#[test]
fn whole_body_defect_table() {
    let mode = |variable, value| Predicate::Only(ModeValue { variable, value });
    let on = ModeValue {
        variable: "switch",
        value: "on",
    };
    let open = ModeValue {
        variable: "valve",
        value: "open",
    };
    let off = ModeValue {
        variable: "switch",
        value: "off",
    };
    let cases: &[(Defect, AdmissionError)] = &[
        (
            Defect::UnattachedSlot,
            AdmissionError::Compile(CompileDefect::OmittedLaw {
                law: named("unattached"),
            }),
        ),
        (
            Defect::UnclosedAlgebraicSlot,
            AdmissionError::Compile(CompileDefect::OmittedLaw {
                law: named("unclosed"),
            }),
        ),
        (
            Defect::SecondEveryModeRate,
            AdmissionError::Compile(CompileDefect::SecondOwner {
                law: named("filter"),
                first: Predicate::EveryMode,
                second: Predicate::EveryMode,
            }),
        ),
        (
            Defect::LawOnSecondVariable,
            AdmissionError::Compile(CompileDefect::SecondOwner {
                law: named("gate"),
                first: mode("switch", "off"),
                second: mode("valve", "shut"),
            }),
        ),
        (
            Defect::UncoveredValue,
            AdmissionError::Compile(CompileDefect::UncoveredMode {
                law: named("gate"),
                mode: off,
            }),
        ),
        (
            Defect::GuardInOtherValue,
            AdmissionError::Compile(CompileDefect::GuardOutsideMode {
                variable: named("switch"),
                leaves: "on",
            }),
        ),
        (
            Defect::UnaddedFragment,
            AdmissionError::Compile(CompileDefect::MissingFragment { owner: "NS" }),
        ),
        (
            Defect::SlotNamedTwice,
            AdmissionError::Compile(CompileDefect::NamedTwice { law: named("filter") }),
        ),
        (
            Defect::ModeVariableNamedLikeSlot,
            AdmissionError::Compile(CompileDefect::NamedTwice { law: named("filter") }),
        ),
        (
            Defect::ParameterRedimensioned,
            AdmissionError::Compile(CompileDefect::ParameterConflict {
                key: ParameterKey::new("ns.target"),
            }),
        ),
        (
            Defect::ParameterResetToOtherSet,
            AdmissionError::Compile(CompileDefect::ParameterConflict {
                key: ParameterKey::new("ns.target"),
            }),
        ),
        (
            Defect::NoModeValues,
            AdmissionError::Compile(CompileDefect::BadModeVariable {
                variable: named("empty"),
            }),
        ),
        (
            Defect::RepeatedModeValue,
            AdmissionError::Compile(CompileDefect::BadModeVariable {
                variable: named("twice"),
            }),
        ),
        (
            Defect::ResidualWithoutUnknown,
            AdmissionError::Compile(CompileDefect::StructuralSingularity {
                law: named("pressure"),
            }),
        ),
        (
            Defect::ScopeIssuedTwice,
            AdmissionError::ScopeIssuedTwice { owner: "NS" },
        ),
        (
            Defect::TransitionToSameValue,
            AdmissionError::InvalidTransition { from: on, to: on },
        ),
        (
            Defect::TransitionToOtherVariable,
            AdmissionError::InvalidTransition { from: on, to: open },
        ),
        (Defect::ZeroRateInterval, AdmissionError::ZeroRateInterval),
        (
            Defect::ReversedValidityRange,
            AdmissionError::ReversedValidityRange,
        ),
    ];
    for &(defect, ref expected) in cases {
        let actual = body(defect).map(|c| c.model_hash());
        assert_eq!(actual.as_ref(), Err(expected), "defect {defect:?}");
    }
}

#[test]
fn block_ordering_matching_volume_guard_and_mode_singularity() -> Result<(), AdmissionError> {
    let ordered = assemble(schema()?, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let reflex = RateClass::new(RateBand::Reflex, 3_600_000_000_000)?;
        let hours = RateClass::new(RateBand::Hours, 3_600_000_000_000)?;
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::nonnegative());
        let follower = laws.state::<Dimensionless>("follower", Admissible::finite());
        let leader = laws.state::<Dimensionless>("leader", Admissible::finite());
        let follow = laws.kernel(|mut k| {
            let (toward, now, pace) = (k.state(&leader), k.state(&follower), k.parameter(&speed));
            let rate = k.relax(toward, now, pace);
            k.finish(rate, laws.every_mode(), reflex)
        });
        let rest = laws.kernel(|mut k| {
            let zero = k.zero::<Rate<Dimensionless>>();
            k.finish(zero, laws.every_mode(), hours)
        });
        laws.memory_rate(&follower, follow);
        laws.memory_rate(&leader, rest);
        body.add(laws.finish());
        body.compile()
    })?;
    assert_eq!(
        blocks(&ordered),
        [
            (vec![1], vec![1], RateBand::Hours),
            (vec![0], vec![0], RateBand::Reflex)
        ]
    );

    let matched = assemble(schema()?, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let level = laws.parameter::<Pressure>(ParameterKey::new("ns.level"), Admissible::finite());
        let p = laws.algebraic::<Pressure>("p", Admissible::finite());
        let q = laws.algebraic::<Pressure>("q", Admissible::finite());
        let closes_q = laws.kernel(|mut k| {
            let (qv, lv) = (k.algebraic(&q), k.parameter(&level));
            let gap = k.subtract(qv, lv);
            k.finish(gap, laws.every_mode(), wave)
        });
        let ties_p = laws.kernel(|mut k| {
            let (pv, qv) = (k.algebraic(&p), k.algebraic(&q));
            let gap = k.subtract(pv, qv);
            k.finish(gap, laws.every_mode(), wave)
        });
        laws.residual(&p, closes_q);
        laws.residual(&q, ties_p);
        body.add(laws.finish());
        body.compile()
    })?;
    let unknowns: Vec<usize> = matched.sparsity().unknowns().iter().map(|u| u.index()).collect();
    assert_eq!(
        (matched.sparsity().row_offsets(), &unknowns[..]),
        (&[0, 1, 3][..], &[1, 0, 1][..])
    );
    assert_eq!(
        blocks(&matched),
        [
            (vec![0], vec![1], RateBand::Wave),
            (vec![1], vec![0], RateBand::Wave)
        ]
    );

    let volume_guard = |pv: bool| -> Result<CompiledBody, AdmissionError> {
        let mut s = schema()?;
        if pv {
            s.partial_volume(Measure::new(1.0)?)?;
        }
        assemble(s, |mut body| {
            let (mut laws, _ports) = body.nervous()?.parts();
            let held = laws.parameter::<Water>(ParameterKey::new("ns.held"), Admissible::nonnegative());
            let [low, high] = laws.modes("level", ["low", "high"]);
            let reflex = RateClass::new(RateBand::Reflex, 3_600_000_000_000)?;
            let zero = laws.kernel(|mut k| {
                let amount = k.parameter(&held);
                let vol = k.volume(amount);
                k.finish(vol, low.only(), reflex)
            });
            laws.event(Guard::new(zero, Crossing::Rising, low.to(&high)?));
            body.add(laws.finish());
            body.compile()
        })
    };
    assert_eq!(
        volume_guard(false).map(|c| c.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::MissingPartialVolume {
            law: named("level")
        }))
    );
    volume_guard(true)?;

    let singular_off = assemble(schema()?, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let level = laws.parameter::<Pressure>(ParameterKey::new("ns.level"), Admissible::finite());
        let p = laws.algebraic::<Pressure>("p", Admissible::finite());
        let q = laws.algebraic::<Pressure>("q", Admissible::finite());
        let [off, on] = laws.modes("switch", ["off", "on"]);
        let closes_p = laws.kernel(|mut k| {
            let (pv, lv) = (k.algebraic(&p), k.parameter(&level));
            let gap = k.subtract(pv, lv);
            k.finish(gap, laws.every_mode(), wave)
        });
        let off_reads_p = laws.kernel(|mut k| {
            let (pv, lv) = (k.algebraic(&p), k.parameter(&level));
            let gap = k.subtract(pv, lv);
            k.finish(gap, off.only(), wave)
        });
        let on_reads_q = laws.kernel(|mut k| {
            let (qv, lv) = (k.algebraic(&q), k.parameter(&level));
            let gap = k.subtract(qv, lv);
            k.finish(gap, on.only(), wave)
        });
        laws.residual(&p, closes_p);
        laws.residual(&q, off_reads_p);
        laws.residual(&q, on_reads_q);
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(
        singular_off.map(|c| c.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::StructuralSingularity {
            law: named("q")
        }))
    );

    let uncovered_order = assemble(schema()?, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let reflex = RateClass::new(RateBand::Reflex, 3_600_000_000_000)?;
        let filter = laws.state::<Dimensionless>("filter", Admissible::unit_interval());
        let [_c, b, _a] = laws.modes("phase", ["c", "b", "a"]);
        let still = laws.kernel(|mut k| {
            let zero = k.zero::<Rate<Dimensionless>>();
            k.finish(zero, b.only(), reflex)
        });
        laws.memory_rate(&filter, still);
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(
        uncovered_order.map(|c| c.model_hash()),
        Err(AdmissionError::Compile(CompileDefect::UncoveredMode {
            law: named("filter"),
            mode: ModeValue {
                variable: "phase",
                value: "a"
            },
        }))
    );
    Ok(())
}
