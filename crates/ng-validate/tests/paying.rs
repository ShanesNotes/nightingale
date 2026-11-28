use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{Curve, Running, Session};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const SYNTHETIC: &str = "bench: synthetic";
const END_S: u64 = 1_500;
const FROM_S: u64 = 1_200;

const GLUCOSE_ENERGY: f64 = 1_000.0;
const DEMAND: f64 = 0.01;
const OXYGEN_HALF: f64 = 0.5;
const BED_HEAT_SPEED: f64 = 0.05;
const SHED_SPEED: f64 = 0.1;
const GLUCOSE_SUPPLY: f64 = 0.06;
const OXYGEN_SUPPLY: f64 = 0.2;
const OUT_SPEED: f64 = 0.01;
const HEAT_SPEED: f64 = 0.05;
const WORK: f64 = 2.0;
const PAST_THE_BURN: f64 = 40.0;

#[derive(Clone, Copy, Debug)]
struct Variant {
    paid: bool,
    work: f64,
    raised: bool,
}

struct Built {
    body: CompiledBody,
    bed: SiteId,
    root: SiteId,
}

fn origin() -> Position {
    let zero = || Measure::new(0.0).expect("finite");
    Position::new(zero(), zero(), zero())
}

fn key(local: &'static str) -> ParameterKey {
    ParameterKey::new(local)
}

fn built(variant: Variant) -> Result<Built, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.contain(root.id(), vessel.id());
    let bed = map.site::<CapillaryBed>("muscle bed", origin()).id();
    map.contain(root.id(), bed);
    map.connect(Network::Vascular, vessel.id(), bed);
    map.connect(Network::Vascular, bed, vessel.id());
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Plasma, "the test burn draws on the interstitium alone");
    schema.leave_out(Space::Cells, "the test burn draws on the interstitium alone");
    schema.leave_out(Space::Lumen, "no blood moves in this bench");
    schema.carry::<Glucose, CapillaryBed>(Space::Interstitium);
    schema.carry::<Oxygen, CapillaryBed>(Space::Interstitium);
    schema.carry::<CarbonDioxide, CapillaryBed>(Space::Interstitium);
    schema.carry::<Energy, CapillaryBed>(Space::Thermal);
    schema.pool::<Energy>(root.id(), Space::Elastic)?;
    schema.pool::<Energy>(root.id(), Space::Thermal)?;
    schema.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
    if variant.paid {
        schema.pay_work(Work::Walls, bed)?;
    }
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    schema.boundary::<Glucose>("glucose in", into, bed, Space::Interstitium)?;
    schema.boundary::<Glucose>("glucose out", out, bed, Space::Interstitium)?;
    schema.boundary::<Oxygen>("oxygen in", into, bed, Space::Interstitium)?;
    schema.boundary::<Oxygen>("oxygen out", out, bed, Space::Interstitium)?;
    schema.boundary::<CarbonDioxide>("carbon dioxide out", out, bed, Space::Interstitium)?;
    schema.boundary::<Water>("water out", out, bed, Space::Interstitium)?;
    schema.boundary::<Energy>("heat", out, root.id(), Space::Thermal)?;
    let class = RateClass::new(RateBand::Minutes, 10 * SECOND)?;
    let body = assemble(schema, |mut body| {
        let (mut mt, ports) = body.metabolism(None)?.parts();
        test_burn(&mut mt, class);
        let route = ports.bed_heat(&mut mt);
        let stored = route.from_amount::<Energy>();
        let speed = mt.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
            key("mt.test-bed-heat-speed"),
            Admissible::nonnegative(),
        );
        let passing = mt.site_kernel(|mut k| {
            let (held, zero, speed) = (k.at_site(&stored), k.zero(), k.site_parameter(&speed));
            let value = k.relax(held, zero, speed);
            k.finish(value, mt.every_mode(), class)
        });
        mt.transfer_at(&route, passing);
        body.add(mt.finish());

        let (mut cv, ports) = body.cardiovascular()?.parts();
        let work = cv.parameter::<Rate<Energy>>(key("cv.test-wall-work"), Admissible::nonnegative());
        let paid = ports.wall_work(&mut cv);
        let working = cv.kernel(|mut k| {
            let value = k.parameter(&work);
            k.finish(value, cv.every_mode(), class)
        });
        cv.transfer(Transfer::new(&paid, working));
        let shed = cv.parameter::<Rate<Dimensionless>>(key("cv.test-shed-speed"), Admissible::positive());
        let store = ports.dissipation(&mut cv);
        let shedding = cv.kernel(|mut k| {
            let (held, zero, speed) = (k.read(&store.amount::<Energy>()), k.zero(), k.parameter(&shed));
            let value = k.relax(held, zero, speed);
            k.finish(value, cv.every_mode(), class)
        });
        cv.transfer(Transfer::new(&store, shedding));
        body.add(cv.finish());

        let (mut laws, ports) = body.boundary()?.parts();
        let glucose = laws.parameter::<Rate<Glucose>>(key("bench.glucose-supply"), Admissible::nonnegative());
        let oxygen = laws.parameter::<Rate<Oxygen>>(key("bench.oxygen-supply"), Admissible::nonnegative());
        let out = laws.parameter::<Rate<Dimensionless>>(key("bench.out-speed"), Admissible::nonnegative());
        let heat = laws.parameter::<Rate<Dimensionless>>(key("bench.heat-speed"), Admissible::nonnegative());
        supplied(&mut laws, &ports, "glucose in", &glucose, class)?;
        supplied(&mut laws, &ports, "oxygen in", &oxygen, class)?;
        cleared::<Glucose>(&mut laws, &ports, "glucose out", &out, class)?;
        cleared::<Oxygen>(&mut laws, &ports, "oxygen out", &out, class)?;
        cleared::<CarbonDioxide>(&mut laws, &ports, "carbon dioxide out", &out, class)?;
        cleared::<Water>(&mut laws, &ports, "water out", &out, class)?;
        cleared::<Energy>(&mut laws, &ports, "heat", &heat, class)?;
        body.add(laws.finish());
        body.compile()
    })?;
    Ok(Built {
        body,
        bed,
        root: root.id(),
    })
}

