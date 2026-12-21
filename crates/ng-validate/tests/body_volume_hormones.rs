extern crate alloc;

#[allow(dead_code)]
mod body_common;

use body_common::{ANCHOR_CLOCK, MILLISECOND, SECOND, finite, lead};
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::{AuthorizedInput, Running, Session, Step};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const SETTLE_PASSES: usize = 6;
const SALT_LOAD: f64 = 1_000.0;
const DAY_S: u64 = 86_400;
const NIGHT_START_S: u64 = 16 * 3_600;
const HOUR_S: u64 = 3_600;
const POSTURE_SETTLE_S: u64 = 10;
const POSTURE_END_S: u64 = 120;

fn at(seconds: u64) -> SimTime {
    SimTime::from_ns(anchor_moment().nanoseconds() + seconds * SECOND)
}

fn amount_idx(body: &CompiledBody, site_key: &str, space: Space, species: Species) -> usize {
    body.rows()
        .iter()
        .position(|row| {
            matches!(
                row.kind(),
                RowKind::Amount {
                    site,
                    space: sp,
                    species: q,
                } if site.key() == site_key && sp == space && q == species
            )
        })
        .unwrap_or_else(|| panic!("missing amount row ({site_key}, {space:?}, {species:?})"))
}

fn slot_idx(body: &CompiledBody, owner: &'static str, local: &str) -> usize {
    body.rows()
        .iter()
        .position(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local == local
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("missing slot row ({owner}:{local})"))
}

fn slot_idx_containing(body: &CompiledBody, owner: &'static str, part: &str) -> usize {
    body.rows()
        .iter()
        .position(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local.contains(part)
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("missing slot row ({owner}:*{part}*)"))
}

fn algebraic_mask(body: &CompiledBody) -> Vec<bool> {
    // Skip BC's nonlinear acidity solve during explicit fixed-point settling; it is unaffected by the volume links.
    body.rows()
        .iter()
        .map(|row| match row.kind() {
            RowKind::Algebraic(slot) => slot.law.owner != BloodChemistry::CARD,
            _ => false,
        })
        .collect()
}

fn sum_species(body: &CompiledBody, session: &Session<'_, Running>, species: Species) -> f64 {
    let view = session.record().accepted();
    body.rows()
        .iter()
        .filter(|row| matches!(row.kind(), RowKind::Amount { species: q, .. } if q == species))
        .map(|row| lead(view.value(row.id())))
        .sum()
}

fn admitted_start() -> (
    &'static CompiledBody,
    InitializationSystem<'static>,
    AdmissionWorkspace,
) {
    // Leak is confined to this test process so the admitted start can be probed directly.
    let body = Box::leak(Box::new(whole_body().expect("whole body compiles")));
    let packet = body_packet(body).expect("body packet");
    let lens = body_lens(body).expect("body lens");
    let port = BoundaryPort::new(WholeBody::anchored(anchor_moment())).expect("anchored");
    let (system, workspace) = solve_fixture(body, packet, port, &lens, anchor_moment())
        .unwrap_or_else(|err| panic!("admission failed: {err:?}"));
    (body, system, workspace)
}

fn settle_and_evaluate(
    system: &InitializationSystem<'_>,
    base_ws: &AdmissionWorkspace,
    alg: &[bool],
    tweaks: &[(usize, f64)],
) -> (Vec<f64>, Vec<f64>) {
    let mut ws = base_ws.clone();
    let nrows = alg.len();
    let stages = ws.fitted_slots().start;
    let nstages = stages / nrows;
    for &(row, value) in tweaks {
        for s in 0..nstages {
            ws.unknowns_mut()[s * nrows + row] = value;
        }
    }
    let last_base = (nstages - 1) * nrows;
    let fixed: Vec<bool> = {
        let mut m = vec![false; nrows];
        for &(row, _) in tweaks {
            m[row] = true;
        }
        m
    };
    for _ in 0..SETTLE_PASSES {
        let res = system.evaluate(&ws).expect("evaluate");
        for row in 0..nrows {
            if alg[row] && !fixed[row] {
                let delta = -res[last_base + row];
                for s in 0..nstages {
                    ws.unknowns_mut()[s * nrows + row] += delta;
                }
            }
        }
    }
    let res = system.evaluate(&ws).expect("final evaluate");
    let state = ws.unknowns_mut()[last_base..last_base + nrows].to_vec();
    let rates = res[last_base..last_base + nrows].iter().map(|r| -r).collect();
    (state, rates)
}

