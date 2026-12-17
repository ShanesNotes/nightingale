use ng_contract::*;
use ng_record::{AuthorizedInput, Running, Session};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const SHARE: f64 = 0.05;
const WIDTH: f64 = 1.0;
const ALBUMIN_VOLUME: f64 = 0.05;
const INTERVALS: usize = 400;
/// The staged workspace reads the junction's effect as one, so the leg veins, which a nerve reaches, stand at
/// `V_u = 566 - 200` mL.
const VEINS: [(&str, f64, f64); 2] = [("central veins", 0.1, 300.0), ("leg veins", 0.4, 566.0 - 200.0)];

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let origin = || Measure::new(0.0).expect("finite");
    let at = Position::new(origin(), origin(), origin());
    AnatomyBuilder::new().site::<C>(key, at).id()
}
fn vessel(key: &'static str) -> SiteId {
    site::<VesselSegment>(key)
}
fn bed(key: &'static str) -> SiteId {
    site::<CapillaryBed>(key)
}
fn algebraic(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    let law = LawName { owner, local };
    RowKind::Algebraic(Slot { law, at })
}
fn pressure(site: SiteId) -> RowKind {
    algebraic("CV", "blood pressure", Context::Site(site))
}
fn lumen(site: SiteId, species: Species) -> RowKind {
    RowKind::Amount {
        site,
        space: Space::Lumen,
        species,
    }
}
fn index(body: &CompiledBody, kind: RowKind) -> usize {
    let found = body.rows().iter().find(|row| row.kind() == kind);
    found.unwrap_or_else(|| panic!("no row {kind:?}")).id().index()
}
fn either(body: &CompiledBody, kinds: [RowKind; 2]) -> usize {
    let found = body.rows().iter().find(|row| kinds.contains(&row.kind()));
    found.unwrap_or_else(|| panic!("no row {kinds:?}")).id().index()
}
fn wall_row(body: &CompiledBody, key: &'static str) -> usize {
    either(body, [vessel(key), bed(key)].map(pressure))
}
/// What the blood holds at a site: a vessel's lumen or a bed's plasma.
fn blood(body: &CompiledBody, key: &'static str, species: Species) -> usize {
    let plasma = RowKind::Amount {
        site: bed(key),
        space: Space::Plasma,
        species,
    };
    either(body, [lumen(vessel(key), species), plasma])
}
fn value(body: &CompiledBody, session: &Session<'_, Running>, kind: RowKind) -> f64 {
    let row = body.rows()[index(body, kind)].id();
    f64::from_bits(session.record().accepted().value(row).bits()[0])
}
fn smooth_max(a: f64, width: f64) -> f64 {
    0.5 * (a + (a * a + width * width).sqrt())
}

fn head_down(trunk: f64) -> AuthorizedInput {
    let at = SimTime::from_ns(anchor_moment().nanoseconds() + SECOND);
    let posture = Posture::new(Measure::new(trunk).expect("finite"), Legs::Horizontal).expect("in range");
    let event = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"head down")),
        at,
        BoundaryInput::Posture(posture),
    );
    AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), event)
}

fn tilted(trunk: f64, until: u64, mut each: impl FnMut(&CompiledBody, &Session<'_, Running>)) {
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(10 * MILLISECOND));
    let body = arena_body().expect("compiled");
    let (packet, lens) = (
        arena_packet(&body).expect("a packet"),
        arena_lens(&body).expect("a lens"),
    );
    let port = BoundaryPort::new(Vec::new()).expect("no event");
    let admitted = admit_at(&body, packet, port, &core, &lens, anchor_moment(), &store).expect("admitted");
    let mut session = admitted.session;
    session.enqueue(head_down(trunk)).expect("enqueued");
    let end = anchor_moment().nanoseconds() + until;
    while session.record().accepted().time().nanoseconds() < end {
        let next = SimTime::from_ns(session.record().accepted().time().nanoseconds() + 1);
        session = match run_until(session, next) {
            Ok(reached) => reached,
            Err(stopped) => {
                let at = stopped.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
                panic!("{:?} after {at} ns", stopped.fault())
            }
        };
        each(&body, &session);
    }
}

