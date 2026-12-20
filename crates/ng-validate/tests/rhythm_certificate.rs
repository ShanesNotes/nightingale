mod certificate_oracle;

use certificate_oracle::{Ledger, certified};
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{ConservationView, HistorySeal};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const STEP: u64 = 250 * MILLISECOND;
const LENGTH: u64 = 10 * SECOND;
const WIDEST: u64 = 15 * SECOND;
const LOOSE: f64 = 1e9;
const SWING: f64 = 32.0;
const NOTE: &str = "synthetic";
const OXYGEN: &str = "oxygen";
const BREATH: &str = "breath";
const CARBON: &str = "carbon";
const CARBON_OXYGEN: &str = "carbon's oxygen";
const NITROGEN: &str = "nitrogen";
const VASOPRESSIN: &str = "vasopressin";

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn named(local: &'static str) -> LawName {
    LawName {
        owner: "Boundary",
        local,
    }
}
fn clock() -> Slot {
    Slot::from(named("phase"))
}
fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}
fn iv(from: u64, to: u64) -> Interval {
    Interval::new(at(from), at(to)).unwrap()
}
fn hi(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}

fn leaking<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    route_name: &'static str,
    [drift_k, leak_k]: [&'static str; 2],
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(route_name)?.route;
    let drift = laws.parameter::<Rate<Q>>(ParameterKey::new(drift_k), Admissible::finite());
    let leak = laws.parameter::<Rate<Q>>(ParameterKey::new(leak_k), Admissible::finite());
    let rate = laws.kernel(|mut k| {
        let (d, l, g) = (k.parameter(&drift), k.parameter(&leak), k.room_humidity());
        let lk = k.scale(l, g);
        let v = k.add(d, lk);
        k.finish(v, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn breathing(declares: bool) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()).id();
    let bed = map.site::<CapillaryBed>("bed", origin()).id();
    map.contain(root, vessel);
    map.contain(root, bed);
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let mut sc = Schema::new(map.finish()?)?;
    for sp in [Space::Plasma, Space::Cells, Space::Lumen] {
        sc.leave_out(sp, "interstitium alone");
    }
    let ist = Space::Interstitium;
    sc.carry::<Glucose, CapillaryBed>(ist);
    sc.carry::<Oxygen, CapillaryBed>(ist);
    sc.carry::<CarbonDioxide, CapillaryBed>(ist);
    sc.carry::<NitrogenGas, CapillaryBed>(Space::Gas);
    sc.carry::<Vasopressin, CapillaryBed>(ist);
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    sc.energy_content::<Glucose>(measure(1_000.0))?;
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    sc.boundary::<Oxygen>(OXYGEN, into, bed, ist)?;
    sc.boundary::<Oxygen>(BREATH, into, bed, ist)?;
    sc.boundary::<CarbonDioxide>(CARBON, into, bed, ist)?;
    sc.boundary::<Oxygen>(CARBON_OXYGEN, out, bed, ist)?;
    sc.boundary::<NitrogenGas>(NITROGEN, into, bed, Space::Gas)?;
    sc.boundary::<Vasopressin>(VASOPRESSIN, into, bed, ist)?;
    let cls = RateClass::new(RateBand::Wave, 3_600 * SECOND)?;
    assemble(sc, |mut b| {
        let held = HeldDeclaration::<Metabolism>::new(Vec::new(), Vec::new(), NOTE);
        let (mut mt, _) = b.hold(held)?.parts();
        let props = Proportions::<Glucose>::using(ist)
            .uses::<Oxygen, 6>(ist)
            .makes::<CarbonDioxide, 6>(ist)
            .makes::<Water, 6>(ist)
            .energy_into(Space::Thermal);
        let brn = mt.reaction::<CapillaryBed, Glucose, _>("burn", props);
        let sp = mt.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
            ParameterKey::new("mt.burn-speed"),
            Admissible::nonnegative(),
        );
        let fuel = brn.amount::<Glucose>();
        let r_brn = mt.site_kernel(|mut k| {
            let (f, z, s) = (k.at_site(&fuel), k.zero(), k.site_parameter(&sp));
            let r = k.relax(f, z, s);
            k.finish(r, mt.every_mode(), cls)
        });
        mt.react_at(&brn, r_brn);
        b.add(mt.finish());

        let (mut laws, ports) = b.boundary()?.parts();
        let key = ParameterKey::new;
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let pace = laws.parameter::<Rate<Dimensionless>>(key("bd.pace"), Admissible::positive());
        let run = laws.kernel(|mut k| {
            let (p, m) = (k.parameter(&pace), k.room_air_speed());
            let v = k.scale(p, m);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.memory_rate(&phase, run);
        let thr = laws.parameter::<Dimensionless>(key("bd.threshold"), Admissible::positive());
        let [tick, tock] = laws.modes("beat", ["tick", "tock"]);
        for (from, to) in [(&tick, &tock), (&tock, &tick)] {
            let past = laws.kernel(|mut k| {
                let (n, t) = (k.state(&phase), k.parameter(&thr));
                let g = k.subtract(n, t);
                k.finish(g, from.only(), cls)
            });
            laws.event(Guard::new(past, Crossing::Rising, from.to(to)?).resetting(&phase));
        }
        if declares {
            laws.rhythm(&phase);
        }
        let br_route = ports.route::<Oxygen>(BREATH)?.route;
        let swing = laws.parameter::<Rate<Oxygen>>(key("bd.swing"), Admissible::nonnegative());
        let half = laws.parameter::<Dimensionless>(key("bd.half"), Admissible::positive());
        let swung = laws.kernel(|mut k| {
            let (n, h, s) = (k.state(&phase), k.parameter(&half), k.parameter(&swing));
            let off = k.subtract(n, h);
            let v = k.scale(s, off);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&br_route, swung));
        leaking::<Oxygen>(
            &mut laws,
            &ports,
            OXYGEN,
            ["bd.oxygen-drift", "bd.oxygen-leak"],
            cls,
        )?;
        leaking::<CarbonDioxide>(
            &mut laws,
            &ports,
            CARBON,
            ["bd.carbon-drift", "bd.carbon-leak"],
            cls,
        )?;
        leaking::<Oxygen>(
            &mut laws,
            &ports,
            CARBON_OXYGEN,
            ["bd.carbon-oxygen-drift", "bd.carbon-oxygen-leak"],
            cls,
        )?;
        leaking::<NitrogenGas>(
            &mut laws,
            &ports,
            NITROGEN,
            ["bd.nitrogen-drift", "bd.nitrogen-leak"],
            cls,
        )?;
        leaking::<Vasopressin>(
            &mut laws,
            &ports,
            VASOPRESSIN,
            ["bd.vasopressin-drift", "bd.vasopressin-leak"],
            cls,
        )?;
        b.add(laws.finish());
        b.compile()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Leak {
    Oxygen,
    Carbon,
    Nitrogen,
    Vasopressin,
}
impl Leak {
    const ALL: [Leak; 4] = [Leak::Oxygen, Leak::Carbon, Leak::Nitrogen, Leak::Vasopressin];
    fn book(self) -> Book {
        match self {
            Leak::Oxygen => Book::Element(Element::Oxygen),
            Leak::Carbon => Book::Element(Element::Carbon),
            Leak::Nitrogen => Book::Of(Species::NitrogenGas),
            Leak::Vasopressin => Book::Of(Species::Vasopressin),
        }
    }
    fn sizes(self) -> [f64; 3] {
        match self {
            Leak::Oxygen => [20.0, 12.0, 5.0],
            Leak::Carbon => [9.0, 6.0, 3.0],
            Leak::Nitrogen => [20.0, 7.0, 4.0],
            Leak::Vasopressin => [3e-4, 2e-4, 1e-4],
        }
    }
}

struct Course {
    period: u64,
    leak: Option<(Leak, f64)>,
    leaking: Vec<(u64, u64)>,
    held: Vec<(u64, u64)>,
    end: u64,
}

fn mk_course(
    period: u64,
    leak: Option<(Leak, f64)>,
    leaking: &[(u64, u64)],
    held: &[(u64, u64)],
    end: u64,
) -> Course {
    Course {
        period,
        leak,
        leaking: leaking.to_vec(),
        held: held.to_vec(),
        end,
    }
}

impl Course {
    fn standard(period: u64, leak: Option<(Leak, f64)>) -> Self {
        let h = 20 * SECOND + period / 2;
        mk_course(
            period,
            leak,
            &[(0, 55 * SECOND)],
            &[(h, h + 10_500 * MILLISECOND)],
            55 * SECOND,
        )
    }
    fn packet(&self) -> ParameterPacket<SyntheticFixture> {
        let mut p = ParameterPacket::new();
        let sz = |w: Leak| match self.leak {
            Some((l, s)) if l == w => s,
            _ => 0.0,
        };
        fn syn<U: Dimension>(p: &mut ParameterPacket<SyntheticFixture>, k: &'static str, v: f64) {
            p.synthetic(ParameterKey::new(k), Binding::Body, measure::<U>(v), NOTE)
                .unwrap();
        }
        syn::<Rate<Dimensionless>>(&mut p, "bd.pace", SECOND as f64 / self.period as f64);
        syn::<Dimensionless>(&mut p, "bd.threshold", 1.0);
        syn::<Dimensionless>(&mut p, "bd.half", 0.5);
        syn::<Rate<Oxygen>>(&mut p, "bd.swing", SWING);
        syn::<Rate<Oxygen>>(&mut p, "bd.oxygen-drift", 0.0);
        syn::<Rate<Oxygen>>(&mut p, "bd.oxygen-leak", sz(Leak::Oxygen) / 2.0);
        syn::<Rate<CarbonDioxide>>(&mut p, "bd.carbon-drift", 1.0);
        syn::<Rate<CarbonDioxide>>(&mut p, "bd.carbon-leak", sz(Leak::Carbon));
        syn::<Rate<Oxygen>>(&mut p, "bd.carbon-oxygen-drift", 0.0);
        syn::<Rate<Oxygen>>(&mut p, "bd.carbon-oxygen-leak", sz(Leak::Carbon));
        syn::<Rate<NitrogenGas>>(&mut p, "bd.nitrogen-drift", 1.0);
        syn::<Rate<NitrogenGas>>(&mut p, "bd.nitrogen-leak", sz(Leak::Nitrogen));
        syn::<Rate<Vasopressin>>(&mut p, "bd.vasopressin-drift", 5e-5);
        syn::<Rate<Vasopressin>>(&mut p, "bd.vasopressin-leak", sz(Leak::Vasopressin));
        p.synthetic(
            ParameterKey::new("mt.burn-speed"),
            Binding::Class(Class::CapillaryBed),
            measure::<Rate<Dimensionless>>(0.0),
            NOTE,
        )
        .unwrap();
        let bed = AnatomyBuilder::new().site::<CapillaryBed>("bed", origin()).id();
        let amt = |space, species| RowKind::Amount {
            site: bed,
            space,
            species,
        };
        let ist = Space::Interstitium;
        p.start(amt(ist, Species::Water), measure::<Water>(1_000.0), NOTE)
            .unwrap();
        p.start(amt(ist, Species::Glucose), measure::<Glucose>(10.0), NOTE)
            .unwrap();
        p.start(amt(ist, Species::Oxygen), measure::<Oxygen>(2_000.0), NOTE)
            .unwrap();
        p.start(
            amt(ist, Species::CarbonDioxide),
            measure::<CarbonDioxide>(2_000.0),
            NOTE,
        )
        .unwrap();
        p.start(amt(ist, Species::Vasopressin), measure::<Vasopressin>(1.0), NOTE)
            .unwrap();
        p.start(
            amt(Space::Thermal, Species::Energy),
            measure::<Energy>(1_000.0),
            NOTE,
        )
        .unwrap();
        p.start(
            amt(Space::Gas, Species::NitrogenGas),
            measure::<NitrogenGas>(4_000.0),
            NOTE,
        )
        .unwrap();
        p.start(
            RowKind::Memory(named("phase").into()),
            measure::<Dimensionless>(0.0),
            NOTE,
        )
        .unwrap();
        p.start_mode(named("beat"), "tick", NOTE).unwrap();
        p
    }
    fn events(&self) -> Vec<BoundaryEvent> {
        let mut ts: Vec<u64> = [0]
            .into_iter()
            .chain(self.leaking.iter().chain(&self.held).flat_map(|&(f, t)| [f, t]))
            .filter(|&t| t < self.end)
            .collect();
        ts.sort_unstable();
        ts.dedup();
        let inside = |spans: &[(u64, u64)], t: u64| spans.iter().any(|&(f, e)| (f..e).contains(&t));
        let gate = |open: bool| measure(if open { 1.0 } else { 0.0 });
        ts.into_iter()
            .map(|t| {
                let room = Room {
                    air: measure(307.0),
                    radiant: measure(308.0),
                    humidity: gate(inside(&self.leaking, t)),
                    air_speed: gate(!inside(&self.held, t)),
                    pressure: measure(765.0),
                    oxygen: measure(0.21),
                    carbon_dioxide: measure(0.0),
                    clothing: measure(0.9),
                };
                BoundaryEvent::new(
                    InputId::new(Digest::of_canonical(&t.to_be_bytes())),
                    at(t),
                    BoundaryInput::Room(room),
                )
            })
            .collect()
    }
}

fn running<T>(body: &CompiledBody, course: &Course, look: impl FnOnce(&ConservationView<'_>) -> T) -> T {
    let (core, store) = (ReferenceIntegrator::new(STEP), MemoryStore::default());
    let s = admit_fixture(
        body,
        course.packet(),
        BoundaryPort::new(course.events()).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let s = run_until(s, at(course.end)).ok().unwrap();
    look(&s.conservation())
}

fn fixed(view: &ConservationView<'_>, drift: f64) -> Ledger {
    Ledger::sliding(
        view.basis(),
        LENGTH,
        view.span().unwrap().length_ns(),
        1e-6,
        1e-9,
        drift,
    )
}

fn rates(basis: &ConservedBasis, early: Option<f64>) -> Vec<(QuantityId, f64, Option<f64>)> {
    basis
        .ids()
        .filter_map(|q| {
            let [_, bound, _] = Leak::ALL.into_iter().find(|l| l.book() == q.book())?.sizes();
            Some((q, bound, early.map(|f| f * bound)))
        })
        .collect()
}

fn with(
    rs: &[(QuantityId, f64, Option<f64>)],
    book: Book,
    rate: (f64, Option<f64>),
) -> Vec<(QuantityId, f64, Option<f64>)> {
    rs.iter()
        .map(|&(q, s, st)| {
            if q.book() == book {
                (q, rate.0, rate.1)
            } else {
                (q, s, st)
            }
        })
        .collect()
}

fn quantity(view: &ConservationView<'_>, book: Book) -> QuantityId {
    view.basis().ids().find(|q| q.book() == book).unwrap()
}

fn marks(view: &ConservationView<'_>, q: QuantityId) -> Vec<(u64, f64)> {
    let (rhythm, _) = view.rhythms().next().unwrap();
    let mut segs = view.newest_first().collect::<Result<Vec<_>, _>>().unwrap();
    segs.reverse();
    segs.iter()
        .filter(|s| s.ends_on_edge(rhythm))
        .map(|s| {
            (
                s.interval().end().nanoseconds(),
                hi(s.inventory(q).on(s.interval()).unwrap()[1]),
            )
        })
        .collect()
}

fn edges(view: &ConservationView<'_>) -> Vec<u64> {
    marks(view, view.basis().ids().next().unwrap())
        .into_iter()
        .map(|(e, _)| e)
        .collect()
}

fn steepest(view: &ConservationView<'_>, book: Book) -> f64 {
    let ms = marks(view, quantity(view, book));
    let mut best = 0.0;
    for (i, &(op, b)) in ms.iter().enumerate() {
        for &(cl, a) in &ms[i + 1..] {
            let r = (a - b).abs() * SECOND as f64 / (cl - op) as f64;
            if cl - op >= LENGTH && r > best {
                best = r;
            }
        }
    }
    best
}

fn pair(es: &[u64], settling: u64, len: u64) -> Interval {
    let op = *es.iter().find(|&&e| e >= settling).unwrap();
    let cl = *es.iter().find(|&&e| e >= op + len).unwrap();
    iv(op, cl)
}

fn placements(es: &[u64]) -> [u64; 3] {
    let held = es.windows(2).max_by_key(|p| p[1] - p[0]).unwrap()[0];
    let tail = *es
        .iter()
        .rev()
        .find(|&&op| es.iter().any(|&cl| cl >= op + LENGTH))
        .unwrap();
    [0, held, tail]
}

#[test]
fn a_nitrogen_gas_leak_of_20_a_second_is_refused_between_edges_at_either_pace_and_either_sign() {
    let body = breathing(true).unwrap();
    for leak in Leak::ALL {
        let [old, bound, small] = leak.sizes();
        for period in [2 * SECOND, 4 * SECOND] {
            let honest = running(&body, &Course::standard(period, None), |v| {
                steepest(v, leak.book())
            });
            assert!(old - bound - honest > 0.0 && bound - honest - small > 0.0);
            for sign in [1.0, -1.0] {
                running(&body, &Course::standard(period, Some((leak, sign * old))), |v| {
                    let es = edges(v);
                    for set in placements(&es) {
                        let win = pair(&es, set, LENGTH);
                        let ldg = fixed(v, LOOSE).between_edges(
                            clock(),
                            (set, LENGTH, WIDEST),
                            &rates(v.basis(), None),
                        );
                        let f = certified(v, &ldg).unwrap_err();
                        assert_eq!(
                            (f.check(), f.quantity().map(QuantityId::book), f.window()),
                            (CertificateCheck::EdgeDrift, Some(leak.book()), Some(win))
                        );
                        assert!(hi(f.residual()) > bound * win.length_ns() as f64 / SECOND as f64);
                    }
                    assert!(certified(v, &fixed(v, LOOSE)).is_ok());
                });
                running(
                    &body,
                    &Course::standard(period, Some((leak, sign * small))),
                    |v| {
                        for set in placements(&edges(v)) {
                            let ldg = fixed(v, LOOSE).between_edges(
                                clock(),
                                (set, LENGTH, WIDEST),
                                &rates(v.basis(), None),
                            );
                            let cert = certified(v, &ldg).unwrap();
                            let res = cert
                                .rhythm()
                                .unwrap()
                                .results()
                                .iter()
                                .find(|r| r.quantity().book() == leak.book())
                                .unwrap();
                            assert!(res.change().at_most(res.allowance()));
                        }
                    },
                );
            }
        }
    }

    // Honest swing fails tight fixed windows that cut breaths and passes between edges.
    running(&body, &Course::standard(4 * SECOND, None), |v| {
        let (tight, o2) = (4.0, Leak::Oxygen.book());
        let drifted = certified(v, &fixed(v, tight * (LENGTH / SECOND) as f64)).unwrap_err();
        assert_eq!(
            (drifted.check(), drifted.quantity().map(QuantityId::book)),
            (CertificateCheck::Drift, Some(o2))
        );
        let rated = with(&rates(v.basis(), None), o2, (tight, None));
        let cert = certified(
            v,
            &fixed(v, LOOSE).between_edges(clock(), (0, LENGTH, WIDEST), &rated),
        )
        .unwrap();
        let res = cert
            .rhythm()
            .unwrap()
            .results()
            .iter()
            .find(|r| r.quantity().book() == o2)
            .unwrap();
        assert!(res.change().at_most(res.allowance()));
    });
}

#[test]
fn two_openings_that_mature_on_one_edge_are_each_judged_and_only_the_older_refuses_a_leak_it_alone_holds() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        4 * SECOND,
        Some((Leak::Nitrogen, 100.0)),
        &[(5 * SECOND, 7 * SECOND)],
        &[(14 * SECOND, 15 * SECOND)],
        30 * SECOND,
    );
    running(&body, &c, |v| {
        let es = edges(v);
        let [e1, e2, e3, e4] = es[..4] else { panic!() };
        assert_eq!([e1, e2, e3, e4], [4, 8, 12, 17].map(|s| s * SECOND));
        let (missed, rated) = (e3 - e1 + 1, rates(v.basis(), None));
        let judged = |s, l| certified(v, &fixed(v, LOOSE).between_edges(clock(), (s, l, WIDEST), &rated));
        let older = judged(e1, missed).unwrap_err();
        assert_eq!(
            (
                older.check(),
                older.quantity().map(QuantityId::book),
                older.window()
            ),
            (
                CertificateCheck::EdgeDrift,
                Some(Leak::Nitrogen.book()),
                Some(iv(e1, e4))
            )
        );
        assert!(judged(e2, missed).is_ok());
        let loose = with(&rated, Leak::Nitrogen.book(), (LOOSE, None));
        let cert = certified(
            v,
            &fixed(v, LOOSE).between_edges(clock(), (e1, missed, WIDEST), &loose),
        )
        .unwrap();
        let wins = es
            .iter()
            .filter(|&&op| op >= e1 && es.iter().any(|&cl| cl >= op + missed))
            .count() as u64;
        assert_eq!(cert.rhythm().unwrap().judged(), wins);
        assert_eq!(judged(e1, e3 - e1).unwrap_err().window(), Some(iv(e1, e3)));
    });
}

#[test]
fn an_amount_the_opening_step_books_cancels_and_one_the_closing_step_books_counts_once() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        4 * SECOND,
        Some((Leak::Nitrogen, 400.0)),
        &[(11_750 * MILLISECOND, 12 * SECOND)],
        &[],
        30 * SECOND,
    );
    running(&body, &c, |v| {
        let n2 = quantity(v, Leak::Nitrogen.book());
        let mut segs = v.newest_first().collect::<Result<Vec<_>, _>>().unwrap();
        segs.reverse();
        let rec = |end: u64| {
            let seg = segs.iter().find(|s| s.interval().end() == at(end)).unwrap();
            let pts = seg.inflow(n2).on(seg.interval()).unwrap();
            hi(pts[1].minus(pts[0]))
        };
        assert!(rec(12 * SECOND) > 100.0 && rec(12 * SECOND + STEP) < 1.0);
        let rated = rates(v.basis(), None);
        let judged = |s| {
            certified(
                v,
                &fixed(v, LOOSE).between_edges(clock(), (s, 8 * SECOND, WIDEST), &rated),
            )
        };
        let cnt = judged(0).unwrap_err();
        assert_eq!(
            (cnt.check(), cnt.quantity(), cnt.window()),
            (
                CertificateCheck::EdgeDrift,
                Some(n2),
                Some(iv(4 * SECOND, 12 * SECOND))
            )
        );
        assert_eq!(
            judged(12 * SECOND).unwrap().rhythm().unwrap().widest(),
            iv(0, 4 * SECOND)
        );
    });
}

#[test]
fn a_window_takes_the_rate_of_the_stretch_its_opening_edge_is_in() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        2 * SECOND,
        Some((Leak::Nitrogen, 5.0)),
        &[(0, 25 * SECOND)],
        &[],
        25 * SECOND,
    );
    running(&body, &c, |v| {
        let rated = with(
            &rates(v.basis(), Some(1.0)),
            Leak::Nitrogen.book(),
            (4.0, Some(8.0)),
        );
        let f = certified(
            v,
            &fixed(v, LOOSE).between_edges(clock(), (9 * SECOND, LENGTH, WIDEST), &rated),
        )
        .unwrap_err();
        assert_eq!(
            (f.check(), f.window()),
            (CertificateCheck::EdgeDrift, Some(iv(10 * SECOND, 20 * SECOND)))
        );
    });
}

#[test]
fn a_windows_allowance_is_its_rate_times_its_whole_seconds_and_its_part_second() {
    let body = breathing(true).unwrap();
    running(&body, &Course::standard(4 * SECOND, None), |v| {
        let held = pair(&edges(v), 20 * SECOND, LENGTH);
        assert_eq!(held, iv(20 * SECOND, 34_500 * MILLISECOND));
        let n2 = Leak::Nitrogen.book();
        let judged = |r| {
            let rated = with(&rates(v.basis(), None), n2, (r, None));
            certified(
                v,
                &fixed(v, LOOSE).between_edges(clock(), (0, LENGTH, WIDEST), &rated),
            )
        };
        let (drift, len) = (steepest(v, n2), held.length_ns() as f64 / SECOND as f64);
        assert!(1.02 * len - drift * len > 0.0 && drift * len - 1.02 * 14.0 > 0.0);
        assert!(judged(1.02).is_ok());
        let f = judged(0.98).unwrap_err();
        assert_eq!(
            (f.check(), f.quantity().map(QuantityId::book)),
            (CertificateCheck::EdgeDrift, Some(n2))
        );
    });
}

#[test]
fn an_empty_rate_list_opens_no_window_before_the_settling_time() {
    let body = breathing(true).unwrap();
    running(&body, &Course::standard(4 * SECOND, None), |v| {
        let es = edges(v);
        let (first, last, sp) = (
            *es.first().unwrap(),
            *es.last().unwrap(),
            v.span().unwrap().length_ns(),
        );
        let judged = |s| {
            let c = certified(
                v,
                &fixed(v, LOOSE).between_edges(clock(), (s, last - first, sp), &[]),
            )
            .unwrap();
            let r = c.rhythm().unwrap();
            (r.judged(), r.last_close())
        };
        assert_eq!(judged(first), (1, Some(at(last))));
        assert_eq!(judged(first + 1), (0, None));
    });
}

#[test]
fn the_worst_result_kept_is_the_window_furthest_past_its_allowance_not_the_largest_change() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        2 * SECOND,
        Some((Leak::Nitrogen, 5.0)),
        &[(0, 9 * SECOND)],
        &[],
        30 * SECOND,
    );
    running(&body, &c, |v| {
        let (set, n2) = (10 * SECOND, Leak::Nitrogen.book());
        let r0 = rates(v.basis(), Some(1.0));
        let (_, settled, _) = *r0.iter().find(|(q, _, _)| q.book() == n2).unwrap();
        let rated = with(&r0, n2, (settled, Some(1e3)));
        let cert = certified(
            v,
            &fixed(v, LOOSE).between_edges(clock(), (set, LENGTH, WIDEST), &rated),
        )
        .unwrap();
        let kept = cert
            .rhythm()
            .unwrap()
            .results()
            .iter()
            .find(|r| r.quantity().book() == n2)
            .unwrap();
        assert!(kept.window().start() >= at(set));
    });
}

