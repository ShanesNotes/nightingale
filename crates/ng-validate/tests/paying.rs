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

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}
fn origin() -> Position {
    Position::new(measure(0.0), measure(0.0), measure(0.0))
}
fn key(local: &'static str) -> ParameterKey {
    ParameterKey::new(local)
}
fn lead(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn amt(site: SiteId, space: Space, species: Species) -> RowKind {
    RowKind::Amount { site, space, species }
}

fn supplied<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    supply: &Parameter<'b, Boundary, Rate<Q>>,
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(name)?.route;
    let rate = laws.kernel(|mut k| {
        let r = k.parameter(supply);
        k.finish(r, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn cleared<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    name: &'static str,
    speed: &Parameter<'b, Boundary, Rate<Dimensionless>>,
    cls: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(name)?.route;
    let held = route.amount::<Q>();
    let rate = laws.kernel(|mut k| {
        let (h, z, sp) = (k.read(&held), k.zero(), k.parameter(speed));
        let r = k.relax(h, z, sp);
        k.finish(r, laws.every_mode(), cls)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}

fn pass_bed_heat<'b>(mt: &mut FragmentBuilder<'b, Metabolism>, ports: &MetabolismPorts<'b>, cls: RateClass) {
    let route = ports.bed_heat(mt);
    let stored = route.from_amount::<Energy>();
    let sp = mt.site_parameter::<CapillaryBed, Rate<Dimensionless>>(
        key("mt.test-bed-heat-speed"),
        Admissible::nonnegative(),
    );
    let passing = mt.site_kernel(|mut k| {
        let (h, z, s) = (k.at_site(&stored), k.zero(), k.site_parameter(&sp));
        let v = k.relax(h, z, s);
        k.finish(v, mt.every_mode(), cls)
    });
    mt.transfer_at(&route, passing);
}

fn add_common_bench_params(p: &mut ParameterPacket<SyntheticFixture>) -> Result<(), AdmissionError> {
    let (body, beds) = (Binding::Body, Binding::Class(Class::CapillaryBed));
    p.synthetic(
        key("mt.test-demand"),
        beds,
        measure::<Rate<Glucose>>(DEMAND),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("mt.test-oxygen-half"),
        beds,
        measure::<Oxygen>(OXYGEN_HALF),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("mt.test-bed-heat-speed"),
        beds,
        measure::<Rate<Dimensionless>>(BED_HEAT_SPEED),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("bench.glucose-supply"),
        body,
        measure::<Rate<Glucose>>(GLUCOSE_SUPPLY),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("bench.oxygen-supply"),
        body,
        measure::<Rate<Oxygen>>(OXYGEN_SUPPLY),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("bench.out-speed"),
        body,
        measure::<Rate<Dimensionless>>(OUT_SPEED),
        SYNTHETIC,
    )?;
    p.synthetic(
        key("bench.heat-speed"),
        body,
        measure::<Rate<Dimensionless>>(HEAT_SPEED),
        SYNTHETIC,
    )?;
    Ok(())
}

fn bench_policy(body: &CompiledBody) -> Result<CertificatePolicy, AdmissionError> {
    let wins = SlidingWindows::new(NonZeroU64::new(60 * SECOND).unwrap(), END_S * SECOND).unwrap();
    struct Pol(QuantityId);
    impl Visit for Pol {
        type Output = Result<QuantityPolicy, AdmissionError>;
        fn visit<Q: Substance>(self) -> Self::Output {
            QuantityPolicy::new(self.0, measure::<Q>(1e-9), measure(1e-12), measure::<Q>(1e4))
        }
    }
    let basis = body.conserved_basis();
    let qs = basis
        .ids()
        .map(|q| match q.book() {
            Book::Element(_) => QuantityPolicy::element(q, measure(1e-9), measure(1e-12), measure(1e4)),
            Book::Charge => QuantityPolicy::charge(q, measure::<Charge>(1e-9), measure(1e-12)),
            Book::Energy => Species::Energy.visit(Pol(q)),
            Book::Of(sp) => sp.visit(Pol(q)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, wins)
}

fn extents(body: &CompiledBody, s: &Session<'_, Running>, at_ns: u64) -> Vec<f64> {
    let mut cols: Vec<ColumnId> = body
        .instances()
        .iter()
        .filter_map(|i| match i.target() {
            Target::Column(c) => Some(c),
            Target::Row(_) => None,
        })
        .collect();
    cols.sort();
    cols.dedup();
    for seg in s.conservation().newest_first() {
        let seg = seg.unwrap();
        let iv = seg.interval();
        if iv.start().nanoseconds() < at_ns && at_ns <= iv.end().nanoseconds() {
            let pc = Interval::new(iv.start(), SimTime::from_ns(at_ns)).unwrap();
            let rch = |c: Curve<'_>| lead(c.on(pc).unwrap()[1]);
            let mut ext = vec![0.0; body.columns().len()];
            for col in cols {
                let (fw, rv) = seg.exchange(col);
                ext[col.index()] = rch(fw) - rch(rv);
            }
            return ext;
        }
    }
    panic!("no segment");
}

#[derive(Debug)]
struct Faulted {
    kind: EngineFaultKind,
    refused: Option<RowKind>,
    lowest: f64,
}

type BenchOut<'m> = (Session<'m, Running>, Vec<f64>, Vec<f64>, f64);

fn run_bench<'m>(
    body: &'m CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    core: &'m ReferenceIntegrator,
    store: &'m MemoryStore,
) -> Result<BenchOut<'m>, Faulted> {
    let s = admit_fixture(body, packet, BoundaryPort::new(Vec::new()).unwrap(), core, store).unwrap();
    let amounts = || {
        body.rows()
            .iter()
            .filter(|r| matches!(r.kind(), RowKind::Amount { .. }))
    };
    let s = match run_until(s, SimTime::from_ns(END_S * SECOND)) {
        Ok(s) => s,
        Err(f) => {
            let refused = match f.fault().last_refusal() {
                Some(NumericalRefusal::TrialDomain { source }) => {
                    match body.refusal_sources()[source.index()] {
                        RefusalSource::Row { row } => Some(body.rows()[row.index()].kind()),
                        _ => None,
                    }
                }
                _ => None,
            };
            let v = f.record().accepted();
            let lowest = amounts()
                .map(|r| lead(v.value(r.id())))
                .fold(f64::INFINITY, |lo, h| if h < lo { h } else { lo });
            return Err(Faulted {
                kind: f.fault().kind(),
                refused,
                lowest,
            });
        }
    };
    certify(&s.conservation(), &bench_policy(body).unwrap()).unwrap();
    let (from, to) = (
        extents(body, &s, FROM_S * SECOND),
        extents(body, &s, END_S * SECOND),
    );
    let receipt = body
        .columns()
        .iter()
        .enumerate()
        .filter(|(_, c)| c.receipt().is_some_and(|r| r.boundary() == "chemical energy"))
        .map(|(i, _)| to[i])
        .sum();
    Ok((s, from, to, receipt))
}

fn heat_at_end(body: &CompiledBody, s: &Session<'_, Running>, bed: SiteId) -> f64 {
    let row = body
        .rows()
        .iter()
        .find(|r| r.kind() == amt(bed, Space::Thermal, Species::Energy))
        .unwrap();
    lead(s.record().accepted().value(row.id()))
}

#[derive(Clone, Copy, Debug)]
struct Variant {
    paid: bool,
    work: f64,
    raised: bool,
}

#[derive(Debug)]
struct Settled {
    mean_burn_energy: f64,
    mean_to_core: f64,
    bed_heat_at_end: f64,
    receipt_over_run: f64,
}

fn built(variant: Variant) -> Result<(CompiledBody, SiteId, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()).id();
    let bed = map.site::<CapillaryBed>("muscle bed", origin()).id();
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
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    sc.pool::<Energy>(root, Space::Elastic)?;
    sc.pool::<Energy>(root, Space::Thermal)?;
    sc.energy_content::<Glucose>(measure(GLUCOSE_ENERGY))?;
    if variant.paid {
        sc.pay_work(Work::Walls, bed)?;
    }
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    sc.boundary::<Glucose>("glucose in", into, bed, ist)?;
    sc.boundary::<Glucose>("glucose out", out, bed, ist)?;
    sc.boundary::<Oxygen>("oxygen in", into, bed, ist)?;
    sc.boundary::<Oxygen>("oxygen out", out, bed, ist)?;
    sc.boundary::<CarbonDioxide>("carbon dioxide out", out, bed, ist)?;
    sc.boundary::<Water>("water out", out, bed, ist)?;
    sc.boundary::<Energy>("heat", out, root, Space::Thermal)?;
    let cls = RateClass::new(RateBand::Minutes, 10 * SECOND)?;
    let body = assemble(sc, |mut b| {
        let (mut mt, mt_p) = b.metabolism(None)?.parts();
        let burn = mt.reaction::<CapillaryBed, Glucose, _>(
            "test burn",
            Proportions::<Glucose>::using(ist)
                .uses::<Oxygen, 6>(ist)
                .makes::<CarbonDioxide, 6>(ist)
                .makes::<Water, 6>(ist)
                .energy_into(Space::Thermal),
        );
        let dem = mt
            .site_parameter::<CapillaryBed, Rate<Glucose>>(key("mt.test-demand"), Admissible::nonnegative());
        let rd = mt.site_parameter::<CapillaryBed, Rate<Glucose>>(
            key("mt.test-work-read"),
            Admissible::nonnegative(),
        );
        let hf =
            mt.site_parameter::<CapillaryBed, Oxygen>(key("mt.test-oxygen-half"), Admissible::positive());
        let o2 = burn.amount::<Oxygen>();
        let r_b = mt.site_kernel(|mut k| {
            let (d, r, h, ox1, ox2) = (
                k.site_parameter(&dem),
                k.site_parameter(&rd),
                k.site_parameter(&hf),
                k.at_site(&o2),
                k.at_site(&o2),
            );
            let tot = k.add(d, r);
            let rch = k.add(ox2, h);
            let q = k.divide(ox1, rch);
            let sh = k.as_dimension::<_, Dimensionless>(q);
            let v = k.scale(tot, sh);
            k.finish(v, mt.every_mode(), cls)
        });
        mt.react_at(&burn, r_b);
        pass_bed_heat(&mut mt, &mt_p, cls);
        b.add(mt.finish());

        let (mut cv, cv_p) = b.cardiovascular()?.parts();
        let wk = cv.parameter::<Rate<Energy>>(key("cv.test-wall-work"), Admissible::nonnegative());
        let paid = cv_p.wall_work(&mut cv);
        let w_k = cv.kernel(|mut k| {
            let v = k.parameter(&wk);
            k.finish(v, cv.every_mode(), cls)
        });
        cv.transfer(Transfer::new(&paid, w_k));
        let shed = cv.parameter::<Rate<Dimensionless>>(key("cv.test-shed-speed"), Admissible::positive());
        let st = cv_p.dissipation(&mut cv);
        let s_k = cv.kernel(|mut k| {
            let (h, z, sp) = (k.read(&st.amount::<Energy>()), k.zero(), k.parameter(&shed));
            let v = k.relax(h, z, sp);
            k.finish(v, cv.every_mode(), cls)
        });
        cv.transfer(Transfer::new(&st, s_k));
        b.add(cv.finish());

        let (mut bd, bd_p) = b.boundary()?.parts();
        let gl = bd.parameter::<Rate<Glucose>>(key("bench.glucose-supply"), Admissible::nonnegative());
        let ox = bd.parameter::<Rate<Oxygen>>(key("bench.oxygen-supply"), Admissible::nonnegative());
        let os = bd.parameter::<Rate<Dimensionless>>(key("bench.out-speed"), Admissible::nonnegative());
        let hs = bd.parameter::<Rate<Dimensionless>>(key("bench.heat-speed"), Admissible::nonnegative());
        supplied(&mut bd, &bd_p, "glucose in", &gl, cls)?;
        supplied(&mut bd, &bd_p, "oxygen in", &ox, cls)?;
        cleared::<Glucose>(&mut bd, &bd_p, "glucose out", &os, cls)?;
        cleared::<Oxygen>(&mut bd, &bd_p, "oxygen out", &os, cls)?;
        cleared::<CarbonDioxide>(&mut bd, &bd_p, "carbon dioxide out", &os, cls)?;
        cleared::<Water>(&mut bd, &bd_p, "water out", &os, cls)?;
        cleared::<Energy>(&mut bd, &bd_p, "heat", &hs, cls)?;
        b.add(bd.finish());
        b.compile()
    })?;
    Ok((body, bed, root))
}

fn ran(variant: Variant) -> Result<Settled, Faulted> {
    let (body, bed, root) = built(variant).unwrap();
    let mut p = ParameterPacket::new();
    add_common_bench_params(&mut p).unwrap();
    let rd = if variant.raised {
        variant.work / GLUCOSE_ENERGY
    } else {
        0.0
    };
    p.synthetic(
        key("mt.test-work-read"),
        Binding::Class(Class::CapillaryBed),
        measure::<Rate<Glucose>>(rd),
        SYNTHETIC,
    )
    .unwrap();
    p.synthetic(
        key("cv.test-wall-work"),
        Binding::Body,
        measure::<Rate<Energy>>(variant.work),
        SYNTHETIC,
    )
    .unwrap();
    p.synthetic(
        key("cv.test-shed-speed"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(SHED_SPEED),
        SYNTHETIC,
    )
    .unwrap();
    let ist = Space::Interstitium;
    p.start(
        amt(bed, ist, Species::Water),
        measure::<Water>(1_000.0),
        SYNTHETIC,
    )
    .unwrap();
    p.start(
        amt(bed, ist, Species::Glucose),
        measure::<Glucose>(1.0),
        SYNTHETIC,
    )
    .unwrap();
    p.start(amt(bed, ist, Species::Oxygen), measure::<Oxygen>(10.0), SYNTHETIC)
        .unwrap();
    p.start(
        amt(bed, ist, Species::CarbonDioxide),
        measure::<CarbonDioxide>(6.0),
        SYNTHETIC,
    )
    .unwrap();
    p.start(
        amt(bed, Space::Thermal, Species::Energy),
        measure::<Energy>(150.0),
        SYNTHETIC,
    )
    .unwrap();
    p.start(
        amt(root, Space::Elastic, Species::Energy),
        measure::<Energy>(10.0),
        SYNTHETIC,
    )
    .unwrap();
    p.start(
        amt(root, Space::Thermal, Species::Energy),
        measure::<Energy>(200.0),
        SYNTHETIC,
    )
    .unwrap();

    let (core, store) = (ReferenceIntegrator::new(10 * SECOND), MemoryStore::default());
    let (s, from, to, receipt_over_run) = run_bench(&body, p, &core, &store)?;
    let rate = |loc| {
        let idx = body
            .columns()
            .iter()
            .position(|c| c.origin().local == loc)
            .unwrap();
        (to[idx] - from[idx]) / (END_S - FROM_S) as f64
    };
    Ok(Settled {
        mean_burn_energy: rate("test burn") * GLUCOSE_ENERGY,
        mean_to_core: rate("bed heat"),
        bed_heat_at_end: heat_at_end(&body, &s, bed),
        receipt_over_run,
    })
}

#[derive(Clone, Copy, Debug)]
struct PumpVariant {
    work: [f64; 2],
    raised: bool,
}

#[derive(Debug)]
struct PumpSettled {
    mean_burn_energy: [f64; 2],
    mean_to_core: [f64; 2],
    mean_pump_work: [f64; 2],
    bed_heat_at_end: [f64; 2],
    receipt_over_run: f64,
}

fn pump_built(variant: PumpVariant) -> Result<(CompiledBody, [SiteId; 2], SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()).id();
    let b1 = map.site::<CapillaryBed>("first bed", origin()).id();
    let b2 = map.site::<CapillaryBed>("second bed", origin()).id();
    map.contain(root, vessel);
    for b in [b1, b2] {
        map.contain(root, b);
        map.connect(Network::Vascular, vessel, b);
        map.connect(Network::Vascular, b, vessel);
    }
    let mut sc = Schema::new(map.finish()?)?;
    for sp in [Space::Plasma, Space::Lumen] {
        sc.leave_out(sp, "pump bench");
    }
    for sp in [Space::Interstitium, Space::Cells] {
        sc.carry::<Sodium, CapillaryBed>(sp);
        sc.carry::<Potassium, CapillaryBed>(sp);
    }
    let cells = Space::Cells;
    sc.carry::<Glucose, CapillaryBed>(cells);
    sc.carry::<Oxygen, CapillaryBed>(cells);
    sc.carry::<CarbonDioxide, CapillaryBed>(cells);
    sc.carry::<Energy, CapillaryBed>(Space::Thermal);
    sc.pool::<Energy>(root, Space::Thermal)?;
    sc.energy_content::<Glucose>(measure(GLUCOSE_ENERGY))?;
    sc.pay_pumps()?;
    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    for ([gi, go, oi, oo, co, wo], bed) in [
        (
            [
                "first glucose in",
                "first glucose out",
                "first oxygen in",
                "first oxygen out",
                "first co2 out",
                "first water out",
            ],
            b1,
        ),
        (
            [
                "second glucose in",
                "second glucose out",
                "second oxygen in",
                "second oxygen out",
                "second co2 out",
                "second water out",
            ],
            b2,
        ),
    ] {
        sc.boundary::<Glucose>(gi, into, bed, cells)?;
        sc.boundary::<Glucose>(go, out, bed, cells)?;
        sc.boundary::<Oxygen>(oi, into, bed, cells)?;
        sc.boundary::<Oxygen>(oo, out, bed, cells)?;
        sc.boundary::<CarbonDioxide>(co, out, bed, cells)?;
        sc.boundary::<Water>(wo, out, bed, cells)?;
    }
    sc.boundary::<Energy>("heat", out, root, Space::Thermal)?;
    let cls = RateClass::new(RateBand::Minutes, 10 * SECOND)?;
    let body = assemble(sc, |mut b| {
        let (mut fl, fl_p) = b.fluids()?.parts();
        let ww = fl_p.cell_membrane::<CapillaryBed, Water>(&mut fl);
        let sw = fl.site_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, fl.every_mode(), cls)
        });
        fl.transfer_at(&ww, sw);
        let kw = fl_p.cell_membrane::<CapillaryBed, Potassium>(&mut fl);
        let nw = fl_p.cell_membrane::<CapillaryBed, Sodium>(&mut fl);
        let pumps = fl_p.paid_pump_work(&mut fl);
        let jp = fl.site_parameter::<CapillaryBed, Rate<Potassium>>(
            key("fl.test-pump-k-rate"),
            Admissible::nonnegative(),
        );
        let npk =
            fl.parameter::<Quotient<Sodium, Potassium>>(key("fl.test-na-per-k"), Admissible::positive());
        let epk =
            fl.parameter::<Quotient<Energy, Potassium>>(key("fl.test-energy-per-k"), Admissible::positive());
        let lsp = fl.parameter::<Rate<Dimensionless>>(key("fl.test-ion-leak-speed"), Admissible::positive());
        let (ki, kc) = (kw.from_amount::<Potassium>(), kw.to_amount::<Potassium>());
        let kf = fl.site_kernel(|mut k| {
            let (pm, sp, ins, outs) = (
                k.site_parameter(&jp),
                k.parameter(&lsp),
                k.at_site(&kc),
                k.at_site(&ki),
            );
            let lk = k.relax(ins, outs, sp);
            let net = k.subtract(pm, lk);
            k.finish(net, fl.every_mode(), cls)
        });
        fl.transfer_at(&kw, kf);
        let (ni, nc) = (nw.from_amount::<Sodium>(), nw.to_amount::<Sodium>());
        let nf = fl.site_kernel(|mut k| {
            let (pm, rt, sp, ins, outs) = (
                k.site_parameter(&jp),
                k.parameter(&npk),
                k.parameter(&lsp),
                k.at_site(&nc),
                k.at_site(&ni),
            );
            let no = k.multiply(pm, rt);
            let no = k.as_dimension::<_, Rate<Sodium>>(no);
            let lk = k.relax(outs, ins, sp);
            let net = k.subtract(lk, no);
            k.finish(net, fl.every_mode(), cls)
        });
        fl.transfer_at(&nw, nf);
        let pp = fl.site_kernel(|mut k| {
            let (pm, pk) = (k.site_parameter(&jp), k.parameter(&epk));
            let pr = k.multiply(pm, pk);
            let pw = k.as_dimension::<_, Rate<Energy>>(pr);
            k.finish(pw, fl.every_mode(), cls)
        });
        pumps.post(&mut fl, pp);
        b.add(fl.finish());

        let (mut mt, mt_p) = b.metabolism(None)?.parts();
        let burn = mt.reaction::<CapillaryBed, Glucose, _>(
            "cell burn",
            Proportions::<Glucose>::using(cells)
                .uses::<Oxygen, 6>(cells)
                .makes::<CarbonDioxide, 6>(cells)
                .makes::<Water, 6>(cells)
                .energy_into(Space::Thermal),
        );
        let dem = mt
            .site_parameter::<CapillaryBed, Rate<Glucose>>(key("mt.test-demand"), Admissible::nonnegative());
        let hf =
            mt.site_parameter::<CapillaryBed, Oxygen>(key("mt.test-oxygen-half"), Admissible::positive());
        let per_e = variant.raised.then(|| {
            mt.parameter::<Quotient<Glucose, Energy>>(
                key("mt.test-glucose-per-energy"),
                Admissible::positive(),
            )
        });
        let p_rd = variant.raised.then(|| mt_p.pump_work());
        let o2 = burn.amount::<Oxygen>();
        let r_b = mt.site_kernel(|mut k| {
            let (bs, h) = (k.site_parameter(&dem), k.site_parameter(&hf));
            let tot = match (&p_rd, &per_e) {
                (Some(rd), Some(pe)) => {
                    let pw = rd.at_bed(&mut k);
                    let p = k.parameter(pe);
                    let ex = k.multiply(pw, p);
                    let ex = k.as_dimension::<_, Rate<Glucose>>(ex);
                    k.add(bs, ex)
                }
                _ => bs,
            };
            let (ox1, ox2) = (k.at_site(&o2), k.at_site(&o2));
            let rch = k.add(ox2, h);
            let q = k.divide(ox1, rch);
            let sh = k.as_dimension::<_, Dimensionless>(q);
            let v = k.scale(tot, sh);
            k.finish(v, mt.every_mode(), cls)
        });
        mt.react_at(&burn, r_b);
        pass_bed_heat(&mut mt, &mt_p, cls);
        b.add(mt.finish());

        let (mut bd, bd_p) = b.boundary()?.parts();
        let gl = bd.parameter::<Rate<Glucose>>(key("bench.glucose-supply"), Admissible::nonnegative());
        let ox = bd.parameter::<Rate<Oxygen>>(key("bench.oxygen-supply"), Admissible::nonnegative());
        let os = bd.parameter::<Rate<Dimensionless>>(key("bench.out-speed"), Admissible::nonnegative());
        let hs = bd.parameter::<Rate<Dimensionless>>(key("bench.heat-speed"), Admissible::nonnegative());
        for n in ["first glucose in", "second glucose in"] {
            supplied(&mut bd, &bd_p, n, &gl, cls)?;
        }
        for n in ["first oxygen in", "second oxygen in"] {
            supplied(&mut bd, &bd_p, n, &ox, cls)?;
        }
        for n in ["first glucose out", "second glucose out"] {
            cleared::<Glucose>(&mut bd, &bd_p, n, &os, cls)?;
        }
        for n in ["first oxygen out", "second oxygen out"] {
            cleared::<Oxygen>(&mut bd, &bd_p, n, &os, cls)?;
        }
        for n in ["first co2 out", "second co2 out"] {
            cleared::<CarbonDioxide>(&mut bd, &bd_p, n, &os, cls)?;
        }
        for n in ["first water out", "second water out"] {
            cleared::<Water>(&mut bd, &bd_p, n, &os, cls)?;
        }
        cleared::<Energy>(&mut bd, &bd_p, "heat", &hs, cls)?;
        b.add(bd.finish());
        b.compile()
    })?;
    Ok((body, [b1, b2], root))
}

