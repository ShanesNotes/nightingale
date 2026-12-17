//! The manufactured case. Two vessels `a -> b` hold water, `q = k (a - b)` with `k = g e`. A pulse of `P` enters
//! `a` over `[0, tau)` of each period `T`, and `P` leaves `b` evenly over the whole period, so
//!
//!     a' = -q + u(t)    b' = q - v    u = P / tau on [0, tau), else 0    v = P / T
//!
//! With `s = a + b` and `d = a - b`:
//!
//!     s' = u - v, which rises by `H = P (1 - tau / T)` and falls back, so `mean s = S + H / 2` for `S = s(0)`
//!     d' = -2 k d + u + v, whose integral over a closed cycle gives `mean d = (mean u + v) / (2 k) = v / k`
//!
//! So `mean a = (S + H / 2 + v / k) / 2`, and the elastance that makes the cycle mean of `a` equal `A` is
//!
//!     e = v / (g (2 A - S - H / 2))
//!
//! The ring of `N` intervals of two Radau IIA stages keeps both means exactly when the drive's edges sit on points.
//! Each interval moves `d` from the point before as `d_j = R d_(j-1) + (1 - R) D_j` for its drive's own level `D_j`,
//! so summing round the ring gives the same `v / k` whatever `R` is, and on a uniform ring the mean of the points of
//! the piecewise linear `s` is its integral. Only the wave's shape carries the grid's error: `d` steps by
//! `r = R(-2 k h)`, Radau's `R(z) = (1 + z / 3) / (1 - 2 z / 3 + z^2 / 6)`, where the continuous orbit decays by
//! `exp(-2 k h)`, and with `D1 = (P / tau + v) / (2 k)`, `D2 = v / (2 k)`, `E1 = r^(N tau / T)` and
//! `E2 = r^(N (1 - tau / T))`,
//!
//!     d(0) = (D2 (1 - E2) + D1 E2 (1 - E1)) / (1 - E1 E2)

use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_observe::*;
use ng_record::*;
use ng_validate::*;

mod dense;

const SECOND: u64 = 1_000_000_000;
const PERIOD_NS: u64 = SECOND;
const PULSE_NS: u64 = SECOND / 4;
/// Half a step of a reference core at `PERIOD_NS / 32` is one interval, so that core's orbit is these points'.
const INTERVALS: u32 = 64;
const REFERENCE_NS: u64 = PERIOD_NS / 32;

const DELIVERED: f64 = 8.0;
const CONDUCTANCE: f64 = 0.5;
const TOTAL: f64 = 100.0;
const MEAN_A: f64 = 55.5;
const GUESS: f64 = 1.0;
const START: [f64; 2] = [53.0, 47.0];

const PULSE: &str = "pulse";
const DRAIN: &str = "drain";
const GAUGE: &str = "a synthetic gauge";
const E: ParameterKey = ParameterKey::new("cv.e");
const G: ParameterKey = ParameterKey::new("cv.g");
const TONE: ParameterKey = ParameterKey::new("cv.tone");
const RATIO: ParameterKey = ParameterKey::new("cv.ratio");
const DOUBLED: ParameterKey = ParameterKey::new("cv.doubled");
const PACE: ParameterKey = ParameterKey::new("cv.pace");
const SET: ParameterKey = ParameterKey::new("cv.set");
const KNOTS: ParameterKey = ParameterKey::new("cv.knots");
const WOBBLE: ParameterKey = ParameterKey::new("cv.wobble");
const MEAN: AnchorId = AnchorId::new("fixture.mean-a");
const NETWORK: Binding = Binding::Network(Network::Vascular);
const NOTE: &str = "synthetic";
const SETTLED: &str = "settled";
const READING: &str = "reading";
const ECHO: &str = "echo";
/// Three units of water over the one second of the instant's delivery.
const CHANNEL_FLOW: f64 = 3.0;

fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}

fn measure<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn count(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).expect("not zero")
}

fn hi(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}

fn name(local: &'static str) -> LawName {
    LawName { owner: "CV", local }
}

fn lumen(site: SiteId) -> RowKind {
    RowKind::Amount {
        site,
        space: Space::Lumen,
        species: Species::Water,
    }
}

fn reference(interval_ns: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(interval_ns)
}

fn cycle(intervals: u32) -> Cycle {
    let intervals = NonZeroU32::new(intervals).expect("not zero");
    Cycle::new(count(PERIOD_NS), intervals).expect("even")
}

fn steady_k() -> f64 {
    let v = DELIVERED / seconds(PERIOD_NS);
    let rise = DELIVERED * (1.0 - PULSE_NS as f64 / PERIOD_NS as f64);
    v / (2.0 * MEAN_A - TOTAL - rise / 2.0)
}

fn seconds(ns: u64) -> f64 {
    ns as f64 / SECOND as f64
}

fn fitted_elastance() -> f64 {
    steady_k() / CONDUCTANCE
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Plain,
    /// Its laws in the minutes band, so an instant anchor on an amount is legal.
    Slow,
    /// A memory row that reads four more parameters, for the provenance kinds the flow has no slot for.
    Extra,
    Hazard,
    /// A hazard whose rate reads a memory row, so its stage row has an entry off its diagonal.
    HazardReads,
    PinnedRead,
    PinnedRelax,
    Divided,
    Forced,
    PeriodRead,
    /// An algebraic row in the boundary reads a drive, in the minutes band, so an instant anchor can hold on it.
    Instant,
    Apart,
}

struct Body {
    body: CompiledBody,
    a: SiteId,
    b: SiteId,
}

fn declared(variant: Variant) -> Result<Body, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let a = map.site::<VesselSegment>("a", origin());
    let b = map.site::<VesselSegment>("b", origin());
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    if variant == Variant::Apart {
        let c = map.site::<VesselSegment>("c", origin());
        let d = map.site::<VesselSegment>("d", origin());
        map.contain(root.id(), c.id());
        map.contain(root.id(), d.id());
        map.connect(Network::Vascular, c.id(), d.id());
    }
    let mut schema = Schema::new(map.finish()?)?;
    schema.boundary::<Water>(PULSE, BoundaryDirection::IntoBody, a.id(), Space::Lumen)?;
    schema.boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, b.id(), Space::Lumen)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    let body = assemble(schema, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let e = laws.end_parameter::<Elastance>(E, Admissible::positive());
        let g = laws.edge_parameter::<_, Conductance<Water>>(G, Admissible::nonnegative());
        let class = match variant {
            Variant::Slow | Variant::Instant => RateClass::new(RateBand::Minutes, 60 * SECOND)?,
            _ => RateClass::new(RateBand::Wave, 3_600_000_000_000)?,
        };
        let forced = variant == Variant::Forced || variant == Variant::PeriodRead;
        let wobble = forced.then(|| laws.forcing("wobble", KNOTS, WOBBLE));
        let flow = laws.edge_kernel(|mut k| {
            let upstream = k.at_edge(&route.from_amount());
            let downstream = k.at_edge(&route.to_amount());
            let upstream = k.volume(upstream);
            let downstream = k.volume(downstream);
            let upstream_elastance = k.upstream_parameter(&e);
            let downstream_elastance = k.downstream_parameter(&e);
            let upstream = k.multiply(upstream_elastance, upstream);
            let downstream = k.multiply(downstream_elastance, downstream);
            let upstream = k.as_dimension::<_, Pressure>(upstream);
            let downstream = k.as_dimension::<_, Pressure>(downstream);
            let head = k.subtract(upstream, downstream);
            let conductance = k.edge_parameter(&g);
            let flow = k.conductance_flow(conductance, head);
            if let Some(wobble) = &wobble {
                let factor = k.forcing(wobble);
                let flow = k.scale(flow, factor);
                return k.finish(flow, laws.every_mode(), class);
            }
            if variant == Variant::Divided {
                let reach = k.at_edge(&route.from_amount());
                let reach = k.volume(reach);
                let below = k.at_edge(&route.to_amount());
                let below = k.volume(below);
                let share = k.divide(reach, below);
                let share = k.as_dimension::<_, Dimensionless>(share);
                let flow = k.scale(flow, share);
                return k.finish(flow, laws.every_mode(), class);
            }
            k.finish(flow, laws.every_mode(), class)
        });
        laws.transfer_along(&route, flow);
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        match variant {
            Variant::Plain
            | Variant::Slow
            | Variant::Divided
            | Variant::Forced
            | Variant::PeriodRead
            | Variant::Instant
            | Variant::Apart => {}
            Variant::Extra => {
                let tone = laws.parameter::<Dimensionless>(TONE, Admissible::finite());
                let ratio = laws.parameter::<Dimensionless>(RATIO, Admissible::finite());
                let doubled = laws.parameter::<Dimensionless>(DOUBLED, Admissible::finite());
                let speed = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
                let settled = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                let rate = laws.kernel(|mut k| {
                    let (tone, ratio, doubled) =
                        (k.parameter(&tone), k.parameter(&ratio), k.parameter(&doubled));
                    let sum = k.add(tone, ratio);
                    let target = k.add(sum, doubled);
                    let current = k.state(&settled);
                    let speed = k.parameter(&speed);
                    let rate = k.relax(target, current, speed);
                    k.finish(rate, laws.every_mode(), beat)
                });
                laws.memory_rate(&settled, rate);
            }
            Variant::Hazard | Variant::HazardReads => {
                let pace = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::nonnegative());
                let dice = laws.stream("beat");
                let integral = laws.state::<Dimensionless>("hazard", Admissible::nonnegative());
                let [sinus, ectopic] = laws.modes("rhythm", ["sinus", "ectopic"]);
                let reads = (variant == Variant::HazardReads).then(|| {
                    let set = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                    let settled = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                    let relaxing = laws.kernel(|mut k| {
                        let (target, current, speed) =
                            (k.parameter(&set), k.state(&settled), k.parameter(&pace));
                        let rate = k.relax(target, current, speed);
                        k.finish(rate, laws.every_mode(), beat)
                    });
                    laws.memory_rate(&settled, relaxing);
                    settled
                });
                let rate = laws.kernel(|mut k| {
                    let rate = k.parameter(&pace);
                    if let Some(settled) = &reads {
                        let share = k.state(settled);
                        let rate = k.scale(rate, share);
                        return k.finish(rate, laws.every_mode(), beat);
                    }
                    k.finish(rate, laws.every_mode(), beat)
                });
                laws.memory_rate(&integral, rate);
                laws.hazard(HazardGuard::new(&integral, &dice, sinus.to(&ectopic)?));
            }
            Variant::PinnedRead => {
                let set = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                let read = laws.algebraic::<Dimensionless>("read", Admissible::finite());
                let closure = laws.kernel(|mut k| {
                    let x = k.algebraic(&read);
                    let p = k.parameter(&set);
                    let residual = k.subtract(x, p);
                    k.finish(residual, laws.every_mode(), beat)
                });
                laws.residual(&read, closure);
            }
            Variant::PinnedRelax => {
                let set = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                let speed = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
                let settled = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                let rate = laws.kernel(|mut k| {
                    let target = k.parameter(&set);
                    let current = k.state(&settled);
                    let speed = k.parameter(&speed);
                    let rate = k.relax(target, current, speed);
                    k.finish(rate, laws.every_mode(), beat)
                });
                laws.memory_rate(&settled, rate);
            }
        }
        body.add(laws.finish());
        let (mut laws, ports) = body.boundary()?.parts();
        for boundary in [PULSE, DRAIN] {
            let BoundaryRoute { route: pair, drive } = ports.route::<Water>(boundary)?;
            let rate = laws.kernel(|mut k| {
                let value = k.read(&drive);
                k.finish(value, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&pair, rate));
            if variant == Variant::PeriodRead && boundary == PULSE {
                let period = laws.parameter::<Time>(KNOTS, Admissible::positive());
                let timed = laws.algebraic::<Product<Rate<Water>, Time>>(READING, Admissible::finite());
                let closure = laws.kernel(|mut k| {
                    let x = k.algebraic(&timed);
                    let drive = k.read(&drive);
                    let period = k.parameter(&period);
                    let product = k.multiply(drive, period);
                    let residual = k.subtract(x, product);
                    k.finish(residual, laws.every_mode(), class)
                });
                laws.residual(&timed, closure);
            }
            if variant == Variant::Instant && boundary == PULSE {
                let gain = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                let reading = laws.algebraic::<Rate<Water>>(READING, Admissible::finite());
                let closure = laws.kernel(|mut k| {
                    let x = k.algebraic(&reading);
                    let drive = k.read(&drive);
                    let gain = k.parameter(&gain);
                    let scaled = k.scale(drive, gain);
                    let residual = k.subtract(x, scaled);
                    k.finish(residual, laws.every_mode(), class)
                });
                laws.residual(&reading, closure);
                let echo = laws.algebraic::<Rate<Water>>(ECHO, Admissible::finite());
                let copy = laws.kernel(|mut k| {
                    let x = k.algebraic(&echo);
                    let read = k.algebraic(&reading);
                    let residual = k.subtract(x, read);
                    k.finish(residual, laws.every_mode(), class)
                });
                laws.residual(&echo, copy);
            }
        }
        body.add(laws.finish());
        body.compile()
    })?;
    Ok(Body {
        body,
        a: a.id(),
        b: b.id(),
    })
}

fn water(tag: &[u8], index: u64, boundary: &'static str, from: u64, to: u64, amount: f64) -> BoundaryEvent {
    let mut id = tag.to_vec();
    id.extend_from_slice(&index.to_be_bytes());
    let delivery = WaterDelivery {
        boundary,
        amount: measure(amount),
        ends: at(to),
    };
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(&id)),
        at(from),
        BoundaryInput::Water(delivery),
    )
}

fn deliveries(cycles: core::ops::Range<u64>) -> Vec<BoundaryEvent> {
    let mut events = Vec::new();
    for index in cycles {
        let from = index * PERIOD_NS;
        events.push(water(b"pulse", index, PULSE, from, from + PULSE_NS, DELIVERED));
        events.push(water(b"drain", index, DRAIN, from, from + PERIOD_NS, DELIVERED));
    }
    events
}

fn port(cycles: core::ops::Range<u64>) -> BoundaryPort {
    BoundaryPort::new(deliveries(cycles)).expect("parsed")
}

fn empty_port() -> BoundaryPort {
    BoundaryPort::new(Vec::new()).expect("no event")
}

struct PulsatileCase {
    declared: Body,
    lens: ObservationLens,
    intervals: u32,
    cycles: u64,
}
impl PulsatileCase {
    fn new(variant: Variant) -> Self {
        let declared = declared(variant).expect("a body");
        let lens = gauges(&declared, GAUGE, u64::from(INTERVALS));
        Self {
            declared,
            lens,
            intervals: INTERVALS,
            cycles: 4,
        }
    }
    fn plain() -> Self {
        Self::new(Variant::Plain)
    }
    fn with_intervals(self, intervals: u32) -> Self {
        let lens = gauges(&self.declared, GAUGE, u64::from(intervals));
        Self {
            intervals,
            lens,
            ..self
        }
    }
    fn body(&self) -> &CompiledBody {
        &self.declared.body
    }
    fn a(&self) -> RowKind {
        lumen(self.declared.a)
    }
    fn b(&self) -> RowKind {
        lumen(self.declared.b)
    }
    fn row_a(&self) -> RowId {
        (self.body().rows().iter())
            .find(|row| row.kind() == self.a())
            .expect("the body declares it")
            .id()
    }
    fn row_b(&self) -> RowId {
        (self.body().rows().iter())
            .find(|row| row.kind() == self.b())
            .expect("the body declares it")
            .id()
    }
    fn mean_anchor(&self, id: AnchorId, row: RowKind, value: f64) -> Synthetic<Water> {
        let read = Snapshot::new(row, GAUGE, AnchorStatistic::CycleMean, measure::<Water>(value));
        Synthetic::new(id, read, NOTE)
    }
    fn packet_without_fit(&self) -> ParameterPacket<SyntheticFixture> {
        let mut packet = ParameterPacket::periodic(cycle(self.intervals));
        packet.within(admission_tolerance());
        let g = measure::<Conductance<Water>>(CONDUCTANCE);
        packet.synthetic(G, NETWORK, g, NOTE).expect("once");
        packet
            .start(self.a(), measure::<Water>(START[0]), NOTE)
            .expect("once");
        packet
            .start(self.b(), measure::<Water>(START[1]), NOTE)
            .expect("once");
        packet
    }
    fn packet(&self) -> ParameterPacket<SyntheticFixture> {
        let mut packet = self.packet_without_fit();
        packet
            .anchor(self.mean_anchor(MEAN, self.a(), MEAN_A))
            .expect("once");
        packet
            .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
            .expect("once");
        packet
    }
    fn system(&self, packet: ParameterPacket<SyntheticFixture>) -> InitializationSystem<'_> {
        let parameters = self.body().bind(packet).expect("bound");
        let request = InitializationRequest::at(at(0)).reading(&self.lens);
        self.body()
            .initialization(parameters, port(0..1), request)
            .expect("a system")
    }
    fn history(&self) -> MethodHistory {
        MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new())
    }
    fn admitted<'m>(&'m self, core: &'m dyn CoupledSolver, store: &'m dyn HistoryStore) -> Admitted<'m> {
        admit_solved(
            self.body(),
            self.packet(),
            port(0..self.cycles),
            core,
            &self.lens,
            store,
        )
        .expect("solved")
    }
}
impl ReplayCase for PulsatileCase {
    fn body(&self) -> &CompiledBody {
        &self.declared.body
    }
    fn end(&self) -> SimTime {
        at(self.cycles * PERIOD_NS)
    }
    fn events(&self) -> Result<Vec<BoundaryEvent>, AdmissionError> {
        Ok(deliveries(1..self.cycles))
    }
    fn admit<'m>(
        &'m self,
        core: &'m dyn CoupledSolver,
        store: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        let boundary = BoundaryPort::new(deliveries(0..self.cycles))?;
        Ok(admit_solved(self.body(), self.packet(), boundary, core, &self.lens, store)?.session)
    }
    fn admit_withheld<'m>(
        &'m self,
        core: &'m dyn CoupledSolver,
        store: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        let boundary = BoundaryPort::new(deliveries(0..1))?;
        Ok(admit_solved(self.body(), self.packet(), boundary, core, &self.lens, store)?.session)
    }
}

fn gauges(body: &Body, method: &'static str, samples: u64) -> ObservationLens {
    let channels =
        [body.a, body.b].map(|site| ChannelSpec::new(method, lumen(site)).averaged(count(samples)));
    (body.body.lens(channels.into(), count(PERIOD_NS / samples))).expect("a lens")
}

fn step<'m>(session: Session<'m, Running>) -> Session<'m, Running> {
    let mut attempt = session.step();
    loop {
        attempt = match attempt {
            Step::Accepted(session, _) => return session,
            Step::Refused(session) => session.retry(),
            Step::Faulted(stopped) => panic!("{:?}", stopped.fault()),
        };
    }
}

