use ng_contract::*;
use ng_record::{AuthorizedInput, Running, Session};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const SHARE: f64 = 0.05;
const WIDTH: f64 = 1.0;
const ALBUMIN_VOLUME: f64 = 0.05;
const INTERVALS: usize = 400;
const ACTIVE: f64 = 3.0;
const VEINS: [(&str, f64, f64); 2] = [("central veins", 0.1, 300.0), ("leg veins", 0.4, 566.0 - 200.0)];
const BEDS: [(&str, f64, f64); 2] = [("splanchnic bed", 2.0, 100.0), ("peritubular bed", 4.0, 30.0)];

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
fn lumen(site: SiteId, species: Species) -> RowKind {
    RowKind::Amount {
        site,
        space: Space::Lumen,
        species,
    }
}
fn index(body: &CompiledBody, kind: RowKind) -> usize {
    body.rows()
        .iter()
        .find(|r| r.kind() == kind)
        .unwrap()
        .id()
        .index()
}
fn either(body: &CompiledBody, kinds: [RowKind; 2]) -> usize {
    body.rows()
        .iter()
        .find(|r| kinds.contains(&r.kind()))
        .unwrap()
        .id()
        .index()
}
fn wall_row(body: &CompiledBody, key: &'static str) -> usize {
    either(body, [vessel(key), bed(key)].map(pressure))
}
fn blood(body: &CompiledBody, key: &'static str, species: Species) -> usize {
    let pl = RowKind::Amount {
        site: bed(key),
        space: Space::Plasma,
        species,
    };
    either(body, [lumen(vessel(key), species), pl])
}
fn value(body: &CompiledBody, s: &Session<'_, Running>, kind: RowKind) -> f64 {
    f64::from_bits(
        s.record()
            .accepted()
            .value(body.rows()[index(body, kind)].id())
            .bits()[0],
    )
}
fn smooth_max(a: f64, w: f64) -> f64 {
    0.5 * (a + (a * a + w * w).sqrt())
}
fn marked_beds() -> Result<CompiledBody, AdmissionError> {
    Slice::with_collapsible_beds(&BEDS.map(|(k, ..)| k))
}

fn tilted(trunk: f64, until: u64, mut each: impl FnMut(&CompiledBody, &Session<'_, Running>)) {
    let (store, core) = (MemoryStore::default(), ng_solver::Core::new(10 * MILLISECOND));
    let body = arena_body().unwrap();
    let (pkt, lens) = (arena_packet(&body).unwrap(), arena_lens(&body).unwrap());
    let mut s = admit_at(
        &body,
        pkt,
        BoundaryPort::new(Vec::new()).unwrap(),
        &core,
        &lens,
        anchor_moment(),
        &store,
    )
    .unwrap()
    .session;
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"head down")),
        SimTime::from_ns(anchor_moment().nanoseconds() + SECOND),
        BoundaryInput::Posture(Posture::new(Measure::new(trunk).unwrap(), Legs::Horizontal).unwrap()),
    );
    s.enqueue(AuthorizedInput::from_command_receipt(
        Digest::of_canonical(b"a test's own command"),
        ev,
    ))
    .unwrap();
    let end = anchor_moment().nanoseconds() + until;
    while s.record().accepted().time().nanoseconds() < end {
        let nx = SimTime::from_ns(s.record().accepted().time().nanoseconds() + 1);
        s = run_until(s, nx).unwrap_or_else(|st| panic!("{:?}", st.fault()));
        each(&body, &s);
    }
}

fn staged_on(
    body: &CompiledBody,
    pkt: ParameterPacket<SyntheticFixture>,
    key: &'static str,
    act: Option<f64>,
    vols: &[f64],
) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    let lens = arena_lens(body)?;
    let sys = body.initialization(
        body.bind(pkt)?,
        BoundaryPort::new(Vec::new())?,
        InitializationRequest::at(anchor_moment()).reading(&lens),
    )?;
    let mut ws = sys.workspace();
    let (water, alb) = (
        blood(body, key, Species::Water),
        blood(body, key, Species::Albumin),
    );
    let (held, stages, nrows) = (ws.unknowns_mut()[alb], ws.fitted_slots().start, body.rows().len());
    if let Some(a) = act {
        let heart = index(body, memory("CV", "activation", Context::Body));
        for sl in (0..stages).filter(|sl| sl % nrows == heart) {
            ws.unknowns_mut()[sl] = a;
        }
    }
    let mut out = Vec::with_capacity(vols.len());
    for &v in vols {
        for sl in (0..stages).filter(|sl| sl % nrows == water) {
            ws.unknowns_mut()[sl] = v - ALBUMIN_VOLUME * held;
        }
        out.push(sys.stage_residuals(&ws, ws.legs_of(0)[0])?.to_vec());
    }
    Ok(out)
}

