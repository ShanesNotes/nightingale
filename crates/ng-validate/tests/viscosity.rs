use ng_contract::*;
use ng_validate::*;

const WATER: f64 = 100.0;
const WATER_PER_VOLUME: f64 = 55_508.0;
const PRESSURES: (f64, f64) = (100.0, 10.0);
const BEDS: [&str; 11] = [
    "pulmonary bed",
    "gut bed",
    "muscle bed",
    "glomerular bed",
    "peritubular bed",
    "brain bed",
    "coronary bed",
    "liver bed",
    "fat bed",
    "skin bed",
    "bone bed",
];

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let z = || Measure::new(0.0).unwrap();
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(z(), z(), z()))
        .id()
}
fn algebraic(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName { owner, local },
        at,
    })
}
fn viscosity() -> RowKind {
    algebraic("HC", "viscosity", Context::Body)
}
fn veins(species: Species) -> RowKind {
    RowKind::Amount {
        site: site::<VesselSegment>("central veins"),
        species,
        space: Space::Lumen,
    }
}
fn debt(bed: SiteId) -> RowKind {
    algebraic("MT", "oxygen_debt_per_bed", Context::Site(bed))
}
fn circulation(from: SiteId, to: SiteId) -> RowKind {
    algebraic("CV", "circulation", Context::Edge { from, to })
}
fn cells(bed: &'static str, species: Species) -> RowKind {
    RowKind::Amount {
        site: site::<CapillaryBed>(bed),
        species,
        space: Space::Cells,
    }
}
fn memory(local: &'static str) -> RowKind {
    RowKind::Memory(Slot {
        law: LawName { owner: "CV", local },
        at: Context::Body,
    })
}
fn thermal(bed: &'static str) -> RowKind {
    RowKind::Amount {
        site: site::<CapillaryBed>(bed),
        species: Species::Energy,
        space: Space::Thermal,
    }
}
fn index(body: &CompiledBody, kind: RowKind) -> usize {
    body.rows().iter().position(|r| r.kind() == kind).unwrap()
}

fn staged(body: &CompiledBody, each: &[Vec<(usize, f64)>]) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    staged_on(body, body_packet(body)?, each)
}

fn staged_on(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    each: &[Vec<(usize, f64)>],
) -> Result<Vec<Vec<f64>>, InitializationFailure> {
    Ok(
        staged_in(body, packet, each, |ws| vec![ws.legs_of(0)[0]], |_, _| Ok(()))?
            .into_iter()
            .flatten()
            .collect(),
    )
}

