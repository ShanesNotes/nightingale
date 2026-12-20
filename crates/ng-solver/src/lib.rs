use core::num::NonZeroU64;
use ng_contract::{
    AcceptedStateView, ArithmeticProfile, CoupledProblem, CoupledSolver, DeclaredResolution, Digest,
    EngineFaultKind, ErrorScales, EvaluationScratch, Factors, Increment, Measure, MethodHistory,
    NumericalRefusal, Ratio, SolveWorkspace, SparseView, StageEvaluation, StageJacobian, StageScheme,
    StageSet, StageTime, StepProposal, StepTicket, TrialFailure, eliminate,
};

const ABSOLUTE: f64 = 0.1;
const RELATIVE: f64 = 1e-3;
const FLOOR_NS: u64 = 100_000;
const FLOOR: NonZeroU64 = NonZeroU64::MIN.saturating_add(FLOOR_NS - 1);
/// A refusal halves the committed span and a retry below the floor is a fault, so a span committed this far above
/// the floor keeps two refusals before it.
const SHORTEST_NS: u64 = 4 * FLOOR_NS;
const RETRY_BUDGET: u32 = 12;
const NANOSECONDS_PER_SECOND: f64 = 1e9;
/// Short of the estimate the record refuses above, so a span that grows into a faster phase is seldom refused.
const TARGET: f64 = 0.7;
const GROWTH: f64 = 2.0;
const SHRINK: f64 = 0.25;
const NEWTON_LIMIT: usize = 8;
const REBUILDS: usize = 2;
/// Newton stops once its next correction is a tenth of the last step's estimate, so what it leaves stays a
/// tenth of the step's own error. A step at its cap has an estimate far below the scales, and a stop at the
/// scales there would swamp the method's own error.
const NEWTON_SHARE: f64 = 0.1;
const NEWTON_LOOSEST: f64 = 0.05;
const NEWTON_TIGHTEST: f64 = 1e-6;
const NEWTON_FRESH: f64 = 1e-4;
/// The coarse stage carries no weight, so its Newton stop only has to keep the estimate honest.
const COARSE_SHARE: f64 = 0.2;
/// The record refuses a stage defect above one.
const DEFECT_LIMIT: f64 = 0.5;
/// A Jacobian within this share of a stage's shift converges as well as its own: an odd ticket's halves
/// differ by a nanosecond.
const SHIFT_MATCH: f64 = 1e-2;
const KRYLOV_LIMIT: usize = 6;
/// The coarse stage's stop is a share of its own estimate, so a correction this close to the exact one serves it.
const KRYLOV_REDUCTION: f64 = 1e-2;

fn scale(value: f64, size: f64) -> f64 {
    ABSOLUTE * size + RELATIVE * value.abs()
}

/// The accepted step's first half rides along because, with the segment's ends, it puts the next guess on
/// three points.
struct Carried {
    span_ns: u64,
    estimate: f64,
    midpoint: Vec<f64>,
}
impl Carried {
    fn read_parts(history: &MethodHistory) -> Option<(u64, f64, &[u64])> {
        let (&[span_ns, estimate], midpoint) = history.counters().split_first_chunk()?;
        Some((span_ns, f64::from_bits(estimate), midpoint))
    }
    fn counters(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(2 + self.midpoint.len());
        out.push(self.span_ns);
        out.push(self.estimate.to_bits());
        out.extend(self.midpoint.iter().map(|value| value.to_bits()));
        out
    }
}

pub struct Core {
    longest_step_ns: u64,
    scheme: StageScheme,
}
impl Core {
    /// A core of `StageScheme::backward_euler_halved` whose committed span never exceeds `longest_step_ns`.
    pub fn new(longest_step_ns: u64) -> Self {
        Self {
            longest_step_ns,
            scheme: StageScheme::backward_euler_halved(),
        }
    }
    /// The same core on `StageScheme::backward_euler_doubled`: the identity and course `new` had before record
    /// 0009, so a run it wrote resumes and replays.
    pub fn doubled(longest_step_ns: u64) -> Self {
        Self {
            longest_step_ns,
            scheme: StageScheme::backward_euler_doubled(),
        }
    }
    fn bounded(&self, span_ns: u64) -> u64 {
        let longest = self.longest_step_ns;
        span_ns.clamp(SHORTEST_NS.min(longest), longest)
    }
    fn next_span(&self, ticket: &StepTicket, committed_ns: u64, estimate: f64) -> u64 {
        let length = ticket.length_ns();
        let basis = if ticket.after_breakpoint() || ticket.attempt() > 0 {
            length
        } else {
            committed_ns.max(length)
        } as f64;
        let aimed = if estimate > 0.0 {
            length as f64 * (TARGET / estimate).sqrt()
        } else {
            f64::INFINITY
        };
        let chosen = aimed.clamp(SHRINK * basis, GROWTH * basis);
        self.bounded(chosen as u64)
    }
}