/// Not the body's burn: `mt.test-work-read` stands in for metabolism's read of the work.
fn test_burn<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, class: RateClass) {
    let burn = mt.reaction::<CapillaryBed, Glucose, _>(
        "test burn",
        Proportions::<Glucose>::using(Space::Interstitium)
            .uses::<Oxygen, 6>(Space::Interstitium)
            .makes::<CarbonDioxide, 6>(Space::Interstitium)
            .makes::<Water, 6>(Space::Interstitium)
            .energy_into(Space::Thermal),
    );
    let demand =
        mt.site_parameter::<CapillaryBed, Rate<Glucose>>(key("mt.test-demand"), Admissible::nonnegative());
    let read =
        mt.site_parameter::<CapillaryBed, Rate<Glucose>>(key("mt.test-work-read"), Admissible::nonnegative());
    let half = mt.site_parameter::<CapillaryBed, Oxygen>(key("mt.test-oxygen-half"), Admissible::positive());
    let oxygen = burn.amount::<Oxygen>();
    let rate = mt.site_kernel(|mut k| {
        let (demand, read, half) = (
            k.site_parameter(&demand),
            k.site_parameter(&read),
            k.site_parameter(&half),
        );
        let total = k.add(demand, read);
        let (oxygen, held) = (k.at_site(&oxygen), k.at_site(&oxygen));
        let reach = k.add(held, half);
        let share = k.divide(oxygen, reach);
        let share = k.as_dimension::<_, Dimensionless>(share);
        let value = k.scale(total, share);
        k.finish(value, mt.every_mode(), class)
    });
    mt.react_at(&burn, rate);
}

