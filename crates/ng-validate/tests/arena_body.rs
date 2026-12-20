use core::cell::Cell;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Running, Session, Step, StepReceipt};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;

fn reference(step: u64) -> ReferenceIntegrator {
    let sc = |v| Measure::<Dimensionless>::new(v).unwrap();
    ReferenceIntegrator::new(step).with_scales(ErrorScales::uniform(sc(1.0), sc(1e-3)).unwrap())
}

struct Solved {
    body: CompiledBody,
    core: ReferenceIntegrator,
    provenance: InitializationProvenance,
    saved: Checkpoint,
    identity: RunIdentity,
    links: MemoryStore,
}
impl Solved {
    fn new(step: u64) -> Self {
        let (links, body, core) = (MemoryStore::default(), arena_body().unwrap(), reference(step));
        let (saved, identity, provenance) = {
            let (pkt, lens) = (arena_packet(&body).unwrap(), arena_lens(&body).unwrap());
            let Admitted { session, provenance } = admit_at(
                &body,
                pkt,
                BoundaryPort::new(Vec::new()).unwrap(),
                &core,
                &lens,
                anchor_moment(),
                &links,
            )
            .unwrap();
            (
                session.checkpoint().unwrap(),
                session.record().identity().clone(),
                provenance,
            )
        };
        Self {
            body,
            core,
            provenance,
            saved,
            identity,
            links,
        }
    }
    fn session(&self) -> Session<'_, Running> {
        Session::resume(&self.saved, &self.identity, &self.body, &self.core, &self.links).unwrap()
    }
    fn row(&self, kind: RowKind) -> RowId {
        self.body.rows().iter().find(|r| r.kind() == kind).unwrap().id()
    }
    fn value(&self, s: &Session<'_, Running>, kind: RowKind) -> f64 {
        number(s.record().accepted().value(self.row(kind)))
    }
    fn mean_over<'s>(
        &self,
        session: Session<'s, Running>,
        until: u64,
        kind: RowKind,
    ) -> (Session<'s, Running>, f64) {
        let (mut sum, mut count) = (0.0, 0.0);
        let session = steps(session, until, |session| {
            sum += self.value(session, kind);
            count += 1.0;
        });
        (session, sum / count)
    }
}

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let z = || Measure::new(0.0).unwrap();
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(z(), z(), z()))
        .id()
}
fn vessel(key: &'static str) -> SiteId {
    site::<VesselSegment>(key)
}
fn bed(key: &'static str) -> SiteId {
    site::<CapillaryBed>(key)
}
fn junction(key: &'static str) -> SiteId {
    site::<Junction>(key)
}
fn algebraic(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName { owner, local },
        at,
    })
}
fn memory(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Memory(Slot {
        law: LawName { owner, local },
        at,
    })
}
fn pressure(site: SiteId) -> RowKind {
    algebraic("CV", "blood pressure", Context::Site(site))
}
fn amount(site: SiteId, space: Space, species: Species) -> RowKind {
    RowKind::Amount { site, space, species }
}
fn number(held: Compensated) -> f64 {
    f64::from_bits(held.bits()[0])
}
fn pressure_channel() -> RowKind {
    pressure(vessel("systemic arteries"))
}
fn rate_row() -> RowKind {
    algebraic("CV", "rate", Context::Body)
}
fn sympathetic() -> RowKind {
    algebraic("NS", "sympathetic traffic", Context::Body)
}
fn wall_power() -> RowKind {
    algebraic("CV", "wall power", Context::Body)
}

fn steps<'s>(
    mut s: Session<'s, Running>,
    until: u64,
    mut each: impl FnMut(&Session<'_, Running>),
) -> Session<'s, Running> {
    let end = anchor_moment().nanoseconds() + until;
    while s.record().accepted().time().nanoseconds() < end {
        let nx = SimTime::from_ns(s.record().accepted().time().nanoseconds() + 1);
        s = run_until(s, nx).unwrap_or_else(|st| panic!("{:?}", st.fault()));
        each(&s);
    }
    s
}

fn accept(s: Session<'_, Running>) -> (Session<'_, Running>, StepReceipt) {
    let mut att = s.step();
    loop {
        att = match att {
            Step::Accepted(nx, rc) => return (nx, rc),
            Step::Refused(rf) => rf.retry(),
            Step::Faulted(st) => panic!("{:?}", st.fault()),
        };
    }
}

fn input(after: u64, tag: &[u8], payload: BoundaryInput) -> AuthorizedInput {
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(tag)),
        SimTime::from_ns(anchor_moment().nanoseconds() + after),
        payload,
    );
    AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), ev)
}

fn posture_at(after: u64, tag: &[u8], trunk: f64, legs: Legs) -> AuthorizedInput {
    input(
        after,
        tag,
        BoundaryInput::Posture(Posture::new(Measure::new(trunk).unwrap(), legs).unwrap()),
    )
}

fn stand(s: &mut Session<'_, Running>, after: u64) {
    s.enqueue(posture_at(after, b"stand", 1.0, Legs::Standing))
        .unwrap();
}

