use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_validate::*;

mod dense;

const SECOND: u64 = 1_000_000_000;
const HALF: u64 = SECOND / 2;
const PULSE: &str = "pulse";
const DRAIN: &str = "drain";
const GAUGE: &str = "a synthetic gauge";
const NOTE: &str = "synthetic";
const HIGH: f64 = 3.0;
const LOW: f64 = 1.0;
const SLOW: f64 = 2.0;
const FAST: f64 = 5.0;
const UP: f64 = 2.2;
const DOWN: f64 = 1.8;
const MIDDLE: f64 = 1.95;
const WIDTH: f64 = 0.1;
const OPENING: f64 = 3.0;
const LEVEL: f64 = 2.0;
const WATER: f64 = 10.0;
const MEAN_Y: AnchorId = AnchorId::new("synthetic.mean-y");

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn count(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).unwrap()
}
fn hi(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn name(local: &'static str) -> LawName {
    LawName {
        owner: "Boundary",
        local,
    }
}
fn key(local: &'static str) -> ParameterKey {
    ParameterKey::new(local)
}
fn history() -> MethodHistory {
    MethodHistory::new(Digest::of_canonical(b"a schema"), at(0), Vec::new())
}

#[derive(Clone, Copy)]
enum Up {
    Stated(f64),
    Fitted { guess: f64, mean: f64 },
}

#[derive(Clone, Copy)]
struct Levels {
    base: f64,
    gain: f64,
}
impl Levels {
    fn of(self, lv: f64) -> f64 {
        self.base + self.gain * lv
    }
}
impl Default for Levels {
    fn default() -> Self {
        Self { base: 0.0, gain: 1.0 }
    }
}

#[derive(Clone, Copy, Default)]
struct Shape {
    valve: bool,
    gate: bool,
    seen: bool,
    seen_stays_set: bool,
    seen_starts_below: bool,
    touch: bool,
    levels: Levels,
}
impl Shape {
    fn valve() -> Self {
        Self {
            valve: true,
            ..Self::default()
        }
    }
}

struct Relaxer {
    body: CompiledBody,
    vessel: SiteId,
}

fn band<'b, 'k>(
    k: &mut Kernel<'b, 'k, Boundary>,
    y: &StateSlot<'b, Boundary, Rate<Water>>,
    middle: &Parameter<'b, Boundary, Rate<Water>>,
) -> Expr<'b, 'k, Boundary, Rate<Water>> {
    let (now, c1, c2, now2) = (k.state(y), k.parameter(middle), k.parameter(middle), k.state(y));
    let (above, below) = (k.subtract(now, c1), k.subtract(c2, now2));
    let z = k.zero();
    k.smooth_max(above, below, z)
}

fn follow<'b>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    flag: &'static str,
    modes: [&Mode<'b, Boundary>; 2],
    one: &Parameter<'b, Boundary, Dimensionless>,
    opening: &Parameter<'b, Boundary, Rate<Dimensionless>>,
    cls: RateClass,
) {
    let held = laws.state::<Dimensionless>(flag, Admissible::finite());
    for (mode, set) in [(modes[0], false), (modes[1], true)] {
        let r = laws.kernel(|mut k| {
            let tgt = if set { k.parameter(one) } else { k.zero() };
            let (cur, sp) = (k.state(&held), k.parameter(opening));
            let v = k.relax(tgt, cur, sp);
            k.finish(v, mode.only(), cls)
        });
        laws.memory_rate(&held, r);
    }
}

fn pulse_drain_schema() -> Result<(Schema, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()).id();
    map.contain(root, vessel);
    let mut sc = Schema::new(map.finish()?)?;
    sc.boundary::<Water>(PULSE, BoundaryDirection::IntoBody, vessel, Space::Lumen)?;
    sc.boundary::<Water>(DRAIN, BoundaryDirection::OutOfBody, vessel, Space::Lumen)?;
    Ok((sc, vessel))
}

fn wire_pulse_drain<'b>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    cls: RateClass,
) -> Result<ReadPort<'b, Boundary, Rate<Water>>, AdmissionError> {
    for r in [PULSE, DRAIN] {
        let BoundaryRoute { route, drive } = ports.route::<Water>(r)?;
        let rate = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&route, rate));
    }
    Ok(ports.route::<Water>(PULSE)?.drive)
}

