use Element::{Carbon, Hydrogen, Nitrogen, Oxygen as ElO};
use Species::{
    AminoAcids as SpAA, BodyProtein as SpBP, CarbonDioxide as SpCO2, Creatinine as SpCr, Energy as SpE,
    Glucose as SpGlu, Glycogen as SpGly, Lactate as SpLac, Oxygen as SpO2, Urea as SpUrea, Water as SpH2O,
};
use core::num::NonZeroU64;
use expect_test::expect;
use ng_contract::*;
use ng_record::{Running, Session, Step};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const RUN_SECONDS: u64 = 600;
const SYN: &str = "bench: synthetic";
const RATE: &str = "mt.rate";
const PARTNER: &str = "mt.partner-rate";
const REACTION: LawName = LawName {
    owner: <Metabolism as Owner>::CARD,
    local: "reaction",
};

fn hex(d: Digest) -> String {
    d.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}
fn num(v: Compensated) -> f64 {
    f64::from_bits(v.bits()[0])
}
fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}

fn burn<const N: u32, const M: u32>() -> Proportions<Glucose, N> {
    Proportions::<Glucose, N>::using(Space::Cells)
        .uses::<Oxygen, M>(Space::Cells)
        .makes::<CarbonDioxide, M>(Space::Cells)
        .makes::<Water, M>(Space::Cells)
        .energy_into(Space::Thermal)
}

fn paced<Q: Reactant, const N: u32>(
    laws: &mut FragmentBuilder<'_, Metabolism>,
    name: &'static str,
    prop: Proportions<Q, N>,
    key: &'static str,
    range: Option<ValidityRange<Rate<Q>>>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Minutes, 10 * SECOND)?;
    let rxn = laws.reaction::<CapillaryBed, Q, N>(name, prop);
    let rate =
        laws.site_parameter::<CapillaryBed, Rate<Q>>(ParameterKey::new(key), Admissible::nonnegative());
    let all = laws.every_mode();
    let kernel = laws.site_kernel(|mut k| {
        let r = k.site_parameter(&rate);
        k.finish(r, all, class)
    });
    if let Some(r) = range {
        laws.validity(&kernel, r);
    }
    laws.react_at(&rxn, kernel);
    Ok(())
}

fn bed<Q: Reactant, const N: u32>(
    carry: impl FnOnce(&mut Schema),
    prop: Proportions<Q, N>,
    range: Option<ValidityRange<Rate<Q>>>,
    partnered: bool,
) -> Result<(CompiledBody, SiteId), AdmissionError> {
    let orig = Position::new(m(0.0), m(0.0), m(0.0));
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", orig).id();
    let orig2 = Position::new(m(0.0), m(0.0), m(0.0));
    let vessel = map.site::<VesselSegment>("vessel", orig2).id();
    let orig3 = Position::new(m(0.0), m(0.0), m(0.0));
    let b = map.site::<CapillaryBed>("bed", orig3).id();
    map.contain(root, vessel);
    map.contain(root, b);
    map.connect(Network::Vascular, vessel, b);
    map.connect(Network::Vascular, b, vessel);
    let mut s = Schema::new(map.finish()?)?;
    for sp in [Space::Plasma, Space::Interstitium, Space::Lumen] {
        s.leave_out(sp, "the bench reacts in the cells alone");
    }
    s.carry::<Oxygen, CapillaryBed>(Space::Cells);
    s.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
    s.carry::<Energy, CapillaryBed>(Space::Thermal);
    carry(&mut s);
    s.energy_content::<Glucose>(m(1_000.0))?;
    s.energy_content::<Glycogen>(m(900.0))?;
    s.energy_content::<AminoAcids>(m(500.0))?;
    s.energy_content::<Urea>(m(200.0))?;
    s.energy_content::<BodyProtein>(m(450.0))?;
    s.energy_content::<Creatinine>(m(700.0))?;
    s.energy_content::<Lactate>(m(400.0))?;
    let body = assemble(s, |mut body| {
        let held = HeldDeclaration::<Metabolism>::new(Vec::new(), Vec::new(), SYN);
        let (mut laws, _) = body.hold(held)?.parts();
        paced(&mut laws, REACTION.local, prop, RATE, range)?;
        if partnered {
            paced(&mut laws, "partner", burn::<1, 6>(), PARTNER, None)?;
        }
        body.add(laws.finish());
        body.compile()
    })?;
    Ok((body, b))
}