fn staged_in(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    each: &[Vec<(usize, f64)>],
    legs: impl Fn(&AdmissionWorkspace) -> Vec<LegHandle>,
    prep: impl FnOnce(&InitializationSystem<'_>, &mut AdmissionWorkspace) -> Result<(), InitializationFailure>,
) -> Result<Vec<Vec<Vec<f64>>>, InitializationFailure> {
    let lens = body_lens(body)?;
    let port = BoundaryPort::new(WholeBody::anchored(anchor_moment()))?;
    let sys = body.initialization(
        body.bind(packet)?,
        port,
        InitializationRequest::at(anchor_moment()).reading(&lens),
    )?;
    let mut ws = sys.workspace();
    prep(&sys, &mut ws)?;
    let (stages, rows) = (ws.fitted_slots().start, body.rows().len());
    let mut out = Vec::with_capacity(each.len());
    for vals in each {
        for &(row, val) in vals {
            for sl in (0..stages).filter(|sl| sl % rows == row) {
                ws.unknowns_mut()[sl] = val;
            }
        }
        out.push(
            legs(&ws)
                .into_iter()
                .map(|leg| sys.stage_residuals(&ws, leg))
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    Ok(out)
}

fn closed_form(h: f64) -> f64 {
    let odds = |s: f64| s / (1.0 - s);
    2.0 * 1.25 * (1.0 + 3.0 * (odds(h) / odds(0.6)) * 1.25)
}

fn cv_pressures(body: &CompiledBody) -> Vec<(usize, f64)> {
    body.rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r.kind(), RowKind::Algebraic(s) if s.law.owner == "CV" && s.law.local.contains("pressure")))
        .map(|(i, _)| i)
        .enumerate()
        .map(|(n, at)| (at, 10.0 + 7.0 * n as f64))
        .collect()
}

fn saturated(body: &CompiledBody) -> Vec<(usize, f64)> {
    BEDS.iter()
        .map(|b| (index(body, cells(b, Species::Water)), 1_000.0 * WATER_PER_VOLUME))
        .chain(
            BEDS.iter()
                .map(|b| (index(body, cells(b, Species::Oxygen)), 10_000.0)),
        )
        .collect()
}

#[test]
fn viscosity_exponents_whole_body_scope_and_all_circulation_edges() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let reads = |b: &CompiledBody| {
        let key = ParameterKey::new("cv.reference-viscosity");
        (
            b.parameters().iter().any(|s| s.key() == key),
            b.rows().iter().any(|r| r.kind() == viscosity()),
        )
    };
    assert_eq!(
        (reads(&body), reads(&arena_body()?)),
        ((true, true), (false, false))
    );

    let (hb, w, fld) = (
        index(&body, veins(Species::Hemoglobin)),
        index(&body, veins(Species::Water)),
        index(&body, viscosity()),
    );
    let h_trials = |hs: &[f64]| -> Vec<Vec<(usize, f64)>> {
        hs.iter()
            .map(|h| vec![(w, WATER * WATER_PER_VOLUME), (hb, 5.0 * h * WATER), (fld, 1.0)])
            .collect()
    };
    let pkt1 = body_packet_at_viscosity_exponent(&body, Measure::new(1.0)?)?;
    for ((_, want), res) in
        [(0.4, 8.75), (0.2, 5.625)]
            .iter()
            .zip(staged_on(&body, pkt1, &h_trials(&[0.4, 0.2]))?)
    {
        assert!((1.0 - res[fld] - want).abs() <= 1e-12 * want);
    }
    for (h, res) in [0.4, 0.2].iter().zip(staged(&body, &h_trials(&[0.4, 0.2]))?) {
        let want = closed_form(*h);
        assert!((1.0 - res[fld] - want).abs() <= 1e-12 * want);
    }

    let circ: Vec<usize> = body
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r.kind(), RowKind::Algebraic(s) if s.law.owner == "CV" && s.law.local == "circulation"))
        .map(|(i, _)| i)
        .collect();
    let mut start = cv_pressures(&body);
    start.extend(circ.iter().map(|&at| (at, 0.0)));
    let each: Vec<_> = [1.0, 2.0]
        .iter()
        .map(|mu| start.iter().copied().chain([(fld, *mu)]).collect())
        .collect();
    let st = staged(&body, &each)?;
    let moved: Vec<usize> = (0..body.rows().len()).filter(|&i| st[0][i] != st[1][i]).collect();
    let mut read = circ.clone();
    read.push(fld);
    read.sort_unstable();
    assert_eq!((circ.len(), moved), (22, read));
    for at in circ {
        let (once, twice) = (-st[0][at], -st[1][at]);
        assert!(once != 0.0 && (twice - once / 2.0).abs() <= 1e-12 * once.abs());
    }
    Ok(())
}

#[test]
fn the_chest_rests_at_the_pressure_its_beds_lymph_thresholds_are_stated_over()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let rest = f64::from_bits(Compensated::of(&body_breath()?.pleural_rest).bits()[0]);
    let pleura = index(
        &body,
        algebraic(
            "RS",
            "enclosure_pressure",
            Context::Site(site::<EnclosedSpace>("pleural space")),
        ),
    );
    assert!(staged(&body, &[vec![(pleura, rest)]])?[0][pleura].abs() < 1e-12);
    Ok(())
}