fn relaxer(shape: Shape) -> Result<Relaxer, AdmissionError> {
    let (sc, vessel) = pulse_drain_schema()?;
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let cls = RateClass::new(RateBand::Wave, SECOND)?;
        let pulse = wire_pulse_drain(&mut laws, &ports, cls)?;
        let y = laws.state::<Rate<Water>>("y", Admissible::finite());
        let one = laws.parameter::<Dimensionless>(key("synthetic.one"), Admissible::positive());
        let slow = laws.parameter::<Rate<Dimensionless>>(key("synthetic.slow"), Admissible::positive());
        if shape.valve {
            let fast = laws.parameter::<Rate<Dimensionless>>(key("synthetic.fast"), Admissible::positive());
            let up = laws.parameter::<Rate<Water>>(key("synthetic.up"), Admissible::positive());
            let down = laws.parameter::<Rate<Water>>(key("synthetic.down"), Admissible::positive());
            let sc_p = laws.parameter::<Dimensionless>(key("synthetic.guard-scale"), Admissible::positive());
            let [slowly, fastly] = laws.modes("valve", ["slow", "fast"]);
            for (mode, sp) in [(&slowly, &slow), (&fastly, &fast)] {
                let r = laws.kernel(|mut k| {
                    let (t, c, s) = (k.read(&pulse), k.state(&y), k.parameter(sp));
                    let v = k.relax(t, c, s);
                    k.finish(v, mode.only(), cls)
                });
                laws.memory_rate(&y, r);
            }
            let rising = laws.kernel(|mut k| {
                let (n, u, s) = (k.state(&y), k.parameter(&up), k.parameter(&sc_p));
                let g = k.subtract(n, u);
                let g = k.scale(g, s);
                k.finish(g, slowly.only(), cls)
            });
            laws.event(Guard::new(rising, Crossing::Rising, slowly.to(&fastly)?));
            let falling = laws.kernel(|mut k| {
                let (n, d) = (k.state(&y), k.parameter(&down));
                let g = k.subtract(n, d);
                k.finish(g, fastly.only(), cls)
            });
            laws.event(Guard::new(falling, Crossing::Falling, fastly.to(&slowly)?));
            let mark = laws.algebraic::<Rate<Water>>("mark", Admissible::finite());
            let marking = laws.kernel(|mut k| {
                let (rw, u, n) = (k.algebraic(&mark), k.parameter(&up), k.state(&y));
                let sm = k.add(n, u);
                let res = k.subtract(rw, sm);
                k.finish(res, laws.every_mode(), cls)
            });
            laws.residual(&mark, marking);
        } else {
            let r = laws.kernel(|mut k| {
                let (t, c, s) = (k.read(&pulse), k.state(&y), k.parameter(&slow));
                let v = k.relax(t, c, s);
                k.finish(v, laws.every_mode(), cls)
            });
            laws.memory_rate(&y, r);
        }
        let middle = laws.parameter::<Rate<Water>>(key("synthetic.middle"), Admissible::positive());
        let width = laws.parameter::<Rate<Water>>(key("synthetic.width"), Admissible::positive());
        let opening = laws.parameter::<Rate<Dimensionless>>(key("synthetic.opening"), Admissible::positive());
        if shape.gate {
            let [shut, open] = laws.modes("gate", ["shut", "open"]);
            for (from, to, inward) in [(&shut, &open, true), (&open, &shut, false)] {
                let g = laws.kernel(|mut k| {
                    let off = band(&mut k, &y, &middle);
                    let w = k.parameter(&width);
                    let v = if inward {
                        k.subtract(w, off)
                    } else {
                        k.subtract(off, w)
                    };
                    k.finish(v, from.only(), cls)
                });
                laws.event(Guard::new(g, Crossing::Rising, from.to(to)?));
            }
            follow(&mut laws, "z", [&shut, &open], &one, &opening, cls);
        }
        if shape.seen {
            let lv = laws.parameter::<Rate<Water>>(key("synthetic.level"), Admissible::positive());
            let [below, above] = laws.modes("seen", ["below", "above"]);
            let over = laws.kernel(|mut k| {
                let (n, l) = (k.read(&pulse), k.parameter(&lv));
                let g = k.subtract(n, l);
                k.finish(g, below.only(), cls)
            });
            laws.event(Guard::new(over, Crossing::Rising, below.to(&above)?));
            let under = laws.kernel(|mut k| {
                let (n, l) = (k.read(&pulse), k.parameter(&lv));
                let g = k.subtract(n, l);
                k.finish(g, above.only(), cls)
            });
            if !shape.seen_stays_set {
                laws.event(Guard::new(under, Crossing::Falling, above.to(&below)?));
            }
            follow(&mut laws, "u", [&below, &above], &one, &opening, cls);
        }
        if shape.touch {
            let [apart, met] = laws.modes("touch", ["apart", "met"]);
            let touching = laws.kernel(|mut k| {
                let off = band(&mut k, &y, &middle);
                let z = k.zero();
                let g = k.subtract(z, off);
                k.finish(g, apart.only(), cls)
            });
            laws.event(Guard::new(touching, Crossing::Rising, apart.to(&met)?));
            let leaving = laws.kernel(|mut k| {
                let off = band(&mut k, &y, &middle);
                let w = k.parameter(&width);
                let g = k.subtract(off, w);
                k.finish(g, met.only(), cls)
            });
            laws.event(Guard::new(leaving, Crossing::Rising, met.to(&apart)?));
        }
        b.add(laws.finish());
        b.compile()
    })?;
    Ok(Relaxer { body, vessel })
}

fn port_at(cycles: u64, levels: Levels) -> BoundaryPort {
    let mut evs = Vec::new();
    let mk = |tag: &[u8], boundary: &'static str, f: u64, t: u64, rate: f64| {
        let d = WaterDelivery {
            boundary,
            amount: measure(rate * (t - f) as f64 / SECOND as f64),
            ends: at(t),
        };
        BoundaryEvent::new(
            InputId::new(Digest::of_canonical(tag)),
            at(f),
            BoundaryInput::Water(d),
        )
    };
    for c in 0..cycles {
        let st = c * SECOND;
        for (bd, tg) in [(PULSE, b'p'), (DRAIN, b'd')] {
            evs.push(mk(&[tg, b'h', c as u8], bd, st, st + HALF, levels.of(HIGH)));
            evs.push(mk(
                &[tg, b'l', c as u8],
                bd,
                st + HALF,
                st + SECOND,
                levels.of(LOW),
            ));
        }
    }
    BoundaryPort::new(evs).unwrap()
}

fn port(cycles: u64) -> BoundaryPort {
    port_at(cycles, Levels::default())
}

