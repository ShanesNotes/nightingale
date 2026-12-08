use ng_contract::*;
use ng_record::{HistoryStore, Running, Session};

const NEWTON_LIMIT: u32 = 32;
const SWEEP_LIMIT: u32 = 32;
const FIT_REACH: f64 = 0.25;
const NOISE: f64 = 1e-11;
const FLOOR: f64 = 0.1;
const HALVINGS: u32 = 12;
const MARCH_BEATS: u32 = 40;
/// Newton stops when no unknown moved by more than this share of its slot's natural size plus itself.
/// Neither `march` nor `initialize` reads a tolerance.
const NEWTON_STOP: f64 = 8.0 * f64::EPSILON;
const CONTRACTION: f64 = 0.5;

/// A model default reported with every result. A packet of far smaller amounts states its rows' natural sizes.
pub fn admission_tolerance() -> ErrorScales {
    let scale = |value| Measure::new(value).expect("a finite constant");
    ErrorScales::uniform(scale(1e-9), scale(1e-12)).expect("positive constants")
}

/// Newton updates in a row that hold a crossing at its interval's edge before a sweep moves it across: one, since the
/// next linearization would read a root its leg can no longer reach.
const CLAMPED: u32 = 1;
/// Passes a march takes over every leg after a sweep moves the topology, solving each leg's stages on the fits Newton
/// reached and moving no crossing: a leg split or merged off the old curves is no stage solution, and a stiff row's
/// Newton would chase it. Two, so the modes the wrap opens follow the legs a pass changed.
const RESEED_BEATS: u32 = 2;
const RELOCATIONS: u32 = 6;

/// Walks the ring's own legs from the packet's guess, in time order from the wrap: each leg's Newton on its own
/// block from the state its start leaves, its crossings relocated off its own curve, a pass per beat. A pulsatile orbit
/// is too far from a constant guess for Newton on the ring, and a walk needs nothing but the stages, so it reaches a
/// guess with the modes and crossings near their places. `admit` still judges all of it.
fn march(
    system: &InitializationSystem<'_>,
    workspace: &mut AdmissionWorkspace,
    beats: u32,
    relocating: bool,
) {
    let points = system.points();
    let mut held = Vec::new();
    let mut scratch = system.stage_scratch();
    for _ in 0..beats {
        for step in 1..=points {
            let point = step % points;
            let (mut at, mut moves) = (0, 0);
            while let Some(&leg) = workspace.legs_of(point).get(at) {
                if system.settle(workspace, leg).is_err() {
                    return;
                }
                system.seed(workspace, leg);
                if solve_leg(system, workspace, leg, &mut held, &mut scratch).is_none() {
                    return;
                }
                if !relocating {
                    at += 1;
                    continue;
                }
                match system.relocate(workspace, leg) {
                    Err(InitializationFailure::Unresolved { .. }) => (at, moves) = (at + 1, 0),
                    Err(_) => return,
                    Ok(Relocated::Settled) => (at, moves) = (at + 1, 0),
                    Ok(_) if moves < RELOCATIONS => moves += 1,
                    Ok(_) => (at, moves) = (at + 1, 0),
                }
            }
        }
    }
}

struct LegSolve {
    #[cfg(test)]
    updates: u32,
    #[cfg(test)]
    settled: bool,
}