#[test]
fn a_leak_before_the_settling_time_is_judged_only_where_the_policy_states_a_rate_for_that_stretch() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        2 * SECOND,
        Some((Leak::Nitrogen, 50.0)),
        &[(3 * SECOND, 9 * SECOND)],
        &[],
        35 * SECOND,
    );
    running(&body, &c, |v| {
        let judged = |e| {
            certified(
                v,
                &fixed(v, LOOSE).between_edges(clock(), (20 * SECOND, LENGTH, WIDEST), &rates(v.basis(), e)),
            )
        };
        let f = judged(Some(1.0)).unwrap_err();
        assert_eq!(
            (f.check(), f.window()),
            (CertificateCheck::EdgeDrift, Some(iv(2 * SECOND, 12 * SECOND)))
        );
        assert!(judged(None).is_ok());
    });

    // Leaks before the first edge or after the last close belong to fixed windows & coverage.
    let n2 = Some(Leak::Nitrogen.book());
    let early = mk_course(
        4 * SECOND,
        Some((Leak::Nitrogen, 100.0)),
        &[(500 * MILLISECOND, 3_500 * MILLISECOND)],
        &[],
        30 * SECOND,
    );
    running(&body, &early, |v| {
        let rated = rates(v.basis(), None);
        let ldg = |d| fixed(v, d).between_edges(clock(), (0, LENGTH, WIDEST), &rated);
        assert!(certified(v, &ldg(LOOSE)).is_ok());
        let f = certified(v, &ldg(100.0)).unwrap_err();
        assert_eq!(
            (f.check(), f.quantity().map(QuantityId::book), f.window()),
            (CertificateCheck::Drift, n2, Some(iv(0, LENGTH)))
        );
    });
    let late = mk_course(
        4 * SECOND,
        Some((Leak::Nitrogen, 100.0)),
        &[(28 * SECOND, 31 * SECOND)],
        &[(26 * SECOND, 40 * SECOND)],
        40 * SECOND,
    );
    running(&body, &late, |v| {
        let rated = rates(v.basis(), None);
        let ldg = |d, w| fixed(v, d).between_edges(clock(), (0, LENGTH, w), &rated);
        let cert = certified(v, &ldg(LOOSE, 16 * SECOND)).unwrap();
        let (rhy, tail) = (cert.rhythm().unwrap(), iv(24 * SECOND, 40 * SECOND));
        assert_eq!((rhy.last_close(), rhy.widest()), (Some(at(24 * SECOND)), tail));
        let st = certified(v, &ldg(LOOSE, 15 * SECOND)).unwrap_err();
        assert_eq!(
            (st.check(), st.window()),
            (CertificateCheck::RhythmStopped, Some(tail))
        );
        let sn = certified(v, &ldg(100.0, 16 * SECOND)).unwrap_err();
        assert_eq!(
            (sn.check(), sn.quantity().map(QuantityId::book)),
            (CertificateCheck::Drift, n2)
        );
    });
}