fn cycle_means<'m>(
    mut session: Session<'m, Running>,
    lens: &ObservationLens,
    cycles: u64,
) -> (Vec<f64>, Session<'m, Running>) {
    let mut observer = Observer::new(lens, ObservationSeed::new([5, 6, 7, 8]));
    let view = session.observation(lens).expect("this body's lens");
    observer.advance(&view).expect("the first read");
    let mut means = Vec::new();
    while session.record().accepted().time() < at(cycles * PERIOD_NS) {
        session = step(session);
        let view = session.observation(lens).expect("this body's lens");
        for seen in observer.advance(&view).expect("the next revision") {
            if let (0, ObservedValue::Present(value)) = (seen.channel(), seen.value()) {
                means.push(hi(value));
            }
        }
    }
    (means, session)
}

fn record(provenance: &InitializationProvenance, name: ValueName) -> ValueRecord {
    *(provenance.values().iter())
        .find(|record| record.name == name)
        .expect("every value has a record")
}

#[test]
fn a_cycle_mean_anchor_is_met_as_a_cycle_mean_not_an_instant() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let Admitted { session, provenance } = case.admitted(&core, &store);
    let name = ValueName::Parameter {
        key: E,
        binding: NETWORK,
    };
    assert!((hi(record(&provenance, name).value) - fitted_elastance()).abs() < 1e-13);
    let instant = hi(session.record().accepted().value(case.row_a()));
    assert!(
        (instant - MEAN_A).abs() > 2.0,
        "the start is no cycle mean: {instant}"
    );
    // The core, doubled backward Euler, starts on the Radau orbit and not its own, so its first cycle's mean stands
    // off the anchor by its own error, a hundredth of the start's distance from the mean.
    let (means, _) = cycle_means(session, &case.lens, 1);
    assert!((means[0] - MEAN_A).abs() < 1e-2, "{means:?}");
}

#[test]
fn the_fit_is_its_closed_form_on_any_grid_because_the_ring_keeps_the_means() {
    let store = MemoryStore::default();
    for intervals in [4, 8, 64, 256] {
        let case = PulsatileCase::plain().with_intervals(intervals);
        let core = reference(REFERENCE_NS);
        let name = ValueName::Parameter {
            key: E,
            binding: NETWORK,
        };
        let solved = hi(record(&case.admitted(&core, &store).provenance, name).value);
        assert!(
            (solved - fitted_elastance()).abs() < 1e-12,
            "{intervals}: {solved}"
        );
    }
}

#[test]
fn the_start_state_is_the_point_of_the_radau_orbit() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let session = case.admitted(&core, &store).session;
    let start = hi(session.record().accepted().value(case.row_a()));
    let orbit = orbit_start(steady_k(), INTERVALS, INTERVALS / 4, radau);
    assert!((start - orbit).abs() < 1e-11, "{start} against {orbit}");
}

/// The start of `d`'s orbit at conductance times elastance `k`, with the pulse over the first `pulse` of `intervals`,
/// when each interval multiplies a deviation from the drive's own orbit by `per(-2 k h)`.
fn orbit_start(k: f64, intervals: u32, pulse: u32, per: impl Fn(f64) -> f64) -> f64 {
    let period = seconds(PERIOD_NS);
    let h = period / f64::from(intervals);
    let (v, tau) = (DELIVERED / period, h * f64::from(pulse));
    let (d1, d2) = ((DELIVERED / tau + v) / (2.0 * k), v / (2.0 * k));
    let r = per(-2.0 * k * h);
    let power = |steps: u32| (0..steps).fold(1.0, |product, _| product * r);
    let (e1, e2) = (power(pulse), power(intervals - pulse));
    let d = (d2 * (1.0 - e2) + d1 * e2 * (1.0 - e1)) / (1.0 - e1 * e2);
    (TOTAL + d) / 2.0
}

/// Two-stage Radau IIA's multiplier on `y' = lambda y` over one interval, at `z = lambda h`.
fn radau(z: f64) -> f64 {
    (1.0 + z / 3.0) / (1.0 - 2.0 * z / 3.0 + z * z / 6.0)
}

/// `exp(-2 k h)` per interval is the continuous orbit, whose start every grid approaches.
fn exact_start_a() -> f64 {
    orbit_start(steady_k(), 4, 1, exp)
}

/// Each halving of the interval must cut the start's distance from the continuous orbit by about eight, the third
/// order of a two-stage Radau IIA interval; a first-order stage cuts it by two. The bounds on the distance itself keep
/// an answer that is exact by accident, or zero everywhere, from passing on its ratios.
#[test]
fn a_radau_cycle_closes_on_the_continuous_orbit_at_third_order() {
    let store = MemoryStore::default();
    let core = reference(REFERENCE_NS);
    let exact = exact_start_a();
    let distance = |intervals: u32| {
        let case = PulsatileCase::plain().with_intervals(intervals);
        let session = case.admitted(&core, &store).session;
        (hi(session.record().accepted().value(case.row_a())) - exact).abs()
    };
    let distances: Vec<f64> = [8, 16, 32, 64].into_iter().map(distance).collect();
    assert!(distances[0] > 1e-5 && distances[3] < 1e-6, "{distances:?}");
    for pair in distances.windows(2) {
        let ratio = pair[0] / pair[1];
        assert!((7.5..8.5).contains(&ratio), "{ratio} in {distances:?}");
    }
}

/// A conductance so large that each interval meets the flow's decay thousands of times over, with the pulse over the
/// first interval alone. An interval that keeps a stiff deviation's size, as the trapezoid flips it, leaves an even
/// ring with no rank there; a damping one admits odd and even rings alike, each on its own orbit in closed form.
#[test]
fn a_stiff_row_driven_inside_the_beat_is_admitted_on_odd_and_even_rings() {
    let store = MemoryStore::default();
    let (elastance, conductance) = (2.0, 5_000.0);
    for intervals in [2_u32, 4, 5, 8, 25] {
        let case = PulsatileCase::plain().with_intervals(intervals);
        let step = PERIOD_NS / u64::from(intervals);
        let mut packet = ParameterPacket::periodic(cycle(intervals));
        packet.within(admission_tolerance());
        let g = measure::<Conductance<Water>>(conductance);
        packet.synthetic(G, NETWORK, g, NOTE).expect("once");
        (packet.synthetic(E, NETWORK, measure::<Elastance>(elastance), NOTE)).expect("once");
        packet
            .start(case.a(), measure::<Water>(START[0]), NOTE)
            .expect("once");
        packet
            .start(case.b(), measure::<Water>(START[1]), NOTE)
            .expect("once");
        let boundary = BoundaryPort::new(vec![
            water(b"first interval", 0, PULSE, 0, step, DELIVERED),
            water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
        ])
        .expect("parsed");
        let core = reference(step);
        let solved = admit_solved(case.body(), packet, boundary, &core, &case.lens, &store);
        let session = solved
            .unwrap_or_else(|failure| panic!("{intervals}: {failure:?}"))
            .session;
        let start = hi(session.record().accepted().value(case.row_a()));
        let orbit = orbit_start(elastance * conductance, intervals, 1, radau);
        assert!(
            (start - orbit).abs() < 1e-11,
            "{intervals}: {start} against {orbit}"
        );
    }
}

#[test]
fn an_instant_anchor_on_a_pulsatile_row_is_refused_and_on_a_slow_row_is_read() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let read = Snapshot::new(
        case.a(),
        GAUGE,
        AnchorStatistic::Instant,
        measure::<Water>(MEAN_A),
    );
    let mut packet = case.packet_without_fit();
    packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::InstantOnPulsatile { anchor: MEAN })
    );

    let slow = declared(Variant::Slow).expect("a body");
    let bare = ChannelSpec::new(GAUGE, lumen(slow.a));
    let lens = slow.body.lens(vec![bare], count(SECOND)).expect("a lens");
    let packet = |value| {
        let mut packet = ParameterPacket::new();
        let read = Snapshot::new(
            lumen(slow.a),
            GAUGE,
            AnchorStatistic::Instant,
            measure::<Water>(value),
        );
        packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
        packet
            .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
            .expect("once");
        let g = measure::<Conductance<Water>>(CONDUCTANCE);
        packet.synthetic(G, NETWORK, g, NOTE).expect("once");
        packet
            .start(lumen(slow.a), measure::<Water>(START[0]), NOTE)
            .expect("once");
        packet
            .start(lumen(slow.b), measure::<Water>(START[1]), NOTE)
            .expect("once");
        packet
    };
    let core = reference(SECOND);
    assert!(admit_solved(&slow.body, packet(START[0]), empty_port(), &core, &lens, &store).is_ok());
    assert_eq!(
        admit_solved(
            &slow.body,
            packet(START[0] + 1.0),
            empty_port(),
            &core,
            &lens,
            &store
        )
        .err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Anchor(MEAN)
        })
    );
}

#[test]
fn a_cycle_mean_anchor_needs_a_cycle() {
    let case = PulsatileCase::plain();
    let mut packet = ParameterPacket::new();
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), MEAN_A))
        .expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::NoCycle { anchor: MEAN })
    );
}

#[test]
fn an_anchor_no_channel_reads_by_its_method_and_window_is_refused() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let refused = Some(InitializationFailure::Admission(AdmissionError::AnchorUnread {
        anchor: MEAN,
    }));
    let solved = |lens: &ObservationLens| {
        admit_solved(case.body(), case.packet(), port(0..1), &core, lens, &store).err()
    };
    let other_method = gauges(&case.declared, "another method", u64::from(INTERVALS));
    assert_eq!(solved(&other_method), refused);
    let grid = count(PERIOD_NS / u64::from(INTERVALS));
    let half_a_cycle = ChannelSpec::new(GAUGE, case.a()).averaged(count(32));
    let half_a_cycle = case.body().lens(vec![half_a_cycle], grid).expect("a lens");
    assert_eq!(solved(&half_a_cycle), refused);
    let half_on_a_finer_grid = ChannelSpec::new(GAUGE, case.a()).averaged(count(64));
    let half_on_a_finer_grid = (case
        .body()
        .lens(vec![half_on_a_finer_grid], count(PERIOD_NS / 128)))
    .expect("a lens");
    assert_eq!(solved(&half_on_a_finer_grid), refused);
    let other_row = ChannelSpec::new(GAUGE, case.b()).averaged(count(64));
    let other_row = case.body().lens(vec![other_row], grid).expect("a lens");
    assert_eq!(solved(&other_row), refused);
    let other_body = PulsatileCase::new(Variant::Slow);
    assert_eq!(solved(&other_body.lens), refused);
    let one_instant_a_beat = ChannelSpec::new(GAUGE, case.a());
    let one_instant_a_beat = (case.body().lens(vec![one_instant_a_beat], count(PERIOD_NS))).expect("a lens");
    assert_eq!(solved(&one_instant_a_beat), refused);
    let coarser_than_the_ring = gauges(&case.declared, GAUGE, 32);
    assert_eq!(solved(&coarser_than_the_ring), refused);
    let off_the_rings_points = gauges(&case.declared, GAUGE, 125);
    assert_eq!(solved(&off_the_rings_points), refused);
    let finer_than_the_ring = gauges(&case.declared, GAUGE, 128);
    assert_eq!(solved(&finer_than_the_ring), refused);
    let parameters = case.body().bind(case.packet()).expect("bound");
    let unread = InitializationRequest::at(at(0));
    assert_eq!(
        case.body().initialization(parameters, port(0..1), unread).err(),
        Some(AdmissionError::AnchorUnread { anchor: MEAN })
    );
}

#[test]
fn the_lens_that_reads_an_anchor_moves_no_bit_of_the_start() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let wider = {
        let extra = ChannelSpec::new("a bare gauge", case.b());
        let channels = vec![ChannelSpec::new(GAUGE, case.a()).averaged(count(64)), extra];
        (case.body().lens(channels, count(PERIOD_NS / 64))).expect("a lens")
    };
    let one = case.admitted(&core, &store).session;
    let other = admit_solved(
        case.body(),
        case.packet(),
        port(0..case.cycles),
        &core,
        &wider,
        &store,
    )
    .expect("solved")
    .session;
    assert_eq!(one.record().seal(), other.record().seal());
}

#[test]
fn an_initializer_that_returns_its_guess_is_refused_with_the_row_named() {
    let case = PulsatileCase::plain();
    let system = case.system(case.packet());
    let guess = system.workspace();
    let row = AdmissionRow::Body(case.body().rows()[0].id());
    assert_eq!(
        system.admit(guess, case.history()).err(),
        Some(InitializationFailure::Inconsistent { row })
    );
}

/// The steady orbit of an even drive: `d = v / k` at every point, so the packet's own values solve the ring.
fn steady_packet(case: &PulsatileCase) -> (ParameterPacket<SyntheticFixture>, BoundaryPort, f64) {
    steady_packet_missing(case, 0.0)
}

fn steady_packet_missing(
    case: &PulsatileCase,
    by: f64,
) -> (ParameterPacket<SyntheticFixture>, BoundaryPort, f64) {
    let elastance = 2.0;
    let difference = DELIVERED / (CONDUCTANCE * elastance);
    let (a, b) = ((TOTAL + difference) / 2.0, (TOTAL - difference) / 2.0);
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet.start(case.a(), measure::<Water>(a), NOTE).expect("once");
    packet.start(case.b(), measure::<Water>(b), NOTE).expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), a + by))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(elastance), MEAN)
        .expect("once");
    let events = vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
    ];
    (packet, BoundaryPort::new(events).expect("parsed"), a)
}

fn steady_system<'m>(
    case: &'m PulsatileCase,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
) -> InitializationSystem<'m> {
    let parameters = case.body().bind(packet).expect("bound");
    let lens = gauges(&case.declared, GAUGE, 4);
    let request = InitializationRequest::at(at(0)).reading(&lens);
    (case.body().initialization(parameters, boundary, request)).expect("a system")
}

#[test]
fn a_guess_that_already_solves_the_system_is_admitted() {
    let case = PulsatileCase::plain();
    let (packet, boundary, _) = steady_packet(&case);
    let system = steady_system(&case, packet, boundary);
    let guess = system.workspace();
    assert!(system.admit(guess, case.history()).is_ok());
}

#[test]
fn a_judged_start_under_another_history_is_that_historys_admission_of_it() {
    let case = PulsatileCase::plain();
    let other = MethodHistory::new(Digest::of_canonical(b"another schema"), at(0), vec![3]);
    let admitted = |history: MethodHistory| {
        let (packet, boundary, _) = steady_packet(&case);
        let system = steady_system(&case, packet, boundary);
        let guess = system.workspace();
        system.admit(guess, history).expect("admitted")
    };
    let first = admitted(case.history());
    let reused = first.with_history(other.clone());
    let fresh = admitted(other);
    assert_ne!(reused.packet_hash(), first.packet_hash());
    assert_eq!(reused.packet_hash(), fresh.packet_hash());
    assert_eq!(reused.model_hash(), fresh.model_hash());
    assert_eq!(reused.provenance(), fresh.provenance());
    assert_eq!(reused.into_parts().canonical(), fresh.into_parts().canonical());
    let again = first.with_history(case.history());
    assert_eq!(again.packet_hash(), first.packet_hash());
    assert_eq!(again.into_parts().canonical(), first.into_parts().canonical());
}

#[test]
fn a_solved_orbit_that_misses_a_second_anchor_is_refused_with_that_anchor_named() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let second = AnchorId::new("fixture.mean-b");
    let mut packet = case.packet();
    packet
        .anchor(case.mean_anchor(second, case.b(), 1.0))
        .expect("once");
    let core = reference(REFERENCE_NS);
    assert_eq!(
        admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Anchor(second)
        })
    );
}

#[test]
fn a_moved_conserved_total_is_refused_with_its_quantity() {
    let case = PulsatileCase::plain();
    let quantity = case.body().conserved_basis().combinations()[0].id();
    for change in [0.5, -0.5] {
        let (packet, boundary, _) = steady_packet(&case);
        let system = steady_system(&case, packet, boundary);
        let mut moved = system.workspace();
        // Both vessels at every stage move alike, so every stage still holds and the total speaks first.
        let stages = moved.fitted_slots().start;
        for unknown in moved.unknowns_mut().iter_mut().take(stages) {
            *unknown += change;
        }
        assert_eq!(
            system.admit(moved, case.history()).err(),
            Some(InitializationFailure::Inconsistent {
                row: AdmissionRow::Total(quantity)
            })
        );
    }
}

fn sized_packet(case: &PulsatileCase) -> ParameterPacket<SyntheticFixture> {
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    packet
}

#[test]
fn a_rows_natural_size_scales_what_it_is_held_to() {
    let case = PulsatileCase::new(Variant::Slow);
    let moved_by = |sizes: f64| {
        let mut packet = sized_packet(&case);
        for row in [case.a(), case.b()] {
            packet.row_scale(row, measure::<Water>(sizes)).expect("once");
        }
        let parameters = case.body().bind(packet).expect("bound");
        let request = InitializationRequest::at(at(0));
        let system = (case.body().initialization(parameters, empty_port(), request)).expect("a system");
        let mut moved = system.workspace();
        moved.unknowns_mut()[0] += 2e-9;
        moved.unknowns_mut()[1] += 2e-9;
        system.admit(moved, case.history()).err()
    };
    assert_eq!(
        moved_by(1.0),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(case.body().rows()[0].id())
        })
    );
    assert_eq!(moved_by(1_000.0), None);
}

#[test]
fn a_row_size_that_names_no_row_or_is_not_a_size_is_refused() {
    let case = PulsatileCase::new(Variant::Slow);
    let refused = |row: RowKind| Some(AdmissionError::RowScale { row });
    let mut packet = sized_packet(&case);
    packet.row_scale(case.a(), measure::<Water>(1.0)).expect("once");
    assert_eq!(
        packet.row_scale(case.a(), measure::<Water>(2.0)).err(),
        refused(case.a())
    );
    let elsewhere = RowKind::Memory(
        LawName {
            owner: "NS",
            local: "no such row",
        }
        .into(),
    );
    let mut packet = sized_packet(&case);
    packet.row_scale(elsewhere, measure::<Water>(1.0)).expect("once");
    assert_eq!(case.body().bind(packet).err(), refused(elsewhere));
    let mut packet = sized_packet(&case);
    packet
        .row_scale(case.a(), measure::<Pressure>(1.0))
        .expect("once");
    assert_eq!(case.body().bind(packet).err(), refused(case.a()));
    for size in [0.0, -1.0] {
        let mut packet = sized_packet(&case);
        packet.row_scale(case.a(), measure::<Water>(size)).expect("once");
        assert_eq!(case.body().bind(packet).err(), refused(case.a()));
    }
}

