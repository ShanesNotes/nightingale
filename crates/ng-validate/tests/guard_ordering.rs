use core::cell::Cell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const ABOVE: usize = 0;
const BELOW: usize = 1;

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
    p.synthetic(ParameterKey::new(k), Binding::Body, m::<U>(v), "synthetic")
        .unwrap();
}
fn ns(local: &'static str) -> LawName {
    LawName { owner: "NS", local }
}

struct Counted {
    core: ReferenceIntegrator,
    solves: Cell<u64>,
    first_trial_ns: Cell<Option<u64>>,
}
impl CoupledSolver for Counted {
    fn resolution(&self) -> DeclaredResolution {
        self.core.resolution()
    }
    fn next_step(&self, acc: AcceptedStateView<'_>) -> u64 {
        self.core.next_step(acc)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if self.solves.get() == 1 {
            self.first_trial_ns.set(Some(t.length_ns()));
        }
        self.solves.set(self.solves.get() + 1);
        self.core.solve(p, t)
    }
}

#[derive(Clone, Copy)]
enum Gap {
    Straight(f64),
    Quartic,
}

struct Landed {
    at_ns: u64,
    modes: Vec<usize>,
    solves: u64,
    first_trial_ns: Option<u64>,
}

fn first_step(first: Gap, second: Gap) -> Landed {
    first_step_with_quartic(first, second, 1.1, 0.1)
}

fn first_step_with_quartic(first: Gap, second: Gap, coeff: f64, off: f64) -> Landed {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", Position::new(m(0.0), m(0.0), m(0.0)));
    let body = assemble(Schema::new(map.finish().unwrap()).unwrap(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("x", Admissible::finite());
        let slope = laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("slope"), Admissible::finite());
        let class = RateClass::new(RateBand::Wave, SECOND)?;
        let rate = laws.kernel(|mut k| {
            let v = k.parameter(&slope);
            k.finish(v, laws.every_mode(), class)
        });
        laws.memory_rate(&x, rate);
        for (nm, gap) in [("first", first), ("second", second)] {
            let [above, below] = laws.modes(nm, ["above", "below"]);
            let zero = match gap {
                Gap::Straight(_) => {
                    let thr = laws.parameter::<Dimensionless>(ParameterKey::new(nm), Admissible::finite());
                    laws.kernel(|mut k| {
                        let (v, t) = (k.state(&x), k.parameter(&thr));
                        let g = k.subtract(v, t);
                        k.finish(g, below.only(), class)
                    })
                }
                Gap::Quartic => {
                    let one = laws.parameter::<Dimensionless>(ParameterKey::new("one"), Admissible::finite());
                    let cf = laws
                        .parameter::<Dimensionless>(ParameterKey::new("coefficient"), Admissible::finite());
                    let of =
                        laws.parameter::<Dimensionless>(ParameterKey::new("offset"), Admissible::finite());
                    laws.kernel(|mut k| {
                        let (v, o, c, f) =
                            (k.state(&x), k.parameter(&one), k.parameter(&cf), k.parameter(&of));
                        let sh = k.add(v, o);
                        let sq = k.scale(sh, sh);
                        let q4 = k.scale(sq, sq);
                        let rs = k.scale(q4, c);
                        let g = k.subtract(rs, f);
                        k.finish(g, below.only(), class)
                    })
                }
            };
            laws.event(Guard::new(zero, Crossing::Rising, below.to(&above)?));
        }
        body.add(laws.finish());
        body.compile()
    })
    .unwrap();
    let mut pkt = ParameterPacket::new();
    syn::<Rate<Dimensionless>>(&mut pkt, "slope", 1.0);
    for (nm, gap) in [("first", first), ("second", second)] {
        match gap {
            Gap::Straight(t) => syn::<Dimensionless>(&mut pkt, nm, t),
            Gap::Quartic => {
                for (k, v) in [("one", 1.0), ("coefficient", coeff), ("offset", off)] {
                    syn::<Dimensionless>(&mut pkt, k, v);
                }
            }
        }
    }
    pkt.start(
        RowKind::Memory(ns("x").into()),
        m::<Dimensionless>(-1.0),
        "synthetic",
    )
    .unwrap();
    for mode in ["first", "second"] {
        pkt.start_mode(ns(mode), "below", "synthetic").unwrap();
    }
    let floor = NonZeroU64::new(SECOND / 1000).unwrap();
    let core = Counted {
        core: ReferenceIntegrator::new(SECOND).with_floor(floor),
        solves: Cell::new(0),
        first_trial_ns: Cell::new(None),
    };
    let store = MemoryStore::default();
    let sess = admit_fixture(&body, pkt, BoundaryPort::new(Vec::new()).unwrap(), &core, &store).unwrap();
    core.solves.set(0);
    let sess = run_until(sess, SimTime::from_ns(1)).unwrap_or_else(|e| panic!("{:?}", e.fault()));
    let acc = sess.record().accepted();
    Landed {
        at_ns: acc.time().nanoseconds(),
        modes: acc.modes().to_vec(),
        solves: core.solves.get(),
        first_trial_ns: core.first_trial_ns.get(),
    }
}