/// Native-contract 33's fault: with no collapse at the veins the leg veins empty at trunk -0.2 and the halved core
/// refuses every step at 29.5 s.
#[test]
fn head_down_at_trunk_minus_a_fifth_runs_past_thirty_seconds_on_the_halved_core() {
    let leg = lumen(vessel("leg veins"), Species::Water);
    let (mut first, mut least) = (None, f64::INFINITY);
    tilted(-0.2, 31 * SECOND, |body, session| {
        let water = value(body, session, leg);
        first.get_or_insert(water);
        least = if water < least { water } else { least };
    });
    let first = first.expect("a step");
    assert!(
        least > 0.5 * first,
        "the leg veins fell from {first} to {least} mL"
    );
}

/// The leg veins sit in no enclosure, so their pressure is `E s`. No requirement bounds heat or muscle work, so the
/// test holds neither.
#[test]
fn a_vein_below_its_unstressed_volume_lowers_its_pressure_as_it_empties_and_the_ledger_closes() {
    let (leg, water) = (
        pressure(vessel("leg veins")),
        lumen(vessel("leg veins"), Species::Water),
    );
    let store = RowKind::Amount {
        site: site::<TissueSite>("body"),
        space: Space::Elastic,
        species: Species::Energy,
    };
    let sum = algebraic("CV", "elastic energy", Context::Body);
    let (mut collapsed, mut emptied) = (None, (f64::INFINITY, 0.0));
    tilted(-0.2, 11 * SECOND, |body, session| {
        let held = value(body, session, store);
        let closure = (held - value(body, session, sum)).abs();
        assert!(held > 0.0 && closure <= 1e-6 * held, "{held} {closure}");
        let (pressure, volume) = (value(body, session, leg), value(body, session, water));
        if pressure < 0.0 {
            collapsed.get_or_insert((volume, pressure));
            if volume < emptied.0 {
                emptied = (volume, pressure);
            }
        }
    });
    let (start, start_pressure) = collapsed.expect("the leg veins went below their unstressed volume");
    let (least, pressure) = emptied;
    assert!(
        least < start - 10.0 && pressure < start_pressure,
        "{start} {start_pressure} {least} {pressure}"
    );
}

fn staged(
    body: &CompiledBody,
    key: &'static str,
    volumes: &[f64],
) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    staged_on(body, arena_packet(body)?, key, volumes)
}

fn staged_on(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    key: &'static str,
    volumes: &[f64],
) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    let lens = arena_lens(body)?;
    let parameters = body.bind(packet)?;
    let port = BoundaryPort::new(Vec::new())?;
    let request = InitializationRequest::at(anchor_moment()).reading(&lens);
    let system = body.initialization(parameters, port, request)?;
    let mut workspace = system.workspace();
    let (water, albumin) = (
        blood(body, key, Species::Water),
        blood(body, key, Species::Albumin),
    );
    let held = workspace.unknowns_mut()[albumin];
    let stages = workspace.fitted_slots().start;
    let mut each = Vec::with_capacity(volumes.len());
    for volume in volumes {
        for slot in (0..stages).filter(|slot| slot % body.rows().len() == water) {
            workspace.unknowns_mut()[slot] = volume - ALBUMIN_VOLUME * held;
        }
        each.push(
            system
                .stage_residuals(&workspace, workspace.legs_of(0)[0])?
                .to_vec(),
        );
    }
    Ok(each)
}

fn residuals_at(
    body: &CompiledBody,
    key: &'static str,
    volume: f64,
) -> Result<Vec<f64>, InitializationFailure> {
    Ok(staged(body, key, &[volume])?.remove(0))
}

