extern crate alloc;

#[allow(dead_code)]
mod body_common;

use body_common::{MILLISECOND, SECOND, count, every_column, finite, lead, site};
use core::cell::{Cell, RefCell};
use ng_contract::*;
use ng_record::{AuthorizedInput, Running, Session, Step};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const SETTLE_PASSES: usize = 24;
const SETTLE_TOL: f64 = 1e-9;
const SALT_LOAD: f64 = 1_000.0;
const DAY_S: u64 = 86_400;
const NIGHT_START_S: u64 = 16 * 3_600;
const HOUR_S: u64 = 3_600;
const POSTURE_SETTLE_S: u64 = 10;
const POSTURE_END_S: u64 = 120;
const STRESS_WINDOW_S: u64 = 15;
const PRESSURE_WARM_S: u64 = 5;
const PRESSURE_END_S: u64 = 20;
const PRESSURE_SCALE: f64 = 1.15;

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

fn slot_idx_at_site(body: &CompiledBody, owner: &'static str, local: &str, at_site: SiteId) -> usize {
    body.rows()
        .iter()
        .position(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local == local && slot.at == Context::Site(at_site)
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("missing slot row ({owner}:{local} at {at_site:?})"))
}

fn algebraic_mask(body: &CompiledBody) -> Vec<bool> {
    // Settle the explicit acyclic algebraic rows of the volume-hormone loop; skip nonlinear/coupled rows in other cards.
    body.rows()
        .iter()
        .map(|row| match row.kind() {
            RowKind::Algebraic(slot) => match slot.law.owner {
                Receptor::CARD | Renal::CARD | Fluids::CARD | Endocrine::CARD => true,
                Nervous::CARD => slot.law.local.contains("vasopressin_drive"),
                Cardiovascular::CARD => {
                    slot.law.local == "blood pressure"
                        || slot.law.local == "pressure across the atrial walls"
                        || slot.law.local.contains("atrial_wall_stress")
                }
                _ => false,
            },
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

fn exchange_at_ns_in(
    body: &CompiledBody,
    head: &ng_record::HistorySegment,
    columns: &[ColumnId],
    at_ns: u64,
    picks: impl Fn(&str, &str) -> bool,
    on: impl Fn(SiteId, Species, Space) -> bool,
) -> f64 {
    let interval = head.interval();
    let piece = Interval::new(interval.start(), SimTime::from_ns(at_ns))
        .expect("target time lies within head interval");
    columns
        .iter()
        .filter(|col| {
            let origin = body.columns()[col.index()].origin();
            picks(origin.owner, origin.local)
        })
        .map(|&col| {
            let (forward, reverse) = head.exchange(col);
            let fwd = lead(forward.on(piece).expect("curve on piece")[1]);
            let rev = lead(reverse.on(piece).expect("curve on piece")[1]);
            count(body, col, &on) * (fwd - rev)
        })
        .sum()
}

fn exchange_at_ns(
    body: &CompiledBody,
    head: &ng_record::HistorySegment,
    columns: &[ColumnId],
    at_ns: u64,
    picks: impl Fn(&str, &str) -> bool,
    species: Species,
) -> f64 {
    exchange_at_ns_in(body, head, columns, at_ns, picks, |_, of, _| of == species)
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

type ProbeResult = (Vec<f64>, Vec<f64>);

struct AdmittedProbe {
    inner: ng_solver::Core,
    armed: Cell<bool>,
    sources: Vec<RefusalSource>,
    row_names: Vec<String>,
    algebraic: Vec<bool>,
    tweaks: Vec<Vec<(usize, f64)>>,
    out: RefCell<Option<Result<Vec<ProbeResult>, String>>>,
}

impl AdmittedProbe {
    fn settle_one(
        &self,
        problem: &CoupledProblem<'_>,
        start: StageTime,
        base: &[f64],
        tweak: &[(usize, f64)],
    ) -> Result<ProbeResult, String> {
        let nrows = base.len();
        let mut held = base.to_vec();
        let mut fixed = vec![false; nrows];
        for &(row, value) in tweak {
            held[row] = value;
            fixed[row] = true;
        }
        let rates = |unknowns: &[f64]| -> Result<Vec<f64>, String> {
            let mut ws = problem.workspace();
            ws.unknowns_mut().copy_from_slice(unknowns);
            let eval = problem.evaluate(&ws.point(start)).map_err(|failure| {
                let extra = match &failure {
                    TrialFailure::Refused(r) => match r.reason() {
                        NumericalRefusal::TrialDomain { source } => {
                            format!(" -> {:?}", self.sources.get(source.index()))
                        }
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                format!("stage evaluation failed: {failure:?}{extra}")
            })?;
            Ok(eval.residuals().iter().map(|r| -r).collect())
        };
        let mut converged = false;
        let mut last_max = f64::INFINITY;
        for pass in 0..SETTLE_PASSES {
            let off = rates(&held).map_err(|e| {
                let named: Vec<_> = tweak
                    .iter()
                    .map(|&(r, v)| format!("{} ({r}) = {v}", self.row_names[r]))
                    .collect();
                format!("pass {pass} (tweak {named:?}): {e}")
            })?;
            let mut max_delta = 0.0_f64;
            for (&delta, (&is_alg, &is_fixed)) in off.iter().zip(self.algebraic.iter().zip(&fixed)) {
                if is_alg && !is_fixed {
                    let abs = delta.abs();
                    if abs > max_delta {
                        max_delta = abs;
                    }
                }
            }
            last_max = max_delta;
            if max_delta <= SETTLE_TOL {
                converged = true;
                break;
            }
            for ((val, delta), (&is_alg, &is_fixed)) in
                held.iter_mut().zip(off).zip(self.algebraic.iter().zip(&fixed))
            {
                if is_alg && !is_fixed {
                    *val += delta;
                }
            }
        }
        if !converged {
            return Err(format!(
                "algebraic settling did not converge after {SETTLE_PASSES} passes: max_delta={last_max:.3e}"
            ));
        }
        let final_rates = rates(&held)?;
        Ok((held, final_rates))
    }
}

impl CoupledSolver for AdmittedProbe {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if !self.armed.get() {
            return self.inner.solve(problem, ticket);
        }
        if self.out.borrow().is_none() {
            let run = || -> Result<Vec<ProbeResult>, String> {
                let start = ticket.at(0).map_err(|e| format!("ticket.at(0): {e:?}"))?;
                let base = problem.workspace().unknowns_mut().to_vec();
                let mut results = Vec::with_capacity(self.tweaks.len() + 1);
                let base_res = self.settle_one(problem, start, &base, &[])?;
                for tweak in &self.tweaks {
                    let concrete: Vec<(usize, f64)> = tweak
                        .iter()
                        .map(|&(row, factor)| (row, base_res.0[row] * factor))
                        .collect();
                    results.push(self.settle_one(problem, start, &base_res.0, &concrete)?);
                }
                results.insert(0, base_res);
                Ok(results)
            };
            *self.out.borrow_mut() = Some(run());
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

fn probe_admitted(body: &CompiledBody, tweaks: Vec<Vec<(usize, f64)>>) -> Vec<ProbeResult> {
    let store = KeepsNothing;
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
    let probe = AdmittedProbe {
        inner: ng_solver::Core::new(LONGEST_STEP),
        armed: Cell::new(false),
        sources: body.refusal_sources().to_vec(),
        row_names: body.rows().iter().map(|r| format!("{:?}", r.kind())).collect(),
        algebraic: algebraic_mask(body),
        tweaks,
        out: RefCell::new(None),
    };
    let session = admit_at(
        body,
        body_packet(body).expect("body packet"),
        port,
        &probe,
        &lens,
        anchor,
        &store,
    )
    .expect("admitted")
    .session;
    probe.armed.set(true);
    let _ = session.step();
    probe
        .out
        .into_inner()
        .expect("probe executed")
        .unwrap_or_else(|err| panic!("admitted probe failed: {err}"))
}

#[test]
fn pressure_natriuresis_raises_sodium_excretion_with_hormones_held() {
    let body = &whole_body().expect("whole body compiles");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let columns = every_column(body);
    let arteries = site::<VesselSegment>("systemic arteries");
    let peritubular = site::<CapillaryBed>("peritubular bed");
    let duct = site::<VesselSegment>("collecting duct");
    let bladder = site::<VesselSegment>("bladder");
    let art_p_row =
        body.rows()[slot_idx_at_site(body, Cardiovascular::CARD, "blood pressure", arteries)].id();
    let pt_p_row = body.rows()[slot_idx(body, Renal::CARD, "peritubular pressure")].id();
    let p_mem_row = body.rows()[slot_idx(body, Renal::CARD, "peritubular pressure memory")].id();
    let v2_row = body
        .rows()
        .iter()
        .find(|row| {
            matches!(
                row.kind(),
                RowKind::Algebraic(slot)
                    if slot.law.owner == Receptor::CARD
                        && slot.law.local.contains("vasopressin")
                        && slot.at == Context::Site(peritubular)
            )
        })
        .expect("peritubular vasopressin effect row")
        .id();

    let is_urine = |_: &str, local: &str| local == "urine";
    let is_reclaim = |owner: &str, local: &str| owner == Renal::CARD && local == "reclaim sodium";
    let is_reclaim_h2o = |owner: &str, local: &str| owner == Renal::CARD && local == "reclaim water";
    let is_tubular = |owner: &str, local: &str| owner == Renal::CARD && local == "tubular flow";
    let duct_out =
        |s: SiteId, of: Species, sp: Space| s == duct && of == Species::Sodium && sp == Space::Lumen;
    let bladder_in =
        |s: SiteId, of: Species, sp: Space| s == bladder && of == Species::Sodium && sp == Space::Lumen;
    let duct_out_h2o =
        |s: SiteId, of: Species, sp: Space| s == duct && of == Species::Water && sp == Space::Lumen;
    let bladder_in_h2o =
        |s: SiteId, of: Species, sp: Space| s == bladder && of == Species::Water && sp == Space::Lumen;

    let run = |scale: f64| -> (f64, f64, f64, f64, f64, f64, f64, f64) {
        let store = KeepsNothing;
        let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
        let packet = body_packet_with_hormones_held_and_arterial_load(body, finite::<Dimensionless>(scale))
            .expect("packet");
        let mut session = admit_at(body, packet, port, &core, &lens, anchor, &store)
            .expect("admitted")
            .session;
        let v2_start = lead(session.record().accepted().value(v2_row));
        let warm_ns = anchor.nanoseconds() + PRESSURE_WARM_S * SECOND;
        let end_ns = anchor.nanoseconds() + PRESSURE_END_S * SECOND;

        let mut prev_ns = session.record().accepted().time().nanoseconds();
        let mut art_sum = 0.0_f64;
        let mut pt_sum = 0.0_f64;
        let mut weight_ns = 0_u64;
        let mut warm_mark: Option<(f64, f64, f64, f64, f64)> = None;

        while session.record().accepted().time().nanoseconds() < end_ns {
            session = accepted(session);
            let view = session.record().accepted();
            let now_ns = view.time().nanoseconds();
            if warm_mark.is_none() && now_ns >= warm_ns {
                let head = session.conservation().head().expect("head");
                let u = -exchange_at_ns(body, &head, &columns, warm_ns, is_urine, Species::Sodium);
                let d = -exchange_at_ns_in(body, &head, &columns, warm_ns, is_reclaim, duct_out);
                let b = exchange_at_ns_in(body, &head, &columns, warm_ns, is_tubular, bladder_in);
                let dh = -exchange_at_ns_in(body, &head, &columns, warm_ns, is_reclaim_h2o, duct_out_h2o);
                let bh = exchange_at_ns_in(body, &head, &columns, warm_ns, is_tubular, bladder_in_h2o);
                warm_mark = Some((u, d, b, dh, bh));
            }
            let lo = prev_ns.max(warm_ns);
            let hi = now_ns.min(end_ns);
            if hi > lo {
                let dt = hi - lo;
                art_sum += lead(view.value(art_p_row)) * dt as f64;
                pt_sum += lead(view.value(pt_p_row)) * dt as f64;
                weight_ns += dt;
            }
            prev_ns = now_ns;
        }
        let v2_end = lead(session.record().accepted().value(v2_row));
        assert!(
            (v2_end - v2_start).abs() < 1e-4,
            "E_V2 must remain constant during the run with vasopressin held: scale={scale}, start={v2_start:.6}, end={v2_end:.6}"
        );
        let head = session.conservation().head().expect("head");
        let (u0, d0, b0, dh0, bh0) = warm_mark.expect("warm mark");
        let u1 = -exchange_at_ns(body, &head, &columns, end_ns, is_urine, Species::Sodium);
        let d1 = -exchange_at_ns_in(body, &head, &columns, end_ns, is_reclaim, duct_out);
        let b1 = exchange_at_ns_in(body, &head, &columns, end_ns, is_tubular, bladder_in);
        let dh1 = -exchange_at_ns_in(body, &head, &columns, end_ns, is_reclaim_h2o, duct_out_h2o);
        let bh1 = exchange_at_ns_in(body, &head, &columns, end_ns, is_tubular, bladder_in_h2o);
        let p_art = art_sum / weight_ns as f64;
        let p_pt = pt_sum / weight_ns as f64;
        let p_mem = lead(session.record().accepted().value(p_mem_row));
        let urine_na = u1 - u0;
        let duct_reclaimed_na = d1 - d0;
        let duct_to_bladder_na = b1 - b0;
        let duct_reclaimed_h2o = dh1 - dh0;
        let duct_to_bladder_h2o = bh1 - bh0;
        assert!(
            duct_reclaimed_na > 0.0
                && duct_to_bladder_na > 0.0
                && urine_na > 0.0
                && duct_reclaimed_h2o > 0.0
                && duct_to_bladder_h2o > 0.0,
            "expected positive duct reclaim, duct-to-bladder outflow, and urinary sodium/water: duct_na={duct_reclaimed_na:.4e}, bladder_na={duct_to_bladder_na:.4e}, urine_na={urine_na:.4e}, duct_h2o={duct_reclaimed_h2o:.4e}, bladder_h2o={duct_to_bladder_h2o:.4e}"
        );
        let duct_reclaim_frac = duct_reclaimed_na / (duct_reclaimed_na + duct_to_bladder_na);
        let duct_h2o_frac = duct_reclaimed_h2o / (duct_reclaimed_h2o + duct_to_bladder_h2o);
        (
            p_art,
            p_pt,
            p_mem,
            urine_na,
            duct_reclaim_frac,
            duct_h2o_frac,
            v2_start,
            v2_end,
        )
    };

    let (base_art, base_pt, base_mem, base_urine, base_frac, base_h2o_frac, base_v2_start, base_v2_end) =
        run(1.0);
    let (high_art, high_pt, high_mem, high_urine, high_frac, high_h2o_frac, high_v2_start, high_v2_end) =
        run(PRESSURE_SCALE);
    assert!(
        (high_v2_start - base_v2_start).abs() < 1e-3 && (high_v2_end - base_v2_end).abs() < 1e-3,
        "E_V2 must match across passes with vasopressin held: start ({base_v2_start:.6} vs {high_v2_start:.6}), end ({base_v2_end:.6} vs {high_v2_end:.6})"
    );
    assert!(
        (high_h2o_frac - base_h2o_frac).abs() < 1e-3,
        "collecting-duct water reclaim fraction must stay constant with vasopressin held: base={base_h2o_frac:.6}, high={high_h2o_frac:.6}"
    );
    assert!(
        (base_frac - high_frac) > 5.0 * (high_h2o_frac - base_h2o_frac).abs(),
        "sodium reclaim drop must dwarf any residual collecting-duct water reclaim shift: na_drop={:.6}, h2o_shift={:.6}",
        base_frac - high_frac,
        (high_h2o_frac - base_h2o_frac).abs()
    );
    assert!(
        high_art > base_art,
        "arterial load must raise mean arterial pressure: base={base_art:.4}, high={high_art:.4}"
    );
    assert!(
        high_pt > base_pt && high_mem > base_mem,
        "higher arterial pressure must reach peritubular bed and memory: pt ({base_pt:.4}->{high_pt:.4}), mem ({base_mem:.4}->{high_mem:.4})"
    );
    assert!(
        high_urine > base_urine,
        "higher arterial pressure with hormones held must raise integrated urinary sodium: base={base_urine:.6e}, high={high_urine:.6e}"
    );
    assert!(
        high_frac < base_frac,
        "higher arterial pressure with hormones held must reduce collecting-duct sodium reclaim fraction: base={base_frac:.6}, high={high_frac:.6}"
    );
}

#[test]
fn every_volume_hormone_loop_link_moves_its_reader_in_the_loop_direction_at_admitted_start() {
    let body = &whole_body().expect("whole body compiles");

    let tub_na = amount_idx(body, "renal tubule", Space::Lumen, Species::Sodium);
    let tub_h2o = amount_idx(body, "renal tubule", Space::Lumen, Species::Water);
    let duct_na = amount_idx(body, "collecting duct", Space::Lumen, Species::Sodium);
    let duct_k = amount_idx(body, "collecting duct", Space::Lumen, Species::Potassium);
    let duct_h2o = amount_idx(body, "collecting duct", Space::Lumen, Species::Water);
    let glom_ne = amount_idx(body, "renal junction", Space::Bound, Species::Norepinephrine);
    let glom_renin = amount_idx(body, "glomerular bed", Space::Plasma, Species::Renin);
    let glom_ang_p = amount_idx(body, "glomerular bed", Space::Plasma, Species::AngiotensinII);
    let glom_ang = amount_idx(body, "glomerular bed", Space::Bound, Species::AngiotensinII);
    let pt_h2o = amount_idx(body, "peritubular bed", Space::Plasma, Species::Water);
    let pt_ang_p = amount_idx(body, "peritubular bed", Space::Plasma, Species::AngiotensinII);
    let pt_ang = amount_idx(body, "peritubular bed", Space::Bound, Species::AngiotensinII);
    let pt_aldo_p = amount_idx(body, "peritubular bed", Space::Plasma, Species::Aldosterone);
    let pt_aldo = amount_idx(body, "peritubular bed", Space::Bound, Species::Aldosterone);
    let pt_anp_p = amount_idx(
        body,
        "peritubular bed",
        Space::Plasma,
        Species::NatriureticPeptide,
    );
    let pt_anp = amount_idx(body, "peritubular bed", Space::Bound, Species::NatriureticPeptide);
    let pt_k = amount_idx(body, "peritubular bed", Space::Plasma, Species::Potassium);
    let pt_avp_p = amount_idx(body, "peritubular bed", Space::Plasma, Species::Vasopressin);
    let pt_avp = amount_idx(body, "peritubular bed", Space::Bound, Species::Vasopressin);
    let art_ang_p_free = amount_idx(body, "systemic arteries", Space::Lumen, Species::AngiotensinII);
    let art_ang = amount_idx(body, "systemic arteries", Space::Bound, Species::AngiotensinII);
    let art_k = amount_idx(body, "systemic arteries", Space::Lumen, Species::Potassium);
    let pulm_renin = amount_idx(body, "pulmonary bed", Space::Plasma, Species::Renin);
    let pulm_ang_p = amount_idx(body, "pulmonary bed", Space::Plasma, Species::AngiotensinII);
    let cv_aldo_p = amount_idx(body, "central veins", Space::Lumen, Species::Aldosterone);
    let cv_anp_p = amount_idx(body, "central veins", Space::Lumen, Species::NatriureticPeptide);
    let cv_avp_p = amount_idx(body, "central veins", Space::Lumen, Species::Vasopressin);
    let brain_na = amount_idx(body, "brain bed", Space::Plasma, Species::Sodium);
    let cv_h2o = amount_idx(body, "central veins", Space::Lumen, Species::Water);
    let ra_h2o = amount_idx(body, "right atrium", Space::Lumen, Species::Water);
    let pt_p = slot_idx(body, Renal::CARD, "peritubular pressure");
    let p_mem = slot_idx(body, Renal::CARD, "peritubular pressure memory");
    let wall_mem = slot_idx(body, Endocrine::CARD, "atrial wall stress memory");
    let wall_stress = slot_idx_containing(body, Cardiovascular::CARD, "atrial_wall_stress");
    let avp_drive = slot_idx_containing(body, Nervous::CARD, "vasopressin_drive");
    let renin_sec = slot_idx_containing(body, Renal::CARD, "renin_secretion");

    let specs: &[(&str, usize, f64, usize, bool, bool)] = &[
        (
            "macula densa Na UP -> renin DOWN",
            tub_na,
            1.1,
            renin_sec,
            false,
            false,
        ),
        (
            "renal junction NE UP -> renin UP",
            glom_ne,
            1.1,
            renin_sec,
            true,
            false,
        ),
        (
            "macula densa Na DOWN -> glomerular renin plasma rate UP",
            tub_na,
            0.9,
            glom_renin,
            true,
            true,
        ),
        (
            "glomerular AngII Bound UP -> renin DOWN",
            glom_ang,
            1.1,
            renin_sec,
            false,
            false,
        ),
        (
            "plasma renin UP -> AngII plasma rate UP",
            pulm_renin,
            1.2,
            pulm_ang_p,
            true,
            true,
        ),
        (
            "glomerular free AngII UP -> glomerular bound rate UP",
            glom_ang_p,
            1.2,
            glom_ang,
            true,
            true,
        ),
        (
            "peritubular free AngII UP -> peritubular bound rate UP",
            pt_ang_p,
            1.2,
            pt_ang,
            true,
            true,
        ),
        (
            "arterial free AngII UP -> arterial bound rate UP",
            art_ang_p_free,
            1.2,
            art_ang,
            true,
            true,
        ),
        (
            "peritubular free Aldo UP -> peritubular bound rate UP",
            pt_aldo_p,
            1.2,
            pt_aldo,
            true,
            true,
        ),
        (
            "peritubular free ANP UP -> peritubular bound rate UP",
            pt_anp_p,
            1.2,
            pt_anp,
            true,
            true,
        ),
        (
            "arterial AngII Bound UP -> aldosterone rate UP",
            art_ang,
            1.2,
            cv_aldo_p,
            true,
            true,
        ),
        (
            "arterial plasma K UP -> aldosterone rate UP",
            art_k,
            1.1,
            cv_aldo_p,
            true,
            true,
        ),
        (
            "peritubular AngII Bound UP -> duct Na lumen rate DOWN",
            pt_ang,
            1.2,
            duct_na,
            false,
            true,
        ),
        (
            "peritubular Aldo Bound UP -> duct Na lumen rate DOWN",
            pt_aldo,
            1.2,
            duct_na,
            false,
            true,
        ),
        (
            "peritubular Aldo Bound UP -> duct K lumen rate UP",
            pt_aldo,
            1.2,
            duct_k,
            true,
            true,
        ),
        (
            "peritubular ANP Bound UP -> duct Na lumen rate UP",
            pt_anp,
            1.2,
            duct_na,
            true,
            true,
        ),
        (
            "peritubular water UP -> peritubular pressure UP",
            pt_h2o,
            1.01,
            pt_p,
            true,
            false,
        ),
        (
            "peritubular water UP -> peritubular pressure memory rate UP",
            pt_h2o,
            1.01,
            p_mem,
            true,
            true,
        ),
        (
            "peritubular pressure memory UP -> duct Na lumen rate UP",
            p_mem,
            1.2,
            duct_na,
            true,
            true,
        ),
        (
            "right atrium water UP -> atrial wall stress UP",
            ra_h2o,
            1.01,
            wall_stress,
            true,
            false,
        ),
        (
            "right atrium water UP -> atrial wall stress memory rate UP",
            ra_h2o,
            1.01,
            wall_mem,
            true,
            true,
        ),
        (
            "atrial wall stress memory UP -> ANP rate UP",
            wall_mem,
            1.2,
            cv_anp_p,
            true,
            true,
        ),
        (
            "brain plasma Na UP -> vasopressin drive UP",
            brain_na,
            1.02,
            avp_drive,
            true,
            false,
        ),
        (
            "central vein water DOWN -> vasopressin drive UP",
            cv_h2o,
            0.99,
            avp_drive,
            true,
            false,
        ),
        (
            "brain plasma Na UP -> vasopressin plasma rate UP",
            brain_na,
            1.02,
            cv_avp_p,
            true,
            true,
        ),
        (
            "peritubular free AVP UP -> peritubular bound rate UP",
            pt_avp_p,
            1.2,
            pt_avp,
            true,
            true,
        ),
        (
            "peritubular AVP Bound UP -> duct water lumen rate DOWN",
            pt_avp,
            1.2,
            duct_h2o,
            false,
            true,
        ),
        (
            "tubular water UP -> peritubular plasma K rate DOWN",
            tub_h2o,
            1.15,
            pt_k,
            false,
            true,
        ),
    ];

    let tweaks: Vec<Vec<(usize, f64)>> = specs.iter().map(|&(_, r, f, ..)| vec![(r, f)]).collect();
    let results = probe_admitted(body, tweaks);
    let (base_state, base_rates) = &results[0];

    let bad: Vec<String> = specs
        .iter()
        .enumerate()
        .filter_map(|(i, &(name, _, _, out, want_pos, is_rate))| {
            let (s, r) = &results[i + 1];
            let delta = if is_rate {
                r[out] - base_rates[out]
            } else {
                s[out] - base_state[out]
            };
            let ok = if want_pos { delta > 0.0 } else { delta < 0.0 };
            (!ok).then(|| {
                format!(
                    "{name}: delta={delta:+.4e} (expected {})",
                    if want_pos { "> 0" } else { "< 0" }
                )
            })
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
    let columns = every_column(body);
    let wall_mem_row = body.rows()[slot_idx(body, Endocrine::CARD, "atrial wall stress memory")].id();
    let wall_stress_row =
        body.rows()[slot_idx_containing(body, Cardiovascular::CARD, "atrial_wall_stress")].id();
    let heart_phase_row = body.rows()[slot_idx(body, Cardiovascular::CARD, "phase")].id();

    let is_anp_sec =
        |owner: &str, local: &str| owner == Endocrine::CARD && local == "natriuretic peptide secretion";
    let is_anp_clr =
        |owner: &str, local: &str| owner == Endocrine::CARD && local == "natriuretic peptide clearance";

    let run_posture = |lie_down: bool| -> (f64, f64, f64, f64, f64) {
        let store = KeepsNothing;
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
        let start_ns = anchor.nanoseconds() + POSTURE_SETTLE_S * SECOND;
        let win_ns = anchor.nanoseconds() + (POSTURE_END_S - STRESS_WINDOW_S) * SECOND;
        let end_ns = anchor.nanoseconds() + POSTURE_END_S * SECOND;

        let mut prev_ns = session.record().accepted().time().nanoseconds();
        let mut prev_phase = lead(session.record().accepted().value(heart_phase_row));
        let mut beat_open = false;
        let mut beat_sum = 0.0_f64;
        let mut beat_weight = 0_u64;
        let mut committed_sum = 0.0_f64;
        let mut committed_weight = 0_u64;
        let mut complete_beats = 0_u64;
        let mut mark: Option<(f64, f64)> = None;

        while session.record().accepted().time().nanoseconds() < end_ns {
            session = accepted(session);
            let view = session.record().accepted();
            let now_ns = view.time().nanoseconds();
            let phase = lead(view.value(heart_phase_row));
            if mark.is_none() && now_ns >= start_ns {
                let head = session.conservation().head().expect("head");
                let s0 = exchange_at_ns(
                    body,
                    &head,
                    &columns,
                    start_ns,
                    is_anp_sec,
                    Species::NatriureticPeptide,
                );
                let c0 = -exchange_at_ns(
                    body,
                    &head,
                    &columns,
                    start_ns,
                    is_anp_clr,
                    Species::NatriureticPeptide,
                );
                mark = Some((s0, c0));
            }
            if now_ns >= win_ns {
                if beat_open && now_ns > prev_ns {
                    let dt = now_ns - prev_ns;
                    beat_sum += lead(view.value(wall_stress_row)) * dt as f64;
                    beat_weight += dt;
                }
                if phase < prev_phase {
                    if beat_open && beat_weight > 0 {
                        committed_sum += beat_sum;
                        committed_weight += beat_weight;
                        complete_beats += 1;
                    }
                    beat_open = true;
                    beat_sum = 0.0;
                    beat_weight = 0;
                }
            }
            prev_ns = now_ns;
            prev_phase = phase;
        }
        assert!(
            complete_beats >= 8 && committed_weight > 0,
            "expected at least 8 complete beats for posture stress average, got {complete_beats}"
        );
        let head = session.conservation().head().expect("head");
        let (s0, c0) = mark.expect("start mark");
        let s1 = exchange_at_ns(
            body,
            &head,
            &columns,
            end_ns,
            is_anp_sec,
            Species::NatriureticPeptide,
        );
        let c1 = -exchange_at_ns(
            body,
            &head,
            &columns,
            end_ns,
            is_anp_clr,
            Species::NatriureticPeptide,
        );
        let stress_mean = committed_sum / committed_weight as f64;
        let mem = lead(session.record().accepted().value(wall_mem_row));
        let anp = sum_species(body, &session, Species::NatriureticPeptide);
        (stress_mean, mem, s1 - s0, c1 - c0, anp)
    };

    let (u_stress, u_mem, u_sec, u_clr, u_anp) = run_posture(false);
    let (s_stress, s_mem, s_sec, s_clr, s_anp) = run_posture(true);
    assert!(
        s_stress > u_stress && s_mem > u_mem && s_sec > u_sec && s_clr > u_clr && s_anp > u_anp,
        "lying down must raise beat-averaged stress, memory, secretion, clearance, and peptide: upright=({u_stress:.6e}, {u_mem:.6e}, {u_sec:.6e}, {u_clr:.6e}, {u_anp:.6e}) supine=({s_stress:.6e}, {s_mem:.6e}, {s_sec:.6e}, {s_clr:.6e}, {s_anp:.6e})"
    );
}

#[test]
#[ignore = "two 24-hour passes of the whole body: a job's evidence, not the merge proof's"]
fn a_salt_load_is_excreted_over_twenty_four_hours() {
    let body = &whole_body().expect("whole body compiles");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let columns = every_column(body);
    let end_s = 600 + DAY_S;
    let end_ns = anchor.nanoseconds() + end_s * SECOND;

    let is_gut = |owner: &str, local: &str| owner == Boundary::CARD && local.starts_with("gut ");
    let is_urine = |_: &str, local: &str| local == "urine";
    let is_sweat = |owner: &str, local: &str| owner == "MT" && local.starts_with("sweat ");
    let is_feces = |owner: &str, local: &str| owner == "GI" && local.starts_with("feces ");

    struct Pass {
        hourly_na: Vec<(u64, f64)>,
        init_na: f64,
        init_cl: f64,
        final_na: f64,
        final_cl: f64,
        na_flows: [f64; 4],
        cl_flows: [f64; 4],
    }

    let run_pass = |with_load: bool| -> Pass {
        let store = KeepsNothing;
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
        let init_na = sum_species(body, &session, Species::Sodium);
        let init_cl = sum_species(body, &session, Species::Chloride);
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
        let mut hourly_na = Vec::with_capacity(25);
        hourly_na.push((0, init_na));
        let mut next_h = 1u64;
        while session.record().accepted().time().nanoseconds() < end_ns {
            session = accepted(session);
            let elapsed_s =
                (session.record().accepted().time().nanoseconds() - anchor.nanoseconds()) / SECOND;
            if next_h <= 24 && elapsed_s >= next_h * HOUR_S {
                hourly_na.push((next_h, sum_species(body, &session, Species::Sodium)));
                next_h += 1;
            }
        }
        if next_h == 24 {
            hourly_na.push((24, sum_species(body, &session, Species::Sodium)));
        }
        let head = session.conservation().head().expect("head");
        let final_ns = session.record().accepted().time().nanoseconds();
        assert!(
            final_ns >= end_ns && final_ns - end_ns <= LONGEST_STEP,
            "final time {final_ns} must lie within one step of end {end_ns}"
        );
        let final_na = sum_species(body, &session, Species::Sodium);
        let final_cl = sum_species(body, &session, Species::Chloride);
        let flows = |sp: Species| {
            [
                exchange_at_ns(body, &head, &columns, final_ns, is_gut, sp),
                exchange_at_ns(body, &head, &columns, final_ns, is_urine, sp),
                exchange_at_ns(body, &head, &columns, final_ns, is_sweat, sp),
                exchange_at_ns(body, &head, &columns, final_ns, is_feces, sp),
            ]
        };
        Pass {
            hourly_na,
            init_na,
            init_cl,
            final_na,
            final_cl,
            na_flows: flows(Species::Sodium),
            cl_flows: flows(Species::Chloride),
        }
    };

    let ctrl = run_pass(false);
    let load = run_pass(true);
    assert_eq!(ctrl.hourly_na.len(), load.hourly_na.len());

    let extra_gut_na = load.na_flows[0] - ctrl.na_flows[0];
    let extra_gut_cl = load.cl_flows[0] - ctrl.cl_flows[0];
    assert!(
        (extra_gut_na - SALT_LOAD).abs() <= 1e-4 * SALT_LOAD,
        "extra gut sodium delivery {extra_gut_na:.6} must match load {SALT_LOAD}"
    );
    assert!(
        (extra_gut_cl - SALT_LOAD).abs() <= 1e-4 * SALT_LOAD,
        "extra gut chloride delivery {extra_gut_cl:.6} must match load {SALT_LOAD}"
    );

    for (label, pass) in [("control", &ctrl), ("load", &load)] {
        let na_net: f64 = pass.na_flows.iter().sum();
        let cl_net: f64 = pass.cl_flows.iter().sum();
        let na_err = (pass.final_na - pass.init_na) - na_net;
        let cl_err = (pass.final_cl - pass.init_cl) - cl_net;
        assert!(na_err.abs() < 1.0, "{label} Na ledger mismatch: {na_err:+.4e}");
        assert!(cl_err.abs() < 1.0, "{label} Cl ledger mismatch: {cl_err:+.4e}");
    }

    let extra_urine_na = -(load.na_flows[1] - ctrl.na_flows[1]);
    let extra_urine_cl = -(load.cl_flows[1] - ctrl.cl_flows[1]);
    assert!(
        extra_urine_na > 0.85 * extra_gut_na && extra_urine_cl > 0.85 * extra_gut_cl,
        "excess urinary clearance must clear bulk of delivered load: na={extra_urine_na:.4}/{extra_gut_na:.4}, cl={extra_urine_cl:.4}/{extra_gut_cl:.4}"
    );

    let excess_na = load.final_na - ctrl.final_na;
    let excess_cl = load.final_cl - ctrl.final_cl;
    assert!(
        excess_na < 0.10 * extra_gut_na && excess_cl < 0.10 * extra_gut_cl,
        "after 24 h, excess must be < 10% of delivered load: na={excess_na:.4}/{extra_gut_na:.4}, cl={excess_cl:.4}/{extra_gut_cl:.4}"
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
    let columns = every_column(body);
    let store = KeepsNothing;
    let port = BoundaryPort::new(WholeBody::anchored(anchor)).expect("anchored");
    let mut session = admit_at(body, packet, port, &core, &lens, anchor, &store)
        .expect("admitted")
        .session;
    enqueue(
        &mut session,
        sleep_event(NIGHT_START_S, Sleep::Nrem, b"night-sleep"),
    );
    enqueue(&mut session, sleep_event(DAY_S, Sleep::Awake, b"morning-wake"));

    let night_ns = anchor.nanoseconds() + NIGHT_START_S * SECOND;
    let end_ns = anchor.nanoseconds() + DAY_S * SECOND;
    let is_urine = |_: &str, local: &str| local == "urine";

    let mut urine_at_night_start: Option<f64> = None;
    while session.record().accepted().time().nanoseconds() < end_ns {
        session = accepted(session);
        let now_ns = session.record().accepted().time().nanoseconds();
        if urine_at_night_start.is_none() && now_ns >= night_ns {
            let head = session.conservation().head().expect("head");
            urine_at_night_start = Some(-exchange_at_ns(
                body,
                &head,
                &columns,
                night_ns,
                is_urine,
                Species::Water,
            ));
        }
    }
    let head = session.conservation().head().expect("head");
    let u_night = urine_at_night_start.expect("night boundary urine exchange");
    let u_end = -exchange_at_ns(body, &head, &columns, end_ns, is_urine, Species::Water);

    let day_flow = u_night / NIGHT_START_S as f64;
    let night_flow = (u_end - u_night) / (DAY_S - NIGHT_START_S) as f64;
    assert!(
        day_flow > 0.0 && night_flow > 0.0 && night_flow < day_flow,
        "night urine flow {night_flow:.6e} must be positive and fall below day urine flow {day_flow:.6e}"
    );
}

#[test]
fn a_salt_meal_delivers_sodium_and_chloride_into_the_gut_ledger() {
    let body = &whole_body().expect("whole body compiles");
    let core = ng_solver::Core::new(LONGEST_STEP);
    let lens = body_lens(body).expect("body lens");
    let anchor = anchor_moment();
    let columns = every_column(body);
    let end_ns = anchor.nanoseconds() + 12 * SECOND;
    let is_gut = |owner: &str, local: &str| owner == Boundary::CARD && local.starts_with("gut ");

    let run = |with_load: bool| -> (f64, f64) {
        let store = KeepsNothing;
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
            let meal = Meal::new(at(10))
                .with(finite::<Sodium>(SALT_LOAD))
                .with(finite::<Chloride>(SALT_LOAD));
            enqueue(
                &mut session,
                BoundaryEvent::new(
                    InputId::new(Digest::of_canonical(b"salt-meal-fast")),
                    at(2),
                    BoundaryInput::Meal(meal),
                ),
            );
        }
        while session.record().accepted().time().nanoseconds() < end_ns {
            session = accepted(session);
        }
        let head = session.conservation().head().expect("head");
        let final_ns = session.record().accepted().time().nanoseconds();
        (
            exchange_at_ns(body, &head, &columns, final_ns, is_gut, Species::Sodium),
            exchange_at_ns(body, &head, &columns, final_ns, is_gut, Species::Chloride),
        )
    };

    let (ctrl_na, ctrl_cl) = run(false);
    let (load_na, load_cl) = run(true);
    let extra_na = load_na - ctrl_na;
    let extra_cl = load_cl - ctrl_cl;
    assert!(
        (extra_na - SALT_LOAD).abs() <= 1e-4 * SALT_LOAD,
        "extra gut sodium delivery {extra_na:.6} must match load {SALT_LOAD}"
    );
    assert!(
        (extra_cl - SALT_LOAD).abs() <= 1e-4 * SALT_LOAD,
        "extra gut chloride delivery {extra_cl:.6} must match load {SALT_LOAD}"
    );
}
