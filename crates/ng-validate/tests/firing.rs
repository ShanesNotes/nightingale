use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}

fn one_site() -> Schema {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    Schema::new(map.finish().expect("a map")).expect("a schema")
}

fn wave() -> RateClass {
    RateClass::new(RateBand::Wave, 3_600_000_000_000).expect("a class")
}

fn lens(body: &CompiledBody, kind: RowKind) -> ObservationLens {
    let channel = ChannelSpec::new("a synthetic gauge", kind);
    let every = NonZeroU64::new(SECOND).expect("not zero");
    body.lens(vec![channel], every).expect("a lens")
}

fn cycle(points: u32) -> ParameterPacket<SyntheticFixture> {
    let period = NonZeroU64::new(SECOND).expect("not zero");
    let points = NonZeroU32::new(points).expect("not zero");
    ParameterPacket::periodic(Cycle::new(period, points).expect("a cycle"))
}

fn named(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}

/// `x` climbs from -1 at 2 a second, so `g = 1/4 - x x` crosses zero at 1/4 s and back at 3/4 s. A step of 1 s reads
/// `g < 0` at both its ends.
fn crossing_inside() -> CompiledBody {
    assemble(one_site(), |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("x", Admissible::finite());
        let slope = laws.parameter(ParameterKey::new("ns.slope"), Admissible::finite());
        let climb = laws.kernel(|mut k| {
            let value = k.parameter(&slope);
            k.finish(value, laws.every_mode(), wave())
        });
        laws.memory_rate(&x, climb);
        let [before, after] = laws.modes("state", ["before", "after"]);
        let quarter = laws.parameter::<Dimensionless>(ParameterKey::new("ns.quarter"), Admissible::finite());
        let zero = laws.kernel(|mut k| {
            let (one, other) = (k.state(&x), k.state(&x));
            let square = k.scale(one, other);
            let rest = k.parameter(&quarter);
            let gap = k.subtract(rest, square);
            k.finish(gap, before.only(), wave())
        });
        laws.event(Guard::new(zero, Crossing::Rising, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled")
}

#[test]
fn a_guard_crossed_and_crossed_back_inside_a_step_refuses_it_and_lands() {
    let store = MemoryStore::default();
    let body = crossing_inside();
    let mut packet = ParameterPacket::new();
    for (key, value) in [("ns.slope", 2.0), ("ns.quarter", 0.25)] {
        if key == "ns.slope" {
            packet
                .synthetic(
                    ParameterKey::new(key),
                    Binding::Body,
                    measure::<Rate<Dimensionless>>(value),
                    "synthetic",
                )
                .expect("once");
        } else {
            packet
                .synthetic(
                    ParameterKey::new(key),
                    Binding::Body,
                    measure::<Dimensionless>(value),
                    "synthetic",
                )
                .expect("once");
        }
    }
    let x = RowKind::Memory(named("x").into());
    packet
        .start(x, measure::<Dimensionless>(-1.0), "synthetic")
        .expect("once");
    packet
        .start_mode(named("state"), "before", "synthetic")
        .expect("once");
    let core = ReferenceIntegrator::new(SECOND).with_floor(NonZeroU64::new(SECOND / 1024).expect("a floor"));
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let session = admit_fixture(&body, packet, port, &core, &store).expect("admitted");
    let Ok(session) = run_until(session, SimTime::from_ns(SECOND)) else {
        panic!("the bench faulted");
    };
    let view = session.record().accepted();
    assert_eq!(
        view.modes(),
        &[0],
        "values sort by name, so `after`, and the mode moved at the first root"
    );
    let first = (session.conservation().newest_first().last())
        .expect("a segment")
        .expect("kept and chained");
    let landed = first.interval().end().nanoseconds();
    assert!(landed.abs_diff(SECOND / 4) <= SECOND / 512, "landed at {landed}");
}

/// Two guards on `m` out of `low`, or with `chained` a chain `low` to `first` to `second`, whose second guard only a
/// firing of the first arms.
fn two_guards(chained: bool) -> CompiledBody {
    assemble(one_site(), |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let m = laws.state::<Dimensionless>("m", Admissible::finite());
        let y = laws.state::<Dimensionless>("y", Admissible::finite());
        let [low, first, second] = laws.modes("state", ["low", "first", "second"]);
        let fast = laws.parameter(ParameterKey::new("ns.fast"), Admissible::finite());
        let slow = laws.parameter(ParameterKey::new("ns.slow"), Admissible::finite());
        let rising = laws.kernel(|mut k| {
            let value = k.parameter(&fast);
            k.finish(value, laws.every_mode(), wave())
        });
        laws.memory_rate(&m, rising);
        for (mode, speed) in [(&low, &fast), (&first, &fast), (&second, &slow)] {
            let rate = laws.kernel(|mut k| {
                let value = k.parameter(speed);
                k.finish(value, mode.only(), wave())
            });
            laws.memory_rate(&y, rate);
        }
        let source = if chained { &first } else { &low };
        for (source, target) in [(&low, &first), (source, &second)] {
            let zero = laws.kernel(|mut k| {
                let value = k.state(&m);
                k.finish(value, source.only(), wave())
            });
            laws.event(Guard::new(zero, Crossing::Rising, source.to(target)?));
        }
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled")
}

fn guarded_packet(
    mut packet: ParameterPacket<SyntheticFixture>,
    start: f64,
) -> ParameterPacket<SyntheticFixture> {
    for (key, value) in [("ns.fast", 1.0), ("ns.slow", 3.0)] {
        packet
            .synthetic(
                ParameterKey::new(key),
                Binding::Body,
                measure::<Rate<Dimensionless>>(value),
                "synthetic",
            )
            .expect("once");
    }
    for (local, value) in [("m", start), ("y", 0.0)] {
        let row = RowKind::Memory(named(local).into());
        packet
            .start(row, measure::<Dimensionless>(value), "synthetic")
            .expect("once");
    }
    packet
        .start_mode(named("state"), "low", "synthetic")
        .expect("once");
    packet
}

/// The mode a run holds after its first step from `m` at `start`, and `y`'s residual on the ring's leg after a knot
/// at `m` = 1: half a second at the rate of the mode the knot left.
fn run_and_ring(body: &CompiledBody, start: f64) -> (usize, f64) {
    let store = MemoryStore::default();
    let core = ReferenceIntegrator::new(SECOND);
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let session = admit_fixture(
        body,
        guarded_packet(ParameterPacket::new(), start),
        port,
        &core,
        &store,
    )
    .expect("admitted");
    let Ok(session) = run_until(session, SimTime::from_ns(1)) else {
        panic!("the bench faulted");
    };
    let mode = session.record().accepted().modes()[0];

    let mut packet = guarded_packet(cycle(2), 1.0);
    packet.within(admission_tolerance());
    let parameters = body.bind(packet).expect("bound");
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let y = RowKind::Memory(named("y").into());
    let gauge = lens(body, y);
    let request = InitializationRequest::at(SimTime::from_ns(0)).reading(&gauge);
    let system = body.initialization(parameters, port, request).expect("a system");
    let mut workspace = system.workspace();
    let after = workspace.legs_of(1)[0];
    assert_eq!(system.settle(&mut workspace, after), Ok(true));
    let (residuals, _) = system.stage(&workspace, after).expect("a stage");
    let row = (body.rows().iter())
        .position(|row| row.kind() == y)
        .expect("a row");
    (mode, residuals[row])
}

// Values sort by name: `first`, `low`, `second`.
const FIRST: usize = 0;
const LOW: usize = 1;

fn half_a_second_in(mode: usize) -> f64 {
    -0.5 * if mode == FIRST { 1.0 } else { 3.0 }
}

#[test]
fn of_two_guards_on_one_variable_the_same_one_wins_on_the_ring_and_in_a_run() {
    let (winner, residual) = run_and_ring(&two_guards(false), -0.5);
    assert_ne!(winner, LOW, "a guard fired");
    assert_eq!(residual, half_a_second_in(winner));
}

/// `m` stands past both guards of the chain, but only the first is armed before the knot fires, so the run and the ring
/// both stop in `first`.
#[test]
fn a_guard_a_firing_arms_waits_for_the_next_step_on_the_ring_and_in_a_run() {
    let (mode, residual) = run_and_ring(&two_guards(true), 1.0);
    assert_eq!(mode, FIRST);
    assert_eq!(residual, half_a_second_in(FIRST));
}

const HEAT: &str = "heat";

/// One store with one way out, whose law reads the store and has no slope in it: `speed (x - x) + loss`. Syntax calls
/// that regulated, and nothing regulates it.
fn seeming_regulation() -> CompiledBody {
    let mut schema = one_site();
    let site = AnatomyBuilder::new().site::<TissueSite>("body", origin()).id();
    schema.pool::<Energy>(site, Space::Thermal).expect("a pool");
    schema
        .boundary::<Energy>(HEAT, BoundaryDirection::OutOfBody, site, Space::Thermal)
        .expect("a route");
    assemble(schema, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let route = ports.route::<Energy>(HEAT)?.route;
        let speed =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::finite());
        let loss = laws.parameter::<Rate<Energy>>(ParameterKey::new("bd.loss"), Admissible::finite());
        let rate = laws.kernel(|mut k| {
            let (one, other) = (
                k.read(&route.amount::<Energy>()),
                k.read(&route.amount::<Energy>()),
            );
            let pace = k.parameter(&speed);
            let nothing = k.relax(one, other, pace);
            let leak = k.parameter(&loss);
            let total = k.add(nothing, leak);
            k.finish(total, laws.every_mode(), wave())
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled")
}

fn admitted_store(loss: f64) -> Option<InitializationFailure> {
    let body = seeming_regulation();
    let mut packet = cycle(100);
    let scale = |value| measure::<Dimensionless>(value);
    packet.within(ErrorScales::uniform(scale(1e-3), scale(1e-12)).expect("positive"));
    let bind = Binding::Body;
    let speed = measure::<Rate<Dimensionless>>(1.0);
    packet
        .synthetic(ParameterKey::new("bd.speed"), bind, speed, "synthetic")
        .expect("once");
    packet
        .synthetic(
            ParameterKey::new("bd.loss"),
            bind,
            measure::<Rate<Energy>>(loss),
            "synthetic",
        )
        .expect("once");
    let store = RowKind::Amount {
        site: AnatomyBuilder::new().site::<TissueSite>("body", origin()).id(),
        space: Space::Thermal,
        species: Species::Energy,
    };
    packet
        .start(store, measure::<Energy>(1.0), "synthetic")
        .expect("once");
    let parameters = body.bind(packet).expect("bound");
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let gauge = lens(&body, store);
    let request = InitializationRequest::at(SimTime::from_ns(0)).reading(&gauge);
    let system = body.initialization(parameters, port, request).expect("a system");
    let mut proposed = system.workspace();
    proposed.unknowns_mut().fill(7.0);
    let history = MethodHistory::new(Digest::of_canonical(b"a test"), SimTime::from_ns(0), Vec::new());
    system.admit(proposed, history).err()
}

#[test]
fn a_total_nothing_regulates_has_no_rank_on_the_ring() {
    assert!(matches!(
        admitted_store(0.0),
        Some(InitializationFailure::NoRank { .. })
    ));
}

#[test]
fn a_loss_each_stage_hides_is_a_net_flow_the_cycle_shows() {
    assert!(matches!(
        admitted_store(0.09),
        Some(InitializationFailure::NetBoundaryFlow { .. })
    ));
}

/// `p` sits past its guard at every point, so the mode the packet states cannot be the one that follows.
#[test]
fn a_mode_the_guards_would_have_moved_is_refused_at_its_point() {
    let body = assemble(one_site(), |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let p = laws.state::<Dimensionless>("p", Admissible::finite());
        let none = laws.kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, laws.every_mode(), wave())
        });
        laws.memory_rate(&p, none);
        let [before, after] = laws.modes("state", ["before", "after"]);
        let zero = laws.kernel(|mut k| {
            let value = k.state(&p);
            k.finish(value, before.only(), wave())
        });
        laws.event(Guard::new(zero, Crossing::Rising, before.to(&after)?));
        let back = laws.kernel(|mut k| {
            let zero = k.zero();
            let value = k.state(&p);
            let off = k.subtract(zero, value);
            k.finish(off, after.only(), wave())
        });
        laws.event(Guard::new(back, Crossing::Rising, after.to(&before)?));
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = cycle(4);
    packet.within(admission_tolerance());
    let row = RowKind::Memory(named("p").into());
    packet
        .start(row, measure::<Dimensionless>(1.0), "synthetic")
        .expect("once");
    packet
        .start_mode(named("state"), "before", "synthetic")
        .expect("once");
    let parameters = body.bind(packet).expect("bound");
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let gauge = lens(&body, row);
    let request = InitializationRequest::at(SimTime::from_ns(0)).reading(&gauge);
    let system = body.initialization(parameters, port, request).expect("a system");
    let workspace = system.workspace();
    let history = MethodHistory::new(Digest::of_canonical(b"a test"), SimTime::from_ns(0), Vec::new());
    assert!(matches!(
        system.admit(workspace, history).err(),
        Some(InitializationFailure::GuardSweep { .. })
    ));
}

#[test]
fn a_trunk_past_straight_up_is_refused() {
    let past = Posture::new(measure(1.5), Legs::Standing).err();
    assert_eq!(past, Some(AdmissionError::PostureOutOfRange));
    assert!(Posture::new(measure(-1.0), Legs::Horizontal).is_ok());
}

#[test]
fn a_delivery_only_one_modes_law_reads_is_refused() {
    let tank = AnatomyBuilder::new().site::<VesselSegment>("tank", origin()).id();
    const INTAKE: &str = "intake";
    let body_of = |both: bool| {
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", origin());
        let vessel = map.site::<VesselSegment>("tank", origin());
        map.contain(root.id(), vessel.id());
        map.connect(Network::Vascular, vessel.id(), vessel.id());
        let mut schema = Schema::new(map.finish().expect("a map")).expect("a schema");
        schema.partial_volume(measure(1.0)).expect("once");
        schema
            .boundary::<Water>(INTAKE, BoundaryDirection::IntoBody, vessel.id(), Space::Lumen)
            .expect("a route");
        assemble(schema, |mut body| {
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let route = ports.circulation(&mut cv);
            let still = cv.edge_kernel(|mut k| {
                let zero = k.zero::<Rate<Water>>();
                k.finish(zero, cv.every_mode(), wave())
            });
            cv.transfer_along(&route, still);
            body.add(cv.finish());
            let (mut laws, ports) = body.boundary()?.parts();
            let BoundaryRoute { route, drive } = ports.route::<Water>(INTAKE)?;
            let m = laws.state::<Dimensionless>("m", Admissible::finite());
            let none = laws.kernel(|mut k| {
                let zero = k.zero();
                k.finish(zero, laws.every_mode(), wave())
            });
            laws.memory_rate(&m, none);
            let [a, b] = laws.modes("state", ["a", "b"]);
            let reading = laws.kernel(|mut k| {
                let value = k.read(&drive);
                k.finish(value, a.only(), wave())
            });
            laws.transfer(Transfer::new(&route, reading));
            let other = laws.kernel(|mut k| {
                let value = if both { k.read(&drive) } else { k.zero() };
                k.finish(value, b.only(), wave())
            });
            laws.transfer(Transfer::new(&route, other));
            for (from, to) in [(&a, &b), (&b, &a)] {
                let zero = laws.kernel(|mut k| {
                    let value = k.state(&m);
                    k.finish(value, from.only(), wave())
                });
                laws.event(Guard::new(zero, Crossing::Rising, from.to(to)?));
            }
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled")
    };
    let history = MemoryStore::default();
    let delivered = |body: &CompiledBody| {
        let mut packet = ParameterPacket::new();
        let store = RowKind::Amount {
            site: tank,
            space: Space::Lumen,
            species: Species::Water,
        };
        packet
            .start(store, measure::<Water>(1.0), "synthetic")
            .expect("once");
        let owner = "Boundary";
        let m = RowKind::Memory(LawName { owner, local: "m" }.into());
        packet
            .start(m, measure::<Dimensionless>(-1.0), "synthetic")
            .expect("once");
        let state = LawName {
            owner,
            local: "state",
        };
        packet.start_mode(state, "a", "synthetic").expect("once");
        let delivery = WaterDelivery {
            boundary: INTAKE,
            amount: measure(1.0),
            ends: SimTime::from_ns(SECOND),
        };
        let id = InputId::new(Digest::of_canonical(b"a delivery"));
        let event = BoundaryEvent::new(id, SimTime::from_ns(0), BoundaryInput::Water(delivery));
        let port = BoundaryPort::new(vec![event]).expect("parsed");
        let core = ReferenceIntegrator::new(SECOND);
        admit_fixture(body, packet, port, &core, &history).err()
    };
    let unread = Some(InitializationFailure::Admission(AdmissionError::DriveNotRead {
        name: INTAKE,
    }));
    assert_eq!(delivered(&body_of(false)), unread);
    assert_eq!(delivered(&body_of(true)), None);
}

#[test]
fn no_flow_out_of_a_dry_pool_carries_nothing() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let (a, b) = (
        map.site::<VesselSegment>("a", origin()),
        map.site::<VesselSegment>("b", origin()),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    map.connect(Network::Vascular, b.id(), a.id());
    let mut schema = Schema::new(map.finish().expect("a map")).expect("a schema");
    schema.partial_volume(measure(1.0)).expect("once");
    schema.carry::<Sodium, Blood>(Space::Lumen);
    let body = assemble(schema, |mut body| {
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), wave())
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        body.compile()
    })
    .expect("compiled");
    let dry = a.id();
    let mut packet = ParameterPacket::new();
    packet
        .start_rest(
            &body,
            |row| match row {
                RowKind::Amount { site, .. } if site == dry => 0.0,
                RowKind::Amount { .. } => 1.0,
                _ => 0.0,
            },
            "synthetic",
        )
        .expect("every row");
    let core = ReferenceIntegrator::new(SECOND);
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let session = admit_fixture(&body, packet, port, &core, &store).expect("admitted");
    assert!(run_until(session, SimTime::from_ns(SECOND)).is_ok());
}

#[test]
fn an_algebraic_law_that_reads_a_draw_a_firing_moves_is_refused() {
    let body = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let integral = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
        let stream = laws.stream("draw");
        let [before, after] = laws.modes("state", ["before", "after"]);
        let rate = laws.kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, laws.every_mode(), wave())
        });
        laws.memory_rate(&integral, rate);
        let equation = laws.kernel(|mut k| {
            let (value, draw) = (k.algebraic(&reading), k.draw(&stream));
            let gap = k.subtract(value, draw);
            k.finish(gap, laws.every_mode(), wave())
        });
        laws.residual(&reading, equation);
        laws.hazard(HazardGuard::new(&integral, &stream, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    assert_eq!(
        body.bind(ParameterPacket::<SyntheticFixture>::new()).err(),
        Some(AdmissionError::ModesNotYetRun {
            variable: named("state").into()
        })
    );
}

#[test]
fn a_reset_of_a_row_that_cannot_hold_zero_is_refused() {
    let compiled = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("positive", Admissible::positive());
        let rate = laws.kernel(|mut k| {
            let zero = k.zero();
            k.finish(zero, laws.every_mode(), wave())
        });
        laws.memory_rate(&x, rate);
        let [before, after] = laws.modes("state", ["before", "after"]);
        let guard = laws.kernel(|mut k| {
            let value = k.state(&x);
            k.finish(value, before.only(), wave())
        });
        laws.event(Guard::new(guard, Crossing::Rising, before.to(&after)?).resetting(&x));
        body.add(laws.finish());
        body.compile()
    });
    assert_eq!(
        compiled.err(),
        Some(AdmissionError::Compile(CompileDefect::ResetOutsideSet {
            law: named("state")
        }))
    );
}

/// `x` stands in the guard's window for a tenth of a second, and a step of one second has no stage there, so only the
/// guard's own class can stop a step leaving it behind.
#[test]
fn a_step_stops_at_a_guards_interval_though_no_row_moves_that_fast() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let tight = SECOND / 100;
    let body = assemble(one_site(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("x", Admissible::finite());
        let slope = laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("slope"), Admissible::positive());
        let middle = laws.parameter::<Dimensionless>(ParameterKey::new("middle"), Admissible::positive());
        let reach = laws.parameter::<Dimensionless>(ParameterKey::new("reach"), Admissible::positive());
        let (slow, fast) = (
            RateClass::new(RateBand::Reflex, SECOND)?,
            RateClass::new(RateBand::Wave, tight)?,
        );
        let rate = laws.kernel(|mut k| {
            let value = k.parameter(&slope);
            k.finish(value, laws.every_mode(), slow)
        });
        laws.memory_rate(&x, rate);
        let [before, after] = laws.modes("state", ["before", "after"]);
        let window = laws.kernel(|mut k| {
            let (value, middle) = (k.state(&x), k.parameter(&middle));
            let off = k.subtract(value, middle);
            let square = k.scale(off, off);
            let reach = k.parameter(&reach);
            let gap = k.subtract(reach, square);
            k.finish(gap, before.only(), fast)
        });
        laws.event(Guard::new(window, Crossing::Rising, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })?;
    assert_eq!(body.longest_step_ns(), tight);
    let mut packet = ParameterPacket::new();
    packet.synthetic(
        ParameterKey::new("slope"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(1.0),
        "synthetic",
    )?;
    for (key, value) in [("middle", 0.15), ("reach", 0.0025)] {
        packet.synthetic(
            ParameterKey::new(key),
            Binding::Body,
            measure::<Dimensionless>(value),
            "synthetic",
        )?;
    }
    packet.start(
        RowKind::Memory(named("x").into()),
        measure::<Dimensionless>(0.0),
        "synthetic",
    )?;
    packet.start_mode(named("state"), "before", "synthetic")?;
    let core = ReferenceIntegrator::new(SECOND).with_floor(NonZeroU64::new(1_000).expect("a floor"));
    let session = admit_fixture(&body, packet, BoundaryPort::new(Vec::new())?, &core, &store)?;
    let started = session.record().accepted().modes()[0];
    let Ok(session) = run_until(session, SimTime::from_ns(SECOND / 4)) else {
        panic!("a fault");
    };
    assert_ne!(session.record().accepted().modes()[0], started);
    Ok(())
}

/// Two guards on one variable, each resetting a row of its own. Both cross in one step, so a firing that let the second
/// through as well would reset both rows and land on the second's mode.
#[test]
fn of_two_guards_on_one_variable_only_the_first_fires() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let body = assemble(one_site(), |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let m = laws.state::<Dimensionless>("m", Admissible::finite());
        let rows = ["one", "other"].map(|local| laws.state::<Dimensionless>(local, Admissible::finite()));
        let [low, first, second] = laws.modes("state", ["low", "first", "second"]);
        let speed = laws.parameter(ParameterKey::new("ns.speed"), Admissible::finite());
        let rising = laws.kernel(|mut k| {
            let value = k.parameter(&speed);
            k.finish(value, laws.every_mode(), wave())
        });
        laws.memory_rate(&m, rising);
        for row in &rows {
            let still = laws.kernel(|mut k| {
                let zero = k.zero::<Rate<Dimensionless>>();
                k.finish(zero, laws.every_mode(), wave())
            });
            laws.memory_rate(row, still);
        }
        for (target, row) in [(&first, &rows[0]), (&second, &rows[1])] {
            let zero = laws.kernel(|mut k| {
                let value = k.state(&m);
                k.finish(value, low.only(), wave())
            });
            laws.event(Guard::new(zero, Crossing::Rising, low.to(target)?).resetting(row));
        }
        body.add(laws.finish());
        body.compile()
    })?;
    let mut packet = ParameterPacket::new();
    let rate = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(ParameterKey::new("ns.speed"), Binding::Body, rate, "synthetic")?;
    for (local, value) in [("m", -0.5), ("one", 1.0), ("other", 1.0)] {
        let row = RowKind::Memory(named(local).into());
        packet.start(row, measure::<Dimensionless>(value), "synthetic")?;
    }
    packet.start_mode(named("state"), "low", "synthetic")?;
    let core = ReferenceIntegrator::new(SECOND);
    let session = admit_fixture(&body, packet, BoundaryPort::new(Vec::new())?, &core, &store)?;
    let Ok(session) = run_until(session, SimTime::from_ns(SECOND)) else {
        panic!("a fault");
    };
    let accepted = session.record().accepted();
    let read = |local| {
        let kind = RowKind::Memory(named(local).into());
        let row = body.rows().iter().find(|row| row.kind() == kind).expect("a row");
        f64::from_bits(accepted.value(row.id()).bits()[0])
    };
    assert_eq!(read("one") + read("other"), 1.0, "exactly one row was reset");
    Ok(())
}