/// Below `V_u` a marked vein's pressure, less what lies outside it, is `E share (V_u / n) (1 - (V_u / V)^n)` up to
/// the soft floor's and the soft limit's widths. A stage's row is its value less its law, so the law's change
/// between two volumes is the residual's fall, and the outside pressure cancels. At `V_u` the stressed volume is
/// `(1 - share) w / 2`.
#[test]
fn below_its_unstressed_volume_a_marked_vein_follows_the_closed_form() -> Result<(), InitializationFailure> {
    let body = arena_body()?;
    for (key, elastance, unstressed) in VEINS {
        let row = index(&body, pressure(vessel(key)));
        let rest = residuals_at(&body, key, unstressed)?[row];
        for volume in [unstressed / 2.0, unstressed / 4.0] {
            let wall =
                rest - residuals_at(&body, key, volume)?[row] + elastance * (1.0 - SHARE) * WIDTH / 2.0;
            let ratio: f64 = unstressed / volume;
            let shrunk = (unstressed / 1.5) * (1.0 - ratio * ratio.sqrt());
            let closed = elastance * SHARE * shrunk;
            let (low, high) = (
                -elastance * SHARE * WIDTH * WIDTH / (4.0 * -shrunk),
                elastance * WIDTH * WIDTH / (4.0 * (unstressed - volume)),
            );
            let gap = wall - closed;
            assert!(
                gap > low - 1e-12 && gap < high + 1e-12,
                "{key} at {volume} mL: {wall} against {closed}"
            );
        }
    }
    let (elastance, unstressed) = (1.0, 700.0);
    let row = index(&body, pressure(vessel("systemic arteries")));
    let rest = residuals_at(&body, "systemic arteries", unstressed)?[row];
    let wall =
        rest - residuals_at(&body, "systemic arteries", unstressed / 2.0)?[row] + elastance * WIDTH / 2.0;
    let floor = elastance * smooth_max(-unstressed / 2.0, WIDTH);
    assert!((wall - floor).abs() < 1e-12, "{wall} against the floor {floor}");
    Ok(())
}

/// How far the smoothing at `V_u` lets the store's slope stand off the pressure. The stretched part's slope is
/// `E s s'`, not `E s`, which is `E w^2 / (4 sqrt(x^2 + w^2))` less at `x = V - V_u`. The collapsed part reads its
/// potential at a smoothed volume, which a model of the two smoothings moves by about `share (V_u / V)^(n + 1)` times
/// as much, with `n` the slice's 1.5. The margin here is twice that.
fn margin(elastance: f64, unstressed: f64, volume: f64) -> f64 {
    let apart = volume - unstressed;
    let ratio = if apart < 0.0 { unstressed / volume } else { 1.0 };
    let collapsed = 2.0 * SHARE * ratio * ratio * ratio.sqrt();
    elastance * WIDTH * WIDTH * (1.0 + collapsed) / (4.0 * (apart * apart + WIDTH * WIDTH).sqrt())
}

struct Filled {
    grown: f64,
    work: f64,
    band: f64,
}

/// The elastic energy row is its value less the sum of the blood sites' parts, so its fall between two staged volumes
/// is the growth of the staged vein's part.
fn filled(
    body: &CompiledBody,
    key: &'static str,
    elastance: f64,
    unstressed: f64,
    volume: f64,
) -> Result<Filled, InitializationFailure> {
    let energy = index(body, algebraic("CV", "elastic energy", Context::Body));
    let row = wall_row(body, key);
    let step = (volume - unstressed) / INTERVALS as f64;
    let volumes: Vec<f64> = (0..=INTERVALS).map(|at| unstressed + step * at as f64).collect();
    let staged = staged(body, key, &volumes)?;
    let at_rest = elastance * (1.0 - SHARE) * WIDTH / 2.0;
    let (mut work, mut band) = (0.0, 0.0);
    for (at, (volume, residuals)) in volumes.iter().zip(&staged).enumerate() {
        let weight = match at {
            0 | INTERVALS => 1.0,
            odd if odd % 2 == 1 => 4.0,
            _ => 2.0,
        };
        work += weight * (staged[0][row] - residuals[row] + at_rest);
        band += weight * margin(elastance, unstressed, *volume);
    }
    Ok(Filled {
        grown: staged[0][energy] - staged[INTERVALS][energy],
        work: work * step / 3.0,
        band: (band * step / 3.0).abs(),
    })
}

