use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{ConservationView, Curve, HistorySegment};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const EXPONENT_BITS: u64 = 0x7ff << 52;
const TWO_TO_MINUS_105: f64 = f64::from_bits((1023 - 105) << 52);
const SMALLEST_FLOAT: f64 = f64::from_bits(1);

fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}

fn limits(q: QuantityId, abs: f64, rel: f64, drift: f64) -> QuantityPolicy {
    fn of<U: Substance>(q: QuantityId, abs: f64, rel: f64, drift: f64) -> QuantityPolicy {
        QuantityPolicy::new(q, m::<U>(abs), m(rel), m::<U>(drift)).unwrap()
    }
    struct Build;
    impl Visit for Build {
        type Output = fn(QuantityId, f64, f64, f64) -> QuantityPolicy;
        fn visit<Q: Substance>(self) -> Self::Output {
            of::<Q>
        }
    }
    match q.book() {
        Book::Of(Species::Energy) | Book::Energy => of::<Energy>(q, abs, rel, drift),
        Book::Of(sp) => (sp.visit(Build))(q, abs, rel, drift),
        Book::Element(_) => QuantityPolicy::element(q, m::<Atoms>(abs), m(rel), m::<Atoms>(drift)).unwrap(),
        Book::Charge => QuantityPolicy::charge(q, m::<Charge>(abs), m(rel)).unwrap(),
    }
}

fn edge_rate(q: QuantityId, settled: f64, settling: Option<f64>) -> EdgeRate {
    fn of<U: Substance>(q: QuantityId, s: f64, st: Option<f64>) -> EdgeRate {
        EdgeRate::new(q, m::<Rate<U>>(s), st.map(m::<Rate<U>>)).unwrap()
    }
    struct Build;
    impl Visit for Build {
        type Output = fn(QuantityId, f64, Option<f64>) -> EdgeRate;
        fn visit<Q: Substance>(self) -> Self::Output {
            of::<Q>
        }
    }
    match q.book() {
        Book::Of(Species::Energy) | Book::Energy => of::<Energy>(q, settled, settling),
        Book::Of(sp) => (sp.visit(Build))(q, settled, settling),
        Book::Element(_) => {
            EdgeRate::element(q, m::<Rate<Atoms>>(settled), settling.map(m::<Rate<Atoms>>)).unwrap()
        }
        Book::Charge => panic!("no charge edge rate"),
    }
}

struct EdgeLedger {
    clock: Slot,
    settling_ns: u64,
    length_ns: u64,
    widest_ns: u64,
    rates: Vec<(QuantityId, Compensated, Option<Compensated>)>,
}

pub struct Ledger {
    pub policy: CertificatePolicy,
    basis: Digest,
    window_ns: u64,
    coverage_ns: u64,
    absolute: Compensated,
    relative: Measure<Dimensionless>,
    drift: Compensated,
    per_update: u64,
    updates_a_step: Vec<u64>,
    edges: Option<EdgeLedger>,
}
impl Ledger {
    pub fn sliding(
        basis: &ConservedBasis,
        window_ns: u64,
        coverage_ns: u64,
        abs: f64,
        rel: f64,
        drift: f64,
    ) -> Self {
        let qs = basis.ids().map(|q| limits(q, abs, rel, drift)).collect();
        let wins = SlidingWindows::new(NonZeroU64::new(window_ns).unwrap(), coverage_ns).unwrap();
        let plain = |v| Compensated::of(&m::<Water>(v));
        Self {
            policy: CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, wins).unwrap(),
            basis: basis.digest(),
            window_ns,
            coverage_ns,
            absolute: plain(abs),
            relative: m(rel),
            drift: plain(drift),
            per_update: 0,
            updates_a_step: vec![0; basis.combinations().len()],
            edges: None,
        }
    }
    pub fn between_edges(
        self,
        clock: Slot,
        (settling_ns, length_ns, widest_ns): (u64, u64, u64),
        rates: &[(QuantityId, f64, Option<f64>)],
    ) -> Self {
        let wins = EdgeWindows::new(clock, settling_ns, NonZeroU64::new(length_ns).unwrap(), widest_ns);
        let typed = rates.iter().map(|&(q, s, st)| edge_rate(q, s, st)).collect();
        let plain = |v| Compensated::of(&m::<Rate<Water>>(v));
        let rates = rates
            .iter()
            .map(|&(q, s, st)| (q, plain(s), st.map(plain)))
            .collect();
        Self {
            policy: self.policy.between_edges(wins, typed).unwrap(),
            edges: Some(EdgeLedger {
                clock,
                settling_ns,
                length_ns,
                widest_ns,
                rates,
            }),
            ..self
        }
    }
    pub fn digest(&self) -> Digest {
        self.policy.digest()
    }
    pub fn admit_row_rounding(&mut self, body: &CompiledBody, per_update: u64) {
        self.updates_a_step = body
            .conserved_basis()
            .combinations()
            .iter()
            .map(|comb| {
                body.columns()
                    .iter()
                    .flat_map(|c| c.terms())
                    .filter(|(r, _)| comb.terms().iter().any(|(h, _)| h == r))
                    .count() as u64
            })
            .collect();
        self.per_update = per_update;
    }
}