#[derive(Clone, Copy)]
enum SampleAt {
    Crossing,
    Draw,
    Periodic(RateClass, RateClass),
    PeriodicDraw(RateClass, RateClass),
    SleepEdge,
}

#[derive(Clone, Copy)]
enum SampleValue {
    Sum,
    Difference,
    Square,
    HeldRead,
}

fn law<'b, O: Owner, U: Dimension>(
    laws: &FragmentBuilder<'b, O>,
    modes: ModeSet<'b, O>,
    expression: impl for<'k> FnOnce(&mut Kernel<'b, 'k, O>) -> Expr<'b, 'k, O, U>,
) -> PureKernel<'b, O, U> {
    laws.kernel(|mut k| {
        let value = expression(&mut k);
        k.finish(value, modes, wave())
    })
}

type Packet = ParameterPacket<SyntheticFixture>;
type PacketResult = Result<Packet, AdmissionError>;
type Model = Result<CompiledBody, AdmissionError>;
const FIT: ParameterKey = ParameterKey::new("sample offset");
const SAMPLE: AnchorId = AnchorId::new("sample");

fn body_parameter<U: Dimension>(
    packet: &mut Packet,
    key: &'static str,
    value: f64,
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new(key);
    packet.synthetic(key, Binding::Body, measure::<U>(value), "synthetic")
}