/// Each row moves inside its own scale at an instant, and together they move the total past its own.
#[test]
fn an_instant_moves_no_conserved_total_past_its_scale() {
    let case = PulsatileCase::new(Variant::Slow);
    let lens = case.body().lens(Vec::new(), count(SECOND)).expect("a lens");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    let parameters = case.body().bind(packet).expect("bound");
    let request = InitializationRequest::at(at(0)).reading(&lens);
    let system = (case.body().initialization(parameters, empty_port(), request)).expect("a system");
    let mut moved = system.workspace();
    moved.unknowns_mut()[0] += 9e-10;
    moved.unknowns_mut()[1] += 9e-10;
    let quantity = case.body().conserved_basis().combinations()[0].id();
    assert_eq!(
        system.admit(moved, case.history()).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Total(quantity)
        })
    );
}

#[test]
fn a_witness_that_breaks_one_stage_at_one_point_is_refused_with_its_row() {
    let case = PulsatileCase::plain();
    for (point, change) in [(1, 1e-3), (2, -1e-3), (3, 1e-3)] {
        let (packet, boundary, _) = steady_packet(&case);
        let system = steady_system(&case, packet, boundary);
        let mut witness = system.workspace();
        let slot = witness.endpoint(point).start;
        witness.unknowns_mut()[slot] += change;
        assert_eq!(
            system.admit(witness, case.history()).err(),
            Some(InitializationFailure::Inconsistent {
                row: AdmissionRow::Body(case.row_a())
            }),
            "point {point}"
        );
    }
}

#[test]
fn a_witness_that_holds_every_row_and_misses_its_anchor_is_refused_with_the_anchor_named() {
    let case = PulsatileCase::plain();
    for by in [1.0, -1.0] {
        let (packet, boundary, _) = steady_packet_missing(&case, by);
        let system = steady_system(&case, packet, boundary);
        let guess = system.workspace();
        assert_eq!(
            system.admit(guess, case.history()).err(),
            Some(InitializationFailure::Inconsistent {
                row: AdmissionRow::Anchor(MEAN)
            })
        );
    }
}

#[test]
fn a_net_boundary_flow_over_the_cycle_is_refused_with_its_quantity() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let short_by = |short: f64| {
        let boundary = BoundaryPort::new(vec![
            water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED),
            water(b"short drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED - short),
        ])
        .expect("parsed");
        admit_solved(case.body(), case.packet(), boundary, &core, &case.lens, &store).err()
    };
    let quantity = case.body().conserved_basis().combinations()[0].id();
    let refused = Some(InitializationFailure::NetBoundaryFlow { quantity });
    assert_eq!(short_by(1.0), refused);
    assert_eq!(short_by(1e-8), refused);
    assert_eq!(short_by(1e-10), None);
}

fn routed<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
    let BoundaryRoute { route, drive } = ports.route::<Q>(name)?;
    let rate = laws.kernel(|mut k| {
        let value = k.read(&drive);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn salt_pool() -> Result<(CompiledBody, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let gut = map.site::<VesselSegment>("gut", origin()).id();
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Sodium>(gut, Space::Lumen)?;
    schema.pool::<Chloride>(gut, Space::Lumen)?;
    schema.boundary::<Water>("water in", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    schema.boundary::<Sodium>("sodium in", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    schema.boundary::<Sodium>("sodium out", BoundaryDirection::OutOfBody, gut, Space::Lumen)?;
    schema.boundary::<Chloride>("chloride in", BoundaryDirection::IntoBody, gut, Space::Lumen)?;
    schema.boundary::<Chloride>("chloride out", BoundaryDirection::OutOfBody, gut, Space::Lumen)?;
    let body = assemble(schema, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        routed::<Water>(&mut laws, &ports, "water in")?;
        routed::<Sodium>(&mut laws, &ports, "sodium in")?;
        routed::<Sodium>(&mut laws, &ports, "sodium out")?;
        routed::<Chloride>(&mut laws, &ports, "chloride in")?;
        routed::<Chloride>(&mut laws, &ports, "chloride out")?;
        body.add(laws.finish());
        body.compile()
    })?;
    Ok((body, gut))
}

fn over_the_cycle<Q>(boundary: &'static str, amount: f64) -> Delivered<Q> {
    Delivered {
        boundary,
        amount: measure(amount),
        ends: at(PERIOD_NS),
    }
}

#[test]
fn a_cycle_whose_ions_each_hold_and_carry_charge_past_its_closure_is_refused_with_charge() {
    let (body, gut) = salt_pool().expect("a body");
    let lumen = |species| RowKind::Amount {
        site: gut,
        space: Space::Lumen,
        species,
    };
    let short_by = |a: f64| {
        let mut packet = ParameterPacket::periodic(cycle(4));
        packet.within(admission_tolerance());
        (packet.start(lumen(Species::Water), measure::<Water>(1_000.0), NOTE)).expect("once");
        (packet.start(lumen(Species::Sodium), measure::<Sodium>(100.0), NOTE)).expect("once");
        (packet.start(lumen(Species::Chloride), measure::<Chloride>(100.0), NOTE)).expect("once");
        let inputs = [
            BoundaryInput::Sodium(over_the_cycle("sodium in", 1.0)),
            BoundaryInput::Sodium(over_the_cycle("sodium out", 1.0 - a)),
            BoundaryInput::Chloride(over_the_cycle("chloride in", 1.0)),
            BoundaryInput::Chloride(over_the_cycle("chloride out", 1.0 + a)),
        ];
        let events = (inputs.into_iter().enumerate())
            .map(|(index, input)| {
                let id = InputId::new(Digest::of_canonical(&index.to_be_bytes()));
                BoundaryEvent::new(id, at(0), input)
            })
            .collect();
        let boundary = BoundaryPort::new(events).expect("parsed");
        let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
        let (system, solved) = solve_fixture(&body, packet, boundary, &lens, at(0)).expect("a system");
        let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
        system.admit(solved, history).err()
    };
    let quantity = (body.conserved_basis().ids())
        .find(|quantity| quantity.book() == Book::Charge)
        .expect("charge");
    assert_eq!(
        short_by(1e-10),
        Some(InitializationFailure::NetBoundaryFlow { quantity }),
        "charge's net 2e-10 is past 1e-12 of the gross 4 and inside each ion's 1.1e-9 and charge's own total's 1e-9"
    );
    assert_eq!(
        short_by(1e-12),
        None,
        "charge's net 2e-12 is inside 1e-12 of the gross 4, 4e-12"
    );
}

/// One pool's change does not fit in a float, so a difference taken before the sum loses what moved.
#[test]
fn a_total_moved_by_less_than_a_pools_rounding_is_refused() {
    const POOL: f64 = 1_099_511_627_776.0;
    let case = PulsatileCase::plain().with_intervals(4);
    let body = case.body();
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(ErrorScales::uniform(measure(1e-9), measure(0.0)).expect("scales"));
    let g = measure::<Conductance<Water>>(0.0);
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(1.0), NOTE)
        .expect("once");
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    for row in [case.a(), case.b()] {
        packet.start(row, measure::<Water>(POOL), NOTE).expect("once");
    }
    let parameters = body.bind(packet).expect("bound");
    let request = InitializationRequest::at(at(0));
    let system = (body.initialization(parameters, empty_port(), request)).expect("a system");
    let mut moved = system.workspace();
    let stages = moved.fitted_slots().start;
    for stage in moved.unknowns_mut()[..stages].chunks_mut(2) {
        stage[0] = POOL / 4.0 - 1.0 / 32_768.0;
        stage[1] = 7.0 * POOL / 4.0;
    }
    let quantity = body.conserved_basis().combinations()[0].id();
    assert_eq!(
        system.admit(moved, case.history()).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Total(quantity)
        })
    );
}

/// Two infinities compare equal, so a defect and a scale that both overflow must not stand.
#[test]
fn a_defect_that_overflows_is_refused_however_wide_the_tolerance() {
    let body = filter_body();
    let mut packet = ParameterPacket::new();
    packet.within(ErrorScales::uniform(measure(1.0), measure(2.0)).expect("scales"));
    let slow = measure::<Rate<Dimensionless>>(1e-100);
    packet.synthetic(PACE, Binding::Body, slow, NOTE).expect("once");
    let set = measure::<Dimensionless>(0.0);
    packet.synthetic(SET, Binding::Body, set, NOTE).expect("once");
    let nervous = |local| LawName { owner: "NS", local };
    let filter = RowKind::Memory(nervous("filter").into());
    let reading = RowKind::Algebraic(nervous("reading").into());
    (packet.start(filter, measure::<Dimensionless>(1.7e308), NOTE)).expect("once");
    (packet.start(reading, measure::<Dimensionless>(0.0), NOTE)).expect("once");
    let parameters = body.bind(packet).expect("bound");
    let request = InitializationRequest::at(at(0));
    let system = (body.initialization(parameters, empty_port(), request)).expect("a system");
    let mut moved = system.workspace();
    moved.unknowns_mut()[0] = -1e308;
    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    assert_eq!(
        system.admit(moved, history).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(body.rows()[0].id())
        })
    );
}

/// Every stage holds to its own scale and all of them lean one way: the flow lands on no one row.
#[test]
fn a_net_flow_spread_over_every_row_is_still_refused_with_its_quantity() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let (elastance, intervals) = (2.0, 16.0);
    let net = 8e-9;
    let flow = DELIVERED - net / 2.0;
    let difference = flow / (CONDUCTANCE * elastance);
    let (a, b) = ((TOTAL + difference) / 2.0, (TOTAL - difference) / 2.0);
    let mut packet = ParameterPacket::periodic(cycle(intervals as u32));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(elastance), NOTE)
        .expect("once");
    packet.start(case.a(), measure::<Water>(a), NOTE).expect("once");
    packet.start(case.b(), measure::<Water>(b), NOTE).expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"short out", 0, DRAIN, 0, PERIOD_NS, DELIVERED - net),
    ])
    .expect("parsed");
    let quantity = case.body().conserved_basis().combinations()[0].id();
    let core = reference(REFERENCE_NS);
    assert_eq!(
        admit_fixture(case.body(), packet, boundary, &core, &store).err(),
        Some(InitializationFailure::NetBoundaryFlow { quantity })
    );
}

/// The small vessel's last stage is the row the total replaced. A defect far past that row's own scale must be
/// read there, though the total beside it is large.
#[test]
fn the_row_a_total_replaced_is_read_at_its_own_scale() {
    let case = PulsatileCase::plain();
    let (small, large) = (1.0, 1e9);
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(4.0);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    let (at_a, at_b) = (Binding::Site(case.declared.a), Binding::Site(case.declared.b));
    let stiff = measure::<Elastance>(large / small);
    packet.synthetic(E, at_a, stiff, NOTE).expect("once");
    packet
        .synthetic(E, at_b, measure::<Elastance>(1.0), NOTE)
        .expect("once");
    packet
        .start(case.a(), measure::<Water>(small), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(large), NOTE)
        .expect("once");
    let parameters = case.body().bind(packet).expect("bound");
    let request = InitializationRequest::at(at(0)).reading(&case.lens);
    let system = (case.body().initialization(parameters, empty_port(), request)).expect("a system");
    let mut witness = system.workspace();
    let last = witness.endpoint(3).start;
    witness.unknowns_mut()[last + 1] += 5e-4;
    let row = AdmissionRow::Body(case.row_a());
    assert_eq!(
        system.admit(witness, case.history()).err(),
        Some(InitializationFailure::Inconsistent { row })
    );
}

#[test]
fn a_march_gives_a_guess_with_no_head_a_head_to_fit() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(50.0), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(50.0), NOTE)
        .expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), MEAN_A))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let core = reference(REFERENCE_NS);
    let admitted = admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store);
    assert!(admitted.is_ok());
}

#[test]
fn a_fit_outside_its_set_is_refused_by_its_key() {
    let case = PulsatileCase::plain();
    let (packet, boundary, _) = steady_packet(&case);
    let system = steady_system(&case, packet, boundary);
    let mut solved = system.workspace();
    let slots = solved.unknowns_mut().len();
    solved.unknowns_mut()[slots - 1] = -1.0;
    assert_eq!(
        system.admit(solved, case.history()).err(),
        Some(InitializationFailure::Admission(
            AdmissionError::ParameterOutsideSet {
                key: E,
                binding: NETWORK
            }
        ))
    );
}

#[test]
fn a_forcing_is_held_at_its_mean_around_the_ring() {
    let case = PulsatileCase::new(Variant::Forced);
    let (mut packet, boundary, _) = steady_packet(&case);
    packet
        .synthetic(KNOTS, Binding::Body, measure::<Time>(1.0), NOTE)
        .expect("once");
    let amplitude = measure::<Dimensionless>(0.5);
    packet
        .synthetic(WOBBLE, Binding::Body, amplitude, NOTE)
        .expect("once");
    let system = steady_system(&case, packet, boundary);
    let guess = system.workspace();
    assert!(system.admit(guess, case.history()).is_ok());
}

#[test]
fn a_fit_no_law_behind_its_anchor_reads_is_refused_by_its_key() {
    let forced = PulsatileCase::new(Variant::Forced);
    let second = AnchorId::new("fixture.mean-b");
    let (mut packet, _, a) = steady_packet(&forced);
    packet
        .anchor(forced.mean_anchor(second, forced.b(), TOTAL - a))
        .expect("once");
    packet
        .calibrated(KNOTS, Binding::Body, measure::<Time>(1.0), second)
        .expect("once");
    let amplitude = measure::<Dimensionless>(0.5);
    packet
        .synthetic(WOBBLE, Binding::Body, amplitude, NOTE)
        .expect("once");
    assert_eq!(
        forced.body().bind(packet).err(),
        Some(AdmissionError::FitUnread {
            key: KNOTS,
            binding: Binding::Body
        })
    );

    // At an instant no amount moves, so a law on an amount cannot carry its anchor to a fit.
    let slow = PulsatileCase::new(Variant::Slow);
    let read = Snapshot::new(
        slow.a(),
        GAUGE,
        AnchorStatistic::Instant,
        measure::<Water>(START[0]),
    );
    let mut packet = ParameterPacket::new();
    packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(slow.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(slow.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    assert_eq!(
        slow.body().bind(packet).err(),
        Some(AdmissionError::FitUnread {
            key: E,
            binding: NETWORK
        })
    );
}

/// The drain comes first, so the water falls below zero inside the beat. The start itself is positive, and every
/// row of the orbit holds.
#[test]
fn an_orbit_that_leaves_a_rows_set_inside_the_beat_is_refused_with_its_row() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(100.0), NOTE)
        .expect("once");
    packet.start(case.a(), measure::<Water>(2.0), NOTE).expect("once");
    packet.start(case.b(), measure::<Water>(2.0), NOTE).expect("once");
    let events = vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"early out", 0, DRAIN, 0, PULSE_NS, DELIVERED),
    ];
    let boundary = BoundaryPort::new(events).expect("parsed");
    let core = reference(REFERENCE_NS);
    let row = AdmissionRow::Body(case.row_b());
    assert_eq!(
        admit_solved(case.body(), packet, boundary, &core, &case.lens, &store).err(),
        Some(InitializationFailure::Inconsistent { row })
    );
}

#[test]
fn a_law_with_no_value_at_a_later_point_is_refused_by_its_name() {
    let case = PulsatileCase::new(Variant::Divided);
    let (packet, boundary, _) = steady_packet(&case);
    let system = steady_system(&case, packet, boundary);
    let mut solved = system.workspace();
    let b = 1;
    let slot = solved.endpoint(2).start + b;
    solved.unknowns_mut()[slot] = 0.0;
    assert_eq!(
        system.admit(solved, case.history()).err(),
        Some(InitializationFailure::Undefined {
            law: name("circulation")
        })
    );
}