fn last_place(total: Compensated) -> Compensated {
    let larger = f64::from_bits(total.bits()[0]);
    let pl = if larger.is_finite() {
        let sc = f64::from_bits(larger.to_bits() & EXPONENT_BITS) * TWO_TO_MINUS_105;
        if sc > 0.0 { sc } else { SMALLEST_FLOAT }
    } else {
        0.0
    };
    Compensated::of(&m::<Dimensionless>(pl))
}

#[derive(Debug, PartialEq)]
struct Worst(QuantityId, [u64; 2], Interval, u64, [u64; 2], [u64; 2], Interval);
#[derive(Debug, PartialEq)]
struct Most(HeldRoute, [u64; 2], Interval, [u64; 2], Interval);
#[derive(Debug, PartialEq)]
struct Failed(
    CertificateCheck,
    Option<QuantityId>,
    Option<Interval>,
    [u64; 2],
    Option<[u64; 2]>,
);
#[derive(Debug, PartialEq)]
struct Rhythmic(
    Slot,
    u64,
    u64,
    u64,
    u64,
    Vec<(QuantityId, [u64; 2], [u64; 2], Interval)>,
    Interval,
    Option<SimTime>,
);
type Walked = (Vec<Worst>, Vec<Most>, u64, Option<Rhythmic>);

fn failed(c: CertificateCheck) -> Failed {
    Failed(c, None, None, Compensated::ZERO.bits(), None)
}

pub fn certified(view: &ConservationView<'_>, ledger: &Ledger) -> Result<Certificate, CertificateFailure> {
    let walked = certify(view, &ledger.policy);
    let seen = walked
        .as_ref()
        .map(|c| {
            assert_eq!(
                (c.seal(), c.basis(), c.policy(), Some(c.span()), c.coverage()),
                (
                    view.seal(),
                    ledger.basis,
                    ledger.digest(),
                    view.span(),
                    view.basis().coverage()
                )
            );
            let worst = c
                .results()
                .iter()
                .map(|r| {
                    Worst(
                        r.quantity(),
                        r.worst_closure().bits(),
                        r.closure_window(),
                        r.closure_last_places(),
                        r.closure_place().bits(),
                        r.worst_drift().bits(),
                        r.drift_window(),
                    )
                })
                .collect();
            let most = c
                .support()
                .iter()
                .map(|s| {
                    Most(
                        s.route(),
                        s.most_inflow().bits(),
                        s.inflow_window(),
                        s.most_outflow().bits(),
                        s.outflow_window(),
                    )
                })
                .collect();
            let rhythm = c.rhythm().map(|rh| {
                let w = rh.windows();
                let res = rh
                    .results()
                    .iter()
                    .map(|r| (r.quantity(), r.change().bits(), r.allowance().bits(), r.window()))
                    .collect();
                Rhythmic(
                    w.clock(),
                    w.settling_ns(),
                    w.length_ns().get(),
                    w.widest_ns(),
                    rh.judged(),
                    res,
                    rh.widest(),
                    rh.last_close(),
                )
            });
            (worst, most, c.pieces(), rhythm)
        })
        .map_err(|f| {
            Failed(
                f.check(),
                f.quantity(),
                f.window(),
                f.residual().bits(),
                f.allowance().map(|a| a.bits()),
            )
        });
    assert_eq!(seen, in_time_order(view, ledger));
    walked
}

fn window_starts(segments: &[HistorySegment], first: u64, last: u64, len: u64) -> Vec<u64> {
    let mut bounds = vec![first];
    bounds.extend(segments.iter().map(|s| s.interval().end().nanoseconds()));
    let (mut dir, mut sh, mut starts) = (0, 0, Vec::with_capacity(bounds.len()));
    loop {
        let (pl, mv) = (
            bounds.get(dir).copied(),
            bounds.get(sh).map(|b| b.saturating_sub(len)),
        );
        let nx = match (pl, mv) {
            (Some(p), Some(m)) if p <= m => {
                dir += 1;
                p
            }
            (_, Some(m)) => {
                sh += 1;
                m
            }
            (Some(p), None) => {
                dir += 1;
                p
            }
            (None, None) => break,
        };
        if (first..=last).contains(&nx) && starts.last() != Some(&nx) {
            starts.push(nx);
        }
    }
    starts
}