#[test]
fn the_tail_runs_from_the_last_close_judged_and_not_from_the_last_edge() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        SECOND,
        None,
        &[],
        &[
            (51_500 * MILLISECOND, 59_500 * MILLISECOND),
            (62_500 * MILLISECOND, 71_500 * MILLISECOND),
        ],
        71_500 * MILLISECOND,
    );
    let (core, store) = (ReferenceIntegrator::new(STEP), MemoryStore::default());
    let s = admit_fixture(
        &body,
        c.packet(),
        BoundaryPort::new(c.events()).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let judged = |v: &ConservationView<'_>, w| {
        certified(
            v,
            &fixed(v, LOOSE).between_edges(clock(), (0, LENGTH, w), &rates(v.basis(), None)),
        )
    };
    let s = run_until(s, at(62 * SECOND)).ok().unwrap();
    let v1 = s.conservation();
    let es = edges(&v1);
    assert_eq!(es[es.len() - 4..], [51, 60, 61, 62].map(|x| x * SECOND));
    let cert1 = judged(&v1, 9 * SECOND).unwrap();
    let r1 = cert1.rhythm().unwrap();
    assert_eq!(
        (r1.last_close().unwrap(), r1.widest()),
        (at(61 * SECOND), iv(51 * SECOND, 60 * SECOND))
    );
    assert_eq!(
        cert1.span().end().nanoseconds() - r1.last_close().unwrap().nanoseconds(),
        SECOND
    );
    let st1 = judged(&v1, 9 * SECOND - 1).unwrap_err();
    assert_eq!(
        (st1.check(), st1.window()),
        (
            CertificateCheck::RhythmStopped,
            Some(iv(51 * SECOND, 60 * SECOND))
        )
    );

    let s = run_until(s, at(c.end)).ok().unwrap();
    let v2 = s.conservation();
    let tail = Some(iv(61 * SECOND, c.end));
    let st2 = judged(&v2, 10 * SECOND).unwrap_err();
    assert_eq!(
        (st2.check(), st2.window()),
        (CertificateCheck::RhythmStopped, tail)
    );
    let r2 = judged(&v2, 10_500 * MILLISECOND)
        .unwrap()
        .rhythm()
        .unwrap()
        .clone();
    assert_eq!(
        (r2.last_close(), Some(r2.widest())),
        (Some(at(61 * SECOND)), tail)
    );
}