fn filter_body() -> CompiledBody {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    assemble(schema, |mut body| {
        let (mut laws, _ports) = body.nervous()?.parts();
        let filter = laws.state::<Dimensionless>("filter", Admissible::finite());
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
        let speed = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
        let gain = laws.parameter::<Dimensionless>(SET, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let rate = laws.kernel(|mut k| {
            let now = k.state(&filter);
            let speed = k.parameter(&speed);
            let zero = k.zero::<Dimensionless>();
            let rate = k.relax(zero, now, speed);
            k.finish(rate, laws.every_mode(), reflex)
        });
        laws.memory_rate(&filter, rate);
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&reading);
            let g = k.parameter(&gain);
            let now = k.state(&filter);
            let scaled = k.scale(g, now);
            let residual = k.subtract(x, scaled);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&reading, closure);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled")
}

fn filter_packet(reading: f64) -> ParameterPacket<SyntheticFixture> {
    let mut packet = ParameterPacket::new();
    let nervous = |local| LawName { owner: "NS", local };
    let speed = measure::<Rate<Dimensionless>>(0.01);
    packet.synthetic(PACE, Binding::Body, speed, NOTE).expect("once");
    packet
        .synthetic(SET, Binding::Body, measure::<Dimensionless>(3.0), NOTE)
        .expect("once");
    let filter = RowKind::Memory(nervous("filter").into());
    packet
        .start(filter, measure::<Dimensionless>(1.0), NOTE)
        .expect("once");
    let row = RowKind::Algebraic(nervous("reading").into());
    packet
        .start(row, measure::<Dimensionless>(reading), NOTE)
        .expect("once");
    packet
}

#[test]
fn under_an_instant_only_algebraic_rows_move() {
    let store = MemoryStore::default();
    let body = filter_body();
    let core = reference(SECOND);
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let Admitted { session, provenance } =
        admit_solved(&body, filter_packet(4.0), empty_port(), &core, &lens, &store).expect("solved");
    let nervous = |local| LawName { owner: "NS", local };
    let reading = RowKind::Algebraic(nervous("reading").into());
    assert_eq!(
        record(&provenance, ValueName::Start(reading)).provenance,
        ValueProvenance::Solved
    );
    let filter = RowKind::Memory(nervous("filter").into());
    assert_eq!(
        record(&provenance, ValueName::Start(filter)).provenance,
        ValueProvenance::Fixture
    );
    assert_eq!(hi(session.record().accepted().value(body.rows()[1].id())), 3.0);
}

/// The model default's scale at a value near 3.
const NEAR_THREE: f64 = 1e-9 + 3e-12;

#[test]
fn the_tolerance_decides_a_near_row_and_is_reported_with_the_worst_row() {
    let store = MemoryStore::default();
    let body = filter_body();
    let core = reference(SECOND);
    let row = AdmissionRow::Body(body.rows()[1].id());
    let tolerance = admission_tolerance();
    let within = |reading| {
        let mut packet = filter_packet(reading);
        packet.within(tolerance);
        packet
    };
    let far = 3.0 + 1.1 * NEAR_THREE;
    let refused = admit_fixture(&body, within(far), empty_port(), &core, &store).err();
    assert_eq!(refused, Some(InitializationFailure::Inconsistent { row }));

    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let parameters = body.bind(within(3.0 + 0.9 * NEAR_THREE)).expect("bound");
    let request = InitializationRequest::at(at(0)).reading(&lens);
    let system = body
        .initialization(parameters, empty_port(), request)
        .expect("a system");
    let guess = system.workspace();
    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let origin = system.admit(guess, history).expect("within the tolerance");
    assert_eq!(*origin.provenance().tolerance(), tolerance);
    let (worst, normalized) = origin.provenance().worst().expect("a body with rows");
    assert_eq!(worst, row);
    assert!(hi(normalized) > 0.8 && hi(normalized) <= 1.0, "{normalized:?}");
}

#[test]
fn a_packet_that_states_no_tolerance_is_held_exactly() {
    let store = MemoryStore::default();
    let body = filter_body();
    let core = reference(SECOND);
    let row = AdmissionRow::Body(body.rows()[1].id());
    assert!(admit_fixture(&body, filter_packet(3.0), empty_port(), &core, &store).is_ok());
    let near = 3.0 + 4.0 * f64::EPSILON;
    let refused = admit_fixture(&body, filter_packet(near), empty_port(), &core, &store).err();
    assert_eq!(refused, Some(InitializationFailure::Inconsistent { row }));
    let parameters = body.bind(filter_packet(3.0)).expect("bound");
    let system = body
        .initialization(parameters, empty_port(), InitializationRequest::at(at(0)))
        .expect("a system");
    let mut moved = system.workspace();
    moved.unknowns_mut()[0] += 1e-13;
    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let row = AdmissionRow::Body(body.rows()[0].id());
    assert_eq!(
        system.admit(moved, history).err(),
        Some(InitializationFailure::Inconsistent { row })
    );
}

/// Pivoting can move a memory row by rounding while it solves the algebraic row beside it.
#[test]
fn an_instant_solve_stands_though_rounding_moves_a_row_inside_the_tolerance() {
    let store = MemoryStore::default();
    let body = filter_body();
    let core = reference(SECOND);
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    for (filter, gain, reading) in [(1e-3, 1.5, 1.0), (1e-3, 3.0, 4.0), (7e-3, 1.5, 1.0)] {
        let mut packet = ParameterPacket::new();
        packet.within(admission_tolerance());
        let speed = measure::<Rate<Dimensionless>>(1.0);
        packet.synthetic(PACE, Binding::Body, speed, NOTE).expect("once");
        packet
            .synthetic(SET, Binding::Body, measure::<Dimensionless>(gain), NOTE)
            .expect("once");
        let nervous = |local| LawName { owner: "NS", local };
        packet
            .start(
                RowKind::Memory(nervous("filter").into()),
                measure::<Dimensionless>(filter),
                NOTE,
            )
            .expect("once");
        packet
            .start(
                RowKind::Algebraic(nervous("reading").into()),
                measure::<Dimensionless>(reading),
                NOTE,
            )
            .expect("once");
        let solved = admit_solved(&body, packet, empty_port(), &core, &lens, &store).expect("solved");
        let read = hi(solved.session.record().accepted().value(body.rows()[1].id()));
        assert!((read - gain * filter).abs() < 1e-12, "{read}");
    }
}

/// A flow this small on amounts this large, at the true anchor, from a guess of half the fit.
fn tiny_flow<'m>(
    case: &'m PulsatileCase,
    core: &'m ReferenceIntegrator,
    tiny: f64,
    store: &'m dyn HistoryStore,
) -> Result<Admitted<'m>, InitializationFailure> {
    let (v, tau) = (tiny / seconds(PERIOD_NS), seconds(PULSE_NS));
    let mean = TOTAL / 2.0 + tiny * (1.0 - tau) / 4.0 + v / (2.0 * 2.0 * CONDUCTANCE);
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), mean))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"tiny pulse", 0, PULSE, 0, PULSE_NS, tiny),
        water(b"tiny drain", 0, DRAIN, 0, PERIOD_NS, tiny),
    ])
    .expect("parsed");
    admit_solved(case.body(), packet, boundary, core, &case.lens, store)
}

#[test]
fn a_fit_the_tolerance_could_not_see_is_still_solved() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let name = ValueName::Parameter {
        key: E,
        binding: NETWORK,
    };
    let core = reference(REFERENCE_NS);
    let solved = tiny_flow(&case, &core, 1e-7, &store).expect("solved");
    let fitted = hi(record(&solved.provenance, name).value);
    assert!((fitted - 2.0).abs() < 1e-5, "{fitted}");
}

#[test]
fn a_fit_only_rounding_can_feel_is_refused_by_its_key() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    assert_eq!(
        tiny_flow(&case, &core, 1e-12, &store).err(),
        Some(InitializationFailure::Admission(AdmissionError::FitUnread {
            key: E,
            binding: NETWORK
        }))
    );
}

/// A lens's windows sit on whole multiples of their length, so a run that starts inside one, on the lens's grid or
/// off it, never reads the beat admission matched.
#[test]
fn a_run_that_starts_inside_a_lens_window_is_refused() {
    let case = PulsatileCase::plain();
    let lens = gauges(&case.declared, GAUGE, 4);
    let reading = |moment| {
        let (packet, _, _) = steady_packet(&case);
        let parameters = case.body().bind(packet).expect("bound");
        let request = InitializationRequest::at(at(moment)).reading(&lens);
        (case.body().initialization(parameters, empty_port(), request)).err()
    };
    let step = PERIOD_NS / 4;
    assert_eq!(reading(8 * step), None);
    for moment in [7 * step, 8 * step + 1] {
        assert_eq!(
            reading(moment),
            Some(AdmissionError::AnchorUnread { anchor: MEAN })
        );
    }
}

const SWING: &str = "swing";
const RISE: [&str; 2] = ["rise in", "rise out"];
const FALL: [&str; 2] = ["fall in", "fall out"];

fn swinging_body() -> (CompiledBody, SiteId) {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.contain(root.id(), vessel.id());
    let mut schema = Schema::new(map.finish().expect("a map")).expect("a schema");
    for [into, out] in [RISE, FALL] {
        (schema.boundary::<Water>(into, BoundaryDirection::IntoBody, vessel.id(), Space::Lumen)).expect("in");
        (schema.boundary::<Water>(out, BoundaryDirection::OutOfBody, vessel.id(), Space::Lumen))
            .expect("out");
    }
    let body = assemble(schema, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let class = RateClass::new(RateBand::Wave, SECOND)?;
        for name in RISE.into_iter().chain(FALL) {
            let BoundaryRoute { route, drive } = ports.route::<Water>(name)?;
            let rate = laws.kernel(|mut k| {
                let value = k.read(&drive);
                k.finish(value, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
        }
        let rise = ports.route::<Water>(RISE[0])?.drive;
        let fall = ports.route::<Water>(FALL[0])?.drive;
        let swing = laws.algebraic::<Rate<Water>>(SWING, Admissible::finite());
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&swing);
            let rise = k.read(&rise);
            let fall = k.read(&fall);
            let signal = k.subtract(rise, fall);
            let residual = k.subtract(x, signal);
            k.finish(residual, laws.every_mode(), class)
        });
        laws.residual(&swing, closure);
        body.add(laws.finish());
        body.compile()
    });
    (body.expect("a body"), vessel.id())
}

/// A flow of 1 is lost to rounding beside flows of `1e16` inside one row, so every stage holds. The ledger books each
/// flow on its own and keeps it, so the beat would not close.
#[test]
fn a_net_flow_a_row_cannot_hold_is_still_refused() {
    let store = MemoryStore::default();
    const WIDE: f64 = 1e16;
    let (body, vessel) = swinging_body();
    let row = boundary_row(SWING);
    let spec = ChannelSpec::new(GAUGE, row).averaged(count(4));
    let lens = body.lens(vec![spec], count(SECOND / 4)).expect("a lens");
    let mut packet = ParameterPacket::periodic(cycle(4));
    (packet.start(lumen(vessel), measure::<Water>(1.0), NOTE)).expect("once");
    (packet.start(row, measure::<Rate<Water>>(WIDE), NOTE)).expect("once");
    let flows = [(RISE[0], WIDE), (FALL[0], 1.0), (FALL[1], WIDE)];
    let events = flows.map(|(name, amount)| water(name.as_bytes(), 0, name, 0, SECOND, amount));
    let boundary = BoundaryPort::new(events.into()).expect("parsed");
    let core = reference(SECOND / 2);
    let refused = admit_solved(&body, packet, boundary, &core, &lens, &store).err();
    assert!(
        matches!(refused, Some(InitializationFailure::NetBoundaryFlow { .. })),
        "{refused:?}"
    );
}

fn parted_body() -> (CompiledBody, [SiteId; 2]) {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let filling = map.site::<VesselSegment>("filling", origin());
    let emptying = map.site::<VesselSegment>("emptying", origin());
    map.contain(root.id(), filling.id());
    map.contain(root.id(), emptying.id());
    let mut schema = Schema::new(map.finish().expect("a map")).expect("a schema");
    (schema.boundary::<Water>(PULSE, BoundaryDirection::IntoBody, filling.id(), Space::Lumen)).expect("in");
    (schema.boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, emptying.id(), Space::Lumen))
        .expect("out");
    let body = assemble(schema, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        let class = RateClass::new(RateBand::Wave, SECOND)?;
        for name in [PULSE, DRAIN] {
            let BoundaryRoute { route, drive } = ports.route::<Water>(name)?;
            let rate = laws.kernel(|mut k| {
                let value = k.read(&drive);
                k.finish(value, laws.every_mode(), class)
            });
            laws.transfer(Transfer::new(&route, rate));
        }
        body.add(laws.finish());
        body.compile()
    });
    (body.expect("a body"), [filling.id(), emptying.id()])
}

/// Each pool's beat closes on its own: one filling as fast as the other empties is two net flows, not none.
#[test]
fn a_net_flow_is_read_pool_by_pool() {
    let store = MemoryStore::default();
    let (body, [filling, emptying]) = parted_body();
    let bare = ChannelSpec::new(GAUGE, lumen(filling));
    let lens = body.lens(vec![bare], count(SECOND)).expect("a lens");
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(admission_tolerance());
    for site in [filling, emptying] {
        (packet.start(lumen(site), measure::<Water>(10.0), NOTE)).expect("once");
    }
    let flows = [PULSE, DRAIN].map(|name| water(name.as_bytes(), 0, name, 0, SECOND, 1.0));
    let boundary = BoundaryPort::new(flows.into()).expect("parsed");
    let core = reference(SECOND / 2);
    let quantity = body.conserved_basis().combinations()[0].id();
    assert_eq!(
        admit_solved(&body, packet, boundary, &core, &lens, &store).err(),
        Some(InitializationFailure::NetBoundaryFlow { quantity })
    );
}

/// The observer sums a window exactly, so admission must too: this row swings `1e12` each way around a mean of about
/// a third, where a plain sum lands `8e-6` off, far past the tolerance.
#[test]
fn a_cycle_mean_is_summed_as_the_observer_sums_it() {
    let store = MemoryStore::default();
    const WIDE: f64 = 1e12;
    const SMALL: f64 = 1.1;
    let (body, vessel) = swinging_body();
    let row = boundary_row(SWING);
    let spec = ChannelSpec::new(GAUGE, row).averaged(count(3));
    let lens = body.lens(vec![spec], count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let solved = |target: f64| {
        let beat = NonZeroU32::new(3).expect("not zero");
        let mut packet = ParameterPacket::periodic(Cycle::new(count(3 * SECOND), beat).expect("even"));
        packet.within(admission_tolerance());
        (packet.start(lumen(vessel), measure::<Water>(1e6), NOTE)).expect("once");
        (packet.start(row, measure::<Rate<Water>>(WIDE), NOTE)).expect("once");
        let mean = measure::<Rate<Water>>(target);
        let read = Snapshot::new(row, GAUGE, AnchorStatistic::CycleMean, mean);
        packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
        let mut events = Vec::new();
        for (index, amount, pair) in [(0, SMALL, RISE), (1, WIDE, FALL), (2, WIDE, RISE)] {
            for name in pair {
                let (from, to) = (index * SECOND, (index + 1) * SECOND);
                events.push(water(name.as_bytes(), index, name, from, to, amount));
            }
        }
        let boundary = BoundaryPort::new(events).expect("parsed");
        admit_solved(&body, packet, boundary, &core, &lens, &store)
    };
    let true_mean = SMALL / 3.0;
    let Admitted { session, .. } = solved(true_mean).expect("the mean the observer reads");
    let (means, _) = cycle_means(session, &lens, 3);
    assert_eq!(means.len(), 1);
    assert!((means[0] - true_mean).abs() < 1e-15);
    let plain = (WIDE + SMALL - WIDE) / 3.0;
    assert_eq!(
        solved(plain).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Anchor(MEAN)
        })
    );
}

#[test]
fn a_start_moved_inside_the_tolerance_or_another_history_names_another_run() {
    let case = PulsatileCase::plain();
    let named = |slot: usize, change: f64, history: MethodHistory| {
        let (packet, boundary, _) = steady_packet(&case);
        let system = steady_system(&case, packet, boundary);
        let mut start = system.workspace();
        start.unknowns_mut()[slot] += change;
        let revision = system.admit(start, history);
        revision.expect("inside the tolerance").packet_hash()
    };
    let last = {
        let (packet, boundary, _) = steady_packet(&case);
        steady_system(&case, packet, boundary)
            .workspace()
            .fitted_slots()
            .start
    };
    let plain = named(0, 0.0, case.history());
    assert_eq!(plain, named(0, 0.0, case.history()));
    assert_ne!(plain, named(0, 1e-10, case.history()));
    assert_ne!(plain, named(last, 1e-10, case.history()));
    let counted = MethodHistory::new(Digest::of_canonical(b"a core"), at(0), vec![1]);
    assert_ne!(plain, named(0, 0.0, counted));
}

/// Every amount is far below the default's floor, and the rows still speak for the fit on their own scale.
#[test]
fn a_small_body_is_solved_on_its_own_scale() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let small = 1e-16;
    let floor = measure::<Dimensionless>(1e-30);
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet.within(ErrorScales::uniform(floor, measure(1e-12)).expect("positive"));
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0] * small), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1] * small), NOTE)
        .expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), MEAN_A * small))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED * small),
        water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED * small),
    ])
    .expect("parsed");
    let core = reference(REFERENCE_NS);
    let solved = admit_solved(case.body(), packet, boundary, &core, &case.lens, &store).expect("solved");
    let name = ValueName::Parameter {
        key: E,
        binding: NETWORK,
    };
    let fitted = hi(record(&solved.provenance, name).value);
    assert!((fitted - fitted_elastance()).abs() < 1e-9, "{fitted}");
}

/// No fit keeps Newton going here, so only the unknowns' own sizes in `march`'s stop can: a stop with a floor
/// of its own would end short of a law that is not linear.
#[test]
fn a_small_nonlinear_body_with_no_fit_is_solved_on_its_own_scale() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Divided);
    let small = 1e-16;
    let floor = measure::<Dimensionless>(1e-30);
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(ErrorScales::uniform(floor, measure(1e-12)).expect("positive"));
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(2.0), NOTE)
        .expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0] * small), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1] * small), NOTE)
        .expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED * small),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED * small),
    ])
    .expect("parsed");
    let core = reference(REFERENCE_NS);
    assert!(admit_solved(case.body(), packet, boundary, &core, &case.lens, &store).is_ok());
}

#[test]
fn linearize_is_the_slope_of_evaluate() {
    let case = PulsatileCase::plain().with_intervals(8);
    let system = case.system(case.packet());
    let mut workspace = system.workspace();
    let jacobian = system.linearize(&workspace).expect("a matrix");
    let view = jacobian.view();
    let size = workspace.unknowns_mut().len();
    let step = 1e-6;
    for column in 0..size {
        workspace.unknowns_mut()[column] += step;
        let up = system.evaluate(&workspace).expect("every row");
        workspace.unknowns_mut()[column] -= 2.0 * step;
        let down = system.evaluate(&workspace).expect("every row");
        workspace.unknowns_mut()[column] += step;
        for row in 0..size {
            let entries = view.row_offsets()[row]..view.row_offsets()[row + 1];
            let here = entries.filter(|entry| view.columns()[*entry].index() == column);
            let slope: f64 = here.map(|entry| view.values()[entry]).sum();
            let difference = (up[row] - down[row]) / (2.0 * step);
            assert!((slope - difference).abs() < 1e-6, "{row} {column}");
        }
    }
}

fn hazard_row(case: &PulsatileCase) -> RowId {
    let hazard = RowKind::Memory(name("hazard").into());
    (case.body().rows().iter())
        .find(|row| row.kind() == hazard)
        .expect("the body declares it")
        .id()
}

fn hazard_system<'c>(
    case: &'c PulsatileCase,
    intervals: u32,
    lens: &ObservationLens,
) -> InitializationSystem<'c> {
    let period_ns = 100_000_000 * u64::from(intervals);
    let cycle = Cycle::new(count(period_ns), NonZeroU32::new(intervals).expect("not zero")).expect("even");
    let mut packet = ParameterPacket::periodic(cycle);
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    for (row, value) in [(case.a(), START[0]), (case.b(), START[1])] {
        packet.start(row, measure::<Water>(value), NOTE).expect("once");
    }
    let rate = measure::<Rate<Dimensionless>>(4.0);
    packet.synthetic(PACE, Binding::Body, rate, NOTE).expect("once");
    let hazard = RowKind::Memory(name("hazard").into());
    packet
        .start(hazard, measure::<Dimensionless>(0.25), NOTE)
        .expect("once");
    packet.start_mode(name("rhythm"), "sinus", NOTE).expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), MEAN_A))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"first interval", 0, PULSE, 0, 100_000_000, DELIVERED),
        water(b"even out", 0, DRAIN, 0, period_ns, DELIVERED),
    ])
    .expect("parsed");
    let parameters = case.body().bind(packet).expect("bound");
    let request = InitializationRequest::at(at(0)).reading(lens);
    (case.body().initialization(parameters, boundary, request)).expect("a system")
}

/// Every slot moved off the guess by its own small share, so the two stages of an interval differ.
fn spread(workspace: &mut AdmissionWorkspace) {
    for (slot, unknown) in workspace.unknowns_mut().iter_mut().enumerate() {
        *unknown *= 1.0 + 1e-3 * ((slot * 7 % 11) as f64 - 5.0) / 5.0;
    }
}

#[test]
fn the_lifted_ring_is_the_dense_solve_of_the_differenced_rows() {
    let case = PulsatileCase::new(Variant::Hazard);
    for intervals in [1, 2, 7] {
        let channels = [case.a(), case.b()]
            .map(|row| ChannelSpec::new(GAUGE, row).averaged(count(u64::from(intervals))));
        let lens = case
            .body()
            .lens(channels.into(), count(100_000_000))
            .expect("a lens");
        let system = hazard_system(&case, intervals, &lens);
        let mut workspace = system.workspace();
        spread(&mut workspace);
        dense::cross_check(&system, &mut workspace, &format!("{intervals} intervals"));
    }
}

