//! A synthetic pacemaker beside a closed store, for what a cycle's interval stage must hold whatever its order.

use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_validate::*;

mod dense;

const SECOND: u64 = 1_000_000_000;
const HEAT: &str = "heat";
const GAUGE: &str = "a synthetic gauge";
const NOTE: &str = "synthetic";
const WORK: f64 = 6.0;
const WALL: f64 = 2.0;
const HEAT_SPEED: f64 = 0.5;
const HEAT_SCALE: f64 = 1.0;
const RATE: AnchorId = AnchorId::new("synthetic.rate");

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn count(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).expect("not zero")
}
fn hi(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn name(local: &'static str) -> LawName {
    LawName { owner: "CV", local }
}
fn key(local: &'static str) -> ParameterKey {
    ParameterKey::new(local)
}
fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(key(k), Binding::Body, m::<U>(v), NOTE).expect("once");
}

#[derive(Clone, Copy)]
enum Clock {
    Timed,
    Sampled,
    Unpaced,
}

struct Pacemaker {
    body: CompiledBody,
    root: SiteId,
}

fn pacemaker() -> Result<Pacemaker, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", Position::new(m(0.0), m(0.0), m(0.0)));
    let mut schema = Schema::new(map.finish()?)?;
    schema.pool::<Energy>(root.id(), Space::Elastic)?;
    schema.pool::<Energy>(root.id(), Space::Thermal)?;
    schema.boundary::<Energy>(HEAT, BoundaryDirection::OutOfBody, root.id(), Space::Thermal)?;
    let body = assemble(schema, |mut body| {
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let wave = RateClass::new(RateBand::Wave, SECOND)?;
        let [sys, dia] = cv.modes("rhythm", ["systole", "diastole"]);
        let phase = cv.state::<Dimensionless>("phase", Admissible::finite());
        let drive = cv.state::<Dimensionless>("drive", Admissible::positive());
        let rate = cv.algebraic::<Rate<Dimensionless>>("rate", Admissible::positive());
        let gain = cv.parameter::<Rate<Dimensionless>>(key("synthetic.gain"), Admissible::positive());
        let split = cv.parameter::<Dimensionless>(key("synthetic.split"), Admissible::positive());
        let end = cv.parameter::<Dimensionless>(key("synthetic.end"), Admissible::positive());
        let targets = ["synthetic.systole-target", "synthetic.diastole-target"]
            .map(|l| cv.parameter::<Dimensionless>(key(l), Admissible::positive()));
        let speeds = ["synthetic.systole-speed", "synthetic.diastole-speed"]
            .map(|l| cv.parameter::<Rate<Dimensionless>>(key(l), Admissible::positive()));
        let store = ports.dissipation(&mut cv);
        let wall = cv.parameter::<Energy>(key("synthetic.wall"), Admissible::positive());
        let paced = cv.kernel(|mut k| {
            let (row, g, d) = (k.algebraic(&rate), k.parameter(&gain), k.state(&drive));
            let (held, w) = (k.read(&store.amount::<Energy>()), k.parameter(&wall));
            let sh = k.divide(held, w);
            let sh = k.as_dimension::<_, Dimensionless>(sh);
            let gd = k.scale(g, d);
            let val = k.scale(gd, sh);
            let res = k.subtract(row, val);
            k.finish(res, cv.every_mode(), wave)
        });
        cv.residual(&rate, paced);
        let running = cv.kernel(|mut k| {
            let v = k.algebraic(&rate);
            k.finish(v, cv.every_mode(), wave)
        });
        cv.memory_rate(&phase, running);
        for ((mode, target), speed) in [&sys, &dia].into_iter().zip(&targets).zip(&speeds) {
            let rel = cv.kernel(|mut k| {
                let (t, c, s) = (k.parameter(target), k.state(&drive), k.parameter(speed));
                let v = k.relax(t, c, s);
                k.finish(v, mode.only(), wave)
            });
            cv.memory_rate(&drive, rel);
        }
        for (mode, thr, tr, rst) in [
            (&sys, &split, sys.to(&dia)?, false),
            (&dia, &end, dia.to(&sys)?, true),
        ] {
            let past = cv.kernel(|mut k| {
                let (now, t) = (k.state(&phase), k.parameter(thr));
                let gap = k.subtract(now, t);
                k.finish(gap, mode.only(), wave)
            });
            let g = Guard::new(past, Crossing::Rising, tr);
            cv.event(if rst { g.resetting(&phase) } else { g });
        }
        let power = cv.algebraic::<Rate<Energy>>("power", Admissible::finite());
        let closing = cv.kernel(|mut k| {
            let (held, w) = (k.read(&store.amount::<Energy>()), k.parameter(&wall));
            let gap = k.subtract(held, w);
            k.finish(gap, cv.every_mode(), wave)
        });
        cv.closes(&power, closing);
        let shedding = cv.kernel(|mut k| {
            let v = k.algebraic(&power);
            k.finish(v, cv.every_mode(), wave)
        });
        cv.transfer(Transfer::new(&store, shedding));
        let work = cv.parameter::<Rate<Energy>>(key("synthetic.work"), Admissible::positive());
        let paid = ports.wall_work(&mut cv);
        let working = cv.kernel(|mut k| {
            let v = k.parameter(&work);
            k.finish(v, sys.only(), wave)
        });
        cv.transfer(Transfer::new(&paid, working));
        let resting = cv.kernel(|mut k| {
            let v = k.zero::<Rate<Energy>>();
            k.finish(v, dia.only(), wave)
        });
        cv.transfer(Transfer::new(&paid, resting));
        body.add(cv.finish());

        let (mut laws, ports) = body.boundary()?.parts();
        let heat = ports.route::<Energy>(HEAT)?.route;
        let loss = laws.parameter::<Rate<Dimensionless>>(key("synthetic.heat-speed"), Admissible::positive());
        let scale = laws.parameter::<Energy>(key("synthetic.heat-scale"), Admissible::positive());
        let leaving = laws.kernel(|mut k| {
            let (held, z, pace) = (k.read(&heat.amount::<Energy>()), k.zero(), k.parameter(&loss));
            let val = k.relax(held, z, pace);
            let (held2, sc) = (k.read(&heat.amount::<Energy>()), k.parameter(&scale));
            let sh = k.divide(held2, sc);
            let sh = k.as_dimension::<_, Dimensionless>(sh);
            let out = k.scale(val, sh);
            k.finish(out, laws.every_mode(), wave)
        });
        laws.transfer(Transfer::new(&heat, leaving));
        body.add(laws.finish());
        body.compile()
    })?;
    Ok(Pacemaker {
        body,
        root: root.id(),
    })
}