fn accepted<'m>(session: Session<'m, Running>) -> Session<'m, Running> {
    let mut step = session.step();
    loop {
        match step {
            Step::Accepted(next, _) => return next,
            Step::Refused(retrying) => step = retrying.retry(),
            Step::Faulted(faulted) => panic!("solver fault: {:?}", faulted.fault()),
        }
    }
}

fn enqueue(session: &mut Session<'_, Running>, event: BoundaryEvent) {
    let inp = AuthorizedInput::from_command_receipt(Digest::of_canonical(b"body-volume-hormones"), event);
    session.enqueue(inp).expect("enqueued");
}

fn posture_event(at_s: u64, trunk: f64, legs: Legs, tag: &[u8]) -> BoundaryEvent {
    let posture = Posture::new(finite::<Dimensionless>(trunk), legs).expect("valid posture");
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(tag)),
        at(at_s),
        BoundaryInput::Posture(posture),
    )
}

fn sleep_event(at_s: u64, sleep: Sleep, tag: &[u8]) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(tag)),
        at(at_s),
        BoundaryInput::Sleep(sleep),
    )
}

#[test]
fn pressure_natriuresis_raises_sodium_excretion_with_hormones_held() {
    let (body, system, base_ws) = admitted_start();
    let alg = algebraic_mask(body);
    let nrows = alg.len();
    let last_base = base_ws.fitted_slots().start - nrows;
    let base_vals = base_ws.clone().unknowns_mut().to_vec();
    let base_u = |row: usize| base_vals[last_base + row];

    let p_mem = slot_idx(body, Renal::CARD, "peritubular pressure memory");
    let duct_na = amount_idx(body, "collecting duct", Space::Lumen, Species::Sodium);
    let tub_na = amount_idx(body, "renal tubule", Space::Lumen, Species::Sodium);
    let p_base = base_u(p_mem);

    // Keep every hormone bound pool explicitly pinned at its admitted value.
    let held: Vec<(usize, f64)> = [
        ("glomerular bed", Species::AngiotensinII),
        ("peritubular bed", Species::AngiotensinII),
        ("systemic arteries", Species::AngiotensinII),
        ("peritubular bed", Species::Aldosterone),
        ("peritubular bed", Species::NatriureticPeptide),
        ("peritubular bed", Species::Vasopressin),
    ]
    .into_iter()
    .map(|(site, sp)| {
        let r = amount_idx(body, site, Space::Bound, sp);
        (r, base_u(r))
    })
    .collect();

    let mut t_low = held.clone();
    t_low.push((p_mem, p_base));
    let (_, r_low) = settle_and_evaluate(&system, &base_ws, &alg, &t_low);

    let mut t_high = held.clone();
    t_high.push((p_mem, p_base * 1.25));
    let (_, r_high) = settle_and_evaluate(&system, &base_ws, &alg, &t_high);

    let d_tub = r_high[tub_na] - r_low[tub_na];
    let d_duct = r_high[duct_na] - r_low[duct_na];
    assert!(
        d_tub > 0.0 && d_duct > 0.0,
        "raising peritubular pressure memory with hormones held must raise lumen sodium (less reclaim): d_tub={d_tub:+.4e}, d_duct={d_duct:+.4e}"
    );
}