fn supplied<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    supply: &Parameter<'b, Boundary, Rate<Q>>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let BoundaryRoute { route, .. } = ports.route::<Q>(name)?;
    let rate = laws.kernel(|mut k| {
        let rate = k.parameter(supply);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn cleared<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    speed: &Parameter<'b, Boundary, Rate<Dimensionless>>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let BoundaryRoute { route, .. } = ports.route::<Q>(name)?;
    let held = route.amount::<Q>();
    let rate = laws.kernel(|mut k| {
        let (held, zero, speed) = (k.read(&held), k.zero(), k.parameter(speed));
        let rate = k.relax(held, zero, speed);
        k.finish(rate, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn packet(built: &Built, variant: Variant) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    let (body, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    let read = if variant.raised {
        variant.work / GLUCOSE_ENERGY
    } else {
        0.0
    };
    packet.synthetic(
        key("mt.test-demand"),
        beds,
        Measure::<Rate<Glucose>>::new(DEMAND)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("mt.test-work-read"),
        beds,
        Measure::<Rate<Glucose>>::new(read)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("mt.test-oxygen-half"),
        beds,
        Measure::<Oxygen>::new(OXYGEN_HALF)?,
        SYNTHETIC,
    )?;
    let speed = Measure::<Rate<Dimensionless>>::new(BED_HEAT_SPEED)?;
    packet.synthetic(key("mt.test-bed-heat-speed"), beds, speed, SYNTHETIC)?;
    packet.synthetic(
        key("cv.test-wall-work"),
        body,
        Measure::<Rate<Energy>>::new(variant.work)?,
        SYNTHETIC,
    )?;
    let shed = Measure::<Rate<Dimensionless>>::new(SHED_SPEED)?;
    packet.synthetic(key("cv.test-shed-speed"), body, shed, SYNTHETIC)?;
    let supply = Measure::<Rate<Glucose>>::new(GLUCOSE_SUPPLY)?;
    packet.synthetic(key("bench.glucose-supply"), body, supply, SYNTHETIC)?;
    let supply = Measure::<Rate<Oxygen>>::new(OXYGEN_SUPPLY)?;
    packet.synthetic(key("bench.oxygen-supply"), body, supply, SYNTHETIC)?;
    packet.synthetic(
        key("bench.out-speed"),
        body,
        Measure::<Rate<Dimensionless>>::new(OUT_SPEED)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("bench.heat-speed"),
        body,
        Measure::<Rate<Dimensionless>>::new(HEAT_SPEED)?,
        SYNTHETIC,
    )?;
    let (bed, root) = (built.bed, built.root);
    let amount = |site, space, species| RowKind::Amount { site, space, species };
    let at = |species| amount(bed, Space::Interstitium, species);
    packet.start(at(Species::Water), Measure::<Water>::new(1_000.0)?, SYNTHETIC)?;
    packet.start(at(Species::Glucose), Measure::<Glucose>::new(1.0)?, SYNTHETIC)?;
    packet.start(at(Species::Oxygen), Measure::<Oxygen>::new(10.0)?, SYNTHETIC)?;
    packet.start(
        at(Species::CarbonDioxide),
        Measure::<CarbonDioxide>::new(6.0)?,
        SYNTHETIC,
    )?;
    packet.start(
        amount(bed, Space::Thermal, Species::Energy),
        Measure::<Energy>::new(150.0)?,
        SYNTHETIC,
    )?;
    packet.start(
        amount(root, Space::Elastic, Species::Energy),
        Measure::<Energy>::new(10.0)?,
        SYNTHETIC,
    )?;
    packet.start(
        amount(root, Space::Thermal, Species::Energy),
        Measure::<Energy>::new(200.0)?,
        SYNTHETIC,
    )?;
    Ok(packet)
}

fn certificate(body: &CompiledBody) -> Result<CertificatePolicy, AdmissionError> {
    let windows = SlidingWindows::new(NonZeroU64::new(60 * SECOND).expect("positive"), END_S * SECOND)
        .expect("windows");
    let basis = body.conserved_basis();
    let quantities = basis.ids().map(|quantity| {
        let (floor, relative) = (Measure::new(1e-9)?, Measure::new(1e-12)?);
        match quantity.book() {
            Book::Element(_) => QuantityPolicy::element(quantity, floor, relative, Measure::new(1e4)?),
            Book::Energy | Book::Of(Species::Energy) => QuantityPolicy::new(
                quantity,
                Measure::<Energy>::new(1e-9)?,
                relative,
                Measure::<Energy>::new(1e4)?,
            ),
            Book::Of(Species::Water) => QuantityPolicy::new(
                quantity,
                Measure::<Water>::new(1e-9)?,
                relative,
                Measure::<Water>::new(1e4)?,
            ),
            Book::Of(Species::Glucose) => QuantityPolicy::new(
                quantity,
                Measure::<Glucose>::new(1e-9)?,
                relative,
                Measure::<Glucose>::new(1e4)?,
            ),
            Book::Of(Species::Oxygen) => QuantityPolicy::new(
                quantity,
                Measure::<Oxygen>::new(1e-9)?,
                relative,
                Measure::<Oxygen>::new(1e4)?,
            ),
            Book::Of(Species::CarbonDioxide) => QuantityPolicy::new(
                quantity,
                Measure::<CarbonDioxide>::new(1e-9)?,
                relative,
                Measure::<CarbonDioxide>::new(1e4)?,
            ),
            Book::Of(_) | Book::Charge => Err(AdmissionError::QuantityDimension { quantity }),
        }
    });
    let quantities = quantities.collect::<Result<Vec<_>, _>>()?;
    CertificatePolicy::new(basis, quantities, ExpectedDrift::Zero, windows)
}

fn lead(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

fn extents(body: &CompiledBody, session: &Session<'_, Running>, at: u64) -> Vec<f64> {
    let mut columns: Vec<ColumnId> = (body.instances().iter())
        .filter_map(|instance| match instance.target() {
            Target::Column(column) => Some(column),
            Target::Row(_) => None,
        })
        .collect();
    columns.sort();
    columns.dedup();
    for segment in session.conservation().newest_first() {
        let segment = segment.expect("a segment");
        let interval = segment.interval();
        if interval.start().nanoseconds() < at && at <= interval.end().nanoseconds() {
            let piece = Interval::new(interval.start(), SimTime::from_ns(at)).expect("a piece");
            let reached = |curve: Curve<'_>| lead(curve.on(piece).expect("inside its segment")[1]);
            let mut extent = vec![0.0; body.columns().len()];
            for column in columns {
                let (forward, reverse) = segment.exchange(column);
                extent[column.index()] = reached(forward) - reached(reverse);
            }
            return extent;
        }
    }
    panic!("no segment holds {at}")
}

fn column(body: &CompiledBody, local: &str) -> usize {
    (body.columns().iter())
        .position(|column| column.origin().local == local)
        .unwrap_or_else(|| panic!("a {local} column"))
}

#[derive(Debug)]
struct Settled {
    mean_burn_energy: f64,
    mean_to_core: f64,
    bed_heat_at_end: f64,
    receipt_over_run: f64,
}

#[derive(Debug)]
struct Faulted {
    kind: EngineFaultKind,
    refused: Option<RowKind>,
    lowest: f64,
}

fn ran(variant: Variant) -> Result<Settled, Faulted> {
    let built = built(variant).unwrap_or_else(|refused| panic!("{variant:?} refused: {refused:?}"));
    let body = &built.body;
    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(10 * SECOND));
    let packet = packet(&built, variant).expect("a packet");
    let session = admit_fixture(
        body,
        packet,
        BoundaryPort::new(Vec::new()).expect("no event"),
        &core,
        &store,
    )
    .unwrap_or_else(|refused| panic!("{variant:?} not admitted: {refused:?}"));
    let amounts = || (body.rows().iter()).filter(|row| matches!(row.kind(), RowKind::Amount { .. }));
    let session = match run_until(session, SimTime::from_ns(END_S * SECOND)) {
        Ok(session) => session,
        Err(faulted) => {
            let refused = match faulted.fault().last_refusal() {
                Some(NumericalRefusal::TrialDomain { source }) => {
                    match body.refusal_sources()[source.index()] {
                        RefusalSource::Row { row } => Some(body.rows()[row.index()].kind()),
                        _ => None,
                    }
                }
                _ => None,
            };
            let view = faulted.record().accepted();
            let lowest = amounts()
                .map(|row| lead(view.value(row.id())))
                .fold(f64::INFINITY, |low, held| if held < low { held } else { low });
            return Err(Faulted {
                kind: faulted.fault().kind(),
                refused,
                lowest,
            });
        }
    };
    certify(&session.conservation(), &certificate(body).expect("a policy")).unwrap_or_else(|failed| {
        panic!(
            "{variant:?} uncertified: {:?} {:?}",
            failed.check(),
            failed.quantity()
        )
    });
    let (from, to) = (
        extents(body, &session, FROM_S * SECOND),
        extents(body, &session, END_S * SECOND),
    );
    let rate = |local| {
        let at = column(body, local);
        (to[at] - from[at]) / (END_S - FROM_S) as f64
    };
    let receipt_over_run = (body.columns().iter().enumerate())
        .filter(|(_, column)| {
            column
                .receipt()
                .is_some_and(|receipt| receipt.boundary() == "chemical energy")
        })
        .map(|(at, _)| to[at])
        .sum();
    let view = session.record().accepted();
    let bed_heat_at_end = amounts()
        .find(|row| {
            row.kind()
                == RowKind::Amount {
                    site: built.bed,
                    space: Space::Thermal,
                    species: Species::Energy,
                }
        })
        .map(|row| lead(view.value(row.id())))
        .expect("the bed's heat");
    Ok(Settled {
        mean_burn_energy: rate("test burn") * GLUCOSE_ENERGY,
        mean_to_core: rate("bed heat"),
        bed_heat_at_end,
        receipt_over_run,
    })
}

fn settled(variant: Variant) -> Settled {
    ran(variant).unwrap_or_else(|faulted| panic!("{variant:?} faulted: {faulted:?}"))
}

#[test]
fn with_the_burn_raised_by_the_work_the_beds_heat_passes_the_burn_less_the_work_to_the_core_store() {
    for work in [WORK, 2.0 * WORK] {
        let paid = settled(Variant {
            paid: true,
            work,
            raised: true,
        });
        let less = paid.mean_burn_energy - work;
        assert!(
            (paid.mean_to_core - less).abs() <= 1e-6 * less,
            "{work}: {paid:?}"
        );
        assert_eq!(paid.receipt_over_run, 0.0, "{work}: {paid:?}");
    }
}

#[test]
fn with_the_burn_not_raised_the_beds_heat_settles_lower_by_the_work_over_the_heats_speed() {
    let receipt = settled(Variant {
        paid: false,
        work: WORK,
        raised: false,
    });
    let taken = receipt.receipt_over_run;
    assert!((taken - WORK * END_S as f64).abs() <= 1e-9 * taken, "{receipt:?}");
    for work in [WORK, 2.0 * WORK] {
        let paid = settled(Variant {
            paid: true,
            work,
            raised: false,
        });
        let lower = receipt.bed_heat_at_end - work / BED_HEAT_SPEED;
        assert!(
            (paid.bed_heat_at_end - lower).abs() <= 1e-6 * lower,
            "{work}: {paid:?} against {lower}"
        );
        assert_eq!(paid.receipt_over_run, 0.0, "{work}: {paid:?}");
    }
}

#[test]
fn work_past_what_the_bed_can_burn_is_refused_at_the_beds_heat_with_no_store_below_zero() {
    let variant = Variant {
        paid: true,
        work: PAST_THE_BURN,
        raised: true,
    };
    let faulted = match ran(variant) {
        Err(faulted) => faulted,
        Ok(settled) => panic!("{variant:?} settled: {settled:?}"),
    };
    let bed = built(variant).expect("a body").bed;
    assert_eq!(faulted.kind, EngineFaultKind::NoAdmissibleStep, "{faulted:?}");
    let heat = RowKind::Amount {
        site: bed,
        space: Space::Thermal,
        species: Species::Energy,
    };
    assert_eq!(faulted.refused, Some(heat), "{faulted:?}");
    assert!(faulted.lowest >= 0.0, "a store at {}", faulted.lowest);
}

#[derive(Clone, Copy, Debug)]
struct PumpVariant {
    work: [f64; 2],
    raised: bool,
}

struct PumpBuilt {
    body: CompiledBody,
    beds: [SiteId; 2],
    root: SiteId,
}

#[derive(Debug)]
struct PumpSettled {
    mean_burn_energy: [f64; 2],
    mean_to_core: [f64; 2],
    mean_pump_work: [f64; 2],
    bed_heat_at_end: [f64; 2],
    receipt_over_run: f64,
}

fn pump_built(variant: PumpVariant) -> Result<PumpBuilt, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.contain(root.id(), vessel.id());
    let bed_one = map.site::<CapillaryBed>("first bed", origin()).id();
    let bed_two = map.site::<CapillaryBed>("second bed", origin()).id();
    for bed in [bed_one, bed_two] {
        map.contain(root.id(), bed);
        map.connect(Network::Vascular, vessel.id(), bed);
        map.connect(Network::Vascular, bed, vessel.id());
    }
    let mut schema = Schema::new(map.finish()?)?;
    schema.leave_out(Space::Plasma, "the pump bench keeps plasma out");
    schema.leave_out(Space::Lumen, "no blood moves in this bench");
    for species in [Space::Interstitium, Space::Cells] {
        schema.carry::<Sodium, CapillaryBed>(species);
        schema.carry::<Potassium, CapillaryBed>(species);
    }
    schema.carry::<Glucose, CapillaryBed>(Space::Cells);
    schema.carry::<Oxygen, CapillaryBed>(Space::Cells);
    schema.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
    schema.carry::<Energy, CapillaryBed>(Space::Thermal);
    schema.pool::<Energy>(root.id(), Space::Thermal)?;
    schema.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
    schema.pay_pumps()?;
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    for (label, bed) in [("first", bed_one), ("second", bed_two)] {
        let named = |suffix: &'static str| -> &'static str {
            match (label, suffix) {
                ("first", "glucose in") => "first glucose in",
                ("first", "glucose out") => "first glucose out",
                ("first", "oxygen in") => "first oxygen in",
                ("first", "oxygen out") => "first oxygen out",
                ("first", "co2 out") => "first co2 out",
                ("first", "water out") => "first water out",
                ("second", "glucose in") => "second glucose in",
                ("second", "glucose out") => "second glucose out",
                ("second", "oxygen in") => "second oxygen in",
                ("second", "oxygen out") => "second oxygen out",
                ("second", "co2 out") => "second co2 out",
                ("second", "water out") => "second water out",
                _ => unreachable!(),
            }
        };
        schema.boundary::<Glucose>(named("glucose in"), into, bed, Space::Cells)?;
        schema.boundary::<Glucose>(named("glucose out"), out, bed, Space::Cells)?;
        schema.boundary::<Oxygen>(named("oxygen in"), into, bed, Space::Cells)?;
        schema.boundary::<Oxygen>(named("oxygen out"), out, bed, Space::Cells)?;
        schema.boundary::<CarbonDioxide>(named("co2 out"), out, bed, Space::Cells)?;
        schema.boundary::<Water>(named("water out"), out, bed, Space::Cells)?;
    }
    schema.boundary::<Energy>("heat", out, root.id(), Space::Thermal)?;
    let class = RateClass::new(RateBand::Minutes, 10 * SECOND)?;
    let body = assemble(schema, |mut body| {
        let (mut fl, ports) = body.fluids()?.parts();
        let water_wall = ports.cell_membrane::<CapillaryBed, Water>(&mut fl);
        let still_water = fl.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, fl.every_mode(), class)
        });
        fl.transfer_at(&water_wall, still_water);
        let k_wall = ports.cell_membrane::<CapillaryBed, Potassium>(&mut fl);
        let na_wall = ports.cell_membrane::<CapillaryBed, Sodium>(&mut fl);
        let pumps = ports.paid_pump_work(&mut fl);
        let j_p = fl.site_parameter::<CapillaryBed, Rate<Potassium>>(
            key("fl.test-pump-k-rate"),
            Admissible::nonnegative(),
        );
        let na_per_k =
            fl.parameter::<Quotient<Sodium, Potassium>>(key("fl.test-na-per-k"), Admissible::positive());
        let e_per_k =
            fl.parameter::<Quotient<Energy, Potassium>>(key("fl.test-energy-per-k"), Admissible::positive());
        let leak_speed =
            fl.parameter::<Rate<Dimensionless>>(key("fl.test-ion-leak-speed"), Admissible::positive());
        let (k_int, k_cell) = (k_wall.from_amount::<Potassium>(), k_wall.to_amount::<Potassium>());
        let k_flux = fl.site_kernel(|mut k| {
            let (pumped, speed) = (k.site_parameter(&j_p), k.parameter(&leak_speed));
            let (inside, outside) = (k.at_site(&k_cell), k.at_site(&k_int));
            let leak = k.relax(inside, outside, speed);
            let net = k.subtract(pumped, leak);
            k.finish(net, fl.every_mode(), class)
        });
        fl.transfer_at(&k_wall, k_flux);
        let (na_int, na_cell) = (na_wall.from_amount::<Sodium>(), na_wall.to_amount::<Sodium>());
        let na_flux = fl.site_kernel(|mut k| {
            let (pumped, ratio, speed) = (
                k.site_parameter(&j_p),
                k.parameter(&na_per_k),
                k.parameter(&leak_speed),
            );
            let na_out = k.multiply(pumped, ratio);
            let na_out = k.as_dimension::<_, Rate<Sodium>>(na_out);
            let (inside, outside) = (k.at_site(&na_cell), k.at_site(&na_int));
            let leak = k.relax(outside, inside, speed);
            let net = k.subtract(leak, na_out);
            k.finish(net, fl.every_mode(), class)
        });
        fl.transfer_at(&na_wall, na_flux);
        let pump_power = fl.site_kernel(|mut k| {
            let (pumped, per_k) = (k.site_parameter(&j_p), k.parameter(&e_per_k));
            let product = k.multiply(pumped, per_k);
            let power = k.as_dimension::<_, Rate<Energy>>(product);
            k.finish(power, fl.every_mode(), class)
        });
        pumps.post(&mut fl, pump_power);
        body.add(fl.finish());

        let (mut mt, ports) = body.metabolism(None)?.parts();
        let burn = mt.reaction::<CapillaryBed, Glucose, _>(
            "cell burn",
            Proportions::<Glucose>::using(Space::Cells)
                .uses::<Oxygen, 6>(Space::Cells)
                .makes::<CarbonDioxide, 6>(Space::Cells)
                .makes::<Water, 6>(Space::Cells)
                .energy_into(Space::Thermal),
        );
        let demand = mt
            .site_parameter::<CapillaryBed, Rate<Glucose>>(key("mt.test-demand"), Admissible::nonnegative());
        let half =
            mt.site_parameter::<CapillaryBed, Oxygen>(key("mt.test-oxygen-half"), Admissible::positive());
        let per_energy = variant.raised.then(|| {
            mt.parameter::<Quotient<Glucose, Energy>>(
                key("mt.test-glucose-per-energy"),
                Admissible::positive(),
            )
        });
        let pump_read = variant.raised.then(|| ports.pump_work());
        let oxygen = burn.amount::<Oxygen>();
        let rate = mt.site_kernel(|mut k| {
            let (basal, half) = (k.site_parameter(&demand), k.site_parameter(&half));
            let total = match (&pump_read, &per_energy) {
                (Some(read), Some(per)) => {
                    let power = read.at_bed(&mut k);
                    let per = k.parameter(per);
                    let extra = k.multiply(power, per);
                    let extra = k.as_dimension::<_, Rate<Glucose>>(extra);
                    k.add(basal, extra)
                }
                _ => basal,
            };
            let (oxygen, held) = (k.at_site(&oxygen), k.at_site(&oxygen));
            let reach = k.add(held, half);
            let share = k.divide(oxygen, reach);
            let share = k.as_dimension::<_, Dimensionless>(share);
            let value = k.scale(total, share);
            k.finish(value, mt.every_mode(), class)
        });
        mt.react_at(&burn, rate);
        let route = ports.bed_heat(&mut mt);
        let stored = route.from_amount::<Energy>();
        let speed = mt.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
            key("mt.test-bed-heat-speed"),
            Admissible::nonnegative(),
        );
        let passing = mt.site_kernel(|mut k| {
            let (held, zero, speed) = (k.at_site(&stored), k.zero(), k.site_parameter(&speed));
            let value = k.relax(held, zero, speed);
            k.finish(value, mt.every_mode(), class)
        });
        mt.transfer_at(&route, passing);
        body.add(mt.finish());

        let (mut laws, ports) = body.boundary()?.parts();
        let glucose = laws.parameter::<Rate<Glucose>>(key("bench.glucose-supply"), Admissible::nonnegative());
        let oxygen = laws.parameter::<Rate<Oxygen>>(key("bench.oxygen-supply"), Admissible::nonnegative());
        let out_s = laws.parameter::<Rate<Dimensionless>>(key("bench.out-speed"), Admissible::nonnegative());
        let heat = laws.parameter::<Rate<Dimensionless>>(key("bench.heat-speed"), Admissible::nonnegative());
        for name in ["first glucose in", "second glucose in"] {
            supplied(&mut laws, &ports, name, &glucose, class)?;
        }
        for name in ["first oxygen in", "second oxygen in"] {
            supplied(&mut laws, &ports, name, &oxygen, class)?;
        }
        for name in ["first glucose out", "second glucose out"] {
            cleared::<Glucose>(&mut laws, &ports, name, &out_s, class)?;
        }
        for name in ["first oxygen out", "second oxygen out"] {
            cleared::<Oxygen>(&mut laws, &ports, name, &out_s, class)?;
        }
        for name in ["first co2 out", "second co2 out"] {
            cleared::<CarbonDioxide>(&mut laws, &ports, name, &out_s, class)?;
        }
        for name in ["first water out", "second water out"] {
            cleared::<Water>(&mut laws, &ports, name, &out_s, class)?;
        }
        cleared::<Energy>(&mut laws, &ports, "heat", &heat, class)?;
        body.add(laws.finish());
        body.compile()
    })?;
    Ok(PumpBuilt {
        body,
        beds: [bed_one, bed_two],
        root: root.id(),
    })
}