impl Pacemaker {
    fn store(&self, space: Space) -> RowKind {
        RowKind::Amount {
            site: self.root,
            space,
            species: Species::Energy,
        }
    }
    fn row(&self, kind: RowKind) -> RowId {
        self.body
            .rows()
            .iter()
            .find(|r| r.kind() == kind)
            .expect("row")
            .id()
    }
    fn rate(&self) -> RowKind {
        RowKind::Algebraic(name("rate").into())
    }
    fn lens(&self, n: u32, clock: Clock) -> ObservationLens {
        let ch = ChannelSpec::new(GAUGE, self.rate());
        let ch = match clock {
            Clock::Timed => ch.time_averaged(count(SECOND)),
            Clock::Sampled | Clock::Unpaced => ch.averaged(count(u64::from(n))),
        };
        self.body
            .lens(vec![ch], count(SECOND / u64::from(n)))
            .expect("lens")
    }
    fn packet(&self, n: u32, targets: [f64; 2], clock: Clock, end: f64) -> ParameterPacket<SyntheticFixture> {
        let nz = NonZeroU32::new(n).expect("nz");
        let cyc = Cycle::new(count(SECOND), nz).expect("even");
        let cyc = match clock {
            Clock::Unpaced => cyc,
            Clock::Timed | Clock::Sampled => cyc.paced(name("phase").into(), RATE),
        };
        let mut p = ParameterPacket::periodic(cyc);
        p.within(admission_tolerance());
        for (l, v) in [
            ("synthetic.split", 0.25),
            ("synthetic.end", end),
            ("synthetic.systole-target", targets[0]),
            ("synthetic.diastole-target", targets[1]),
        ] {
            syn::<Dimensionless>(&mut p, l, v);
        }
        for (l, v) in [
            ("synthetic.systole-speed", 2.0),
            ("synthetic.diastole-speed", 5.0),
            ("synthetic.heat-speed", HEAT_SPEED),
        ] {
            syn::<Rate<Dimensionless>>(&mut p, l, v);
        }
        syn::<Energy>(&mut p, "synthetic.heat-scale", HEAT_SCALE);
        syn::<Energy>(&mut p, "synthetic.wall", WALL);
        syn::<Rate<Energy>>(&mut p, "synthetic.work", WORK);
        let stat = match clock {
            Clock::Timed => AnchorStatistic::CycleTimeMean,
            Clock::Sampled | Clock::Unpaced => AnchorStatistic::CycleMean,
        };
        let snap = Snapshot::new(self.rate(), GAUGE, stat, m::<Rate<Dimensionless>>(1.0));
        p.anchor(Synthetic::new(RATE, snap, NOTE)).expect("once");
        let g = m::<Rate<Dimensionless>>(1.0);
        p.calibrated(key("synthetic.gain"), Binding::Body, g, RATE)
            .expect("once");
        for (sp, v) in [(Space::Elastic, WALL), (Space::Thermal, 2.0)] {
            p.start(self.store(sp), m::<Energy>(v), NOTE).expect("once");
        }
        p.start_mode(name("rhythm"), "systole", NOTE).expect("once");
        let guess = |kind| match kind {
            RowKind::Memory(s) if s.law == name("drive") => targets[1],
            RowKind::Memory(_) => 0.0,
            _ => 1.0,
        };
        p.start_rest(&self.body, guess, NOTE).expect("rest");
        p
    }
    fn swept(&self, n: u32, lens: &ObservationLens) -> (InitializationSystem<'_>, AdmissionWorkspace) {
        let params = self
            .body
            .bind(self.packet(n, [1.0, 1.0], Clock::Timed, 1.0))
            .expect("bound");
        let port = BoundaryPort::new(Vec::new()).expect("empty");
        let req = InitializationRequest::at(SimTime::from_ns(0)).reading(lens);
        let sys = self.body.initialization(params, port, req).expect("sys");
        let mut ws = sys.workspace();
        let (phase, pts) = (
            self.row(RowKind::Memory(name("phase").into())).index(),
            sys.points(),
        );
        for pt in 0..pts {
            let end = if pt == 0 { 1.0 } else { pt as f64 / pts as f64 };
            let (ep, ip) = (ws.endpoint(pt).start + phase, ws.interior(pt).start + phase);
            ws.unknowns_mut()[ep] = end;
            ws.unknowns_mut()[ip] = end - 2.0 / (3.0 * pts as f64);
        }
        for _ in 0..2 * pts {
            if !sys.sweep(&mut ws).expect("sweep") {
                break;
            }
        }
        (sys, ws)
    }
    fn admitted(
        &self,
        n: u32,
        targets: [f64; 2],
        clock: Clock,
        end: f64,
        rows: &[RowKind],
    ) -> Result<(Vec<f64>, Vec<LocatedCrossing>), InitializationFailure> {
        let core = ReferenceIntegrator::new(SECOND / u64::from(n));
        let (store, lens) = (MemoryStore::default(), self.lens(n, clock));
        let pkt = self.packet(n, targets, clock, end);
        let adm = admit_solved(
            &self.body,
            pkt,
            BoundaryPort::new(Vec::new())?,
            &core,
            &lens,
            &store,
        )?;
        let st = adm.session.record().accepted();
        let vals = rows.iter().map(|&k| hi(st.value(self.row(k)))).collect();
        Ok((vals, adm.provenance.crossings().to_vec()))
    }
}