#[test]
fn every_volume_hormone_loop_link_moves_its_reader_in_the_loop_direction_at_admitted_start() {
    let (body, system, base_ws) = admitted_start();
    let alg = algebraic_mask(body);
    let nrows = alg.len();
    let last_base = base_ws.fitted_slots().start - nrows;
    let base_vals = base_ws.clone().unknowns_mut().to_vec();
    let base_u = |row: usize| base_vals[last_base + row];

    let (base_state, base_rates) = settle_and_evaluate(&system, &base_ws, &alg, &[]);

    let delta_rate = |row_in: usize, factor: f64, row_out: usize| -> f64 {
        let val = base_u(row_in);
        let (_, r) = settle_and_evaluate(&system, &base_ws, &alg, &[(row_in, val * factor)]);
        r[row_out] - base_rates[row_out]
    };
    let delta_state = |row_in: usize, factor: f64, row_out: usize| -> f64 {
        let val = base_u(row_in);
        let (s, _) = settle_and_evaluate(&system, &base_ws, &alg, &[(row_in, val * factor)]);
        s[row_out] - base_state[row_out]
    };

    let tub_na = amount_idx(body, "renal tubule", Space::Lumen, Species::Sodium);
    let duct_na = amount_idx(body, "collecting duct", Space::Lumen, Species::Sodium);
    let duct_k = amount_idx(body, "collecting duct", Space::Lumen, Species::Potassium);
    let duct_h2o = amount_idx(body, "collecting duct", Space::Lumen, Species::Water);
    let glom_ne = amount_idx(body, "renal junction", Space::Bound, Species::Norepinephrine);
    let glom_ang = amount_idx(body, "glomerular bed", Space::Bound, Species::AngiotensinII);
    let pt_ang = amount_idx(body, "peritubular bed", Space::Bound, Species::AngiotensinII);
    let pt_aldo = amount_idx(body, "peritubular bed", Space::Bound, Species::Aldosterone);
    let pt_anp = amount_idx(body, "peritubular bed", Space::Bound, Species::NatriureticPeptide);
    let pt_avp = amount_idx(body, "peritubular bed", Space::Bound, Species::Vasopressin);
    let art_ang = amount_idx(body, "systemic arteries", Space::Bound, Species::AngiotensinII);
    let art_k = amount_idx(body, "systemic arteries", Space::Lumen, Species::Potassium);
    let art_renin = amount_idx(body, "pulmonary bed", Space::Plasma, Species::Renin);
    let art_ang_p = amount_idx(body, "pulmonary bed", Space::Plasma, Species::AngiotensinII);
    let art_aldo_p = amount_idx(body, "central veins", Space::Lumen, Species::Aldosterone);
    let art_anp_p = amount_idx(body, "central veins", Space::Lumen, Species::NatriureticPeptide);
    let art_avp_p = amount_idx(body, "central veins", Space::Lumen, Species::Vasopressin);
    let brain_na = amount_idx(body, "brain bed", Space::Plasma, Species::Sodium);
    let cv_h2o = amount_idx(body, "central veins", Space::Lumen, Species::Water);
    let ra_h2o = amount_idx(body, "right atrium", Space::Lumen, Species::Water);
    let p_mem = slot_idx(body, Renal::CARD, "peritubular pressure memory");
    let wall_mem = slot_idx(body, Endocrine::CARD, "atrial wall stress memory");
    let wall_stress = slot_idx_containing(body, Cardiovascular::CARD, "atrial_wall_stress");
    let avp_drive = slot_idx_containing(body, Nervous::CARD, "vasopressin_drive");
    let renin_sec = slot_idx_containing(body, Renal::CARD, "renin_secretion");

    let mut checks: Vec<(&str, f64, bool)> = Vec::new();
    let mut check = |name: &'static str, d: f64, want_pos: bool| checks.push((name, d, want_pos));

    check(
        "macula densa Na UP -> renin UP? (want DOWN)",
        delta_state(tub_na, 1.1, renin_sec),
        false,
    );
    check(
        "renal junction NE UP -> renin UP",
        delta_state(glom_ne, 1.1, renin_sec),
        true,
    );
    check(
        "glomerular AngII UP -> renin DOWN",
        delta_state(glom_ang, 1.1, renin_sec),
        false,
    );
    check(
        "plasma renin UP -> AngII plasma rate UP",
        delta_rate(art_renin, 1.2, art_ang_p),
        true,
    );
    check(
        "arterial AngII Bound UP -> aldosterone rate UP",
        delta_rate(art_ang, 1.2, art_aldo_p),
        true,
    );
    check(
        "arterial plasma K UP -> aldosterone rate UP",
        delta_rate(art_k, 1.1, art_aldo_p),
        true,
    );
    check(
        "peritubular AngII UP -> duct Na lumen rate DOWN (more reclaim)",
        delta_rate(pt_ang, 1.2, duct_na),
        false,
    );
    check(
        "peritubular Aldosterone UP -> duct Na lumen rate DOWN (more reclaim)",
        delta_rate(pt_aldo, 1.2, duct_na),
        false,
    );
    check(
        "peritubular Aldosterone UP -> duct K lumen rate UP (more secretion)",
        delta_rate(pt_aldo, 1.2, duct_k),
        true,
    );
    check(
        "peritubular ANP UP -> duct Na lumen rate UP (less reclaim)",
        delta_rate(pt_anp, 1.2, duct_na),
        true,
    );
    check(
        "peritubular pressure memory UP -> duct Na lumen rate UP (less reclaim)",
        delta_rate(p_mem, 1.2, duct_na),
        true,
    );
    check(
        "right atrium water UP -> atrial wall stress UP",
        delta_state(ra_h2o, 1.1, wall_stress),
        true,
    );
    check(
        "atrial wall stress memory UP -> ANP rate UP",
        delta_rate(wall_mem, 1.2, art_anp_p),
        true,
    );
    check(
        "brain plasma Na UP -> vasopressin drive UP",
        delta_state(brain_na, 1.05, avp_drive),
        true,
    );
    check(
        "central vein water DOWN -> vasopressin drive UP",
        delta_state(cv_h2o, 0.95, avp_drive),
        true,
    );
    check(
        "brain plasma Na UP -> vasopressin plasma rate UP",
        delta_rate(brain_na, 1.05, art_avp_p),
        true,
    );
    check(
        "peritubular AVP UP -> duct water lumen rate DOWN (more reclaim)",
        delta_rate(pt_avp, 1.2, duct_h2o),
        false,
    );

    let bad: Vec<String> = checks
        .iter()
        .filter(|(_, d, want_pos)| !(if *want_pos { *d > 0.0 } else { *d < 0.0 }))
        .map(|(name, d, want_pos)| {
            format!(
                "{name}: delta={d:+.4e} (expected {})",
                if *want_pos { "> 0" } else { "< 0" }
            )
        })
        .collect();
    assert!(bad.is_empty(), "wrong loop link signs:\n{}", bad.join("\n"));
}

