use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_observe::*;
use ng_record::*;
use ng_validate::*;

mod dense;

const SECOND: u64 = 1_000_000_000;
const PERIOD_NS: u64 = SECOND;
const PULSE_NS: u64 = SECOND / 4;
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
const CHANNEL_FLOW: f64 = 3.0;
const NEAR_THREE: f64 = 1e-9 + 3e-12;
const OF_THE_RATIO: (ParameterKey, Binding) = (RATIO, Binding::Body);
const SWING: &str = "swing";
const RISE: [&str; 2] = ["rise in", "rise out"];
const FALL: [&str; 2] = ["fall in", "fall out"];

fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}
fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn count(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).expect("nz")
}
fn hi(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn name(local: &'static str) -> LawName {
    LawName { owner: "CV", local }
}
fn ns_alg(local: &'static str) -> RowKind {
    RowKind::Algebraic(LawName { owner: "NS", local }.into())
}
fn ns_mem(local: &'static str) -> RowKind {
    RowKind::Memory(LawName { owner: "NS", local }.into())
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
fn lumen(site: SiteId) -> RowKind {
    RowKind::Amount {
        site,
        space: Space::Lumen,
        species: Species::Water,
    }
}
fn reference(ns: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(ns)
}
fn cycle(intervals: u32) -> Cycle {
    Cycle::new(count(PERIOD_NS), NonZeroU32::new(intervals).unwrap()).unwrap()
}
fn seconds(ns: u64) -> f64 {
    ns as f64 / SECOND as f64
}
fn steady_k() -> f64 {
    let v = DELIVERED / seconds(PERIOD_NS);
    let rise = DELIVERED * (1.0 - PULSE_NS as f64 / PERIOD_NS as f64);
    v / (2.0 * MEAN_A - TOTAL - rise / 2.0)
}
fn fitted_elastance() -> f64 {
    steady_k() / CONDUCTANCE
}
fn radau(z: f64) -> f64 {
    (1.0 + z / 3.0) / (1.0 - 2.0 * z / 3.0 + z * z / 6.0)
}
fn orbit_start(k: f64, intervals: u32, pulse: u32, per: impl Fn(f64) -> f64) -> f64 {
    let period = seconds(PERIOD_NS);
    let h = period / f64::from(intervals);
    let (v, tau) = (DELIVERED / period, h * f64::from(pulse));
    let (d1, d2) = ((DELIVERED / tau + v) / (2.0 * k), v / (2.0 * k));
    let r = per(-2.0 * k * h);
    let pw = |steps: u32| (0..steps).fold(1.0, |p, _| p * r);
    let (e1, e2) = (pw(pulse), pw(intervals - pulse));
    (TOTAL + (d2 * (1.0 - e2) + d1 * e2 * (1.0 - e1)) / (1.0 - e1 * e2)) / 2.0
}
fn water(tag: &[u8], idx: u64, boundary: &'static str, from: u64, to: u64, amount: f64) -> BoundaryEvent {
    let mut id = tag.to_vec();
    id.extend_from_slice(&idx.to_be_bytes());
    let w = WaterDelivery {
        boundary,
        amount: measure(amount),
        ends: at(to),
    };
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(&id)),
        at(from),
        BoundaryInput::Water(w),
    )
}
fn deliveries(cycles: core::ops::Range<u64>) -> Vec<BoundaryEvent> {
    let mut evs = Vec::new();
    for idx in cycles {
        let f = idx * PERIOD_NS;
        evs.push(water(b"pulse", idx, PULSE, f, f + PULSE_NS, DELIVERED));
        evs.push(water(b"drain", idx, DRAIN, f, f + PERIOD_NS, DELIVERED));
    }
    evs
}
fn port(cycles: core::ops::Range<u64>) -> BoundaryPort {
    BoundaryPort::new(deliveries(cycles)).unwrap()
}
fn empty_port() -> BoundaryPort {
    BoundaryPort::new(Vec::new()).unwrap()
}
fn record(prov: &InitializationProvenance, nm: ValueName) -> ValueRecord {
    *prov.values().iter().find(|r| r.name == nm).unwrap()
}
fn syn_d(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(
        ParameterKey::new(k),
        Binding::Body,
        measure::<Dimensionless>(v),
        NOTE,
    )
    .unwrap();
}
fn syn_r(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(
        ParameterKey::new(k),
        Binding::Body,
        measure::<Rate<Dimensionless>>(v),
        NOTE,
    )
    .unwrap();
}
fn snap_a<U: Dimension>(id: AnchorId, row: RowKind, stat: AnchorStatistic, v: f64) -> Synthetic<U> {
    Synthetic::new(id, Snapshot::new(row, GAUGE, stat, measure::<U>(v)), NOTE)
}
fn inc_row(row: AdmissionRow) -> Option<InitializationFailure> {
    Some(InitializationFailure::Inconsistent { row })
}
fn fit_unread(key: ParameterKey, binding: Binding) -> Option<AdmissionError> {
    Some(AdmissionError::FitUnread { key, binding })
}
fn param_nm(key: ParameterKey, binding: Binding) -> ValueName {
    ValueName::Parameter { key, binding }
}
fn init_at<'a>(
    body: &'a CompiledBody,
    p: ParameterPacket<SyntheticFixture>,
    bp: BoundaryPort,
    lens: Option<&'a ObservationLens>,
) -> InitializationSystem<'a> {
    let req = InitializationRequest::at(at(0));
    let req = if let Some(l) = lens { req.reading(l) } else { req };
    body.initialization(body.bind(p).unwrap(), bp, req).unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Plain,
    Slow,
    Extra,
    Hazard,
    HazardReads,
    PinnedRead,
    PinnedRelax,
    Divided,
    Forced,
    PeriodRead,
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
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>(PULSE, BoundaryDirection::IntoBody, a.id(), Space::Lumen)?;
    sc.boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, b.id(), Space::Lumen)?;
    sc.partial_volume(Measure::new(1.0)?)?;
    let body = assemble(sc, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let e = laws.end_parameter::<Elastance>(E, Admissible::positive());
        let g = laws.edge_parameter::<_, Conductance<Water>>(G, Admissible::nonnegative());
        let class = match variant {
            Variant::Slow | Variant::Instant => RateClass::new(RateBand::Minutes, 60 * SECOND)?,
            _ => RateClass::new(RateBand::Wave, 3_600_000_000_000)?,
        };
        let wobble = matches!(variant, Variant::Forced | Variant::PeriodRead)
            .then(|| laws.forcing("wobble", KNOTS, WOBBLE));
        let flow = laws.edge_kernel(|mut k| {
            let (ua, da) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
            let (up_v, dn_v) = (k.volume(ua), k.volume(da));
            let (ue, de, gv) = (
                k.upstream_parameter(&e),
                k.downstream_parameter(&e),
                k.edge_parameter(&g),
            );
            let (up_m, dn_m) = (k.multiply(ue, up_v), k.multiply(de, dn_v));
            let (up_p, dn_p) = (
                k.as_dimension::<_, Pressure>(up_m),
                k.as_dimension::<_, Pressure>(dn_m),
            );
            let hd = k.subtract(up_p, dn_p);
            let fl = k.conductance_flow(gv, hd);
            if let Some(w) = &wobble {
                let fw = k.forcing(w);
                let v = k.scale(fl, fw);
                return k.finish(v, laws.every_mode(), class);
            }
            if variant == Variant::Divided {
                let (ra, ba) = (k.at_edge(&route.from_amount()), k.at_edge(&route.to_amount()));
                let (rv, bv) = (k.volume(ra), k.volume(ba));
                let q = k.divide(rv, bv);
                let sh = k.as_dimension::<_, Dimensionless>(q);
                let v = k.scale(fl, sh);
                return k.finish(v, laws.every_mode(), class);
            }
            k.finish(fl, laws.every_mode(), class)
        });
        laws.transfer_along(&route, flow);
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        match variant {
            Variant::Extra => {
                let tn = laws.parameter::<Dimensionless>(TONE, Admissible::finite());
                let rt = laws.parameter::<Dimensionless>(RATIO, Admissible::finite());
                let db = laws.parameter::<Dimensionless>(DOUBLED, Admissible::finite());
                let sp = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
                let st = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let (t1, r1, d1, cur, spd) = (
                        k.parameter(&tn),
                        k.parameter(&rt),
                        k.parameter(&db),
                        k.state(&st),
                        k.parameter(&sp),
                    );
                    let s1 = k.add(t1, r1);
                    let tg = k.add(s1, d1);
                    let v = k.relax(tg, cur, spd);
                    k.finish(v, laws.every_mode(), beat)
                });
                laws.memory_rate(&st, r);
            }
            Variant::Hazard | Variant::HazardReads => {
                let pc = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::nonnegative());
                let dice = laws.stream("beat");
                let hz = laws.state::<Dimensionless>("hazard", Admissible::nonnegative());
                let [sinus, ectopic] = laws.modes("rhythm", ["sinus", "ectopic"]);
                let reads = (variant == Variant::HazardReads).then(|| {
                    let st_p = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                    let st_s = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                    let rl = laws.kernel(|mut k| {
                        let (tg, cur, spd) = (k.parameter(&st_p), k.state(&st_s), k.parameter(&pc));
                        let v = k.relax(tg, cur, spd);
                        k.finish(v, laws.every_mode(), beat)
                    });
                    laws.memory_rate(&st_s, rl);
                    st_s
                });
                let r = laws.kernel(|mut k| {
                    let base = k.parameter(&pc);
                    let v = if let Some(s) = &reads {
                        let sh = k.state(s);
                        k.scale(base, sh)
                    } else {
                        base
                    };
                    k.finish(v, laws.every_mode(), beat)
                });
                laws.memory_rate(&hz, r);
                laws.hazard(HazardGuard::new(&hz, &dice, sinus.to(&ectopic)?));
            }
            Variant::PinnedRead => {
                let st_p = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                let rd = laws.algebraic::<Dimensionless>("read", Admissible::finite());
                let cl = laws.kernel(|mut k| {
                    let (x, p) = (k.algebraic(&rd), k.parameter(&st_p));
                    let v = k.subtract(x, p);
                    k.finish(v, laws.every_mode(), beat)
                });
                laws.residual(&rd, cl);
            }
            Variant::PinnedRelax => {
                let st_p = laws.parameter::<Dimensionless>(SET, Admissible::positive());
                let sp = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
                let st_s = laws.state::<Dimensionless>(SETTLED, Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let (tg, cur, spd) = (k.parameter(&st_p), k.state(&st_s), k.parameter(&sp));
                    let v = k.relax(tg, cur, spd);
                    k.finish(v, laws.every_mode(), beat)
                });
                laws.memory_rate(&st_s, r);
            }
            _ => {}
        }
        body.add(laws.finish());
        let (mut bd, bports) = body.boundary()?.parts();
        for boundary in [PULSE, DRAIN] {
            let BoundaryRoute { route: pair, drive } = bports.route::<Water>(boundary)?;
            let r = bd.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, bd.every_mode(), class)
            });
            bd.transfer(Transfer::new(&pair, r));
            if variant == Variant::PeriodRead && boundary == PULSE {
                let per = bd.parameter::<Time>(KNOTS, Admissible::positive());
                let tm = bd.algebraic::<Product<Rate<Water>, Time>>(READING, Admissible::finite());
                let cl = bd.kernel(|mut k| {
                    let (x, d, p) = (k.algebraic(&tm), k.read(&drive), k.parameter(&per));
                    let pr = k.multiply(d, p);
                    let v = k.subtract(x, pr);
                    k.finish(v, bd.every_mode(), class)
                });
                bd.residual(&tm, cl);
            }
            if variant == Variant::Instant && boundary == PULSE {
                let gn = bd.parameter::<Dimensionless>(SET, Admissible::positive());
                let rd = bd.algebraic::<Rate<Water>>(READING, Admissible::finite());
                let cl = bd.kernel(|mut k| {
                    let (x, d, g) = (k.algebraic(&rd), k.read(&drive), k.parameter(&gn));
                    let sc = k.scale(d, g);
                    let v = k.subtract(x, sc);
                    k.finish(v, bd.every_mode(), class)
                });
                bd.residual(&rd, cl);
                let ec = bd.algebraic::<Rate<Water>>(ECHO, Admissible::finite());
                let cp = bd.kernel(|mut k| {
                    let (x, r) = (k.algebraic(&ec), k.algebraic(&rd));
                    let v = k.subtract(x, r);
                    k.finish(v, bd.every_mode(), class)
                });
                bd.residual(&ec, cp);
            }
        }
        body.add(bd.finish());
        body.compile()
    })?;
    Ok(Body {
        body,
        a: a.id(),
        b: b.id(),
    })
}

fn gauges(body: &Body, method: &'static str, samples: u64) -> ObservationLens {
    let ch = [body.a, body.b].map(|s| ChannelSpec::new(method, lumen(s)).averaged(count(samples)));
    body.body.lens(ch.into(), count(PERIOD_NS / samples)).unwrap()
}

struct PulsatileCase {
    declared: Body,
    lens: ObservationLens,
    intervals: u32,
    cycles: u64,
}
impl PulsatileCase {
    fn new(variant: Variant) -> Self {
        let dec = declared(variant).unwrap();
        let lens = gauges(&dec, GAUGE, u64::from(INTERVALS));
        Self {
            declared: dec,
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
        self.body()
            .rows()
            .iter()
            .find(|r| r.kind() == self.a())
            .unwrap()
            .id()
    }
    fn row_b(&self) -> RowId {
        self.body()
            .rows()
            .iter()
            .find(|r| r.kind() == self.b())
            .unwrap()
            .id()
    }
    fn mean_anchor(&self, id: AnchorId, row: RowKind, val: f64) -> Synthetic<Water> {
        Synthetic::new(
            id,
            Snapshot::new(row, GAUGE, AnchorStatistic::CycleMean, measure::<Water>(val)),
            NOTE,
        )
    }
    fn pkt_base(
        &self,
        cyc: Option<u32>,
        tol: bool,
        g: f64,
        e: Option<f64>,
        sa: f64,
        sb: f64,
    ) -> ParameterPacket<SyntheticFixture> {
        let mut p = cyc.map_or_else(ParameterPacket::new, |n| ParameterPacket::periodic(cycle(n)));
        if tol {
            p.within(admission_tolerance());
        }
        p.synthetic(G, NETWORK, measure::<Conductance<Water>>(g), NOTE)
            .unwrap();
        if let Some(ev) = e {
            p.synthetic(E, NETWORK, measure::<Elastance>(ev), NOTE).unwrap();
        }
        p.start(self.a(), measure::<Water>(sa), NOTE).unwrap();
        p.start(self.b(), measure::<Water>(sb), NOTE).unwrap();
        p
    }
    fn packet_without_fit(&self) -> ParameterPacket<SyntheticFixture> {
        self.pkt_base(Some(self.intervals), true, CONDUCTANCE, None, START[0], START[1])
    }
    fn packet(&self) -> ParameterPacket<SyntheticFixture> {
        let mut p = self.packet_without_fit();
        p.anchor(self.mean_anchor(MEAN, self.a(), MEAN_A)).unwrap();
        p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
            .unwrap();
        p
    }
    fn system(&self, packet: ParameterPacket<SyntheticFixture>) -> InitializationSystem<'_> {
        self.body()
            .initialization(
                self.body().bind(packet).unwrap(),
                port(0..1),
                InitializationRequest::at(at(0)).reading(&self.lens),
            )
            .unwrap()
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
        .unwrap()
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
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        Ok(admit_solved(
            self.body(),
            self.packet(),
            BoundaryPort::new(deliveries(0..self.cycles))?,
            c,
            &self.lens,
            s,
        )?
        .session)
    }
    fn admit_withheld<'m>(
        &'m self,
        c: &'m dyn CoupledSolver,
        s: &'m dyn HistoryStore,
    ) -> Result<Session<'m, Running>, InitializationFailure> {
        Ok(admit_solved(
            self.body(),
            self.packet(),
            BoundaryPort::new(deliveries(0..1))?,
            c,
            &self.lens,
            s,
        )?
        .session)
    }
}