impl Relaxer {
    fn row(&self, kind: RowKind) -> RowId {
        self.body.rows().iter().find(|r| r.kind() == kind).unwrap().id()
    }
    fn mark() -> RowKind {
        RowKind::Algebraic(name("mark").into())
    }
    fn memory(local: &'static str) -> RowKind {
        RowKind::Memory(name(local).into())
    }
    fn lumen(&self) -> RowKind {
        RowKind::Amount {
            site: self.vessel,
            space: Space::Lumen,
            species: Species::Water,
        }
    }
    fn lens(&self, ivs: u32) -> ObservationLens {
        let ch = ChannelSpec::new(GAUGE, Self::memory("y")).averaged(count(u64::from(ivs)));
        self.body.lens(vec![ch], count(SECOND / u64::from(ivs))).unwrap()
    }
    fn packet(&self, ivs: u32, shape: Shape, scale: f64) -> ParameterPacket<SyntheticFixture> {
        self.packet_up(ivs, shape, scale, Up::Stated(UP))
    }
    fn packet_up(&self, ivs: u32, shape: Shape, scale: f64, up: Up) -> ParameterPacket<SyntheticFixture> {
        let mut p =
            ParameterPacket::periodic(Cycle::new(count(SECOND), NonZeroU32::new(ivs).unwrap()).unwrap());
        p.within(admission_tolerance());
        fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
            p.synthetic(key(k), Binding::Body, measure::<U>(v), NOTE).unwrap();
        }
        syn::<Rate<Dimensionless>>(&mut p, "synthetic.slow", SLOW);
        if shape.gate || shape.touch {
            syn::<Rate<Water>>(&mut p, "synthetic.middle", MIDDLE);
            syn::<Rate<Water>>(&mut p, "synthetic.width", WIDTH);
        }
        if shape.gate || shape.seen {
            syn::<Rate<Dimensionless>>(&mut p, "synthetic.opening", OPENING);
            syn::<Dimensionless>(&mut p, "synthetic.one", 1.0);
        }
        if shape.valve {
            syn::<Rate<Dimensionless>>(&mut p, "synthetic.fast", FAST);
            syn::<Rate<Water>>(&mut p, "synthetic.down", shape.levels.of(DOWN));
            syn::<Dimensionless>(&mut p, "synthetic.guard-scale", scale);
        }
        match up {
            Up::Stated(v) if shape.valve => syn::<Rate<Water>>(&mut p, "synthetic.up", shape.levels.of(v)),
            Up::Stated(_) => {}
            Up::Fitted { guess, mean } => {
                let rd = Snapshot::new(
                    Self::mark(),
                    GAUGE,
                    AnchorStatistic::CycleTimeMean,
                    measure::<Rate<Water>>(mean),
                );
                p.anchor(Synthetic::new(MEAN_Y, rd, NOTE)).unwrap();
                p.calibrated(
                    key("synthetic.up"),
                    Binding::Body,
                    measure::<Rate<Water>>(guess),
                    MEAN_Y,
                )
                .unwrap();
            }
        }
        if shape.seen {
            syn::<Rate<Water>>(&mut p, "synthetic.level", LEVEL);
        }
        p.start(self.lumen(), measure::<Water>(WATER), NOTE).unwrap();
        let sn = if shape.seen_starts_below { "below" } else { "above" };
        for (on, var, val) in [
            (shape.valve, "valve", "slow"),
            (shape.gate, "gate", "shut"),
            (shape.seen, "seen", sn),
            (shape.touch, "touch", "apart"),
        ] {
            if on {
                p.start_mode(name(var), val, NOTE).unwrap();
            }
        }
        p.start_rest(
            &self.body,
            |k| match k {
                RowKind::Memory(sl) if sl.law == name("y") => shape.levels.of(2.0),
                _ => 0.5,
            },
            NOTE,
        )
        .unwrap();
        p
    }
    fn admission(
        &self,
        ivs: u32,
        shape: Shape,
        scale: f64,
        rows: &[RowKind],
    ) -> Result<(Vec<f64>, Vec<f64>), InitializationFailure> {
        let (core, store, lens) = (
            ReferenceIntegrator::new(SECOND / u64::from(ivs)),
            MemoryStore::default(),
            self.lens(ivs),
        );
        let adm = admit_solved(
            &self.body,
            self.packet(ivs, shape, scale),
            port_at(2, shape.levels),
            &core,
            &lens,
            &store,
        )?;
        let st = adm.session.record().accepted();
        let rd = rows.iter().map(|&k| hi(st.value(self.row(k)))).collect();
        let cr = adm
            .provenance
            .crossings()
            .iter()
            .map(|c| hi(Compensated::of(&c.at())))
            .collect();
        Ok((rd, cr))
    }
    fn admitted(
        &self,
        ivs: u32,
        shape: Shape,
        scale: f64,
        rows: &[RowKind],
    ) -> Result<Vec<f64>, InitializationFailure> {
        Ok(self.admission(ivs, shape, scale, rows)?.0)
    }
    fn system(&self, ivs: u32, packet: ParameterPacket<SyntheticFixture>) -> InitializationSystem<'_> {
        let mut chs = vec![
            ChannelSpec::new(GAUGE, Self::memory("y")).time_averaged(count(SECOND)),
            ChannelSpec::new(GAUGE, Self::memory("y")).averaged(count(u64::from(ivs))),
        ];
        if self.body.rows().iter().any(|r| r.kind() == Self::mark()) {
            chs.push(ChannelSpec::new(GAUGE, Self::mark()).time_averaged(count(SECOND)));
        }
        let lens = self.body.lens(chs, count(SECOND / u64::from(ivs))).unwrap();
        let req = InitializationRequest::at(at(0)).reading(&lens);
        self.body
            .initialization(self.body.bind(packet).unwrap(), port(1), req)
            .unwrap()
    }
}