fn arena_sys(
    body: &CompiledBody,
    evs: Vec<BoundaryEvent>,
) -> Result<InitializationSystem<'_>, InitializationFailure> {
    let (pkt, lens) = (arena_packet(body)?, arena_lens(body)?);
    Ok(body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(evs)?,
        InitializationRequest::at(anchor_moment()).reading(&lens),
    )?)
}

fn check_ring_and_provenance(solved: &Solved) -> Result<(), InitializationFailure> {
    let body = &solved.body;
    let rows = body.rows();
    let cnt = |f: fn(&RowKind) -> bool| rows.iter().filter(|r| f(&r.kind())).count();
    assert_eq!(
        (
            cnt(|k| matches!(k, RowKind::Amount { .. })),
            cnt(|k| matches!(k, RowKind::Memory(_))),
            cnt(|k| matches!(k, RowKind::Algebraic(_))),
            body.columns().len(),
            body.longest_step_ns(),
            body.held().count(),
        ),
        (155, 10, 76, 257, 10 * MILLISECOND, OUTSIDE_SLICE)
    );
    let sys = arena_sys(body, Vec::new())?;
    assert_eq!((sys.points(), sys.rows()), (100, rows.len()));

    let prov = &solved.provenance;
    let fitted = |key, binding| {
        let nm = ValueName::Parameter {
            key: ParameterKey::new(key),
            binding,
        };
        prov.values().iter().find(|r| r.name == nm).unwrap().provenance
    };
    let (art, kid, tub, rec) = (
        vessel("systemic arteries"),
        bed("glomerular bed"),
        vessel("renal tubule"),
        bed("peritubular bed"),
    );
    for (got, anch) in [
        (fitted("cv.intrinsic-rate", Binding::Body), "heart rate"),
        (
            fitted("cv.resistance", Binding::Edge { from: art, to: kid }),
            "mean arterial pressure",
        ),
        (
            fitted("rn.sodium-capacity", Binding::Edge { from: tub, to: rec }),
            "filtration",
        ),
    ] {
        assert_eq!(
            got,
            ValueProvenance::Calibrated {
                anchor: AnchorId::new(anch)
            }
        );
    }
    assert!(number(prov.worst().unwrap().1) <= 1.0);
    assert_eq!(solved.session().record().accepted().time(), anchor_moment());
    let started = |k| {
        prov.values()
            .iter()
            .find(|r| r.name == ValueName::Start(k))
            .unwrap()
            .provenance
    };
    assert_eq!(started(pressure_channel()), ValueProvenance::Solved);
    assert_eq!(
        started(amount(bed("leg bed"), Space::Cells, Species::Water)),
        ValueProvenance::Fixture
    );

    let (run, rate) = solved.mean_over(solved.session(), SECOND, rate_row());
    assert!((rate - 1.0).abs() < 0.05);
    let (_, pr) = solved.mean_over(run, 2 * SECOND, pressure_channel());
    assert!((pr - 100.0).abs() < 10.0);
    Ok(())
}