#[test]
fn a_run_in_which_no_window_closed_is_one_stretch_from_admission_to_the_head() {
    let body = breathing(true).unwrap();
    let mut c = Course::standard(4 * SECOND, None);
    c.end = running(&body, &c, |v| {
        edges(v).into_iter().find(|&e| e >= LENGTH).unwrap()
    });
    running(&body, &c, |v| {
        let sp = v.span().unwrap();
        let mut ts = vec![sp.start().nanoseconds()];
        ts.extend(edges(v));
        assert_eq!(ts.last().copied(), Some(sp.end().nanoseconds()));
        let w = ts.windows(2).map(|e| e[1] - e[0]).max().unwrap();
        assert!(w < sp.length_ns());
        let judged = |b| {
            certified(
                v,
                &fixed(v, LOOSE).between_edges(clock(), (sp.length_ns(), LENGTH, b), &rates(v.basis(), None)),
            )
        };
        let st = judged(w).unwrap_err();
        assert_eq!(
            (st.check(), st.window()),
            (CertificateCheck::RhythmStopped, Some(sp))
        );
        let r = judged(sp.length_ns()).unwrap().rhythm().unwrap().clone();
        assert_eq!((r.judged(), r.last_close()), (0, None));
    });
}

#[test]
fn fixed_windows_report_the_admission_drift_when_another_quantity_drifts_one_step_later() {
    let body = breathing(true).unwrap();
    let c = mk_course(
        4 * SECOND,
        Some((Leak::Oxygen, 30.0)),
        &[(0, LENGTH)],
        &[(0, 30 * SECOND)],
        30 * SECOND,
    );
    running(&body, &c, |v| {
        let judged = |cov| {
            let f = certified(v, &Ledger::sliding(v.basis(), LENGTH, cov, 1e-6, 1e-9, 4.0)).unwrap_err();
            (f.check(), f.window())
        };
        let first = (CertificateCheck::Drift, Some(iv(0, LENGTH)));
        assert_eq!(judged(LENGTH), first);
        assert_eq!(judged(v.span().unwrap().length_ns()), first);
    });
}