/// Only its own interior row reads a held hazard's interior stage, so moving that one slot breaks one row of the
/// system: the interior stage is judged by its own row, not through an end row that reads it.
#[test]
fn an_interior_stage_no_other_row_reads_is_judged_on_its_own_row() {
    let case = PulsatileCase::new(Variant::Hazard);
    let hazard = hazard_row(&case);
    let admitted = |change: f64| {
        let (mut packet, boundary, _) = steady_packet(&case);
        let rate = measure::<Rate<Dimensionless>>(4.0);
        packet.synthetic(PACE, Binding::Body, rate, NOTE).expect("once");
        let row = RowKind::Memory(name("hazard").into());
        packet
            .start(row, measure::<Dimensionless>(0.25), NOTE)
            .expect("once");
        packet.start_mode(name("rhythm"), "sinus", NOTE).expect("once");
        let system = steady_system(&case, packet, boundary);
        let mut witness = system.workspace();
        let slot = witness.interior(1).start + hazard.index();
        witness.unknowns_mut()[slot] += change;
        system.admit(witness, case.history()).err()
    };
    assert_eq!(admitted(0.0), None);
    assert_eq!(
        admitted(1e-3),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(hazard)
        })
    );
}

#[test]
fn a_ring_update_stays_on_its_bits() {
    let case = PulsatileCase::plain();
    let system = case.system(case.packet());
    let workspace = system.workspace();
    let residuals = system.evaluate(&workspace).expect("every row");
    let matrix = system.linearize(&workspace).expect("a matrix");
    let update = system.solve(&workspace, &matrix, &residuals).expect("a pivot");
    let update = update.slots();
    let bits: Vec<u8> = (update.iter())
        .flat_map(|change| change.to_bits().to_be_bytes())
        .collect();
    let digest = Digest::of_canonical(&bits);
    let digest: String = digest
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    expect_test::expect!["363cca1fdb794bc98d026d30e7cc852b322ee525d98212d01fcefc3d0a7d65ca over 257 slots"]
        .assert_eq(&format!("{digest} over {} slots", update.len()));
}

/// The drive reaches the row in one interval of eight, so a single point of the ring feels the gain.
#[test]
fn a_fit_felt_at_one_point_of_the_ring_is_solved() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Instant);
    let reading = boundary_row(READING);
    let step = PERIOD_NS / 8;
    let channel = ChannelSpec::new(GAUGE, reading).averaged(count(8));
    let lens = case.body().lens(vec![channel], count(step)).expect("a lens");
    let mut packet = ParameterPacket::periodic(cycle(8));
    packet.within(admission_tolerance());
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    for local in [READING, ECHO] {
        packet
            .start(boundary_row(local), measure::<Rate<Water>>(1.0), NOTE)
            .expect("once");
    }
    let read = Snapshot::new(
        reading,
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Rate<Water>>(2.0 * CHANNEL_FLOW),
    );
    packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
    let gain = measure::<Dimensionless>(1.0);
    packet.calibrated(SET, Binding::Body, gain, MEAN).expect("once");
    let boundary = BoundaryPort::new(vec![
        water(b"one interval", 0, PULSE, 3 * step, 4 * step, CHANNEL_FLOW),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, CHANNEL_FLOW),
    ])
    .expect("parsed");
    let core = reference(step);
    let solved = admit_solved(case.body(), packet, boundary, &core, &lens, &store).expect("solved");
    let name = ValueName::Parameter {
        key: SET,
        binding: Binding::Body,
    };
    assert!((hi(record(&solved.provenance, name).value) - 2.0).abs() < 1e-9);
}

#[test]
fn a_wider_tolerance_is_another_packet_so_it_cannot_share_a_runs_identity() {
    let case = PulsatileCase::plain();
    let wide = ErrorScales::uniform(measure(1e6), measure(1e6)).expect("positive");
    let run = |tolerance: Option<ErrorScales>| {
        let mut packet = case.packet();
        if let Some(tolerance) = tolerance {
            packet.within(tolerance);
        }
        let parameters = case.body().bind(packet).expect("bound");
        let request = InitializationRequest::at(at(0)).reading(&case.lens);
        let system = (case.body().initialization(parameters, port(0..1), request)).expect("a system");
        let guess = system.workspace();
        system
            .admit(guess, case.history())
            .map(|origin| origin.packet_hash())
    };
    let row = AdmissionRow::Body(case.body().rows()[0].id());
    assert_eq!(run(None), Err(InitializationFailure::Inconsistent { row }));
    let hash = |tolerance| {
        let mut packet = case.packet();
        packet.within(tolerance);
        case.body().bind(packet).expect("bound").packet_hash()
    };
    assert_ne!(hash(wide), hash(admission_tolerance()));
    assert!(run(Some(wide)).is_ok());
}

#[test]
fn a_stage_is_read_in_its_rows_own_unit_not_as_a_rate() {
    let case = PulsatileCase::plain();
    let (a, b) = {
        let (_, _, a) = steady_packet(&case);
        (a, TOTAL - a)
    };
    let scale = 1e-9 + 1e-12 * a;
    let admitted = |nudge: f64| {
        let (packet, boundary, _) = steady_packet(&case);
        let system = steady_system(&case, packet, boundary);
        let mut witness = system.workspace();
        let point = witness.endpoint(1).start;
        witness.unknowns_mut()[point] = a + nudge;
        witness.unknowns_mut()[point + 1] = b - nudge;
        system.admit(witness, case.history()).err()
    };
    assert_eq!(admitted(0.2 * scale), None);
    assert!(admitted(3.0 * scale).is_some());
}

#[test]
fn a_workspace_of_another_shape_is_refused() {
    let case = PulsatileCase::plain();
    let refused = Some(InitializationFailure::Admission(AdmissionError::ForeignWorkspace));
    let (packet, boundary, _) = steady_packet(&case);
    let small = steady_system(&case, packet, boundary);
    let large = case.system(case.packet());
    let (too_short, too_long) = (small.workspace(), large.workspace());
    assert_eq!(large.admit(too_short, case.history()).err(), refused);
    assert_eq!(small.admit(too_long, case.history()).err(), refused);
}

fn boundary_row(local: &'static str) -> RowKind {
    RowKind::Algebraic(
        LawName {
            owner: "Boundary",
            local,
        }
        .into(),
    )
}

fn instant_packet(case: &PulsatileCase, row: RowKind, target: f64) -> ParameterPacket<SyntheticFixture> {
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    for local in [READING, ECHO] {
        packet
            .start(boundary_row(local), measure::<Rate<Water>>(1.0), NOTE)
            .expect("once");
    }
    let read = Snapshot::new(
        row,
        GAUGE,
        AnchorStatistic::Instant,
        measure::<Rate<Water>>(target),
    );
    packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
    let gain = measure::<Dimensionless>(1.0);
    packet.calibrated(SET, Binding::Body, gain, MEAN).expect("once");
    packet
}

#[test]
fn a_fit_solves_at_an_instant_on_a_body_with_a_conserved_total() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Instant);
    let reading = boundary_row(READING);
    let bare = ChannelSpec::new(GAUGE, reading);
    let lens = case.body().lens(vec![bare], count(SECOND)).expect("a lens");
    let packet = instant_packet(&case, reading, 2.0 * CHANNEL_FLOW);
    let events = vec![water(b"steady", 0, PULSE, 0, PERIOD_NS, CHANNEL_FLOW)];
    let boundary = BoundaryPort::new(events).expect("parsed");
    let core = reference(SECOND);
    let Admitted { provenance, .. } =
        admit_solved(case.body(), packet, boundary, &core, &lens, &store).expect("solved");
    let name = ValueName::Parameter {
        key: SET,
        binding: Binding::Body,
    };
    assert_eq!(
        record(&provenance, name).provenance,
        ValueProvenance::Calibrated { anchor: MEAN }
    );
    assert!((hi(record(&provenance, name).value) - 2.0).abs() < 1e-12);
}

#[test]
fn a_row_that_reaches_a_drive_through_another_row_can_carry_an_anchor() {
    let case = PulsatileCase::new(Variant::Instant);
    let packet = instant_packet(&case, boundary_row(ECHO), 2.0 * CHANNEL_FLOW);
    assert!(case.body().bind(packet).is_ok());
}

const OF_THE_RATIO: (ParameterKey, Binding) = (RATIO, Binding::Body);

fn twice() -> Measure<Dimensionless> {
    measure(2.0)
}

fn extra_packet(seed: PacketSeed) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let case = PulsatileCase::new(Variant::Extra);
    let mut packet = case.packet();
    let speed = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(PACE, Binding::Body, speed, NOTE)?;
    packet.start(
        RowKind::Memory(name(SETTLED).into()),
        measure::<Dimensionless>(1.0),
        NOTE,
    )?;
    let (low, high) = (measure::<Dimensionless>(1.0), measure::<Dimensionless>(3.0));
    packet.population(TONE, low, high, NOTE)?;
    packet.sampled(TONE, Binding::Body, seed)?;
    let (low, high) = (measure::<Dimensionless>(0.0), measure::<Dimensionless>(9.0));
    packet.population(RATIO, low, high, NOTE)?;
    packet.authored(
        RATIO,
        Binding::Body,
        measure::<Dimensionless>(4.5),
        "a teaching case",
    )?;
    Ok(packet)
}

#[test]
fn provenance_is_recorded_per_value_in_all_five_kinds_and_a_solved_start() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Extra);
    let mut packet = extra_packet(PacketSeed::new([9, 9, 9, 9])).expect("a packet");
    packet
        .derived(DOUBLED, Binding::Body, "twice the ratio", OF_THE_RATIO, twice())
        .expect("once");
    let core = reference(REFERENCE_NS);
    let Admitted { provenance, .. } =
        admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store).expect("solved");
    let entry = |key, binding| ValueName::Parameter { key, binding };
    let kinds = [
        (entry(E, NETWORK), ValueProvenance::Calibrated { anchor: MEAN }),
        (entry(G, NETWORK), ValueProvenance::Fixture),
        (entry(TONE, Binding::Body), ValueProvenance::Sampled),
        (
            entry(RATIO, Binding::Body),
            ValueProvenance::Authored {
                reason: "a teaching case",
            },
        ),
        (
            entry(DOUBLED, Binding::Body),
            ValueProvenance::Derived {
                identity: "twice the ratio",
                source: RATIO,
                binding: Binding::Body,
            },
        ),
        (ValueName::Start(case.a()), ValueProvenance::Solved),
        (ValueName::Start(case.b()), ValueProvenance::Solved),
    ];
    for (name, kind) in kinds {
        assert_eq!(record(&provenance, name).provenance, kind, "{name:?}");
    }
    assert_eq!(provenance.values().len(), 6 + case.body().rows().len());
    let derived = record(&provenance, entry(DOUBLED, Binding::Body));
    assert_eq!(hi(derived.value), 2.0 * 4.5);
}

#[test]
fn a_derived_value_rests_on_one_settled_entry_of_its_packet() {
    let case = PulsatileCase::new(Variant::Extra);
    let refused = |source: (ParameterKey, Binding)| {
        let mut packet = extra_packet(PacketSeed::new([1, 1, 1, 1])).expect("a packet");
        packet
            .derived(DOUBLED, Binding::Body, "an identity", source, twice())
            .expect("once");
        case.body().bind(packet).err()
    };
    let refusal = |source| Some(AdmissionError::IdentitySource { key: DOUBLED, source });
    let absent = ParameterKey::new("cv.absent");
    assert_eq!(refused((absent, Binding::Body)), refusal(absent));
    assert_eq!(refused((RATIO, NETWORK)), refusal(RATIO));
    assert_eq!(refused((DOUBLED, Binding::Body)), refusal(DOUBLED));
    assert_eq!(refused((E, NETWORK)), refusal(E));
}

#[test]
fn a_derived_value_takes_its_sources_dimension() {
    let case = PulsatileCase::new(Variant::Extra);
    let mut packet = extra_packet(PacketSeed::new([1, 1, 1, 1])).expect("a packet");
    packet
        .derived(DOUBLED, Binding::Body, "an identity", (G, NETWORK), twice())
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::ParameterDimension {
            key: DOUBLED,
            binding: Binding::Body
        })
    );
}

#[test]
fn an_authored_value_lies_inside_its_population_records_range() {
    let mut packet = ParameterPacket::<SyntheticFixture>::new();
    let authored = |packet: &mut ParameterPacket<SyntheticFixture>, value| {
        packet.authored(TONE, Binding::Body, measure::<Dimensionless>(value), "a reason")
    };
    assert_eq!(
        authored(&mut packet, 2.0),
        Err(AdmissionError::NoPopulation { key: TONE })
    );
    let (low, high) = (measure::<Dimensionless>(1.0), measure::<Dimensionless>(3.0));
    packet.population(TONE, low, high, NOTE).expect("once");
    let outside = AdmissionError::OutsidePopulation {
        key: TONE,
        binding: Binding::Body,
    };
    assert_eq!(authored(&mut packet, 3.5), Err(outside));
    assert_eq!(authored(&mut packet, 0.5), Err(outside));
    assert_eq!(
        packet.authored(TONE, Binding::Body, measure::<Pressure>(2.0), "a reason"),
        Err(AdmissionError::ParameterDimension {
            key: TONE,
            binding: Binding::Body
        })
    );
    assert_eq!(authored(&mut packet, 3.0), Ok(()));
}

#[test]
fn a_population_record_is_one_interval_per_key() {
    let mut packet = ParameterPacket::<SyntheticFixture>::new();
    let (low, high) = (measure::<Dimensionless>(3.0), measure::<Dimensionless>(1.0));
    assert_eq!(
        packet.population(TONE, low, high, NOTE),
        Err(AdmissionError::PopulationRange { key: TONE })
    );
    let (low, high) = (measure::<Dimensionless>(1.0), measure::<Dimensionless>(3.0));
    packet.population(TONE, low, high, NOTE).expect("once");
    let (low, high) = (measure::<Dimensionless>(1.0), measure::<Dimensionless>(3.0));
    assert_eq!(
        packet.population(TONE, low, high, NOTE),
        Err(AdmissionError::PopulationRange { key: TONE })
    );
    let (low, high) = (measure::<Dimensionless>(-1e308), measure::<Dimensionless>(1e308));
    assert_eq!(
        packet.population(RATIO, low, high, NOTE),
        Err(AdmissionError::PopulationRange { key: RATIO })
    );
}

#[test]
fn a_sampled_value_needs_a_record_and_moves_only_with_the_packet_seed() {
    let mut packet = ParameterPacket::<SyntheticFixture>::new();
    assert_eq!(
        packet.sampled(TONE, Binding::Body, PacketSeed::new([1, 2, 3, 4])),
        Err(AdmissionError::NoPopulation { key: TONE })
    );
    let case = PulsatileCase::new(Variant::Extra);
    let hash = |seed| {
        let mut packet = extra_packet(seed).expect("a packet");
        packet
            .derived(DOUBLED, Binding::Body, "twice the ratio", OF_THE_RATIO, twice())
            .expect("once");
        case.body().bind(packet).expect("bound").packet_hash()
    };
    let seed = PacketSeed::new([1, 2, 3, 4]);
    assert_eq!(hash(seed), hash(seed));
    assert_ne!(hash(seed), hash(PacketSeed::new([1, 2, 3, 5])));
}

fn drawn(seed: PacketSeed, tone_first: bool) -> [f64; 2] {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Extra).with_intervals(4);
    let mut packet = case.packet();
    let speed = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(PACE, Binding::Body, speed, NOTE).expect("once");
    let settled = RowKind::Memory(name(SETTLED).into());
    packet
        .start(settled, measure::<Dimensionless>(1.0), NOTE)
        .expect("once");
    let doubled = measure::<Dimensionless>(9.0);
    packet
        .synthetic(DOUBLED, Binding::Body, doubled, NOTE)
        .expect("once");
    let keys = if tone_first { [TONE, RATIO] } else { [RATIO, TONE] };
    for key in keys {
        let (low, high) = (measure::<Dimensionless>(1.0), measure::<Dimensionless>(3.0));
        packet.population(key, low, high, NOTE).expect("once");
        packet.sampled(key, Binding::Body, seed).expect("a record");
    }
    let core = reference(REFERENCE_NS);
    let solved = admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store).expect("solved");
    [TONE, RATIO].map(|key| {
        let binding = Binding::Body;
        let name = ValueName::Parameter { key, binding };
        assert_eq!(
            record(&solved.provenance, name).provenance,
            ValueProvenance::Sampled
        );
        hi(record(&solved.provenance, name).value)
    })
}

#[test]
fn a_sampled_value_lies_inside_its_range_and_no_other_entry_moves_it() {
    let mut seen = Vec::new();
    for word in 0..8 {
        let seed = PacketSeed::new([word, 2, 3, 4]);
        let values = drawn(seed, true);
        assert_eq!(values.map(f64::to_bits), drawn(seed, false).map(f64::to_bits));
        assert!(
            values.iter().all(|value| (1.0..=3.0).contains(value)),
            "{values:?}"
        );
        assert_ne!(values[0].to_bits(), values[1].to_bits());
        seen.push(values[0].to_bits());
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 8);
}

#[test]
fn a_law_whose_row_is_a_parameter_read_cannot_carry_an_anchor() {
    let core = |variant, row: RowKind| {
        let case = PulsatileCase::new(variant);
        let read = Snapshot::new(
            row,
            GAUGE,
            AnchorStatistic::CycleMean,
            measure::<Dimensionless>(2.0),
        );
        let mut packet = case.packet_without_fit();
        packet
            .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
            .expect("once");
        packet
            .start(row, measure::<Dimensionless>(1.0), NOTE)
            .expect("once");
        packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
        let guess = measure::<Dimensionless>(1.0);
        packet.calibrated(SET, Binding::Body, guess, MEAN).expect("once");
        if variant == Variant::PinnedRelax {
            let speed = measure::<Rate<Dimensionless>>(1.0);
            packet.synthetic(PACE, Binding::Body, speed, NOTE).expect("once");
        }
        case.body().bind(packet).err()
    };
    let refused = Some(AdmissionError::AnchorOnParameters { anchor: MEAN });
    assert_eq!(
        core(Variant::PinnedRead, RowKind::Algebraic(name("read").into())),
        refused
    );
    assert_eq!(
        core(Variant::PinnedRelax, RowKind::Memory(name(SETTLED).into())),
        refused
    );
}

#[test]
fn a_fit_names_one_anchor_its_packet_holds_and_an_anchor_takes_one_fit() {
    let case = PulsatileCase::plain();
    let mut packet = case.packet_without_fit();
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::UnknownAnchor {
            key: E,
            binding: NETWORK
        })
    );
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), MEAN_A))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.calibrated(G, NETWORK, g, MEAN).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::AnchorFittedTwice { anchor: MEAN })
    );
}