fn check_closure_and_loops(solved: &Solved) -> Result<(), InitializationFailure> {
    let run = solved.session();
    let store = amount(site::<TissueSite>("body"), Space::Elastic, Species::Energy);
    let sum = algebraic("CV", "elastic energy", Context::Body);
    let (mut firings, mut last) = (0, run.record().accepted().modes().to_vec());
    let run = steps(run, 2 * SECOND, |s| {
        assert!((solved.value(s, store) - solved.value(s, sum)).abs() <= 1e-6 * solved.value(s, store));
        assert!(solved.value(s, wall_power()) >= 0.0);
        let modes = s.record().accepted().modes();
        if modes != last {
            firings += modes.iter().zip(&last).filter(|(a, b)| a != b).count();
            last = modes.to_vec();
        }
    });
    assert!(firings >= 8);
    let view = run.conservation();
    let (end_s, first_s) = (view.head().unwrap(), view.newest_first().last().unwrap().unwrap());
    let (i0, i1) = (first_s.interval(), end_s.interval());
    let rd = |c: ng_record::Curve<'_>, pc, at: usize| c.on(pc).unwrap()[at];
    let mut seen = Vec::new();
    for q in view.basis().ids() {
        let moved = rd(end_s.inventory(q), i1, 1).minus(rd(first_s.inventory(q), i0, 0));
        let inf = rd(end_s.inflow(q), i1, 1).minus(rd(first_s.inflow(q), i0, 0));
        let outf = rd(end_s.outflow(q), i1, 1).minus(rd(first_s.outflow(q), i0, 0));
        let held = moved.minus(inf.minus(outf)).abs();
        assert!(number(held) <= 1e-12 + number(inf.plus(outf)) * 1e-12);
        seen.push(q.book());
    }
    for sp in [
        Species::Water,
        Species::Sodium,
        Species::Potassium,
        Species::Chloride,
        Species::Albumin,
        Species::Vasopressin,
        Species::Norepinephrine,
        Species::Acetylcholine,
        Species::Energy,
    ] {
        assert!(seen.contains(&Book::Of(sp)));
    }
    assert!(seen.contains(&Book::Charge));
    let st0 = solved.session();
    for k in [
        amount(bed("leg bed"), Space::Cells, Species::Water),
        amount(
            site::<EnclosedSpace>("pleural space"),
            Space::Fluid,
            Species::Water,
        ),
    ] {
        assert_eq!(solved.value(&run, k).to_bits(), solved.value(&st0, k).to_bits());
    }

    let body = &solved.body;
    let sys = arena_sys(body, Vec::new())?;
    let mut ws = sys.workspace();
    for stg in [ws.endpoint(0), ws.interior(0)] {
        for (sl, row) in stg.zip(body.rows()) {
            ws.unknowns_mut()[sl] = number(st0.record().accepted().value(row.id()));
        }
    }
    let (_, block) = sys.stage(&ws, ws.legs_of(0)[0])?;
    let (vw, sz) = (block.view(), body.rows().len());
    let entry = |rdr: usize, r: usize| -> f64 {
        (vw.row_offsets()[rdr]..vw.row_offsets()[rdr + 1])
            .filter(|&e| [r, sz + r].contains(&vw.columns()[e].index()))
            .map(|e| vw.values()[e])
            .sum()
    };
    let slope = |rdr: RowKind, r: RowKind| entry(solved.row(rdr).index(), solved.row(r).index());
    let held = |r: RowId| number(st0.record().accepted().value(r));
    let law_on_water = |rdr: RowKind, w: RowKind, at: SiteId| {
        let (rdr, w) = (solved.row(rdr), solved.row(w));
        let hw = held(w);
        let carried: f64 = body
            .rows()
            .iter()
            .filter_map(|row| match row.kind() {
                RowKind::Algebraic(Slot {
                    at: Context::Edge { from, to },
                    ..
                })
                | RowKind::Memory(Slot {
                    at: Context::Edge { from, to },
                    ..
                }) => Some((row.id(), from, to)),
                _ => None,
            })
            .map(|(fl, f, t)| {
                let rate = held(fl);
                if (if rate >= 0.0 { f } else { t }) == at {
                    rate / hw * entry(rdr.index(), fl.index())
                } else {
                    0.0
                }
            })
            .sum();
        entry(rdr.index(), w.index()) + carried
    };

    let (art, vns, lv, la, rv) = (
        vessel("systemic arteries"),
        vessel("central veins"),
        vessel("left ventricle"),
        vessel("left atrium"),
        vessel("right ventricle"),
    );
    let (sa, myo, ar_j, vn_j) = (
        junction("sinoatrial junction"),
        junction("myocardial junction"),
        junction("arteriolar junction"),
        junction("venous junction"),
    );
    let (leg, lung, gut, kid, rec) = (
        bed("leg bed"),
        bed("pulmonary bed"),
        bed("splanchnic bed"),
        bed("glomerular bed"),
        bed("peritubular bed"),
    );
    let (tub, duct) = (vessel("renal tubule"), vessel("collecting duct"));
    let stretch = algebraic("CV", "carotid_sinus_stretch", Context::Body);
    let arch = algebraic("CV", "aortic_arch_stretch", Context::Body);
    let filt_m = memory("NS", "afferent filter", Context::Body);
    let set_pt = memory("NS", "baroreflex set point", Context::Body);
    let vagal = algebraic("NS", "vagal traffic", Context::Body);
    let tone = algebraic("RN", "afferent_tone", Context::Body);
    let eff = |j| algebraic("Receptor", "effect norepinephrine", Context::Site(j));
    let vag_eff = algebraic("Receptor", "effect acetylcholine", Context::Site(sa));
    let v2 = algebraic("Receptor", "effect vasopressin", Context::Site(rec));
    let flow = |f, t| algebraic("CV", "circulation", Context::Edge { from: f, to: t });
    let valve = |f, t| memory("CV", "valves", Context::Edge { from: f, to: t });
    let starling = |b| algebraic("FL", "starling", Context::Site(b));
    let tissue = |b| algebraic("FL", "interstitial pressure", Context::Site(b));
    let cap = |b| algebraic("CV", "capillary_pressure", Context::Site(b));
    let lymph = |b| algebraic("FL", "lymph", Context::Edge { from: b, to: vns });
    let filtered = algebraic("RN", "filtration", Context::Edge { from: kid, to: tub });
    let lum_p = |s| algebraic("RN", "lumen pressure", Context::Site(s));
    let pl = |s, sp| amount(s, Space::Plasma, sp);
    let bld = |s, sp| amount(s, Space::Lumen, sp);
    let pleura = algebraic(
        "RS",
        "enclosure_pressure",
        Context::Site(site::<EnclosedSpace>("pleural space")),
    );
    let abdomen = algebraic(
        "GI",
        "enclosure_pressure",
        Context::Site(site::<EnclosedSpace>("abdominal space")),
    );
    let cleft = |s| amount(s, Space::Cleft, Species::Norepinephrine);
    let stored = |s| amount(s, Space::Vesicle, Species::Norepinephrine);
    let bound = |s| amount(s, Space::Bound, Species::Norepinephrine);
    let bnd_v2 = amount(rec, Space::Bound, Species::Vasopressin);
    for (rdr, r, way) in [
        (stretch, pressure(art), 1.0),
        (arch, pressure(art), 1.0),
        (filt_m, stretch, 1.0),
        (filt_m, arch, 1.0),
        (set_pt, filt_m, 1.0),
        (sympathetic(), filt_m, -1.0),
        (sympathetic(), set_pt, 1.0),
        (vagal, filt_m, 1.0),
        (stored(ar_j), sympathetic(), -1.0),
        (cleft(ar_j), stored(ar_j), 1.0),
        (stored(ar_j), cleft(ar_j), 1.0),
        (bound(ar_j), cleft(ar_j), 1.0),
        (eff(ar_j), bound(ar_j), 1.0),
        (flow(art, leg), eff(ar_j), -1.0),
        (flow(art, gut), eff(ar_j), -1.0),
        (pressure(vessel("leg veins")), eff(vn_j), 1.0),
        (pressure(vessel("splanchnic veins")), eff(vn_j), 1.0),
        (pressure(lv), eff(myo), 1.0),
        (pressure(rv), eff(myo), 1.0),
        (rate_row(), eff(sa), 1.0),
        (rate_row(), vag_eff, -1.0),
        (flow(art, kid), eff(junction("renal junction")), -1.0),
        (tone, bld(tub, Species::Sodium), -1.0),
        (tone, bld(tub, Species::Water), 1.0),
        (flow(art, kid), tone, 1.0),
        (filtered, pressure(kid), 1.0),
        (filtered, lum_p(tub), -1.0),
        (filtered, pl(kid, Species::Albumin), -1.0),
        (starling(leg), cap(leg), 1.0),
        (starling(leg), tissue(leg), -1.0),
        (starling(leg), pl(leg, Species::Albumin), -1.0),
        (
            amount(rec, Space::Interstitium, Species::Albumin),
            pl(rec, Species::Albumin),
            1.0,
        ),
        (lymph(leg), tissue(leg), 1.0),
        (lymph(lung), tissue(lung), 1.0),
        (lymph(gut), tissue(gut), 1.0),
        (lymph(kid), tissue(kid), 1.0),
        (lymph(rec), tissue(rec), 1.0),
        (tissue(lung), pleura, 1.0),
        (tissue(gut), abdomen, 1.0),
        (pressure(lung), pleura, 1.0),
        (pressure(gut), abdomen, 1.0),
        (bld(vns, Species::Vasopressin), bld(vns, Species::Sodium), 1.0),
        (bnd_v2, pl(rec, Species::Vasopressin), 1.0),
        (bnd_v2, pl(rec, Species::Water), -1.0),
        (v2, bnd_v2, 1.0),
        (bld(duct, Species::Water), v2, -1.0),
        (valve(la, lv), pressure(lv), -1.0),
        (valve(la, lv), pressure(la), 1.0),
    ] {
        assert!(-slope(rdr, r) * way > 0.0);
    }
    assert!(law_on_water(bld(vns, Species::Vasopressin), bld(vns, Species::Water), vns) > 0.0);
    for (rdr, r) in [
        (tissue(leg), pleura),
        (tissue(leg), abdomen),
        (tissue(kid), pleura),
    ] {
        assert_eq!(slope(rdr, r), 0.0);
    }

    let mut v_ws = sys.workspace();
    let v_fl = solved.row(valve(lv, art)).index();
    for stg in [v_ws.endpoint(0).start, v_ws.interior(0).start] {
        v_ws.unknowns_mut()[stg + solved.row(pressure(lv)).index()] = 50.0;
        v_ws.unknowns_mut()[stg + solved.row(pressure(art)).index()] = 50.0;
        v_ws.unknowns_mut()[stg + v_fl] = -5.0;
    }
    let after = v_ws.legs_of(1)[0];
    sys.settle(&mut v_ws, after)?;
    sys.seed(&mut v_ws, after);
    assert_eq!(sys.stage(&v_ws, after)?.0[v_fl], 0.0);
    Ok(())
}