/// Newton on one leg's block alone, holding the block it factored while its updates shrink by `CONTRACTION` or more:
/// a held block solves for the same rows, and building and factoring one costs many residuals. An update that grew is
/// not taken, and the block is built again where it stands. `None` where a law has no value or the block no pivot.
fn solve_leg(
    system: &InitializationSystem<'_>,
    workspace: &mut AdmissionWorkspace,
    leg: LegHandle,
    held: &mut Vec<f64>,
    scratch: &mut StageScratch,
) -> Option<LegSolve> {
    let stop = Measure::new(NEWTON_STOP).expect("a finite constant");
    let contraction = Measure::new(CONTRACTION).expect("a finite constant");
    let noise = Measure::new(NOISE).expect("a finite constant");
    let slots = workspace.leg_slots(leg);
    held.clear();
    let needed = NEWTON_LIMIT as usize * slots.len();
    if held.capacity() < needed {
        held.reserve(needed - held.capacity());
    }
    let mut factored: Option<Factors<'_>> = None;
    let mut taken = 0;
    scratch.reset_leg();
    while taken < NEWTON_LIMIT {
        let outcome = system.step_leg(
            workspace,
            leg,
            scratch,
            &mut factored,
            (&stop, &contraction, &noise),
        )?;
        match outcome {
            LegStageStep::SkipUpdate { drop_factor } => {
                if drop_factor {
                    factored = None;
                }
                continue;
            }
            LegStageStep::TakeUpdate { drop_factor, settled } => {
                if drop_factor {
                    factored = None;
                }
                taken += 1;
                held.extend_from_slice(&workspace.unknowns_mut()[slots.clone()]);
                system.apply_leg_scratch(workspace, leg, scratch);
                if settled {
                    return Some(LegSolve {
                        #[cfg(test)]
                        updates: taken,
                        #[cfg(test)]
                        settled: true,
                    });
                }
                if let Some(state) = state_at_limit(held, &workspace.unknowns_mut()[slots.clone()]) {
                    workspace.unknowns_mut()[slots.clone()].copy_from_slice(state);
                    return Some(LegSolve {
                        #[cfg(test)]
                        updates: taken,
                        #[cfg(test)]
                        settled: false,
                    });
                }
            }
        }
    }
    Some(LegSolve {
        #[cfg(test)]
        updates: taken,
        #[cfg(test)]
        settled: false,
    })
}

fn state_at_limit<'h>(held: &'h [f64], now: &[f64]) -> Option<&'h [f64]> {
    let size = now.len();
    let same = |state: &[f64]| {
        state
            .iter()
            .zip(now)
            .all(|(was, is)| was.to_bits() == is.to_bits())
    };
    let first = held.chunks(size).position(same)?;
    let period = held.len() / size - first;
    let last = first + (NEWTON_LIMIT as usize - first) % period;
    Some(&held[last * size..][..size])
}

struct Stepped {
    stood: bool,
    leaving: bool,
}

/// Takes as much of a Newton update as the laws allow. A fit moves by at most a quarter of its size and an amount keeps a
/// tenth of what it held, so a long update cannot throw a body past a place its laws have a value, and a trial that
/// has no value there, moves a crossing out of its interval or stands further from solved halves. The nearest trial
/// stands when none is nearer than the start.
fn step(
    system: &InitializationSystem<'_>,
    amounts: &[bool],
    workspace: &mut AdmissionWorkspace,
    residuals: &RingResiduals,
    correction: &Correction,
) -> (Stepped, Option<RingResiduals>) {
    let size = system.rows();
    let fits = workspace.fitted_slots().start;
    let start = workspace.clone();
    let update = correction.slots();
    let was_unknowns = workspace.unknowns_mut().to_vec();
    let mut share = (update[fits..].iter().zip(&was_unknowns[fits..]))
        .filter(|(change, _)| change.abs() > 0.0)
        .map(|(change, fit)| FIT_REACH * (1.0 + fit.abs()) / change.abs())
        .fold(1.0, |least, reach| if reach < least { reach } else { least });
    let was = system.merit_of(&start, residuals);
    let mut best: Option<(Merit, AdmissionWorkspace, RingResiduals, bool)> = None;
    for _ in 0..HALVINGS {
        let mut trial = start.clone();
        let clamped = system.apply(&mut trial, correction, share) != Applied::Inside;
        for (at, (unknown, was)) in trial.unknowns_mut().iter_mut().zip(&was_unknowns).enumerate() {
            if at < fits && amounts[at % size] && *unknown < FLOOR * was {
                *unknown = FLOOR * was;
            }
        }
        if let Ok(residuals) = system.evaluate_ring(&trial) {
            let now = system.merit_of(&start, &residuals);
            if now.is_better_than(was) {
                *workspace = trial;
                return (
                    Stepped {
                        stood: true,
                        leaving: clamped,
                    },
                    Some(residuals),
                );
            }
            if best
                .as_ref()
                .is_none_or(|(known, _, _, _)| now.is_better_than(*known))
            {
                best = Some((now, trial, residuals, clamped));
            }
        }
        share /= 2.0;
    }
    match best {
        Some((_, trial, residuals, clamped)) => {
            *workspace = trial;
            (
                Stepped {
                    stood: true,
                    leaving: clamped,
                },
                Some(residuals),
            )
        }
        None => (
            Stepped {
                stood: false,
                leaving: false,
            },
            None,
        ),
    }
}