fn staged(
    body: &CompiledBody,
    key: &'static str,
    vols: &[f64],
) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    staged_on(body, arena_packet(body)?, key, None, vols)
}

fn residuals_at(body: &CompiledBody, key: &'static str, vol: f64) -> Result<Vec<f64>, InitializationFailure> {
    Ok(staged(body, key, &[vol])?.remove(0))
}

fn margin(e: f64, vu: f64, v: f64) -> f64 {
    let apart = v - vu;
    let r = if apart < 0.0 { vu / v } else { 1.0 };
    let col = 2.0 * SHARE * r * r * r.sqrt();
    e * WIDTH * WIDTH * (1.0 + col) / (4.0 * (apart * apart + WIDTH * WIDTH).sqrt())
}

fn check_closed_form(
    body: &CompiledBody,
    sites: &[(&'static str, f64, f64)],
) -> Result<(), InitializationFailure> {
    for &(key, e, vu) in sites {
        let row = wall_row(body, key);
        let rest = residuals_at(body, key, vu)?[row];
        for v in [vu / 2.0, vu / 4.0] {
            let wall = rest - residuals_at(body, key, v)?[row] + e * (1.0 - SHARE) * WIDTH / 2.0;
            let r = vu / v;
            let shrunk = (vu / 1.5) * (1.0 - r * r.sqrt());
            let closed = e * SHARE * shrunk;
            let (lo, hi) = (
                -e * SHARE * WIDTH * WIDTH / (4.0 * -shrunk),
                e * WIDTH * WIDTH / (4.0 * (vu - v)),
            );
            let gap = wall - closed;
            assert!(gap > lo - 1e-12 && gap < hi + 1e-12);
        }
    }
    Ok(())
}

fn filled(
    body: &CompiledBody,
    key: &'static str,
    e: f64,
    vu: f64,
    vol: f64,
) -> Result<(f64, f64, f64), InitializationFailure> {
    let (energy, row) = (
        index(body, algebraic("CV", "elastic energy", Context::Body)),
        wall_row(body, key),
    );
    let step = (vol - vu) / INTERVALS as f64;
    let vols: Vec<f64> = (0..=INTERVALS).map(|i| vu + step * i as f64).collect();
    let st = staged(body, key, &vols)?;
    let at_rest = e * (1.0 - SHARE) * WIDTH / 2.0;
    let (mut work, mut band) = (0.0, 0.0);
    for (i, (v, res)) in vols.iter().zip(&st).enumerate() {
        let w = match i {
            0 | INTERVALS => 1.0,
            odd if odd % 2 == 1 => 4.0,
            _ => 2.0,
        };
        work += w * (st[0][row] - res[row] + at_rest);
        band += w * margin(e, vu, *v);
    }
    Ok((
        st[0][energy] - st[INTERVALS][energy],
        work * step / 3.0,
        (band * step / 3.0).abs(),
    ))
}

fn check_store_work(
    body: &CompiledBody,
    sites: &[(&'static str, f64, f64)],
) -> Result<(), InitializationFailure> {
    for &(key, e, vu) in sites {
        for v in [vu / 2.0, vu / 4.0] {
            let (grown, work, band) = filled(body, key, e, vu, v)?;
            assert!((grown - work).abs() <= band);
        }
    }
    Ok(())
}

fn check_store_join(
    body: &CompiledBody,
    sites: &[(&'static str, f64, f64)],
) -> Result<(), InitializationFailure> {
    let (energy, apart) = (
        index(body, algebraic("CV", "elastic energy", Context::Body)),
        0.05,
    );
    for &(key, e, vu) in sites {
        let row = wall_row(body, key);
        for v in [vu - 10.0, vu + 10.0] {
            let (grown, work, band) = filled(body, key, e, vu, v)?;
            assert!((grown - work).abs() <= band);
            let near = staged(body, key, &[vu, v - apart, v, v + apart])?;
            let slope = (near[1][energy] - near[3][energy]) / (2.0 * apart);
            let wall = near[0][row] - near[2][row] + e * (1.0 - SHARE) * WIDTH / 2.0;
            assert!((slope - wall).abs() <= margin(e, vu, v));
        }
    }
    Ok(())
}

fn contracting(
    body: &CompiledBody,
    key: &'static str,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut pkt = arena_packet(body)?;
    pkt.synthetic(
        ParameterKey::new("cv.active-elastance"),
        Binding::Site(bed(key)),
        Measure::<Elastance>::new(ACTIVE)?,
        "bed fixture: synthetic",
    )?;
    Ok(pkt)
}

fn unit_store(vu: f64, v: f64) -> f64 {
    let stretched = smooth_max(v - vu, WIDTH);
    let short = -smooth_max(vu - v, WIDTH);
    let sm = vu + short;
    let r = vu / sm;
    let shrunk = (vu / 1.5) * (1.0 - r * r.sqrt());
    0.5 * stretched * stretched + SHARE * (vu * (short - sm / vu * shrunk) / 0.5)
}

#[test]
fn head_down_tilt_runs_and_closes_elastic_ledger() {
    let leg_w = lumen(vessel("leg veins"), Species::Water);
    let (mut first, mut least) = (None, f64::INFINITY);
    tilted(-0.2, 31 * SECOND, |b, s| {
        let w = value(b, s, leg_w);
        first.get_or_insert(w);
        least = if w < least { w } else { least };
    });
    assert!(least > 0.5 * first.unwrap());

    let leg_p = pressure(vessel("leg veins"));
    let store = RowKind::Amount {
        site: site::<TissueSite>("body"),
        space: Space::Elastic,
        species: Species::Energy,
    };
    let sum = algebraic("CV", "elastic energy", Context::Body);
    let (mut collapsed, mut emptied) = (None, (f64::INFINITY, 0.0));
    tilted(-0.2, 11 * SECOND, |b, s| {
        let held = value(b, s, store);
        assert!(held > 0.0 && (held - value(b, s, sum)).abs() <= 1e-6 * held);
        let (p, v) = (value(b, s, leg_p), value(b, s, leg_w));
        if p < 0.0 {
            collapsed.get_or_insert((v, p));
            if v < emptied.0 {
                emptied = (v, p);
            }
        }
    });
    let (st_v, st_p) = collapsed.unwrap();
    assert!(emptied.0 < st_v - 10.0 && emptied.1 < st_p);
}

#[test]
fn below_its_unstressed_volume_a_marked_vein_follows_the_closed_form() -> Result<(), InitializationFailure> {
    let body = arena_body()?;
    check_closed_form(&body, &VEINS)?;
    let (e, vu, row) = (1.0, 700.0, wall_row(&body, "systemic arteries"));
    let wall = residuals_at(&body, "systemic arteries", vu)?[row]
        - residuals_at(&body, "systemic arteries", vu / 2.0)?[row]
        + e * WIDTH / 2.0;
    assert!((wall - e * smooth_max(-vu / 2.0, WIDTH)).abs() < 1e-12);
    Ok(())
}

#[test]
fn below_its_unstressed_volume_a_marked_veins_store_is_the_work_of_its_pressure()
-> Result<(), InitializationFailure> {
    check_store_work(&arena_body()?, &VEINS)
}

#[test]
fn at_its_unstressed_volume_a_marked_veins_store_and_its_slope_join_the_store_above()
-> Result<(), InitializationFailure> {
    check_store_join(&arena_body()?, &VEINS)
}

#[test]
fn below_its_unstressed_volume_a_marked_bed_follows_the_closed_form() -> Result<(), InitializationFailure> {
    check_closed_form(&marked_beds()?, &BEDS)
}

#[test]
fn below_its_unstressed_volume_a_marked_beds_store_is_the_work_of_its_pressure()
-> Result<(), InitializationFailure> {
    check_store_work(&marked_beds()?, &BEDS)
}

#[test]
fn a_name_that_is_no_bed_of_the_slice_is_refused_as_undeclared() {
    for (named, stray) in [
        (&["no such bed"][..], "no such bed"),
        (&["central veins"][..], "central veins"),
        (&["liver bed"][..], "liver bed"),
        (&["splanchnic bed", "splanchnic beds"][..], "splanchnic beds"),
    ] {
        assert_eq!(
            Slice::with_collapsible_beds(named).err(),
            Some(AdmissionError::Anatomy(AnatomyDefect::Undeclared { site: stray }))
        );
    }
}

#[test]
fn as_a_marked_bed_empties_the_stroke_work_into_its_wall_follows_its_store()
-> Result<(), InitializationFailure> {
    let body = marked_beds()?;
    let store = index(
        &body,
        RowKind::Amount {
            site: site::<TissueSite>("body"),
            space: Space::Elastic,
            species: Species::Energy,
        },
    );
    let energy = index(&body, algebraic("CV", "elastic energy", Context::Body));
    for (key, _, vu) in BEDS {
        let st = staged_on(
            &body,
            contracting(&body, key)?,
            key,
            Some(0.5),
            &[vu, vu + 50.0, vu / 2.0, vu / 4.0],
        )?;
        let rise = |at: usize, r: usize| st[0][r] - st[at][r];
        let above = rise(1, store) / rise(1, energy);
        assert!(above.is_finite() && above != 0.0);
        for at in [2, 3] {
            assert!(
                rise(at, energy) > 0.0
                    && (rise(at, store) / rise(at, energy) - above).abs() <= 1e-9 * above.abs()
            );
        }
    }
    Ok(())
}

#[test]
fn unmarked_floors_active_elastance_store_and_zero_volume_refusals() -> Result<(), InitializationFailure> {
    let v_body = arena_body()?;
    assert!(matches!(
        residuals_at(&v_body, "central veins", -1.0),
        Err(InitializationFailure::Undefined { law }) if law == LawName { owner: "CV", local: "vein collapse" }
    ));

    let body = marked_beds()?;
    check_store_join(&body, &BEDS)?;

    let (e, vu, row) = (2.0, 100.0, wall_row(&body, "leg bed"));
    let wall = residuals_at(&body, "leg bed", vu)?[row] - residuals_at(&body, "leg bed", vu / 2.0)?[row]
        + e * WIDTH / 2.0;
    assert!((wall - e * smooth_max(-vu / 2.0, WIDTH)).abs() < 1e-12);
    let mut shares: Vec<&str> = body
        .parameters()
        .iter()
        .filter(|s| s.key() == ParameterKey::new("cv.collapse-share"))
        .filter_map(|s| match s.binding() {
            Binding::Site(st) => Some(st.key()),
            _ => None,
        })
        .collect();
    shares.sort_unstable();
    assert_eq!(
        shares,
        [
            "central veins",
            "leg veins",
            "peritubular bed",
            "pulmonary vein",
            "splanchnic bed",
            "splanchnic veins"
        ]
    );

    let energy = index(&body, algebraic("CV", "elastic energy", Context::Body));
    for ((key, passive, vu), contr) in BEDS.into_iter().zip([2.0 * ACTIVE, ACTIVE]) {
        let (vols, rest) = ([vu, vu / 2.0, vu / 4.0], unit_store(vu, vu));
        for act in [0.5, 1.0] {
            let st = staged_on(&body, contracting(&body, key)?, key, Some(act), &vols)?;
            let el = passive + act * contr;
            for at in [1, 2] {
                let (grown, held) = (
                    st[0][energy] - st[at][energy],
                    el * (unit_store(vu, vols[at]) - rest),
                );
                assert!((grown - held).abs() <= 1e-9 * held);
            }
        }
        assert!(matches!(
            residuals_at(&body, key, -1.0),
            Err(InitializationFailure::Undefined { law }) if law == LawName { owner: "CV", local: "bed collapse" }
        ));
    }
    Ok(())
}