#[test]
fn below_its_unstressed_volume_a_marked_veins_store_is_the_work_of_its_pressure()
-> Result<(), InitializationFailure> {
    let body = arena_body()?;
    for (key, elastance, unstressed) in VEINS {
        for volume in [unstressed / 2.0, unstressed / 4.0] {
            let Filled { grown, work, band } = filled(&body, key, elastance, unstressed, volume)?;
            assert!(
                (grown - work).abs() <= band,
                "{key} at {volume} mL: the store grew {grown} against the work {work}, margin {band}"
            );
        }
    }
    Ok(())
}

#[test]
fn at_its_unstressed_volume_a_marked_veins_store_and_its_slope_join_the_store_above()
-> Result<(), InitializationFailure> {
    let body = arena_body()?;
    let energy = index(&body, algebraic("CV", "elastic energy", Context::Body));
    let apart = 0.05;
    for (key, elastance, unstressed) in VEINS {
        let row = index(&body, pressure(vessel(key)));
        for volume in [unstressed - 10.0, unstressed + 10.0] {
            let Filled { grown, work, band } = filled(&body, key, elastance, unstressed, volume)?;
            assert!(
                (grown - work).abs() <= band,
                "{key} at {volume} mL: the store grew {grown} against the work {work}, margin {band}"
            );
            let near = staged(&body, key, &[unstressed, volume - apart, volume, volume + apart])?;
            let slope = (near[1][energy] - near[3][energy]) / (2.0 * apart);
            let wall = near[0][row] - near[2][row] + elastance * (1.0 - SHARE) * WIDTH / 2.0;
            let off = margin(elastance, unstressed, volume);
            assert!(
                (slope - wall).abs() <= off,
                "{key} at {volume} mL: the store's slope {slope} against the pressure {wall}, margin {off}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_marked_vein_with_no_volume_is_refused_by_the_collapse() -> Result<(), InitializationFailure> {
    let body = arena_body()?;
    let refused = residuals_at(&body, "central veins", -1.0);
    let collapse = LawName {
        owner: "CV",
        local: "vein collapse",
    };
    assert!(
        matches!(refused, Err(InitializationFailure::Undefined { law }) if law == collapse),
        "{refused:?}"
    );
    Ok(())
}

/// The beds the fixture marks as collapsible, each with the slice's elastance and unstressed volume. The slice gives
/// no bed an unstressed-volume gain, so no nerve moves these.
const BEDS: [(&str, f64, f64); 2] = [("splanchnic bed", 2.0, 100.0), ("peritubular bed", 4.0, 30.0)];

fn height(axial: f64) -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(axial)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

/// A fixture: the slice's map with the beds named in `collapsible` marked, which the slice's own root never does. It
/// copies `arena_anatomy`, so every height is the slice's: synthetic, nobody's physiology.
/// `with_no_bed_marked_the_fixture_is_the_slice` holds the copy to its source.
fn marked_anatomy(collapsible: &[&str]) -> Result<Anatomy, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let body = map.site::<TissueSite>("body", height(0.0)?);
    let heart = map.site::<TissueSite>("heart", height(0.5)?);
    let kidney = map.site::<TissueSite>("kidney", height(0.38)?);
    let carotid = map.site::<TissueSite>("carotid sinus", height(0.7)?);
    let arch = map.site::<TissueSite>("aortic arch", height(0.55)?);

    let right_atrium = map.site::<VesselSegment>("right atrium", height(0.5)?);
    let right_ventricle = map.site::<VesselSegment>("right ventricle", height(0.5)?);
    let left_atrium = map.site::<VesselSegment>("left atrium", height(0.5)?);
    let left_ventricle = map.site::<VesselSegment>("left ventricle", height(0.5)?);
    let pulmonary_artery = map.site::<VesselSegment>("pulmonary artery", height(0.55)?);
    let pulmonary_vein = map.site::<VesselSegment>("pulmonary vein", height(0.55)?);
    let arteries = map.site::<VesselSegment>("systemic arteries", height(0.5)?);
    let central_veins = map.site::<VesselSegment>("central veins", height(0.5)?);
    let splanchnic_veins = map.site::<VesselSegment>("splanchnic veins", height(0.25)?);
    let leg_veins = map.site::<VesselSegment>("leg veins", height(-0.5)?);

    let lung = map.site::<CapillaryBed>("pulmonary bed", height(0.55)?);
    let splanchnic = map.site::<CapillaryBed>("splanchnic bed", height(0.25)?);
    let leg = map.site::<CapillaryBed>("leg bed", height(-0.5)?);
    let glomerular = map.site::<CapillaryBed>("glomerular bed", height(0.38)?);
    let peritubular = map.site::<CapillaryBed>("peritubular bed", height(0.38)?);

    let pleura = map.site::<EnclosedSpace>("pleural space", height(0.55)?);
    let abdomen = map.site::<EnclosedSpace>("abdominal space", height(0.25)?);

    let sinoatrial = map.site::<Junction>("sinoatrial junction", height(0.5)?);
    let myocardial = map.site::<Junction>("myocardial junction", height(0.5)?);
    let arteriolar = map.site::<Junction>("arteriolar junction", height(0.15)?);
    let venous = map.site::<Junction>("venous junction", height(0.15)?);
    let renal = map.site::<Junction>("renal junction", height(0.38)?);

    let tubule = map.site::<VesselSegment>("renal tubule", height(0.38)?);
    let duct = map.site::<VesselSegment>("collecting duct", height(0.38)?);
    let bladder = map.site::<VesselSegment>("bladder", height(0.05)?);

    let cranial = map.site::<NerveSegment>("cranial segment", height(0.8)?);

    for site in [
        heart.id(),
        kidney.id(),
        bladder.id(),
        carotid.id(),
        arch.id(),
        pulmonary_artery.id(),
        pulmonary_vein.id(),
        arteries.id(),
        central_veins.id(),
        splanchnic_veins.id(),
        leg_veins.id(),
        lung.id(),
        splanchnic.id(),
        leg.id(),
        pleura.id(),
        abdomen.id(),
        arteriolar.id(),
        venous.id(),
        cranial.id(),
    ] {
        map.contain(body.id(), site);
    }
    for site in [
        right_atrium.id(),
        right_ventricle.id(),
        left_atrium.id(),
        left_ventricle.id(),
        sinoatrial.id(),
        myocardial.id(),
    ] {
        map.contain(heart.id(), site);
    }
    for site in [
        glomerular.id(),
        peritubular.id(),
        renal.id(),
        tubule.id(),
        duct.id(),
    ] {
        map.contain(kidney.id(), site);
    }

    for (from, to) in [
        (right_atrium.id(), right_ventricle.id()),
        (right_ventricle.id(), pulmonary_artery.id()),
        (left_atrium.id(), left_ventricle.id()),
        (left_ventricle.id(), arteries.id()),
        (leg_veins.id(), central_veins.id()),
    ] {
        map.valve(from, to);
    }
    for (from, to) in [
        (pulmonary_artery.id(), lung.id()),
        (lung.id(), pulmonary_vein.id()),
        (pulmonary_vein.id(), left_atrium.id()),
        (arteries.id(), splanchnic.id()),
        (splanchnic.id(), splanchnic_veins.id()),
        (splanchnic_veins.id(), central_veins.id()),
        (arteries.id(), leg.id()),
        (leg.id(), leg_veins.id()),
        (arteries.id(), glomerular.id()),
        (glomerular.id(), peritubular.id()),
        (peritubular.id(), central_veins.id()),
        (central_veins.id(), right_atrium.id()),
    ] {
        map.connect(Network::Vascular, from, to);
    }
    for bed in [
        lung.id(),
        splanchnic.id(),
        leg.id(),
        glomerular.id(),
        peritubular.id(),
    ] {
        map.connect(Network::Lymph, bed, central_veins.id());
    }
    map.connect(Network::Urinary, glomerular.id(), tubule.id());
    map.connect(Network::Urinary, tubule.id(), duct.id());
    map.connect(Network::Urinary, duct.id(), bladder.id());
    map.connect(Network::Reclaim, tubule.id(), peritubular.id());
    map.connect(Network::Reclaim, duct.id(), peritubular.id());

    map.supply(&myocardial, &[right_ventricle.id(), left_ventricle.id()]);
    map.supply(&arteriolar, &[splanchnic.id(), leg.id()]);
    map.supply(&venous, &[splanchnic_veins.id(), leg_veins.id()]);
    map.supply(&renal, &[glomerular.id()]);
    for vein in [&pulmonary_vein, &central_veins, &splanchnic_veins, &leg_veins] {
        map.vein(vein);
    }
    for bed in [&lung, &splanchnic, &leg, &glomerular, &peritubular] {
        if collapsible.contains(&bed.id().key()) {
            map.collapsible_bed(bed);
        }
    }
    map.unsupplied(&[
        right_atrium.id(),
        left_atrium.id(),
        pulmonary_artery.id(),
        pulmonary_vein.id(),
        lung.id(),
        arteries.id(),
        central_veins.id(),
        peritubular.id(),
    ]);
    map.landmark(Landmark::CarotidSinus, arteries.id(), carotid.id());
    map.landmark(Landmark::AorticArch, arteries.id(), arch.id());
    map.landmark(Landmark::Pacemaker, sinoatrial.id(), sinoatrial.id());
    map.landmark(Landmark::MaculaDensa, tubule.id(), tubule.id());

    let pleural = Compliance::Held {
        card: Respiratory::CARD,
    };
    let abdominal = Compliance::Held {
        card: Gastrointestinal::CARD,
    };
    map.enclose(
        &pleura,
        &[
            lung.id(),
            right_atrium.id(),
            right_ventricle.id(),
            left_atrium.id(),
            left_ventricle.id(),
            pulmonary_artery.id(),
            pulmonary_vein.id(),
            central_veins.id(),
        ],
        pleural,
    );
    map.enclose(&abdomen, &[splanchnic.id(), splanchnic_veins.id()], abdominal);

    map.served_by(carotid.id(), &cranial, Afferent::Stretch);
    map.served_by(arch.id(), &cranial, Afferent::Stretch);

    map.region("body", body.id());
    map.region("heart", heart.id());
    map.region("kidney", kidney.id());
    map.finish()
}

/// A copy of `arena_schema` over that map.
fn marked_schema(collapsible: &[&str]) -> Result<Schema, AdmissionError> {
    let mut schema = Schema::new(marked_anatomy(collapsible)?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    fn ions<Q: Substance>(schema: &mut Schema) {
        schema.carry::<Q, Blood>(Space::Plasma);
        schema.carry::<Q, Blood>(Space::Lumen);
        schema.carry::<Q, CapillaryBed>(Space::Interstitium);
        schema.carry::<Q, Urinary>(Space::Lumen);
    }
    ions::<Sodium>(&mut schema);
    ions::<Potassium>(&mut schema);
    ions::<Chloride>(&mut schema);
    schema.carry::<Albumin, Blood>(Space::Plasma);
    schema.carry::<Albumin, Blood>(Space::Lumen);
    schema.carry::<Albumin, CapillaryBed>(Space::Interstitium);
    schema.carry::<Vasopressin, Blood>(Space::Plasma);
    schema.carry::<Vasopressin, Blood>(Space::Lumen);

    for space in [Space::Vesicle, Space::Cleft, Space::Bound] {
        schema.carry::<Norepinephrine, Junction>(space);
        schema.pool::<Acetylcholine>(site::<Junction>("sinoatrial junction"), space)?;
    }
    schema.pool::<Vasopressin>(bed("peritubular bed"), Space::Bound)?;
    let body = site::<TissueSite>("body");
    schema.pool::<Energy>(body, Space::Elastic)?;
    schema.pool::<Energy>(body, Space::Thermal)?;

    let (into, out) = (BoundaryDirection::IntoBody, BoundaryDirection::OutOfBody);
    let splanchnic = vessel("splanchnic veins");
    schema.boundary::<Water>("gut water", into, splanchnic, Space::Lumen)?;
    schema.boundary::<Sodium>("gut sodium", into, splanchnic, Space::Lumen)?;
    schema.boundary::<Potassium>("gut potassium", into, splanchnic, Space::Lumen)?;
    schema.boundary::<Chloride>("gut chloride", into, splanchnic, Space::Lumen)?;
    schema.boundary::<Water>("skin water", out, bed("leg bed"), Space::Interstitium)?;
    schema.drain("urine", vessel("bladder"), Space::Lumen)?;
    schema.boundary::<Energy>("heat", out, body, Space::Thermal)?;
    let veins = vessel("central veins");
    schema.boundary::<Vasopressin>("vasopressin secretion", into, veins, Space::Lumen)?;
    schema.boundary::<Vasopressin>("vasopressin clearance", out, veins, Space::Lumen)?;
    Ok(schema)
}

fn marked_slice(collapsible: &[&str]) -> Result<CompiledBody, AdmissionError> {
    assemble(marked_schema(collapsible)?, |mut body| {
        hold_outside_slice(&mut body)?;
        arena_organs(&mut body)?;
        body.compile()
    })
}

fn marked_beds() -> Result<CompiledBody, AdmissionError> {
    marked_slice(&BEDS.map(|(key, ..)| key))
}

#[test]
fn with_no_bed_marked_the_fixture_is_the_slice() -> Result<(), AdmissionError> {
    assert_eq!(
        marked_slice(&[])?.model_hash().digest(),
        arena_body()?.model_hash().digest()
    );
    Ok(())
}

/// A marked bed's wall takes the marked veins' form with their share, power and width.
#[test]
fn below_its_unstressed_volume_a_marked_bed_follows_the_closed_form() -> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    for (key, elastance, unstressed) in BEDS {
        let row = wall_row(&body, key);
        let rest = residuals_at(&body, key, unstressed)?[row];
        for volume in [unstressed / 2.0, unstressed / 4.0] {
            let wall =
                rest - residuals_at(&body, key, volume)?[row] + elastance * (1.0 - SHARE) * WIDTH / 2.0;
            let ratio: f64 = unstressed / volume;
            let shrunk = (unstressed / 1.5) * (1.0 - ratio * ratio.sqrt());
            let closed = elastance * SHARE * shrunk;
            let (low, high) = (
                -elastance * SHARE * WIDTH * WIDTH / (4.0 * -shrunk),
                elastance * WIDTH * WIDTH / (4.0 * (unstressed - volume)),
            );
            let gap = wall - closed;
            assert!(
                gap > low - 1e-12 && gap < high + 1e-12,
                "{key} at {volume} mL: {wall} against {closed}"
            );
        }
    }
    Ok(())
}

/// The fixture leaves the leg bed unmarked, with the splanchnic bed's wall.
#[test]
fn a_bed_the_map_does_not_mark_keeps_the_floor_and_binds_no_collapse_share()
-> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    let (key, elastance, unstressed) = ("leg bed", 2.0, 100.0);
    let row = wall_row(&body, key);
    let rest = residuals_at(&body, key, unstressed)?[row];
    let wall = rest - residuals_at(&body, key, unstressed / 2.0)?[row] + elastance * WIDTH / 2.0;
    let floor = elastance * smooth_max(-unstressed / 2.0, WIDTH);
    assert!((wall - floor).abs() < 1e-12, "{wall} against the floor {floor}");
    let mut shares: Vec<&str> = (body.parameters().iter())
        .filter(|slot| slot.key() == ParameterKey::new("cv.collapse-share"))
        .filter_map(|slot| match slot.binding() {
            Binding::Site(site) => Some(site.key()),
            _ => None,
        })
        .collect();
    shares.sort_unstable();
    let marked = [
        "central veins",
        "leg veins",
        "peritubular bed",
        "pulmonary vein",
        "splanchnic bed",
        "splanchnic veins",
    ];
    assert_eq!(shares, marked);
    Ok(())
}

#[test]
fn below_its_unstressed_volume_a_marked_beds_store_is_the_work_of_its_pressure()
-> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    for (key, elastance, unstressed) in BEDS {
        for volume in [unstressed / 2.0, unstressed / 4.0] {
            let Filled { grown, work, band } = filled(&body, key, elastance, unstressed, volume)?;
            assert!(
                (grown - work).abs() <= band,
                "{key} at {volume} mL: the store grew {grown} against the work {work}, margin {band}"
            );
        }
    }
    Ok(())
}