fn diffs(
    later: &Curve<'_>,
    late: Interval,
    earlier: &Curve<'_>,
    early: Interval,
) -> Option<Vec<Compensated>> {
    Some(
        later
            .on(late)?
            .iter()
            .zip(earlier.on(early)?)
            .map(|(l, e)| l.minus(e))
            .collect(),
    )
}

fn between_edges(
    segs: &[HistorySegment],
    span: Interval,
    edges: &EdgeLedger,
    rhythm: RhythmId,
) -> Result<Rhythmic, Failed> {
    let (at, start) = (SimTime::from_ns, span.start().nanoseconds());
    let marks: Vec<(u64, Vec<Compensated>)> = segs
        .iter()
        .filter(|s| s.ends_on_edge(rhythm))
        .map(|s| {
            let iv = s.interval();
            (
                iv.end().nanoseconds(),
                edges
                    .rates
                    .iter()
                    .map(|&(q, _, _)| s.inventory(q).on(iv).unwrap()[1])
                    .collect(),
            )
        })
        .collect();
    let early = edges.rates.iter().any(|(_, _, st)| st.is_some());
    let mut wins = Vec::new();
    for (op, &(opened, _)) in marks.iter().enumerate() {
        if opened - start >= edges.settling_ns || early {
            wins.extend(
                (op + 1..marks.len())
                    .find(|&cl| marks[cl].0 - opened >= edges.length_ns)
                    .map(|cl| (cl, op)),
            );
        }
    }
    wins.sort_unstable();
    let allowed = |ps: Compensated, ns: u64| {
        ps.scaled(i64::try_from(ns / SECOND).unwrap())
            .plus(Compensated::between(Compensated::ZERO, ps, ns % SECOND, SECOND))
    };
    let (mut drifted, mut worst) = (None, vec![None; edges.rates.len()]);
    for &(cl, op) in &wins {
        let ((opened, b4), (closed, aft)) = (&marks[op], &marks[cl]);
        let win = Interval::new(at(*opened), at(*closed)).unwrap();
        let settled = opened - start >= edges.settling_ns;
        for (i, &(q, rate, st)) in edges.rates.iter().enumerate() {
            let allow = allowed(if settled { rate } else { st.unwrap() }, closed - opened);
            let ch = aft[i].minus(b4[i]).abs();
            if !ch.at_most(allow) && drifted.is_none() {
                drifted = Some(Failed(
                    CertificateCheck::EdgeDrift,
                    Some(q),
                    Some(win),
                    ch.bits(),
                    Some(allow.bits()),
                ));
            }
            let h = worst[i].get_or_insert((ch, allow, win));
            if !ch.minus(allow).at_most(h.0.minus(h.1)) {
                *h = (ch, allow, win);
            }
        }
    }
    let last_cl = wins.last().map(|&(cl, _)| marks[cl].0);
    let mut stretches: Vec<(u64, u64)> = [start]
        .into_iter()
        .chain(marks.iter().map(|&(e, _)| e))
        .zip(marks.iter().map(|&(e, _)| e).chain([span.end().nanoseconds()]))
        .collect();
    stretches.pop();
    stretches.push((last_cl.unwrap_or(start), span.end().nanoseconds()));
    let stretches: Vec<Interval> = stretches
        .into_iter()
        .filter_map(|(f, t)| Interval::new(at(f), at(t)))
        .collect();
    if let Some(&st) = stretches.iter().find(|s| s.length_ns() > edges.widest_ns) {
        return Err(Failed(
            CertificateCheck::RhythmStopped,
            None,
            Some(st),
            Compensated::ZERO.bits(),
            None,
        ));
    }
    if let Some(f) = drifted {
        return Err(f);
    }
    let widest = stretches
        .iter()
        .fold(None, |h: Option<Interval>, &s| match h {
            Some(h) if s.length_ns() <= h.length_ns() => Some(h),
            _ => Some(s),
        })
        .ok_or_else(|| failed(CertificateCheck::Coverage))?;
    let res = edges
        .rates
        .iter()
        .zip(worst)
        .filter_map(|(&(q, _, _), h)| h.map(|(c, a, w)| (q, c.bits(), a.bits(), w)))
        .collect();
    Ok(Rhythmic(
        edges.clock,
        edges.settling_ns,
        edges.length_ns,
        edges.widest_ns,
        wins.len() as u64,
        res,
        widest,
        last_cl.map(at),
    ))
}