#[test]
fn lying_down_raises_the_natriuretic_peptide() {
    let body = &whole_body().expect("whole body compiles");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let wall_mem_row = body.rows()[slot_idx(body, Endocrine::CARD, "atrial wall stress memory")].id();
    let wall_stress_row =
        body.rows()[slot_idx_containing(body, Cardiovascular::CARD, "atrial_wall_stress")].id();

    let run_posture = |lie_down: bool| -> (f64, f64, f64) {
        let store = MemoryStore::default();
        let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
        let mut session = admit_at(
            body,
            body_packet(body).expect("body packet"),
            port,
            &core,
            &lens,
            anchor,
            &store,
        )
        .expect("admitted")
        .session;
        enqueue(&mut session, posture_event(1, 1.0, Legs::Standing, b"stand"));
        if lie_down {
            enqueue(
                &mut session,
                posture_event(POSTURE_SETTLE_S, 0.0, Legs::Horizontal, b"supine"),
            );
        }
        let end = at(POSTURE_END_S);
        while session.record().accepted().time() < end {
            session = accepted(session);
        }
        let view = session.record().accepted();
        let stress = lead(view.value(wall_stress_row));
        let mem = lead(view.value(wall_mem_row));
        let anp = sum_species(body, &session, Species::NatriureticPeptide);
        (stress, mem, anp)
    };

    let (u_stress, u_mem, u_anp) = run_posture(false);
    let (s_stress, s_mem, s_anp) = run_posture(true);
    assert!(
        s_stress > u_stress && s_mem > u_mem && s_anp > u_anp,
        "lying down must raise atrial wall stress, memory, and natriuretic peptide: upright=({u_stress:.6e}, {u_mem:.6e}, {u_anp:.6e}) supine=({s_stress:.6e}, {s_mem:.6e}, {s_anp:.6e})"
    );
}