fn relaxed(x: f64, target: f64, speed: f64, time: f64) -> f64 {
    target + (x - target) * exp(-speed * time)
}

fn bisect(from: f64, to: f64, crossed: impl Fn(f64) -> bool) -> f64 {
    let (mut lo, mut hi) = (from, to);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if crossed(mid) { hi = mid } else { lo = mid }
    }
    0.5 * (lo + hi)
}

fn periodic(map: impl Fn(f64) -> f64) -> f64 {
    let z = map(0.0);
    z / (1.0 - (map(1.0) - z))
}

fn exact_valve() -> (f64, [f64; 2]) {
    let beat = |y0: f64| {
        let rise = bisect(0.0, 0.5, |t| relaxed(y0, HIGH, SLOW, t) >= UP);
        let half = relaxed(UP, HIGH, FAST, 0.5 - rise);
        let fall = bisect(0.5, 1.0, |t| relaxed(half, LOW, FAST, t - 0.5) <= DOWN);
        (relaxed(DOWN, LOW, SLOW, 1.0 - fall), [rise, fall])
    };
    let (mut lo, mut hi) = (LOW, UP - 1e-9);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if beat(mid).0 > mid { lo = mid } else { hi = mid }
    }
    let y0 = 0.5 * (lo + hi);
    (y0, beat(y0).1)
}

fn plain_y(t: f64) -> f64 {
    let y0 = periodic(|y| relaxed(relaxed(y, HIGH, SLOW, 0.5), LOW, SLOW, 0.5));
    if t <= 0.5 {
        relaxed(y0, HIGH, SLOW, t)
    } else {
        relaxed(relaxed(y0, HIGH, SLOW, 0.5), LOW, SLOW, t - 0.5)
    }
}

fn newton(sys: &InitializationSystem<'_>, ws: &mut AdmissionWorkspace) -> bool {
    for _ in 0..16 {
        let res = sys.evaluate(ws).unwrap();
        let mat = sys.linearize(ws).unwrap();
        let corr = sys.solve(ws, &mat, &res).unwrap();
        let still = corr.slots().iter().all(|c| c.abs() < 1e-15);
        if sys.apply(ws, &corr, 1.0) != Applied::Inside {
            return false;
        }
        if still {
            return true;
        }
    }
    false
}

fn reseed(sys: &InitializationSystem<'_>, ws: &mut AdmissionWorkspace) {
    let pts = sys.points();
    for _ in 0..2 {
        for step in 1..=pts {
            let mut at_i = 0;
            while let Some(&leg) = ws.legs_of(step % pts).get(at_i) {
                sys.settle(ws, leg).unwrap();
                sys.seed(ws, leg);
                for _ in 0..8 {
                    let (res, blk) = sys.stage(ws, leg).unwrap();
                    let upd = sys.solve_stage(&blk, &res).unwrap();
                    let sls = ws.leg_slots(leg);
                    for (u, c) in ws.unknowns_mut()[sls].iter_mut().zip(upd) {
                        *u -= c;
                    }
                }
                if sys.relocate(ws, leg).unwrap() == Relocated::Settled {
                    at_i += 1;
                }
            }
        }
    }
}

fn solved_by_hand(sys: &InitializationSystem<'_>) -> (AdmissionWorkspace, u32) {
    let mut ws = sys.workspace();
    for sweeps in 1..=16 {
        let conv = newton(sys, &mut ws);
        if !conv {
            reseed(sys, &mut ws);
        }
        if sys.sweep(&mut ws).unwrap() {
            reseed(sys, &mut ws);
        } else if conv {
            return (ws, sweeps);
        }
    }
    panic!("no settled topology");
}

#[test]
fn a_switch_located_inside_its_interval_keeps_the_cycle_third_order() {
    let shape = Shape::valve();
    let rx = relaxer(shape).unwrap();
    let (exact, _) = exact_valve();
    let rows = [Relaxer::memory("y")];
    let dists: Vec<f64> = [16, 32, 64]
        .into_iter()
        .map(|iv| (rx.admitted(iv, shape, 1.0, &rows).unwrap()[0] - exact).abs())
        .collect();
    assert!(dists[0] > 1e-6 && dists[2] < 2e-6);
    for pair in dists.windows(2) {
        assert!((6.0..10.0).contains(&(pair[0] / pair[1])));
    }
    // Positive guard rescaling moves no start.
    let (s1, s3) = (
        rx.admitted(16, shape, 1.0, &rows).unwrap()[0],
        rx.admitted(16, shape, 3.0, &rows).unwrap()[0],
    );
    assert!((s1 - s3).abs() <= 1e-12 * s1.abs());
}