fn step_one(s: Session<'_, Running>) -> Session<'_, Running> {
    let mut att = s.step();
    loop {
        att = match att {
            Step::Accepted(nx, _) => return nx,
            Step::Refused(nx) => nx.retry(),
            Step::Faulted(st) => panic!("{:?}", st.fault()),
        };
    }
}

fn cycle_means<'m>(
    mut s: Session<'m, Running>,
    lens: &ObservationLens,
    cycles: u64,
) -> (Vec<f64>, Session<'m, Running>) {
    let mut obs = Observer::new(lens, ObservationSeed::new([5, 6, 7, 8]));
    obs.advance(&s.observation(lens).unwrap()).unwrap();
    let mut means = Vec::new();
    while s.record().accepted().time() < at(cycles * PERIOD_NS) {
        s = step_one(s);
        for seen in obs.advance(&s.observation(lens).unwrap()).unwrap() {
            if let (0, ObservedValue::Present(v)) = (seen.channel(), seen.value()) {
                means.push(hi(v));
            }
        }
    }
    (means, s)
}

fn steady_packet_missing(
    case: &PulsatileCase,
    by: f64,
) -> (ParameterPacket<SyntheticFixture>, BoundaryPort, f64) {
    let el = 2.0;
    let diff = DELIVERED / (CONDUCTANCE * el);
    let (a, b) = ((TOTAL + diff) / 2.0, (TOTAL - diff) / 2.0);
    let mut p = case.pkt_base(Some(4), true, CONDUCTANCE, None, a, b);
    p.anchor(case.mean_anchor(MEAN, case.a(), a + by)).unwrap();
    p.calibrated(E, NETWORK, measure::<Elastance>(el), MEAN).unwrap();
    let evs = vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
    ];
    (p, BoundaryPort::new(evs).unwrap(), a)
}

fn steady_packet(case: &PulsatileCase) -> (ParameterPacket<SyntheticFixture>, BoundaryPort, f64) {
    steady_packet_missing(case, 0.0)
}

fn steady_system<'m>(
    case: &'m PulsatileCase,
    pkt: ParameterPacket<SyntheticFixture>,
    bp: BoundaryPort,
) -> InitializationSystem<'m> {
    let lens = gauges(&case.declared, GAUGE, 4);
    case.body()
        .initialization(
            case.body().bind(pkt).unwrap(),
            bp,
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .unwrap()
}

#[test]
fn a_radau_cycle_closes_on_the_continuous_orbit_at_third_order() {
    let store = MemoryStore::default();
    let core = reference(REFERENCE_NS);
    let exact = orbit_start(steady_k(), 4, 1, exp);
    let dists: Vec<f64> = [8, 16, 32, 64]
        .into_iter()
        .map(|iv| {
            let c = PulsatileCase::plain().with_intervals(iv);
            (hi(c
                .admitted(&core, &store)
                .session
                .record()
                .accepted()
                .value(c.row_a()))
                - exact)
                .abs()
        })
        .collect();
    assert!(dists[0] > 1e-5 && dists[3] < 1e-6);
    for p in dists.windows(2) {
        assert!((7.5..8.5).contains(&(p[0] / p[1])));
    }
}

#[test]
fn a_stiff_row_driven_inside_the_beat_is_admitted_on_odd_and_even_rings() {
    let store = MemoryStore::default();
    let (el, cond) = (2.0, 5_000.0);
    for iv in [2_u32, 4, 5, 8, 25] {
        let case = PulsatileCase::plain().with_intervals(iv);
        let st = PERIOD_NS / u64::from(iv);
        let pkt = case.pkt_base(Some(iv), true, cond, Some(el), START[0], START[1]);
        let bp = BoundaryPort::new(vec![
            water(b"first interval", 0, PULSE, 0, st, DELIVERED),
            water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
        ])
        .unwrap();
        let cr = reference(st);
        let s = admit_solved(case.body(), pkt, bp, &cr, &case.lens, &store)
            .unwrap()
            .session;
        assert!(
            (hi(s.record().accepted().value(case.row_a())) - orbit_start(el * cond, iv, 1, radau)).abs()
                < 1e-11
        );
    }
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

#[test]
fn a_judged_start_under_another_history_is_that_historys_admission_of_it() {
    let case = PulsatileCase::plain();
    let other = MethodHistory::new(Digest::of_canonical(b"another schema"), at(0), vec![3]);
    let adm = |h: MethodHistory| {
        let (pkt, bp, _) = steady_packet(&case);
        let sys = steady_system(&case, pkt, bp);
        let ws = sys.workspace();
        sys.admit(ws, h).unwrap()
    };
    let first = adm(case.history());
    let reused = first.with_history(other.clone());
    let fresh = adm(other);
    assert_ne!(reused.packet_hash(), first.packet_hash());
    assert_eq!(
        (reused.packet_hash(), reused.model_hash(), reused.provenance()),
        (fresh.packet_hash(), fresh.model_hash(), fresh.provenance())
    );
    assert_eq!(reused.into_parts().canonical(), fresh.into_parts().canonical());
    let again = first.with_history(case.history());
    assert_eq!(
        (again.packet_hash(), again.into_parts().canonical()),
        (first.packet_hash(), first.into_parts().canonical())
    );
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

fn routed<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    nm: &'static str,
) -> Result<(), AdmissionError> {
    let cls = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
    let BoundaryRoute { route, drive } = ports.route::<Q>(nm)?;
    let r = laws.kernel(|mut k| {
        let v = k.read(&drive);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, r));
    Ok(())
}

#[test]
fn a_cycle_whose_ions_each_hold_and_carry_charge_past_its_closure_is_refused_with_charge() {
    let mut map = AnatomyBuilder::new();
    let gut = map.site::<VesselSegment>("gut", origin()).id();
    let mut sc = Schema::new(map.finish().unwrap()).unwrap();
    sc.pool::<Sodium>(gut, Space::Lumen).unwrap();
    sc.pool::<Chloride>(gut, Space::Lumen).unwrap();
    sc.boundary::<Water>("water in", BoundaryDirection::IntoBody, gut, Space::Lumen)
        .unwrap();
    sc.boundary::<Sodium>("sodium in", BoundaryDirection::IntoBody, gut, Space::Lumen)
        .unwrap();
    sc.boundary::<Sodium>("sodium out", BoundaryDirection::OutOfBody, gut, Space::Lumen)
        .unwrap();
    sc.boundary::<Chloride>("chloride in", BoundaryDirection::IntoBody, gut, Space::Lumen)
        .unwrap();
    sc.boundary::<Chloride>("chloride out", BoundaryDirection::OutOfBody, gut, Space::Lumen)
        .unwrap();
    let body = assemble(sc, |mut b| {
        let (mut bd, ports) = b.boundary()?.parts();
        routed::<Water>(&mut bd, &ports, "water in")?;
        routed::<Sodium>(&mut bd, &ports, "sodium in")?;
        routed::<Sodium>(&mut bd, &ports, "sodium out")?;
        routed::<Chloride>(&mut bd, &ports, "chloride in")?;
        routed::<Chloride>(&mut bd, &ports, "chloride out")?;
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let lum = |species| RowKind::Amount {
        site: gut,
        space: Space::Lumen,
        species,
    };
    fn ov<Q>(boundary: &'static str, amt: f64) -> Delivered<Q> {
        Delivered {
            boundary,
            amount: measure(amt),
            ends: at(PERIOD_NS),
        }
    }
    let short_by = |a: f64| {
        let mut p = ParameterPacket::periodic(cycle(4));
        p.within(admission_tolerance());
        p.start(lum(Species::Water), measure::<Water>(1_000.0), NOTE)
            .unwrap();
        p.start(lum(Species::Sodium), measure::<Sodium>(100.0), NOTE)
            .unwrap();
        p.start(lum(Species::Chloride), measure::<Chloride>(100.0), NOTE)
            .unwrap();
        let inputs = [
            BoundaryInput::Sodium(ov("sodium in", 1.0)),
            BoundaryInput::Sodium(ov("sodium out", 1.0 - a)),
            BoundaryInput::Chloride(ov("chloride in", 1.0)),
            BoundaryInput::Chloride(ov("chloride out", 1.0 + a)),
        ];
        let evs = inputs
            .into_iter()
            .enumerate()
            .map(|(i, inp)| {
                BoundaryEvent::new(InputId::new(Digest::of_canonical(&i.to_be_bytes())), at(0), inp)
            })
            .collect();
        let lens = body.lens(Vec::new(), count(SECOND)).unwrap();
        let (sys, solved) = solve_fixture(&body, p, BoundaryPort::new(evs).unwrap(), &lens, at(0)).unwrap();
        sys.admit(
            solved,
            MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new()),
        )
        .err()
    };
    let q = body
        .conserved_basis()
        .ids()
        .find(|q| q.book() == Book::Charge)
        .unwrap();
    assert_eq!(
        short_by(1e-10),
        Some(InitializationFailure::NetBoundaryFlow { quantity: q })
    );
    assert_eq!(short_by(1e-12), None);
}

#[test]
fn the_lifted_ring_is_the_dense_solve_of_the_differenced_rows() {
    let case = PulsatileCase::new(Variant::Hazard);
    for iv in [1, 2, 7] {
        let ch = [case.a(), case.b()].map(|r| ChannelSpec::new(GAUGE, r).averaged(count(u64::from(iv))));
        let lens = case.body().lens(ch.into(), count(100_000_000)).unwrap();
        let p_ns = 100_000_000 * u64::from(iv);
        let mut p = ParameterPacket::periodic(Cycle::new(count(p_ns), NonZeroU32::new(iv).unwrap()).unwrap());
        p.within(admission_tolerance());
        p.synthetic(G, NETWORK, measure::<Conductance<Water>>(CONDUCTANCE), NOTE)
            .unwrap();
        p.start(case.a(), measure::<Water>(START[0]), NOTE).unwrap();
        p.start(case.b(), measure::<Water>(START[1]), NOTE).unwrap();
        p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(4.0), NOTE)
            .unwrap();
        p.start(
            RowKind::Memory(name("hazard").into()),
            measure::<Dimensionless>(0.25),
            NOTE,
        )
        .unwrap();
        p.start_mode(name("rhythm"), "sinus", NOTE).unwrap();
        p.anchor(case.mean_anchor(MEAN, case.a(), MEAN_A)).unwrap();
        p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
            .unwrap();
        let bp = BoundaryPort::new(vec![
            water(b"first interval", 0, PULSE, 0, 100_000_000, DELIVERED),
            water(b"even out", 0, DRAIN, 0, p_ns, DELIVERED),
        ])
        .unwrap();
        let sys = case
            .body()
            .initialization(
                case.body().bind(p).unwrap(),
                bp,
                InitializationRequest::at(at(0)).reading(&lens),
            )
            .unwrap();
        let mut ws = sys.workspace();
        for (sl, u) in ws.unknowns_mut().iter_mut().enumerate() {
            *u *= 1.0 + 1e-3 * ((sl * 7 % 11) as f64 - 5.0) / 5.0;
        }
        dense::cross_check(&sys, &mut ws, &format!("{iv} intervals"));
    }
}

#[test]
fn an_interior_stage_no_other_row_reads_is_judged_on_its_own_row() {
    let case = PulsatileCase::new(Variant::Hazard);
    let hz_kind = RowKind::Memory(name("hazard").into());
    let hz_id = case
        .body()
        .rows()
        .iter()
        .find(|r| r.kind() == hz_kind)
        .unwrap()
        .id();
    let adm = |chg: f64| {
        let (mut p, bp, _) = steady_packet(&case);
        p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(4.0), NOTE)
            .unwrap();
        p.start(hz_kind, measure::<Dimensionless>(0.25), NOTE).unwrap();
        p.start_mode(name("rhythm"), "sinus", NOTE).unwrap();
        let sys = steady_system(&case, p, bp);
        let mut ws = sys.workspace();
        let sl = ws.interior(1).start + hz_id.index();
        ws.unknowns_mut()[sl] += chg;
        sys.admit(ws, case.history()).err()
    };
    assert_eq!(adm(0.0), None);
    assert_eq!(
        adm(1e-3),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(hz_id)
        })
    );
}

fn drain_vessels_schema(
    vessels: &[(&'static str, Option<&'static str>)],
    connect_last_two: bool,
) -> (Schema, Vec<SiteId>) {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let mut ids = Vec::new();
    for &(v_nm, _) in vessels {
        let s = map.site::<VesselSegment>(v_nm, origin());
        map.contain(root.id(), s.id());
        ids.push(s.id());
    }
    if connect_last_two && ids.len() >= 2 {
        let n = ids.len();
        map.connect(Network::Vascular, ids[n - 2], ids[n - 1]);
    }
    let mut sc = Schema::new(map.finish().unwrap()).unwrap();
    for (&(_, bd_nm), &id) in vessels.iter().zip(&ids) {
        if let Some(bn) = bd_nm {
            sc.boundary::<Water>(bn, BoundaryDirection::OutOfBody, id, Space::Lumen)
                .unwrap();
        }
    }
    (sc, ids)
}

#[test]
fn a_free_direction_on_the_ring_names_the_unknown_and_stage_not_the_recheck_row() {
    let store = MemoryStore::default();
    let (sc, ids) = drain_vessels_schema(&[("alpha", Some(DRAIN)), ("stomach", None), ("gut", None)], true);
    let body = assemble(sc, |mut b| {
        let cls = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut cv, cports) = b.cardiovascular()?.parts();
        let rt = cports.circulation(&mut cv);
        let tr =
            cv.edge_parameter::<_, Rate<Water>>(ParameterKey::new("cv.transit"), Admissible::nonnegative());
        let fl = cv.edge_kernel(|mut k| {
            let v = k.edge_parameter(&tr);
            k.finish(v, cv.every_mode(), cls)
        });
        cv.transfer_along(&rt, fl);
        b.add(cv.finish());
        let (mut bd, bports) = b.boundary()?.parts();
        let dr = bports.route::<Water>(DRAIN)?.route;
        let sp = bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::positive());
        let tg = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::positive());
        let dfl = bd.kernel(|mut k| {
            let (amt, t, s) = (k.read(&dr.amount::<Water>()), k.parameter(&tg), k.parameter(&sp));
            let v = k.relax(amt, t, s);
            k.finish(v, bd.every_mode(), cls)
        });
        bd.transfer(Transfer::new(&dr, dfl));
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let row_of = |s: SiteId| body.rows().iter().find(|r| r.kind() == lumen(s)).unwrap().id();
    let (reg_r, st_r, gut_r) = (row_of(ids[0]), row_of(ids[1]), row_of(ids[2]));
    assert_eq!(reg_r, body.rows()[0].id());
    let mk_pkt = || {
        let mut p = ParameterPacket::periodic(cycle(4));
        p.within(admission_tolerance());
        p.synthetic(
            ParameterKey::new("cv.transit"),
            NETWORK,
            measure::<Rate<Water>>(0.0),
            NOTE,
        )
        .unwrap();
        syn_r(&mut p, "bd.speed", 1e-3);
        p.synthetic(
            ParameterKey::new("bd.target"),
            Binding::Body,
            measure::<Water>(10.0),
            NOTE,
        )
        .unwrap();
        p.start(lumen(ids[0]), measure::<Water>(1.0), NOTE).unwrap();
        p.start(lumen(ids[1]), measure::<Water>(50.0), NOTE).unwrap();
        p.start(lumen(ids[2]), measure::<Water>(50.0), NOTE).unwrap();
        p
    };
    let lens = body.lens(Vec::new(), count(SECOND)).unwrap();
    let sys = body
        .initialization(
            body.bind(mk_pkt()).unwrap(),
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .unwrap();
    let ws = sys.workspace();
    let sl = sys
        .solve(&ws, &sys.linearize(&ws).unwrap(), &sys.evaluate(&ws).unwrap())
        .err()
        .unwrap();
    let n_rows = body.rows().len();
    let (exp_r, exp_st) = (body.rows()[sl % n_rows].id(), sl / n_rows);
    assert!(exp_st >= 2 && (exp_r == st_r || exp_r == gut_r));
    assert_eq!(
        admit_solved(
            &body,
            mk_pkt(),
            empty_port(),
            &reference(REFERENCE_NS),
            &lens,
            &store
        )
        .err(),
        Some(InitializationFailure::NoRank {
            row: exp_r,
            stage: Some(exp_st)
        })
    );
}