#[test]
fn a_fixed_drift_outranks_a_stopped_rhythm_which_outranks_an_earlier_drift_between_edges() {
    let body = breathing(true).unwrap();
    running(
        &body,
        &Course::standard(4 * SECOND, Some((Leak::Nitrogen, 20.0))),
        |v| {
            let rated = rates(v.basis(), None);
            let failed = |d, w| {
                let f =
                    certified(v, &fixed(v, d).between_edges(clock(), (0, LENGTH, w), &rated)).unwrap_err();
                (f.check(), f.window())
            };
            assert_eq!(
                failed(100.0, 12 * SECOND),
                (CertificateCheck::Drift, Some(iv(0, LENGTH)))
            );
            assert_eq!(
                failed(LOOSE, 12 * SECOND),
                (
                    CertificateCheck::RhythmStopped,
                    Some(iv(20 * SECOND, 34_500 * MILLISECOND))
                )
            );
            let opening = Some(iv(4 * SECOND, 16 * SECOND));
            assert_eq!(failed(LOOSE, WIDEST), (CertificateCheck::EdgeDrift, opening));
            let sp = v.span().unwrap().length_ns();
            let long = Ledger::sliding(v.basis(), 40 * SECOND, sp, 1e-6, 1e-9, LOOSE).between_edges(
                clock(),
                (0, LENGTH, WIDEST),
                &rated,
            );
            let f = certified(v, &long).unwrap_err();
            assert_eq!((f.check(), f.window()), (CertificateCheck::EdgeDrift, opening));
        },
    );
}