impl CoupledSolver for Core {
    fn resolution(&self) -> DeclaredResolution {
        let Self {
            longest_step_ns,
            scheme,
        } = self;
        let mut policy = b"ng-solver core 1".to_vec();
        policy.extend_from_slice(&longest_step_ns.to_be_bytes());
        let scale = |value| Measure::new(value).expect("a finite constant");
        let scales = ErrorScales::uniform(scale(ABSOLUTE), scale(RELATIVE)).expect("positive constants");
        DeclaredResolution::new(
            Digest::of_canonical(&policy),
            FLOOR,
            RETRY_BUDGET,
            ArithmeticProfile::contract_v1(),
            *scheme,
            scales,
        )
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        let span_ns = Carried::read_parts(accepted.method_history()).map(|(span_ns, _, _)| span_ns);
        self.bounded(span_ns.unwrap_or(self.longest_step_ns))
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        let history = problem.accepted().method_history();
        let carried = Carried::read_parts(history).filter(|_| !ticket.after_breakpoint());
        let tolerance = carried.map_or(NEWTON_FRESH, |(_, estimate, _)| {
            (NEWTON_SHARE * estimate).clamp(NEWTON_TIGHTEST, NEWTON_LOOSEST)
        });
        let midpoint = carried.map_or(&[][..], |(_, _, midpoint)| midpoint);
        let stages = Stages::new(problem, ticket, tolerance);
        let solved = stages.solve(problem.stage_set(ticket), midpoint)?;
        let committed_ns = self.next_step(problem.accepted());
        let carried = Carried {
            span_ns: self.next_span(ticket, committed_ns, solved.estimate),
            estimate: solved.estimate,
            midpoint: solved.midpoint,
        };
        let started_at = if ticket.after_breakpoint() {
            ticket.interval().start()
        } else {
            history.started_at()
        };
        let history = MethodHistory::new(history.schema(), started_at, carried.counters());
        Ok(problem.propose(ticket, solved.increment, &solved.end, history))
    }
}

struct Linear<'b> {
    per_second: f64,
    jacobian: StageJacobian<'b>,
    factors: Option<Factors<'b>>,
}
impl Linear<'_> {
    fn solve_into(&self, residuals: &[f64], out: &mut Vec<f64>) -> bool {
        if let Some(factors) = &self.factors {
            if out.len() == residuals.len() {
                out.copy_from_slice(residuals);
            } else {
                out.clear();
                out.extend_from_slice(residuals);
            }
            factors.solve(out);
            if out.iter().fold(true, |ok, change| ok & change.is_finite()) {
                return true;
            }
        }
        if let Some(solved) = dense(self.jacobian.view(), residuals) {
            *out = solved;
            return true;
        }
        false
    }

    fn fits(&self, per_second: f64) -> bool {
        (self.per_second - per_second).abs() <= SHIFT_MATCH * per_second
    }
}

fn dense(jacobian: SparseView<'_>, residuals: &[f64]) -> Option<Vec<f64>> {
    let size = residuals.len();
    let mut matrix = vec![vec![0.0; size + 1]; size];
    for (row, cells) in matrix.iter_mut().enumerate() {
        for entry in jacobian.row_offsets()[row]..jacobian.row_offsets()[row + 1] {
            cells[jacobian.columns()[entry].index()] += jacobian.values()[entry];
        }
        cells[size] = residuals[row];
    }
    eliminate(matrix).ok()
}

fn in_domain(failure: &TrialFailure) -> bool {
    let domain = |reason: NumericalRefusal| matches!(reason, NumericalRefusal::TrialDomain { .. });
    match failure {
        TrialFailure::Refused(refused) => domain(refused.reason()),
        TrialFailure::EngineFault(fault) => {
            fault.kind() == EngineFaultKind::NoAdmissibleStep && fault.last_refusal().is_some_and(domain)
        }
    }
}

#[derive(Clone, Copy)]
enum PointValues<'a> {
    Floats(&'a [f64]),
    Bits(&'a [u64]),
}

struct Trend<'p> {
    earlier: Option<(f64, Vec<f64>)>,
    midpoint: Option<(f64, &'p [u64])>,
}
impl<'p> Trend<'p> {
    fn of(problem: &CoupledProblem<'p>, ticket: &StepTicket, midpoint: &'p [u64]) -> Self {
        let segment = problem.accepted().last_segment();
        let Some(interval) = segment.interval().filter(|_| !ticket.after_breakpoint()) else {
            return Self {
                earlier: None,
                midpoint: None,
            };
        };
        let length = interval.length_ns();
        let row_count = problem.body().rows().len();
        let starts = segment.start_values();
        let earlier = (starts.len() == row_count).then(|| {
            let values: Vec<f64> = starts.iter().map(|held| f64::from_bits(held.bits()[0])).collect();
            (-(length as f64), values)
        });
        let midpoint = (midpoint.len() == row_count && length >= 2)
            .then_some((-((length - length / 2) as f64), midpoint));
        Self { earlier, midpoint }
    }
    fn reach_into(&self, known: &[(f64, &[f64])], count: usize, at: f64, out: &mut [f64]) {
        let mut stored = [(0.0, PointValues::Floats(&[])); 2];
        let mut stored_len = 0;
        if let Some((time, values)) = &self.earlier {
            stored[stored_len] = (*time, PointValues::Floats(values));
            stored_len += 1;
        }
        if let Some((time, bits)) = self.midpoint {
            stored[stored_len] = (time, PointValues::Bits(bits));
            stored_len += 1;
        }
        let skip = stored_len.saturating_sub(count);
        let mut points = [(0.0, PointValues::Floats(&[])); 4];
        let mut n = 0;
        for &point in &stored[skip..stored_len] {
            points[n] = point;
            n += 1;
        }
        for &(time, values) in known {
            points[n] = (time, PointValues::Floats(values));
            n += 1;
        }
        let mut weights = [0.0; 4];
        for (k, weight_out) in weights[..n].iter_mut().enumerate() {
            let time = points[k].0;
            let mut weight = 1.0;
            for (j, &(other, _)) in points[..n].iter().enumerate() {
                if j != k {
                    weight = weight * (at - other) / (time - other);
                }
            }
            *weight_out = weight;
        }
        out.fill(0.0);
        for (&weight, &(_, source)) in weights[..n].iter().zip(&points[..n]) {
            match source {
                PointValues::Floats(values) => {
                    for (value, &point) in out.iter_mut().zip(values) {
                        *value += weight * point;
                    }
                }
                PointValues::Bits(bits) => {
                    for (value, &word) in out.iter_mut().zip(bits) {
                        *value += weight * f64::from_bits(word);
                    }
                }
            }
        }
    }
}

/// A stage the increment reads takes at least one update from its guess, so every linear row it publishes holds to
/// rounding and a store its rates fill closes on the row that sums it.
struct Leg<'f> {
    from: &'f [f64],
    offset_ns: u64,
    span_ns: u64,
    tolerance: f64,
    weighted: bool,
}
impl<'f> Leg<'f> {
    fn weighted(from: &'f [f64], offset_ns: u64, span_ns: u64, tolerance: f64) -> Self {
        Self {
            from,
            offset_ns,
            span_ns,
            tolerance,
            weighted: true,
        }
    }
    fn coarse(from: &'f [f64], length_ns: u64, tolerance: f64) -> Self {
        Self {
            weighted: false,
            ..Self::weighted(from, length_ns, length_ns, tolerance)
        }
    }
}