#[test]
fn viscosity_uses_expm1_at_near_zero_and_extreme_exponents() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (hb, w, fld) = (
        index(&body, veins(Species::Hemoglobin)),
        index(&body, veins(Species::Water)),
        index(&body, viscosity()),
    );
    let h = 0.4;
    let trial = vec![(w, WATER * WATER_PER_VOLUME), (hb, 5.0 * h * WATER), (fld, 1.0)];
    // Precomputed ln(1 - 0.4) = ln(0.6) and ln(1 - 0.6) = ln(0.4).
    let (lh, lr) = (-0.5108256237659907_f64, -0.916290731874155_f64);
    for c in [1e-3, 1e-6, 1e-15, 1e-17] {
        let pkt = body_packet_at_viscosity_exponent(&body, Measure::new(c)?)?;
        let got = 1.0 - staged_on(&body, pkt, core::slice::from_ref(&trial))?[0][fld];
        let ratio = if c.abs() < 1e-12 {
            // Limit of (exp(c ln(1-h)) - 1) / (exp(c ln(1-h_ref)) - 1) as c -> 0.
            lh / lr
        } else {
            let taylor = |x: f64| x + x * x / 2.0 + x * x * x / 6.0 + x * x * x * x / 24.0;
            taylor(c * lh) / taylor(c * lr)
        };
        let want = 2.0 * 1.25 * (1.0 + 3.0 * 1.25 * ratio);
        let rel = (got - want).abs() / want;
        assert!(
            got.is_finite() && rel < 1e-12,
            "c={c}: got={got:.15e}, want={want:.15e}, rel={rel:.3e}"
        );
    }
    // At c = -390.0, whole = expm1(c * ln(1 - 0.6)) overflows when squared in the denominator (native-contract 66).
    let pkt = body_packet_at_viscosity_exponent(&body, Measure::new(-390.0)?)?;
    assert_eq!(
        staged_on(&body, pkt, core::slice::from_ref(&trial)).err(),
        Some(InitializationFailure::Undefined {
            law: LawName {
                owner: "HC",
                local: "viscosity",
            },
        })
    );
    Ok(())
}

#[test]
fn a_plain_edges_flow_falls_as_viscosity_over_its_reference_rises() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (art, cor) = (
        site::<VesselSegment>("systemic arteries"),
        site::<CapillaryBed>("coronary bed"),
    );
    let pr = |at| index(&body, algebraic("CV", "blood pressure", Context::Site(at)));
    let (flow, fld) = (index(&body, circulation(art, cor)), index(&body, viscosity()));
    let mus = [1.0, 2.0, 0.5];
    let each: Vec<_> = mus
        .iter()
        .map(|mu| {
            vec![
                (pr(art), PRESSURES.0),
                (pr(cor), PRESSURES.1),
                (flow, 0.0),
                (fld, *mu),
            ]
        })
        .collect();
    let laws: Vec<f64> = staged(&body, &each)?.iter().map(|r| -r[flow]).collect();
    assert!(laws[0] > 0.0);
    for (mu, law) in mus.iter().zip(&laws) {
        let want = laws[0] / mu;
        assert!((law - want).abs() <= 1e-12 * want);
    }
    Ok(())
}

#[test]
fn a_beds_inflow_resistance_falls_with_its_debt_by_its_form() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (art, cor, vns) = (
        site::<VesselSegment>("systemic arteries"),
        site::<CapillaryBed>("coronary bed"),
        site::<VesselSegment>("central veins"),
    );
    let pr = |at| index(&body, algebraic("CV", "blood pressure", Context::Site(at)));
    let (inf, outf) = (
        index(&body, circulation(art, cor)),
        index(&body, circulation(cor, vns)),
    );
    let (owed, fld, share, half) = (index(&body, debt(cor)), index(&body, viscosity()), 0.5, 8e-3);
    let debts = [0.0, -1e-29, half, 3.0 * half];
    let each: Vec<_> = debts
        .iter()
        .map(|d| {
            vec![
                (pr(art), PRESSURES.0),
                (pr(cor), 50.0),
                (pr(vns), PRESSURES.1),
                (inf, 0.0),
                (outf, 0.0),
                (fld, 1.0),
                (owed, *d),
            ]
        })
        .collect();
    let (into, out): (Vec<f64>, Vec<f64>) = staged(&body, &each)?.iter().map(|r| (-r[inf], -r[outf])).unzip();
    assert!(into[0] > 0.0 && out[0] > 0.0 && into[1].to_bits() == into[0].to_bits());
    for ((d, law), away) in debts.iter().zip(&into).zip(&out) {
        let want = into[0] * (d + half) / (d + half - share * d);
        assert!((law - want).abs() <= 1e-12 * want && away.to_bits() == out[0].to_bits());
    }
    Ok(())
}