#[test]
fn a_nonfinite_jacobian_on_an_unsolved_ring_names_undefined_not_fit_unread() {
    let (sc, ids) = drain_vessels_schema(&[("alpha", Some("drain_a")), ("beta", Some("drain_b"))], false);
    let body = assemble(sc, |mut b| {
        let cls = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, bports) = b.boundary()?.parts();
        let da = bports.route::<Water>("drain_a")?.route;
        let db = bports.route::<Water>("drain_b")?.route;
        let rk = bd.parameter::<Rate<Water>>(ParameterKey::new("bd.rate_k"), Admissible::positive());
        let rf = bd.parameter::<Water>(ParameterKey::new("bd.ref"), Admissible::positive());
        let sb = bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_b"), Admissible::positive());
        let tg = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::nonnegative());
        let fla = bd.kernel(|mut k| {
            let (amt, r, kv) = (k.read(&da.amount::<Water>()), k.parameter(&rf), k.parameter(&rk));
            let q = k.divide(amt, r);
            let d = k.as_dimension::<_, Dimensionless>(q);
            let lg = k.ln(d);
            let v = k.scale(kv, lg);
            k.finish(v, bd.every_mode(), cls)
        });
        let flb = bd.kernel(|mut k| {
            let (amt, t, s) = (k.read(&db.amount::<Water>()), k.parameter(&tg), k.parameter(&sb));
            let v = k.relax(amt, t, s);
            k.finish(v, bd.every_mode(), cls)
        });
        bd.transfer(Transfer::new(&da, fla));
        bd.transfer(Transfer::new(&db, flb));
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let mut p = ParameterPacket::periodic(cycle(1));
    p.within(admission_tolerance());
    p.synthetic(
        ParameterKey::new("bd.rate_k"),
        Binding::Body,
        measure::<Rate<Water>>(1.0),
        NOTE,
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("bd.ref"),
        Binding::Body,
        measure::<Water>(1.0),
        NOTE,
    )
    .unwrap();
    syn_r(&mut p, "bd.speed_b", 1e-3);
    p.start(lumen(ids[0]), measure::<Water>(1e-310), NOTE).unwrap();
    p.start(lumen(ids[1]), measure::<Water>(1.0), NOTE).unwrap();
    let aid = AnchorId::new("fixture.beta_mean");
    p.anchor(Synthetic::new(
        aid,
        Snapshot::new(
            lumen(ids[1]),
            GAUGE,
            AnchorStatistic::CycleMean,
            measure::<Water>(1.0),
        ),
        NOTE,
    ))
    .unwrap();
    p.calibrated(
        ParameterKey::new("bd.target"),
        Binding::Body,
        measure::<Water>(0.0),
        aid,
    )
    .unwrap();
    let lens = body
        .lens(vec![ChannelSpec::new(GAUGE, lumen(ids[1]))], count(SECOND))
        .unwrap();
    let sys = body
        .initialization(
            body.bind(p).unwrap(),
            empty_port(),
            InitializationRequest::at(at(0)).reading(&lens),
        )
        .unwrap();
    let ws = sys.workspace();
    assert!(sys.evaluate(&ws).is_ok());
    let exp = InitializationFailure::Undefined {
        law: LawName {
            owner: "Boundary",
            local: "drain_a",
        },
    };
    assert_eq!(sys.linearize(&ws).err(), Some(exp));
    assert_eq!(
        sys.admit(
            ws,
            MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new())
        )
        .err(),
        Some(exp)
    );
}

#[derive(Clone, Copy)]
enum NsClosure {
    Filter,
    KneeCubic,
    LogShift,
    SharpBump3,
    Logistic2,
    SimpleCubic,
}