fn owner<O: Owner>(local: &'static str) -> LawName {
    LawName {
        owner: O::CARD,
        local,
    }
}

fn sampling_body(edge: SampleAt, reverse: bool, formula: SampleValue) -> Model {
    let mut map = AnatomyBuilder::new();
    let tank = map.site::<VesselSegment>("synthetic tank", origin());
    let mut schema = Schema::new(map.finish()?)?;
    schema.boundary::<Water>("fill", BoundaryDirection::IntoBody, tank.id(), Space::Lumen)?;
    let held_read = matches!(formula, SampleValue::HeldRead);
    if held_read {
        schema.carry::<Sodium, VesselSegment>(Space::Lumen);
    }
    assemble(schema, |mut body| {
        if held_read {
            let holder = HeldDeclaration::<BloodChemistry>::new(vec![], vec![], "synthetic")
                .pool::<Sodium, VesselSegment>(Space::Lumen);
            let (held, _) = body.hold(holder)?.parts();
            body.add(held.finish());
        }
        let (mut laws, ports) = body.boundary()?.parts();
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let [sample, copy] = ["sample", "copy"].map(|name| laws.latched(name, Admissible::nonnegative()));
        let [before, after] = laws.modes("switch", ["before", "after"]);
        let rate = laws.parameter(ParameterKey::new("rate"), Admissible::positive());
        let fill = laws.parameter(ParameterKey::new("fill rate"), Admissible::positive());
        let gain = laws.parameter(ParameterKey::new("offset"), Admissible::positive());
        let offset = laws.algebraic::<Dimensionless>("offset", Admissible::positive());
        let equation = law(&laws, laws.every_mode(), |k| {
            let (now, target) = (k.algebraic(&offset), k.parameter(&gain));
            k.subtract(now, target)
        });
        laws.residual(&offset, equation);
        let BoundaryRoute { route, drive } = ports.route::<Water>("fill")?;
        let cycling = !matches!(edge, SampleAt::Crossing | SampleAt::Draw);
        let advance = law(&laws, laws.every_mode(), |k| {
            let speed = k.parameter(&rate);
            if !cycling {
                return speed;
            }
            let (now, sleep) = (k.state(&phase), k.asleep());
            k.relax(sleep, now, speed)
        });
        laws.memory_rate(&phase, advance);
        let water = law(&laws, laws.every_mode(), |k| {
            if cycling {
                return k.read(&drive);
            }
            let (rate, scale) = (k.parameter(&fill), k.latched(&copy));
            k.scale(rate, scale)
        });
        laws.transfer(Transfer::new(&route, water));
        let fitted = laws.parameter::<Water>(FIT, Admissible::positive());
        let (rising, falling, draw) = match edge {
            SampleAt::Periodic(rising, falling) => (rising, falling, false),
            SampleAt::PeriodicDraw(rising, falling) => (rising, falling, true),
            _ => (wave(), wave(), matches!(edge, SampleAt::Draw)),
        };
        let transitions = [
            (&before, &after, Crossing::Rising, rising, draw),
            (&after, &before, Crossing::Falling, falling, false),
        ];
        for (from, to, crossing, class, draw) in transitions.into_iter().take(1 + usize::from(cycling)) {
            let read = laws.kernel(|mut k| {
                let value = if cycling {
                    let (fit, mass) = (k.parameter(&fitted), k.read(&route.amount::<Water>()));
                    let ratio = k.divide(fit, mass);
                    k.as_dimension(ratio)
                } else {
                    let (phase, offset) = (k.state(&phase), k.algebraic(&offset));
                    match formula {
                        SampleValue::Sum => k.add(phase, offset),
                        SampleValue::Difference => k.subtract(phase, offset),
                        SampleValue::Square => k.scale(phase, phase),
                        SampleValue::HeldRead => {
                            let _ = k.read(&route.amount::<Sodium>());
                            k.zero()
                        }
                    }
                };
                k.finish(value, from.only(), class)
            });
            let range =
                ValidityRange::new(measure(100.0), measure(101.0), Basis::Fixture("synthetic sample"))?;
            laws.validity(&read, range);
            let old = law(&laws, from.only(), |k| {
                if !cycling {
                    return k.latched(&sample);
                }
                let (zero, gain) = (k.zero(), k.parameter(&gain));
                let negative = k.subtract(zero, gain);
                k.scale(zero, negative)
            });
            let transition = from.to(to)?;
            if draw {
                let stream = laws.stream("clock");
                let hazard = HazardGuard::new(&phase, &stream, transition);
                laws.hazard(hazard.latching(&sample, read).latching(&copy, old));
            } else {
                let gap = law(&laws, from.only(), |k| {
                    let direct = matches!(edge, SampleAt::SleepEdge);
                    let level = if direct { k.asleep() } else { k.state(&phase) };
                    let threshold = k.algebraic(&offset);
                    k.subtract(level, threshold)
                });
                let guard = Guard::new(gap, crossing, transition);
                let guard = if cycling { guard } else { guard.resetting(&phase) };
                laws.event(if reverse {
                    guard.latching(&copy, old).latching(&sample, read)
                } else {
                    guard.latching(&sample, read).latching(&copy, old)
                });
            }
        }
        body.add(laws.finish());
        body.compile()
    })
}