#[test]
fn a_fit_on_an_anchor_its_packet_does_not_hold_is_refused_though_others_are_there() {
    let case = PulsatileCase::plain();
    let mut packet = case.packet_without_fit();
    let held = AnchorId::new("fixture.held");
    packet
        .anchor(case.mean_anchor(held, case.b(), TOTAL - MEAN_A))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::UnknownAnchor {
            key: E,
            binding: NETWORK
        })
    );
}

#[test]
fn a_refusal_names_the_same_anchor_however_the_packet_was_built() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let (first, second) = (AnchorId::new("fixture.a"), AnchorId::new("fixture.b"));
    let core = reference(REFERENCE_NS);
    let refused = |anchors: [AnchorId; 2]| {
        let mut packet = case.packet();
        for id in anchors {
            let row = if id == first { case.a() } else { case.b() };
            packet.anchor(case.mean_anchor(id, row, 1.0)).expect("once");
        }
        admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store).err()
    };
    let named = Some(InitializationFailure::Inconsistent {
        row: AdmissionRow::Anchor(first),
    });
    assert_eq!(refused([first, second]), named);
    assert_eq!(refused([second, first]), named);
}

#[test]
fn an_anchor_id_is_used_once_and_an_anchor_reads_a_row_of_its_own_dimension() {
    let case = PulsatileCase::plain();
    let mut packet = case.packet();
    assert_eq!(
        packet.anchor(case.mean_anchor(MEAN, case.b(), MEAN_A)),
        Err(AdmissionError::DuplicateAnchor { anchor: MEAN })
    );
    let second = AnchorId::new("fixture.pressure");
    let read = Snapshot::new(
        case.a(),
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Pressure>(1.0),
    );
    packet.anchor(Synthetic::new(second, read, NOTE)).expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::AnchorRow { anchor: second })
    );
}

#[test]
fn a_cycle_refuses_a_grid_that_does_not_divide_it() {
    let intervals = NonZeroU32::new(3).expect("not zero");
    assert_eq!(
        Cycle::new(count(10), intervals).err(),
        Some(AdmissionError::UnevenCycle)
    );
}

#[test]
fn a_delivery_edge_between_two_points_is_refused_and_one_past_the_window_is_taken() {
    let case = PulsatileCase::plain();
    let off = PULSE_NS + 1;
    let system = |event: BoundaryEvent| {
        let events = vec![event, water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED)];
        let boundary = BoundaryPort::new(events).expect("parsed");
        let parameters = case.body().bind(case.packet()).expect("bound");
        let request = InitializationRequest::at(at(0)).reading(&case.lens);
        case.body().initialization(parameters, boundary, request).err()
    };
    let refused = |error| matches!(error, Some(AdmissionError::DeliveryOffGrid { .. }));
    assert!(refused(system(water(b"late end", 0, PULSE, 0, off, DELIVERED))));
    assert!(refused(system(water(
        b"late stamp",
        0,
        PULSE,
        off,
        PERIOD_NS / 2,
        1.0
    ))));
    let past = PERIOD_NS + 1;
    assert_eq!(system(water(b"past", 0, PULSE, past, past + 1, 1.0)), None);
}

/// A solved value is off the clock by rounding, and a period off the clock can round to nothing at the first step.
#[test]
fn a_fit_on_a_forcings_period_is_refused_though_a_law_reads_it() {
    let case = PulsatileCase::new(Variant::PeriodRead);
    let (mut packet, _, _) = steady_packet(&case);
    let row = boundary_row(READING);
    let read = Snapshot::new(
        row,
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Product<Rate<Water>, Time>>(1.0),
    );
    let timed = AnchorId::new("fixture.timed");
    packet.anchor(Synthetic::new(timed, read, NOTE)).expect("once");
    packet
        .calibrated(KNOTS, Binding::Body, measure::<Time>(1.0), timed)
        .expect("once");
    let amplitude = measure::<Dimensionless>(0.5);
    packet
        .synthetic(WOBBLE, Binding::Body, amplitude, NOTE)
        .expect("once");
    packet
        .start(row, measure::<Product<Rate<Water>, Time>>(1.0), NOTE)
        .expect("once");
    assert_eq!(
        case.body().bind(packet).err(),
        Some(AdmissionError::ForcingPeriod { key: KNOTS })
    );
}

#[test]
fn a_fit_no_row_feels_at_the_start_is_refused_by_its_key() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let even = 50.0;
    let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(even), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(even), NOTE)
        .expect("once");
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), even))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(1234.5), MEAN)
        .expect("once");
    let core = reference(REFERENCE_NS);
    assert_eq!(
        admit_solved(case.body(), packet, empty_port(), &core, &case.lens, &store).err(),
        Some(InitializationFailure::Admission(AdmissionError::FitUnread {
            key: E,
            binding: NETWORK
        }))
    );
}

/// `E` fills every end. The anchor reads the pair at rest, and only the other pair feels the fit.
#[test]
fn a_fit_felt_only_away_from_its_anchor_is_refused_by_its_key() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Apart);
    let kinds = case.body().rows().iter().map(|row| row.kind());
    let at_rest: Vec<RowKind> = kinds
        .filter(|kind| *kind != case.a() && *kind != case.b())
        .collect();
    let (elastance, even) = (2.0, 50.0);
    let difference = DELIVERED / (CONDUCTANCE * elastance);
    let mut packet = ParameterPacket::periodic(cycle(4));
    packet.within(admission_tolerance());
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    for (row, amount) in [
        (case.a(), (TOTAL + difference) / 2.0),
        (case.b(), (TOTAL - difference) / 2.0),
        (at_rest[0], even),
        (at_rest[1], even),
    ] {
        packet.start(row, measure::<Water>(amount), NOTE).expect("once");
    }
    let read = Snapshot::new(
        at_rest[0],
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Water>(even),
    );
    packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(elastance), MEAN)
        .expect("once");
    let channel = ChannelSpec::new(GAUGE, at_rest[0]).averaged(count(4));
    let lens = case
        .body()
        .lens(vec![channel], count(PERIOD_NS / 4))
        .expect("a lens");
    let boundary = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
    ])
    .expect("parsed");
    let core = reference(REFERENCE_NS);
    assert_eq!(
        admit_solved(case.body(), packet, boundary, &core, &lens, &store).err(),
        Some(InitializationFailure::Admission(AdmissionError::FitUnread {
            key: E,
            binding: NETWORK
        }))
    );
}

#[test]
fn a_first_mode_has_a_record() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Hazard);
    let mut packet = ParameterPacket::new();
    let g = measure::<Conductance<Water>>(CONDUCTANCE);
    packet.synthetic(G, NETWORK, g, NOTE).expect("once");
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let pace = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(PACE, Binding::Body, pace, NOTE).expect("once");
    packet
        .start(case.a(), measure::<Water>(START[0]), NOTE)
        .expect("once");
    packet
        .start(case.b(), measure::<Water>(START[1]), NOTE)
        .expect("once");
    packet
        .start(
            RowKind::Memory(name("hazard").into()),
            measure::<Dimensionless>(0.0),
            NOTE,
        )
        .expect("once");
    packet.start_mode(name("rhythm"), "ectopic", NOTE).expect("once");
    let core = reference(SECOND);
    let lens = case.body().lens(Vec::new(), count(SECOND)).expect("a lens");
    let solved = admit_solved(case.body(), packet, empty_port(), &core, &lens, &store).expect("solved");
    let mode = ValueName::Mode {
        variable: name("rhythm").into(),
        value: "ectopic",
    };
    assert_eq!(
        record(&solved.provenance, mode).provenance,
        ValueProvenance::Fixture
    );
}

#[test]
fn a_hazard_under_a_cycle_starts_where_the_packet_puts_it_and_accrues_from_the_anchor_moment() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Hazard);
    let mut packet = case.packet_without_fit();
    packet
        .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
        .expect("once");
    let pace = 4.0;
    let rate = measure::<Rate<Dimensionless>>(pace);
    packet.synthetic(PACE, Binding::Body, rate, NOTE).expect("once");
    let hazard = RowKind::Memory(name("hazard").into());
    let start = 0.25;
    packet
        .start(hazard, measure::<Dimensionless>(start), NOTE)
        .expect("once");
    packet.start_mode(name("rhythm"), "sinus", NOTE).expect("once");
    let core = reference(REFERENCE_NS);
    let solved = admit_solved(
        case.body(),
        packet,
        port(0..case.cycles),
        &core,
        &case.lens,
        &store,
    )
    .expect("solved");
    let row = (case.body().rows().iter())
        .find(|row| row.kind() == hazard)
        .expect("the body declares it")
        .id();
    let mut session = solved.session;
    assert_eq!(hi(session.record().accepted().value(row)), start);
    let fired = loop {
        let Step::Accepted(next, receipt) = session.step() else {
            panic!("a step was not accepted");
        };
        if let Some(event) = receipt.fired().first() {
            break *event;
        }
        session = next;
    };
    let reached = start + pace * seconds(fired.at().nanoseconds());
    let floor = pace * seconds(core.resolution().minimum_interval_ns().get());
    let threshold = hi(fired.threshold());
    let past = reached - threshold;
    assert!((-1e-12..=floor).contains(&past), "{past} past the draw");
}

#[test]
fn a_points_block_of_the_ring_is_its_own_stage_where_a_hazard_reads_a_row() {
    let store = MemoryStore::default();
    let case = PulsatileCase::new(Variant::HazardReads);
    let packet = || {
        let mut packet = case.packet_without_fit();
        packet
            .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
            .expect("once");
        let one = measure::<Dimensionless>(1.0);
        packet.synthetic(SET, Binding::Body, one, NOTE).expect("once");
        let rate = measure::<Rate<Dimensionless>>(1.0);
        packet.synthetic(PACE, Binding::Body, rate, NOTE).expect("once");
        for (local, start) in [("hazard", 0.0), (SETTLED, 1.0)] {
            let row = RowKind::Memory(name(local).into());
            packet
                .start(row, measure::<Dimensionless>(start), NOTE)
                .expect("once");
        }
        packet.start_mode(name("rhythm"), "sinus", NOTE).expect("once");
        packet
    };
    let core = reference(REFERENCE_NS);
    let port = port(0..case.cycles);
    admit_solved(case.body(), packet(), port, &core, &case.lens, &store).expect("solved");
    let system = case.system(packet());
    let workspace = system.workspace();
    let ring = system.linearize(&workspace).expect("a matrix");
    for point in 0..system.points() - 1 {
        let (_, own) = system
            .stage(&workspace, workspace.legs_of(point)[0])
            .expect("a stage");
        let block = system.block(&ring, point);
        assert_eq!(block.view().values(), own.view().values(), "point {point}");
    }
}

#[test]
fn the_goal_and_its_grid_are_in_the_packet_hash() {
    let case = PulsatileCase::plain();
    let hash = |intervals| {
        let other = PulsatileCase::plain().with_intervals(intervals);
        case.body().bind(other.packet()).expect("bound").packet_hash()
    };
    assert_eq!(hash(64), hash(64));
    assert_ne!(hash(64), hash(32));
    let slow = PulsatileCase::new(Variant::Slow);
    let read_as = |statistic| {
        let read = Snapshot::new(slow.a(), GAUGE, statistic, measure::<Water>(MEAN_A));
        let mut packet = slow.packet_without_fit();
        packet
            .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
            .expect("once");
        packet.anchor(Synthetic::new(MEAN, read, NOTE)).expect("once");
        slow.body().bind(packet).expect("bound").packet_hash()
    };
    assert_ne!(
        read_as(AnchorStatistic::Instant),
        read_as(AnchorStatistic::CycleMean)
    );
}

#[test]
fn two_builds_of_one_packet_start_on_the_same_bits() {
    let case = PulsatileCase::new(Variant::Forced);
    let second = AnchorId::new("fixture.mean-b");
    let mean = |id, row, value| case.mean_anchor(id, row, value);
    let build = |fits_first: bool| {
        let mut packet = ParameterPacket::periodic(cycle(INTERVALS));
        if fits_first {
            packet
                .anchor(mean(second, case.b(), TOTAL - MEAN_A))
                .expect("once");
            packet.anchor(mean(MEAN, case.a(), MEAN_A)).expect("once");
            let g = measure::<Conductance<Water>>(CONDUCTANCE);
            packet.calibrated(G, NETWORK, g, second).expect("once");
            let e = measure::<Elastance>(GUESS);
            packet.calibrated(E, NETWORK, e, MEAN).expect("once");
        } else {
            packet.anchor(mean(MEAN, case.a(), MEAN_A)).expect("once");
            packet
                .anchor(mean(second, case.b(), TOTAL - MEAN_A))
                .expect("once");
            let e = measure::<Elastance>(GUESS);
            packet.calibrated(E, NETWORK, e, MEAN).expect("once");
            let g = measure::<Conductance<Water>>(CONDUCTANCE);
            packet.calibrated(G, NETWORK, g, second).expect("once");
        }
        let period = measure::<Time>(1.0);
        packet
            .synthetic(KNOTS, Binding::Body, period, NOTE)
            .expect("once");
        let amplitude = measure::<Dimensionless>(0.5);
        packet
            .synthetic(WOBBLE, Binding::Body, amplitude, NOTE)
            .expect("once");
        packet
            .start(case.a(), measure::<Water>(START[0]), NOTE)
            .expect("once");
        packet
            .start(case.b(), measure::<Water>(START[1]), NOTE)
            .expect("once");
        packet
    };
    let hash = |packet| case.body().bind(packet).expect("bound").packet_hash();
    assert_eq!(hash(build(true)), hash(build(false)));
    let parts = |fits_first| {
        let system = case.system(build(fits_first));
        let mut workspace = system.workspace();
        let residuals = system.evaluate(&workspace).expect("rows");
        let jacobian = system.linearize(&workspace).expect("a matrix");
        let bits = |values: &[f64]| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
        (
            bits(workspace.unknowns_mut()),
            bits(&residuals),
            bits(jacobian.view().values()),
        )
    };
    assert_eq!(parts(true), parts(false));
}

#[test]
fn which_anchor_a_fit_names_is_in_the_hash() {
    let case = PulsatileCase::plain();
    let (first, second) = (AnchorId::new("fixture.a"), AnchorId::new("fixture.b"));
    let hash = |target| {
        let mut packet = case.packet_without_fit();
        packet
            .anchor(case.mean_anchor(first, case.a(), MEAN_A))
            .expect("once");
        packet
            .anchor(case.mean_anchor(second, case.b(), TOTAL - MEAN_A))
            .expect("once");
        packet
            .calibrated(E, NETWORK, measure::<Elastance>(GUESS), target)
            .expect("once");
        case.body().bind(packet).expect("bound").packet_hash()
    };
    assert_ne!(hash(first), hash(second));
}

#[derive(Clone, Copy)]
struct Stated {
    method: &'static str,
    value: f64,
    anchor_note: &'static str,
    range: [f64; 2],
    other_range: [f64; 2],
    record_note: &'static str,
    reason: &'static str,
    identity: &'static str,
    scale: f64,
    seed: u64,
    tolerance: f64,
}
const STATED: Stated = Stated {
    method: GAUGE,
    value: MEAN_A,
    anchor_note: NOTE,
    range: [1.0, 3.0],
    other_range: [0.0, 9.0],
    record_note: NOTE,
    reason: "a reason",
    identity: "an identity",
    scale: 2.0,
    seed: 1,
    tolerance: 1e-9,
};

fn stated_hash(case: &PulsatileCase, stated: Stated) -> PacketHash {
    let mut packet = case.packet_without_fit();
    let tolerance = ErrorScales::uniform(measure(stated.tolerance), measure(1e-12)).expect("positive");
    packet.within(tolerance);
    let speed = measure::<Rate<Dimensionless>>(1.0);
    packet.synthetic(PACE, Binding::Body, speed, NOTE).expect("once");
    let settled = RowKind::Memory(name(SETTLED).into());
    packet
        .start(settled, measure::<Dimensionless>(1.0), NOTE)
        .expect("once");
    let read = Snapshot::new(
        case.a(),
        stated.method,
        AnchorStatistic::CycleMean,
        measure::<Water>(stated.value),
    );
    packet
        .anchor(Synthetic::new(MEAN, read, stated.anchor_note))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let [low, high] = stated.range.map(measure::<Dimensionless>);
    packet
        .population(TONE, low, high, stated.record_note)
        .expect("once");
    let seed = PacketSeed::new([stated.seed, 2, 3, 4]);
    packet.sampled(TONE, Binding::Body, seed).expect("a record");
    let [low, high] = stated.other_range.map(measure::<Dimensionless>);
    packet.population(RATIO, low, high, NOTE).expect("once");
    let ratio = measure::<Dimensionless>(4.5);
    packet
        .authored(RATIO, Binding::Body, ratio, stated.reason)
        .expect("inside");
    packet
        .derived(
            DOUBLED,
            Binding::Body,
            stated.identity,
            OF_THE_RATIO,
            measure(stated.scale),
        )
        .expect("once");
    case.body().bind(packet).expect("bound").packet_hash()
}

#[test]
fn a_delivery_inside_the_window_is_in_the_hash_a_run_names_and_one_past_it_is_not() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let named = |events: Vec<BoundaryEvent>| {
        let boundary = BoundaryPort::new(events).expect("parsed");
        let solved = admit_solved(case.body(), case.packet(), boundary, &core, &case.lens, &store);
        let session = solved.expect("solved").session;
        session.record().identity().digest()
    };
    let pulse = |from| water(b"pulse", 0, PULSE, from, from + PULSE_NS, DELIVERED);
    let drain = || water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED);
    let later = || water(b"later", 0, PULSE, PERIOD_NS, 2 * PERIOD_NS, 1.0);
    let base = named(vec![pulse(0), drain()]);
    assert_ne!(base, named(vec![pulse(PERIOD_NS / 2), drain()]));
    assert_eq!(base, named(vec![pulse(0), drain(), later()]));
}

#[test]
fn the_moment_a_run_starts_is_in_the_hash_it_names() {
    let case = PulsatileCase::new(Variant::Slow);
    let named = |moment: u64| {
        let mut packet = ParameterPacket::new();
        packet
            .synthetic(E, NETWORK, measure::<Elastance>(GUESS), NOTE)
            .expect("once");
        let g = measure::<Conductance<Water>>(CONDUCTANCE);
        packet.synthetic(G, NETWORK, g, NOTE).expect("once");
        packet
            .start(case.a(), measure::<Water>(START[0]), NOTE)
            .expect("once");
        packet
            .start(case.b(), measure::<Water>(START[1]), NOTE)
            .expect("once");
        let parameters = case.body().bind(packet).expect("bound");
        let request = InitializationRequest::at(at(moment));
        let system = (case.body().initialization(parameters, empty_port(), request)).expect("a system");
        let guess = system.workspace();
        system.admit(guess, case.history()).expect("exact").packet_hash()
    };
    assert_eq!(named(0), named(0));
    assert_ne!(named(0), named(5 * SECOND));
}