fn the_body_answers_a_stand_through_its_own_baroreflex(solved: &Solved) {
    let (flat, flat_traffic) = solved.mean_over(solved.session(), 6 * SECOND, sympathetic());
    let mut standing = solved.session();
    stand(&mut standing, 1200 * MILLISECOND);
    let (standing, traffic) = solved.mean_over(standing, 6 * SECOND, sympathetic());
    assert!(
        traffic > 1.2 * flat_traffic && solved.value(&standing, rate_row()) > solved.value(&flat, rate_row())
    );
    let water = amount(vessel("leg veins"), Space::Lumen, Species::Water);
    assert!(solved.value(&standing, water) > solved.value(&flat, water) + 10.0);
    let (sinus, arch) = (
        algebraic("CV", "carotid_sinus_stretch", Context::Body),
        algebraic("CV", "aortic_arch_stretch", Context::Body),
    );
    assert_eq!(solved.value(&flat, sinus), solved.value(&flat, arch));
    let gap = solved.value(&standing, arch) - solved.value(&standing, sinus);
    assert!((gap - 0.105).abs() < 1e-9);
}

fn check_dynamics(solved: &Solved) {
    the_body_answers_a_stand_through_its_own_baroreflex(solved);

    fn deliv<Q>(boundary: &'static str, amt: f64) -> Delivered<Q> {
        Delivered {
            boundary,
            amount: Measure::new(amt).unwrap(),
            ends: SimTime::from_ns(anchor_moment().nanoseconds() + 2500 * MILLISECOND),
        }
    }
    let total = |s: &Session<'_, Running>, sp: Species| -> f64 {
        solved
            .body
            .rows()
            .iter()
            .filter(|r| matches!(r.kind(), RowKind::Amount { species, .. } if species == sp))
            .map(|r| number(s.record().accepted().value(r.id())))
            .sum()
    };
    let (quiet, _) = solved.mean_over(solved.session(), 3 * SECOND, rate_row());
    let mut fed = solved.session();
    for (tag, p) in [
        (&b"sodium"[..], BoundaryInput::Sodium(deliv("gut sodium", 50.0))),
        (
            b"potassium",
            BoundaryInput::Potassium(deliv("gut potassium", 2.0)),
        ),
        (b"chloride", BoundaryInput::Chloride(deliv("gut chloride", 52.0))),
    ] {
        fed.enqueue(input(1200 * MILLISECOND, tag, p)).unwrap();
    }
    let (fed, _) = solved.mean_over(fed, 3 * SECOND, rate_row());
    for (sp, amt) in [
        (Species::Sodium, 50.0),
        (Species::Potassium, 2.0),
        (Species::Chloride, 52.0),
    ] {
        assert!(((total(&fed, sp) - total(&quiet, sp)) / amt - 1.0).abs() < 0.01);
    }

    let mut bolus = solved.session();
    bolus
        .enqueue(input(
            1200 * MILLISECOND,
            b"bolus",
            BoundaryInput::Water(WaterDelivery {
                boundary: "gut water",
                amount: Measure::new(400.0).unwrap(),
                ends: SimTime::from_ns(anchor_moment().nanoseconds() + 2200 * MILLISECOND),
            }),
        ))
        .unwrap();
    let therm = amount(site::<TissueSite>("body"), Space::Thermal, Species::Energy);
    let held_th = solved.value(&bolus, therm);
    let (mut last, mut then, mut most_lost, mut least_p) =
        (held_th, anchor_moment().nanoseconds(), 0.0_f64, f64::INFINITY);
    steps(bolus, 3 * SECOND, |s| {
        let (now, t) = (solved.value(s, therm), s.record().accepted().time().nanoseconds());
        let lost = last - now - 1e-3 * now * ((t - then) as f64 / 1e9);
        most_lost = if lost > most_lost { lost } else { most_lost };
        (last, then) = (now, t);
        let p = solved.value(s, wall_power());
        least_p = if p < least_p { p } else { least_p };
    });
    assert!(least_p < 0.0 && most_lost < 1e-6 * held_th);

    let edges: Vec<(RowKind, SiteId, SiteId)> = solved
        .body
        .rows()
        .iter()
        .filter_map(|r| match r.kind() {
            RowKind::Algebraic(Slot {
                law,
                at: Context::Edge { from, to },
            }) if law.local == "circulation" => Some((r.kind(), from, to)),
            RowKind::Memory(Slot {
                law,
                at: Context::Edge { from, to },
            }) if law.local == "valves" => Some((r.kind(), from, to)),
            _ => None,
        })
        .collect();
    assert_eq!(edges.len(), 17);
    let act = memory("CV", "activation", Context::Body);
    let (mut heat, mut losses, mut rd) = (0.0, 0.0, 0);
    steps(solved.session(), 3 * SECOND, |s| {
        if solved.value(s, act) < 1e-3 {
            rd += 1;
            heat += solved.value(s, wall_power());
            for &(fl, f, t) in &edges {
                losses += solved.value(s, fl) * (solved.value(s, pressure(f)) - solved.value(s, pressure(t)));
            }
        }
    });
    assert!(rd > 500 && (heat / losses - 1.0).abs() < 0.1);

    let mut run_cp = steps(solved.session(), 1250 * MILLISECOND, |_| {});
    let cp = run_cp.checkpoint().unwrap();
    stand(&mut run_cp, 1300 * MILLISECOND);
    let reached = steps(run_cp, 1400 * MILLISECOND, |_| {});
    let mut resumed =
        Session::resume(&cp, &solved.identity, &solved.body, &solved.core, &solved.links).unwrap();
    stand(&mut resumed, 1300 * MILLISECOND);
    let again = steps(resumed, 1400 * MILLISECOND, |_| {});
    assert_eq!(
        reached.record().accepted().modes(),
        again.record().accepted().modes()
    );
    for row in solved.body.rows() {
        assert_eq!(
            reached.record().accepted().value(row.id()).bits(),
            again.record().accepted().value(row.id()).bits()
        );
    }

    let (pace, basal, amp) = (2.0, 0.01, 0.5);
    let skin = solved
        .body
        .instances()
        .iter()
        .find_map(|l| match l.target() {
            Target::Column(c) if solved.body.columns()[c.index()].origin().owner == Musculoskeletal::CARD => {
                Some(c)
            }
            _ => None,
        })
        .unwrap();
    let lost = |s: &Session<'_, Running>| {
        let seg = s.conservation().head().unwrap();
        number(seg.exchange(skin).0.on(seg.interval()).unwrap()[1])
    };
    let st_ns = anchor_moment().nanoseconds();
    let (mut sx, mut fired, mut factors, mut b4, mut r_ns) =
        (solved.session(), Vec::new(), Vec::new(), 0.0, st_ns);
    while fired.is_empty() || r_ns < st_ns + 2 * SECOND {
        assert!(r_ns < st_ns + 10 * SECOND);
        let (nx, rc) = accept(sx);
        sx = nx;
        let (now, aft) = (sx.record().accepted().time().nanoseconds(), lost(&sx));
        factors.push((aft - b4) / (basal * (now - r_ns) as f64 / 1e9));
        (b4, r_ns) = (aft, now);
        fired.extend_from_slice(rc.fired());
    }
    let [stir] = fired[..] else { panic!() };
    assert_eq!(
        (stir.stream(), stir.ordinal(), stir.entered()),
        (
            LawName {
                owner: Musculoskeletal::CARD,
                local: "stir"
            },
            0,
            ModeValue {
                variable: "stirring",
                value: "stirred"
            }
        )
    );
    let floor = solved.core.resolution().minimum_interval_ns().get() as f64 / 1e9;
    let past = pace * (stir.at().nanoseconds() - st_ns) as f64 / 1e9 - number(stir.threshold());
    assert!((-1e-12..=pace * floor).contains(&past));
    assert_eq!(solved.value(&sx, memory("MS", "stir hazard", Context::Body)), 0.0);
    assert!(factors.iter().all(|f| (1.0 - amp..=1.0 + amp).contains(f)));
    assert!(factors.iter().any(|f| (f - factors[0]).abs() > 1e-6));
    assert!(factors.iter().any(|f| (f - 1.0).abs() > 1e-6));
}