fn sampling_packet(mut packet: Packet, body: &CompiledBody, offset: f64, copy_start: f64) -> PacketResult {
    body_parameter::<Rate<Dimensionless>>(&mut packet, "rate", 4.0)?;
    body_parameter::<Rate<Water>>(&mut packet, "fill rate", 1.0)?;
    body_parameter::<Dimensionless>(&mut packet, "offset", offset)?;
    packet.start_mode(owner::<Boundary>("switch"), "before", "synthetic")?;
    let start = |row| match row {
        RowKind::Amount { .. } => 18_014_398_509_481_984.0,
        RowKind::Memory(slot) if slot.law.local == "sample" => 4.0,
        RowKind::Memory(slot) if slot.law.local == "copy" => copy_start,
        RowKind::Algebraic(_) => offset,
        _ => 0.0,
    };
    packet.start_rest(body, start, "synthetic")?;
    Ok(packet)
}

fn memory_row(body: &CompiledBody, name: LawName) -> RowId {
    let kind = RowKind::Memory(name.into());
    body.rows().iter().find(|row| row.kind() == kind).unwrap().id()
}

fn checkpoint_on_sample(edge: SampleAt, formula: SampleValue) -> Result<(), InitializationFailure> {
    use ng_record::{Session, Step};
    let draw = matches!(edge, SampleAt::Draw);
    let refuses = matches!(formula, SampleValue::Difference);
    let body = sampling_body(edge, false, formula)?;
    let offset = if refuses { 64.0 } else { 0.5 };
    let copy_start = if draw && !refuses { 4.0 } else { 2.0 };
    let packet = sampling_packet(Packet::new(), &body, offset, copy_start)?;
    let store = MemoryStore::default();
    let core = ng_solver::Core::new(25_000_000);
    let mut session = admit_fixture(&body, packet, BoundaryPort::new(vec![])?, &core, &store)?;
    let modes = session.record().accepted().modes().to_vec();
    let [phase, sample, copy] = ["phase", "sample", "copy"].map(|s| memory_row(&body, owner::<Boundary>(s)));
    let bits = |x: f64| [x.to_bits(), 0];
    loop {
        let seal = session.record().seal();
        let mut step = session.step();
        let receipt;
        (session, receipt) = loop {
            step = match step {
                Step::Accepted(next, receipt) => break (next, receipt),
                Step::Refused(retry) if refuses => {
                    let source = body.row_source(sample);
                    assert_eq!(retry.refused().reason(), NumericalRefusal::TrialDomain { source });
                    assert_eq!(retry.record().seal(), seal);
                    let state = retry.record().accepted();
                    assert_eq!(state.modes(), modes);
                    assert_eq!(state.value(copy).bits(), bits(copy_start));
                    assert_eq!(state.value(sample).bits(), bits(4.0));
                    return Ok(());
                }
                Step::Refused(retry) => retry.retry(),
                Step::Faulted(fault) => panic!("{:?}", fault.fault()),
            };
        };
        let view = session.record().accepted();
        let at = view.time();
        assert!(at.nanoseconds() < 20 * SECOND, "missed firing");
        if receipt.latched().is_empty() {
            assert!(receipt.excursions().is_empty() && receipt.fired().is_empty());
            assert_eq!(view.value(sample).bits(), bits(4.0));
            continue;
        }
        assert!(!refuses);
        let left = |row| view.last_segment().sample(row, at).unwrap().bits();
        assert_eq!((left(sample), left(copy)), (bits(4.0), bits(copy_start)));
        let sampled = bits(f64::from_bits(left(phase)[0]) + 0.5);
        assert_eq!(view.value(phase).bits(), bits(0.0));
        assert_eq!(view.value(sample).bits(), sampled);
        assert_eq!(view.value(copy).bits(), bits(4.0));
        assert_eq!(receipt.fired().len(), usize::from(draw));
        assert_eq!(receipt.latched().len(), 2);
        let [range] = receipt.excursions() else {
            panic!("one sample excursion")
        };
        assert_eq!(range.law(), owner::<Boundary>("sample"));
        assert_eq!(range.context(), Context::Body);
        assert_eq!(range.side(), ExcursionSide::Below);
        assert_eq!(range.at(), at);
        assert_eq!(range.value().bits(), sampled);
        let segment = session.conservation().newest_first().next().unwrap().unwrap();
        for write in receipt.latched() {
            assert_eq!(write.at(), at);
            assert_eq!(body.latch_targets().nth(write.setter()), Some(write.row()));
            let value = write.value().bits();
            assert_eq!(view.value(write.row()).bits(), value);
            assert_eq!(segment.latched(write.setter()).unwrap().bits(), value);
        }
        assert_ne!(view.value(body.rows()[0].id()).bits()[1], 0, "live low limb");
        break;
    }
    let saved = session.checkpoint().unwrap();
    let identity = session.record().identity();
    let fresh = ng_solver::Core::new(25_000_000);
    let changed = sampling_body(edge, false, SampleValue::Difference)?;
    let mismatch = Session::resume(&saved, identity, &changed, &fresh, &store).err();
    assert_eq!(mismatch, Some(ng_record::CheckpointError::IdentityMismatch));
    let resumed = Session::resume(&saved, identity, &body, &fresh, &store).unwrap();
    assert_eq!(saved.as_bytes(), resumed.checkpoint().unwrap().as_bytes());
    let end = SimTime::from_ns(session.record().accepted().time().nanoseconds() + 125_000_000);
    let finish = |s| run_until(s, end).unwrap_or_else(|s| panic!("{:?}", s.fault()));
    let (live, resumed) = (finish(session), finish(resumed));
    let accepted = live.record().accepted();
    assert_eq!(live.record().seal(), resumed.record().seal());
    assert_eq!(accepted.value(copy).bits(), bits(4.0));
    let (a, b) = (live.checkpoint().unwrap(), resumed.checkpoint().unwrap());
    assert_eq!(a.as_bytes(), b.as_bytes());
    Ok(())
}