#[test]
fn the_fixed_windows_judge_as_they_did_and_the_windows_between_edges_run_to_the_head_past_one_fixed_window() {
    let body = breathing(true).unwrap();
    let mut c = Course::standard(4 * SECOND, Some((Leak::Nitrogen, 20.0)));
    c.leaking = vec![(35 * SECOND, c.end)];
    running(&body, &c, |v| {
        let sp = v.span().unwrap().length_ns();
        let (rated, loose) = (
            rates(v.basis(), None),
            with(&rates(v.basis(), None), Leak::Nitrogen.book(), (LOOSE, None)),
        );
        let fail_tup = |o: Result<Certificate, CertificateFailure>| {
            let f = o.unwrap_err();
            (f.check(), f.quantity(), f.window(), f.residual().bits())
        };
        let parts = |ct: &Certificate| format!("{:?}", (ct.results(), ct.support(), ct.pieces()));
        for cov in [LENGTH, sp] {
            let ldg = |d| Ledger::sliding(v.basis(), LENGTH, cov, 1e-6, 1e-9, d);
            let edg = |d, rs: &[_]| ldg(d).between_edges(clock(), (0, LENGTH, WIDEST), rs);
            assert_eq!(
                parts(&certified(v, &ldg(LOOSE)).unwrap()),
                parts(&certified(v, &edg(LOOSE, &loose)).unwrap())
            );
            assert_eq!(
                fail_tup(certified(v, &ldg(5.0))),
                fail_tup(certified(v, &edg(5.0, &rated)))
            );
        }
        let one = || Ledger::sliding(v.basis(), LENGTH, LENGTH, 1e-6, 1e-9, LOOSE);
        let es = edges(v);
        let before = *es.iter().rev().find(|&&e| e < 35 * SECOND).unwrap();
        let late = certified(v, &one().between_edges(clock(), (0, LENGTH, WIDEST), &rated)).unwrap_err();
        assert_eq!(
            (late.check(), late.window()),
            (CertificateCheck::EdgeDrift, Some(pair(&es, before, LENGTH)))
        );
        let st = certified(v, &one().between_edges(clock(), (0, LENGTH, 12 * SECOND), &rated)).unwrap_err();
        assert_eq!(
            (st.check(), st.window()),
            (
                CertificateCheck::RhythmStopped,
                Some(iv(20 * SECOND, 34_500 * MILLISECOND))
            )
        );
    });
}