fn swing(start: f64, samples: &[(f64, f64, f64)]) -> f64 {
    let (mut last, mut beat, mut length, mut whole) = (start, 0.0, 0.0, start == 0.0);
    let (mut least, mut most) = (f64::INFINITY, 0.0_f64);
    for &(span, pressure, phase) in samples {
        beat += span * pressure;
        length += span;
        if phase < last {
            let mean = beat / length;
            if whole {
                least = if mean < least { mean } else { least };
                most = if mean > most { mean } else { most };
            }
            (beat, length, whole) = (0.0, 0.0, true);
        }
        last = phase;
    }
    most - least
}

fn settled(solved: &Solved, posture: Vec<AuthorizedInput>) -> ([f64; 5], f64) {
    let output = memory(
        "CV",
        "valves",
        Context::Edge {
            from: vessel("left ventricle"),
            to: vessel("systemic arteries"),
        },
    );
    let filt = algebraic(
        "RN",
        "filtration",
        Context::Edge {
            from: bed("glomerular bed"),
            to: vessel("renal tubule"),
        },
    );
    let mut run = solved.session();
    for inp in posture {
        run.enqueue(inp).unwrap();
    }
    let phase = memory("CV", "phase", Context::Body);
    let run = steps(run, 30 * SECOND, |_| {});
    let (mut then, first) = (
        run.record().accepted().time().nanoseconds(),
        solved.value(&run, phase),
    );
    let (mut sums, mut total, mut beats) = ([0.0; 5], 0.0, Vec::new());
    steps(run, 40 * SECOND, |s| {
        let now = s.record().accepted().time().nanoseconds();
        let sp = (now - then) as f64;
        then = now;
        total += sp;
        let rdg = [pressure_channel(), rate_row(), output, filt, sympathetic()].map(|k| solved.value(s, k));
        for (sm, v) in sums.iter_mut().zip(rdg) {
            *sm += sp * v;
        }
        beats.push((sp, rdg[0], solved.value(s, phase)));
    });
    (sums.map(|sm| sm / total), swing(first, &beats))
}

