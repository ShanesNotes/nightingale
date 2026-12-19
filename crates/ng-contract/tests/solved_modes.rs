use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;
const HOUR: u64 = 3_600 * SECOND;

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

#[derive(Clone, Copy)]
enum Stated {
    Clock(u64),
    Sleep(Sleep),
    Room,
    Void,
}
impl Stated {
    fn input(self) -> BoundaryInput {
        match self {
            Stated::Clock(since_midnight_ns) => BoundaryInput::Clock(Clock { since_midnight_ns }),
            Stated::Sleep(sleep) => BoundaryInput::Sleep(sleep),
            Stated::Room => BoundaryInput::Room(Room {
                air: measure(301.0),
                radiant: measure(302.0),
                humidity: measure(0.3),
                air_speed: measure(4.0),
                pressure: measure(750.0),
                oxygen: measure(0.2),
                carbon_dioxide: measure(0.05),
                clothing: measure(0.7),
            }),
            Stated::Void => BoundaryInput::Void(Gate::Open),
        }
    }
}

fn over_itself<'b, 'k, O, U>(
    k: &mut Kernel<'b, 'k, O>,
    read: fn(&mut Kernel<'b, 'k, O>) -> Expr<'b, 'k, O, U>,
) -> Expr<'b, 'k, O, Dimensionless>
where
    Quotient<U, U>: SameDimension<Dimensionless>,
{
    let value = read(k);
    let ratio = k.divide(value, value);
    k.as_dimension(ratio)
}

/// Each match names every input, so a new `Lasting` does not compile until it has a row here. Each row states its
/// input above zero, so a threshold it scales leaves a guard armed at rest uncrossed.
macro_rules! lasting_inputs {
    ($k:ident; $($input:ident: $read:expr, $stated:expr;)*) => {
        const EVERY: &[Lasting] = &[$(Lasting::$input),*];
        fn read<'b, 'k, O>($k: &mut Kernel<'b, 'k, O>, input: Lasting) -> Expr<'b, 'k, O, Dimensionless> {
            match input {
                $(Lasting::$input => $read,)*
            }
        }
        fn stating(input: Lasting) -> Stated {
            match input {
                $(Lasting::$input => $stated,)*
            }
        }
    };
}
lasting_inputs! { k;
    ClockCosine: k.clock().0, Stated::Clock(5 * HOUR);
    ClockSine: k.clock().1, Stated::Clock(5 * HOUR);
    Sleep: k.asleep(), Stated::Sleep(Sleep::Nrem);
    AirTemperature: over_itself(k, Kernel::room_air), Stated::Room;
    RadiantTemperature: over_itself(k, Kernel::room_radiant), Stated::Room;
    Humidity: k.room_humidity(), Stated::Room;
    AirSpeed: k.room_air_speed(), Stated::Room;
    Pressure: over_itself(k, Kernel::room_pressure), Stated::Room;
    InspiredOxygen: k.inspired_oxygen(), Stated::Room;
    InspiredCarbonDioxide: k.inspired_carbon_dioxide(), Stated::Room;
    Clothing: k.clothing(), Stated::Room;
    Void: k.voiding(), Stated::Void;
}

fn scaled<'b, 'k, O>(
    k: &mut Kernel<'b, 'k, O>,
    threshold: Expr<'b, 'k, O, Dimensionless>,
    by: Option<Lasting>,
) -> Expr<'b, 'k, O, Dimensionless> {
    let Some(input) = by else {
        return threshold;
    };
    let value = read(k, input);
    k.scale(threshold, value)
}

#[derive(Clone, Copy)]
struct Reads {
    entering: Option<Lasting>,
    leaving: Option<Lasting>,
}

fn reading() -> RowKind {
    RowKind::Algebraic(
        LawName {
            owner: "Boundary",
            local: "reading",
        }
        .into(),
    )
}

fn body() -> Result<CompiledBody, AdmissionError> {
    switching_body(false)
}