fn policy(body: &CompiledBody, win: SlidingWindows) -> Result<CertificatePolicy, AdmissionError> {
    let basis = body.conserved_basis();
    let qs = basis
        .ids()
        .map(|q| match q.book() {
            Book::Element(_) => QuantityPolicy::element(q, m(1e-9), m(1e-12), m(1e4)),
            Book::Energy => QuantityPolicy::new(q, m::<Energy>(1e-9), m(1e-12), m::<Energy>(1e4)),
            other => panic!("{other:?}"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, win)
}

fn close_enough(got: f64, want: f64, read: &[f64]) -> bool {
    let sc: f64 = read.iter().chain([&got, &want]).map(|v| v.abs()).sum();
    (got - want).abs() <= 2.0 * f64::EPSILON * sc
}

struct Run {
    amounts: Vec<(Species, f64, f64)>,
    turnovers: f64,
    books: Vec<Book>,
}

impl Run {
    fn amount(&self, sp: Species) -> (f64, f64) {
        self.amounts
            .iter()
            .find(|a| a.0 == sp)
            .map(|&(_, w, n)| (w, n))
            .expect("pool")
    }
    fn moves(&self, counts: &[(Species, i64)], turn: f64) {
        assert!(close_enough(self.turnovers, turn, &[]));
        for &(sp, c) in counts {
            let ((w, n), want) = (self.amount(sp), c as f64 * turn);
            assert!(close_enough(n - w, want, &[w, n]));
        }
    }
}

fn packet<Q: Reactant>(body: &CompiledBody, rate: f64, partnered: bool) -> ParameterPacket<SyntheticFixture> {
    let (mut p, beds) = (ParameterPacket::new(), Binding::Class(Class::CapillaryBed));
    p.synthetic(ParameterKey::new(RATE), beds, m::<Rate<Q>>(rate), SYN)
        .expect("once");
    if partnered {
        p.synthetic(ParameterKey::new(PARTNER), beds, m::<Rate<Glucose>>(0.0), SYN)
            .expect("once");
    }
    p.start_rest(body, |_| 1_000.0, SYN).expect("rest");
    p
}

fn run<Q: Reactant>((body, b): &(CompiledBody, SiteId), rate: f64, partnered: bool) -> Run {
    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(10 * SECOND));
    let port = BoundaryPort::new(Vec::new()).expect("port");
    let sess = admit_fixture(body, packet::<Q>(body, rate, partnered), port, &core, &store).expect("adm");
    let held = |s: &Session<'_, Running>| -> Vec<(Species, f64)> {
        body.rows()
            .iter()
            .filter_map(|r| match r.kind() {
                RowKind::Amount { site, species, .. } if site == *b => {
                    Some((species, num(s.record().accepted().value(r.id()))))
                }
                _ => None,
            })
            .collect()
    };
    let (before, end) = (held(&sess), SimTime::from_ns(RUN_SECONDS * SECOND));
    let sess = run_until(sess, end).unwrap_or_else(|e| panic!("{:?}", e.fault()));
    let (after, view) = (held(&sess), sess.conservation());
    let win = SlidingWindows::new(NonZeroU64::new(60 * SECOND).unwrap(), end.nanoseconds()).unwrap();
    let cert = certify(&view, &policy(body, win).unwrap()).expect("closes");
    let mut books: Vec<Book> = cert.results().iter().map(|r| r.quantity().book()).collect();
    books.sort_unstable();
    let col = body
        .instances()
        .iter()
        .find_map(|i| match i.target() {
            Target::Column(c) if body.columns()[c.index()].origin() == REACTION => Some(c),
            _ => None,
        })
        .expect("col");
    let head = view.head().expect("step");
    let (fwd, rev) = head.exchange(col);
    let end_v = |c: &[Compensated]| num(c[1]);
    let turnovers = end_v(&fwd.on(head.interval()).unwrap()) - end_v(&rev.on(head.interval()).unwrap());
    let amounts = before
        .iter()
        .zip(&after)
        .map(|(&(sp, w), &(_, n))| (sp, w, n))
        .collect();
    Run {
        amounts,
        turnovers,
        books,
    }
}

fn check_case<Q: Reactant, const N: u32>(
    carry: impl FnOnce(&mut Schema),
    prop: Proportions<Q, N>,
    rate: f64,
    partnered: bool,
    els: &[Element],
    counts: &[(Species, i64)],
) -> Run {
    let r = run::<Q>(
        &bed(carry, prop, None, partnered).expect("compiled"),
        rate,
        partnered,
    );
    let mut exp: Vec<Book> = els
        .iter()
        .map(|&e| Book::Element(e))
        .chain([Book::Energy])
        .collect();
    exp.sort_unstable();
    assert_eq!(r.books, exp);
    r.moves(counts, rate * RUN_SECONDS as f64 / f64::from(N));
    r
}

#[test]
fn glycogen_stored_from_twenty_glucose_moves_glucose_by_its_rate_and_every_quantity_closes() {
    let stored = Proportions::<Glucose, 20>::using(Space::Cells)
        .uses::<Oxygen, 6>(Space::Cells)
        .makes::<Glycogen, 19>(Space::Cells)
        .makes::<CarbonDioxide, 6>(Space::Cells)
        .makes::<Water, 25>(Space::Cells)
        .energy_into(Space::Thermal);
    let carry = |s: &mut Schema| {
        s.carry::<Glucose, CapillaryBed>(Space::Cells);
        s.carry::<Glycogen, CapillaryBed>(Space::Cells);
    };
    let counts = [
        (SpGlu, -20),
        (SpO2, -6),
        (SpGly, 19),
        (SpCO2, 6),
        (SpH2O, 25),
        (SpE, 2_900),
    ];
    check_case(carry, stored, 0.05, true, &[Carbon, Hydrogen, ElO], &counts);
}