#[test]
fn a_closed_store_sheds_its_work_at_the_start_on_any_ring() {
    let pm = pacemaker().expect("body");
    let rows = [RowKind::Algebraic(name("power").into()), pm.store(Space::Elastic)];
    for n in [4, 8] {
        let (vals, _) = pm
            .admitted(n, [1.0, 1.0], Clock::Timed, 1.0, &rows)
            .expect("start");
        assert!(vals[0].abs() < 1e-9 * WORK && (vals[1] - WALL).abs() < 1e-9 * WALL);
    }
}

#[test]
fn a_varying_clock_is_paced_by_its_time_mean_and_refused_by_a_sampled_one() {
    let (pm, rows) = (
        pacemaker().expect("body"),
        [RowKind::Memory(name("phase").into())],
    );
    let exp = InitializationFailure::Admission(AdmissionError::PeriodAnchor { anchor: RATE });
    assert_eq!(
        pm.admitted(8, [1.5, 1.0], Clock::Sampled, 1.0, &rows).err(),
        Some(exp)
    );
    assert_eq!(
        pm.admitted(8, [1.5, 1.0], Clock::Timed, 1.0, &rows)
            .expect("ok")
            .0,
        [0.0]
    );
}

#[test]
fn a_clock_whose_anchor_does_not_reach_its_threshold_in_one_period_is_refused() {
    let (pm, rows) = (
        pacemaker().expect("body"),
        [RowKind::Memory(name("phase").into())],
    );
    let exp = InitializationFailure::Admission(AdmissionError::PeriodMismatch { anchor: RATE });
    assert_eq!(
        pm.admitted(8, [1.0, 1.0], Clock::Timed, 0.9, &rows).err(),
        Some(exp)
    );
}