fn pump_ran(variant: PumpVariant) -> Result<PumpSettled, Faulted> {
    let (body, beds, root) = pump_built(variant).unwrap();
    assert!(
        body.columns()
            .iter()
            .all(|c| c.receipt().is_none_or(|r| r.boundary() != "chemical energy"))
    );
    let mut p = ParameterPacket::new();
    add_common_bench_params(&mut p).unwrap();
    let epk = 10.0;
    for (bed, wk) in beds.into_iter().zip(variant.work) {
        p.synthetic(
            key("fl.test-pump-k-rate"),
            Binding::Site(bed),
            measure::<Rate<Potassium>>(wk / epk),
            SYNTHETIC,
        )
        .unwrap();
    }
    p.synthetic(
        key("fl.test-na-per-k"),
        Binding::Body,
        measure::<Quotient<Sodium, Potassium>>(1.5),
        SYNTHETIC,
    )
    .unwrap();
    p.synthetic(
        key("fl.test-energy-per-k"),
        Binding::Body,
        measure::<Quotient<Energy, Potassium>>(epk),
        SYNTHETIC,
    )
    .unwrap();
    p.synthetic(
        key("fl.test-ion-leak-speed"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(0.1),
        SYNTHETIC,
    )
    .unwrap();
    if variant.raised {
        p.synthetic(
            key("mt.test-glucose-per-energy"),
            Binding::Body,
            measure::<Quotient<Glucose, Energy>>(1.0 / GLUCOSE_ENERGY),
            SYNTHETIC,
        )
        .unwrap();
    }
    for (bed, wk) in beds.into_iter().zip(variant.work) {
        for sp in [Space::Interstitium, Space::Cells] {
            p.start(amt(bed, sp, Species::Water), measure::<Water>(1_000.0), SYNTHETIC)
                .unwrap();
            p.start(amt(bed, sp, Species::Sodium), measure::<Sodium>(100.0), SYNTHETIC)
                .unwrap();
            p.start(
                amt(bed, sp, Species::Potassium),
                measure::<Potassium>(100.0),
                SYNTHETIC,
            )
            .unwrap();
        }
        p.start(
            amt(bed, Space::Cells, Species::Glucose),
            measure::<Glucose>(1.0),
            SYNTHETIC,
        )
        .unwrap();
        p.start(
            amt(bed, Space::Cells, Species::Oxygen),
            measure::<Oxygen>(10.0),
            SYNTHETIC,
        )
        .unwrap();
        p.start(
            amt(bed, Space::Cells, Species::CarbonDioxide),
            measure::<CarbonDioxide>(6.0),
            SYNTHETIC,
        )
        .unwrap();
        p.start(
            amt(bed, Space::Thermal, Species::Energy),
            measure::<Energy>(150.0),
            SYNTHETIC,
        )
        .unwrap();
        let alg = RowKind::Algebraic(Slot {
            law: LawName {
                owner: "FL",
                local: "paid pump work",
            },
            at: Context::Site(bed),
        });
        p.start(alg, measure::<Rate<Energy>>(wk), SYNTHETIC).unwrap();
    }
    p.start(
        amt(root, Space::Thermal, Species::Energy),
        measure::<Energy>(200.0),
        SYNTHETIC,
    )
    .unwrap();

    let (core, store) = (ReferenceIntegrator::new(10 * SECOND), MemoryStore::default());
    let (s, from, to, receipt_over_run) = run_bench(&body, p, &core, &store)?;
    let rate_at = |loc, bed| {
        let idx = body
            .columns()
            .iter()
            .position(|c| c.origin().local == loc && c.context() == Context::Site(bed))
            .unwrap();
        (to[idx] - from[idx]) / (END_S - FROM_S) as f64
    };
    let [b0, b1] = beds;
    Ok(PumpSettled {
        mean_burn_energy: [
            rate_at("cell burn", b0) * GLUCOSE_ENERGY,
            rate_at("cell burn", b1) * GLUCOSE_ENERGY,
        ],
        mean_to_core: [rate_at("bed heat", b0), rate_at("bed heat", b1)],
        mean_pump_work: [rate_at("paid pump work", b0), rate_at("paid pump work", b1)],
        bed_heat_at_end: [heat_at_end(&body, &s, b0), heat_at_end(&body, &s, b1)],
        receipt_over_run,
    })
}

#[test]
fn with_the_burn_raised_by_the_work_the_beds_heat_passes_the_burn_less_the_work_to_the_core_store() {
    for work in [WORK, 2.0 * WORK] {
        let paid = ran(Variant {
            paid: true,
            work,
            raised: true,
        })
        .unwrap();
        let less = paid.mean_burn_energy - work;
        assert!((paid.mean_to_core - less).abs() <= 1e-6 * less && paid.receipt_over_run == 0.0);
    }

    // Unraised burn lowers bed heat by work / BED_HEAT_SPEED; excessive work faults at bed heat >= 0.
    let rcpt = ran(Variant {
        paid: false,
        work: WORK,
        raised: false,
    })
    .unwrap();
    assert!((rcpt.receipt_over_run - WORK * END_S as f64).abs() <= 1e-9 * rcpt.receipt_over_run);
    for work in [WORK, 2.0 * WORK] {
        let paid = ran(Variant {
            paid: true,
            work,
            raised: false,
        })
        .unwrap();
        let lower = rcpt.bed_heat_at_end - work / BED_HEAT_SPEED;
        assert!((paid.bed_heat_at_end - lower).abs() <= 1e-6 * lower && paid.receipt_over_run == 0.0);
    }
    let past_v = Variant {
        paid: true,
        work: PAST_THE_BURN,
        raised: true,
    };
    let flt = ran(past_v).unwrap_err();
    let bed = built(past_v).unwrap().1;
    assert_eq!(
        (flt.kind, flt.refused),
        (
            EngineFaultKind::NoAdmissibleStep,
            Some(amt(bed, Space::Thermal, Species::Energy))
        )
    );
    assert!(flt.lowest >= 0.0);

    // Per-bed paid pump work isolation, unraised pump heat settlement, and excessive pump work refusal.
    let base = pump_ran(PumpVariant {
        work: [WORK, WORK],
        raised: true,
    })
    .unwrap();
    let dbl = pump_ran(PumpVariant {
        work: [2.0 * WORK, WORK],
        raised: true,
    })
    .unwrap();
    for (st, wks) in [(&base, [WORK, WORK]), (&dbl, [2.0 * WORK, WORK])] {
        assert_eq!(st.receipt_over_run, 0.0);
        for (i, w) in wks.into_iter().enumerate() {
            let less = st.mean_burn_energy[i] - w;
            assert!(
                (st.mean_pump_work[i] - w).abs() <= 1e-9 * w
                    && (st.mean_to_core[i] - less).abs() <= 1e-6 * less
            );
        }
    }
    assert!(dbl.mean_burn_energy[0] > base.mean_burn_energy[0] + 0.5 * WORK);
    assert!((dbl.mean_burn_energy[1] - base.mean_burn_energy[1]).abs() <= 1e-9 * base.mean_burn_energy[1]);
    assert!((dbl.bed_heat_at_end[1] - base.bed_heat_at_end[1]).abs() <= 1e-9 * base.bed_heat_at_end[1]);

    let zero = pump_ran(PumpVariant {
        work: [0.0, 0.0],
        raised: false,
    })
    .unwrap();
    let wkg = pump_ran(PumpVariant {
        work: [WORK, 2.0 * WORK],
        raised: false,
    })
    .unwrap();
    assert_eq!((zero.receipt_over_run, wkg.receipt_over_run), (0.0, 0.0));
    for (i, w) in [WORK, 2.0 * WORK].into_iter().enumerate() {
        let lower = zero.bed_heat_at_end[i] - w / BED_HEAT_SPEED;
        assert!((wkg.bed_heat_at_end[i] - lower).abs() <= 1e-6 * lower);
    }

    let pv = PumpVariant {
        work: [PAST_THE_BURN, WORK],
        raised: true,
    };
    let p_flt = pump_ran(pv).unwrap_err();
    let b0 = pump_built(pv).unwrap().1[0];
    assert_eq!(
        (p_flt.kind, p_flt.refused),
        (
            EngineFaultKind::NoAdmissibleStep,
            Some(amt(b0, Space::Thermal, Species::Energy))
        )
    );
    assert!(p_flt.lowest >= 0.0);
}