#[test]
fn nitrogen_and_lactate_reactions_move_by_their_rates_and_close() {
    let (chno, cho) = ([Carbon, Hydrogen, Nitrogen, ElO], [Carbon, Hydrogen, ElO]);
    let urea = Proportions::<Urea>::making(Space::Cells)
        .uses::<AminoAcids, 2>(Space::Cells)
        .uses::<Oxygen, 6>(Space::Cells)
        .makes::<CarbonDioxide, 5>(Space::Cells)
        .makes::<Water, 5>(Space::Cells)
        .energy_into(Space::Thermal);
    let c1 = [
        (SpUrea, 1),
        (SpAA, -2),
        (SpO2, -6),
        (SpCO2, 5),
        (SpH2O, 5),
        (SpE, 800),
    ];
    let carry1 = |s: &mut Schema| {
        s.carry::<AminoAcids, CapillaryBed>(Space::Cells);
        s.carry::<Urea, CapillaryBed>(Space::Cells);
    };
    check_case(carry1, urea, 0.01, false, &chno, &c1);

    let creat = Proportions::<Creatinine>::making(Space::Cells)
        .uses::<BodyProtein, 3>(Space::Cells)
        .uses::<Oxygen, 6>(Space::Cells)
        .makes::<CarbonDioxide, 5>(Space::Cells)
        .makes::<Water, 4>(Space::Cells)
        .energy_into(Space::Thermal);
    let c2 = [
        (SpCr, 1),
        (SpBP, -3),
        (SpO2, -6),
        (SpCO2, 5),
        (SpH2O, 4),
        (SpE, 650),
    ];
    let carry2 = |s: &mut Schema| {
        s.carry::<BodyProtein, CapillaryBed>(Space::Cells);
        s.carry::<Creatinine, CapillaryBed>(Space::Cells);
    };
    check_case(carry2, creat, 0.01, false, &chno, &c2);

    let lac = Proportions::<Glucose>::making(Space::Cells)
        .uses::<Lactate, 3>(Space::Cells)
        .uses::<Oxygen, 3>(Space::Cells)
        .makes::<CarbonDioxide, 3>(Space::Cells)
        .makes::<Water, 3>(Space::Cells)
        .energy_into(Space::Thermal);
    let c3 = [
        (SpGlu, 1),
        (SpLac, -3),
        (SpO2, -3),
        (SpCO2, 3),
        (SpH2O, 3),
        (SpE, 200),
    ];
    let carry3 = |s: &mut Schema| {
        s.carry::<Lactate, CapillaryBed>(Space::Cells);
        s.carry::<Glucose, CapillaryBed>(Space::Cells);
    };
    let r = check_case(carry3, lac, 0.01, true, &cho, &c3);
    let (w, n) = r.amount(SpE);
    assert!(n - w > 0.0);
}

#[test]
fn the_reference_count_is_in_the_model_hash() {
    let carry = |s: &mut Schema| s.carry::<Glucose, CapillaryBed>(Space::Cells);
    let (twice, _) = bed(carry, burn::<2, 12>(), None, false).expect("compiled");
    expect!["1ecafbca522756f57161f9ed7203af0bb52a0be9299d2fbb822510522d37bee6"]
        .assert_eq(&hex(twice.model_hash().digest()));
    let burning = BurningBeds::burning().expect("compiled");
    expect!["97f56356df7c0ce48dc256fa58ac1bf29500c29a391bfc474629771cc55d6859"]
        .assert_eq(&hex(burning.body().model_hash().digest()));
}

#[test]
fn a_validity_range_judges_the_kernels_value_before_the_division() {
    let range = ValidityRange::new(m(0.0), m(0.008), Basis::Fixture(SYN)).expect("ordered");
    let carry = |s: &mut Schema| s.carry::<Glucose, CapillaryBed>(Space::Cells);
    let (body, _) = bed(carry, burn::<2, 12>(), Some(range), false).expect("compiled");
    let (store, core) = (MemoryStore::default(), ReferenceIntegrator::new(10 * SECOND));
    let port = BoundaryPort::new(Vec::new()).expect("port");
    let sess = admit_fixture(&body, packet::<Glucose>(&body, 0.01, false), port, &core, &store).expect("adm");
    let Step::Accepted(_, receipt) = sess.step() else {
        panic!("not accepted")
    };
    let [exc] = receipt.excursions() else {
        panic!("{:?}", receipt.excursions())
    };
    assert_eq!((exc.side(), num(exc.value())), (ExcursionSide::Above, 0.01));
}