#[test]
fn an_autonomous_beat_no_clock_paces_is_refused() {
    let (pm, rows) = (
        pacemaker().expect("body"),
        [RowKind::Memory(name("phase").into())],
    );
    let err = pm.admitted(8, [1.5, 1.0], Clock::Unpaced, 1.0, &rows).err();
    assert_eq!(err, Some(InitializationFailure::Unpaced));
}

#[test]
fn the_end_of_systole_is_located_where_the_phase_reaches_it() {
    let (pm, rows) = (
        pacemaker().expect("body"),
        [RowKind::Memory(name("phase").into())],
    );
    let (phase, cs) = pm
        .admitted(5, [1.0, 1.0], Clock::Timed, 1.0, &rows)
        .expect("start");
    assert_eq!((&phase[..], cs.len()), (&[0.0][..], 1));
    assert_eq!((cs[0].leaves, cs[0].enters), ("systole", "diastole"));
    assert!((hi(Compensated::of(&cs[0].at())) - 0.25).abs() < 1e-9);
}

#[test]
fn energys_end_rows_sum_to_its_stage_weighted_boundary_flow() {
    let pm = pacemaker().expect("body");
    for n in [2, 4] {
        let lens = pm.lens(n, Clock::Timed);
        let (sys, mut ws) = pm.swept(n, &lens);
        for (slot, u) in ws.unknowns_mut().iter_mut().enumerate() {
            *u += 1e-3 * ((slot * 7 % 11) as f64 - 5.0);
        }
        dense::cross_check(&sys, &mut ws, &format!("{n} intervals"));
    }
    let lens = pm.lens(4, Clock::Timed);
    let (sys, mut ws) = pm.swept(4, &lens);
    let held = ws.unknowns_mut().to_vec();
    let rows = [Space::Elastic, Space::Thermal].map(|s| pm.row(pm.store(s)).index());
    let summed = |w: &AdmissionWorkspace| -> f64 {
        let res = sys.evaluate(w).expect("eval");
        (0..sys.points())
            .flat_map(|pt| rows.map(|r| w.endpoint(pt).start + r))
            .map(|s| res[s])
            .sum()
    };
    let before = summed(&ws);
    for (stage, weight) in [(0, 0.75), (1, 0.25)] {
        let mut moved = ws.clone();
        moved.unknowns_mut().copy_from_slice(&held);
        let mut heat = 0.0;
        for pt in 0..sys.points() {
            let slot = [moved.interior(pt), moved.endpoint(pt)][stage].start + rows[1];
            let was = held[slot];
            moved.unknowns_mut()[slot] = was + 1.0;
            heat += 0.25 * weight * HEAT_SPEED * ((was + 1.0) * (was + 1.0) - was * was) / HEAT_SCALE;
        }
        let change = summed(&moved) - before;
        assert!((change - heat).abs() < 1e-12 * (1.0 + heat.abs()));
    }
}

#[test]
fn a_guard_that_reaches_zero_on_a_knot_fires_on_that_knot() {
    let pm = pacemaker().expect("body");
    let rows = [pm.store(Space::Thermal)];
    let thermal = |n| {
        let (held, cs) = pm.admitted(n, [1.0, 1.0], Clock::Timed, 1.0, &rows).expect("adm");
        (held[0], cs.len())
    };
    let ((on_knot, none), (inside, one)) = (thermal(8), thermal(5));
    assert_eq!((none, one), (0, 1));
    assert!((on_knot - inside).abs() < 1e-2 * inside);
}