fn lumen_ion(row: &Row, ions: &[Species]) -> bool {
    matches!(
        row.kind(),
        RowKind::Amount { site, space: Space::Lumen, species }
            if site == vessel("renal tubule") && ions.contains(&species)
    )
}

#[test]
fn a_beat_whose_edge_falls_in_the_first_step_is_counted() {
    let beat = |p| [(1.0, p, 0.5), (1.0, p, 0.9), (1.0, p, 0.1)];
    let samples: Vec<_> = [[(1.0, 100.0, 0.1)].as_slice(), &beat(120.0), &beat(90.0)].concat();
    assert_eq!(swing(0.9, &samples), 30.0);
}

#[test]
fn a_window_starting_at_a_beat_edge_keeps_its_first_whole_beat() {
    let beat = |p| [(1.0, p, 0.5), (1.0, p, 0.9), (1.0, p, 0.0)];
    let samples: Vec<_> = [beat(120.0), beat(90.0), beat(90.0)].concat();
    assert_eq!(swing(0.0, &samples), 30.0);
}

#[test]
fn a_swing_of_the_enclosure_at_a_held_tissue_volume_leaves_the_beds_lymph_where_it_stood()
-> Result<(), InitializationFailure> {
    let body = arena_body()?;
    let sys = arena_sys(&body, Vec::new())?;
    let row = |k: RowKind| body.rows().iter().find(|r| r.kind() == k).unwrap().id().index();
    let vns = vessel("central veins");
    for (b_key, (owner, sp_key)) in [
        ("pulmonary bed", ("RS", "pleural space")),
        ("splanchnic bed", ("GI", "abdominal space")),
    ] {
        let at = site::<CapillaryBed>(b_key);
        let enc = row(algebraic(
            owner,
            "enclosure_pressure",
            Context::Site(site::<EnclosedSpace>(sp_key)),
        ));
        let tis = row(algebraic("FL", "interstitial pressure", Context::Site(at)));
        let lym = row(algebraic("FL", "lymph", Context::Edge { from: at, to: vns }));
        let read = |sw: f64, own: f64| -> Result<[f64; 2], InitializationFailure> {
            let mut ws = sys.workspace();
            for sl in 0..ws.fitted_slots().start {
                let idx = sl % sys.rows();
                let u = &mut ws.unknowns_mut()[sl];
                if idx == enc {
                    *u += sw;
                } else if idx == tis {
                    *u += sw + own;
                } else if idx == lym {
                    *u = 0.0;
                }
            }
            let res = sys.stage_residuals(&ws, ws.legs_of(0)[0])?;
            Ok([res[tis], res[lym]])
        };
        let [still, fl] = read(0.0, 0.0)?;
        for sw in [-1.0, 1.0] {
            let [moved, swung] = read(sw, 0.0)?;
            assert!((moved - still).abs() <= 1e-12 && (swung - fl).abs() <= 1e-12 * fl.abs());
            assert!((read(0.0, sw)?[1] - fl).abs() >= 1e-2 * fl.abs());
        }
    }
    Ok(())
}

