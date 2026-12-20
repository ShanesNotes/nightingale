//! Arena certificate drift limits on a synthetic steady-inflow body.

use ng_contract::*;
use ng_validate::*;

const HOUR: u64 = 3_600_000_000_000;
const DAY_SECONDS: f64 = 86_400.0;

fn origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}
fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, origin()?).id())
}

fn names(sp: Species) -> (&'static str, &'static str) {
    match sp {
        Species::Energy => ("energy in", "bd.energy-in"),
        Species::Water => ("water in", "bd.water-in"),
        Species::Sodium => ("sodium in", "bd.sodium-in"),
        Species::Potassium => ("potassium in", "bd.potassium-in"),
        Species::Chloride => ("chloride in", "bd.chloride-in"),
        Species::Vasopressin => ("vasopressin in", "bd.vasopressin-in"),
        Species::Norepinephrine => ("norepinephrine in", "bd.norepinephrine-in"),
        _ => panic!("unexpected"),
    }
}

fn steady<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Boundary>,
    ports: &BoundaryPorts<'b>,
    sp: Species,
) -> Result<(), AdmissionError> {
    let (route_nm, key_nm) = names(sp);
    let route = ports.route::<Q>(route_nm)?.route;
    let rate = laws.parameter::<Rate<Q>>(ParameterKey::new(key_nm), Admissible::nonnegative());
    let class = RateClass::new(RateBand::Hours, HOUR)?;
    let all = laws.every_mode();
    let k = laws.kernel(|mut k| {
        let v = k.parameter(&rate);
        k.finish(v, all, class)
    });
    laws.transfer(Transfer::new(&route, k));
    Ok(())
}

fn solute<Q: Substance>(s: &mut Schema, sp: Species, vessel: SiteId) -> Result<(), AdmissionError> {
    s.pool::<Q>(vessel, Space::Lumen)?;
    s.boundary::<Q>(names(sp).0, BoundaryDirection::IntoBody, vessel, Space::Lumen)
}

fn steady_inflows() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let (root, vessel) = (
        map.site::<TissueSite>("body", origin()?).id(),
        map.site::<VesselSegment>("vessel", origin()?).id(),
    );
    map.contain(root, vessel);
    let mut s = Schema::new(map.finish()?)?;
    s.pool::<Energy>(root, Space::Thermal)?;
    s.boundary::<Energy>(
        names(Species::Energy).0,
        BoundaryDirection::IntoBody,
        root,
        Space::Thermal,
    )?;
    s.boundary::<Water>(
        names(Species::Water).0,
        BoundaryDirection::IntoBody,
        vessel,
        Space::Lumen,
    )?;
    solute::<Sodium>(&mut s, Species::Sodium, vessel)?;
    solute::<Potassium>(&mut s, Species::Potassium, vessel)?;
    solute::<Chloride>(&mut s, Species::Chloride, vessel)?;
    solute::<Vasopressin>(&mut s, Species::Vasopressin, vessel)?;
    solute::<Norepinephrine>(&mut s, Species::Norepinephrine, vessel)?;
    assemble(s, |mut body| {
        let (mut laws, ports) = body.boundary()?.parts();
        steady::<Energy>(&mut laws, &ports, Species::Energy)?;
        steady::<Water>(&mut laws, &ports, Species::Water)?;
        steady::<Sodium>(&mut laws, &ports, Species::Sodium)?;
        steady::<Potassium>(&mut laws, &ports, Species::Potassium)?;
        steady::<Chloride>(&mut laws, &ports, Species::Chloride)?;
        steady::<Vasopressin>(&mut laws, &ports, Species::Vasopressin)?;
        steady::<Norepinephrine>(&mut laws, &ports, Species::Norepinephrine)?;
        body.add(laws.finish());
        body.compile()
    })
}

fn supply<Q: Substance>(
    p: &mut ParameterPacket<SyntheticFixture>,
    sp: Species,
    inflows: &[(Species, f64)],
    store: RowKind,
    start: f64,
) -> Result<(), AdmissionError> {
    let day = inflows.iter().find(|(s, _)| *s == sp).map_or(0.0, |(_, a)| *a);
    p.synthetic(
        ParameterKey::new(names(sp).1),
        Binding::Body,
        Measure::<Rate<Q>>::new(day / DAY_SECONDS)?,
        "synthetic",
    )?;
    p.start(store, Measure::<Q>::new(start)?, "synthetic")
}