#[test]
fn a_plain_firing_samples_the_left_limit_and_resumes_both_limbs() -> Result<(), InitializationFailure> {
    checkpoint_on_sample(SampleAt::Crossing, SampleValue::Sum)
}

#[test]
fn a_hazard_samples_before_its_reset_and_resumes_both_limbs() -> Result<(), InitializationFailure> {
    checkpoint_on_sample(SampleAt::Draw, SampleValue::Sum)
}

#[test]
fn the_model_seals_the_firing_kernel_in_canonical_order() -> Result<(), AdmissionError> {
    let hash = |reverse, formula| sampling_body(SampleAt::Crossing, reverse, formula).map(|b| b.model_hash());
    let sum = hash(false, SampleValue::Sum)?;
    assert_eq!(sum, hash(true, SampleValue::Sum)?);
    assert_ne!(sum, hash(false, SampleValue::Difference)?);
    Ok(())
}

#[derive(Clone, Copy)]
enum LatchCase {
    SelfRead,
    AlgebraicRead,
    Concurrent,
    Twice,
    WrongMode,
    Uninitialized,
    HeldTarget,
    Alias(bool),
}

fn latch_refusal(case: LatchCase) -> Model {
    assemble(one_site(), |mut body| {
        let mut held = body.hold(HeldDeclaration::<Respiratory>::new(vec![], vec![], "synthetic"))?;
        let stand_in = held.stand_ins().0.latched("stand-in", Admissible::finite());
        let (mut laws, _) = body.respiratory(Some(held))?.parts();
        let active = laws.latched::<Dimensionless>("last", Admissible::finite());
        let other = laws.latched("other", Admissible::finite());
        let (slot, source) = match case {
            LatchCase::HeldTarget => (&stand_in, &other),
            LatchCase::Alias(false) => (&other, &active),
            LatchCase::Alias(true) => (&active, &active),
            _ => (&active, &other),
        };
        let alias = laws.algebraic::<Dimensionless>("alias", Admissible::finite());
        let term = laws.site_term::<TissueSite, Dimensionless, _>("local sample", |mut k| {
            let value = k.latched(source);
            k.finish_term(value)
        });
        let row = law(&laws, laws.every_mode(), |k| {
            let _ = k.latched(&other);
            let balance = k.algebraic(&alias);
            if matches!(case, LatchCase::AlgebraicRead) {
                let written = k.latched(slot);
                return k.subtract(balance, written);
            }
            balance
        });
        let at_site = laws.site_kernel(|mut k| {
            let zero = k.zero();
            let value = k.add_from(zero, &term);
            k.finish(value, laws.every_mode(), wave())
        });
        laws.only_at::<TissueSite, _>(&alias, row, at_site);
        let [a, b] = laws.modes("state", ["a", "b"]);
        let gap = law(&laws, a.only(), |k| k.algebraic(&alias));
        let wrong = matches!(case, LatchCase::WrongMode);
        let mode = if wrong { b.only() } else { a.only() };
        let value = law(&laws, mode, |k| match case {
            LatchCase::SelfRead => k.latched(slot),
            _ => k.algebraic(&alias),
        });
        let mut guard = Guard::new(gap, Crossing::Rising, a.to(&b)?).latching(slot, value);
        match case {
            LatchCase::Twice => {
                let second = law(&laws, a.only(), |k| k.zero());
                guard = guard.latching(slot, second);
            }
            LatchCase::Concurrent => {
                let [c, d] = laws.modes("competing", ["c", "d"]);
                let hazard = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
                let still = law(&laws, laws.every_mode(), |k| k.zero());
                laws.memory_rate(&hazard, still);
                let die = laws.stream("die");
                let second = law(&laws, c.only(), |k| k.zero());
                laws.hazard(HazardGuard::new(&hazard, &die, c.to(&d)?).latching(slot, second));
            }
            _ => {}
        }
        laws.event(guard);
        body.add(laws.finish());
        body.compile()
    })
}