fn ns_closure_body(kind: NsClosure) -> CompiledBody {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let sc = Schema::new(map.finish().unwrap()).unwrap();
    assemble(sc, |mut b| {
        let (mut laws, _) = b.nervous()?.parts();
        let reflex = RateClass::new(RateBand::Reflex, SECOND)?;
        match kind {
            NsClosure::Filter => {
                let fl = laws.state::<Dimensionless>("filter", Admissible::finite());
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let sp = laws.parameter::<Rate<Dimensionless>>(PACE, Admissible::positive());
                let gn = laws.parameter::<Dimensionless>(SET, Admissible::finite());
                let r = laws.kernel(|mut k| {
                    let (z, m, s) = (k.zero::<Dimensionless>(), k.state(&fl), k.parameter(&sp));
                    let v = k.relax(z, m, s);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.memory_rate(&fl, r);
                let cl = laws.kernel(|mut k| {
                    let (x, g, m) = (k.algebraic(&rd), k.parameter(&gn), k.state(&fl));
                    let gm = k.scale(g, m);
                    let v = k.subtract(x, gm);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsClosure::KneeCubic => {
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let ka = laws.parameter::<Dimensionless>(ParameterKey::new("ns.a"), Admissible::positive());
                let kd = laws.parameter::<Dimensionless>(ParameterKey::new("ns.d"), Admissible::positive());
                let kr = laws.parameter::<Dimensionless>(ParameterKey::new("ns.r"), Admissible::finite());
                let cl = laws.kernel(|mut k| {
                    let (x, r, av, dv) = (
                        k.algebraic(&rd),
                        k.parameter(&kr),
                        k.parameter(&ka),
                        k.parameter(&kd),
                    );
                    let u = k.subtract(x, r);
                    let u2 = k.scale(u, u);
                    let u3 = k.scale(u2, u);
                    let den = k.add(dv, u2);
                    let q = k.divide(u3, den);
                    let fr = k.as_dimension::<_, Dimensionless>(q);
                    let lin = k.scale(av, u);
                    let v = k.add(lin, fr);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsClosure::LogShift => {
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::positive());
                let kc = laws.parameter::<Dimensionless>(ParameterKey::new("ns.c"), Admissible::finite());
                let cl = laws.kernel(|mut k| {
                    let (x, c) = (k.algebraic(&rd), k.parameter(&kc));
                    let lx = k.ln(x);
                    let v = k.add(lx, c);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
            NsClosure::SharpBump3 => {
                let xs = laws.algebraic::<Dimensionless>("reading_x", Admissible::finite());
                let ys = laws.algebraic::<Dimensionless>("reading_y", Admissible::positive());
                let zs = laws.algebraic::<Dimensionless>("reading_z", Admissible::finite());
                let c1 = laws.parameter::<Dimensionless>(ParameterKey::new("ns.c1"), Admissible::positive());
                let kr = laws.parameter::<Dimensionless>(ParameterKey::new("ns.r"), Admissible::finite());
                let cln = laws.parameter::<Dimensionless>(ParameterKey::new("ns.cln"), Admissible::finite());
                let ucut =
                    laws.parameter::<Dimensionless>(ParameterKey::new("ns.ucut"), Admissible::positive());
                let kcut =
                    laws.parameter::<Dimensionless>(ParameterKey::new("ns.kcut"), Admissible::positive());
                let bz = laws.parameter::<Dimensionless>(ParameterKey::new("ns.bz"), Admissible::positive());
                let kz = laws.parameter::<Dimensionless>(ParameterKey::new("ns.kz"), Admissible::positive());
                let cz = laws.parameter::<Dimensionless>(ParameterKey::new("ns.cz"), Admissible::finite());
                let cx = laws.kernel(|mut k| {
                    let (x1, r1, x2, r2, x3, r3, c) = (
                        k.algebraic(&xs),
                        k.parameter(&kr),
                        k.algebraic(&xs),
                        k.parameter(&kr),
                        k.algebraic(&xs),
                        k.parameter(&kr),
                        k.parameter(&c1),
                    );
                    let (u1, u2, u3) = (k.subtract(x1, r1), k.subtract(x2, r2), k.subtract(x3, r3));
                    let sq = k.scale(u2, u3);
                    let qd = k.scale(c, sq);
                    let v = k.add(u1, qd);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&xs, cx);
                let cy = laws.kernel(|mut k| {
                    let (x, r, uc, kc_v, cl_v, y) = (
                        k.algebraic(&xs),
                        k.parameter(&kr),
                        k.parameter(&ucut),
                        k.parameter(&kcut),
                        k.parameter(&cln),
                        k.algebraic(&ys),
                    );
                    let u = k.subtract(x, r);
                    let gap = k.subtract(uc, u);
                    let arg = k.scale(kc_v, gap);
                    let w = k.logistic(arg);
                    let sh = k.scale(cl_v, w);
                    let ly = k.ln(y);
                    let v = k.add(ly, sh);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&ys, cy);
                let cz_k = laws.kernel(|mut k| {
                    let (z1, r, z2, cz_v, kz_v, bz_v) = (
                        k.algebraic(&zs),
                        k.parameter(&kr),
                        k.algebraic(&zs),
                        k.parameter(&cz),
                        k.parameter(&kz),
                        k.parameter(&bz),
                    );
                    let u = k.subtract(z1, r);
                    let d = k.subtract(z2, cz_v);
                    let arg = k.scale(kz_v, d);
                    let sig = k.logistic(arg);
                    let bmp = k.scale(bz_v, sig);
                    let v = k.add(u, bmp);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&zs, cz_k);
            }
            NsClosure::Logistic2 => {
                let xs = laws.algebraic::<Dimensionless>("reading_x", Admissible::finite());
                let ys = laws.algebraic::<Dimensionless>("reading_y", Admissible::finite());
                let kr = laws.parameter::<Dimensionless>(ParameterKey::new("ns.r"), Admissible::finite());
                let kb = laws.parameter::<Dimensionless>(ParameterKey::new("ns.b"), Admissible::positive());
                let kk = laws.parameter::<Dimensionless>(ParameterKey::new("ns.k"), Admissible::positive());
                let kc = laws.parameter::<Dimensionless>(ParameterKey::new("ns.c"), Admissible::finite());
                let cx = laws.kernel(|mut k| {
                    let (x, r) = (k.algebraic(&xs), k.parameter(&kr));
                    let v = k.subtract(x, r);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&xs, cx);
                let cy = laws.kernel(|mut k| {
                    let (y1, r, y2, c, kv, b) = (
                        k.algebraic(&ys),
                        k.parameter(&kr),
                        k.algebraic(&ys),
                        k.parameter(&kc),
                        k.parameter(&kk),
                        k.parameter(&kb),
                    );
                    let u = k.subtract(y1, r);
                    let d = k.subtract(y2, c);
                    let arg = k.scale(kv, d);
                    let sig = k.logistic(arg);
                    let bmp = k.scale(b, sig);
                    let v = k.add(u, bmp);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&ys, cy);
            }
            NsClosure::SimpleCubic => {
                let rd = laws.algebraic::<Dimensionless>("reading", Admissible::finite());
                let ka = laws.parameter::<Dimensionless>(ParameterKey::new("ns.a"), Admissible::positive());
                let kd = laws.parameter::<Dimensionless>(ParameterKey::new("ns.d"), Admissible::positive());
                let cl = laws.kernel(|mut k| {
                    let (x1, x2, x3, x4, a, d) = (
                        k.algebraic(&rd),
                        k.algebraic(&rd),
                        k.algebraic(&rd),
                        k.algebraic(&rd),
                        k.parameter(&ka),
                        k.parameter(&kd),
                    );
                    let sq = k.scale(x1, x2);
                    let cu = k.scale(sq, x3);
                    let ax = k.scale(a, x4);
                    let df = k.subtract(cu, ax);
                    let v = k.add(df, d);
                    k.finish(v, laws.every_mode(), reflex)
                });
                laws.residual(&rd, cl);
            }
        }
        b.add(laws.finish());
        b.compile()
    })
    .unwrap()
}

fn solve_ns_closure(
    kind: NsClosure,
    params: &[(&'static str, f64)],
    starts: &[(&'static str, f64)],
    scale_y: Option<f64>,
) -> f64 {
    let store = MemoryStore::default();
    let body = ns_closure_body(kind);
    let mut p = ParameterPacket::new();
    p.within(admission_tolerance());
    for &(k, v) in params {
        syn_d(&mut p, k, v);
    }
    for &(nm, v) in starts {
        p.start(ns_alg(nm), measure::<Dimensionless>(v), NOTE).unwrap();
    }
    if let Some(sy) = scale_y {
        p.row_scale(ns_alg("reading_y"), measure::<Dimensionless>(sy))
            .unwrap();
    }
    let lens = body.lens(Vec::new(), count(SECOND)).unwrap();
    let c1 = reference(SECOND);
    let solved = admit_solved(&body, p, empty_port(), &c1, &lens, &store).unwrap();
    hi(solved.session.record().accepted().value(body.rows()[0].id()))
}

#[test]
fn a_first_kept_move_below_stop_preserves_the_base_admitted_reading() {
    let v = solve_ns_closure(
        NsClosure::KneeCubic,
        &[("ns.a", 1e-8), ("ns.d", 1e-8), ("ns.r", 1.0)],
        &[("reading", 2.0)],
        None,
    );
    assert!((v - 1.0).abs() <= 1e-9);
}

#[test]
fn a_loop_kept_moves_carried_to_the_cap_is_made_again_so_the_logistic_body_admits() {
    let _ = solve_ns_closure(
        NsClosure::Logistic2,
        &[
            ("ns.r", 5001.0),
            ("ns.b", 10_000.0),
            ("ns.k", 10.0),
            ("ns.c", 1.0),
        ],
        &[("reading_x", 5001.0), ("reading_y", 4.5)],
        None,
    );
}

fn swinging_body() -> (CompiledBody, SiteId) {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin());
    let vessel = map.site::<VesselSegment>("vessel", origin());
    map.contain(root.id(), vessel.id());
    let mut sc = Schema::new(map.finish().unwrap()).unwrap();
    for [into, out] in [RISE, FALL] {
        sc.boundary::<Water>(into, BoundaryDirection::IntoBody, vessel.id(), Space::Lumen)
            .unwrap();
        sc.boundary::<Water>(out, BoundaryDirection::OutOfBody, vessel.id(), Space::Lumen)
            .unwrap();
    }
    let body = assemble(sc, |mut b| {
        let (mut bd, ports) = b.boundary()?.parts();
        let cls = RateClass::new(RateBand::Wave, SECOND)?;
        for nm in RISE.into_iter().chain(FALL) {
            let BoundaryRoute { route, drive } = ports.route::<Water>(nm)?;
            let r = bd.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, bd.every_mode(), cls)
            });
            bd.transfer(Transfer::new(&route, r));
        }
        let rise_d = ports.route::<Water>(RISE[0])?.drive;
        let fall_d = ports.route::<Water>(FALL[0])?.drive;
        let sw = bd.algebraic::<Rate<Water>>(SWING, Admissible::finite());
        let cl = bd.kernel(|mut k| {
            let (x, r, f) = (k.algebraic(&sw), k.read(&rise_d), k.read(&fall_d));
            let df = k.subtract(r, f);
            let v = k.subtract(x, df);
            k.finish(v, bd.every_mode(), cls)
        });
        bd.residual(&sw, cl);
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    (body, vessel.id())
}

#[test]
fn orbit_anchors_tolerance_scale_and_net_flow_laws() {
    let ms = MemoryStore::default();
    let case = PulsatileCase::plain();
    let cr = reference(REFERENCE_NS);
    let e_name = ValueName::Parameter {
        key: E,
        binding: NETWORK,
    };

    let Admitted { session, provenance } = case.admitted(&cr, &ms);
    assert!((hi(record(&provenance, e_name).value) - fitted_elastance()).abs() < 1e-13);
    let inst = hi(session.record().accepted().value(case.row_a()));
    assert!((inst - MEAN_A).abs() > 2.0);
    assert!((inst - orbit_start(steady_k(), INTERVALS, INTERVALS / 4, radau)).abs() < 1e-11);
    assert!((cycle_means(session, &case.lens, 1).0[0] - MEAN_A).abs() < 1e-2);

    for iv in [4, 8, 64, 256] {
        let c = PulsatileCase::plain().with_intervals(iv);
        assert!(
            (hi(record(&c.admitted(&cr, &ms).provenance, e_name).value) - fitted_elastance()).abs() < 1e-12
        );
    }

    let mut p_inst = case.pkt_base(
        Some(INTERVALS),
        true,
        CONDUCTANCE,
        Some(GUESS),
        START[0],
        START[1],
    );
    p_inst
        .anchor(Synthetic::new(
            MEAN,
            Snapshot::new(
                case.a(),
                GAUGE,
                AnchorStatistic::Instant,
                measure::<Water>(MEAN_A),
            ),
            NOTE,
        ))
        .unwrap();
    assert_eq!(
        case.body().bind(p_inst).err(),
        Some(AdmissionError::InstantOnPulsatile { anchor: MEAN })
    );

    let slow = PulsatileCase::new(Variant::Slow);
    let sl_lens = slow
        .body()
        .lens(vec![ChannelSpec::new(GAUGE, slow.a())], count(SECOND))
        .unwrap();
    let sl_pkt = |v| {
        let mut p = slow.pkt_base(None, false, CONDUCTANCE, Some(GUESS), START[0], START[1]);
        p.anchor(Synthetic::new(
            MEAN,
            Snapshot::new(slow.a(), GAUGE, AnchorStatistic::Instant, measure::<Water>(v)),
            NOTE,
        ))
        .unwrap();
        p
    };
    assert!(
        admit_solved(
            slow.body(),
            sl_pkt(START[0]),
            empty_port(),
            &reference(SECOND),
            &sl_lens,
            &ms
        )
        .is_ok()
    );
    assert_eq!(
        admit_solved(
            slow.body(),
            sl_pkt(START[0] + 1.0),
            empty_port(),
            &reference(SECOND),
            &sl_lens,
            &ms
        )
        .err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Anchor(MEAN)
        })
    );

    let mut p_noc = case.pkt_base(None, false, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    p_noc.anchor(case.mean_anchor(MEAN, case.a(), MEAN_A)).unwrap();
    assert_eq!(
        case.body().bind(p_noc).err(),
        Some(AdmissionError::NoCycle { anchor: MEAN })
    );

    let unread_err = Some(InitializationFailure::Admission(AdmissionError::AnchorUnread {
        anchor: MEAN,
    }));
    let grid64 = count(PERIOD_NS / u64::from(INTERVALS));
    let bad_lenses = [
        gauges(&case.declared, "another method", u64::from(INTERVALS)),
        case.body()
            .lens(
                vec![ChannelSpec::new(GAUGE, case.a()).averaged(count(32))],
                grid64,
            )
            .unwrap(),
        case.body()
            .lens(
                vec![ChannelSpec::new(GAUGE, case.a()).averaged(count(64))],
                count(PERIOD_NS / 128),
            )
            .unwrap(),
        case.body()
            .lens(
                vec![ChannelSpec::new(GAUGE, case.b()).averaged(count(64))],
                grid64,
            )
            .unwrap(),
        case.body()
            .lens(vec![ChannelSpec::new(GAUGE, case.a())], count(PERIOD_NS))
            .unwrap(),
        gauges(&case.declared, GAUGE, 32),
        gauges(&case.declared, GAUGE, 125),
        gauges(&case.declared, GAUGE, 128),
    ];
    for bad_lens in bad_lenses.iter().chain(core::iter::once(&slow.lens)) {
        assert_eq!(
            admit_solved(case.body(), case.packet(), port(0..1), &cr, bad_lens, &ms).err(),
            unread_err
        );
    }
    assert_eq!(
        case.body()
            .initialization(
                case.body().bind(case.packet()).unwrap(),
                port(0..1),
                InitializationRequest::at(at(0))
            )
            .err(),
        Some(AdmissionError::AnchorUnread { anchor: MEAN })
    );

    let wider = case
        .body()
        .lens(
            vec![
                ChannelSpec::new(GAUGE, case.a()).averaged(count(64)),
                ChannelSpec::new("a bare gauge", case.b()),
            ],
            grid64,
        )
        .unwrap();
    assert_eq!(
        case.admitted(&cr, &ms).session.record().seal(),
        admit_solved(case.body(), case.packet(), port(0..case.cycles), &cr, &wider, &ms)
            .unwrap()
            .session
            .record()
            .seal()
    );

    let (sp0, sb0, _) = steady_packet(&case);
    let ssys0 = steady_system(&case, sp0, sb0);
    let sws0 = ssys0.workspace();
    assert!(ssys0.admit(sws0, case.history()).is_ok());

    let sec = AnchorId::new("fixture.mean-b");
    let mut p_m2 = case.packet();
    p_m2.anchor(case.mean_anchor(sec, case.b(), 1.0)).unwrap();
    assert_eq!(
        admit_solved(case.body(), p_m2, port(0..1), &cr, &case.lens, &ms).err(),
        inc_row(AdmissionRow::Anchor(sec))
    );

    let qid = case.body().conserved_basis().combinations()[0].id();
    for chg in [0.5, -0.5] {
        let (p, bp, _) = steady_packet(&case);
        let sys = steady_system(&case, p, bp);
        let mut ws = sys.workspace();
        let st_end = ws.fitted_slots().start;
        for u in ws.unknowns_mut().iter_mut().take(st_end) {
            *u += chg;
        }
        assert_eq!(
            sys.admit(ws, case.history()).err(),
            inc_row(AdmissionRow::Total(qid))
        );
    }

    let mv_by = |sz: f64| {
        let mut p = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
        for r in [slow.a(), slow.b()] {
            p.row_scale(r, measure::<Water>(sz)).unwrap();
        }
        let sys = init_at(slow.body(), p, empty_port(), None);
        let mut ws = sys.workspace();
        ws.unknowns_mut()[0] += 2e-9;
        ws.unknowns_mut()[1] += 2e-9;
        sys.admit(ws, slow.history()).err()
    };
    assert_eq!(
        mv_by(1.0),
        inc_row(AdmissionRow::Body(slow.body().rows()[0].id()))
    );
    assert_eq!(mv_by(1_000.0), None);

    let mut p_rs = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    p_rs.row_scale(slow.a(), measure::<Water>(1.0)).unwrap();
    assert_eq!(
        p_rs.row_scale(slow.a(), measure::<Water>(2.0)).err(),
        Some(AdmissionError::RowScale { row: slow.a() })
    );
    let nowhere = ns_mem("no such row");
    let mut p_rs2 = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    p_rs2.row_scale(nowhere, measure::<Water>(1.0)).unwrap();
    assert_eq!(
        slow.body().bind(p_rs2).err(),
        Some(AdmissionError::RowScale { row: nowhere })
    );
    let mut p_rs3 = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    p_rs3.row_scale(slow.a(), measure::<Pressure>(1.0)).unwrap();
    assert_eq!(
        slow.body().bind(p_rs3).err(),
        Some(AdmissionError::RowScale { row: slow.a() })
    );
    for sz in [0.0, -1.0] {
        let mut p_rs4 = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
        p_rs4.row_scale(slow.a(), measure::<Water>(sz)).unwrap();
        assert_eq!(
            slow.body().bind(p_rs4).err(),
            Some(AdmissionError::RowScale { row: slow.a() })
        );
    }

    let empty_l = slow.body().lens(Vec::new(), count(SECOND)).unwrap();
    let p_tot = slow.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    let sys_tot = init_at(slow.body(), p_tot, empty_port(), Some(&empty_l));
    let mut ws_tot = sys_tot.workspace();
    ws_tot.unknowns_mut()[0] += 9e-10;
    ws_tot.unknowns_mut()[1] += 9e-10;
    let sqid = slow.body().conserved_basis().combinations()[0].id();
    assert_eq!(
        sys_tot.admit(ws_tot, slow.history()).err(),
        inc_row(AdmissionRow::Total(sqid))
    );

    for (pt, chg) in [(1, 1e-3), (2, -1e-3), (3, 1e-3)] {
        let (p, bp, _) = steady_packet(&case);
        let sys = steady_system(&case, p, bp);
        let mut ws = sys.workspace();
        let sl = ws.endpoint(pt).start;
        ws.unknowns_mut()[sl] += chg;
        assert_eq!(
            sys.admit(ws, case.history()).err(),
            inc_row(AdmissionRow::Body(case.row_a()))
        );
    }

    for (sh, exp) in [
        (
            1.0,
            Some(InitializationFailure::NetBoundaryFlow { quantity: qid }),
        ),
        (
            1e-8,
            Some(InitializationFailure::NetBoundaryFlow { quantity: qid }),
        ),
        (1e-10, None),
    ] {
        let bp = BoundaryPort::new(vec![
            water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED),
            water(b"short drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED - sh),
        ])
        .unwrap();
        assert_eq!(
            admit_solved(case.body(), case.packet(), bp, &cr, &case.lens, &ms).err(),
            exp
        );
    }

    const POOL: f64 = 1_099_511_627_776.0;
    let c4 = PulsatileCase::plain().with_intervals(4);
    let mut p_pl = c4.pkt_base(Some(4), false, 0.0, Some(1.0), POOL, POOL);
    p_pl.within(ErrorScales::uniform(measure(1e-9), measure(0.0)).unwrap());
    let sys_pl = init_at(c4.body(), p_pl, empty_port(), None);
    let mut ws_pl = sys_pl.workspace();
    let st_pl = ws_pl.fitted_slots().start;
    for st in ws_pl.unknowns_mut()[..st_pl].chunks_mut(2) {
        st[0] = POOL / 4.0 - 1.0 / 32_768.0;
        st[1] = 7.0 * POOL / 4.0;
    }
    let q4 = c4.body().conserved_basis().combinations()[0].id();
    assert_eq!(
        sys_pl.admit(ws_pl, c4.history()).err(),
        inc_row(AdmissionRow::Total(q4))
    );

    let fb = ns_closure_body(NsClosure::Filter);
    let fb_hist = || MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new());
    let mut p_ov = ParameterPacket::new();
    p_ov.within(ErrorScales::uniform(measure(1.0), measure(2.0)).unwrap());
    p_ov.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1e-100), NOTE)
        .unwrap();
    p_ov.synthetic(SET, Binding::Body, measure::<Dimensionless>(0.0), NOTE)
        .unwrap();
    p_ov.start(ns_mem("filter"), measure::<Dimensionless>(1.7e308), NOTE)
        .unwrap();
    p_ov.start(ns_alg("reading"), measure::<Dimensionless>(0.0), NOTE)
        .unwrap();
    let sys_ov = init_at(&fb, p_ov, empty_port(), None);
    let mut ws_ov = sys_ov.workspace();
    ws_ov.unknowns_mut()[0] = -1e308;
    assert_eq!(
        sys_ov.admit(ws_ov, fb_hist()).err(),
        inc_row(AdmissionRow::Body(fb.rows()[0].id()))
    );

    let net = 8e-9;
    let d_sp = (DELIVERED - net / 2.0) / (CONDUCTANCE * 2.0);
    let p_sp = case.pkt_base(
        Some(16),
        true,
        CONDUCTANCE,
        Some(2.0),
        (TOTAL + d_sp) / 2.0,
        (TOTAL - d_sp) / 2.0,
    );
    let bp_sp = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"short out", 0, DRAIN, 0, PERIOD_NS, DELIVERED - net),
    ])
    .unwrap();
    assert_eq!(
        admit_fixture(case.body(), p_sp, bp_sp, &cr, &ms).err(),
        Some(InitializationFailure::NetBoundaryFlow { quantity: qid })
    );

    let mut p_rep = ParameterPacket::periodic(cycle(4));
    p_rep.within(admission_tolerance());
    p_rep
        .synthetic(G, NETWORK, measure::<Conductance<Water>>(4.0), NOTE)
        .unwrap();
    p_rep
        .synthetic(E, Binding::Site(case.declared.a), measure::<Elastance>(1e9), NOTE)
        .unwrap();
    p_rep
        .synthetic(E, Binding::Site(case.declared.b), measure::<Elastance>(1.0), NOTE)
        .unwrap();
    p_rep.start(case.a(), measure::<Water>(1.0), NOTE).unwrap();
    p_rep.start(case.b(), measure::<Water>(1e9), NOTE).unwrap();
    let sys_rep = init_at(case.body(), p_rep, empty_port(), Some(&case.lens));
    let mut ws_rep = sys_rep.workspace();
    let last_pt = ws_rep.endpoint(3).start;
    ws_rep.unknowns_mut()[last_pt + 1] += 5e-4;
    assert_eq!(
        sys_rep.admit(ws_rep, case.history()).err(),
        inc_row(AdmissionRow::Body(case.row_a()))
    );

    let mut p_mch = case.pkt_base(Some(INTERVALS), true, CONDUCTANCE, None, 50.0, 50.0);
    p_mch.anchor(case.mean_anchor(MEAN, case.a(), MEAN_A)).unwrap();
    p_mch
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    assert!(admit_solved(case.body(), p_mch, port(0..1), &cr, &case.lens, &ms).is_ok());

    let (p_fo, bp_fo, _) = steady_packet(&case);
    let sys_fo = steady_system(&case, p_fo, bp_fo);
    let mut ws_fo = sys_fo.workspace();
    let n_fo = ws_fo.unknowns_mut().len();
    ws_fo.unknowns_mut()[n_fo - 1] = -1.0;
    assert_eq!(
        sys_fo.admit(ws_fo, case.history()).err(),
        Some(InitializationFailure::Admission(
            AdmissionError::ParameterOutsideSet {
                key: E,
                binding: NETWORK
            }
        ))
    );

    let forced = PulsatileCase::new(Variant::Forced);
    let (mut p_fc, bp_fc, a_fc) = steady_packet(&forced);
    p_fc.synthetic(KNOTS, Binding::Body, measure::<Time>(1.0), NOTE)
        .unwrap();
    p_fc.synthetic(WOBBLE, Binding::Body, measure::<Dimensionless>(0.5), NOTE)
        .unwrap();
    let sys_fc = steady_system(&forced, p_fc, bp_fc);
    let ws_fc = sys_fc.workspace();
    assert!(sys_fc.admit(ws_fc, forced.history()).is_ok());

    let (mut p_fu, _, _) = steady_packet(&forced);
    p_fu.anchor(forced.mean_anchor(sec, forced.b(), TOTAL - a_fc))
        .unwrap();
    p_fu.calibrated(KNOTS, Binding::Body, measure::<Time>(1.0), sec)
        .unwrap();
    p_fu.synthetic(WOBBLE, Binding::Body, measure::<Dimensionless>(0.5), NOTE)
        .unwrap();
    assert_eq!(forced.body().bind(p_fu).err(), fit_unread(KNOTS, Binding::Body));

    let mut p_su = slow.pkt_base(None, false, CONDUCTANCE, None, START[0], START[1]);
    p_su.anchor(snap_a::<Water>(
        MEAN,
        slow.a(),
        AnchorStatistic::Instant,
        START[0],
    ))
    .unwrap();
    p_su.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    assert_eq!(slow.body().bind(p_su).err(), fit_unread(E, NETWORK));

    let p_inb = case.pkt_base(Some(INTERVALS), true, CONDUCTANCE, Some(100.0), 2.0, 2.0);
    let bp_inb = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"early out", 0, DRAIN, 0, PULSE_NS, DELIVERED),
    ])
    .unwrap();
    assert_eq!(
        admit_solved(case.body(), p_inb, bp_inb, &cr, &case.lens, &ms).err(),
        inc_row(AdmissionRow::Body(case.row_b()))
    );

    let div_c = PulsatileCase::new(Variant::Divided);
    let (p_dv, bp_dv, _) = steady_packet(&div_c);
    let sys_dv = steady_system(&div_c, p_dv, bp_dv);
    let mut ws_dv = sys_dv.workspace();
    let sl_dv = ws_dv.endpoint(2).start + 1;
    ws_dv.unknowns_mut()[sl_dv] = 0.0;
    assert_eq!(
        sys_dv.admit(ws_dv, div_c.history()).err(),
        Some(InitializationFailure::Undefined {
            law: name("circulation")
        })
    );

    let mk_fp = |rd: f64, tol: bool| {
        let mut p = ParameterPacket::new();
        if tol {
            p.within(admission_tolerance());
        }
        p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(0.01), NOTE)
            .unwrap();
        p.synthetic(SET, Binding::Body, measure::<Dimensionless>(3.0), NOTE)
            .unwrap();
        p.start(ns_mem("filter"), measure::<Dimensionless>(1.0), NOTE)
            .unwrap();
        p.start(ns_alg("reading"), measure::<Dimensionless>(rd), NOTE)
            .unwrap();
        p
    };
    let fb_lens = fb.lens(Vec::new(), count(SECOND)).unwrap();
    let c1 = reference(SECOND);
    let adm_fb = admit_solved(&fb, mk_fp(4.0, false), empty_port(), &c1, &fb_lens, &ms).unwrap();
    assert_eq!(
        record(&adm_fb.provenance, ValueName::Start(ns_alg("reading"))).provenance,
        ValueProvenance::Solved
    );
    assert_eq!(
        record(&adm_fb.provenance, ValueName::Start(ns_mem("filter"))).provenance,
        ValueProvenance::Fixture
    );
    assert_eq!(
        hi(adm_fb.session.record().accepted().value(fb.rows()[1].id())),
        3.0
    );

    let fb_r1 = AdmissionRow::Body(fb.rows()[1].id());
    assert_eq!(
        admit_fixture(&fb, mk_fp(3.0 + 1.1 * NEAR_THREE, true), empty_port(), &c1, &ms).err(),
        inc_row(fb_r1)
    );
    let sys_n3 = init_at(
        &fb,
        mk_fp(3.0 + 0.9 * NEAR_THREE, true),
        empty_port(),
        Some(&fb_lens),
    );
    let ws_n3 = sys_n3.workspace();
    let orig_n3 = sys_n3.admit(ws_n3, fb_hist()).unwrap();
    assert_eq!(*orig_n3.provenance().tolerance(), admission_tolerance());
    let (worst_r, norm_v) = orig_n3.provenance().worst().unwrap();
    assert!(worst_r == fb_r1 && hi(norm_v) > 0.8 && hi(norm_v) <= 1.0);

    assert!(admit_fixture(&fb, mk_fp(3.0, false), empty_port(), &c1, &ms).is_ok());
    assert_eq!(
        admit_fixture(
            &fb,
            mk_fp(3.0 + 4.0 * f64::EPSILON, false),
            empty_port(),
            &c1,
            &ms
        )
        .err(),
        inc_row(fb_r1)
    );
    let sys_ex = init_at(&fb, mk_fp(3.0, false), empty_port(), None);
    let mut ws_ex = sys_ex.workspace();
    ws_ex.unknowns_mut()[0] += 1e-13;
    assert_eq!(
        sys_ex.admit(ws_ex, fb_hist()).err(),
        inc_row(AdmissionRow::Body(fb.rows()[0].id()))
    );

    for (flt_v, gn_v, rd_v) in [(1e-3, 1.5, 1.0), (1e-3, 3.0, 4.0), (7e-3, 1.5, 1.0)] {
        let mut p = ParameterPacket::new();
        p.within(admission_tolerance());
        p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
            .unwrap();
        p.synthetic(SET, Binding::Body, measure::<Dimensionless>(gn_v), NOTE)
            .unwrap();
        p.start(ns_mem("filter"), measure::<Dimensionless>(flt_v), NOTE)
            .unwrap();
        p.start(ns_alg("reading"), measure::<Dimensionless>(rd_v), NOTE)
            .unwrap();
        let sv = admit_solved(&fb, p, empty_port(), &c1, &fb_lens, &ms).unwrap();
        assert!((hi(sv.session.record().accepted().value(fb.rows()[1].id())) - gn_v * flt_v).abs() < 1e-12);
    }

    let tiny_fl = |tiny: f64| {
        let (v, tau) = (tiny / seconds(PERIOD_NS), seconds(PULSE_NS));
        let mn = TOTAL / 2.0 + tiny * (1.0 - tau) / 4.0 + v / (2.0 * 2.0 * CONDUCTANCE);
        let mut p = case.packet_without_fit();
        p.anchor(case.mean_anchor(MEAN, case.a(), mn)).unwrap();
        p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
            .unwrap();
        let bp = BoundaryPort::new(vec![
            water(b"tiny pulse", 0, PULSE, 0, PULSE_NS, tiny),
            water(b"tiny drain", 0, DRAIN, 0, PERIOD_NS, tiny),
        ])
        .unwrap();
        admit_solved(case.body(), p, bp, &cr, &case.lens, &ms)
    };
    assert!((hi(record(&tiny_fl(1e-7).unwrap().provenance, e_name).value) - 2.0).abs() < 1e-5);
    assert_eq!(
        tiny_fl(1e-12).err(),
        Some(InitializationFailure::Admission(AdmissionError::FitUnread {
            key: E,
            binding: NETWORK
        }))
    );

    let l4 = gauges(&case.declared, GAUGE, 4);
    let rd_at = |mom| {
        let (p, _, _) = steady_packet(&case);
        case.body()
            .initialization(
                case.body().bind(p).unwrap(),
                empty_port(),
                InitializationRequest::at(at(mom)).reading(&l4),
            )
            .err()
    };
    let st4 = PERIOD_NS / 4;
    assert_eq!(rd_at(8 * st4), None);
    for mom in [7 * st4, 8 * st4 + 1] {
        assert_eq!(rd_at(mom), Some(AdmissionError::AnchorUnread { anchor: MEAN }));
    }

    const WIDE16: f64 = 1e16;
    let (sw_b, sw_v) = swinging_body();
    let sw_r = boundary_row(SWING);
    let sw_l = sw_b
        .lens(
            vec![ChannelSpec::new(GAUGE, sw_r).averaged(count(4))],
            count(SECOND / 4),
        )
        .unwrap();
    let mut p_sw = ParameterPacket::periodic(cycle(4));
    p_sw.start(lumen(sw_v), measure::<Water>(1.0), NOTE).unwrap();
    p_sw.start(sw_r, measure::<Rate<Water>>(WIDE16), NOTE).unwrap();
    let bp_sw = BoundaryPort::new(
        [(RISE[0], WIDE16), (FALL[0], 1.0), (FALL[1], WIDE16)]
            .map(|(n, a)| water(n.as_bytes(), 0, n, 0, SECOND, a))
            .into(),
    )
    .unwrap();
    assert!(matches!(
        admit_solved(&sw_b, p_sw, bp_sw, &reference(SECOND / 2), &sw_l, &ms).err(),
        Some(InitializationFailure::NetBoundaryFlow { .. })
    ));

    let mut map_pt = AnatomyBuilder::new();
    let rt_pt = map_pt.site::<TissueSite>("body", origin());
    let s_fil = map_pt.site::<VesselSegment>("filling", origin());
    let s_emp = map_pt.site::<VesselSegment>("emptying", origin());
    map_pt.contain(rt_pt.id(), s_fil.id());
    map_pt.contain(rt_pt.id(), s_emp.id());
    let mut sc_pt = Schema::new(map_pt.finish().unwrap()).unwrap();
    sc_pt
        .boundary::<Water>(PULSE, BoundaryDirection::IntoBody, s_fil.id(), Space::Lumen)
        .unwrap();
    sc_pt
        .boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, s_emp.id(), Space::Lumen)
        .unwrap();
    let pt_b = assemble(sc_pt, |mut b| {
        let (mut bd, ports) = b.boundary()?.parts();
        let cls = RateClass::new(RateBand::Wave, SECOND)?;
        for nm in [PULSE, DRAIN] {
            let BoundaryRoute { route, drive } = ports.route::<Water>(nm)?;
            let r = bd.kernel(|mut k| {
                let v = k.read(&drive);
                k.finish(v, bd.every_mode(), cls)
            });
            bd.transfer(Transfer::new(&route, r));
        }
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let pt_l = pt_b
        .lens(vec![ChannelSpec::new(GAUGE, lumen(s_fil.id()))], count(SECOND))
        .unwrap();
    let mut p_pt = ParameterPacket::periodic(cycle(4));
    p_pt.within(admission_tolerance());
    for s in [s_fil.id(), s_emp.id()] {
        p_pt.start(lumen(s), measure::<Water>(10.0), NOTE).unwrap();
    }
    let bp_pt = BoundaryPort::new(
        [PULSE, DRAIN]
            .map(|n| water(n.as_bytes(), 0, n, 0, SECOND, 1.0))
            .into(),
    )
    .unwrap();
    let pt_q = pt_b.conserved_basis().combinations()[0].id();
    assert_eq!(
        admit_solved(&pt_b, p_pt, bp_pt, &reference(SECOND / 2), &pt_l, &ms).err(),
        Some(InitializationFailure::NetBoundaryFlow { quantity: pt_q })
    );

    const WIDE12: f64 = 1e12;
    const SM: f64 = 1.1;
    let sw_l3 = sw_b
        .lens(
            vec![ChannelSpec::new(GAUGE, sw_r).averaged(count(3))],
            count(SECOND),
        )
        .unwrap();
    let solve_sw = |tg: f64| {
        let mut p =
            ParameterPacket::periodic(Cycle::new(count(3 * SECOND), NonZeroU32::new(3).unwrap()).unwrap());
        p.within(admission_tolerance());
        p.start(lumen(sw_v), measure::<Water>(1e6), NOTE).unwrap();
        p.start(sw_r, measure::<Rate<Water>>(WIDE12), NOTE).unwrap();
        p.anchor(snap_a::<Rate<Water>>(MEAN, sw_r, AnchorStatistic::CycleMean, tg))
            .unwrap();
        let mut evs = Vec::new();
        for (i, amt, pair) in [(0, SM, RISE), (1, WIDE12, FALL), (2, WIDE12, RISE)] {
            for nm in pair {
                evs.push(water(nm.as_bytes(), i, nm, i * SECOND, (i + 1) * SECOND, amt));
            }
        }
        admit_solved(&sw_b, p, BoundaryPort::new(evs).unwrap(), &c1, &sw_l3, &ms)
    };
    let true_m = SM / 3.0;
    let (mns, _) = cycle_means(solve_sw(true_m).unwrap().session, &sw_l3, 3);
    assert!(mns.len() == 1 && (mns[0] - true_m).abs() < 1e-15);
    assert_eq!(
        solve_sw((WIDE12 + SM - WIDE12) / 3.0).err(),
        inc_row(AdmissionRow::Anchor(MEAN))
    );
}

fn extra_packet(seed: PacketSeed) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let case = PulsatileCase::new(Variant::Extra);
    let mut p = case.packet();
    p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)?;
    p.start(
        RowKind::Memory(name(SETTLED).into()),
        measure::<Dimensionless>(1.0),
        NOTE,
    )?;
    p.population(
        TONE,
        measure::<Dimensionless>(1.0),
        measure::<Dimensionless>(3.0),
        NOTE,
    )?;
    p.sampled(TONE, Binding::Body, seed)?;
    p.population(
        RATIO,
        measure::<Dimensionless>(0.0),
        measure::<Dimensionless>(9.0),
        NOTE,
    )?;
    p.authored(
        RATIO,
        Binding::Body,
        measure::<Dimensionless>(4.5),
        "a teaching case",
    )?;
    Ok(p)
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

fn stated_hash(case: &PulsatileCase, st: Stated) -> PacketHash {
    let mut p = case.packet_without_fit();
    p.within(ErrorScales::uniform(measure(st.tolerance), measure(1e-12)).unwrap());
    p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
        .unwrap();
    p.start(
        RowKind::Memory(name(SETTLED).into()),
        measure::<Dimensionless>(1.0),
        NOTE,
    )
    .unwrap();
    p.anchor(Synthetic::new(
        MEAN,
        Snapshot::new(
            case.a(),
            st.method,
            AnchorStatistic::CycleMean,
            measure::<Water>(st.value),
        ),
        st.anchor_note,
    ))
    .unwrap();
    p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    let [l1, h1] = st.range.map(measure::<Dimensionless>);
    p.population(TONE, l1, h1, st.record_note).unwrap();
    p.sampled(TONE, Binding::Body, PacketSeed::new([st.seed, 2, 3, 4]))
        .unwrap();
    let [l2, h2] = st.other_range.map(measure::<Dimensionless>);
    p.population(RATIO, l2, h2, NOTE).unwrap();
    p.authored(RATIO, Binding::Body, measure::<Dimensionless>(4.5), st.reason)
        .unwrap();
    p.derived(
        DOUBLED,
        Binding::Body,
        st.identity,
        OF_THE_RATIO,
        measure(st.scale),
    )
    .unwrap();
    case.body().bind(p).unwrap().packet_hash()
}

fn drawn(seed: PacketSeed, tone_first: bool) -> [f64; 2] {
    let ms = MemoryStore::default();
    let case = PulsatileCase::new(Variant::Extra).with_intervals(4);
    let mut p = case.packet();
    p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
        .unwrap();
    p.start(
        RowKind::Memory(name(SETTLED).into()),
        measure::<Dimensionless>(1.0),
        NOTE,
    )
    .unwrap();
    p.synthetic(DOUBLED, Binding::Body, measure::<Dimensionless>(9.0), NOTE)
        .unwrap();
    for k in if tone_first { [TONE, RATIO] } else { [RATIO, TONE] } {
        p.population(
            k,
            measure::<Dimensionless>(1.0),
            measure::<Dimensionless>(3.0),
            NOTE,
        )
        .unwrap();
        p.sampled(k, Binding::Body, seed).unwrap();
    }
    let cr = reference(REFERENCE_NS);
    let sv = admit_solved(case.body(), p, port(0..1), &cr, &case.lens, &ms).unwrap();
    [TONE, RATIO].map(|k| {
        let nm = ValueName::Parameter {
            key: k,
            binding: Binding::Body,
        };
        assert_eq!(record(&sv.provenance, nm).provenance, ValueProvenance::Sampled);
        hi(record(&sv.provenance, nm).value)
    })
}

fn bound_cv(
    f: impl for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Cardiovascular>,
        &Parameter<'b, Cardiovascular, Pressure>,
        &Parameter<'b, Cardiovascular, Pressure>,
    ) -> Expr<'b, 'k, Cardiovascular, Dimensionless>,
) -> Option<AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let body = assemble(Schema::new(map.finish().unwrap()).unwrap(), |mut b| {
        let (mut laws, _) = b.cardiovascular()?.parts();
        let p = laws.parameter::<Pressure>(ParameterKey::new("fixture.p"), Admissible::positive());
        let q = laws.parameter::<Pressure>(ParameterKey::new("fixture.q"), Admissible::positive());
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        let sl = laws.state::<Dimensionless>("memory", Admissible::finite());
        let kr = laws.kernel(|mut k| {
            let (z, r) = (k.zero::<Rate<Dimensionless>>(), f(&mut k, &p, &q));
            let v = k.scale(z, r);
            k.finish(v, laws.every_mode(), beat)
        });
        laws.memory_rate(&sl, kr);
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();
    body.bind(ParameterPacket::<SyntheticFixture>::new()).err()
}

fn bound_ratio<R: Dimension>(
    f: impl for<'b, 'k> FnOnce(
        &mut Kernel<'b, 'k, Cardiovascular>,
        &Parameter<'b, Cardiovascular, Pressure>,
        &Parameter<'b, Cardiovascular, Pressure>,
    ) -> Expr<'b, 'k, Cardiovascular, R>,
) -> Option<AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let body = assemble(Schema::new(map.finish().unwrap()).unwrap(), |mut b| {
        let (mut laws, _) = b.cardiovascular()?.parts();
        let p = laws.parameter::<Pressure>(ParameterKey::new("fixture.p"), Admissible::positive());
        let q = laws.parameter::<Pressure>(ParameterKey::new("fixture.q"), Admissible::positive());
        let sl = laws.algebraic::<R>("ratio", Admissible::finite());
        let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
        let kr = laws.kernel(|mut k| {
            let (x, r) = (k.algebraic(&sl), f(&mut k, &p, &q));
            let v = k.subtract(x, r);
            k.finish(v, laws.every_mode(), beat)
        });
        laws.residual(&sl, kr);
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();
    body.bind(ParameterPacket::<SyntheticFixture>::new()).err()
}

#[test]
fn provenance_packet_hash_jacobian_rank_and_closure_laws() {
    let ms = MemoryStore::default();
    let case = PulsatileCase::plain();
    let cr = reference(REFERENCE_NS);
    let e_name = ValueName::Parameter {
        key: E,
        binding: NETWORK,
    };

    let named_h = |sl: usize, chg: f64, h: MethodHistory| {
        let (p, bp, _) = steady_packet(&case);
        let sys = steady_system(&case, p, bp);
        let mut ws = sys.workspace();
        ws.unknowns_mut()[sl] += chg;
        sys.admit(ws, h).unwrap().packet_hash()
    };
    let last_sl = {
        let (p, bp, _) = steady_packet(&case);
        steady_system(&case, p, bp).workspace().fitted_slots().start
    };
    let plain_h = named_h(0, 0.0, case.history());
    assert_eq!(plain_h, named_h(0, 0.0, case.history()));
    assert_ne!(plain_h, named_h(0, 1e-10, case.history()));
    assert_ne!(plain_h, named_h(last_sl, 1e-10, case.history()));
    assert_ne!(
        plain_h,
        named_h(
            0,
            0.0,
            MethodHistory::new(Digest::of_canonical(b"a core"), at(0), vec![1])
        )
    );

    let sm = 1e-16;
    let mut p_sm = case.pkt_base(
        Some(INTERVALS),
        false,
        CONDUCTANCE,
        None,
        START[0] * sm,
        START[1] * sm,
    );
    p_sm.within(ErrorScales::uniform(measure(1e-30), measure(1e-12)).unwrap());
    p_sm.anchor(case.mean_anchor(MEAN, case.a(), MEAN_A * sm))
        .unwrap();
    p_sm.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    let bp_sm = BoundaryPort::new(vec![
        water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED * sm),
        water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED * sm),
    ])
    .unwrap();
    let sv_sm = admit_solved(case.body(), p_sm, bp_sm, &cr, &case.lens, &ms).unwrap();
    assert!((hi(record(&sv_sm.provenance, e_name).value) - fitted_elastance()).abs() < 1e-9);

    let div_c = PulsatileCase::new(Variant::Divided);
    let mut p_sm_nl = div_c.pkt_base(
        Some(4),
        false,
        CONDUCTANCE,
        Some(2.0),
        START[0] * sm,
        START[1] * sm,
    );
    p_sm_nl.within(ErrorScales::uniform(measure(1e-30), measure(1e-12)).unwrap());
    let bp_sm_nl = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED * sm),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED * sm),
    ])
    .unwrap();
    assert!(admit_solved(div_c.body(), p_sm_nl, bp_sm_nl, &cr, &div_c.lens, &ms).is_ok());

    let c8 = PulsatileCase::plain().with_intervals(8);
    let sys8 = c8.system(c8.packet());
    let mut ws8 = sys8.workspace();
    let jac8 = sys8.linearize(&ws8).unwrap();
    let vw8 = jac8.view();
    let sz8 = ws8.unknowns_mut().len();
    for col in 0..sz8 {
        ws8.unknowns_mut()[col] += 1e-6;
        let up = sys8.evaluate(&ws8).unwrap();
        ws8.unknowns_mut()[col] -= 2e-6;
        let dn = sys8.evaluate(&ws8).unwrap();
        ws8.unknowns_mut()[col] += 1e-6;
        for row in 0..sz8 {
            let slp: f64 = (vw8.row_offsets()[row]..vw8.row_offsets()[row + 1])
                .filter(|&e| vw8.columns()[e].index() == col)
                .map(|e| vw8.values()[e])
                .sum();
            assert!((slp - (up[row] - dn[row]) / 2e-6).abs() < 1e-6);
        }
    }

    let sys64 = case.system(case.packet());
    let ws64 = sys64.workspace();
    let upd = sys64
        .solve(
            &ws64,
            &sys64.linearize(&ws64).unwrap(),
            &sys64.evaluate(&ws64).unwrap(),
        )
        .unwrap();
    let bits: Vec<u8> = upd
        .slots()
        .iter()
        .flat_map(|c| c.to_bits().to_be_bytes())
        .collect();
    let hex: String = Digest::of_canonical(&bits)
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    expect_test::expect!["363cca1fdb794bc98d026d30e7cc852b322ee525d98212d01fcefc3d0a7d65ca over 257 slots"]
        .assert_eq(&format!("{hex} over {} slots", upd.slots().len()));

    let inst_c = PulsatileCase::new(Variant::Instant);
    let rd_row = boundary_row(READING);
    let st8 = PERIOD_NS / 8;
    let inst_l8 = inst_c
        .body()
        .lens(
            vec![ChannelSpec::new(GAUGE, rd_row).averaged(count(8))],
            count(st8),
        )
        .unwrap();
    let mut p_i8 = inst_c.pkt_base(Some(8), true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    for loc in [READING, ECHO] {
        p_i8.start(boundary_row(loc), measure::<Rate<Water>>(1.0), NOTE)
            .unwrap();
    }
    p_i8.anchor(snap_a::<Rate<Water>>(
        MEAN,
        rd_row,
        AnchorStatistic::CycleMean,
        2.0 * CHANNEL_FLOW,
    ))
    .unwrap();
    p_i8.calibrated(SET, Binding::Body, measure::<Dimensionless>(1.0), MEAN)
        .unwrap();
    let bp_i8 = BoundaryPort::new(vec![
        water(b"one interval", 0, PULSE, 3 * st8, 4 * st8, CHANNEL_FLOW),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, CHANNEL_FLOW),
    ])
    .unwrap();
    let cr_st8 = reference(st8);
    let sv_i8 = admit_solved(inst_c.body(), p_i8, bp_i8, &cr_st8, &inst_l8, &ms).unwrap();
    let set_nm = param_nm(SET, Binding::Body);
    assert!((hi(record(&sv_i8.provenance, set_nm).value) - 2.0).abs() < 1e-9);

    let wide_sc = ErrorScales::uniform(measure(1e6), measure(1e6)).unwrap();
    let run_tol = |tol: Option<ErrorScales>| {
        let mut p = case.packet();
        if let Some(t) = tol {
            p.within(t);
        }
        let sys = init_at(case.body(), p, port(0..1), Some(&case.lens));
        let ws = sys.workspace();
        sys.admit(ws, case.history()).map(|o| o.packet_hash())
    };
    assert_eq!(
        run_tol(None).err(),
        inc_row(AdmissionRow::Body(case.body().rows()[0].id()))
    );
    let mut pw1 = case.packet();
    pw1.within(wide_sc);
    let mut pw2 = case.packet();
    pw2.within(admission_tolerance());
    assert_ne!(
        case.body().bind(pw1).unwrap().packet_hash(),
        case.body().bind(pw2).unwrap().packet_hash()
    );
    assert!(run_tol(Some(wide_sc)).is_ok());

    let (_, _, sa_st) = steady_packet(&case);
    let sb_st = TOTAL - sa_st;
    let sc_u = 1e-9 + 1e-12 * sa_st;
    let nudged = |nd: f64| {
        let (p, bp, _) = steady_packet(&case);
        let sys = steady_system(&case, p, bp);
        let mut ws = sys.workspace();
        let pt = ws.endpoint(1).start;
        ws.unknowns_mut()[pt] = sa_st + nd;
        ws.unknowns_mut()[pt + 1] = sb_st - nd;
        sys.admit(ws, case.history()).err()
    };
    assert!(nudged(0.2 * sc_u).is_none() && nudged(3.0 * sc_u).is_some());

    let (p_sh, bp_sh, _) = steady_packet(&case);
    let sm_sys = steady_system(&case, p_sh, bp_sh);
    let lg_sys = case.system(case.packet());
    let (sm_ws, lg_ws) = (sm_sys.workspace(), lg_sys.workspace());
    let fw_err = Some(InitializationFailure::Admission(AdmissionError::ForeignWorkspace));
    assert_eq!(lg_sys.admit(sm_ws, case.history()).err(), fw_err);
    assert_eq!(sm_sys.admit(lg_ws, case.history()).err(), fw_err);

    let mk_ip = |r: RowKind| {
        let mut p = inst_c.pkt_base(None, true, CONDUCTANCE, Some(GUESS), START[0], START[1]);
        for loc in [READING, ECHO] {
            p.start(boundary_row(loc), measure::<Rate<Water>>(1.0), NOTE)
                .unwrap();
        }
        p.anchor(snap_a::<Rate<Water>>(
            MEAN,
            r,
            AnchorStatistic::Instant,
            2.0 * CHANNEL_FLOW,
        ))
        .unwrap();
        p.calibrated(SET, Binding::Body, measure::<Dimensionless>(1.0), MEAN)
            .unwrap();
        p
    };
    let c1 = reference(SECOND);
    let inst_lb = inst_c
        .body()
        .lens(vec![ChannelSpec::new(GAUGE, rd_row)], count(SECOND))
        .unwrap();
    let bp_st = BoundaryPort::new(vec![water(b"steady", 0, PULSE, 0, PERIOD_NS, CHANNEL_FLOW)]).unwrap();
    let sv_ib = admit_solved(inst_c.body(), mk_ip(rd_row), bp_st, &c1, &inst_lb, &ms).unwrap();
    assert_eq!(
        record(&sv_ib.provenance, set_nm).provenance,
        ValueProvenance::Calibrated { anchor: MEAN }
    );
    assert!((hi(record(&sv_ib.provenance, set_nm).value) - 2.0).abs() < 1e-12);
    assert!(inst_c.body().bind(mk_ip(boundary_row(ECHO))).is_ok());

    let ex_c = PulsatileCase::new(Variant::Extra);
    let mut p_ex = extra_packet(PacketSeed::new([9, 9, 9, 9])).unwrap();
    p_ex.derived(
        DOUBLED,
        Binding::Body,
        "twice the ratio",
        OF_THE_RATIO,
        measure(2.0),
    )
    .unwrap();
    let sv_ex = admit_solved(ex_c.body(), p_ex, port(0..1), &cr, &ex_c.lens, &ms).unwrap();
    for (nm, kd) in [
        (e_name, ValueProvenance::Calibrated { anchor: MEAN }),
        (param_nm(G, NETWORK), ValueProvenance::Fixture),
        (param_nm(TONE, Binding::Body), ValueProvenance::Sampled),
        (
            param_nm(RATIO, Binding::Body),
            ValueProvenance::Authored {
                reason: "a teaching case",
            },
        ),
        (
            param_nm(DOUBLED, Binding::Body),
            ValueProvenance::Derived {
                identity: "twice the ratio",
                source: RATIO,
                binding: Binding::Body,
            },
        ),
        (ValueName::Start(ex_c.a()), ValueProvenance::Solved),
        (ValueName::Start(ex_c.b()), ValueProvenance::Solved),
    ] {
        assert_eq!(record(&sv_ex.provenance, nm).provenance, kd);
    }
    assert_eq!(sv_ex.provenance.values().len(), 6 + ex_c.body().rows().len());
    assert_eq!(
        hi(record(&sv_ex.provenance, param_nm(DOUBLED, Binding::Body)).value),
        9.0
    );

    let abs_k = ParameterKey::new("cv.absent");
    for (src, ek) in [
        ((abs_k, Binding::Body), abs_k),
        ((RATIO, NETWORK), RATIO),
        ((DOUBLED, Binding::Body), DOUBLED),
        ((E, NETWORK), E),
    ] {
        let mut p = extra_packet(PacketSeed::new([1; 4])).unwrap();
        p.derived(DOUBLED, Binding::Body, "an identity", src, measure(2.0))
            .unwrap();
        assert_eq!(
            ex_c.body().bind(p).err(),
            Some(AdmissionError::IdentitySource {
                key: DOUBLED,
                source: ek
            })
        );
    }
    let mut p_dd = extra_packet(PacketSeed::new([1; 4])).unwrap();
    p_dd.derived(DOUBLED, Binding::Body, "an identity", (G, NETWORK), measure(2.0))
        .unwrap();
    assert_eq!(
        ex_c.body().bind(p_dd).err(),
        Some(AdmissionError::ParameterDimension {
            key: DOUBLED,
            binding: Binding::Body
        })
    );

    let mut p_au = ParameterPacket::<SyntheticFixture>::new();
    let auth_d = |p: &mut ParameterPacket<SyntheticFixture>, v: f64| {
        p.authored(TONE, Binding::Body, measure::<Dimensionless>(v), "r")
    };
    let pop_d = |p: &mut ParameterPacket<SyntheticFixture>, k: ParameterKey, lo: f64, hi_v: f64| {
        p.population(
            k,
            measure::<Dimensionless>(lo),
            measure::<Dimensionless>(hi_v),
            NOTE,
        )
    };
    assert_eq!(
        auth_d(&mut p_au, 2.0),
        Err(AdmissionError::NoPopulation { key: TONE })
    );
    pop_d(&mut p_au, TONE, 1.0, 3.0).unwrap();
    let out_pop = Err(AdmissionError::OutsidePopulation {
        key: TONE,
        binding: Binding::Body,
    });
    assert_eq!(auth_d(&mut p_au, 3.5), out_pop);
    assert_eq!(auth_d(&mut p_au, 0.5), out_pop);
    assert_eq!(
        p_au.authored(TONE, Binding::Body, measure::<Pressure>(2.0), "r"),
        Err(AdmissionError::ParameterDimension {
            key: TONE,
            binding: Binding::Body
        })
    );
    assert_eq!(auth_d(&mut p_au, 3.0), Ok(()));

    let mut p_pop = ParameterPacket::<SyntheticFixture>::new();
    assert_eq!(
        pop_d(&mut p_pop, TONE, 3.0, 1.0),
        Err(AdmissionError::PopulationRange { key: TONE })
    );
    pop_d(&mut p_pop, TONE, 1.0, 3.0).unwrap();
    assert_eq!(
        pop_d(&mut p_pop, TONE, 1.0, 3.0),
        Err(AdmissionError::PopulationRange { key: TONE })
    );
    assert_eq!(
        pop_d(&mut p_pop, RATIO, -1e308, 1e308),
        Err(AdmissionError::PopulationRange { key: RATIO })
    );

    assert_eq!(
        ParameterPacket::<SyntheticFixture>::new().sampled(
            TONE,
            Binding::Body,
            PacketSeed::new([1, 2, 3, 4])
        ),
        Err(AdmissionError::NoPopulation { key: TONE })
    );
    let seed_h = |sd| {
        let mut p = extra_packet(sd).unwrap();
        p.derived(
            DOUBLED,
            Binding::Body,
            "twice the ratio",
            OF_THE_RATIO,
            measure(2.0),
        )
        .unwrap();
        ex_c.body().bind(p).unwrap().packet_hash()
    };
    let sd1 = PacketSeed::new([1, 2, 3, 4]);
    assert_eq!(seed_h(sd1), seed_h(sd1));
    assert_ne!(seed_h(sd1), seed_h(PacketSeed::new([1, 2, 3, 5])));

    let mut seen_b = Vec::new();
    for w in 0..8 {
        let sd = PacketSeed::new([w, 2, 3, 4]);
        let vs = drawn(sd, true);
        assert_eq!(vs.map(f64::to_bits), drawn(sd, false).map(f64::to_bits));
        assert!(vs.iter().all(|v| (1.0..=3.0).contains(v)) && vs[0].to_bits() != vs[1].to_bits());
        seen_b.push(vs[0].to_bits());
    }
    seen_b.sort_unstable();
    seen_b.dedup();
    assert_eq!(seen_b.len(), 8);

    for (var, rk) in [
        (Variant::PinnedRead, RowKind::Algebraic(name("read").into())),
        (Variant::PinnedRelax, RowKind::Memory(name(SETTLED).into())),
    ] {
        let c = PulsatileCase::new(var);
        let mut p = c.pkt_base(
            Some(INTERVALS),
            true,
            CONDUCTANCE,
            Some(GUESS),
            START[0],
            START[1],
        );
        p.start(rk, measure::<Dimensionless>(1.0), NOTE).unwrap();
        p.anchor(snap_a::<Dimensionless>(MEAN, rk, AnchorStatistic::CycleMean, 2.0))
            .unwrap();
        p.calibrated(SET, Binding::Body, measure::<Dimensionless>(1.0), MEAN)
            .unwrap();
        if var == Variant::PinnedRelax {
            p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
                .unwrap();
        }
        assert_eq!(
            c.body().bind(p).err(),
            Some(AdmissionError::AnchorOnParameters { anchor: MEAN })
        );
    }

    let unk_anc = Some(AdmissionError::UnknownAnchor {
        key: E,
        binding: NETWORK,
    });
    let mut p_ua = case.packet_without_fit();
    p_ua.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    assert_eq!(case.body().bind(p_ua).err(), unk_anc);
    let mut p_ua2 = case.packet_without_fit();
    p_ua2
        .anchor(case.mean_anchor(AnchorId::new("fixture.held"), case.b(), TOTAL - MEAN_A))
        .unwrap();
    p_ua2
        .calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    assert_eq!(case.body().bind(p_ua2).err(), unk_anc);

    let mut p_2f = ParameterPacket::periodic(cycle(INTERVALS));
    p_2f.anchor(case.mean_anchor(MEAN, case.a(), MEAN_A)).unwrap();
    p_2f.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    p_2f.calibrated(G, NETWORK, measure::<Conductance<Water>>(CONDUCTANCE), MEAN)
        .unwrap();
    p_2f.start(case.a(), measure::<Water>(START[0]), NOTE).unwrap();
    p_2f.start(case.b(), measure::<Water>(START[1]), NOTE).unwrap();
    assert_eq!(
        case.body().bind(p_2f).err(),
        Some(AdmissionError::AnchorFittedTwice { anchor: MEAN })
    );

    let (fa, fb_a) = (AnchorId::new("fixture.a"), AnchorId::new("fixture.b"));
    let ref_ord = |ord: [AnchorId; 2]| {
        let mut p = case.packet();
        for id in ord {
            p.anchor(case.mean_anchor(id, if id == fa { case.a() } else { case.b() }, 1.0))
                .unwrap();
        }
        admit_solved(case.body(), p, port(0..1), &cr, &case.lens, &ms).err()
    };
    assert_eq!(ref_ord([fa, fb_a]), inc_row(AdmissionRow::Anchor(fa)));
    assert_eq!(ref_ord([fb_a, fa]), inc_row(AdmissionRow::Anchor(fa)));

    let mut p_da = case.packet();
    assert_eq!(
        p_da.anchor(case.mean_anchor(MEAN, case.b(), MEAN_A)),
        Err(AdmissionError::DuplicateAnchor { anchor: MEAN })
    );
    let pr_a = AnchorId::new("fixture.pressure");
    p_da.anchor(snap_a::<Pressure>(
        pr_a,
        case.a(),
        AnchorStatistic::CycleMean,
        1.0,
    ))
    .unwrap();
    assert_eq!(
        case.body().bind(p_da).err(),
        Some(AdmissionError::AnchorRow { anchor: pr_a })
    );

    assert_eq!(
        Cycle::new(count(10), NonZeroU32::new(3).unwrap()).err(),
        Some(AdmissionError::UnevenCycle)
    );

    let off = PULSE_NS + 1;
    let chk_ev = |ev| {
        let bp = BoundaryPort::new(vec![ev, water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED)]).unwrap();
        case.body()
            .initialization(
                case.body().bind(case.packet()).unwrap(),
                bp,
                InitializationRequest::at(at(0)).reading(&case.lens),
            )
            .err()
    };
    assert!(matches!(
        chk_ev(water(b"late end", 0, PULSE, 0, off, DELIVERED)),
        Some(AdmissionError::DeliveryOffGrid { .. })
    ));
    assert!(matches!(
        chk_ev(water(b"late stamp", 0, PULSE, off, PERIOD_NS / 2, 1.0)),
        Some(AdmissionError::DeliveryOffGrid { .. })
    ));
    assert_eq!(
        chk_ev(water(b"past", 0, PULSE, PERIOD_NS + 1, PERIOD_NS + 2, 1.0)),
        None
    );

    let pr_c = PulsatileCase::new(Variant::PeriodRead);
    let (mut p_pr, _, _) = steady_packet(&pr_c);
    let tm_a = AnchorId::new("fixture.timed");
    p_pr.anchor(snap_a::<Product<Rate<Water>, Time>>(
        tm_a,
        rd_row,
        AnchorStatistic::CycleMean,
        1.0,
    ))
    .unwrap();
    p_pr.calibrated(KNOTS, Binding::Body, measure::<Time>(1.0), tm_a)
        .unwrap();
    p_pr.synthetic(WOBBLE, Binding::Body, measure::<Dimensionless>(0.5), NOTE)
        .unwrap();
    p_pr.start(rd_row, measure::<Product<Rate<Water>, Time>>(1.0), NOTE)
        .unwrap();
    assert_eq!(
        pr_c.body().bind(p_pr).err(),
        Some(AdmissionError::ForcingPeriod { key: KNOTS })
    );

    let mut p_nr = case.pkt_base(Some(INTERVALS), true, CONDUCTANCE, None, 50.0, 50.0);
    p_nr.anchor(case.mean_anchor(MEAN, case.a(), 50.0)).unwrap();
    p_nr.calibrated(E, NETWORK, measure::<Elastance>(1234.5), MEAN)
        .unwrap();
    assert_eq!(
        admit_solved(case.body(), p_nr, empty_port(), &cr, &case.lens, &ms).err(),
        fit_unread(E, NETWORK).map(InitializationFailure::Admission)
    );

    let ap_c = PulsatileCase::new(Variant::Apart);
    let rest_r: Vec<_> = ap_c
        .body()
        .rows()
        .iter()
        .map(Row::kind)
        .filter(|k| *k != ap_c.a() && *k != ap_c.b())
        .collect();
    let d_ap = DELIVERED / (CONDUCTANCE * 2.0);
    let mut p_ap = ap_c.pkt_base(
        Some(4),
        true,
        CONDUCTANCE,
        None,
        (TOTAL + d_ap) / 2.0,
        (TOTAL - d_ap) / 2.0,
    );
    p_ap.start(rest_r[0], measure::<Water>(50.0), NOTE).unwrap();
    p_ap.start(rest_r[1], measure::<Water>(50.0), NOTE).unwrap();
    p_ap.anchor(snap_a::<Water>(MEAN, rest_r[0], AnchorStatistic::CycleMean, 50.0))
        .unwrap();
    p_ap.calibrated(E, NETWORK, measure::<Elastance>(2.0), MEAN)
        .unwrap();
    let ap_l = ap_c
        .body()
        .lens(
            vec![ChannelSpec::new(GAUGE, rest_r[0]).averaged(count(4))],
            count(PERIOD_NS / 4),
        )
        .unwrap();
    let bp_ap = BoundaryPort::new(vec![
        water(b"even in", 0, PULSE, 0, PERIOD_NS, DELIVERED),
        water(b"even out", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
    ])
    .unwrap();
    assert_eq!(
        admit_solved(ap_c.body(), p_ap, bp_ap, &cr, &ap_l, &ms).err(),
        fit_unread(E, NETWORK).map(InitializationFailure::Admission)
    );

    let hz_c = PulsatileCase::new(Variant::Hazard);
    let hz_rk = RowKind::Memory(name("hazard").into());
    let mut p_m0 = hz_c.pkt_base(None, false, CONDUCTANCE, Some(GUESS), START[0], START[1]);
    p_m0.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
        .unwrap();
    p_m0.start(hz_rk, measure::<Dimensionless>(0.0), NOTE).unwrap();
    p_m0.start_mode(name("rhythm"), "ectopic", NOTE).unwrap();
    let hz_l = hz_c.body().lens(Vec::new(), count(SECOND)).unwrap();
    let sv_m0 = admit_solved(hz_c.body(), p_m0, empty_port(), &c1, &hz_l, &ms).unwrap();
    assert_eq!(
        record(
            &sv_m0.provenance,
            ValueName::Mode {
                variable: name("rhythm").into(),
                value: "ectopic"
            }
        )
        .provenance,
        ValueProvenance::Fixture
    );

    let mut p_hz = hz_c.pkt_base(
        Some(INTERVALS),
        true,
        CONDUCTANCE,
        Some(GUESS),
        START[0],
        START[1],
    );
    p_hz.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(4.0), NOTE)
        .unwrap();
    p_hz.start(hz_rk, measure::<Dimensionless>(0.25), NOTE).unwrap();
    p_hz.start_mode(name("rhythm"), "sinus", NOTE).unwrap();
    let mut s_hz = admit_solved(hz_c.body(), p_hz, port(0..hz_c.cycles), &cr, &hz_c.lens, &ms)
        .unwrap()
        .session;
    let hz_id = hz_c
        .body()
        .rows()
        .iter()
        .find(|r| r.kind() == hz_rk)
        .unwrap()
        .id();
    assert_eq!(hi(s_hz.record().accepted().value(hz_id)), 0.25);
    let fired = loop {
        let Step::Accepted(nx, rc) = s_hz.step() else {
            panic!("step")
        };
        if let Some(ev) = rc.fired().first() {
            break *ev;
        }
        s_hz = nx;
    };
    let past = 0.25 + 4.0 * seconds(fired.at().nanoseconds()) - hi(fired.threshold());
    assert!((-1e-12..=4.0 * seconds(cr.resolution().minimum_interval_ns().get())).contains(&past));

    let hzr_c = PulsatileCase::new(Variant::HazardReads);
    let mk_hzr = || {
        let mut p = hzr_c.pkt_base(
            Some(INTERVALS),
            true,
            CONDUCTANCE,
            Some(GUESS),
            START[0],
            START[1],
        );
        p.synthetic(SET, Binding::Body, measure::<Dimensionless>(1.0), NOTE)
            .unwrap();
        p.synthetic(PACE, Binding::Body, measure::<Rate<Dimensionless>>(1.0), NOTE)
            .unwrap();
        p.start(hz_rk, measure::<Dimensionless>(0.0), NOTE).unwrap();
        p.start(
            RowKind::Memory(name(SETTLED).into()),
            measure::<Dimensionless>(1.0),
            NOTE,
        )
        .unwrap();
        p.start_mode(name("rhythm"), "sinus", NOTE).unwrap();
        p
    };
    admit_solved(
        hzr_c.body(),
        mk_hzr(),
        port(0..hzr_c.cycles),
        &cr,
        &hzr_c.lens,
        &ms,
    )
    .unwrap();
    let sys_hzr = hzr_c.system(mk_hzr());
    let ws_hzr = sys_hzr.workspace();
    let ring_hzr = sys_hzr.linearize(&ws_hzr).unwrap();
    for pt in 0..sys_hzr.points() - 1 {
        let (_, own) = sys_hzr.stage(&ws_hzr, ws_hzr.legs_of(pt)[0]).unwrap();
        assert_eq!(sys_hzr.block(&ring_hzr, pt).view().values(), own.view().values());
    }

    let grid_h = |iv| {
        case.body()
            .bind(PulsatileCase::plain().with_intervals(iv).packet())
            .unwrap()
            .packet_hash()
    };
    assert!(grid_h(64) == grid_h(64) && grid_h(64) != grid_h(32));
    let slow = PulsatileCase::new(Variant::Slow);
    let stat_h = |st| {
        let mut p = slow.pkt_base(
            Some(INTERVALS),
            true,
            CONDUCTANCE,
            Some(GUESS),
            START[0],
            START[1],
        );
        p.anchor(Synthetic::new(
            MEAN,
            Snapshot::new(slow.a(), GAUGE, st, measure::<Water>(MEAN_A)),
            NOTE,
        ))
        .unwrap();
        slow.body().bind(p).unwrap().packet_hash()
    };
    assert_ne!(
        stat_h(AnchorStatistic::Instant),
        stat_h(AnchorStatistic::CycleMean)
    );

    let forced = PulsatileCase::new(Variant::Forced);
    let sec = AnchorId::new("fixture.mean-b");
    let mk_2b = |ff: bool| {
        let mut p = ParameterPacket::periodic(cycle(INTERVALS));
        if ff {
            p.anchor(forced.mean_anchor(sec, forced.b(), TOTAL - MEAN_A))
                .unwrap();
            p.anchor(forced.mean_anchor(MEAN, forced.a(), MEAN_A)).unwrap();
            p.calibrated(G, NETWORK, measure::<Conductance<Water>>(CONDUCTANCE), sec)
                .unwrap();
            p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
                .unwrap();
        } else {
            p.anchor(forced.mean_anchor(MEAN, forced.a(), MEAN_A)).unwrap();
            p.anchor(forced.mean_anchor(sec, forced.b(), TOTAL - MEAN_A))
                .unwrap();
            p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
                .unwrap();
            p.calibrated(G, NETWORK, measure::<Conductance<Water>>(CONDUCTANCE), sec)
                .unwrap();
        }
        p.synthetic(KNOTS, Binding::Body, measure::<Time>(1.0), NOTE)
            .unwrap();
        p.synthetic(WOBBLE, Binding::Body, measure::<Dimensionless>(0.5), NOTE)
            .unwrap();
        p.start(forced.a(), measure::<Water>(START[0]), NOTE).unwrap();
        p.start(forced.b(), measure::<Water>(START[1]), NOTE).unwrap();
        p
    };
    assert_eq!(
        forced.body().bind(mk_2b(true)).unwrap().packet_hash(),
        forced.body().bind(mk_2b(false)).unwrap().packet_hash()
    );
    let parts_of = |ff| {
        let sys = forced.system(mk_2b(ff));
        let mut ws = sys.workspace();
        let res = sys.evaluate(&ws).unwrap();
        let jac = sys.linearize(&ws).unwrap();
        let b = |vs: &[f64]| vs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        (b(ws.unknowns_mut()), b(&res), b(jac.view().values()))
    };
    assert_eq!(parts_of(true), parts_of(false));

    let which_h = |tg| {
        let mut p = case.packet_without_fit();
        p.anchor(case.mean_anchor(fa, case.a(), MEAN_A)).unwrap();
        p.anchor(case.mean_anchor(fb_a, case.b(), TOTAL - MEAN_A))
            .unwrap();
        p.calibrated(E, NETWORK, measure::<Elastance>(GUESS), tg).unwrap();
        case.body().bind(p).unwrap().packet_hash()
    };
    assert_ne!(which_h(fa), which_h(fb_a));

    let run_d = |evs| {
        admit_solved(
            case.body(),
            case.packet(),
            BoundaryPort::new(evs).unwrap(),
            &cr,
            &case.lens,
            &ms,
        )
        .unwrap()
        .session
        .record()
        .identity()
        .digest()
    };
    let base_rd = run_d(vec![
        water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED),
        water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
    ]);
    assert_ne!(
        base_rd,
        run_d(vec![
            water(
                b"pulse",
                0,
                PULSE,
                PERIOD_NS / 2,
                PERIOD_NS / 2 + PULSE_NS,
                DELIVERED
            ),
            water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED)
        ])
    );
    assert_eq!(
        base_rd,
        run_d(vec![
            water(b"pulse", 0, PULSE, 0, PULSE_NS, DELIVERED),
            water(b"drain", 0, DRAIN, 0, PERIOD_NS, DELIVERED),
            water(b"later", 0, PULSE, PERIOD_NS, 2 * PERIOD_NS, 1.0)
        ])
    );

    let mom_h = |mom| {
        let p = slow.pkt_base(None, false, CONDUCTANCE, Some(GUESS), START[0], START[1]);
        let sys = slow
            .body()
            .initialization(
                slow.body().bind(p).unwrap(),
                empty_port(),
                InitializationRequest::at(at(mom)),
            )
            .unwrap();
        let ws = sys.workspace();
        sys.admit(ws, slow.history()).unwrap().packet_hash()
    };
    assert!(mom_h(0) == mom_h(0) && mom_h(0) != mom_h(5 * SECOND));

    let base_sh = stated_hash(&ex_c, STATED);
    assert_eq!(base_sh, stated_hash(&ex_c, STATED));
    for f in [
        (|s: &mut Stated| s.method = "another") as fn(&mut Stated),
        |s| s.value = MEAN_A + 1.0,
        |s| s.anchor_note = "another",
        |s| s.range = [0.5, 3.0],
        |s| s.range = [1.0, 3.5],
        |s| s.other_range = [0.0, 10.0],
        |s| s.other_range = [1.0, 9.0],
        |s| s.record_note = "another",
        |s| s.reason = "another",
        |s| s.identity = "another",
        |s| s.scale = 3.0,
        |s| s.seed = 2,
        |s| s.tolerance = 1e6,
    ] {
        let mut st = STATED;
        f(&mut st);
        assert_ne!(stated_hash(&ex_c, st), base_sh);
    }

    let mut s_li = admit_solved(case.body(), case.packet(), port(0..1), &cr, &case.lens, &ms)
        .unwrap()
        .session;
    assert_eq!(s_li.record().earliest_stamp(), at(PERIOD_NS));
    let mk_late = |tag, stp| {
        AuthorizedInput::from_command_receipt(
            Digest::of_canonical(b"a command"),
            water(tag, 0, PULSE, stp, stp + PERIOD_NS / 8, 1.0),
        )
    };
    let in_id = InputId::new(Digest::of_canonical(b"inside\0\0\0\0\0\0\0\0"));
    assert_eq!(
        s_li.enqueue(mk_late(b"inside", PERIOD_NS - 1)).err(),
        Some(AdmissionError::EventBeforeFence {
            id: in_id,
            fence: at(PERIOD_NS)
        })
    );
    assert!(s_li.enqueue(mk_late(b"at its end", PERIOD_NS)).is_ok());

    struct ScriptedClock {
        next: core::cell::Cell<u64>,
    }
    impl WallClock for ScriptedClock {
        fn elapsed_ns(&self) -> Option<u64> {
            let n = self.next.get();
            self.next.set(n + PERIOD_NS / 8);
            Some(n)
        }
        fn source(&self) -> ClockSource {
            ClockSource::Scripted
        }
    }
    let clk = ScriptedClock {
        next: core::cell::Cell::new(0),
    };
    let pl = ReplayPlan {
        clock: &clk,
        simulated_per_wall: 1,
        chunks: vec![PERIOD_NS / 3, PERIOD_NS / 7],
        resume_every: 16,
        chance: None,
    };
    assert!(replay_gates(&case, &|| reference(REFERENCE_NS), &pl).is_ok());

    let ref_mem = Some(AdmissionError::UnbackedConstant { law: name("memory") });
    let ref_rat = Some(AdmissionError::UnbackedConstant { law: name("ratio") });
    assert_eq!(
        bound_cv(|k, p, _| {
            let (a, b, c, d) = (k.parameter(p), k.parameter(p), k.parameter(p), k.parameter(p));
            let (t, bo) = (k.add(a, b), k.add(c, d));
            let q = k.divide(t, bo);
            k.as_dimension(q)
        }),
        ref_mem
    );
    assert_eq!(
        bound_cv(|k, p, q| {
            let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
            let (t, bo) = (k.add(a, b), k.add(c, d));
            let q = k.divide(t, bo);
            k.as_dimension(q)
        }),
        ref_mem
    );
    assert_eq!(
        bound_cv(|k, p, q| {
            let (a, b, w1, c, d, w2) = (
                k.parameter(p),
                k.parameter(q),
                k.parameter(q),
                k.parameter(q),
                k.parameter(p),
                k.parameter(q),
            );
            let (t, bo) = (k.smooth_max(a, b, w1), k.smooth_max(c, d, w2));
            let q = k.divide(t, bo);
            k.as_dimension(q)
        }),
        ref_mem
    );
    assert_eq!(
        bound_cv(|k, p, q| {
            let (a, b, w1, c, d, w2) = (
                k.parameter(p),
                k.parameter(q),
                k.parameter(q),
                k.parameter(q),
                k.parameter(p),
                k.parameter(q),
            );
            let (t, bo) = (k.smooth_min(a, b, w1), k.smooth_min(c, d, w2));
            let q = k.divide(t, bo);
            k.as_dimension(q)
        }),
        ref_mem
    );
    assert_eq!(
        bound_ratio(|k, p, q| {
            let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(q), k.parameter(p));
            let (t, bo) = (k.multiply(a, b), k.multiply(c, d));
            k.divide(t, bo)
        }),
        ref_rat
    );
    assert_eq!(
        bound_ratio(|k, p, q| {
            let (a, b, c, d) = (k.parameter(p), k.parameter(q), k.parameter(p), k.parameter(q));
            let (t, q2) = (k.divide(a, b), k.divide(c, d));
            let bo = k.as_dimension::<_, Dimensionless>(q2);
            k.divide(t, bo)
        }),
        ref_rat
    );
    assert!(!matches!(
        bound_cv(|k, p, q| {
            let (a, b, c, d) = (k.parameter(p), k.parameter(p), k.parameter(p), k.parameter(q));
            let (t, bo) = (k.add(a, b), k.add(c, d));
            let qr = k.divide(t, bo);
            k.as_dimension(qr)
        }),
        Some(AdmissionError::UnbackedConstant { .. })
    ));

    let (sc_g, ids_g) = drain_vessels_schema(
        &[
            ("alpha", Some("drain_a")),
            ("beta", Some("drain_b")),
            ("gamma", Some("drain_c")),
        ],
        false,
    );
    let b_g = assemble(sc_g, |mut b| {
        let cls = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, ports) = b.boundary()?.parts();
        let (da, db, dc) = (
            ports.route::<Water>("drain_a")?.route,
            ports.route::<Water>("drain_b")?.route,
            ports.route::<Water>("drain_c")?.route,
        );
        let sa = bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_a"), Admissible::positive());
        let s0 = bd
            .parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed_zero"), Admissible::nonnegative());
        let tg = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::positive());
        for (rt, rd_rt, sp) in [(&da, &da, &sa), (&db, &da, &sa), (&dc, &dc, &s0)] {
            let fl = bd.kernel(|mut k| {
                let (amt, t, s) = (
                    k.read(&rd_rt.amount::<Water>()),
                    k.parameter(&tg),
                    k.parameter(sp),
                );
                let v = k.relax(amt, t, s);
                k.finish(v, bd.every_mode(), cls)
            });
            bd.transfer(Transfer::new(rt, fl));
        }
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let r_of = |s| b_g.rows().iter().find(|r| r.kind() == lumen(s)).unwrap().id();
    let (beta_r, gamma_r) = (r_of(ids_g[1]), r_of(ids_g[2]));
    let mut p_g = ParameterPacket::periodic(cycle(1));
    p_g.within(admission_tolerance());
    syn_r(&mut p_g, "bd.speed_a", 1e-3);
    syn_r(&mut p_g, "bd.speed_zero", 0.0);
    p_g.start(lumen(ids_g[0]), measure::<Water>(1.0), NOTE).unwrap();
    p_g.start(lumen(ids_g[1]), measure::<Water>(20.0), NOTE).unwrap();
    p_g.start(lumen(ids_g[2]), measure::<Water>(30.0), NOTE).unwrap();
    let bm_id = AnchorId::new("fixture.beta_mean");
    p_g.anchor(snap_a::<Water>(
        bm_id,
        lumen(ids_g[1]),
        AnchorStatistic::CycleMean,
        20.0,
    ))
    .unwrap();
    p_g.calibrated(
        ParameterKey::new("bd.target"),
        Binding::Body,
        measure::<Water>(10.0),
        bm_id,
    )
    .unwrap();
    let l_g = b_g
        .lens(vec![ChannelSpec::new(GAUGE, lumen(ids_g[1]))], count(SECOND))
        .unwrap();
    let sys_g = init_at(&b_g, p_g, empty_port(), Some(&l_g));
    let ws_g = sys_g.workspace();
    let sl_g = sys_g
        .solve(
            &ws_g,
            &sys_g.linearize(&ws_g).unwrap(),
            &sys_g.evaluate(&ws_g).unwrap(),
        )
        .err()
        .unwrap();
    let nr_g = b_g.rows().len();
    let (er_g, es_g) = (b_g.rows()[sl_g % nr_g].id(), sl_g / nr_g);
    assert!(er_g == gamma_r && er_g != beta_r);
    assert_eq!(
        sys_g
            .admit(
                ws_g,
                MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new())
            )
            .err(),
        Some(InitializationFailure::NoRank {
            row: er_g,
            stage: Some(es_g)
        })
    );

    let (sc_z, ids_z) = drain_vessels_schema(&[("alpha", Some(DRAIN))], false);
    let b_z = assemble(sc_z, |mut b| {
        let cls = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let (mut bd, ports) = b.boundary()?.parts();
        let dr = ports.route::<Water>(DRAIN)?.route;
        let sp = bd.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.speed"), Admissible::positive());
        let tg = bd.parameter::<Water>(ParameterKey::new("bd.target"), Admissible::nonnegative());
        let fl = bd.kernel(|mut k| {
            let (amt, t, s) = (k.read(&dr.amount::<Water>()), k.parameter(&tg), k.parameter(&sp));
            let v = k.relax(amt, t, s);
            k.finish(v, bd.every_mode(), cls)
        });
        bd.transfer(Transfer::new(&dr, fl));
        b.add(bd.finish());
        b.compile()
    })
    .unwrap();
    let mut p_z = ParameterPacket::periodic(cycle(1));
    p_z.within(admission_tolerance());
    syn_r(&mut p_z, "bd.speed", 1e-3);
    p_z.start(lumen(ids_z[0]), measure::<Water>(1.0), NOTE).unwrap();
    let am_id = AnchorId::new("fixture.alpha_mean");
    p_z.anchor(snap_a::<Water>(
        am_id,
        lumen(ids_z[0]),
        AnchorStatistic::CycleMean,
        10.0,
    ))
    .unwrap();
    p_z.calibrated(
        ParameterKey::new("bd.target"),
        Binding::Body,
        measure::<Water>(0.0),
        am_id,
    )
    .unwrap();
    let l_z = b_z
        .lens(vec![ChannelSpec::new(GAUGE, lumen(ids_z[0]))], count(SECOND))
        .unwrap();
    let sys_z = init_at(&b_z, p_z, empty_port(), Some(&l_z));
    let ws_z = sys_z.workspace();
    assert!(
        sys_z
            .solve(
                &ws_z,
                &sys_z.linearize(&ws_z).unwrap(),
                &sys_z.evaluate(&ws_z).unwrap()
            )
            .is_ok()
    );
    assert!(matches!(
        sys_z
            .admit(
                ws_z,
                MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new())
            )
            .err(),
        Some(InitializationFailure::Inconsistent { .. })
    ));

    let mut p_hi = case.packet_without_fit();
    p_hi.anchor(case.mean_anchor(MEAN, case.a(), 51.5048)).unwrap();
    p_hi.calibrated(E, NETWORK, measure::<Elastance>(GUESS), MEAN)
        .unwrap();
    assert!(admit_solved(case.body(), p_hi, port(0..1), &cr, &case.lens, &ms).is_ok());

    let v_k6 = solve_ns_closure(
        NsClosure::KneeCubic,
        &[("ns.a", 1e-6), ("ns.d", 1e-6), ("ns.r", 1.0)],
        &[("reading", 2.0)],
        None,
    );
    assert!((v_k6 - 1.0).abs() <= 1e-9);
    let _ = solve_ns_closure(
        NsClosure::LogShift,
        &[("ns.c", 15.99998)],
        &[("reading", 1.0)],
        None,
    );
    let _ = solve_ns_closure(
        NsClosure::SharpBump3,
        &[
            ("ns.c1", 0.1),
            ("ns.r", 1.0),
            ("ns.cln", 15.99998),
            ("ns.ucut", 1e-11),
            ("ns.kcut", 1e15),
            ("ns.bz", 0.2),
            ("ns.kz", 2e12),
            ("ns.cz", 1.01),
        ],
        &[("reading_x", 2.0), ("reading_y", 1.0), ("reading_z", 1.01)],
        Some(3e12),
    );
    let _ = solve_ns_closure(
        NsClosure::Logistic2,
        &[("ns.r", 1.0), ("ns.b", 0.05), ("ns.k", 6e11), ("ns.c", 1.01)],
        &[("reading_x", 1.0 + 2e-11), ("reading_y", 1.01)],
        None,
    );
    let _ = solve_ns_closure(
        NsClosure::SimpleCubic,
        &[("ns.a", 2.0), ("ns.d", 2.0)],
        &[("reading", 1.6)],
        None,
    );
}