/// The one admission solve. No core reaches it, so every core starts from one start state.
///
/// It judges nothing. It stops where it stands at a point outside a law's domain, on a singular update, when no
/// trial of an update has a value or when a sweep cannot settle a crossing, and `admit` is the one judge of a start.
fn initialize(system: &InitializationSystem<'_>, body: &CompiledBody) -> AdmissionWorkspace {
    let amounts: Vec<bool> = (body.rows().iter())
        .map(|row| matches!(row.kind(), RowKind::Amount { .. }))
        .collect();
    let mut workspace = system.workspace();
    if system.cycles() {
        march(system, &mut workspace, MARCH_BEATS, true);
    }
    for _ in 0..SWEEP_LIMIT {
        let mut last = f64::INFINITY;
        let mut last_fresh = f64::INFINITY;
        let mut held_back = 0;
        let mut factored: Option<RingFactors<'_>> = None;
        let mut cached: Option<RingResiduals> = None;
        let mut fresh_steps = 0;
        while fresh_steps < NEWTON_LIMIT {
            let residuals = match cached.take() {
                Some(residuals) => residuals,
                None => match system.evaluate_ring(&workspace) {
                    Ok(residuals) => residuals,
                    Err(_) => return workspace,
                },
            };
            let reused = factored.is_some();
            let correction = match &factored {
                Some(factors) => factors.solve(&residuals),
                None => {
                    let Ok(jacobian) = system.linearize(&workspace) else {
                        return workspace;
                    };
                    let Ok(factors) = system.factor_ring(&workspace, &jacobian) else {
                        return workspace;
                    };
                    let correction = factors.solve(&residuals);
                    factored = Some(factors);
                    fresh_steps += 1;
                    correction
                }
            };
            let unknowns = workspace.unknowns_mut().to_vec();
            let moved = (correction.slots().iter().zip(&unknowns).enumerate())
                .map(|(slot, (change, unknown))| {
                    change.abs() / (system.size(&workspace, slot) + unknown.abs())
                })
                .fold(correction.time_share(&workspace), |most, share| {
                    if share > most { share } else { most }
                });
            // A move under kept factors is the residual through a slope the state has left, so it estimates no
            // distance to the root: one that did not contract is not taken, and one small enough to stop on shows no
            // root. Either is made again on fresh factors.
            if reused
                && (!(last.is_finite() && moved <= CONTRACTION * last)
                    || moved <= NEWTON_STOP
                    || (moved >= 0.5 * last && moved <= NOISE))
            {
                factored = None;
                cached = Some(residuals);
                continue;
            }
            let (stepped, next_residuals) = step(system, &amounts, &mut workspace, &residuals, &correction);
            if !stepped.stood {
                // The old slope alone can throw a kept move past every place the laws have a value.
                if reused {
                    factored = None;
                    cached = Some(residuals);
                    continue;
                }
                return workspace;
            }
            cached = next_residuals;
            held_back = if stepped.leaving { held_back + 1 } else { 0 };
            if held_back >= CLAMPED
                || moved <= NEWTON_STOP
                || (!reused && moved >= 0.5 * last_fresh && moved <= NOISE)
            {
                break;
            }
            last = moved;
            if !reused {
                last_fresh = moved;
            }
        }
        match system.sweep(&mut workspace) {
            Ok(true) => march(system, &mut workspace, RESEED_BEATS, false),
            Ok(false) if held_back > 0 => march(system, &mut workspace, RESEED_BEATS, false),
            _ => break,
        }
    }
    workspace
}

pub struct Admitted<'m> {
    pub session: Session<'m, Running>,
    pub provenance: InitializationProvenance,
}

/// Binds a fixture packet, solves its start state once and admits a session. `admit_fixture` returns the guess
/// instead, and that is what a must-fail initializer is. Only a synthetic fixture enters, and `initialize` is
/// private, so no other packet reaches this crate's solve.
pub fn admit_solved<'m>(
    body: &'m CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
    core: &'m dyn CoupledSolver,
    lens: &ObservationLens,
    store: &'m dyn HistoryStore,
) -> Result<Admitted<'m>, InitializationFailure> {
    admit_at(body, packet, boundary, core, lens, SimTime::from_ns(0), store)
}