#[test]
fn latch_writers_modes_landing_invariance_and_packet_start_are_checked() -> Result<(), AdmissionError> {
    let slot = owner::<Respiratory>("last").into();
    use CompileDefect::{AlgebraicReadsLatch, ConcurrentLatch, GuardOutsideMode, SelfReadingLatch};
    let variable = owner::<Respiratory>("state");
    let leaves = "a";
    let law = owner::<Respiratory>("alias");
    let outside = GuardOutsideMode { variable, leaves };
    let held = CompileDefect::HeldLatchTarget {
        slot: owner::<Respiratory>("stand-in").into(),
    };
    for (case, defect) in [
        (LatchCase::Alias(true), AlgebraicReadsLatch { law, slot }),
        (LatchCase::HeldTarget, held),
        (LatchCase::SelfRead, SelfReadingLatch { slot }),
        (LatchCase::Twice, ConcurrentLatch { slot }),
        (LatchCase::Concurrent, ConcurrentLatch { slot }),
        (LatchCase::WrongMode, outside),
        (LatchCase::AlgebraicRead, AlgebraicReadsLatch { law, slot }),
    ] {
        assert_eq!(latch_refusal(case).err(), Some(AdmissionError::Compile(defect)));
    }
    let body = latch_refusal(LatchCase::Uninitialized)?;
    let mut packet = Packet::new();
    packet.start_mode(owner::<Respiratory>("state"), "a", "synthetic")?;
    let missing = CompileDefect::UninitializedLatch { slot };
    assert_eq!(body.bind(packet).err(), Some(missing.into()));
    Ok(())
}