struct Solved {
    increment: Increment,
    end: SolveWorkspace,
    estimate: f64,
    midpoint: Vec<f64>,
}

struct KrylovScratch {
    weights: Vec<f64>,
    unweighted: Vec<f64>,
    next: Vec<f64>,
    lift: Vec<f64>,
    basis: Vec<f64>,
    lifted: Vec<f64>,
    columns: Vec<f64>,
    rotations: [(f64, f64); KRYLOV_LIMIT],
    projected: [f64; KRYLOV_LIMIT + 1],
    along: [f64; KRYLOV_LIMIT],
}
impl KrylovScratch {
    fn new(rows: usize) -> Self {
        Self {
            weights: vec![0.0; rows],
            unweighted: vec![0.0; rows],
            next: vec![0.0; rows],
            lift: vec![0.0; rows],
            basis: vec![0.0; (KRYLOV_LIMIT + 1) * rows],
            lifted: vec![0.0; KRYLOV_LIMIT * rows],
            columns: vec![0.0; KRYLOV_LIMIT * (KRYLOV_LIMIT + 1)],
            rotations: [(0.0, 0.0); KRYLOV_LIMIT],
            projected: [0.0; KRYLOV_LIMIT + 1],
            along: [0.0; KRYLOV_LIMIT],
        }
    }
}

struct Scratch {
    guess: Vec<f64>,
    before: Vec<f64>,
    correction: Vec<f64>,
    sizes: Vec<f64>,
    eval: EvaluationScratch,
    krylov: Option<KrylovScratch>,
}
impl Scratch {
    fn new(problem: &CoupledProblem<'_>, rows: usize) -> Self {
        Self {
            guess: vec![0.0; rows],
            before: vec![0.0; rows],
            correction: vec![0.0; rows],
            sizes: (0..rows).map(|at| problem.row_size(at)).collect(),
            eval: problem.evaluation_scratch(),
            krylov: None,
        }
    }
}

struct Stages<'a, 'p> {
    problem: &'a CoupledProblem<'p>,
    ticket: &'a StepTicket,
    differential_end: usize,
    tolerance: f64,
}
impl<'a, 'p> Stages<'a, 'p> {
    fn new(problem: &'a CoupledProblem<'p>, ticket: &'a StepTicket, tolerance: f64) -> Self {
        Self {
            problem,
            ticket,
            differential_end: problem.differential_rows(),
            tolerance,
        }
    }

    fn solve(&self, set: StageSet, midpoint: &'p [u64]) -> Result<Solved, TrialFailure> {
        let (problem, ticket) = (self.problem, self.ticket);
        let length = ticket.length_ns();
        let mut workspace = problem.workspace();
        let start = workspace.unknowns_mut().to_vec();
        if start.len() != problem.body().rows().len() {
            return Err(ticket.mismatch().into());
        }
        let trend = Trend::of(problem, ticket, midpoint);
        let mut scratch = Scratch::new(problem, start.len());
        let mut quadrature = problem.quadrature(ticket);
        let mut linear = None;
        let midpoint = match set {
            StageSet::Whole => {
                trend.reach_into(&[(0.0, &start)], 2, length as f64, &mut scratch.guess);
                let leg = Leg::weighted(&start, length, length, self.tolerance);
                let stage = self.settle(&mut workspace, leg, &mut linear, &mut scratch)?;
                quadrature.add_owned(stage, Ratio::ONE)?;
                Vec::new()
            }
            StageSet::Doubled | StageSet::Halved => {
                let (half, rest) = (length / 2, length - length / 2);
                trend.reach_into(&[(0.0, &start)], 2, half as f64, &mut scratch.guess);
                let early = self.settle(
                    &mut workspace,
                    Leg::weighted(&start, half, half, self.tolerance),
                    &mut linear,
                    &mut scratch,
                )?;
                let reached = workspace.unknowns_mut().to_vec();
                trend.reach_into(
                    &[(0.0, &start), (half as f64, &reached)],
                    1,
                    length as f64,
                    &mut scratch.guess,
                );
                let leg = Leg::weighted(&reached, length, rest, self.tolerance);
                let late = self.settle(&mut workspace, leg, &mut linear, &mut scratch)?;
                if set == StageSet::Doubled {
                    let fine = workspace.unknowns_mut().to_vec();
                    let coarse =
                        self.coarse(&mut workspace, &start, &reached, &fine, &mut linear, &mut scratch)?;
                    quadrature.add_owned(coarse, Ratio::ZERO)?;
                }
                quadrature.add_owned(early, ticket.fraction(half))?;
                quadrature.add_owned(late, ticket.fraction(rest))?;
                reached
            }
            StageSet::ForwardEuler | StageSet::Heun => return Err(ticket.mismatch().into()),
        };
        let increment = quadrature.finish()?;
        let estimate = problem.estimate(ticket, &increment)?;
        Ok(Solved {
            increment,
            end: workspace,
            estimate,
            midpoint,
        })
    }