#[test]
fn two_crossings_between_a_legs_stage_points_are_both_found() {
    let shape = Shape {
        gate: true,
        ..Shape::default()
    };
    let rx = relaxer(shape).unwrap();
    let enter = bisect(0.0, 0.25, |t| (plain_y(t) - MIDDLE).abs() < WIDTH);
    let leave = bisect(enter, 0.5, |t| plain_y(t) >= MIDDLE + WIDTH);
    let back = bisect(0.5, 0.75, |t| (plain_y(t) - MIDDLE).abs() < WIDTH);
    let out = bisect(back, 1.0, |t| plain_y(t) <= MIDDLE - WIDTH);
    assert!(enter > 0.25 / 3.0 && leave < 0.25);
    let exact = periodic(|z0| {
        let s1 = relaxed(z0, 0.0, OPENING, enter);
        let o1 = relaxed(s1, 1.0, OPENING, leave - enter);
        let s2 = relaxed(o1, 0.0, OPENING, back - leave);
        let o2 = relaxed(s2, 1.0, OPENING, out - back);
        relaxed(o2, 0.0, OPENING, 1.0 - out)
    });
    let z = rx.admitted(4, shape, 1.0, &[Relaxer::memory("z")]).unwrap()[0];
    assert!((z - exact).abs() < 2e-3);

    // Guard crossed on a drive edge fires on that edge; grazing guard is refused.
    let seen_sh = Shape {
        seen: true,
        ..Shape::default()
    };
    let s_rx = relaxer(seen_sh).unwrap();
    let u_exact = periodic(|u0| relaxed(relaxed(u0, 1.0, OPENING, 0.5), 0.0, OPENING, 0.5));
    let u_row = s_rx.row(Relaxer::memory("u"));
    let store = MemoryStore::default();
    for (pts, tol) in [(2, 0.05), (8, 0.001)] {
        let (lens, core) = (s_rx.lens(pts), ReferenceIntegrator::new(SECOND / u64::from(pts)));
        for below in [true, false] {
            let sd = Shape {
                seen_starts_below: below,
                ..seen_sh
            };
            let adm = admit_solved(
                &s_rx.body,
                s_rx.packet(pts, sd, 1.0),
                port(2),
                &core,
                &lens,
                &store,
            )
            .unwrap();
            let st = adm.session.record().accepted();
            assert_eq!(st.modes(), &[0]);
            assert!((hi(st.value(u_row)) - u_exact).abs() < tol);
        }
    }
    let touch_sh = Shape {
        touch: true,
        ..Shape::default()
    };
    let t_rx = relaxer(touch_sh).unwrap();
    assert_eq!(
        t_rx.admitted(8, touch_sh, 1.0, &[Relaxer::memory("y")]).err(),
        Some(InitializationFailure::Unresolved {
            variable: name("touch").into(),
        })
    );
}

#[test]
fn a_guard_on_a_swing_far_below_its_level_keeps_both_crossings() {
    let shape = Shape::valve();
    let narrow = Levels {
        base: 1.0,
        gain: 1e-7,
    };
    let rx = relaxer(shape).unwrap();
    let rows = [Relaxer::memory("y")];
    let (plain, located) = rx.admission(16, shape, 1.0, &rows).unwrap();
    let (small, kept) = rx
        .admission(
            16,
            Shape {
                levels: narrow,
                ..shape
            },
            1.0,
            &rows,
        )
        .unwrap();
    assert_eq!((located.len(), kept.len()), (2, 2));
    assert!(((small[0] - narrow.base) / narrow.gain - plain[0]).abs() < 1e-6);
    assert!(kept.iter().zip(&located).all(|(a, w)| (a - w).abs() <= 1e-12 * w));
}

#[test]
fn admit_refuses_a_fixture_solve_from_a_body_with_another_guard() -> Result<(), InitializationFailure> {
    fn solve(
        c: &Relaxer,
        sh: Shape,
    ) -> Result<(InitializationSystem<'_>, AdmissionWorkspace), InitializationFailure> {
        solve_fixture(&c.body, c.packet(16, sh, 1.0), port(1), &c.lens(16), at(0))
    }
    let valve = Shape::valve();
    let src = relaxer(valve)?;
    let (sys, solved) = solve(&src, valve)?;
    sys.admit(solved.clone(), history())?;

    let seen = Shape {
        seen: true,
        seen_stays_set: true,
        ..Shape::default()
    };
    let recv = relaxer(seen)?;
    let (sys, own) = solve(&recv, seen)?;
    sys.admit(own, history())?;
    let (sys, _) = solve(&recv, seen)?;
    assert_eq!(
        sys.admit(solved, history()).err(),
        Some(InitializationFailure::Admission(AdmissionError::ForeignWorkspace))
    );

    // Hand-solved sweep convergence, stage_residuals parity, moved/stale/foreign workspace refusals, and Newton root placement.
    let mk_sys = || src.system(16, src.packet(16, valve, 1.0));
    let s0 = mk_sys();
    let (mut ws, sweeps) = solved_by_hand(&s0);
    assert!(sweeps <= 6 && ws.crossing_count() == 2 && s0.sweep(&mut ws) == Ok(false));
    let (_, [rise, fall]) = exact_valve();
    for (c, ex) in s0.crossings(&ws).iter().zip([rise, fall]) {
        assert!((hi(Compensated::of(&c.at())) - ex).abs() < 1e-4);
    }

    let times = |w: &AdmissionWorkspace| -> Vec<f64> {
        s0.crossings(w)
            .iter()
            .map(|c| hi(Compensated::of(&c.at())))
            .collect()
    };
    let mut nudged = ws.clone();
    let fits = nudged.fitted_slots().start;
    for (sl, u) in nudged.unknowns_mut()[..fits].iter_mut().enumerate() {
        *u *= 1.0 + 1e-4 * ((sl * 7 % 11) as f64 - 5.0) / 5.0;
    }
    let bits = |rs: &[f64]| rs.iter().map(|r| r.to_bits()).collect::<Vec<_>>();
    let mut legs = 0;
    for pt in 0..s0.points() {
        for leg in nudged.legs_of(pt) {
            let (whole, _) = s0.stage(&nudged, leg).unwrap();
            assert_eq!(bits(&s0.stage_residuals(&nudged, leg).unwrap()), bits(&whole));
            legs += 1;
        }
    }
    assert_eq!(legs, s0.points() + nudged.crossing_count());
    let other_up = src.system(16, src.packet_up(16, valve, 1.0, Up::Stated(UP + 0.05)));
    assert_eq!(
        other_up.stage_residuals(&nudged, nudged.legs_of(0)[0]),
        Err(InitializationFailure::Admission(AdmissionError::ForeignWorkspace))
    );

    let mut swept = nudged.clone();
    assert_eq!((s0.sweep(&mut swept), times(&swept)), (Ok(false), times(&ws)));
    assert!(newton(&s0, &mut nudged));
    for (b, p) in times(&nudged).into_iter().zip(times(&ws)) {
        assert!((b - p).abs() < 1e-12);
    }

    let mut moved = ws.clone();
    moved.shift_crossing(0, measure::<Time>(1e-4)).unwrap();
    assert!(matches!(
        mk_sys().admit(moved, history()).err(),
        Some(InitializationFailure::Inconsistent { .. })
    ));

    let stale_sys = mk_sys();
    let mut stale = stale_sys.workspace();
    assert!(newton(&stale_sys, &mut stale));
    assert!(matches!(
        stale_sys.admit(stale, history()).err(),
        Some(InitializationFailure::GuardSweep { .. })
    ));

    assert_eq!(
        other_up.admit(ws.clone(), history()).err(),
        Some(InitializationFailure::Admission(AdmissionError::ForeignWorkspace))
    );
    assert!(s0.admit(ws, history()).is_ok());
    Ok(())
}