pub fn admit_at<'m>(
    body: &'m CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
    core: &'m dyn CoupledSolver,
    lens: &ObservationLens,
    origin: SimTime,
    store: &'m dyn HistoryStore,
) -> Result<Admitted<'m>, InitializationFailure> {
    let start = solved_start(body, packet, boundary, core, lens, origin)?;
    let provenance = start.provenance().clone();
    let session = admit_start(body, core, start, crate::arena_seed(), store)?;
    Ok(Admitted { session, provenance })
}

#[derive(Clone)]
pub(crate) struct AdmissionSolve {
    workspace: AdmissionWorkspace,
    origin: SimTime,
    fence: SimTime,
    anchored: fn(SimTime) -> Vec<BoundaryEvent>,
}
impl AdmissionSolve {
    pub(crate) fn fence(&self) -> SimTime {
        self.fence
    }
}

/// The admission solve alone, on a port with only the inputs `anchored` states at the anchor. No core reaches it, and
/// the admission system's identity leaves the port out, so a port with no other input before the fence starts from
/// this solve as from its own.
pub(crate) fn solve_admission(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    lens: &ObservationLens,
    origin: SimTime,
    anchored: fn(SimTime) -> Vec<BoundaryEvent>,
) -> Result<AdmissionSolve, InitializationFailure> {
    let (system, workspace) =
        solve_fixture(body, packet, BoundaryPort::new(anchored(origin))?, lens, origin)?;
    let fence = system.fence();
    Ok(AdmissionSolve {
        workspace,
        origin,
        fence,
        anchored,
    })
}

pub(crate) fn admit_from<'m>(
    body: &'m CompiledBody,
    solved: &AdmissionSolve,
    packet: ParameterPacket<SyntheticFixture>,
    events: Vec<BoundaryEvent>,
    core: &'m dyn CoupledSolver,
    lens: &ObservationLens,
    store: &'m dyn HistoryStore,
) -> Result<Session<'m, Running>, InitializationFailure> {
    let AdmissionSolve {
        workspace,
        origin,
        fence,
        anchored,
    } = solved;
    if let Some(early) = events.iter().find(|event| event.at() < *fence) {
        let (id, fence) = (early.id(), *fence);
        return Err(AdmissionError::EventBeforeFence { id, fence }.into());
    }
    let inputs = anchored(*origin).into_iter().chain(events).collect();
    let system = system(body, packet, BoundaryPort::new(inputs)?, lens, *origin)?;
    let start = started(system, workspace.clone(), core, *origin)?;
    admit_start(body, core, start, crate::arena_seed(), store)
}

fn system<'m>(
    body: &'m CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
    lens: &ObservationLens,
    origin: SimTime,
) -> Result<InitializationSystem<'m>, InitializationFailure> {
    let parameters = body.bind(packet)?;
    let request = InitializationRequest::at(origin).reading(lens);
    Ok(body.initialization(parameters, boundary, request)?)
}

fn started(
    system: InitializationSystem<'_>,
    solved: AdmissionWorkspace,
    core: &dyn CoupledSolver,
    origin: SimTime,
) -> Result<InitialRevision, InitializationFailure> {
    let start = MethodHistory::new(core.resolution().policy(), origin, Vec::new());
    system.admit(solved, start)
}

pub(crate) fn solved_start(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
    core: &dyn CoupledSolver,
    lens: &ObservationLens,
    origin: SimTime,
) -> Result<InitialRevision, InitializationFailure> {
    let (system, solved) = solve_fixture(body, packet, boundary, lens, origin)?;
    started(system, solved, core, origin)
}

/// A fixture packet's admission system and its solve, before `admit` judges the solve.
pub fn solve_fixture<'m>(
    body: &'m CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    boundary: BoundaryPort,
    lens: &ObservationLens,
    origin: SimTime,
) -> Result<(InitializationSystem<'m>, AdmissionWorkspace), InitializationFailure> {
    let system = system(body, packet, boundary, lens, origin)?;
    let solved = initialize(&system, body);
    Ok((system, solved))
}