fn pump_packet(
    built: &PumpBuilt,
    variant: PumpVariant,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    let (body, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    let e_per_k = 10.0;
    for (bed, work) in built.beds.into_iter().zip(variant.work) {
        packet.synthetic(
            key("fl.test-pump-k-rate"),
            Binding::Site(bed),
            Measure::<Rate<Potassium>>::new(work / e_per_k)?,
            SYNTHETIC,
        )?;
    }
    packet.synthetic(
        key("fl.test-na-per-k"),
        body,
        Measure::<Quotient<Sodium, Potassium>>::new(1.5)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("fl.test-energy-per-k"),
        body,
        Measure::<Quotient<Energy, Potassium>>::new(e_per_k)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("fl.test-ion-leak-speed"),
        body,
        Measure::<Rate<Dimensionless>>::new(0.1)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("mt.test-demand"),
        beds,
        Measure::<Rate<Glucose>>::new(DEMAND)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("mt.test-oxygen-half"),
        beds,
        Measure::<Oxygen>::new(OXYGEN_HALF)?,
        SYNTHETIC,
    )?;
    if variant.raised {
        packet.synthetic(
            key("mt.test-glucose-per-energy"),
            body,
            Measure::<Quotient<Glucose, Energy>>::new(1.0 / GLUCOSE_ENERGY)?,
            SYNTHETIC,
        )?;
    }
    packet.synthetic(
        key("mt.test-bed-heat-speed"),
        beds,
        Measure::<Rate<Dimensionless>>::new(BED_HEAT_SPEED)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("bench.glucose-supply"),
        body,
        Measure::<Rate<Glucose>>::new(GLUCOSE_SUPPLY)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("bench.oxygen-supply"),
        body,
        Measure::<Rate<Oxygen>>::new(OXYGEN_SUPPLY)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("bench.out-speed"),
        body,
        Measure::<Rate<Dimensionless>>::new(OUT_SPEED)?,
        SYNTHETIC,
    )?;
    packet.synthetic(
        key("bench.heat-speed"),
        body,
        Measure::<Rate<Dimensionless>>::new(HEAT_SPEED)?,
        SYNTHETIC,
    )?;
    let amount = |site, space, species| RowKind::Amount { site, space, species };
    for (bed, work) in built.beds.into_iter().zip(variant.work) {
        for space in [Space::Interstitium, Space::Cells] {
            packet.start(
                amount(bed, space, Species::Water),
                Measure::<Water>::new(1_000.0)?,
                SYNTHETIC,
            )?;
            packet.start(
                amount(bed, space, Species::Sodium),
                Measure::<Sodium>::new(100.0)?,
                SYNTHETIC,
            )?;
            packet.start(
                amount(bed, space, Species::Potassium),
                Measure::<Potassium>::new(100.0)?,
                SYNTHETIC,
            )?;
        }
        packet.start(
            amount(bed, Space::Cells, Species::Glucose),
            Measure::<Glucose>::new(1.0)?,
            SYNTHETIC,
        )?;
        packet.start(
            amount(bed, Space::Cells, Species::Oxygen),
            Measure::<Oxygen>::new(10.0)?,
            SYNTHETIC,
        )?;
        packet.start(
            amount(bed, Space::Cells, Species::CarbonDioxide),
            Measure::<CarbonDioxide>::new(6.0)?,
            SYNTHETIC,
        )?;
        packet.start(
            amount(bed, Space::Thermal, Species::Energy),
            Measure::<Energy>::new(150.0)?,
            SYNTHETIC,
        )?;
        packet.start(
            RowKind::Algebraic(Slot {
                law: LawName {
                    owner: "FL",
                    local: "paid pump work",
                },
                at: Context::Site(bed),
            }),
            Measure::<Rate<Energy>>::new(work)?,
            SYNTHETIC,
        )?;
    }
    packet.start(
        amount(built.root, Space::Thermal, Species::Energy),
        Measure::<Energy>::new(200.0)?,
        SYNTHETIC,
    )?;
    Ok(packet)
}

fn pump_certificate(body: &CompiledBody) -> Result<CertificatePolicy, AdmissionError> {
    let windows = SlidingWindows::new(NonZeroU64::new(60 * SECOND).expect("positive"), END_S * SECOND)
        .expect("windows");
    let basis = body.conserved_basis();
    let quantities = basis.ids().map(|quantity| {
        let (floor, relative) = (Measure::new(1e-9)?, Measure::new(1e-12)?);
        match quantity.book() {
            Book::Element(_) => QuantityPolicy::element(quantity, floor, relative, Measure::new(1e4)?),
            Book::Charge => QuantityPolicy::charge(quantity, Measure::<Charge>::new(1e-9)?, relative),
            Book::Energy | Book::Of(Species::Energy) => QuantityPolicy::new(
                quantity,
                Measure::<Energy>::new(1e-9)?,
                relative,
                Measure::<Energy>::new(1e4)?,
            ),
            Book::Of(Species::Water) => QuantityPolicy::new(
                quantity,
                Measure::<Water>::new(1e-9)?,
                relative,
                Measure::<Water>::new(1e4)?,
            ),
            Book::Of(Species::Sodium) => QuantityPolicy::new(
                quantity,
                Measure::<Sodium>::new(1e-9)?,
                relative,
                Measure::<Sodium>::new(1e4)?,
            ),
            Book::Of(Species::Potassium) => QuantityPolicy::new(
                quantity,
                Measure::<Potassium>::new(1e-9)?,
                relative,
                Measure::<Potassium>::new(1e4)?,
            ),
            Book::Of(Species::Glucose) => QuantityPolicy::new(
                quantity,
                Measure::<Glucose>::new(1e-9)?,
                relative,
                Measure::<Glucose>::new(1e4)?,
            ),
            Book::Of(Species::Oxygen) => QuantityPolicy::new(
                quantity,
                Measure::<Oxygen>::new(1e-9)?,
                relative,
                Measure::<Oxygen>::new(1e4)?,
            ),
            Book::Of(Species::CarbonDioxide) => QuantityPolicy::new(
                quantity,
                Measure::<CarbonDioxide>::new(1e-9)?,
                relative,
                Measure::<CarbonDioxide>::new(1e4)?,
            ),
            Book::Of(_) => Err(AdmissionError::QuantityDimension { quantity }),
        }
    });
    let quantities = quantities.collect::<Result<Vec<_>, _>>()?;
    CertificatePolicy::new(basis, quantities, ExpectedDrift::Zero, windows)
}

fn column_at(body: &CompiledBody, local: &str, bed: SiteId) -> usize {
    (body.columns().iter())
        .position(|col| col.origin().local == local && col.context() == Context::Site(bed))
        .unwrap_or_else(|| panic!("a {local} column at {bed:?}"))
}

fn pump_ran(variant: PumpVariant) -> Result<PumpSettled, Faulted> {
    let built = pump_built(variant).unwrap_or_else(|refused| panic!("{variant:?} refused: {refused:?}"));
    let body = &built.body;
    assert!(
        body.columns()
            .iter()
            .all(|col| col.receipt().is_none_or(|r| r.boundary() != "chemical energy"))
    );
    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(10 * SECOND));
    let packet = pump_packet(&built, variant).expect("a packet");
    let session = admit_fixture(
        body,
        packet,
        BoundaryPort::new(Vec::new()).expect("no event"),
        &core,
        &store,
    )
    .unwrap_or_else(|refused| panic!("{variant:?} not admitted: {refused:?}"));
    let amounts = || (body.rows().iter()).filter(|row| matches!(row.kind(), RowKind::Amount { .. }));
    let session = match run_until(session, SimTime::from_ns(END_S * SECOND)) {
        Ok(session) => session,
        Err(faulted) => {
            let refused = match faulted.fault().last_refusal() {
                Some(NumericalRefusal::TrialDomain { source }) => {
                    match body.refusal_sources()[source.index()] {
                        RefusalSource::Row { row } => Some(body.rows()[row.index()].kind()),
                        _ => None,
                    }
                }
                _ => None,
            };
            let view = faulted.record().accepted();
            let lowest = amounts()
                .map(|row| lead(view.value(row.id())))
                .fold(f64::INFINITY, |low, held| if held < low { held } else { low });
            return Err(Faulted {
                kind: faulted.fault().kind(),
                refused,
                lowest,
            });
        }
    };
    certify(
        &session.conservation(),
        &pump_certificate(body).expect("a policy"),
    )
    .unwrap_or_else(|failed| {
        panic!(
            "{variant:?} uncertified: {:?} {:?}",
            failed.check(),
            failed.quantity()
        )
    });
    let (from, to) = (
        extents(body, &session, FROM_S * SECOND),
        extents(body, &session, END_S * SECOND),
    );
    let rate_at = |local, bed| {
        let at = column_at(body, local, bed);
        (to[at] - from[at]) / (END_S - FROM_S) as f64
    };
    let receipt_over_run = (body.columns().iter().enumerate())
        .filter(|(_, col)| col.receipt().is_some_and(|r| r.boundary() == "chemical energy"))
        .map(|(at, _)| to[at])
        .sum();
    let view = session.record().accepted();
    let heat_at = |bed| {
        amounts()
            .find(|row| {
                row.kind()
                    == RowKind::Amount {
                        site: bed,
                        space: Space::Thermal,
                        species: Species::Energy,
                    }
            })
            .map(|row| lead(view.value(row.id())))
            .expect("the bed's heat")
    };
    let [b0, b1] = built.beds;
    Ok(PumpSettled {
        mean_burn_energy: [
            rate_at("cell burn", b0) * GLUCOSE_ENERGY,
            rate_at("cell burn", b1) * GLUCOSE_ENERGY,
        ],
        mean_to_core: [rate_at("bed heat", b0), rate_at("bed heat", b1)],
        mean_pump_work: [rate_at("paid pump work", b0), rate_at("paid pump work", b1)],
        bed_heat_at_end: [heat_at(b0), heat_at(b1)],
        receipt_over_run,
    })
}