fn switching_body(sleep_scales_return_threshold: bool) -> Result<CompiledBody, AdmissionError> {
    body_reading(Reads {
        entering: None,
        leaving: sleep_scales_return_threshold.then_some(Lasting::Sleep),
    })
}

fn body_reading(reads: Reads) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let origin = Position::new(measure(0.0), measure(0.0), measure(0.0));
    let site = map.site::<TissueSite>("body", origin).id();
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Energy>(site, Space::Thermal)?;
    schema.boundary::<Energy>("heat", BoundaryDirection::OutOfBody, site, Space::Thermal)?;
    assemble(schema, |mut assembly| {
        let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
        let (mut ns, _) = assembly.nervous()?.parts();
        let x = ns.state::<Dimensionless>("x", Admissible::finite());
        let threshold = ns.parameter::<Dimensionless>(ParameterKey::new("threshold"), Admissible::positive());
        let speed = ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("speed"), Admissible::positive());
        let [a, b] = ns.modes("switch", ["a", "b"]);
        for (mode, doubled) in [(&a, false), (&b, true)] {
            let rate = ns.kernel(|mut k| {
                let (zero, current, speed) = (k.zero(), k.state(&x), k.parameter(&speed));
                let rate = k.relax(zero, current, speed);
                let rate = if doubled { k.add(rate, rate) } else { rate };
                k.finish(rate, mode.only(), class)
            });
            ns.memory_rate(&x, rate);
        }
        let entering = ns.kernel(|mut k| {
            let (value, threshold) = (k.state(&x), k.parameter(&threshold));
            let threshold = scaled(&mut k, threshold, reads.entering);
            let gap = k.subtract(value, threshold);
            k.finish(gap, a.only(), class)
        });
        ns.event(Guard::new(entering, Crossing::Rising, a.to(&b)?));
        let leaving = ns.kernel(|mut k| {
            let (zero, value, threshold) = (k.zero(), k.state(&x), k.parameter(&threshold));
            let threshold = scaled(&mut k, threshold, reads.leaving);
            let negative = k.subtract(zero, value);
            let gap = k.subtract(negative, threshold);
            k.finish(gap, b.only(), class)
        });
        ns.event(Guard::new(leaving, Crossing::Rising, b.to(&a)?));
        assembly.add(ns.finish());
        let (mut bd, ports) = assembly.boundary()?.parts();
        let route = ports.route::<Energy>("heat")?.route;
        let reading = bd.algebraic::<Energy>("reading", Admissible::finite());
        let level = bd.parameter::<Energy>(ParameterKey::new("level"), Admissible::finite());
        let speed =
            bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("heat speed"), Admissible::positive());
        let rate = bd.kernel(|mut k| {
            let (amount, level, speed) = (
                k.read(&route.amount::<Energy>()),
                k.parameter(&level),
                k.parameter(&speed),
            );
            let rate = k.relax(amount, level, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        bd.transfer(Transfer::new(&route, rate));
        let residual = bd.kernel(|mut k| {
            let (read, amount) = (k.algebraic(&reading), k.read(&route.amount::<Energy>()));
            let residual = k.subtract(read, amount);
            k.finish(residual, bd.every_mode(), class)
        });
        bd.residual(&reading, residual);
        assembly.add(bd.finish());
        assembly.compile()
    })
}

#[derive(Clone, Copy)]
struct Start {
    moment_ns: u64,
    through_b: bool,
    start_up: bool,
    fit_up: bool,
    history: &'static [u8],
    stated: Option<Stated>,
    instant: bool,
    mode: &'static str,
    x: f64,
}
const BASE: Start = Start {
    moment_ns: 0,
    through_b: false,
    start_up: false,
    fit_up: false,
    history: b"one history",
    stated: None,
    instant: false,
    mode: "a",
    x: 0.0,
};

fn stated_id() -> InputId {
    InputId::new(Digest::of_canonical(b"stated"))
}