#[test]
#[ignore = "two 24-hour passes of the whole body: a job's evidence, not the merge proof's"]
fn a_salt_load_is_excreted_over_twenty_four_hours() {
    let body = &whole_body().expect("whole body compiles");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let end_s = 600 + DAY_S;

    let run_pass = |with_load: bool| -> Vec<(u64, f64)> {
        let store = RollingStore::new();
        let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
        let mut session = admit_at(
            body,
            body_packet(body).expect("body packet"),
            port,
            &core,
            &lens,
            anchor,
            &store,
        )
        .expect("admitted")
        .session;
        if with_load {
            let meal = Meal::new(at(600))
                .with(finite::<Sodium>(SALT_LOAD))
                .with(finite::<Chloride>(SALT_LOAD));
            enqueue(
                &mut session,
                BoundaryEvent::new(
                    InputId::new(Digest::of_canonical(b"salt-load")),
                    at(60),
                    BoundaryInput::Meal(meal),
                ),
            );
        }
        let mut hourly = Vec::new();
        let mut next_h = 0u64;
        while session.record().accepted().time() < at(end_s) {
            session = accepted(session);
            let elapsed_s =
                (session.record().accepted().time().nanoseconds() - anchor.nanoseconds()) / SECOND;
            if elapsed_s >= next_h * HOUR_S {
                hourly.push((next_h, sum_species(body, &session, Species::Sodium)));
                next_h += 1;
            }
        }
        hourly.push((24, sum_species(body, &session, Species::Sodium)));
        hourly
    };

    let control = run_pass(false);
    let load = run_pass(true);
    let final_excess = load.last().expect("load").1 - control.last().expect("control").1;
    assert!(
        final_excess < 0.10 * SALT_LOAD,
        "after 24 h, excess sodium {final_excess:.4} >= 10% of load {SALT_LOAD}"
    );
}

#[test]
#[ignore = "a 24-hour pass of the whole body: a job's evidence, not the merge proof's"]
fn night_urine_flow_falls_below_the_days() {
    let body = &whole_body().expect("whole body compiles");
    let packet = body_packet(body).expect("body packet");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let store = RollingStore::new();
    let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
    let mut session = admit_at(body, packet, port, &core, &lens, anchor, &store)
        .expect("admitted")
        .session;
    enqueue(
        &mut session,
        sleep_event(NIGHT_START_S, Sleep::Nrem, b"night-sleep"),
    );
    enqueue(&mut session, sleep_event(DAY_S, Sleep::Awake, b"morning-wake"));

    let urine_row = body.rows()[slot_idx(body, Boundary::CARD, "urine")].id();
    let mut day_sum = 0.0_f64;
    let mut day_n = 0u64;
    let mut night_sum = 0.0_f64;
    let mut night_n = 0u64;
    let mut next_sample = 60u64;
    while session.record().accepted().time() < at(DAY_S) {
        session = accepted(session);
        let elapsed_s = (session.record().accepted().time().nanoseconds() - anchor.nanoseconds()) / SECOND;
        if elapsed_s >= next_sample {
            let flow = lead(session.record().accepted().value(urine_row));
            if elapsed_s < NIGHT_START_S {
                day_sum += flow;
                day_n += 1;
            } else {
                night_sum += flow;
                night_n += 1;
            }
            next_sample += 60;
        }
    }
    let day_mean = day_sum / day_n as f64;
    let night_mean = night_sum / night_n as f64;
    let _ = (ANCHOR_CLOCK, NonZeroU64::MIN);
    assert!(
        night_mean < day_mean,
        "night urine flow {night_mean:.6e} must fall below day urine flow {day_mean:.6e}"
    );
}