#[test]
fn each_beds_paid_pump_work_is_paid_by_its_own_fuel_with_no_chemical_energy_receipt() {
    let base = pump_ran(PumpVariant {
        work: [WORK, WORK],
        raised: true,
    })
    .expect("base settled");
    let doubled = pump_ran(PumpVariant {
        work: [2.0 * WORK, WORK],
        raised: true,
    })
    .expect("doubled settled");
    for (label, settled, works) in [
        ("base", &base, [WORK, WORK]),
        ("doubled", &doubled, [2.0 * WORK, WORK]),
    ] {
        assert_eq!(settled.receipt_over_run, 0.0, "{label}: {settled:?}");
        for (i, work) in works.into_iter().enumerate() {
            let less = settled.mean_burn_energy[i] - work;
            assert!(
                (settled.mean_pump_work[i] - work).abs() <= 1e-9 * work,
                "{label} bed {i}: {settled:?}"
            );
            assert!(
                (settled.mean_to_core[i] - less).abs() <= 1e-6 * less,
                "{label} bed {i}: {settled:?}"
            );
        }
    }
    assert!(
        doubled.mean_burn_energy[0] > base.mean_burn_energy[0] + 0.5 * WORK,
        "bed 0 burn rises when bed 0 pump doubles: {base:?} vs {doubled:?}"
    );
    assert!(
        (doubled.mean_burn_energy[1] - base.mean_burn_energy[1]).abs() <= 1e-9 * base.mean_burn_energy[1],
        "bed 1 burn stays unmoved when only bed 0 pump doubles: {base:?} vs {doubled:?}"
    );
    assert!(
        (doubled.bed_heat_at_end[1] - base.bed_heat_at_end[1]).abs() <= 1e-9 * base.bed_heat_at_end[1],
        "bed 1 heat stays unmoved when only bed 0 pump doubles: {base:?} vs {doubled:?}"
    );
}