#[test]
fn standing_gravity_tubule_reclaim_posture_settle_and_replay_gates() -> Result<(), InitializationFailure> {
    let body = arena_body()?;
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"stand")),
        anchor_moment(),
        BoundaryInput::Posture(Posture::new(Measure::new(1.0)?, Legs::Standing)?),
    );
    let g_sys = arena_sys(&body, vec![ev])?;
    let g_ws = g_sys.workspace();
    let (_, block) = g_sys.stage(&g_ws, g_ws.legs_of(0)[0])?;
    let vw = block.view();
    let idx = |k: RowKind| body.rows().iter().find(|r| r.kind() == k).unwrap().id().index();
    let store = idx(amount(
        site::<TissueSite>("body"),
        Space::Elastic,
        Species::Energy,
    ));
    let fl = idx(algebraic(
        "CV",
        "circulation",
        Context::Edge {
            from: vessel("systemic arteries"),
            to: bed("leg bed"),
        },
    ));
    let slope: f64 = (vw.row_offsets()[store]..vw.row_offsets()[store + 1])
        .filter(|&e| [fl, body.rows().len() + fl].contains(&vw.columns()[e].index()))
        .map(|e| vw.values()[e])
        .sum();
    assert!((slope + 70.0 * 0.01).abs() < 1e-9);

    let sys = arena_sys(&body, Vec::new())?;
    let mut ws1 = sys.workspace();
    for r in body
        .rows()
        .iter()
        .filter(|r| lumen_ion(r, &[Species::Sodium, Species::Potassium, Species::Chloride]))
    {
        ws1.unknowns_mut()[r.id().index()] = 0.0;
    }
    assert!(sys.stage(&ws1, ws1.legs_of(0)[0]).is_ok());

    let mut ws2 = sys.workspace();
    for sl in 0..ws2.fitted_slots().start {
        if matches!(
            body.rows()[sl % sys.rows()].kind(),
            RowKind::Amount {
                species: Species::Chloride,
                ..
            }
        ) {
            ws2.unknowns_mut()[sl] = 0.0;
        }
    }
    let tub_cl = body
        .rows()
        .iter()
        .find(|r| lumen_ion(r, &[Species::Chloride]))
        .unwrap();
    assert!(sys.stage(&ws2, ws2.legs_of(0)[0])?.0[tub_cl.id().index()] <= 0.0);

    let solved5 = Solved::new(5 * MILLISECOND);
    let flat = settled(&solved5, Vec::new());
    let ramp: Vec<_> = (0..=20_u64)
        .map(|s| {
            let legs = if s < 10 {
                Legs::Horizontal
            } else {
                Legs::SeatedDependent
            };
            posture_at(
                5 * SECOND + s * SECOND / 2,
                &[b's', s as u8],
                s as f64 / 20.0,
                legs,
            )
        })
        .collect();
    for ([fp, fr, fo, ff, ft], fs) in [flat] {
        for ([p, r, o, f, t], sw) in [
            settled(
                &solved5,
                vec![posture_at(5 * SECOND, b"stand", 1.0, Legs::Standing)],
            ),
            settled(&solved5, ramp.clone()),
        ] {
            assert!(p > fp && r > fr && o < fo && o / r < fo / fr);
            assert!(f < ff && f > 0.95 * ff && t > ft && t < 0.8 && sw < 1.0 && fs < 1.0);
        }
    }

    struct Ticks(Cell<u64>);
    impl WallClock for Ticks {
        fn elapsed_ns(&self) -> Option<u64> {
            self.0.set(self.0.get() + 90 * MILLISECOND);
            Some(self.0.get())
        }
        fn source(&self) -> ClockSource {
            ClockSource::Scripted
        }
    }
    let (step, step2) = (3 * MILLISECOND, 6 * MILLISECOND);
    let case = SliceCase::new()?;
    let clock = Ticks(Cell::new(0));
    let (first, second) = (|| reference(step), || reference(step2));
    let floor = reference(step).resolution().minimum_interval_ns().get();
    let plan = ReplayPlan {
        clock: &clock,
        simulated_per_wall: 1,
        chunks: vec![70 * MILLISECOND, 130 * MILLISECOND + 1],
        resume_every: 1000,
        chance: Some(ChancePlan {
            second_policy: &second,
            reference: &first,
            event_tolerance_ns: floor,
        }),
    };
    let ev_all = replay_gates(&case, &first, &plan).unwrap();
    let (st_m, cr_s) = (MemoryStore::default(), reference(step));
    let (known, withheld) = (
        case.admit(&cr_s, &st_m).unwrap(),
        case.admit_withheld(&cr_s, &st_m).unwrap(),
    );
    assert_eq!(ev_all.run(), known.record().identity().digest());
    assert_eq!(withheld.record().identity().digest(), ev_all.run());
    assert_ne!(
        known.record().digests().waiting,
        withheld.record().digests().waiting
    );
    let fence = anchor_moment().nanoseconds() + SECOND;
    let evs = case.events().unwrap();
    assert!(
        evs.len() == 2
            && evs.iter().all(|e| e.at().nanoseconds() == fence)
            && case.end().nanoseconds() > fence
    );
    let stream = LawName {
        owner: Musculoskeletal::CARD,
        local: "stir",
    };
    for g in [
        ReplayGate::Pace,
        ReplayGate::Resume,
        ReplayGate::LateAdmission,
        ReplayGate::Rewind,
        ReplayGate::ExtraEvaluation,
        ReplayGate::StepPolicy,
        ReplayGate::NonPerturbation,
    ] {
        let of = ev_all.of(g);
        assert!(of.gate() == g && of.run() == ev_all.run() && of.runs().len() >= 2);
        let [stir] = of.fired() else { panic!() };
        assert!((stir.stream(), stir.ordinal()) == (stream, 0) && stir.at().nanoseconds() < fence);
    }
    assert_eq!(ev_all.of(ReplayGate::Pace).clock(), Some(ClockSource::Scripted));
    assert_eq!(ev_all.of(ReplayGate::StepPolicy).tolerance_ns(), Some(floor));
    Ok(())
}