#[test]
fn a_refused_sample_publishes_neither_its_sibling_write_nor_the_draw() -> Result<(), InitializationFailure> {
    checkpoint_on_sample(SampleAt::Draw, SampleValue::Difference)
}

#[test]
fn a_discarded_read_of_a_held_pool_in_a_setter_is_refused() {
    let law = owner::<Boundary>("sample");
    let card = BloodChemistry::CARD;
    let refused = sampling_body(SampleAt::Crossing, false, SampleValue::HeldRead).err();
    assert_eq!(refused, Some(CompileDefect::HeldLatchRead { law, card }.into()));
}

#[test]
fn periodic_admission_projects_the_pre_reset_value_and_its_tangent_across_the_knot()
-> Result<(), InitializationFailure> {
    let body = sampling_body(SampleAt::Crossing, false, SampleValue::Square)?;
    let phase = memory_row(&body, owner::<Boundary>("phase"));
    let latch = memory_row(&body, owner::<Boundary>("sample"));
    let packet = sampling_packet(cycle(2), &body, 0.5, 2.0)?;
    let system = body.initialization(
        body.bind(packet)?,
        BoundaryPort::new(vec![])?,
        InitializationRequest::at(SimTime::from_ns(0)),
    )?;
    let mut workspace = system.workspace();
    let right = workspace.legs_of(1)[0];
    let previous = workspace.endpoint(0).start + phase.index();
    workspace.unknowns_mut()[previous] = 2.0;
    let row = workspace.leg_slots(right).start + latch.index();
    workspace.unknowns_mut()[row] = 1.0;
    assert!(system.settle(&mut workspace, right)?);
    let rows = system.stage_residuals(&workspace, right)?;
    assert_eq!(rows[latch.index()], -3.0);
    let jac = system.linearize(&workspace)?;
    let view = jac.view();
    let entry = (view.row_offsets()[row]..view.row_offsets()[row + 1])
        .find(|&i| view.columns()[i].index() == previous)
        .expect("boundary derivative");
    assert_eq!(view.values()[entry], -4.0);
    Ok(())
}