#[derive(Clone)]
struct Held(Compensated, Interval, u64, Compensated, Compensated, Interval);

fn in_time_order(view: &ConservationView<'_>, ledger: &Ledger) -> Result<Walked, Failed> {
    let cov = || failed(CertificateCheck::Coverage);
    if ledger.basis != view.basis().digest() {
        return Err(cov());
    }
    let rhythm = match &ledger.edges {
        Some(e) => Some((
            e,
            view.rhythms()
                .find(|&(_, p)| p == e.clock)
                .ok_or_else(|| failed(CertificateCheck::UndeclaredRhythm))?
                .0,
        )),
        None => None,
    };
    let span = view.span().ok_or_else(cov)?;
    if span.length_ns() < ledger.coverage_ns {
        return Err(cov());
    }
    let len = ledger.window_ns;
    let mut segs = view
        .newest_first()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| failed(CertificateCheck::History(e)))?;
    segs.reverse();
    let first = span.start().nanoseconds();
    let last = if ledger.coverage_ns == len {
        first
    } else {
        span.end().nanoseconds() - len
    };
    let starts = window_starts(&segs, first, last, len);
    let qs: Vec<QuantityId> = view.basis().ids().collect();
    let routes = view.basis().coverage().held_routes();
    let (mut worst, mut most) = (vec![None::<Held>; qs.len()], vec![None; routes.len()]);
    let (mut drifted, mut trail, mut lead, mut pieces) = (None, 0, 0, 0);
    let stretches: Vec<&[u64]> = if starts.len() == 1 {
        vec![&starts[..]]
    } else {
        starts.windows(2).collect()
    };
    for pair in stretches {
        let (tr, ld, pcs, steps) = match *pair {
            [f, t] => {
                let early = Interval::new(SimTime::from_ns(f), SimTime::from_ns(t)).ok_or_else(cov)?;
                let late =
                    Interval::new(SimTime::from_ns(f + len), SimTime::from_ns(t + len)).ok_or_else(cov)?;
                while segs[trail].interval().end() <= early.start() {
                    trail += 1;
                }
                while segs[lead].interval().end() <= late.start() {
                    lead += 1;
                }
                (
                    &segs[trail],
                    &segs[lead],
                    Some((early, late)),
                    (lead - trail + 1) as u64,
                )
            }
            _ => {
                let end = SimTime::from_ns(first + len);
                let l = segs
                    .iter()
                    .position(|s| s.interval().end() >= end)
                    .ok_or_else(cov)?;
                (&segs[0], &segs[l], None, l as u64 + 1)
            }
        };
        let closing = |later: &Curve<'_>| match pcs {
            Some((_, lt)) => later.on(lt),
            None => Some(vec![
                *later
                    .on(Interval::new(
                        ld.interval().start(),
                        SimTime::from_ns(first + len),
                    )?)?
                    .last()?,
            ]),
        };
        let diff_c = |later: &Curve<'_>, earlier: &Curve<'_>| match pcs {
            Some((er, lt)) => diffs(later, lt, earlier, er),
            None => {
                let end = later.on(Interval::new(
                    ld.interval().start(),
                    SimTime::from_ns(first + len),
                )?)?;
                Some(vec![end.last()?.minus(*earlier.on(tr.interval())?.first()?)])
            }
        };
        pieces += 1;
        for (idx, &st) in pair.iter().enumerate() {
            let win = Interval::new(SimTime::from_ns(st), SimTime::from_ns(st + len)).ok_or_else(cov)?;
            for ((&q, held), &upd) in qs.iter().zip(&mut worst).zip(&ledger.updates_a_step) {
                let pick = |f: fn(&HistorySegment, QuantityId) -> Curve<'_>| diff_c(&f(ld, q), &f(tr, q));
                let (ch, inf, outf) = (
                    pick(HistorySegment::inventory).ok_or_else(cov)?,
                    pick(HistorySegment::inflow).ok_or_else(cov)?,
                    pick(HistorySegment::outflow).ok_or_else(cov)?,
                );
                let cls_v = closing(&ld.inventory(q)).ok_or_else(cov)?;
                let lps = [upd, steps]
                    .into_iter()
                    .try_fold(ledger.per_update, u64::checked_mul)
                    .unwrap_or(u64::MAX);
                let closure = ch[idx].minus(inf[idx].minus(outf[idx])).abs();
                let pl = last_place(cls_v[idx]);
                let allow = ledger
                    .absolute
                    .plus(inf[idx].plus(outf[idx]).times(&ledger.relative))
                    .plus(pl.scaled(i64::try_from(lps).unwrap_or(i64::MAX)));
                if !closure.at_most(allow) {
                    return Err(Failed(
                        CertificateCheck::Closure,
                        Some(q),
                        Some(win),
                        closure.bits(),
                        None,
                    ));
                }
                let drift = ch[idx].abs();
                let bnd = if matches!(q.book(), Book::Charge) {
                    allow
                } else {
                    ledger.drift
                };
                if !drift.at_most(bnd) && drifted.is_none() {
                    drifted = Some(Failed(
                        CertificateCheck::Drift,
                        Some(q),
                        Some(win),
                        drift.bits(),
                        None,
                    ));
                }
                let h = held.get_or_insert(Held(closure, win, lps, pl, drift, win));
                if !closure.at_most(h.0) {
                    (h.0, h.1, h.2, h.3) = (closure, win, lps, pl);
                }
                if !drift.at_most(h.4) {
                    (h.4, h.5) = (drift, win);
                }
            }
        }
        for (rt, held) in routes.iter().zip(&mut most) {
            let ((fw, rv), (fw0, rv0)) = (ld.exchange(rt.column()), tr.exchange(rt.column()));
            let (fw, rv) = (
                diff_c(&fw, &fw0).ok_or_else(cov)?,
                diff_c(&rv, &rv0).ok_or_else(cov)?,
            );
            let (inf, outf) = match rt.forward() {
                BoundaryDirection::IntoBody => (fw, rv),
                BoundaryDirection::OutOfBody => (rv, fw),
            };
            for (idx, &st) in pair.iter().enumerate() {
                let win = Interval::new(SimTime::from_ns(st), SimTime::from_ns(st + len)).ok_or_else(cov)?;
                let (into, out_of) = (inf[idx], outf[idx]);
                let (mi, iw, mo, ow) = held.get_or_insert((into, win, out_of, win));
                if !into.at_most(*mi) {
                    (*mi, *iw) = (into, win);
                }
                if !out_of.at_most(*mo) {
                    (*mo, *ow) = (out_of, win);
                }
            }
        }
    }
    if let Some(f) = drifted {
        return Err(f);
    }
    let res = qs
        .iter()
        .zip(worst)
        .map(|(&q, h)| h.map(|h| Worst(q, h.0.bits(), h.1, h.2, h.3.bits(), h.4.bits(), h.5)))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(cov)?;
    let sup = routes
        .iter()
        .zip(most)
        .map(|(&rt, h)| h.map(|(i, iw, o, ow)| Most(rt, i.bits(), iw, o.bits(), ow)))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(cov)?;
    let rh = rhythm
        .map(|(e, r)| between_edges(&segs, span, e, r))
        .transpose()?;
    Ok((res, sup, pieces, rh))
}