#[test]
fn the_slice_compiles_initializes_closes_and_regulates_itself() {
    let solved = Solved::new(MILLISECOND);
    check_ring_and_provenance(&solved).unwrap();
    check_closure_and_loops(&solved).unwrap();
    check_dynamics(&solved);
}

#[test]
fn one_admission_solve_admits_each_start_to_the_bits_its_own_admission_gives() {
    let case = SliceCase::new().unwrap();
    let starts: [(Box<dyn CoupledSolver>, bool); 4] = [
        (Box::new(ng_solver::Core::new(10 * MILLISECOND)), false),
        (Box::new(ng_solver::Core::new(10 * MILLISECOND)), true),
        (Box::new(ng_solver::Core::new(5 * MILLISECOND)), false),
        (Box::new(reference(3 * MILLISECOND)), false),
    ];
    let body = case.body();
    for (core, withheld) in &starts {
        let core = &**core;
        let (sh_links, own_links) = (MemoryStore::default(), MemoryStore::default());
        let sh = if *withheld {
            case.admit_withheld(core, &sh_links)
        } else {
            case.admit(core, &sh_links)
        }
        .unwrap();
        let inputs = if *withheld {
            Vec::new()
        } else {
            case.events().unwrap()
        };
        let (pkt, lens) = (arena_packet(body).unwrap(), arena_lens(body).unwrap());
        let own = admit_at(
            body,
            pkt,
            BoundaryPort::new(inputs).unwrap(),
            core,
            &lens,
            anchor_moment(),
            &own_links,
        )
        .unwrap();
        let (sh, own) = (sh.record(), own.session.record());
        assert_eq!(sh.identity().digest(), own.identity().digest());
        assert_eq!(
            (sh.digests(), sh.seal().digest()),
            (own.digests(), own.seal().digest())
        );
    }
}