fn system(body: &CompiledBody, start: Start) -> Result<InitializationSystem<'_>, InitializationFailure> {
    let period = NonZeroU64::new(2_000_000_000).expect("not zero");
    let cycle = Cycle::new(period, NonZeroU32::new(2).expect("not zero"))?;
    let mut packet = if start.instant {
        ParameterPacket::new()
    } else {
        ParameterPacket::periodic(cycle)
    };
    packet.within(ErrorScales::uniform(measure(1e-12), measure(1e-9))?);
    let threshold = measure::<Dimensionless>(1.0);
    packet.synthetic(
        ParameterKey::new("threshold"),
        Binding::Body,
        threshold,
        "synthetic",
    )?;
    let speed = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(ParameterKey::new("speed"), Binding::Body, speed, "synthetic")?;
    let heat_speed = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(
        ParameterKey::new("heat speed"),
        Binding::Body,
        heat_speed,
        "synthetic",
    )?;
    let level = ParameterKey::new("level");
    let guess = measure::<Energy>(0.5);
    if start.instant {
        packet.synthetic(level, Binding::Body, guess, "synthetic")?;
    } else {
        let anchor = AnchorId::new("fixture.heat");
        let read = Snapshot::new(
            reading(),
            "gauge",
            AnchorStatistic::CycleMean,
            measure::<Energy>(0.5),
        );
        packet.anchor(Synthetic::new(anchor, read, "synthetic"))?;
        packet.calibrated(level, Binding::Body, guess, anchor)?;
    }
    let rest = |kind| {
        if matches!(kind, RowKind::Memory(_)) {
            start.x
        } else {
            0.5
        }
    };
    packet.start_rest(body, rest, "synthetic")?;
    let law = LawName {
        owner: "NS",
        local: "switch",
    };
    packet.start_mode(law, start.mode, "synthetic")?;
    let lens = body.lens(
        vec![ChannelSpec::new("gauge", reading()).averaged(NonZeroU64::new(2).expect("not zero"))],
        NonZeroU64::new(1_000_000_000).expect("not zero"),
    )?;
    let moment = SimTime::from_ns(start.moment_ns);
    let stated =
        (start.stated.into_iter()).map(|stated| BoundaryEvent::new(stated_id(), moment, stated.input()));
    let port = BoundaryPort::new(stated.collect())?;
    let request = InitializationRequest::at(moment);
    let request = if start.instant {
        request
    } else {
        request.reading(&lens)
    };
    Ok(body.initialization(body.bind(packet)?, port, request)?)
}

fn admitted(body: &CompiledBody, start: Start) -> Result<InitialRevision, InitializationFailure> {
    let system = system(body, start)?;
    let mut workspace = system.workspace();
    if start.through_b {
        let rest = workspace.unknowns_mut().to_vec();
        workspace.unknowns_mut().fill(2.0);
        assert!(system.sweep(&mut workspace)?);
        workspace.unknowns_mut().copy_from_slice(&rest);
        assert!(system.sweep(&mut workspace)?);
    }
    assert!(!system.sweep(&mut workspace)?);
    let fitted = workspace.fitted_slots().start;
    let (points, fits) = workspace.unknowns_mut().split_at_mut(fitted);
    let up = |value: &mut f64| *value = f64::from_bits(value.to_bits() + 1);
    if start.start_up {
        points.iter_mut().for_each(up);
    }
    if start.fit_up {
        fits.iter_mut().for_each(up);
    }
    let history = Digest::of_canonical(start.history);
    let history = MethodHistory::new(history, SimTime::from_ns(0), Vec::new());
    system.admit(workspace, history)
}

fn moved(body: &CompiledBody, start: Start) -> Result<Vec<&'static str>, InitializationFailure> {
    let records = |start| -> Result<Vec<_>, InitializationFailure> {
        let revision = admitted(body, start)?;
        let values = revision.provenance().values().iter();
        Ok(values
            .map(|record| (record.name, record.provenance, record.value.bits()))
            .collect())
    };
    let (base, changed) = (records(BASE)?, records(start)?);
    assert_eq!(base.len(), changed.len());
    let mut kinds: Vec<_> = (base.iter().zip(&changed))
        .filter(|(a, b)| a != b)
        .map(|((name, _, _), _)| match name {
            ValueName::Parameter { .. } => "fit",
            ValueName::Start(_) => "start",
            ValueName::Mode { .. } => "mode",
        })
        .collect();
    kinds.dedup();
    Ok(kinds)
}