#[test]
fn a_time_mean_channel_integrates_the_accepted_steps_and_a_sampled_one_does_not() {
    let shape = Shape::valve();
    let rx = relaxer(shape).unwrap();
    let row = Relaxer::memory("y");
    let chs = vec![
        ChannelSpec::new(GAUGE, row).time_averaged(count(SECOND)),
        ChannelSpec::new(GAUGE, row).averaged(count(4)),
    ];
    let lens = rx.body.lens(chs, count(SECOND / 4)).unwrap();
    let (core, store) = (ReferenceIntegrator::new(SECOND / 1_000), MemoryStore::default());
    let mut s = admit_solved(&rx.body, rx.packet(32, shape, 1.0), port(3), &core, &lens, &store)
        .unwrap()
        .session;
    let mut obs = ng_observe::Observer::new(&lens, ObservationSeed::new([1, 2, 3, 4]));
    let mut means = [Vec::new(), Vec::new()];
    loop {
        for seen in obs.advance(&s.observation(&lens).unwrap()).unwrap() {
            if let ng_observe::ObservedValue::Present(v) = seen.value() {
                means[seen.channel()].push((seen.collected(), hi(v)));
            }
        }
        if s.record().accepted().time() >= at(2 * SECOND) {
            break;
        }
        let mut att = s.step();
        s = loop {
            att = match att {
                ng_record::Step::Accepted(next, _) => break next,
                ng_record::Step::Refused(r) => r.retry(),
                ng_record::Step::Faulted(st) => panic!("{:?}", st.fault()),
            };
        };
    }
    let (y0, [rise, fall]) = exact_valve();
    let piece = |f: f64, tgt: f64, sp: f64, t: f64| tgt * t + (f - tgt) * (1.0 - exp(-sp * t)) / sp;
    let half = relaxed(UP, HIGH, FAST, 0.5 - rise);
    let exact = piece(y0, HIGH, SLOW, rise)
        + piece(UP, HIGH, FAST, 0.5 - rise)
        + piece(half, LOW, FAST, fall - 0.5)
        + piece(DOWN, LOW, SLOW, 1.0 - fall);
    assert_eq!(
        means[0].iter().map(|&(t, _)| t).collect::<Vec<_>>(),
        [at(SECOND), at(2 * SECOND)]
    );
    for &(_, m) in &means[0] {
        assert!((m - exact).abs() < 2e-3);
    }
    let sampled = means[1].iter().find(|&&(t, _)| t == at(SECOND)).unwrap().1;
    assert!((sampled - exact).abs() > 1e-2);
}

#[test]
fn the_last_window_a_channel_is_given_is_the_one_it_reads() {
    let rx = relaxer(Shape::default()).unwrap();
    let row = Relaxer::memory("y");
    let dg = |ch| rx.body.lens(vec![ch], count(SECOND / 4)).unwrap().digest();
    let (smp, tm) = (count(4), count(SECOND));
    assert_eq!(
        dg(ChannelSpec::new(GAUGE, row).time_averaged(tm).averaged(smp)),
        dg(ChannelSpec::new(GAUGE, row).averaged(smp))
    );
    assert_eq!(
        dg(ChannelSpec::new(GAUGE, row).averaged(smp).time_averaged(tm)),
        dg(ChannelSpec::new(GAUGE, row).time_averaged(tm))
    );
}

#[test]
fn a_crossing_the_sweep_would_drop_is_refused_under_loose_scales() {
    let shape = Shape::valve();
    let rx = relaxer(shape).unwrap();
    let up = Up::Fitted {
        guess: 2.15,
        mean: UP + 1.88,
    };
    let mut pkt = rx.packet_up(16, shape, 1.0, up);
    pkt.within(ErrorScales::uniform(measure(0.1), measure(0.1)).unwrap());
    let sys = rx.system(16, pkt);
    let (mut ws, _) = solved_by_hand(&sys);
    let fit = ws.fitted_slots().start;
    ws.unknowns_mut()[fit] += 0.1;
    let mut swept = ws.clone();
    assert_eq!(
        (sys.sweep(&mut swept), ws.crossing_count(), swept.crossing_count()),
        (Ok(true), 2, 0)
    );
    assert!(matches!(
        sys.admit(ws, history()).err(),
        Some(InitializationFailure::GuardSweep { .. })
    ));
}