#[test]
fn the_forward_oracle_accepts_the_same_row_rounding_as_certify() {
    let end = SimTime::from_ns(6 * 3_600 * SECOND);
    let case = TwoReservoirs::delivering([600.0, 424.0].map(m), Vec::new())
        .unwrap()
        .until(end);
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(100_000_000));
    let s = run_until(case.admit(&core, &store).unwrap(), case.end()).unwrap_or_else(|_| panic!());
    let (view, span) = (s.conservation(), end.nanoseconds());
    let mut ledger = Ledger::sliding(view.basis(), span / 2, span, 0.0, 1e-12, 1e9);
    ledger.policy = ledger.policy.admitting_row_rounding(case.body(), 7).unwrap();
    ledger.admit_row_rounding(case.body(), 7);
    assert_eq!(
        certify(&view, &ledger.policy).unwrap().results()[0].closure_last_places(),
        2_268_021
    );
    assert_eq!(in_time_order(&view, &ledger).map(|_| ()).map_err(|f| f.0), Ok(()));
}

#[test]
fn the_forward_oracle_refuses_a_clock_the_body_declares_no_rhythm_of_before_any_step_as_certify_does() {
    let case = TwoReservoirs::delivering([600.0, 424.0].map(m), Vec::new()).unwrap();
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(100_000_000));
    let s = case.admit(&core, &store).unwrap();
    let view = s.conservation();
    assert_eq!(view.span(), None);
    let clk = Slot::from(LawName {
        owner: "NS",
        local: "phase",
    });
    let water = view.basis().ids().next().unwrap();
    let ldg = Ledger::sliding(view.basis(), SECOND, SECOND, 0.0, 1e-12, 1e9).between_edges(
        clk,
        (0, SECOND, SECOND),
        &[(water, 1.0, None)],
    );
    assert_eq!(
        certified(&view, &ldg).unwrap_err().check(),
        CertificateCheck::UndeclaredRhythm
    );
}