#[test]
fn every_part_of_a_packet_is_in_its_hash() {
    let case = PulsatileCase::new(Variant::Extra);
    let base = stated_hash(&case, STATED);
    assert_eq!(base, stated_hash(&case, STATED));
    let changed = [
        Stated {
            method: "another",
            ..STATED
        },
        Stated {
            value: MEAN_A + 1.0,
            ..STATED
        },
        Stated {
            anchor_note: "another",
            ..STATED
        },
        Stated {
            range: [0.5, 3.0],
            ..STATED
        },
        Stated {
            range: [1.0, 3.5],
            ..STATED
        },
        Stated {
            other_range: [0.0, 10.0],
            ..STATED
        },
        Stated {
            other_range: [1.0, 9.0],
            ..STATED
        },
        Stated {
            record_note: "another",
            ..STATED
        },
        Stated {
            reason: "another",
            ..STATED
        },
        Stated {
            identity: "another",
            ..STATED
        },
        Stated { scale: 3.0, ..STATED },
        Stated { seed: 2, ..STATED },
        Stated {
            tolerance: 1e6,
            ..STATED
        },
    ];
    for (at, stated) in changed.into_iter().enumerate() {
        assert_ne!(stated_hash(&case, stated), base, "change {at}");
    }
}

#[test]
fn a_late_input_inside_the_window_is_refused_and_one_at_its_end_is_taken() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let mut session = admit_solved(case.body(), case.packet(), port(0..1), &core, &case.lens, &store)
        .expect("solved")
        .session;
    assert_eq!(session.record().earliest_stamp(), at(PERIOD_NS));
    let late = |tag, stamp| {
        let event = water(tag, 0, PULSE, stamp, stamp + PERIOD_NS / 8, 1.0);
        AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a command"), event)
    };
    let id = InputId::new(Digest::of_canonical(b"inside\0\0\0\0\0\0\0\0"));
    assert_eq!(
        session.enqueue(late(b"inside", PERIOD_NS - 1)).err(),
        Some(AdmissionError::EventBeforeFence {
            id,
            fence: at(PERIOD_NS)
        })
    );
    assert!(session.enqueue(late(b"at its end", PERIOD_NS)).is_ok());
}

struct ScriptedClock {
    next: core::cell::Cell<u64>,
}
impl WallClock for ScriptedClock {
    fn elapsed_ns(&self) -> Option<u64> {
        let now = self.next.get();
        self.next.set(now + PERIOD_NS / 8);
        Some(now)
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

#[test]
fn every_replay_gate_passes_with_deliveries_inside_the_window() {
    let case = PulsatileCase::plain();
    let cores = || reference(REFERENCE_NS);
    let clock = ScriptedClock {
        next: core::cell::Cell::new(0),
    };
    let plan = ReplayPlan {
        clock: &clock,
        simulated_per_wall: 1,
        chunks: vec![PERIOD_NS / 3, PERIOD_NS / 7],
        resume_every: 16,
        chance: None,
    };
    assert!(replay_gates(&case, &cores, &plan).is_ok());
}

fn bound_rate(
    rate: impl for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Cardiovascular>,
        &Parameter<'b, Cardiovascular, Pressure>,
        &Parameter<'b, Cardiovascular, Pressure>,
    ) -> Expr<'b, 'k, Cardiovascular, Rate<Dimensionless>>,
) -> Option<AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let body = assemble(schema, |mut body| {
        let (mut laws, _ports) = body.cardiovascular()?.parts();
        let p = laws.parameter::<Pressure>(ParameterKey::new("fixture.p"), Admissible::positive());
        let q = laws.parameter::<Pressure>(ParameterKey::new("fixture.q"), Admissible::positive());
        let slot = laws.state::<Dimensionless>("memory", Admissible::finite());
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        let kernel = laws.kernel(|mut k| {
            let value = rate(&mut k, &p, &q);
            k.finish(value, laws.every_mode(), beat)
        });
        laws.memory_rate(&slot, kernel);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    body.bind(ParameterPacket::<SyntheticFixture>::new()).err()
}

fn zero_times<'b, 'k>(
    k: &mut Kernel<'b, 'k, Cardiovascular>,
    ratio: Expr<'b, 'k, Cardiovascular, Dimensionless>,
) -> Expr<'b, 'k, Cardiovascular, Rate<Dimensionless>> {
    let nothing = k.zero::<Rate<Dimensionless>>();
    k.scale(nothing, ratio)
}

#[test]
fn finding_15_two_equal_expressions_divided_are_refused_by_name() {
    let refused = Some(AdmissionError::UnbackedConstant { law: name("memory") });
    let sums = bound_rate(|k, p, _| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(p), k.parameter(p), k.parameter(p));
        let (top, bottom) = (k.add(a, b), k.add(c, d));
        let ratio = k.divide(top, bottom);
        let one = k.as_dimension::<_, Dimensionless>(ratio);
        zero_times(k, one)
    });
    assert_eq!(sums, refused);
    let swapped = bound_rate(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
        let (top, bottom) = (k.add(a, b), k.add(c, d));
        let ratio = k.divide(top, bottom);
        let one = k.as_dimension::<_, Dimensionless>(ratio);
        zero_times(k, one)
    });
    assert_eq!(swapped, refused);
    let limits = bound_rate(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
        let (one, other) = (k.parameter(q), k.parameter(q));
        let (top, bottom) = (k.smooth_max(a, b, one), k.smooth_max(c, d, other));
        let ratio = k.divide(top, bottom);
        let one = k.as_dimension::<_, Dimensionless>(ratio);
        zero_times(k, one)
    });
    assert_eq!(limits, refused);
    let floors = bound_rate(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
        let (one, other) = (k.parameter(q), k.parameter(q));
        let (top, bottom) = (k.smooth_min(a, b, one), k.smooth_min(c, d, other));
        let ratio = k.divide(top, bottom);
        let one = k.as_dimension::<_, Dimensionless>(ratio);
        zero_times(k, one)
    });
    assert_eq!(floors, refused);
}

fn bound_ratio<R: Dimension>(
    ratio: impl for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Cardiovascular>,
        &Parameter<'b, Cardiovascular, Pressure>,
        &Parameter<'b, Cardiovascular, Pressure>,
    ) -> Expr<'b, 'k, Cardiovascular, R>,
) -> Option<AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let body = assemble(schema, |mut body| {
        let (mut laws, _ports) = body.cardiovascular()?.parts();
        let p = laws.parameter::<Pressure>(ParameterKey::new("fixture.p"), Admissible::positive());
        let q = laws.parameter::<Pressure>(ParameterKey::new("fixture.q"), Admissible::positive());
        let slot = laws.algebraic::<R>("ratio", Admissible::finite());
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        let kernel = laws.kernel(|mut k| {
            let x = k.algebraic(&slot);
            let ratio = ratio(&mut k, &p, &q);
            let residual = k.subtract(x, ratio);
            k.finish(residual, laws.every_mode(), beat)
        });
        laws.residual(&slot, kernel);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    body.bind(ParameterPacket::<SyntheticFixture>::new()).err()
}

#[test]
fn finding_15_two_equal_products_divided_are_refused_by_name() {
    let products = bound_ratio(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
        let (top, bottom) = (k.multiply(a, b), k.multiply(c, d));
        k.divide(top, bottom)
    });
    assert_eq!(
        products,
        Some(AdmissionError::UnbackedConstant { law: name("ratio") })
    );
}

#[test]
fn finding_15_a_value_over_its_own_cast_is_refused_by_name() {
    let cast = bound_ratio(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(p), k.parameter(q));
        let (top, bottom) = (k.divide(a, b), k.divide(c, d));
        let bottom = k.as_dimension::<_, Dimensionless>(bottom);
        k.divide(top, bottom)
    });
    assert_eq!(
        cast,
        Some(AdmissionError::UnbackedConstant { law: name("ratio") })
    );
}

#[test]
fn finding_15_two_different_expressions_divided_are_backed() {
    let outcome = bound_rate(|k, p, q| {
        let (a, b, c, d) = (k.parameter(p), k.parameter(p), k.parameter(p), k.parameter(q));
        let (top, bottom) = (k.add(a, b), k.add(c, d));
        let ratio = k.divide(top, bottom);
        let ratio = k.as_dimension::<_, Dimensionless>(ratio);
        zero_times(k, ratio)
    });
    assert!(!matches!(outcome, Some(AdmissionError::UnbackedConstant { .. })));
}

#[test]
fn a_free_direction_on_the_ring_names_the_unknown_and_stage_not_the_recheck_row() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let regulated = map.site::<VesselSegment>("alpha", origin());
    let stomach = map.site::<VesselSegment>("stomach", origin());
    let gut = map.site::<VesselSegment>("gut", origin());
    map.contain(root.id(), regulated.id());
    map.contain(root.id(), stomach.id());
    map.contain(root.id(), gut.id());
    map.connect(Network::Vascular, stomach.id(), gut.id());
    let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    schema
        .boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, regulated.id(), Space::Lumen)
        .expect("a boundary");
    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, cv_ports) = body.cardiovascular()?.parts();
        let route = cv_ports.circulation(&mut cv);
        let transit =
            cv.edge_parameter::<_, Rate<Water>>(ParameterKey::new("cv.transit"), Admissible::nonnegative());
        let flow = cv.edge_kernel(|mut k| {
            let rate = k.edge_parameter(&transit);
            k.finish(rate, cv.every_mode(), class)
        });
        cv.transfer_along(&route, flow);
        body.add(cv.finish());

        let (mut bd, bd_ports) = body.boundary()?.parts();
        let drain = bd_ports.route::<Water>(DRAIN)?.route;
        let speed =
            bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::positive());
        let target = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::positive());
        let drain_flow = bd.kernel(|mut k| {
            let amount = k.read(&drain.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        bd.transfer(Transfer::new(&drain, drain_flow));
        body.add(bd.finish());
        body.compile()
    })
    .expect("compiled");
    let row_of = |site: SiteId| {
        body.rows()
            .iter()
            .find(|row| row.kind() == lumen(site))
            .expect("a pool row")
            .id()
    };
    let regulated_row = row_of(regulated.id());
    let stomach_row = row_of(stomach.id());
    let gut_row = row_of(gut.id());
    assert_eq!(regulated_row, body.rows()[0].id());

    let build_packet = || {
        let mut packet = ParameterPacket::periodic(cycle(4));
        packet.within(admission_tolerance());
        packet
            .synthetic(
                ParameterKey::new("cv.transit"),
                NETWORK,
                measure::<Rate<Water>>(0.0),
                NOTE,
            )
            .expect("once");
        packet
            .synthetic(
                ParameterKey::new("bd.speed"),
                Binding::Body,
                measure::<Rate<Dimensionless>>(1e-3),
                NOTE,
            )
            .expect("once");
        packet
            .synthetic(
                ParameterKey::new("bd.target"),
                Binding::Body,
                measure::<Water>(10.0),
                NOTE,
            )
            .expect("once");
        packet
            .start(lumen(regulated.id()), measure::<Water>(1.0), NOTE)
            .expect("once");
        packet
            .start(lumen(stomach.id()), measure::<Water>(50.0), NOTE)
            .expect("once");
        packet
            .start(lumen(gut.id()), measure::<Water>(50.0), NOTE)
            .expect("once");
        packet
    };

    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(REFERENCE_NS);
    let parameters = body.bind(build_packet()).expect("bound");
    let system = body
        .initialization(
            parameters,
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .expect("a system");
    let workspace = system.workspace();
    let residuals = system.evaluate(&workspace).expect("residuals");
    let jacobian = system.linearize(&workspace).expect("jacobian");
    let slot = system
        .solve(&workspace, &jacobian, &residuals)
        .err()
        .expect("free direction has no pivot");
    let rows = body.rows().len();
    let expected_row = body.rows()[slot % rows].id();
    let expected_stage = slot / rows;
    assert!(
        expected_stage >= 2,
        "expected global stage preserving leg > 0, got {expected_stage}"
    );
    assert!(
        expected_row == stomach_row || expected_row == gut_row,
        "solve named {expected_row:?}, expected stomach ({stomach_row:?}) or gut ({gut_row:?})"
    );

    let refused = admit_solved(&body, build_packet(), empty_port(), &core, &lens, &store).err();
    assert_eq!(
        refused,
        Some(InitializationFailure::NoRank {
            row: expected_row,
            stage: Some(expected_stage),
        }),
        "expected NoRank at {expected_row:?} stage {expected_stage}, got {refused:?} (regulated is {regulated_row:?})"
    );
}

#[test]
fn an_unsolved_ring_with_an_anchor_on_one_end_stage_names_the_rings_missing_pivot() {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let alpha = map.site::<VesselSegment>("alpha", origin());
    let beta = map.site::<VesselSegment>("beta", origin());
    let gamma = map.site::<VesselSegment>("gamma", origin());
    map.contain(root.id(), alpha.id());
    map.contain(root.id(), beta.id());
    map.contain(root.id(), gamma.id());
    let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    schema
        .boundary::<Water>("drain_a", BoundaryDirection::OutOfBody, alpha.id(), Space::Lumen)
        .expect("a boundary");
    schema
        .boundary::<Water>("drain_b", BoundaryDirection::OutOfBody, beta.id(), Space::Lumen)
        .expect("a boundary");
    schema
        .boundary::<Water>("drain_c", BoundaryDirection::OutOfBody, gamma.id(), Space::Lumen)
        .expect("a boundary");
    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, bd_ports) = body.boundary()?.parts();
        let drain_a = bd_ports.route::<Water>("drain_a")?.route;
        let drain_b = bd_ports.route::<Water>("drain_b")?.route;
        let drain_c = bd_ports.route::<Water>("drain_c")?.route;
        let speed_a =
            bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_a"), Admissible::positive());
        let speed_zero = bd
            .parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_zero"), Admissible::nonnegative());
        let target = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::positive());
        let flow_a = bd.kernel(|mut k| {
            let amount = k.read(&drain_a.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed_a);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        let flow_b = bd.kernel(|mut k| {
            let amount = k.read(&drain_a.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed_a);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        let flow_c = bd.kernel(|mut k| {
            let amount = k.read(&drain_c.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed_zero);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        bd.transfer(Transfer::new(&drain_a, flow_a));
        bd.transfer(Transfer::new(&drain_b, flow_b));
        bd.transfer(Transfer::new(&drain_c, flow_c));
        body.add(bd.finish());
        body.compile()
    })
    .expect("compiled");
    let row_of = |site: SiteId| {
        body.rows()
            .iter()
            .find(|row| row.kind() == lumen(site))
            .expect("a pool row")
            .id()
    };
    let beta_row = row_of(beta.id());
    let gamma_row = row_of(gamma.id());

    let mut packet = ParameterPacket::periodic(cycle(1));
    packet.within(admission_tolerance());
    packet
        .synthetic(
            ParameterKey::new("bd.speed_a"),
            Binding::Body,
            measure::<Rate<Dimensionless>>(1e-3),
            NOTE,
        )
        .expect("once");
    packet
        .synthetic(
            ParameterKey::new("bd.speed_zero"),
            Binding::Body,
            measure::<Rate<Dimensionless>>(0.0),
            NOTE,
        )
        .expect("once");
    packet
        .start(lumen(alpha.id()), measure::<Water>(1.0), NOTE)
        .expect("once");
    packet
        .start(lumen(beta.id()), measure::<Water>(20.0), NOTE)
        .expect("once");
    packet
        .start(lumen(gamma.id()), measure::<Water>(30.0), NOTE)
        .expect("once");
    let anchor_id = AnchorId::new("fixture.beta_mean");
    let read = Snapshot::new(
        lumen(beta.id()),
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Water>(20.0),
    );
    packet
        .anchor(Synthetic::new(anchor_id, read, NOTE))
        .expect("once");
    packet
        .calibrated(
            ParameterKey::new("bd.target"),
            Binding::Body,
            measure::<Water>(10.0),
            anchor_id,
        )
        .expect("once");
    let lens = body
        .lens(vec![ChannelSpec::new(GAUGE, lumen(beta.id()))], count(SECOND))
        .expect("a lens");
    let parameters = body.bind(packet).expect("bound");
    let system = body
        .initialization(
            parameters,
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .expect("a system");
    let workspace = system.workspace();
    let residuals = system.evaluate(&workspace).expect("residuals");
    let jacobian = system.linearize(&workspace).expect("jacobian");
    let slot = system
        .solve(&workspace, &jacobian, &residuals)
        .err()
        .expect("gamma has no pivot");
    let rows = body.rows().len();
    let expected_row = body.rows()[slot % rows].id();
    let expected_stage = slot / rows;
    assert_eq!(expected_row, gamma_row);
    assert_ne!(expected_row, beta_row);

    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let refused = system.admit(workspace, history).err();
    assert_eq!(
        refused,
        Some(InitializationFailure::NoRank {
            row: expected_row,
            stage: Some(expected_stage),
        }),
        "expected full-ring pivot {expected_row:?} stage {expected_stage} rather than rankless beta ({beta_row:?}), got {refused:?}"
    );
}

#[test]
fn a_full_rank_unsolved_workspace_with_a_zero_fit_guess_refuses_inconsistent_not_fit_unread() {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let alpha = map.site::<VesselSegment>("alpha", origin());
    map.contain(root.id(), alpha.id());
    let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    schema
        .boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, alpha.id(), Space::Lumen)
        .expect("a boundary");
    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, bd_ports) = body.boundary()?.parts();
        let drain = bd_ports.route::<Water>(DRAIN)?.route;
        let speed =
            bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::positive());
        let target = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::nonnegative());
        let flow = bd.kernel(|mut k| {
            let amount = k.read(&drain.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        bd.transfer(Transfer::new(&drain, flow));
        body.add(bd.finish());
        body.compile()
    })
    .expect("compiled");

    let mut packet = ParameterPacket::periodic(cycle(1));
    packet.within(admission_tolerance());
    packet
        .synthetic(
            ParameterKey::new("bd.speed"),
            Binding::Body,
            measure::<Rate<Dimensionless>>(1e-3),
            NOTE,
        )
        .expect("once");
    packet
        .start(lumen(alpha.id()), measure::<Water>(1.0), NOTE)
        .expect("once");
    let anchor_id = AnchorId::new("fixture.alpha_mean");
    let read = Snapshot::new(
        lumen(alpha.id()),
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Water>(10.0),
    );
    packet
        .anchor(Synthetic::new(anchor_id, read, NOTE))
        .expect("once");
    packet
        .calibrated(
            ParameterKey::new("bd.target"),
            Binding::Body,
            measure::<Water>(0.0),
            anchor_id,
        )
        .expect("once");
    let lens = body
        .lens(vec![ChannelSpec::new(GAUGE, lumen(alpha.id()))], count(SECOND))
        .expect("a lens");
    let parameters = body.bind(packet).expect("bound");
    let system = body
        .initialization(
            parameters,
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .expect("a system");
    let workspace = system.workspace();
    let residuals = system.evaluate(&workspace).expect("residuals");
    let jacobian = system.linearize(&workspace).expect("jacobian");
    assert!(
        system.solve(&workspace, &jacobian, &residuals).is_ok(),
        "ring should have full rank even at zero fit guess"
    );

    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let refused = system.admit(workspace, history).err();
    assert!(
        matches!(refused, Some(InitializationFailure::Inconsistent { .. })),
        "expected Inconsistent on full-rank unsolved workspace, got {refused:?}"
    );
}

#[test]
fn a_nonfinite_jacobian_on_an_unsolved_ring_names_undefined_not_fit_unread() {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let alpha = map.site::<VesselSegment>("alpha", origin());
    let beta = map.site::<VesselSegment>("beta", origin());
    map.contain(root.id(), alpha.id());
    map.contain(root.id(), beta.id());
    let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    schema
        .boundary::<Water>("drain_a", BoundaryDirection::OutOfBody, alpha.id(), Space::Lumen)
        .expect("a boundary");
    schema
        .boundary::<Water>("drain_b", BoundaryDirection::OutOfBody, beta.id(), Space::Lumen)
        .expect("a boundary");
    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, bd_ports) = body.boundary()?.parts();
        let drain_a = bd_ports.route::<Water>("drain_a")?.route;
        let drain_b = bd_ports.route::<Water>("drain_b")?.route;
        let rate_k = bd.parameter::<Rate<Water>>(ParameterKey::new("bd.rate_k"), Admissible::positive());
        let ref_amt = bd.parameter::<Water>(ParameterKey::new("bd.ref"), Admissible::positive());
        let speed_b =
            bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_b"), Admissible::positive());
        let target = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::nonnegative());
        let flow_a = bd.kernel(|mut k| {
            let amount = k.read(&drain_a.amount::<Water>());
            let ref_amt = k.parameter(&ref_amt);
            let ratio = k.divide(amount, ref_amt);
            let ratio = k.as_dimension::<_, Dimensionless>(ratio);
            let log = k.ln(ratio);
            let rate_k = k.parameter(&rate_k);
            let rate = k.scale(rate_k, log);
            k.finish(rate, bd.every_mode(), class)
        });
        let flow_b = bd.kernel(|mut k| {
            let amount = k.read(&drain_b.amount::<Water>());
            let target = k.parameter(&target);
            let speed = k.parameter(&speed_b);
            let rate = k.relax(amount, target, speed);
            k.finish(rate, bd.every_mode(), class)
        });
        bd.transfer(Transfer::new(&drain_a, flow_a));
        bd.transfer(Transfer::new(&drain_b, flow_b));
        body.add(bd.finish());
        body.compile()
    })
    .expect("compiled");

    let mut packet = ParameterPacket::periodic(cycle(1));
    packet.within(admission_tolerance());
    packet
        .synthetic(
            ParameterKey::new("bd.rate_k"),
            Binding::Body,
            measure::<Rate<Water>>(1.0),
            NOTE,
        )
        .expect("once");
    packet
        .synthetic(
            ParameterKey::new("bd.ref"),
            Binding::Body,
            measure::<Water>(1.0),
            NOTE,
        )
        .expect("once");
    packet
        .synthetic(
            ParameterKey::new("bd.speed_b"),
            Binding::Body,
            measure::<Rate<Dimensionless>>(1e-3),
            NOTE,
        )
        .expect("once");
    packet
        .start(lumen(alpha.id()), measure::<Water>(1e-310), NOTE)
        .expect("once");
    packet
        .start(lumen(beta.id()), measure::<Water>(1.0), NOTE)
        .expect("once");
    let anchor_id = AnchorId::new("fixture.beta_mean");
    let read = Snapshot::new(
        lumen(beta.id()),
        GAUGE,
        AnchorStatistic::CycleMean,
        measure::<Water>(1.0),
    );
    packet
        .anchor(Synthetic::new(anchor_id, read, NOTE))
        .expect("once");
    packet
        .calibrated(
            ParameterKey::new("bd.target"),
            Binding::Body,
            measure::<Water>(0.0),
            anchor_id,
        )
        .expect("once");
    let lens = body
        .lens(vec![ChannelSpec::new(GAUGE, lumen(beta.id()))], count(SECOND))
        .expect("a lens");
    let parameters = body.bind(packet).expect("bound");
    let system = body
        .initialization(
            parameters,
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .expect("a system");
    let workspace = system.workspace();
    assert!(
        system.evaluate(&workspace).is_ok(),
        "residual at alpha = 1e-310 must stay finite"
    );
    let expected = InitializationFailure::Undefined {
        law: LawName {
            owner: "Boundary",
            local: "drain_a",
        },
    };
    assert_eq!(system.linearize(&workspace).err(), Some(expected));

    let history = MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let refused = system.admit(workspace, history).err();
    assert_eq!(
        refused,
        Some(expected),
        "expected Undefined from non-finite Jacobian, not a fallback diagnostic, got {refused:?}"
    );
}