    fn coarse(
        &self,
        workspace: &mut SolveWorkspace,
        start: &[f64],
        reached: &[f64],
        fine: &[f64],
        linear: &mut Option<Linear<'p>>,
        scratch: &mut Scratch,
    ) -> Result<StageEvaluation, TrialFailure> {
        let mut apart = 0.0;
        for ((((guess_out, &fine_val), &half), &from), &row_size) in scratch
            .guess
            .iter_mut()
            .zip(fine)
            .zip(reached)
            .zip(start)
            .zip(&scratch.sizes)
        {
            let guess = from + 2.0 * (fine_val - half);
            *guess_out = guess;
            let normalized = (fine_val - guess).abs() / scale(fine_val, row_size);
            if normalized > apart {
                apart = normalized;
            }
        }
        let tolerance = COARSE_SHARE * apart;
        let tolerance = if tolerance > self.tolerance {
            tolerance
        } else {
            self.tolerance
        };
        let leg = Leg::coarse(start, self.ticket.length_ns(), tolerance);
        let stage = self.settle(workspace, leg, linear, scratch)?;
        workspace.unknowns_mut().copy_from_slice(fine);
        Ok(stage)
    }

    /// The record's stage defect, each row judged at its own value: the record judges a row that closes a store
    /// at that store, which a core cannot name.
    fn defect(&self, residuals: &[f64], unknowns: &[f64], sizes: &[f64]) -> f64 {
        const SKIP_MARGIN: f64 = 1.0 - 1e-12;
        let seconds = self.ticket.length_ns() as f64 / NANOSECONDS_PER_SECOND;
        let mut worst = 0.0;
        let mut limit = 0.0;
        let split = self.differential_end;
        for ((&residual, &unknown), &row_size) in residuals[..split]
            .iter()
            .zip(&unknowns[..split])
            .zip(&sizes[..split])
        {
            let mag = seconds * residual.abs();
            let s = scale(unknown, row_size);
            let bound = limit * s;
            if mag < bound && bound < f64::INFINITY {
                continue;
            }
            let normalized = mag / s;
            if normalized > worst {
                worst = normalized;
                limit = worst * SKIP_MARGIN;
            }
        }
        for ((&residual, &unknown), &row_size) in residuals[split..]
            .iter()
            .zip(&unknowns[split..])
            .zip(&sizes[split..])
        {
            let mag = residual.abs();
            let s = scale(unknown, row_size);
            let bound = limit * s;
            if mag < bound && bound < f64::INFINITY {
                continue;
            }
            let normalized = mag / s;
            if normalized > worst {
                worst = normalized;
                limit = worst * SKIP_MARGIN;
            }
        }
        worst
    }

    fn norm(&self, correction: &[f64], unknowns: &[f64], sizes: &[f64]) -> f64 {
        const SKIP_MARGIN: f64 = 1.0 - 1e-12;
        let mut worst = 0.0;
        let mut limit = 0.0;
        for ((&change, &value), &row_size) in correction.iter().zip(unknowns).zip(sizes) {
            let mag = change.abs();
            let s = scale(value, row_size);
            let bound = limit * s;
            if mag < bound && bound < f64::INFINITY {
                continue;
            }
            let normalized = mag / s;
            if normalized > worst {
                worst = normalized;
                limit = worst * SKIP_MARGIN;
            }
        }
        worst
    }

    fn hold_latches(&self, workspace: &mut SolveWorkspace, from: &[f64]) {
        for row in self.problem.body().latched_rows() {
            workspace.unknowns_mut()[row.index()] = from[row.index()];
            workspace.derivative_mut()[row.index()] = 0.0;
        }
    }
    fn evaluate_with(
        &self,
        workspace: &mut SolveWorkspace,
        unknowns: &[f64],
        from: &[f64],
        per_second: f64,
        time: StageTime<'_>,
    ) -> Result<StageEvaluation, TrialFailure> {
        workspace.unknowns_mut().copy_from_slice(unknowns);
        for ((tangent, &now), &then) in workspace.derivative_mut().iter_mut().zip(unknowns).zip(from) {
            *tangent = (now - then) * per_second;
        }
        self.hold_latches(workspace, from);
        self.problem.evaluate(&workspace.point(time))
    }