#[test]
fn latch_alias_reads_a_packet_initialized_unwritten_latch() -> Result<(), InitializationFailure> {
    let body = latch_refusal(LatchCase::Alias(false))?;
    let mut packet = Packet::new();
    let other = RowKind::Memory(owner::<Respiratory>("other").into());
    packet.start_rest(&body, |row| if row == other { 0.0 } else { 2.0 }, "synthetic")?;
    packet.start_mode(owner::<Respiratory>("state"), "a", "synthetic")?;
    let core = ReferenceIntegrator::new(SECOND / 8);
    let store = MemoryStore::default();
    let live = admit_fixture(&body, packet, BoundaryPort::new(vec![])?, &core, &store)?;
    let live = run_until(live, SimTime::from_ns(SECOND / 8)).unwrap_or_else(|s| panic!("{:?}", s.fault()));
    for local in ["last", "other"] {
        let row = memory_row(&body, owner::<Respiratory>(local));
        assert_eq!(live.record().accepted().value(row).bits(), [2.0f64.to_bits(), 0]);
    }
    Ok(())
}

fn sample_anchor(body: &CompiledBody, local: &'static str, statistic: AnchorStatistic) -> PacketResult {
    let mut packet = cycle(4);
    let kind = RowKind::Memory(owner::<Boundary>(local).into());
    let read = Snapshot::new(kind, "gauge", statistic, measure::<Dimensionless>(2.0));
    packet.anchor(Synthetic::new(SAMPLE, read, "synthetic"))?;
    packet.calibrated(FIT, Binding::Body, measure::<Water>(1.0), SAMPLE)?;
    body_parameter::<Rate<Dimensionless>>(&mut packet, "rate", 2.0)?;
    body_parameter::<Dimensionless>(&mut packet, "offset", 0.5)?;
    packet.start_mode(owner::<Boundary>("switch"), "after", "synthetic")?;
    packet.start_rest(body, |_| 1.0, "synthetic")?;
    packet.within(admission_tolerance());
    Ok(packet)
}

#[test]
fn periodic_latch_anchors_use_the_body_and_require_a_continuous_drive_at_firing()
-> Result<(), InitializationFailure> {
    for edge in [SampleAt::Periodic(wave(), wave()), SampleAt::SleepEdge] {
        let body = sampling_body(edge, false, SampleValue::Sum)?;
        let packet = |local| sample_anchor(&body, local, AnchorStatistic::CycleMean);
        let parameter_only = AdmissionError::AnchorOnParameters { anchor: SAMPLE };
        assert_eq!(body.bind(packet("copy")?).err(), Some(parameter_only));
        let [sample, copy] = ["sample", "copy"].map(|s| memory_row(&body, owner::<Boundary>(s)));
        let channel = ChannelSpec::new("gauge", body.rows()[sample.index()].kind())
            .averaged(NonZeroU64::new(4).unwrap());
        let lens = body.lens(vec![channel], NonZeroU64::new(SECOND / 4).unwrap())?;
        let sleep = |ns: u64, value| {
            let id = InputId::new(Digest::of_canonical(&ns.to_be_bytes()));
            BoundaryEvent::new(id, SimTime::from_ns(ns), BoundaryInput::Sleep(value))
        };
        let port = BoundaryPort::new(vec![sleep(0, Sleep::Awake), sleep(SECOND / 2, Sleep::Nrem)])?;
        let (core, store) = (ReferenceIntegrator::new(SECOND / 128), MemoryStore::default());
        let admitted = admit_solved(&body, packet("sample")?, port, &core, &lens, &store);
        if matches!(edge, SampleAt::SleepEdge) {
            let row = AdmissionRow::Body(copy);
            assert_eq!(admitted.err(), Some(InitializationFailure::Inconsistent { row }));
        } else {
            let admitted = admitted?;
            let state = admitted.session.record().accepted();
            assert_eq!(state.value(sample).bits(), [2.0f64.to_bits(), 0]);
            assert_eq!(f64::from_bits(state.value(copy).bits()[0]), 0.0);
        }
    }
    Ok(())
}

#[test]
fn a_wave_setter_limits_the_step_and_refuses_an_instant_anchor() -> Result<(), AdmissionError> {
    let fast = RateClass::new(RateBand::Wave, 1_000_000)?;
    let falling = RateClass::new(RateBand::Reflex, 1_000_000)?;
    for edge in [
        SampleAt::Periodic(fast, fast),
        SampleAt::Periodic(RateClass::new(RateBand::Beat, 2_000_000)?, falling),
        SampleAt::PeriodicDraw(RateClass::new(RateBand::Wave, 2_000_000)?, falling),
    ] {
        let body = sampling_body(edge, false, SampleValue::Sum)?;
        assert_eq!(body.longest_step_ns(), 1_000_000);
        let instant = sample_anchor(&body, "sample", AnchorStatistic::Instant)?;
        let refused = AdmissionError::InstantOnPulsatile { anchor: SAMPLE };
        assert_eq!(body.bind(instant).err(), Some(refused));
    }
    Ok(())
}