#[test]
fn pulsatile_admission_admits_high_elastance_anchor_the_base_admits() {
    let store = MemoryStore::default();
    let case = PulsatileCase::plain();
    let core = reference(REFERENCE_NS);
    let mut packet = case.packet_without_fit();
    packet
        .anchor(case.mean_anchor(MEAN, case.a(), 51.5048))
        .expect("once");
    packet
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .expect("once");
    let admitted = admit_solved(case.body(), packet, port(0..1), &core, &case.lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}

#[test]
fn admitted_value_does_not_drift_past_one_part_in_a_billion_from_base_under_kept_factors() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_a = ParameterKey::new("ns.a");
    let key_d = ParameterKey::new("ns.d");
    let key_r = ParameterKey::new("ns.r");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
        let slope = laws.parameter::<Dimensionless>(key_a, Admissible::positive());
        let knee = laws.parameter::<Dimensionless>(key_d, Admissible::positive());
        let root = laws.parameter::<Dimensionless>(key_r, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&reading);
            let r = k.parameter(&root);
            let a = k.parameter(&slope);
            let d = k.parameter(&knee);
            let u = k.subtract(x, r);
            let u2 = k.scale(u, u);
            let u3 = k.scale(u2, u);
            let den = k.add(d, u2);
            let frac = k.divide(u3, den);
            let frac = k.as_dimension::<_, Dimensionless>(frac);
            let lin = k.scale(a, u);
            let residual = k.add(lin, frac);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&reading, closure);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [(key_a, 1e-6), (key_d, 1e-6), (key_r, 1.0)] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let reading = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading",
        }
        .into(),
    );
    packet
        .start(reading, measure::<Dimensionless>(2.0), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let solved = admit_solved(&body, packet, empty_port(), &core, &lens, &store).expect("solved");
    let admitted = hi(solved.session.record().accepted().value(body.rows()[0].id()));
    let base_admitted = 1.0_f64;
    let diff = (admitted - base_admitted).abs();
    assert!(
        diff <= 1e-9 * base_admitted.abs(),
        "admitted {admitted:.16}, differs from base {base_admitted:.16} by {diff:e} (limit 1e-9)"
    );
}

#[test]
fn a_first_kept_move_below_stop_preserves_the_base_admitted_reading() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_a = ParameterKey::new("ns.a");
    let key_d = ParameterKey::new("ns.d");
    let key_r = ParameterKey::new("ns.r");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
        let slope = laws.parameter::<Dimensionless>(key_a, Admissible::positive());
        let knee = laws.parameter::<Dimensionless>(key_d, Admissible::positive());
        let root = laws.parameter::<Dimensionless>(key_r, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&reading);
            let r = k.parameter(&root);
            let a = k.parameter(&slope);
            let d = k.parameter(&knee);
            let u = k.subtract(x, r);
            let u2 = k.scale(u, u);
            let u3 = k.scale(u2, u);
            let den = k.add(d, u2);
            let frac = k.divide(u3, den);
            let frac = k.as_dimension::<_, Dimensionless>(frac);
            let lin = k.scale(a, u);
            let residual = k.add(lin, frac);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&reading, closure);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [(key_a, 1e-8), (key_d, 1e-8), (key_r, 1.0)] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let reading = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading",
        }
        .into(),
    );
    packet
        .start(reading, measure::<Dimensionless>(2.0), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let solved = admit_solved(&body, packet, empty_port(), &core, &lens, &store).expect("solved");
    let admitted = hi(solved.session.record().accepted().value(body.rows()[0].id()));
    let base_admitted = 1.0_f64;
    let diff = (admitted - base_admitted).abs();
    assert!(
        diff <= 1e-9 * base_admitted.abs(),
        "admitted {admitted:.16}, differs from base {base_admitted:.16} by {diff:e} (limit 1e-9)"
    );
}

#[test]
fn admission_admits_rising_slope_logarithm_the_base_admits() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_c = ParameterKey::new("ns.c");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::positive());
        let shift = laws.parameter::<Dimensionless>(key_c, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&reading);
            let c = k.parameter(&shift);
            let log = k.ln(x);
            let residual = k.add(log, c);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&reading, closure);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    packet
        .synthetic(key_c, Binding::Body, measure::<Dimensionless>(15.99998), NOTE)
        .expect("once");
    let reading = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading",
        }
        .into(),
    );
    packet
        .start(reading, measure::<Dimensionless>(1.0), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let admitted = admit_solved(&body, packet, empty_port(), &core, &lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}

#[test]
fn a_kept_move_within_twice_the_noise_is_made_fresh_so_the_sharp_bump_body_admits() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_c1 = ParameterKey::new("ns.c1");
    let key_r = ParameterKey::new("ns.r");
    let key_cln = ParameterKey::new("ns.cln");
    let key_ucut = ParameterKey::new("ns.ucut");
    let key_kcut = ParameterKey::new("ns.kcut");
    let key_bz = ParameterKey::new("ns.bz");
    let key_kz = ParameterKey::new("ns.kz");
    let key_cz = ParameterKey::new("ns.cz");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x_slot = laws.algebraic::<Dimensionless>("reading_x", Admissible::finite());
        let y_slot = laws.algebraic::<Dimensionless>("reading_y", Admissible::positive());
        let z_slot = laws.algebraic::<Dimensionless>("reading_z", Admissible::finite());
        let c1 = laws.parameter::<Dimensionless>(key_c1, Admissible::positive());
        let root = laws.parameter::<Dimensionless>(key_r, Admissible::finite());
        let c_ln = laws.parameter::<Dimensionless>(key_cln, Admissible::finite());
        let u_cut = laws.parameter::<Dimensionless>(key_ucut, Admissible::positive());
        let k_cut = laws.parameter::<Dimensionless>(key_kcut, Admissible::positive());
        let b_z = laws.parameter::<Dimensionless>(key_bz, Admissible::positive());
        let k_z = laws.parameter::<Dimensionless>(key_kz, Admissible::positive());
        let c_z = laws.parameter::<Dimensionless>(key_cz, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure_x = laws.kernel(|mut k| {
            let x = k.algebraic(&x_slot);
            let r = k.parameter(&root);
            let c = k.parameter(&c1);
            let u = k.subtract(x, r);
            let u2 = k.scale(u, u);
            let quad = k.scale(c, u2);
            let residual = k.add(u, quad);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&x_slot, closure_x);
        let closure_y = laws.kernel(|mut k| {
            let x = k.algebraic(&x_slot);
            let y = k.algebraic(&y_slot);
            let r = k.parameter(&root);
            let c = k.parameter(&c_ln);
            let uc = k.parameter(&u_cut);
            let kc = k.parameter(&k_cut);
            let u = k.subtract(x, r);
            let gap = k.subtract(uc, u);
            let arg = k.scale(kc, gap);
            let w = k.logistic(arg);
            let shift = k.scale(c, w);
            let log = k.ln(y);
            let residual = k.add(log, shift);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&y_slot, closure_y);
        let closure_z = laws.kernel(|mut k| {
            let z = k.algebraic(&z_slot);
            let r = k.parameter(&root);
            let bz = k.parameter(&b_z);
            let kz = k.parameter(&k_z);
            let cz = k.parameter(&c_z);
            let u = k.subtract(z, r);
            let d = k.subtract(z, cz);
            let arg = k.scale(kz, d);
            let raw = k.logistic(arg);
            let bump = k.scale(bz, raw);
            let residual = k.add(u, bump);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&z_slot, closure_z);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [
        (key_c1, 0.1),
        (key_r, 1.0),
        (key_cln, 15.99998),
        (key_ucut, 1e-11),
        (key_kcut, 1e15),
        (key_bz, 0.2),
        (key_kz, 2e12),
        (key_cz, 1.01),
    ] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let rx = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_x",
        }
        .into(),
    );
    let ry = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_y",
        }
        .into(),
    );
    let rz = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_z",
        }
        .into(),
    );
    packet
        .start(rx, measure::<Dimensionless>(2.0), NOTE)
        .expect("once");
    packet
        .start(ry, measure::<Dimensionless>(1.0), NOTE)
        .expect("once");
    packet
        .row_scale(ry, measure::<Dimensionless>(3e12))
        .expect("once");
    packet
        .start(rz, measure::<Dimensionless>(1.01), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let admitted = admit_solved(&body, packet, empty_port(), &core, &lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}

#[test]
fn a_kept_move_within_twice_the_noise_is_made_again_fresh_and_admits_as_at_base() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_r = ParameterKey::new("ns.r");
    let key_b = ParameterKey::new("ns.b");
    let key_k = ParameterKey::new("ns.k");
    let key_c = ParameterKey::new("ns.c");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x_slot = laws.algebraic::<Dimensionless>("reading_x", Admissible::finite());
        let y_slot = laws.algebraic::<Dimensionless>("reading_y", Admissible::finite());
        let root = laws.parameter::<Dimensionless>(key_r, Admissible::finite());
        let b_p = laws.parameter::<Dimensionless>(key_b, Admissible::positive());
        let k_p = laws.parameter::<Dimensionless>(key_k, Admissible::positive());
        let c_p = laws.parameter::<Dimensionless>(key_c, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure_x = laws.kernel(|mut k| {
            let x = k.algebraic(&x_slot);
            let r = k.parameter(&root);
            let residual = k.subtract(x, r);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&x_slot, closure_x);
        let closure_y = laws.kernel(|mut k| {
            let y = k.algebraic(&y_slot);
            let r = k.parameter(&root);
            let b = k.parameter(&b_p);
            let kv = k.parameter(&k_p);
            let c = k.parameter(&c_p);
            let u = k.subtract(y, r);
            let d = k.subtract(y, c);
            let arg = k.scale(kv, d);
            let sig = k.logistic(arg);
            let bump = k.scale(b, sig);
            let residual = k.add(u, bump);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&y_slot, closure_y);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [(key_r, 1.0), (key_b, 0.05), (key_k, 6e11), (key_c, 1.01)] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let rx = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_x",
        }
        .into(),
    );
    let ry = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_y",
        }
        .into(),
    );
    packet
        .start(rx, measure::<Dimensionless>(1.0 + 2e-11), NOTE)
        .expect("once");
    packet
        .start(ry, measure::<Dimensionless>(1.01), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let admitted = admit_solved(&body, packet, empty_port(), &core, &lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}

#[test]
fn a_loop_kept_moves_carried_to_the_cap_is_made_again_so_the_logistic_body_admits() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_r = ParameterKey::new("ns.r");
    let key_b = ParameterKey::new("ns.b");
    let key_k = ParameterKey::new("ns.k");
    let key_c = ParameterKey::new("ns.c");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x_slot = laws.algebraic::<Dimensionless>("reading_x", Admissible::finite());
        let y_slot = laws.algebraic::<Dimensionless>("reading_y", Admissible::finite());
        let root = laws.parameter::<Dimensionless>(key_r, Admissible::finite());
        let b_p = laws.parameter::<Dimensionless>(key_b, Admissible::positive());
        let k_p = laws.parameter::<Dimensionless>(key_k, Admissible::positive());
        let c_p = laws.parameter::<Dimensionless>(key_c, Admissible::finite());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure_x = laws.kernel(|mut k| {
            let x = k.algebraic(&x_slot);
            let r = k.parameter(&root);
            let residual = k.subtract(x, r);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&x_slot, closure_x);
        let closure_y = laws.kernel(|mut k| {
            let y = k.algebraic(&y_slot);
            let r = k.parameter(&root);
            let b = k.parameter(&b_p);
            let kv = k.parameter(&k_p);
            let c = k.parameter(&c_p);
            let u = k.subtract(y, r);
            let d = k.subtract(y, c);
            let arg = k.scale(kv, d);
            let sig = k.logistic(arg);
            let bump = k.scale(b, sig);
            let residual = k.add(u, bump);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&y_slot, closure_y);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [(key_r, 5001.0), (key_b, 10_000.0), (key_k, 10.0), (key_c, 1.0)] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let rx = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_x",
        }
        .into(),
    );
    let ry = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading_y",
        }
        .into(),
    );
    packet
        .start(rx, measure::<Dimensionless>(5001.0), NOTE)
        .expect("once");
    packet
        .start(ry, measure::<Dimensionless>(4.5), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let admitted = admit_solved(&body, packet, empty_port(), &core, &lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}

#[test]
fn a_loop_kept_moves_carried_to_the_cap_is_made_again_so_the_cubic_body_admits() {
    let store = MemoryStore::default();
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
    let key_a = ParameterKey::new("ns.a");
    let key_d = ParameterKey::new("ns.d");
    let body = assemble(schema, |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let reading = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
        let lin = laws.parameter::<Dimensionless>(key_a, Admissible::positive());
        let shift = laws.parameter::<Dimensionless>(key_d, Admissible::positive());
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        let closure = laws.kernel(|mut k| {
            let x = k.algebraic(&reading);
            let a = k.parameter(&lin);
            let d = k.parameter(&shift);
            let x2 = k.scale(x, x);
            let x3 = k.scale(x2, x);
            let ax = k.scale(a, x);
            let diff = k.subtract(x3, ax);
            let residual = k.add(diff, d);
            k.finish(residual, laws.every_mode(), reflex)
        });
        laws.residual(&reading, closure);
        body.add(laws.finish());
        body.compile()
    })
    .expect("compiled");
    let mut packet = ParameterPacket::new();
    packet.within(admission_tolerance());
    for (key, value) in [(key_a, 2.0), (key_d, 2.0)] {
        packet
            .synthetic(key, Binding::Body, measure::<Dimensionless>(value), NOTE)
            .expect("once");
    }
    let reading = RowKind::Algebraic(
        LawName {
            owner: "NS",
            local: "reading",
        }
        .into(),
    );
    packet
        .start(reading, measure::<Dimensionless>(1.6), NOTE)
        .expect("once");
    let lens = body.lens(Vec::new(), count(SECOND)).expect("a lens");
    let core = reference(SECOND);
    let admitted = admit_solved(&body, packet, empty_port(), &core, &lens, &store);
    assert!(
        admitted.is_ok(),
        "expected admission to succeed as at base, got {:?}",
        admitted.err()
    );
}