    #[cfg(test)]
    fn linearized(
        &self,
        workspace: &SolveWorkspace,
        time: StageTime<'_>,
        span_ns: u64,
    ) -> Result<Linear<'p>, TrialFailure> {
        let mut linear = None;
        let mut eval = self.problem.evaluation_scratch();
        self.linearized_into(workspace, time, span_ns, &mut linear, &mut eval)?;
        Ok(linear.expect("built above"))
    }

    fn linearized_into(
        &self,
        workspace: &SolveWorkspace,
        time: StageTime<'_>,
        span_ns: u64,
        linear: &mut Option<Linear<'p>>,
        eval_scratch: &mut EvaluationScratch,
    ) -> Result<(), TrialFailure> {
        let shift = self.ticket.shift(span_ns)?;
        let point = workspace.point(time);
        let per_second = NANOSECONDS_PER_SECOND / span_ns as f64;
        if let Some(held) = linear {
            held.factors = None;
            self.problem
                .relinearize_stage_in(&point, shift, &mut held.jacobian, eval_scratch)?;
            held.per_second = per_second;
            held.factors = held.jacobian.factor().ok();
        } else {
            let jacobian = self.problem.linearize_stage_in(&point, shift, eval_scratch)?;
            let factors = jacobian.factor().ok();
            *linear = Some(Linear {
                per_second,
                jacobian,
                factors,
            });
        }
        Ok(())
    }

    /// The correction at a shift the factored Jacobian was not built at, by GMRES with that factorization as the
    /// right preconditioner, on residuals weighted as the record's defect weighs them. The two matrices differ only
    /// on each differential row's own unknown, so the preconditioned spectrum sits near one and near the shifts'
    /// ratio, and a few iterations reach the stop.
    fn krylov(
        &self,
        held: &Linear<'_>,
        per_second: f64,
        residuals: &[f64],
        unknowns: &[f64],
        scratch: &mut Scratch,
    ) -> bool {
        let rows = residuals.len();
        let ks = scratch.krylov.get_or_insert_with(|| KrylovScratch::new(rows));
        let seconds = self.ticket.length_ns() as f64 / NANOSECONDS_PER_SECOND;
        for (at, ((weight_out, &unknown), &row_size)) in ks
            .weights
            .iter_mut()
            .zip(unknowns)
            .zip(&scratch.sizes)
            .enumerate()
        {
            let weight = 1.0 / scale(unknown, row_size);
            *weight_out = if at < self.differential_end {
                seconds * weight
            } else {
                weight
            };
        }
        let dot = |a: &[f64], b: &[f64]| -> f64 { a.iter().zip(b).map(|(x, y)| x * y).sum() };
        let b0 = &mut ks.basis[..rows];
        for ((slot, &value), &weight) in b0.iter_mut().zip(residuals).zip(&ks.weights) {
            *slot = value * weight;
        }
        let beta = dot(b0, b0).sqrt();
        if beta == 0.0 {
            scratch.correction.fill(0.0);
            return true;
        }
        for slot in b0.iter_mut() {
            *slot /= beta;
        }
        let view = held.jacobian.view();
        let (offsets, cols, vals) = (view.row_offsets(), view.columns(), view.values());
        let shift = per_second - held.per_second;
        let stride = KRYLOV_LIMIT + 1;
        ks.projected[0] = beta;
        let mut col_count = 0_usize;
        for iter in 0..KRYLOV_LIMIT {
            let basis_len = iter + 1;
            let latest = &ks.basis[iter * rows..basis_len * rows];
            for ((slot, &value), &weight) in ks.unweighted.iter_mut().zip(latest).zip(&ks.weights) {
                *slot = value / weight;
            }
            if !held.solve_into(&ks.unweighted, &mut ks.lift) {
                return false;
            }
            for (row, slot) in ks.next.iter_mut().enumerate() {
                let entries = offsets[row]..offsets[row + 1];
                let mut sum = 0.0;
                for (&value, &col) in vals[entries.clone()].iter().zip(&cols[entries]) {
                    sum += value * ks.lift[col.index()];
                }
                if row < self.differential_end {
                    sum += shift * ks.lift[row];
                }
                *slot = sum * ks.weights[row];
            }
            let col_slice = &mut ks.columns[iter * stride..][..basis_len + 1];
            for (dir, slot) in col_slice[..basis_len].iter_mut().enumerate() {
                let direction = &ks.basis[dir * rows..(dir + 1) * rows];
                let along = dot(&ks.next, direction);
                for (value, part) in ks.next.iter_mut().zip(direction) {
                    *value -= along * part;
                }
                *slot = along;
            }
            let length = dot(&ks.next, &ks.next).sqrt();
            col_slice[basis_len] = length;
            for (at, &(cosine, sine)) in ks.rotations[..iter].iter().enumerate() {
                let (a, b) = (col_slice[at], col_slice[at + 1]);
                col_slice[at] = cosine * a + sine * b;
                col_slice[at + 1] = cosine * b - sine * a;
            }
            let (a, b) = (col_slice[iter], col_slice[iter + 1]);
            let radius = (a * a + b * b).sqrt();
            let (cosine, sine) = if radius == 0.0 {
                (1.0, 0.0)
            } else {
                (a / radius, b / radius)
            };
            col_slice[iter] = radius;
            ks.rotations[iter] = (cosine, sine);
            let reached = ks.projected[iter];
            ks.projected[iter] = cosine * reached;
            ks.projected[iter + 1] = -sine * reached;
            ks.lifted[iter * rows..(iter + 1) * rows].copy_from_slice(&ks.lift);
            col_count = basis_len;
            if ks.projected[iter + 1].abs() <= KRYLOV_REDUCTION * beta || length == 0.0 {
                break;
            }
            for (slot, &value) in ks.basis[basis_len * rows..(basis_len + 1) * rows]
                .iter_mut()
                .zip(&ks.next)
            {
                *slot = value / length;
            }
        }
        for at in (0..col_count).rev() {
            let mut sum = ks.projected[at];
            for later in at + 1..col_count {
                sum -= ks.columns[later * stride + at] * ks.along[later];
            }
            ks.along[at] = sum / ks.columns[at * stride + at];
        }
        scratch.correction.fill(0.0);
        for (&share, part_slice) in ks.along[..col_count].iter().zip(ks.lifted.chunks_exact(rows)) {
            for (value, &part) in scratch.correction.iter_mut().zip(part_slice) {
                *value += share * part;
            }
        }
        scratch.correction.iter().all(|value| value.is_finite())
    }

    fn update(
        &self,
        workspace: &mut SolveWorkspace,
        from: &[f64],
        per_second: f64,
        time: StageTime<'_>,
        scratch: &mut Scratch,
        evaluation: &mut StageEvaluation,
    ) -> Result<(), TrialFailure> {
        scratch.before.copy_from_slice(workspace.unknowns_mut());
        let mut share = 1.0;
        loop {
            if share == 1.0 {
                for ((unknown, &was), &change) in workspace
                    .unknowns_mut()
                    .iter_mut()
                    .zip(&scratch.before)
                    .zip(&scratch.correction)
                {
                    *unknown = was - change;
                }
                for (((tangent, &was), &change), &then) in workspace
                    .derivative_mut()
                    .iter_mut()
                    .zip(&scratch.before)
                    .zip(&scratch.correction)
                    .zip(from)
                {
                    *tangent = ((was - change) - then) * per_second;
                }
            } else {
                for ((unknown, &was), &change) in workspace
                    .unknowns_mut()
                    .iter_mut()
                    .zip(&scratch.before)
                    .zip(&scratch.correction)
                {
                    *unknown = was - share * change;
                }
                for (((tangent, &was), &change), &then) in workspace
                    .derivative_mut()
                    .iter_mut()
                    .zip(&scratch.before)
                    .zip(&scratch.correction)
                    .zip(from)
                {
                    *tangent = ((was - share * change) - then) * per_second;
                }
            }
            self.hold_latches(workspace, from);
            match self
                .problem
                .reevaluate_in(&workspace.point(time), evaluation, &mut scratch.eval)
            {
                Err(failure) if share > 0.2 && in_domain(&failure) => share *= 0.5,
                outcome => return outcome,
            }
        }
    }

    fn settle(
        &self,
        workspace: &mut SolveWorkspace,
        leg: Leg<'_>,
        linear: &mut Option<Linear<'p>>,
        scratch: &mut Scratch,
    ) -> Result<StageEvaluation, TrialFailure> {
        let Leg {
            from,
            offset_ns,
            span_ns,
            tolerance,
            weighted,
        } = leg;
        let time = self.ticket.at(offset_ns)?;
        let per_second = NANOSECONDS_PER_SECOND / span_ns as f64;
        let mut evaluation = match self.evaluate_with(workspace, &scratch.guess, from, per_second, time) {
            Err(failure) if in_domain(&failure) && scratch.guess.as_slice() != from => {
                self.evaluate_with(workspace, from, from, per_second, time)?
            }
            outcome => outcome?,
        };
        let (mut updates, mut rebuilds, mut last) = (0, 0, f64::INFINITY);
        let mut built_here = false;
        loop {
            let residuals = evaluation.residuals();
            if residuals.iter().all(|residual| *residual == 0.0) {
                return Ok(evaluation);
            }
            if linear.is_none() {
                self.linearized_into(workspace, time, span_ns, linear, &mut scratch.eval)?;
                (rebuilds, built_here) = (rebuilds + 1, true);
            }
            let held = linear.as_ref().expect("built above");
            let refused = || self.ticket.refuse(NumericalRefusal::IterationLimit);
            let solved = if held.fits(per_second) {
                held.solve_into(residuals, &mut scratch.correction)
            } else if held.factors.is_some() {
                self.krylov(held, per_second, residuals, workspace.unknowns_mut(), scratch)
            } else {
                false
            };
            let rebuild = !built_here && rebuilds < REBUILDS;
            if !solved {
                if rebuild {
                    self.linearized_into(workspace, time, span_ns, linear, &mut scratch.eval)?;
                    (rebuilds, built_here) = (rebuilds + 1, true);
                    continue;
                }
                return Err(refused());
            }
            let size = self.norm(&scratch.correction, workspace.unknowns_mut(), &scratch.sizes);
            let stalled = size >= 0.5 * last;
            if rebuild && stalled {
                self.linearized_into(workspace, time, span_ns, linear, &mut scratch.eval)?;
                (rebuilds, built_here) = (rebuilds + 1, true);
                continue;
            }
            let updated = updates > 0 || !weighted;
            if updated
                && size <= tolerance
                && self.defect(residuals, workspace.unknowns_mut(), &scratch.sizes) <= DEFECT_LIMIT
            {
                return Ok(evaluation);
            }
            if updates == NEWTON_LIMIT || size >= last {
                return Err(refused());
            }
            (updates, last, built_here) = (updates + 1, size, false);
            self.update(workspace, from, per_second, time, scratch, &mut evaluation)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ng_contract::{
        Admissible, AnatomyBuilder, Attempt, Binding, BoundaryPort, CompiledBody, Dimensionless, ImageParts,
        InitializationRequest, ParameterKey, ParameterPacket, Position, Rate, RateBand, RateClass,
        RunIdentity, Schema, Seed, SimTime, SyntheticFixture, TissueSite, assemble,
    };

    const SECOND: u64 = 1_000_000_000;
    const SPAN: u64 = SECOND / 10;

    fn chain() -> (CompiledBody, ParameterPacket<SyntheticFixture>) {
        let zero = || Measure::new(0.0).expect("finite");
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("synthetic body", Position::new(zero(), zero(), zero()));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let keys = ["synthetic.slow", "synthetic.middle", "synthetic.fast"].map(ParameterKey::new);
        let body = assemble(schema, |mut body| {
            let (mut laws, _) = body.nervous()?.parts();
            let class = RateClass::new(RateBand::Minutes, SECOND)?;
            let held = ["first", "second", "third"]
                .map(|name| laws.state::<Dimensionless>(name, Admissible::finite()));
            let speeds = keys.map(|key| laws.parameter::<Rate<Dimensionless>>(key, Admissible::positive()));
            for (at, (state, speed)) in held.iter().zip(&speeds).enumerate() {
                let rate = laws.kernel(|mut k| {
                    let target = match held.get(at + 1) {
                        Some(next) => k.state(next),
                        None => k.zero(),
                    };
                    let (current, speed) = (k.state(state), k.parameter(speed));
                    let value = k.relax(target, current, speed);
                    k.finish(value, laws.every_mode(), class)
                });
                laws.memory_rate(state, rate);
            }
            let sum = laws.algebraic::<Dimensionless>("sum", Admissible::finite());
            let residual = laws.kernel(|mut k| {
                let (total, first, second) = (k.algebraic(&sum), k.state(&held[0]), k.state(&held[1]));
                let both = k.add(first, second);
                let value = k.subtract(total, both);
                k.finish(value, laws.every_mode(), class)
            });
            laws.residual(&sum, residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let mut packet = ParameterPacket::new();
        for (key, speed) in keys.into_iter().zip([1.0, 10.0, 100.0]) {
            let speed = Measure::<Rate<Dimensionless>>::new(speed).expect("finite");
            packet
                .synthetic(key, Binding::Body, speed, "synthetic")
                .expect("once");
        }
        packet.start_rest(&body, |_| 0.0, "synthetic").expect("every row");
        (body, packet)
    }

    fn directions(scratch: &Scratch) -> usize {
        let krylov = scratch.krylov.as_ref().expect("a solve made it");
        (krylov.rotations.iter())
            .take_while(|&&rotation| rotation != (0.0, 0.0))
            .count()
    }

    fn reuse(problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<(), TrialFailure> {
        let stages = Stages::new(problem, ticket, NEWTON_FRESH);
        let span = ticket.length_ns();
        let held = stages.linearized(&problem.workspace(), ticket.at(span)?, span)?;
        let solve = |scratch: &mut Scratch, shift: f64, residuals: [f64; 4], unknowns: [f64; 4]| {
            let per_second = shift * held.per_second;
            assert!(stages.krylov(&held, per_second, &residuals, &unknowns, scratch));
            scratch
                .correction
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>()
        };
        let mut reused = Scratch::new(problem, 4);
        solve(
            &mut reused,
            10.0,
            [0.3, -0.7, 0.2, 0.05],
            [3.0, -50.0, 700.0, 2.0],
        );
        let many = directions(&reused);
        let (shift, unknowns) = (1.1, [0.5, 9.0, -20.0, 4000.0]);
        let again = solve(&mut reused, shift, [-0.4, 0.1, 0.9, -0.6], unknowns);
        let mut fresh = Scratch::new(problem, 4);
        assert_eq!(again, solve(&mut fresh, shift, [-0.4, 0.1, 0.9, -0.6], unknowns));
        let few = directions(&fresh);
        assert!(many > few && few > 1, "{many} and {few} directions");
        assert!(again.iter().any(|&bits| f64::from_bits(bits) != 0.0));
        let below = solve(&mut reused, shift, [1e-200; 4], unknowns);
        assert_eq!(
            below,
            solve(&mut Scratch::new(problem, 4), shift, [1e-200; 4], unknowns)
        );
        Ok(())
    }

    fn flat_near_its_root(gain: f64) -> (CompiledBody, ParameterPacket<SyntheticFixture>) {
        let zero = || Measure::new(0.0).expect("finite");
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("synthetic body", Position::new(zero(), zero(), zero()));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let keys = ["synthetic.root", "synthetic.gain"].map(ParameterKey::new);
        let body = assemble(schema, |mut body| {
            let (mut laws, _) = body.nervous()?.parts();
            let class = RateClass::new(RateBand::Minutes, SECOND)?;
            let row = laws.algebraic::<Dimensionless>("flat", Admissible::finite());
            let [root, gain] = keys.map(|key| laws.parameter::<Dimensionless>(key, Admissible::positive()));
            let residual = laws.kernel(|mut k| {
                let (x, root, gain) = (k.algebraic(&row), k.parameter(&root), k.parameter(&gain));
                let off = k.subtract(x, root);
                let square = k.scale(off, off);
                let cube = k.scale(square, off);
                let steep = k.scale(cube, gain);
                let value = k.add(steep, off);
                k.finish(value, laws.every_mode(), class)
            });
            laws.residual(&row, residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let mut packet = ParameterPacket::new();
        for (key, value) in keys.into_iter().zip([1.0, gain]) {
            let value = Measure::<Dimensionless>::new(value).expect("finite");
            packet
                .synthetic(key, Binding::Body, value, "synthetic")
                .expect("once");
        }
        packet.start_rest(&body, |_| 1.0, "synthetic").expect("every row");
        (body, packet)
    }

    fn stage(
        problem: &CoupledProblem<'_>,
        ticket: &StepTicket,
        guess: f64,
    ) -> Result<(f64, f64), TrialFailure> {
        let stages = Stages::new(problem, ticket, NEWTON_FRESH);
        let mut workspace = problem.workspace();
        let from = workspace.unknowns_mut().to_vec();
        let mut scratch = Scratch::new(problem, 1);
        scratch.guess[0] = guess;
        let length = ticket.length_ns();
        let leg = Leg::weighted(&from, length, length, NEWTON_FRESH);
        let reached = stages.settle(&mut workspace, leg, &mut None, &mut scratch)?;
        let value = workspace.unknowns_mut()[0];
        Ok((value, reached.residuals()[0].abs() / scale(value, 1.0)))
    }

    fn refused(outcome: &Result<(f64, f64), TrialFailure>) -> bool {
        matches!(outcome, Err(TrialFailure::Refused(refusal))
            if refusal.reason() == NumericalRefusal::IterationLimit)
    }

    fn attempted(
        (body, packet): (CompiledBody, ParameterPacket<SyntheticFixture>),
        base: Digest,
        probe: impl Fn(&CoupledProblem<'_>, &StepTicket) -> Result<(), TrialFailure>,
    ) {
        let core = Core::new(SPAN);
        let resolution = core.resolution();
        let port = BoundaryPort::new(Vec::new()).expect("a port");
        let request = InitializationRequest::at(SimTime::from_ns(0));
        let system = body
            .initialization(body.bind(packet).expect("bound"), port, request)
            .expect("a system");
        let start = MethodHistory::new(resolution.policy(), SimTime::from_ns(0), Vec::new());
        let guess = system.workspace();
        let revision = system.admit(guess, start).expect("admitted");
        let seed = Seed::new([1, 2, 3, 4]);
        let identity = RunIdentity::new(body.model_hash(), revision.packet_hash(), seed, resolution);
        let parts = revision.into_parts();
        let ImageParts {
            time,
            state,
            continuation,
            dense,
            pending,
            ..
        } = &parts;
        let accepted = AcceptedStateView::new(*time, state, continuation, dense);
        let problem = CoupledProblem::new(&body, parts.parameters(), &identity, accepted, base);
        pending
            .attempt(&problem, Attempt::First { span_ns: SPAN }, |ticket| {
                probe(&problem, ticket)?;
                Ok((core.solve(&problem, ticket)?.verify(&problem)?, ()))
            })
            .expect("verified");
    }

    #[test]
    fn a_reused_krylov_scratch_gives_the_bits_a_fresh_one_gives() {
        attempted(chain(), Digest::of_canonical(b"krylov reuse"), reuse);
    }

    #[test]
    fn a_stage_stalled_on_a_reused_linearization_rebuilds_it_before_any_return() {
        for gain in [5e11, 2e11] {
            attempted(
                flat_near_its_root(gain),
                Digest::of_canonical(b"stalled on a reused linearization"),
                |problem, ticket| {
                    let outcome = stage(problem, ticket, 1.0 + 1e-4);
                    assert!(refused(&outcome), "gain {gain}: reached and defect {outcome:?}");
                    Ok(())
                },
            );
        }
    }

    #[test]
    fn relinearize_stage_in_replaces_body_across_different_problem_sizes() {
        let core = Core::new(SPAN);
        let admit = |body: &CompiledBody, packet: ParameterPacket<SyntheticFixture>| {
            let resolution = core.resolution();
            let port = BoundaryPort::new(Vec::new()).expect("a port");
            let request = InitializationRequest::at(SimTime::from_ns(0));
            let system = body
                .initialization(body.bind(packet).expect("bound"), port, request)
                .expect("a system");
            let start = MethodHistory::new(resolution.policy(), SimTime::from_ns(0), Vec::new());
            let guess = system.workspace();
            let revision = system.admit(guess, start).expect("admitted");
            let seed = Seed::new([1, 2, 3, 4]);
            let identity = RunIdentity::new(body.model_hash(), revision.packet_hash(), seed, resolution);
            (identity, revision.into_parts())
        };
        let (chain_body, chain_packet) = chain();
        let (flat_body, flat_packet) = flat_near_its_root(1.0);
        let (chain_id, chain_parts) = admit(&chain_body, chain_packet);
        let (flat_id, flat_parts) = admit(&flat_body, flat_packet);
        let chain_view = AcceptedStateView::new(
            chain_parts.time,
            &chain_parts.state,
            &chain_parts.continuation,
            &chain_parts.dense,
        );
        let flat_view = AcceptedStateView::new(
            flat_parts.time,
            &flat_parts.state,
            &flat_parts.continuation,
            &flat_parts.dense,
        );
        let chain_problem = CoupledProblem::new(
            &chain_body,
            chain_parts.parameters(),
            &chain_id,
            chain_view,
            Digest::of_canonical(b"relinearize cross-problem"),
        );
        let flat_problem = CoupledProblem::new(
            &flat_body,
            flat_parts.parameters(),
            &flat_id,
            flat_view,
            Digest::of_canonical(b"relinearize single-row"),
        );
        chain_parts
            .pending
            .attempt(&chain_problem, Attempt::First { span_ns: SPAN }, |chain_ticket| {
                let mut chain_scratch = chain_problem.evaluation_scratch();
                let mut stage_jac = chain_problem.linearize_stage_in(
                    &chain_problem
                        .workspace()
                        .point(chain_ticket.at(chain_ticket.length_ns())?),
                    chain_ticket.shift(chain_ticket.length_ns())?,
                    &mut chain_scratch,
                )?;
                flat_parts
                    .pending
                    .attempt(&flat_problem, Attempt::First { span_ns: SPAN }, |flat_ticket| {
                        let ws = flat_problem.workspace();
                        let point = ws.point(flat_ticket.at(flat_ticket.length_ns())?);
                        let shift = flat_ticket.shift(flat_ticket.length_ns())?;
                        let expected = flat_problem.linearize_stage(&point, shift)?;
                        let expected_bits = expected
                            .view()
                            .values()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>();
                        let mut flat_scratch = flat_problem.evaluation_scratch();
                        flat_problem.relinearize_stage_in(
                            &point,
                            shift,
                            &mut stage_jac,
                            &mut flat_scratch,
                        )?;
                        assert_eq!(stage_jac.view().row_offsets(), expected.view().row_offsets());
                        assert_eq!(stage_jac.view().columns(), expected.view().columns());
                        let got_bits = stage_jac
                            .view()
                            .values()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>();
                        assert_eq!(got_bits, expected_bits);
                        Ok((core.solve(&flat_problem, flat_ticket)?.verify(&flat_problem)?, ()))
                    })
                    .expect("flat verified");
                Ok((
                    core.solve(&chain_problem, chain_ticket)?.verify(&chain_problem)?,
                    (),
                ))
            })
            .expect("chain verified");
    }

    #[test]
    fn relinearize_stage_in_preserves_prior_jacobian_on_error() {
        attempted(
            flat_near_its_root(1.0),
            Digest::of_canonical(b"relinearize error preserves prior"),
            |problem, ticket| {
                let mut ws = problem.workspace();
                let shift = ticket.shift(ticket.length_ns())?;
                let mut scratch = problem.evaluation_scratch();
                let mut stage_jac = problem.linearize_stage_in(
                    &ws.point(ticket.at(ticket.length_ns())?),
                    shift,
                    &mut scratch,
                )?;
                let before = stage_jac
                    .view()
                    .values()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>();
                ws.unknowns_mut()[0] = f64::MAX;
                let err = problem.relinearize_stage_in(
                    &ws.point(ticket.at(ticket.length_ns())?),
                    shift,
                    &mut stage_jac,
                    &mut scratch,
                );
                assert!(err.is_err());
                let after = stage_jac
                    .view()
                    .values()
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>();
                assert_eq!(after, before);
                Ok(())
            },
        );
    }

    #[test]
    fn a_stage_over_its_defect_limit_is_never_accepted() {
        attempted(
            flat_near_its_root(3e12),
            Digest::of_canonical(b"stalled on a fresh linearization"),
            |problem, ticket| {
                let outcome = stage(problem, ticket, 1.0 + 5e-5);
                assert!(refused(&outcome), "reached and defect {outcome:?}");
                Ok(())
            },
        );
    }
}