#[test]
fn an_edge_drift_carries_the_change_beside_the_allowance_it_passed() {
    let body = breathing(true).unwrap();
    running(
        &body,
        &Course::standard(4 * SECOND, Some((Leak::Nitrogen, 20.0))),
        |v| {
            let n2 = quantity(v, Leak::Nitrogen.book());
            let win = Some(iv(4 * SECOND, 16 * SECOND));
            let mut reps = Vec::new();
            for (rate, allowed) in [(6.0, 72.0), (7.0, 84.0)] {
                let rated = with(&rates(v.basis(), None), n2.book(), (rate, None));
                let f = certified(
                    v,
                    &fixed(v, LOOSE).between_edges(clock(), (0, LENGTH, WIDEST), &rated),
                )
                .unwrap_err();
                assert_eq!(
                    (f.check(), f.quantity(), f.window()),
                    (CertificateCheck::EdgeDrift, Some(n2), win)
                );
                assert_eq!((hi(f.residual()), f.allowance().map(hi)), (252.0, Some(allowed)));
                reps.push((f.residual().bits(), format!("{f:?}")));
            }
            assert_eq!(reps[0].0, reps[1].0);
            assert_ne!(reps[0].1, reps[1].1);
        },
    );
}

#[test]
fn one_policy_resolves_its_clock_where_a_model_declares_it_and_refuses_it_by_name_where_one_does_not() {
    let (decl, undecl) = (breathing(true).unwrap(), breathing(false).unwrap());
    let basis = decl.conserved_basis();
    assert_eq!(basis.digest(), undecl.conserved_basis().digest());
    let c = Course {
        end: 30 * SECOND,
        ..Course::standard(4 * SECOND, None)
    };
    let ldg = || {
        Ledger::sliding(basis, LENGTH, 30 * SECOND, 1e-6, 1e-9, LOOSE).between_edges(
            clock(),
            (0, LENGTH, WIDEST),
            &rates(basis, None),
        )
    };
    running(&decl, &c, |v| {
        let cert = certified(v, &ldg()).unwrap();
        assert_eq!(cert.rhythm().map(|r| r.windows().clock()), Some(clock()));
        let other = Ledger::sliding(basis, LENGTH, 30 * SECOND, 1e-6, 1e-9, LOOSE).between_edges(
            Slot::from(named("other")),
            (0, LENGTH, WIDEST),
            &rates(basis, None),
        );
        assert_eq!(
            certified(v, &other).unwrap_err().check(),
            CertificateCheck::UndeclaredRhythm
        );
    });
    running(&undecl, &c, |v| {
        assert_eq!(
            certified(v, &ldg()).unwrap_err().check(),
            CertificateCheck::UndeclaredRhythm
        );
    });
    let (core, store) = (ReferenceIntegrator::new(STEP), MemoryStore::default());
    let adm = admit_fixture(
        &undecl,
        c.packet(),
        BoundaryPort::new(c.events()).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    assert_eq!(
        certified(&adm.conservation(), &ldg()).unwrap_err().check(),
        CertificateCheck::UndeclaredRhythm
    );
    let case = TwoReservoirs::delivering([600.0, 424.0].map(measure), Vec::new())
        .unwrap()
        .until(at(30 * SECOND));
    let (c2, s2) = (ReferenceIntegrator::new(STEP), MemoryStore::default());
    let s = run_until(case.admit(&c2, &s2).unwrap(), case.end()).ok().unwrap();
    assert_eq!(
        certified(&s.conservation(), &ldg()).unwrap_err().check(),
        CertificateCheck::Coverage
    );
}

#[test]
fn a_fixed_policy_keeps_its_old_digest_and_each_field_of_the_windows_between_edges_moves_it() {
    let body = breathing(true).unwrap();
    let (basis, cov) = (body.conserved_basis(), 20 * SECOND);
    let ldg = || Ledger::sliding(basis, LENGTH, cov, 1e-6, 1e-9, LOOSE);
    let mut bytes = basis.digest().as_bytes().to_vec();
    for n in [0, LENGTH, cov] {
        bytes.extend_from_slice(&n.to_be_bytes());
    }
    for _ in basis.ids() {
        bytes.extend_from_slice(&0_u64.to_be_bytes());
        for v in [1e-6, 1e-9, LOOSE] {
            bytes.extend_from_slice(&v.to_bits().to_be_bytes());
            bytes.extend_from_slice(&0_u64.to_be_bytes());
        }
    }
    assert_eq!(ldg().digest(), Digest::of_canonical(&bytes));
    let rated = rates(basis, None);
    let edg = |cl, w, rs: &[_]| ldg().between_edges(cl, w, rs).digest();
    let wins = (0, LENGTH, WIDEST);
    let (first, set) = (rated[0].0, rated[0].1);
    let eq = |o: usize| [(first, 1.0, None), (rated[o].0, 1.0, None)];
    let bed = AnatomyBuilder::new().site::<CapillaryBed>("bed", origin()).id();
    let elsewhere = Slot {
        at: Context::Site(bed),
        ..clock()
    };
    let digests = [
        ldg().digest(),
        edg(clock(), wins, &rated),
        edg(Slot::from(named("other")), wins, &rated),
        edg(clock(), (SECOND, LENGTH, WIDEST), &rated),
        edg(clock(), (0, LENGTH + 1, WIDEST), &rated),
        edg(clock(), (0, LENGTH, WIDEST + 1), &rated),
        edg(clock(), wins, &with(&rated, first.book(), (set * 2.0, None))),
        edg(clock(), wins, &rates(basis, Some(1.0))),
        edg(clock(), wins, &rated[1..]),
        edg(clock(), wins, &[]),
        edg(clock(), wins, &eq(1)),
        edg(clock(), wins, &eq(2)),
        edg(elsewhere, wins, &rated),
    ];
    for (i, d) in digests.iter().enumerate() {
        assert!(!digests[..i].contains(d));
    }
}

#[test]
fn a_policy_refuses_a_second_clock() {
    let body = breathing(true).unwrap();
    let basis = body.conserved_basis();
    let ew = EdgeWindows::new(clock(), 0, NonZeroU64::new(LENGTH).unwrap(), WIDEST);
    let pol = Ledger::sliding(basis, LENGTH, 20 * SECOND, 1e-6, 1e-9, LOOSE).policy;
    assert_eq!(
        pol.between_edges(ew, Vec::new())
            .unwrap()
            .between_edges(ew, Vec::new())
            .err(),
        Some(AdmissionError::PolicyCoverage)
    );

    // Dimension, basis order, duplicate, and partial settling checks on EdgeRate.
    let n2 = basis.ids().find(|q| q.book() == Leak::Nitrogen.book()).unwrap();
    let vp = basis
        .ids()
        .find(|q| q.book() == Leak::Vasopressin.book())
        .unwrap();
    assert_eq!(
        EdgeRate::new(n2, measure::<Rate<Water>>(1.0), None).err(),
        Some(AdmissionError::QuantityDimension { quantity: n2 })
    );
    let gas = |s: Option<f64>| EdgeRate::new(n2, measure::<Rate<NitrogenGas>>(1.0), s.map(measure)).unwrap();
    let horm = |s: Option<f64>| EdgeRate::new(vp, measure::<Rate<Vasopressin>>(1.0), s.map(measure)).unwrap();
    let judged = |rs: Vec<EdgeRate>| {
        Ledger::sliding(basis, LENGTH, 20 * SECOND, 1e-6, 1e-9, LOOSE)
            .policy
            .between_edges(ew, rs)
            .err()
    };
    let ord = |a: EdgeRate, b: EdgeRate| {
        if n2.index() < vp.index() {
            vec![a, b]
        } else {
            vec![b, a]
        }
    };
    assert_eq!(judged(ord(gas(None), horm(None))), None);
    assert_eq!(judged(ord(gas(Some(2.0)), horm(Some(2.0)))), None);
    let mut rev = ord(gas(None), horm(None));
    rev.reverse();
    for bad in [rev, vec![gas(None), gas(None)], ord(gas(Some(2.0)), horm(None))] {
        assert_eq!(judged(bad), Some(AdmissionError::PolicyCoverage));
    }
}

fn derived(fields: &[(&str, &dyn core::fmt::Debug)], pretty: bool) -> String {
    if pretty {
        let mut out = String::from("Certificate {\n");
        for (n, v) in fields {
            let v = format!("{v:#?}").replace('\n', "\n    ");
            out.push_str(&format!("    {n}: {v},\n"));
        }
        out + "}"
    } else {
        let fs: Vec<String> = fields.iter().map(|(n, v)| format!("{n}: {v:?}")).collect();
        format!("Certificate {{ {} }}", fs.join(", "))
    }
}

#[test]
fn a_certificate_prints_as_its_derive_did_and_adds_its_rhythm_only_where_one_was_judged() {
    let body = breathing(true).unwrap();
    fn base_f(c: &Certificate) -> [(&'static str, Box<dyn core::fmt::Debug + '_>); 9] {
        let seal: HistorySeal = c.seal();
        [
            ("seal", Box::new(seal)),
            ("basis", Box::new(c.basis())),
            ("policy", Box::new(c.policy())),
            ("windows", Box::new(c.windows())),
            ("span", Box::new(c.span())),
            ("results", Box::new(c.results())),
            ("coverage", Box::new(c.coverage())),
            ("support", Box::new(c.support())),
            ("pieces", Box::new(c.pieces())),
        ]
    }
    running(&body, &Course::standard(2 * SECOND, None), |v| {
        let plain = certified(v, &fixed(v, LOOSE)).unwrap();
        assert!(plain.rhythm().is_none());
        let bf = base_f(&plain);
        let fs: Vec<(&str, &dyn core::fmt::Debug)> = bf.iter().map(|(n, x)| (*n, x.as_ref())).collect();
        assert_eq!(format!("{plain:?}"), derived(&fs, false));
        assert_eq!(format!("{plain:#?}"), derived(&fs, true));
        let ldg = fixed(v, LOOSE).between_edges(clock(), (0, LENGTH, WIDEST), &rates(v.basis(), None));
        let paced = certified(v, &ldg).unwrap();
        let rhy = paced.rhythm().unwrap();
        let bf2 = base_f(&paced);
        let fs2: Vec<(&str, &dyn core::fmt::Debug)> = bf2
            .iter()
            .map(|(n, x)| (*n, x.as_ref()))
            .chain([("rhythm", rhy as &dyn core::fmt::Debug)])
            .collect();
        assert_eq!(format!("{paced:?}"), derived(&fs2, false));
        assert_eq!(format!("{paced:#?}"), derived(&fs2, true));
    });

    // Live CertificateFold parity against certify and oracle across edge windows.
    let basis = body.conserved_basis();
    let check_fold = |s: &ng_record::Session<'_, ng_record::Running>,
                      f: &CertificateFold<'_, '_>,
                      l: &Ledger| {
        match (f.certificate(), certified(&s.conservation(), l)) {
            (Ok(a), Ok(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}")),
            (Err(a), Err(b)) => assert_eq!(
                (
                    a.check(),
                    a.quantity(),
                    a.window(),
                    a.residual().bits(),
                    a.allowance().map(Compensated::bits)
                ),
                (
                    b.check(),
                    b.quantity(),
                    b.window(),
                    b.residual().bits(),
                    b.allowance().map(Compensated::bits)
                )
            ),
            (a, b) => panic!("mismatch {a:?} vs {b:?}"),
        }
    };
    for (course, set, early, w) in [
        (Course::standard(2 * SECOND, None), 0, None, WIDEST),
        (Course::standard(4 * SECOND, None), 10 * SECOND, Some(2.0), WIDEST),
        (
            Course::standard(4 * SECOND, Some((Leak::Oxygen, 20.0))),
            0,
            None,
            WIDEST,
        ),
        (
            Course {
                end: 40 * SECOND,
                ..Course::standard(2 * SECOND, Some((Leak::Nitrogen, 20.0)))
            },
            12 * SECOND,
            Some(0.5),
            WIDEST,
        ),
        (Course::standard(2 * SECOND, None), 0, None, 8 * SECOND),
    ] {
        let (core, store) = (ReferenceIntegrator::new(STEP), MemoryStore::default());
        let mut s = admit_fixture(
            &body,
            course.packet(),
            BoundaryPort::new(course.events()).unwrap(),
            &core,
            &store,
        )
        .unwrap();
        let ldg = Ledger::sliding(basis, LENGTH, 20 * SECOND, 1e-6, 1e-9, LOOSE).between_edges(
            clock(),
            (set, LENGTH, w),
            &rates(basis, early),
        );
        let mut fold = CertificateFold::open(&s, &ldg.policy).unwrap();
        let mut steps = 0u64;
        while s.record().accepted().time() < at(course.end) {
            let mut att = s.step();
            s = loop {
                match att {
                    ng_record::Step::Accepted(next, _) => break next,
                    ng_record::Step::Refused(r) => att = r.retry(),
                    ng_record::Step::Faulted(st) => panic!("{:?}", st.fault()),
                }
            };
            fold.advance(&s).unwrap();
            steps += 1;
            if steps.is_multiple_of(40) {
                check_fold(&s, &fold, &ldg);
            }
        }
        check_fold(&s, &fold, &ldg);
    }
}