#[test]
fn the_shunt_keeps_its_fraction_when_the_pulmonary_bed_owes_oxygen() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (art, lung, vn) = (
        site::<VesselSegment>("pulmonary artery"),
        site::<CapillaryBed>("pulmonary bed"),
        site::<VesselSegment>("pulmonary vein"),
    );
    let pr = |at| index(&body, algebraic("CV", "blood pressure", Context::Site(at)));
    let (inf, outf, shunt) = (
        index(&body, circulation(art, lung)),
        index(&body, circulation(lung, vn)),
        index(&body, circulation(art, vn)),
    );
    let (fld, owed_i) = (index(&body, viscosity()), index(&body, debt(lung)));
    let trial = |owed, bp, thr, byp| {
        vec![
            (pr(art), PRESSURES.0),
            (pr(lung), bp),
            (pr(vn), PRESSURES.1),
            (inf, thr),
            (outf, thr),
            (shunt, byp),
            (fld, 1.0),
            (owed_i, owed),
        ]
    };
    let mid = (PRESSURES.0 + PRESSURES.1) / 2.0;
    for owed in [0.0, 1e-3] {
        let r0 = &staged(&body, &[trial(owed, mid, 0.0, 0.0)])?[0];
        let (i0, o0) = (-r0[inf], -r0[outf]);
        assert!(i0 > 0.0 && o0 > 0.0);
        let bp = PRESSURES.1 + (PRESSURES.0 - PRESSURES.1) * i0 / (i0 + o0);
        let thr = 2.0 * i0 * o0 / (i0 + o0);
        let byp0 = thr * 0.02 / 0.98;
        let r1 = &staged(&body, &[trial(owed, bp, thr, byp0)])?[0];
        let (into, out, byp) = (thr - r1[inf], thr - r1[outf], byp0 - r1[shunt]);
        assert!(into > 0.0 && byp > 0.0 && (into - out).abs() <= 1e-12 * into);
        assert!((byp / (byp + into) - 0.02).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn every_beds_inflow_but_the_liver_the_peritubular_and_the_pulmonary_bed_widens_with_its_debt()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let rows: Vec<RowKind> = body.rows().iter().map(Row::kind).collect();
    let owed: Vec<usize> = (0..rows.len())
        .filter(|&i| matches!(rows[i], RowKind::Algebraic(s) if s.law.local == "oxygen_debt_per_bed"))
        .collect();
    let mut start = cv_pressures(&body);
    start.push((index(&body, viscosity()), 1.0));
    let each: Vec<_> = [0.0, 1.0]
        .iter()
        .map(|d| {
            start
                .iter()
                .copied()
                .chain(owed.iter().map(|&i| (i, *d)))
                .collect()
        })
        .collect();
    let st = staged(&body, &each)?;
    let mut moved: Vec<RowKind> = (0..rows.len())
        .filter(|&i| st[0][i] != st[1][i] && !owed.contains(&i))
        .map(|i| rows[i])
        .collect();
    let art = site::<VesselSegment>("systemic arteries");
    let mut fed: Vec<RowKind> = [
        "gut bed",
        "muscle bed",
        "glomerular bed",
        "brain bed",
        "coronary bed",
        "fat bed",
        "skin bed",
        "bone bed",
    ]
    .into_iter()
    .map(|b| circulation(art, site::<CapillaryBed>(b)))
    .collect();
    moved.sort_unstable();
    fed.sort_unstable();
    assert_eq!((owed.len(), moved), (11, fed));
    Ok(())
}

#[test]
fn every_beds_inflow_keeps_its_resistance_at_rest_and_the_lung_and_the_peritubular_bed_at_a_debt()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let rows: Vec<RowKind> = body.rows().iter().map(Row::kind).collect();
    let beds = BEDS.map(site::<CapillaryBed>);
    let inflows: Vec<(SiteId, usize)> = (0..rows.len())
        .filter_map(|i| match rows[i] {
            RowKind::Algebraic(s) if s.law.owner == "CV" && s.law.local == "circulation" => match s.at {
                Context::Edge { to, .. } if beds.contains(&to) => Some((to, i)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let owed = beds.map(|b| index(&body, debt(b)));
    let mut base = cv_pressures(&body);
    base.push((index(&body, viscosity()), 1.0));
    base.extend(inflows.iter().map(|&(_, i)| (i, 0.0)));
    let loaded: Vec<(usize, f64)> = BEDS
        .iter()
        .map(|b| (index(&body, cells(b, Species::Lactate)), 1.0))
        .collect();
    let unowed: Vec<(usize, f64)> = owed.iter().map(|&i| (i, 0.0)).collect();
    let first = staged(
        &body,
        &[
            [base.clone(), unowed.clone()].concat(),
            [base.clone(), loaded.clone(), unowed].concat(),
        ],
    )?;
    let laws = |s: &[f64]| -> Vec<(usize, f64)> { owed.iter().map(|&i| (i, -s[i])).collect() };
    let second = staged(
        &body,
        &[
            [base.clone(), laws(&first[0])].concat(),
            [base, loaded, laws(&first[1])].concat(),
        ],
    )?;
    assert_eq!(inflows.len(), 10);
    for &(_, at) in &inflows {
        let (free, kept) = (-first[0][at], -second[0][at]);
        assert!(free != 0.0 && (kept / free - 1.0).abs() <= 4.0 * f64::EPSILON);
    }
    for silent in ["pulmonary bed", "peritubular bed"] {
        let bed = site::<CapillaryBed>(silent);
        assert!(-first[1][index(&body, debt(bed))] > 0.0);
        for &(_, at) in inflows.iter().filter(|(to, _)| *to == bed) {
            assert_eq!((-second[1][at]).to_bits(), (-first[0][at]).to_bits());
        }
    }
    Ok(())
}

fn refused_at_its_row(kind: RowKind) -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let id = body.rows()[index(&body, kind)].id();
    let lens = body_lens(&body)?;
    let port = BoundaryPort::new(WholeBody::anchored(anchor_moment()))?;
    let sys = body.initialization(
        body.bind(body_packet(&body)?)?,
        port,
        InitializationRequest::at(anchor_moment()).reading(&lens),
    )?;
    let mut ws = sys.workspace();
    let slot = ws.endpoint(0).start + id.index();
    ws.unknowns_mut()[slot] = -1.0;
    let hist = MethodHistory::new(Digest::of_canonical(b"synthetic"), anchor_moment(), Vec::new());
    assert_eq!(
        sys.admit(ws, hist).err(),
        Some(InitializationFailure::Inconsistent {
            row: AdmissionRow::Body(id),
        })
    );
    Ok(())
}

#[test]
fn admission_refuses_negative_myocardial_work_at_its_memory_row() -> Result<(), InitializationFailure> {
    refused_at_its_row(memory("work memory"))
}

#[test]
fn admission_refuses_a_negative_contractile_store_at_its_row() -> Result<(), InitializationFailure> {
    refused_at_its_row(algebraic("CV", "contractile store", Context::Body))
}

fn only_the_payers_burn_follows(
    owner: &'static str,
    field: &'static str,
    payer: &str,
    step: f64,
) -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let work = index(&body, algebraic(owner, field, Context::Body));
    let ox: Vec<usize> = BEDS
        .iter()
        .map(|b| index(&body, cells(b, Species::Oxygen)))
        .collect();
    let each: Vec<_> = [0.0, step, 2.0 * step]
        .iter()
        .map(|w| [saturated(&body), vec![(work, *w)]].concat())
        .collect();
    let st = staged(&body, &each)?;
    for (bed, &row) in BEDS.iter().zip(&ox) {
        let (once, twice) = (st[1][row] - st[0][row], st[2][row] - st[0][row]);
        if *bed == payer {
            assert!(once != 0.0 && (twice - 2.0 * once).abs() <= 1e-6 * once.abs());
        } else {
            assert_eq!(once.to_bits(), 0.0_f64.to_bits());
        }
    }
    Ok(())
}

#[test]
fn only_the_coronary_beds_burn_follows_the_hearts_work_and_in_proportion() -> Result<(), InitializationFailure>
{
    only_the_payers_burn_follows("CV", "myocardial_work", "coronary bed", 18_000.0)
}

#[test]
fn only_the_muscle_beds_burn_follows_the_work_of_breathing_and_in_proportion()
-> Result<(), InitializationFailure> {
    only_the_payers_burn_follows("RS", "work_of_breathing", "muscle bed", 4_000.0)
}

#[test]
fn the_work_follows_the_contractile_store_in_systole_and_the_field_is_the_memory()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (held, store, act, work, rate, phase) = (
        index(&body, memory("work memory")),
        index(&body, algebraic("CV", "contractile store", Context::Body)),
        index(&body, memory("activation")),
        index(&body, algebraic("CV", "myocardial_work", Context::Body)),
        index(&body, algebraic("CV", "rate", Context::Body)),
        index(&body, memory("phase")),
    );
    let at = |m, s, f| {
        vec![
            (held, m),
            (store, s),
            (act, 0.0),
            (work, f),
            (rate, 1.0),
            (phase, 0.0),
        ]
    };
    let each = [
        at(0.0, 1e4, 0.0),
        at(0.0, 2e4, 0.0),
        at(0.0, 3e4, 0.0),
        at(1e4, 1e4, 1e4),
        at(2e4, 1e4, 0.0),
    ];
    let every = |ws: &AdmissionWorkspace| -> Vec<LegHandle> {
        (0..)
            .map(|p| ws.legs_of(p))
            .take_while(|l| !l.is_empty())
            .flatten()
            .collect()
    };
    let st = staged_in(&body, body_packet(&body)?, &each, every, |_, _| Ok(()))?;
    assert!(!st[0].is_empty());
    for (leg, first) in st[0].iter().enumerate() {
        let row = |s: usize, r: usize| st[s][leg][r];
        let (once, twice, itself) = (
            row(1, held) - first[held],
            row(2, held) - first[held],
            row(3, held) - first[held],
        );
        assert!(once != 0.0 && (twice - 2.0 * once).abs() <= 1e-9 * once.abs() && itself * once < 0.0);
        assert!((itself - 0.25 * 1e4 * -first[phase]).abs() <= 1e-9 * itself.abs());
        assert_eq!((row(3, work), row(4, work).abs()), (0.0, 2e4));
    }
    Ok(())
}

fn phase_through_the_cycle(
    body: &CompiledBody,
) -> impl FnOnce(&InitializationSystem<'_>, &mut AdmissionWorkspace) -> Result<(), InitializationFailure> {
    let (phase, rows) = (index(body, memory("phase")), body.rows().len());
    let valves: Vec<usize> = (0..rows)
        .filter(|&i| matches!(body.rows()[i].kind(), RowKind::Memory(s) if s.law.local == "valves"))
        .collect();
    move |sys, ws| {
        let stages = ws.fitted_slots().start;
        for sl in (0..stages).filter(|sl| valves.contains(&(sl % rows))) {
            ws.unknowns_mut()[sl] = 1.0;
        }
        let pts = sys.points();
        for p in 0..pts {
            let end = if p == 0 { 1.0 } else { p as f64 / pts as f64 };
            let (last, int) = (ws.endpoint(p).start, ws.interior(p).start);
            ws.unknowns_mut()[last + phase] = end;
            ws.unknowns_mut()[int + phase] = end - 2.0 / (3.0 * pts as f64);
        }
        for _ in 0..2 * pts {
            if !sys.sweep(ws)? {
                return Ok(());
            }
        }
        panic!("topology does not settle");
    }
}

#[test]
fn the_work_memory_falls_toward_zero_in_diastole_at_the_speed_it_follows_the_store_in_systole()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (held, store, act, rate, phase) = (
        index(&body, memory("work memory")),
        index(&body, algebraic("CV", "contractile store", Context::Body)),
        index(&body, memory("activation")),
        index(&body, algebraic("CV", "rate", Context::Body)),
        index(&body, memory("phase")),
    );
    let at = |m, s| vec![(held, m), (store, s), (act, 0.0), (rate, 1.0), (phase, 0.0)];
    let each = [
        at(0.0, 1e4),
        at(1e4, 1e4),
        at(2e4, 1e4),
        at(1e4, 3e4),
        at(1e4, 0.0),
    ];
    let legs = |ws: &AdmissionWorkspace| vec![ws.legs_of(10)[0], ws.legs_of(60)[0]];
    let st = staged_in(
        &body,
        body_packet(&body)?,
        &each,
        legs,
        phase_through_the_cycle(&body),
    )?;
    let [sys, dia] = [0, 1].map(|l| st.iter().map(|s| s[l][held]).collect::<Vec<_>>());
    let secs = -st[0][1][phase];
    assert!(sys[1] != sys[4] && dia[0] == 0.0 && dia[1] > 0.0);
    assert_eq!(dia[1].to_bits(), (0.25 * 1e4 * secs).to_bits());
    assert_eq!(dia[2], 2.0 * dia[1]);
    assert_eq!(dia[3].to_bits(), dia[1].to_bits());
    assert_eq!(dia[1].to_bits(), sys[4].to_bits());
    Ok(())
}