#[test]
fn each_part_of_an_admitted_start_moves_the_hash_a_run_names() -> Result<(), InitializationFailure> {
    let body = body()?;
    let hash = |start| admitted(&body, start).map(|revision| revision.packet_hash());
    assert_eq!(hash(BASE)?, hash(BASE)?);
    let parts = [
        (
            "moment",
            vec![],
            Start {
                moment_ns: 2_000_000_000,
                ..BASE
            },
        ),
        (
            "start",
            vec!["start"],
            Start {
                start_up: true,
                ..BASE
            },
        ),
        (
            "modes",
            vec!["mode"],
            Start {
                through_b: true,
                ..BASE
            },
        ),
        ("fits", vec!["fit"], Start { fit_up: true, ..BASE }),
        (
            "history",
            vec![],
            Start {
                history: b"another history",
                ..BASE
            },
        ),
    ];
    for (part, kinds, start) in parts {
        assert_eq!(moved(&body, start)?, kinds, "{part} moves only itself");
        assert_ne!(
            hash(BASE)?,
            hash(start)?,
            "{part} is outside the hash a run names"
        );
    }
    Ok(())
}

/// The packet supplied `a`, so a `b` the ring reached was solved, and an `a` it kept came from the fixture.
#[test]
fn a_mode_the_ring_moved_is_reported_as_solved() -> Result<(), InitializationFailure> {
    let body = body()?;
    let provenance_of = |through_b| -> Result<ValueProvenance, InitializationFailure> {
        let revision = admitted(&body, Start { through_b, ..BASE })?;
        let record = (revision.provenance().values().iter())
            .find(|record| matches!(record.name, ValueName::Mode { .. }))
            .expect("a mode's record");
        Ok(record.provenance)
    };
    assert_eq!(provenance_of(false)?, ValueProvenance::Fixture);
    assert_eq!(provenance_of(true)?, ValueProvenance::Solved);
    Ok(())
}

#[test]
fn a_guard_that_reads_no_value_names_its_mode() -> Result<(), InitializationFailure> {
    let body = body()?;
    let system = system(&body, BASE)?;
    let mut workspace = system.workspace();
    workspace.unknowns_mut().fill(f64::NAN);
    let law = LawName {
        owner: "NS",
        local: "switch",
    };
    let swept = system.sweep(&mut workspace);
    assert!(
        matches!(swept, Err(InitializationFailure::Undefined { law: failed }) if failed == law),
        "{swept:?}"
    );
    Ok(())
}

#[test]
fn admission_refuses_unstated_sleep_read_only_by_a_guard() -> Result<(), InitializationFailure> {
    let body = switching_body(true)?;
    let expected = AdmissionError::InputUnstated {
        input: Lasting::Sleep,
    };
    assert_eq!(admitted(&body, BASE).err(), Some(expected.into()));
    Ok(())
}

#[test]
fn a_guard_reads_the_sleep_the_port_states() -> Result<(), InitializationFailure> {
    for scaled in [false, true] {
        let body = switching_body(scaled)?;
        for through_b in [false, true] {
            let start = Start {
                through_b,
                stated: Some(Stated::Sleep(Sleep::Nrem)),
                ..BASE
            };
            admitted(&body, start)?;
        }
    }
    Ok(())
}

#[test]
fn admission_refuses_each_unstated_lasting_input_only_a_guard_reads() -> Result<(), InitializationFailure> {
    for armed in [false, true] {
        for &input in EVERY {
            let (entering, leaving) = if armed {
                (Some(input), None)
            } else {
                (None, Some(input))
            };
            let body = body_reading(Reads { entering, leaving })?;
            for instant in [true, false] {
                let unstated = Start { instant, ..BASE };
                let stated = Start {
                    stated: Some(stating(input)),
                    ..unstated
                };
                let owed = AdmissionError::InputUnstated { input };
                let case = format!("{input:?}, armed: {armed}, instant: {instant}");
                assert_eq!(admitted(&body, unstated).err(), Some(owed.into()), "{case}");
                assert_eq!(admitted(&body, stated).err(), None, "{case}");
            }
        }
    }
    Ok(())
}