fn certified(inflows: &[(Species, f64)], proto: ArenaProtocol) -> Result<Certificate, CertificateFailure> {
    let body = steady_inflows().expect("compiled");
    let (root, vessel) = (
        site::<TissueSite>("body").unwrap(),
        site::<VesselSegment>("vessel").unwrap(),
    );
    let mut p = ParameterPacket::new();
    let lumen = |species| RowKind::Amount {
        site: vessel,
        space: Space::Lumen,
        species,
    };
    supply::<Energy>(
        &mut p,
        Species::Energy,
        inflows,
        RowKind::Amount {
            site: root,
            space: Space::Thermal,
            species: Species::Energy,
        },
        1e6,
    )
    .unwrap();
    supply::<Water>(&mut p, Species::Water, inflows, lumen(Species::Water), 1e6).unwrap();
    supply::<Sodium>(&mut p, Species::Sodium, inflows, lumen(Species::Sodium), 1e5).unwrap();
    supply::<Potassium>(
        &mut p,
        Species::Potassium,
        inflows,
        lumen(Species::Potassium),
        1e5,
    )
    .unwrap();
    supply::<Chloride>(&mut p, Species::Chloride, inflows, lumen(Species::Chloride), 2e5).unwrap();
    supply::<Vasopressin>(
        &mut p,
        Species::Vasopressin,
        inflows,
        lumen(Species::Vasopressin),
        1e3,
    )
    .unwrap();
    supply::<Norepinephrine>(
        &mut p,
        Species::Norepinephrine,
        inflows,
        lumen(Species::Norepinephrine),
        1e2,
    )
    .unwrap();
    let (core, store) = (ReferenceIntegrator::new(HOUR), MemoryStore::default());
    let sess = admit_fixture(&body, p, BoundaryPort::new(Vec::new()).unwrap(), &core, &store).unwrap();
    let sess = run_until(sess, SimTime::from_ns(proto.windows.coverage_ns()))
        .unwrap_or_else(|e| panic!("{:?}", e.fault()));
    certify(
        &sess.conservation(),
        &arena_certificate(&body, proto.windows).unwrap(),
    )
}

fn drifts_up_to_on(proto: ArenaProtocol, sp: Species, limit: f64, margin: f64, partner: Option<Species>) {
    let (under, over) = (limit - margin, limit + margin);
    let beside = |amt| {
        let mut v = vec![(sp, amt)];
        v.extend(partner.map(|p| (p, under)));
        v
    };
    let ok = certified(&beside(under), proto).expect("inside");
    let d = f64::from_bits(
        ok.results()
            .iter()
            .find(|r| r.quantity().book() == Book::Of(sp))
            .unwrap()
            .worst_drift()
            .bits()[0],
    );
    assert!((d - under).abs() < 1e-3 * margin);
    let err = certified(&beside(over), proto).unwrap_err();
    assert_eq!(
        (err.check(), err.quantity().map(QuantityId::book)),
        (CertificateCheck::Drift, Some(Book::Of(sp)))
    );
}

fn drifts_up_to(sp: Species, limit: f64, margin: f64, partner: Option<Species>) {
    drifts_up_to_on(ArenaProtocol::pick(), sp, limit, margin, partner);
}

#[test]
fn energy_drifts_up_to_2e5_over_the_arenas_day_and_no_further() {
    drifts_up_to(Species::Energy, 2e5, 1.0, None);
}

#[test]
fn energy_drifts_up_to_4e6_over_the_milestones_windows_and_no_further() {
    drifts_up_to_on(ArenaProtocol::milestone(), Species::Energy, 4e6, 4.0, None);
}

#[test]
fn sodium_drifts_up_to_4e4_twice_the_slices_measured_day() {
    drifts_up_to(Species::Sodium, 4e4, 40.0, Some(Species::Chloride));
}

#[test]
fn chloride_drift_and_slice_policy_digest() -> Result<(), AdmissionError> {
    drifts_up_to(Species::Chloride, 4e4, 40.0, Some(Species::Sodium));
    let pol = arena_certificate(&arena_body()?, ArenaProtocol::pick().windows)?;
    let hex: String = pol
        .digest()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hex,
        "ad3cb7ae10bebfd0367ed76a576f281c707af7c4f8308d98373c9fca733de8b0"
    );
    Ok(())
}

#[test]
fn potassium_drifts_up_to_2e3_twice_the_slices_measured_day() {
    drifts_up_to(Species::Potassium, 2e3, 2.0, Some(Species::Chloride));
}

#[test]
fn water_drifts_up_to_5e2_twice_the_slices_measured_day() {
    drifts_up_to(Species::Water, 5e2, 0.5, None);
}

#[test]
fn vasopressin_drifts_up_to_8e2_twice_the_slices_measured_day() {
    drifts_up_to(Species::Vasopressin, 8e2, 0.8, None);
}

#[test]
fn norepinephrine_drifts_up_to_the_floor_of_a_quantity_the_slice_does_not_move() {
    drifts_up_to(Species::Norepinephrine, 1.0, 1e-3, None);
}