#[test]
fn a_guard_that_reads_a_fit_has_the_slopes_its_differences_give() {
    let shape = Shape::valve();
    let rx = relaxer(shape).unwrap();
    let up = Up::Fitted {
        guess: 2.15,
        mean: UP + 1.88,
    };
    for ivs in [8, 16] {
        let sys = rx.system(ivs, rx.packet_up(ivs, shape, 1.0, up));
        let (mut ws, _) = solved_by_hand(&sys);
        assert_eq!(ws.crossing_count(), 2);
        for (sl, u) in ws.unknowns_mut().iter_mut().enumerate() {
            *u *= 1.0 + 1e-4 * ((sl * 7 % 11) as f64 - 5.0) / 5.0;
        }
        dense::cross_check(&sys, &mut ws, &format!("{ivs} intervals"));
    }
}

#[test]
fn a_kept_ring_move_that_clamps_the_gate_still_admits() {
    let (sc, vessel) = pulse_drain_schema().unwrap();
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let cls = RateClass::new(RateBand::Wave, SECOND)?;
        let pulse = wire_pulse_drain(&mut laws, &ports, cls)?;
        let y = laws.state::<Rate<Water>>("y", Admissible::finite());
        let z = laws.state::<Rate<Water>>("z", Admissible::finite());
        let slow = laws.parameter::<Rate<Dimensionless>>(key("synthetic.slow"), Admissible::positive());
        let opening = laws.parameter::<Rate<Dimensionless>>(key("synthetic.opening"), Admissible::positive());
        let middle = laws.parameter::<Rate<Water>>(key("synthetic.middle"), Admissible::positive());
        let p = laws.parameter::<Dimensionless>(key("synthetic.p"), Admissible::positive());
        let w0 = laws.parameter::<Rate<Water>>(key("synthetic.w0"), Admissible::positive());
        let ws = laws.parameter::<Rate<Water>>(key("synthetic.w_slope"), Admissible::positive());
        let u1 = laws.parameter::<Rate<Water>>(key("synthetic.u_one"), Admissible::positive());
        let bp = laws.parameter::<Dimensionless>(key("synthetic.b"), Admissible::positive());
        let kp = laws.parameter::<Dimensionless>(key("synthetic.k"), Admissible::positive());
        let cp = laws.parameter::<Dimensionless>(key("synthetic.c"), Admissible::positive());
        let r_y = laws.kernel(|mut k| {
            let (t, c, s) = (k.read(&pulse), k.state(&y), k.parameter(&slow));
            let v = k.relax(t, c, s);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.memory_rate(&y, r_y);
        let [shut, open] = laws.modes("gate", ["shut", "open"]);
        let z_shut = laws.kernel(|mut k| {
            let (zr, c, s) = (k.zero(), k.state(&z), k.parameter(&opening));
            let v = k.relax(zr, c, s);
            k.finish(v, shut.only(), cls)
        });
        laws.memory_rate(&z, z_shut);
        let z_open = laws.kernel(|mut k| {
            let (ny, pv, cv, kv, bv, u1v) = (
                k.state(&y),
                k.parameter(&p),
                k.parameter(&cp),
                k.parameter(&kp),
                k.parameter(&bp),
                k.parameter(&u1),
            );
            let df = k.subtract(pv, cv);
            let arg = k.scale(df, kv);
            let sig = k.logistic(arg);
            let bmp = k.scale(bv, sig);
            let sm = k.add(pv, bmp);
            let scd = k.scale(u1v, sm);
            let tgt = k.add(ny, scd);
            let (c, s) = (k.state(&z), k.parameter(&opening));
            let v = k.relax(tgt, c, s);
            k.finish(v, open.only(), cls)
        });
        laws.memory_rate(&z, z_open);
        for (from, to, inward) in [(&shut, &open, true), (&open, &shut, false)] {
            let g = laws.kernel(|mut k| {
                let off = band(&mut k, &y, &middle);
                let (pv, w0v, wsv) = (k.parameter(&p), k.parameter(&w0), k.parameter(&ws));
                let sh = k.scale(wsv, pv);
                let w = k.subtract(w0v, sh);
                let v = if inward {
                    k.subtract(w, off)
                } else {
                    k.subtract(off, w)
                };
                k.finish(v, from.only(), cls)
            });
            laws.event(Guard::new(g, Crossing::Rising, from.to(to)?));
        }
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();

    let (ivs, z_row) = (4_u32, RowKind::Memory(name("z").into()));
    let lumen = RowKind::Amount {
        site: vessel,
        space: Space::Lumen,
        species: Species::Water,
    };
    let lens = body
        .lens(
            vec![ChannelSpec::new(GAUGE, z_row).time_averaged(count(SECOND))],
            count(SECOND / u64::from(ivs)),
        )
        .unwrap();
    let mut pkt = ParameterPacket::<SyntheticFixture>::periodic(
        Cycle::new(count(SECOND), NonZeroU32::new(ivs).unwrap()).unwrap(),
    );
    pkt.within(admission_tolerance());
    for (k, v) in [("synthetic.slow", SLOW), ("synthetic.opening", 2.0)] {
        pkt.synthetic(key(k), Binding::Body, measure::<Rate<Dimensionless>>(v), NOTE)
            .unwrap();
    }
    for (k, v) in [
        ("synthetic.middle", 2.0),
        ("synthetic.w0", 0.17),
        ("synthetic.w_slope", 0.12),
        ("synthetic.u_one", 10.0),
    ] {
        pkt.synthetic(key(k), Binding::Body, measure::<Rate<Water>>(v), NOTE)
            .unwrap();
    }
    for (k, v) in [("synthetic.b", 4.0), ("synthetic.k", 100.0), ("synthetic.c", 1.0)] {
        pkt.synthetic(key(k), Binding::Body, measure::<Dimensionless>(v), NOTE)
            .unwrap();
    }
    pkt.row_scale(z_row, measure::<Rate<Water>>(200.0)).unwrap();
    pkt.start(lumen, measure::<Water>(WATER), NOTE).unwrap();
    pkt.start_mode(name("gate"), "shut", NOTE).unwrap();
    pkt.start_rest(
        &body,
        |k| match k {
            RowKind::Memory(sl) if sl.law == name("y") => 2.0,
            _ => 0.5,
        },
        NOTE,
    )
    .unwrap();
    let anc = AnchorId::new("synthetic.mean-z");
    let snap = Snapshot::new(
        z_row,
        GAUGE,
        AnchorStatistic::CycleTimeMean,
        measure::<Rate<Water>>(4.0),
    );
    pkt.anchor(Synthetic::new(anc, snap, NOTE)).unwrap();
    pkt.calibrated(
        key("synthetic.p"),
        Binding::Body,
        measure::<Dimensionless>(0.6),
        anc,
    )
    .unwrap();
    let (core, store) = (
        ReferenceIntegrator::new(SECOND / u64::from(ivs)),
        MemoryStore::default(),
    );
    assert!(admit_solved(&body, pkt, port(2), &core, &lens, &store).is_ok());
}

#[test]
fn a_kept_ring_move_between_the_noise_and_twice_it_is_made_again_fresh() {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", origin());
    let sc = Schema::new(map.finish().unwrap()).unwrap();
    let body = assemble(sc, |mut b| {
        let (mut laws, _) = b.boundary()?.parts();
        let x = laws.algebraic::<Dimensionless>("x", Admissible::finite());
        let y = laws.algebraic::<Dimensionless>("y", Admissible::finite());
        let curve = laws.parameter::<Dimensionless>(key("synthetic.curve"), Admissible::positive());
        let root = laws.parameter::<Dimensionless>(key("synthetic.root"), Admissible::finite());
        let near = laws.parameter::<Dimensionless>(key("synthetic.near"), Admissible::positive());
        let steep = laws.parameter::<Dimensionless>(key("synthetic.steepness"), Admissible::positive());
        let base = laws.parameter::<Dimensionless>(key("synthetic.base"), Admissible::finite());
        let cls = RateClass::new(RateBand::Reflex, SECOND)?;
        let cx = laws.kernel(|mut k| {
            let (at_x, aim, bt) = (k.algebraic(&x), k.parameter(&root), k.parameter(&curve));
            let off = k.subtract(at_x, aim);
            let sq = k.scale(off, off);
            let bnd = k.scale(bt, sq);
            let res = k.add(off, bnd);
            k.finish(res, laws.every_mode(), cls)
        });
        laws.residual(&x, cx);
        let cy = laws.kernel(|mut k| {
            let (at_x, aim, wn, sh, cur, lv) = (
                k.algebraic(&x),
                k.parameter(&root),
                k.parameter(&near),
                k.parameter(&steep),
                k.algebraic(&y),
                k.parameter(&base),
            );
            let off = k.subtract(at_x, aim);
            let gap = k.subtract(wn, off);
            let arg = k.scale(sh, gap);
            let sw = k.logistic(arg);
            let lft = k.subtract(cur, lv);
            let res = k.add(lft, sw);
            k.finish(res, laws.every_mode(), cls)
        });
        laws.residual(&y, cy);
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();

    let (x, y) = (
        RowKind::Algebraic(name("x").into()),
        RowKind::Algebraic(name("y").into()),
    );
    let mut pkt = ParameterPacket::<SyntheticFixture>::new();
    pkt.within(admission_tolerance());
    for (k, v) in [
        ("synthetic.curve", 0.35),
        ("synthetic.root", 1.0),
        ("synthetic.near", 5e-12),
        ("synthetic.steepness", 1e15),
        ("synthetic.base", 2.0),
    ] {
        pkt.synthetic(key(k), Binding::Body, measure::<Dimensionless>(v), NOTE)
            .unwrap();
    }
    pkt.start(x, measure::<Dimensionless>(2.0), NOTE).unwrap();
    pkt.start(y, measure::<Dimensionless>(2.0), NOTE).unwrap();
    pkt.row_scale(y, measure::<Dimensionless>(3e12)).unwrap();
    let (lens, core, store) = (
        body.lens(Vec::new(), count(SECOND)).unwrap(),
        ReferenceIntegrator::new(SECOND),
        MemoryStore::default(),
    );
    let adm = admit_solved(
        &body,
        pkt,
        BoundaryPort::new(Vec::new()).unwrap(),
        &core,
        &lens,
        &store,
    )
    .unwrap();
    let st = adm.session.record().accepted();
    let rd = |kind| hi(st.value(body.rows().iter().find(|r| r.kind() == kind).unwrap().id()));
    assert!((rd(x) - 1.0).abs() <= 1e-9 && (rd(y) - 1.0).abs() <= 1e-9);
}