#[test]
fn with_the_burn_not_raised_each_beds_heat_settles_lower_by_its_pump_work_over_heat_speed() {
    let zero = pump_ran(PumpVariant {
        work: [0.0, 0.0],
        raised: false,
    })
    .expect("zero settled");
    let working = pump_ran(PumpVariant {
        work: [WORK, 2.0 * WORK],
        raised: false,
    })
    .expect("working settled");
    assert_eq!(zero.receipt_over_run, 0.0);
    assert_eq!(working.receipt_over_run, 0.0);
    for (i, work) in [WORK, 2.0 * WORK].into_iter().enumerate() {
        let lower = zero.bed_heat_at_end[i] - work / BED_HEAT_SPEED;
        assert!(
            (working.bed_heat_at_end[i] - lower).abs() <= 1e-6 * lower,
            "bed {i}: {working:?} against {lower}"
        );
    }
}

#[test]
fn pump_work_past_what_a_bed_can_burn_is_refused_at_that_beds_heat_with_no_store_below_zero() {
    let variant = PumpVariant {
        work: [PAST_THE_BURN, WORK],
        raised: true,
    };
    let faulted = match pump_ran(variant) {
        Err(faulted) => faulted,
        Ok(settled) => panic!("{variant:?} settled: {settled:?}"),
    };
    let bed_one = pump_built(variant).expect("a body").beds[0];
    assert_eq!(faulted.kind, EngineFaultKind::NoAdmissibleStep, "{faulted:?}");
    let heat = RowKind::Amount {
        site: bed_one,
        space: Space::Thermal,
        species: Species::Energy,
    };
    assert_eq!(faulted.refused, Some(heat), "{faulted:?}");
    assert!(faulted.lowest >= 0.0, "a store at {}", faulted.lowest);
}