#[test]
fn a_landing_reads_the_guard_that_crossed_first_not_the_first_in_layout_order() {
    let l = first_step(Gap::Straight(-0.05), Gap::Straight(-0.75));
    assert!(l.at_ns.abs_diff(250_000_000) <= 1_000_000 && l.modes == [BELOW, ABOVE] && l.solves <= 3);

    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", Position::new(m(0.0), m(0.0), m(0.0)));
    let body = assemble(Schema::new(map.finish().unwrap()).unwrap(), |mut body| {
        let (mut laws, _) = body.nervous()?.parts();
        let x = laws.state::<Dimensionless>("x", Admissible::finite());
        let sl = laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("slope"), Admissible::finite());
        let rad = laws.parameter::<Dimensionless>(ParameterKey::new("radius squared"), Admissible::finite());
        let late = laws.parameter::<Dimensionless>(ParameterKey::new("late threshold"), Admissible::finite());
        let class = RateClass::new(RateBand::Wave, SECOND)?;
        let rate = laws.kernel(|mut k| {
            let v = k.parameter(&sl);
            k.finish(v, laws.every_mode(), class)
        });
        laws.memory_rate(&x, rate);
        let [before, early, later] = laws.modes("state", ["before", "early", "later"]);
        let pulse = laws.kernel(|mut k| {
            let (a, b, r) = (k.state(&x), k.state(&x), k.parameter(&rad));
            let sq = k.scale(a, b);
            let g = k.subtract(r, sq);
            k.finish(g, before.only(), class)
        });
        laws.event(Guard::new(pulse, Crossing::Rising, before.to(&early)?));
        let endp = laws.kernel(|mut k| {
            let (v, t) = (k.state(&x), k.parameter(&late));
            let g = k.subtract(v, t);
            k.finish(g, before.only(), class)
        });
        laws.event(Guard::new(endp, Crossing::Rising, before.to(&later)?));
        body.add(laws.finish());
        body.compile()
    })
    .unwrap();
    let mut pkt = ParameterPacket::new();
    syn::<Rate<Dimensionless>>(&mut pkt, "slope", 2.0);
    syn::<Dimensionless>(&mut pkt, "radius squared", 0.01);
    syn::<Dimensionless>(&mut pkt, "late threshold", 0.6);
    pkt.start(
        RowKind::Memory(ns("x").into()),
        m::<Dimensionless>(-1.0),
        "synthetic",
    )
    .unwrap();
    pkt.start_mode(ns("state"), "before", "synthetic").unwrap();
    let core = ReferenceIntegrator::new(SECOND).with_floor(NonZeroU64::new(SECOND / 1000).unwrap());
    let store = MemoryStore::default();
    let sess = run_until(
        admit_fixture(&body, pkt, BoundaryPort::new(Vec::new()).unwrap(), &core, &store).unwrap(),
        SimTime::from_ns(1),
    )
    .unwrap_or_else(|e| panic!("{:?}", e.fault()));
    let acc = sess.record().accepted();
    assert!(acc.time().nanoseconds().abs_diff(450_000_000) <= 1_000_000 && acc.modes() == [1]);
}

#[test]
fn two_crossings_inside_the_floor_land_where_layout_order_puts_them() {
    let lf = first_step(Gap::Straight(-0.4997), Gap::Straight(-0.5));
    assert_eq!(
        (lf.at_ns, lf.modes, lf.solves),
        (500_299_999, vec![BELOW, ABOVE], 4)
    );
    let ef = first_step(Gap::Straight(-0.5), Gap::Straight(-0.4997));
    assert_eq!(
        (ef.at_ns, ef.modes, ef.solves),
        (500_500_000, vec![ABOVE, ABOVE], 3)
    );
}

#[test]
fn a_guard_at_its_crossing_at_the_base_lands_one_floor_in() {
    let l = first_step(Gap::Straight(-1.0), Gap::Straight(-0.75));
    assert_eq!((l.at_ns, l.modes, l.solves), (1_000_000, vec![ABOVE, BELOW], 2));
}

#[test]
fn a_curved_gap_that_looked_first_gives_way_to_the_guard_that_crossed_first() {
    let l = first_step(Gap::Quartic, Gap::Straight(-0.7));
    assert!(l.at_ns.abs_diff(300_000_000) <= 1_000_000 && l.modes == [BELOW, ABOVE] && l.solves <= 6);
}

#[test]
fn finite_quartic_gaps_keep_the_first_trial_when_a_later_guard_crosses() {
    let land = |t| first_step_with_quartic(Gap::Quartic, Gap::Straight(t), 1.1e302, 1.0e301);
    let exp = land(0.25).first_trial_ns.expect("crosses");
    assert_eq!(land(-0.25).first_trial_ns, Some(exp));
}