pub(crate) fn admit_start<'m>(
    body: &'m CompiledBody,
    core: &'m dyn CoupledSolver,
    start: InitialRevision,
    seed: Seed,
    store: &'m dyn HistoryStore,
) -> Result<Session<'m, Running>, InitializationFailure> {
    let identity = RunIdentity::new(body.model_hash(), start.packet_hash(), seed, core.resolution());
    Ok(Session::admit(body, core, start, identity, store)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::{NonZeroU32, NonZeroU64};

    #[test]
    fn march_settles_a_cancellation_row_against_its_natural_size() {
        fn measure<U>(value: f64) -> Measure<U> {
            Measure::new(value).expect("finite")
        }
        let origin = Position::new(measure(0.0), measure(0.0), measure(0.0));
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", origin);
        let schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        let base_key = ParameterKey::new("fixture.base");
        let target_key = ParameterKey::new("fixture.target");
        let body = assemble(schema, |mut body| {
            let (mut laws, _) = body.cardiovascular()?.parts();
            let base = laws.parameter::<Dimensionless>(base_key, Admissible::positive());
            let target = laws.parameter::<Dimensionless>(target_key, Admissible::positive());
            let delta = laws.algebraic::<Dimensionless>("delta", Admissible::finite());
            let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
            let residual = laws.kernel(|mut k| {
                let x = k.algebraic(&delta);
                let b = k.parameter(&base);
                let t = k.parameter(&target);
                let sum = k.add(b, x);
                let sq = k.scale(sum, sum);
                let diff = k.subtract(sq, t);
                k.finish(diff, laws.every_mode(), beat)
            });
            laws.residual(&delta, residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let period = NonZeroU64::new(1_000_000_000).expect("non-zero");
        let cycle = Cycle::new(period, NonZeroU32::new(4).expect("non-zero")).expect("cycle");
        let mut packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
        packet.within(admission_tolerance());
        packet
            .synthetic(
                base_key,
                Binding::Body,
                measure::<Dimensionless>(1.0),
                "synthetic",
            )
            .expect("once");
        packet
            .synthetic(
                target_key,
                Binding::Body,
                measure::<Dimensionless>(1.0 + 1001.0 * f64::EPSILON),
                "synthetic",
            )
            .expect("once");
        let row = body.rows()[0].kind();
        packet
            .start(row, measure::<Dimensionless>(0.0), "synthetic")
            .expect("once");
        let lens = body.lens(Vec::new(), period).expect("lens");
        let port = BoundaryPort::new(Vec::new()).expect("port");
        let system = system(&body, packet, port, &lens, SimTime::from_ns(0)).expect("system");
        let mut workspace = system.workspace();
        let leg = workspace.legs_of(1)[0];
        system.seed(&mut workspace, leg);
        let outcome = solve_leg(
            &system,
            &mut workspace,
            leg,
            &mut Vec::new(),
            &mut system.stage_scratch(),
        )
        .expect("solved");
        assert!(
            outcome.settled && outcome.updates <= 4,
            "expected cancellation row to settle within 4 updates against its natural size, got settled={} updates={}",
            outcome.settled,
            outcome.updates
        );
    }

    #[test]
    fn march_does_not_overflow_stop_scale_at_large_values() {
        fn measure<U>(value: f64) -> Measure<U> {
            Measure::new(value).expect("finite")
        }
        let origin = Position::new(measure(0.0), measure(0.0), measure(0.0));
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", origin);
        let schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        let scale_key = ParameterKey::new("fixture.scale");
        let target_key = ParameterKey::new("fixture.target");
        let body = assemble(schema, |mut body| {
            let (mut laws, _) = body.cardiovascular()?.parts();
            let scale = laws.parameter::<Dimensionless>(scale_key, Admissible::positive());
            let target = laws.parameter::<Dimensionless>(target_key, Admissible::positive());
            let unknown = laws.algebraic::<Dimensionless>("large", Admissible::finite());
            let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
            let residual = laws.kernel(|mut k| {
                let x = k.algebraic(&unknown);
                let s = k.parameter(&scale);
                let t = k.parameter(&target);
                let sx = k.scale(s, x);
                let sq = k.scale(sx, sx);
                let diff = k.subtract(sq, t);
                k.finish(diff, laws.every_mode(), beat)
            });
            laws.residual(&unknown, residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let period = NonZeroU64::new(1_000_000_000).expect("non-zero");
        let cycle = Cycle::new(period, NonZeroU32::new(4).expect("non-zero")).expect("cycle");
        let mut packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
        packet.within(admission_tolerance());
        packet
            .synthetic(
                scale_key,
                Binding::Body,
                measure::<Dimensionless>(1e-308),
                "synthetic",
            )
            .expect("once");
        packet
            .synthetic(
                target_key,
                Binding::Body,
                measure::<Dimensionless>(0.25),
                "synthetic",
            )
            .expect("once");
        let row = body.rows()[0].kind();
        packet
            .start(row, measure::<Dimensionless>(1e308), "synthetic")
            .expect("once");
        packet
            .row_scale(row, measure::<Dimensionless>(1e308))
            .expect("once");
        let lens = body.lens(Vec::new(), period).expect("lens");
        let port = BoundaryPort::new(Vec::new()).expect("port");
        let system = system(&body, packet, port, &lens, SimTime::from_ns(0)).expect("system");
        let mut workspace = system.workspace();
        let leg = workspace.legs_of(1)[0];
        system.seed(&mut workspace, leg);
        let outcome = solve_leg(
            &system,
            &mut workspace,
            leg,
            &mut Vec::new(),
            &mut system.stage_scratch(),
        )
        .expect("solved");
        let residuals = system.stage_residuals(&workspace, leg).expect("residuals");
        let worst = residuals
            .iter()
            .map(|r| r.abs())
            .fold(0.0, |a, b| if b > a { b } else { a });
        assert!(
            outcome.settled && outcome.updates > 1 && worst < 1e-12,
            "expected large-scale row to converge past one update without stop overflow, got settled={} updates={} worst={worst:e}",
            outcome.settled,
            outcome.updates
        );
    }

    #[test]
    fn a_leg_solved_twice_on_one_held_buffer_reads_only_its_own_states() {
        fn measure<U>(value: f64) -> Measure<U> {
            Measure::new(value).expect("finite")
        }
        let origin = Position::new(measure(0.0), measure(0.0), measure(0.0));
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", origin);
        let schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        let base_key = ParameterKey::new("fixture.base");
        let target_key = ParameterKey::new("fixture.target");
        let body = assemble(schema, |mut body| {
            let (mut laws, _) = body.cardiovascular()?.parts();
            let base = laws.parameter::<Dimensionless>(base_key, Admissible::positive());
            let target = laws.parameter::<Dimensionless>(target_key, Admissible::positive());
            let delta = laws.algebraic::<Dimensionless>("delta", Admissible::finite());
            let beat = RateClass::new(RateBand::Beat, 100_000_000)?;
            let residual = laws.kernel(|mut k| {
                let x = k.algebraic(&delta);
                let b = k.parameter(&base);
                let t = k.parameter(&target);
                let sum = k.add(b, x);
                let sq = k.scale(sum, sum);
                let diff = k.subtract(sq, t);
                k.finish(diff, laws.every_mode(), beat)
            });
            laws.residual(&delta, residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let period = NonZeroU64::new(1_000_000_000).expect("non-zero");
        let cycle = Cycle::new(period, NonZeroU32::new(4).expect("non-zero")).expect("cycle");
        let mut packet = ParameterPacket::<SyntheticFixture>::periodic(cycle);
        packet.within(admission_tolerance());
        for (key, value) in [(base_key, 1.0), (target_key, 2.25)] {
            packet
                .synthetic(key, Binding::Body, measure::<Dimensionless>(value), "synthetic")
                .expect("once");
        }
        let row = body.rows()[0].kind();
        packet
            .start(row, measure::<Dimensionless>(0.0), "synthetic")
            .expect("once");
        let lens = body.lens(Vec::new(), period).expect("lens");
        let port = BoundaryPort::new(Vec::new()).expect("port");
        let system = system(&body, packet, port, &lens, SimTime::from_ns(0)).expect("system");
        let mut workspace = system.workspace();
        let leg = workspace.legs_of(1)[0];
        let (mut held, mut scratch) = (Vec::new(), system.stage_scratch());
        let mut solve = |workspace: &mut AdmissionWorkspace| {
            system.seed(workspace, leg);
            let outcome = solve_leg(&system, workspace, leg, &mut held, &mut scratch).expect("solved");
            let bits: Vec<u64> = workspace
                .unknowns_mut()
                .iter()
                .map(|value| value.to_bits())
                .collect();
            (outcome.updates, outcome.settled, bits)
        };
        let first = solve(&mut workspace);
        let second = solve(&mut workspace);
        assert!(first.0 > 1, "the leg takes more than one update");
        assert_eq!(first, second, "the second solve read the first solve's states");
    }
}