fn resolution() -> Result<DeclaredResolution, AdmissionError> {
    let scales = ErrorScales::uniform(measure(1.0), measure(0.0))?;
    Ok(DeclaredResolution::new(
        Digest::of_canonical(BASE.history),
        NonZeroU64::MIN,
        4,
        ArithmeticProfile::contract_v1(),
        StageScheme::forward_euler(),
        scales,
    ))
}

fn step_end_ns(body: &CompiledBody, start: Start) -> Result<u64, InitializationFailure> {
    let revision = admitted(body, start)?;
    let seed = Seed::new([1, 2, 3, 4]);
    let identity = RunIdentity::new(body.model_hash(), revision.packet_hash(), seed, resolution()?);
    let parts = revision.into_parts();
    let accepted = AcceptedStateView::new(parts.time, &parts.state, &parts.continuation, &parts.dense);
    let base = Digest::of_canonical(b"base");
    let problem = CoupledProblem::new(body, parts.parameters(), &identity, accepted, base);
    let euler = |ticket: &StepTicket| -> Result<(VerifiedStep, ()), TrialFailure> {
        let mut workspace = problem.workspace();
        let time = ticket.at(0)?;
        let rates: Vec<f64> = (problem.evaluate(&workspace.point(time))?.residuals().iter())
            .map(|residual| -residual)
            .collect();
        workspace.derivative_mut().copy_from_slice(&rates);
        let stage = problem.evaluate(&workspace.point(time))?;
        let mut quadrature = problem.quadrature(ticket);
        quadrature.add(&stage, Ratio::ONE)?;
        let history = parts.continuation.clone();
        let proposal = problem.propose(ticket, quadrature.finish()?, &workspace, history);
        Ok((proposal.verify(&problem)?, ()))
    };
    let attempt = Attempt::First { span_ns: SECOND };
    let (step, ()) = (parts.pending.attempt(&problem, attempt, euler)).expect("a step");
    Ok(step.ticket().interval().end().nanoseconds())
}

#[test]
fn a_step_lands_a_guard_where_the_stated_sleep_puts_its_threshold() -> Result<(), InitializationFailure> {
    let body = switching_body(true)?;
    // In `b` one Euler stage from x = 3 gives x = 3 - 6 t, and the return guard's gap, -x less the threshold of one
    // times sleep, reaches zero at t = (3 + asleep) / 6.
    for (sleep, lands_ns) in [(Sleep::Awake, SECOND / 2), (Sleep::Nrem, 2 * SECOND / 3)] {
        let start = Start {
            stated: Some(Stated::Sleep(sleep)),
            instant: true,
            mode: "b",
            x: 3.0,
            ..BASE
        };
        let landed_ns = step_end_ns(&body, start)?;
        assert!(
            landed_ns.abs_diff(lands_ns) <= 1,
            "{sleep:?} landed at {landed_ns} ns"
        );
    }
    Ok(())
}

#[test]
fn a_clock_only_a_disarmed_guard_reads_ends_a_step_at_its_minute_and_holds_a_cycle_to_its_grid()
-> Result<(), InitializationFailure> {
    let body = body_reading(Reads {
        entering: None,
        leaving: Some(Lasting::ClockCosine),
    })?;
    let half_a_second_before_the_minute = Start {
        stated: Some(Stated::Clock(5 * HOUR - SECOND / 2)),
        ..BASE
    };
    let off_grid = AdmissionError::ClockOffGrid { id: stated_id() };
    assert_eq!(
        admitted(&body, half_a_second_before_the_minute).err(),
        Some(off_grid.into())
    );
    let instant = Start {
        instant: true,
        ..half_a_second_before_the_minute
    };
    assert_eq!(step_end_ns(&body, instant)?, SECOND / 2);
    Ok(())
}