#[test]
fn at_its_unstressed_volume_a_marked_beds_store_and_its_slope_join_the_store_above()
-> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    let energy = index(&body, algebraic("CV", "elastic energy", Context::Body));
    let apart = 0.05;
    for (key, elastance, unstressed) in BEDS {
        let row = wall_row(&body, key);
        for volume in [unstressed - 10.0, unstressed + 10.0] {
            let Filled { grown, work, band } = filled(&body, key, elastance, unstressed, volume)?;
            assert!(
                (grown - work).abs() <= band,
                "{key} at {volume} mL: the store grew {grown} against the work {work}, margin {band}"
            );
            let near = staged(&body, key, &[unstressed, volume - apart, volume, volume + apart])?;
            let slope = (near[1][energy] - near[3][energy]) / (2.0 * apart);
            let wall = near[0][row] - near[2][row] + elastance * (1.0 - SHARE) * WIDTH / 2.0;
            let off = margin(elastance, unstressed, volume);
            assert!(
                (slope - wall).abs() <= off,
                "{key} at {volume} mL: the store's slope {slope} against the pressure {wall}, margin {off}"
            );
        }
    }
    Ok(())
}

/// Activation stiffens a wall by its contractile elastance, and the stroke work is the store that stiffness holds
/// times the activation's rate. So as a marked bed empties below `V_u` its store grows, and the work into the elastic
/// store grows with it in the proportion the two keep above `V_u`. No bed of the slice contracts: the active elastance
/// here is the fixture's alone, and synthetic.
#[test]
fn as_a_marked_bed_empties_the_stroke_work_into_its_wall_follows_its_store()
-> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    let store = RowKind::Amount {
        site: site::<TissueSite>("body"),
        space: Space::Elastic,
        species: Species::Energy,
    };
    let (store, energy) = (
        index(&body, store),
        index(&body, algebraic("CV", "elastic energy", Context::Body)),
    );
    for (key, _, unstressed) in BEDS {
        let mut packet = arena_packet(&body)?;
        packet.synthetic(
            ParameterKey::new("cv.active-elastance"),
            Binding::Site(bed(key)),
            Measure::<Elastance>::new(3.0)?,
            "bed fixture: synthetic",
        )?;
        let volumes = [unstressed, unstressed + 50.0, unstressed / 2.0, unstressed / 4.0];
        let staged = staged_on(&body, packet, key, &volumes)?;
        let rise = |at: usize, row: usize| staged[0][row] - staged[at][row];
        let above = rise(1, store) / rise(1, energy);
        assert!(
            above.is_finite() && above != 0.0,
            "{key}: above its unstressed volume the stroke work moves by {above} of the store"
        );
        for at in [2, 3] {
            assert!(
                rise(at, energy) > 0.0,
                "{key} at {} mL: the store grew {}",
                volumes[at],
                rise(at, energy)
            );
            let below = rise(at, store) / rise(at, energy);
            assert!(
                (below - above).abs() <= 1e-9 * above.abs(),
                "{key} at {} mL: the stroke work moves by {below} of the store, and by {above} above",
                volumes[at]
            );
        }
    }
    Ok(())
}

#[test]
fn a_marked_bed_with_no_volume_is_refused_by_its_own_collapse() -> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    let collapse = LawName {
        owner: "CV",
        local: "bed collapse",
    };
    for (key, ..) in BEDS {
        let refused = residuals_at(&body, key, -1.0);
        assert!(
            matches!(refused, Err(InitializationFailure::Undefined { law }) if law == collapse),
            "{key}: {refused:?}"
        );
    }
    Ok(())
}