#[test]
fn a_unit_of_the_hearts_work_adds_a_unit_to_the_coronary_beds_heat() -> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (work, rate, phase, heat) = (
        index(&body, algebraic("CV", "myocardial_work", Context::Body)),
        index(&body, algebraic("CV", "rate", Context::Body)),
        index(&body, memory("phase")),
        index(&body, thermal("coronary bed")),
    );
    let step = 18_000.0;
    let each: Vec<_> = [0.0, step]
        .iter()
        .map(|w| [saturated(&body), vec![(rate, 1.0), (work, *w)]].concat())
        .collect();
    let st = staged(&body, &each)?;
    let secs = -st[0][phase];
    let added = (st[0][heat] - st[1][heat]) / secs / step;
    assert!(secs > 0.0 && (added - 1.0).abs() <= 2e-4);
    Ok(())
}

#[test]
fn the_coronary_bed_burns_its_design_8_at_the_resting_work_and_its_basal_with_none()
-> Result<(), InitializationFailure> {
    let body = whole_body()?;
    let (work, ox, fat) = (
        index(&body, algebraic("CV", "myocardial_work", Context::Body)),
        index(&body, cells("coronary bed", Species::Oxygen)),
        index(&body, cells("coronary bed", Species::FattyAcids)),
    );
    let each: Vec<_> = [(0.0, 0.0), (0.0, 1e4), (18_072.0, 0.0), (18_072.0, 1e4)]
        .iter()
        .map(|&(w, h)| [saturated(&body), vec![(work, w), (ox, h)]].concat())
        .collect();
    let st = staged(&body, &each)?;
    let (basal, rest) = (st[1][fat] - st[0][fat], st[3][fat] - st[2][fat]);
    assert!(rest > 0.0 && (basal / rest - (8.0 - 1.32) / 8.0).abs() <= 1e-4);
    Ok(())
}
