use crate::body::{RowKind, UnknownId};
use crate::boundary::DriveFrame;
use crate::chance::{Chance, Trigger, period_ns};
use crate::evaluate::{Inputs, PublishedEval, StageValues, Undefined, all_finite};
use crate::head::HeadDigest;
use crate::identity::{Canonical, Seal};
use crate::quadrature::{StageEvaluation, VerifiedStep};
use crate::{
    AcceptedStateView, BoundParameters, Candidate, CompiledBody, Digest, EngineFault, EngineFaultKind,
    Factors, InputId, Interval, ModelHash, NumericalRefusal, Ratio, Refused, RhythmId, RowId, RunIdentity,
    SimTime, TrialFailure, ValidityExcursion,
};
use core::num::NonZeroU64;

const NANOSECONDS_PER_SECOND: f64 = 1e9;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProblemSeal {
    model: ModelHash,
    parameters: Digest,
    image: Digest,
    identity: Digest,
    base: Digest,
}

pub(crate) type Firing = (
    Vec<crate::Fired>,
    Vec<RhythmId>,
    Vec<crate::Fired<crate::LatchedValue>>,
);

/// What a solver core sees of one attempt. The record builds one per attempt from its own fields, attested to
/// that head. Building one on other values is allowed and reaches nothing, because `StepProposal::verify`
/// re-evaluates any unattested stage on the record's.
pub struct CoupledProblem<'r> {
    pub(crate) body: &'r CompiledBody,
    pub(crate) parameters: &'r BoundParameters,
    pub(crate) identity: &'r RunIdentity,
    pub(crate) accepted: AcceptedStateView<'r>,
    pub(crate) base: Digest,
    pub(crate) chance: Chance,
    pub(crate) coordinates: Vec<f64>,
    pub(crate) first_memory: usize,
    pub(crate) first_algebraic: usize,
    pub(crate) clean_fixed: bool,
    pub(crate) provenance: Option<ProblemSeal>,
}
impl<'r> CoupledProblem<'r> {
    pub fn new(
        body: &'r CompiledBody,
        parameters: &'r BoundParameters,
        identity: &'r RunIdentity,
        accepted: AcceptedStateView<'r>,
        base: Digest,
    ) -> Self {
        let coordinates = accepted.state().coordinates();
        let rows = body.rows();
        let first_memory = rows.partition_point(|row| matches!(row.kind(), RowKind::Amount { .. }));
        let first_algebraic = first_memory
            + rows[first_memory..].partition_point(|row| matches!(row.kind(), RowKind::Memory(_)));
        let chance = Chance::at(body, identity.seed(), accepted.state());
        let clean_fixed = body.tape.clean_fixed(&parameters.values, chance.draws());
        Self {
            body,
            parameters,
            identity,
            accepted,
            base,
            chance,
            coordinates,
            first_memory,
            first_algebraic,
            clean_fixed,
            provenance: None,
        }
    }
    pub(crate) fn for_head(
        body: &'r CompiledBody,
        parameters: &'r BoundParameters,
        identity: &'r RunIdentity,
        accepted: AcceptedStateView<'r>,
        base: Digest,
        head: HeadDigest,
    ) -> Self {
        let mut problem = Self::new(body, parameters, identity, accepted, base);
        problem.provenance = Some(ProblemSeal {
            model: body.model_hash(),
            parameters: head.parameters,
            image: head.image,
            identity: identity.digest(),
            base,
        });
        problem
    }
    pub fn accepted(&self) -> AcceptedStateView<'r> {
        self.accepted
    }
    /// The row at a workspace slot, so a core can name where a stage failed.
    pub fn row(&self, slot: usize) -> Option<RowId> {
        self.body.rows().get(slot).map(|row| row.id())
    }
    pub fn body(&self) -> &'r CompiledBody {
        self.body
    }
    /// Count of differential (amount and continuous memory) rows preceding the algebraic suffix.
    #[inline]
    pub fn differential_rows(&self) -> usize {
        self.first_algebraic
    }
    /// The natural size of the row at a workspace slot, for a Newton stop that reads each row in its own unit.
    #[inline]
    pub fn row_size(&self, slot: usize) -> f64 {
        self.parameters.sizes[slot]
    }
    /// Numerical scratch seeded from the accepted state: each amount rounded once, the tangent at zero.
    pub fn workspace(&self) -> SolveWorkspace {
        SolveWorkspace::seeded(self.body, self.coordinates.clone())
    }
    /// Reusable stage evaluation and linearization buffers.
    pub fn evaluation_scratch(&self) -> EvaluationScratch {
        EvaluationScratch {
            stage: StageValues::with_capacity(self.body.columns().len(), self.body.rows().len()),
            jac_values: Vec::with_capacity(self.body.sparsity().unknowns().len()),
            jac_quad_slopes: Vec::new(),
        }
    }
    pub(crate) fn layout(&self) -> Digest {
        self.body.model_hash().digest()
    }
    fn check(&self, point: &StagePoint<'_, '_>) -> Result<(), TrialFailure> {
        let ticket = point.time.ticket;
        let rows = self.body.rows().len();
        if point.layout != self.layout() || point.unknowns.len() != rows || point.derivative.len() != rows {
            return Err(ticket.mismatch().into());
        }
        if all_finite(point.unknowns) && all_finite(point.derivative) {
            return Ok(());
        }
        let bad = |values: &[f64]| values.iter().position(|value| !value.is_finite());
        let at = bad(point.unknowns)
            .or_else(|| bad(point.derivative))
            .expect("all_finite returned false");
        Err(ticket.refuse(NumericalRefusal::TrialDomain {
            source: self.body.row_source(self.body.rows()[at].id()),
        }))
    }
    fn undefined(&self, ticket: &StepTicket, undefined: Undefined) -> TrialFailure {
        ticket.refuse(NumericalRefusal::TrialDomain {
            source: self.body.undefined_source(undefined),
        })
    }
    fn evaluate_raw_into(
        &self,
        point: &StagePoint<'_, '_>,
        out: &mut StageValues,
    ) -> Result<(), TrialFailure> {
        self.check(point)?;
        let ticket = point.time.ticket;
        let factors = self.factors(point);
        let modes = &self.accepted.state().modes;
        let clean = self.clean_fixed && self.body.tape.clean_factors(&factors, point.unknowns.len());
        let inputs = Inputs {
            parameters: &self.parameters.values,
            frame: &ticket.frame,
            unknowns: point.unknowns,
            modes,
            draws: self.chance.draws(),
            factors: &factors,
        };
        self.body
            .evaluate_stage_into(&inputs, point.derivative, clean, out)
            .map_err(|undefined| self.undefined(ticket, undefined))
    }
    pub(crate) fn evaluate_raw(&self, point: &StagePoint<'_, '_>) -> Result<RawEvaluation, TrialFailure> {
        let mut stage = StageValues {
            columns: Vec::new(),
            rows: Vec::new(),
            residuals: Vec::new(),
        };
        self.evaluate_raw_into(point, &mut stage)?;
        Ok(RawEvaluation {
            columns: stage.columns,
            rows: stage.rows,
            residuals: stage.residuals,
        })
    }
    /// `F(t, y, y')` on every row with the bound values, in the head's modes. A drive and a draw read the
    /// head's, never the stage's instant; a forcing reads the stage's instant, which the witness carries.
    pub fn evaluate(&self, point: &StagePoint<'_, '_>) -> Result<StageEvaluation, TrialFailure> {
        let RawEvaluation {
            columns,
            rows,
            residuals,
        } = self.evaluate_raw(point)?;
        Ok(StageEvaluation {
            layout: point.layout,
            ticket: point.time.ticket.digest,
            offset_ns: point.time.offset_ns,
            provenance: self.provenance,
            unknowns: point.unknowns.to_vec(),
            derivative: point.derivative.to_vec(),
            columns,
            rows,
            residuals,
        })
    }
    /// Evaluates `point` into an existing `StageEvaluation`, reusing its point buffers. On error `evaluation`
    /// stays unchanged.
    pub fn reevaluate(
        &self,
        point: &StagePoint<'_, '_>,
        evaluation: &mut StageEvaluation,
    ) -> Result<(), TrialFailure> {
        let RawEvaluation {
            columns,
            rows,
            residuals,
        } = self.evaluate_raw(point)?;
        evaluation.layout = point.layout;
        evaluation.ticket = point.time.ticket.digest;
        evaluation.offset_ns = point.time.offset_ns;
        evaluation.provenance = self.provenance;
        evaluation.unknowns.clear();
        evaluation.unknowns.extend_from_slice(point.unknowns);
        evaluation.derivative.clear();
        evaluation.derivative.extend_from_slice(point.derivative);
        evaluation.columns = columns;
        evaluation.rows = rows;
        evaluation.residuals = residuals;
        Ok(())
    }
    /// Evaluates `point` into an existing `StageEvaluation`, swapping stage buffers with `scratch` to avoid
    /// reallocating stage vectors across repeated Newton updates (forcing evaluation may still allocate when
    /// forcings are active). On error `evaluation` stays unchanged.
    pub fn reevaluate_in(
        &self,
        point: &StagePoint<'_, '_>,
        evaluation: &mut StageEvaluation,
        scratch: &mut EvaluationScratch,
    ) -> Result<(), TrialFailure> {
        self.evaluate_raw_into(point, &mut scratch.stage)?;
        evaluation.layout = point.layout;
        evaluation.ticket = point.time.ticket.digest;
        evaluation.offset_ns = point.time.offset_ns;
        evaluation.provenance = self.provenance;
        evaluation.unknowns.clear();
        evaluation.unknowns.extend_from_slice(point.unknowns);
        evaluation.derivative.clear();
        evaluation.derivative.extend_from_slice(point.derivative);
        core::mem::swap(&mut evaluation.columns, &mut scratch.stage.columns);
        core::mem::swap(&mut evaluation.rows, &mut scratch.stage.rows);
        core::mem::swap(&mut evaluation.residuals, &mut scratch.stage.residuals);
        Ok(())
    }
    pub(crate) fn evaluate_published(
        &self,
        ticket: &StepTicket,
        unknowns: &[f64],
    ) -> Result<PublishedEval, TrialFailure> {
        if unknowns.len() != self.body.rows().len() {
            return Err(ticket.mismatch().into());
        }
        if !all_finite(unknowns) {
            let at = unknowns
                .iter()
                .position(|value| !value.is_finite())
                .expect("all_finite returned false");
            return Err(ticket.refuse(NumericalRefusal::TrialDomain {
                source: self.body.row_source(self.body.rows()[at].id()),
            }));
        }
        let factors = self.end_factors(ticket);
        let clean = self.clean_fixed && self.body.tape.clean_factors(&factors, unknowns.len());
        let inputs = Inputs {
            parameters: &self.parameters.values,
            frame: &ticket.frame,
            unknowns,
            modes: &self.accepted.state().modes,
            draws: self.chance.draws(),
            factors: &factors,
        };
        (self
            .body
            .evaluate_published_checked(&inputs, self.first_algebraic, ticket.interval().end(), clean))
        .map_err(|undefined| self.undefined(ticket, undefined))
    }
    fn linearize_values_into(
        &self,
        point: &StagePoint<'_, '_>,
        shift: Shift,
        values: &mut Vec<f64>,
        quad_slopes: &mut Vec<f64>,
    ) -> Result<(), TrialFailure> {
        self.check(point)?;
        let ticket = point.time.ticket;
        let factors = self.factors(point);
        let clean = self.clean_fixed && self.body.tape.clean_factors(&factors, point.unknowns.len());
        let inputs = Inputs {
            parameters: &self.parameters.values,
            frame: &ticket.frame,
            unknowns: point.unknowns,
            modes: &self.accepted.state().modes,
            draws: self.chance.draws(),
            factors: &factors,
        };
        (self
            .body
            .jacobian_checked_into(&inputs, shift.per_second, clean, values, quad_slopes))
        .map_err(|undefined| self.undefined(ticket, undefined))
    }
    fn linearize_values(&self, point: &StagePoint<'_, '_>, shift: Shift) -> Result<Vec<f64>, TrialFailure> {
        let mut values = Vec::new();
        let mut quad_slopes = Vec::new();
        self.linearize_values_into(point, shift, &mut values, &mut quad_slopes)?;
        Ok(values)
    }
    /// `dF/dy + shift * dF/dy'` by fixed-order forward differentiation over the compiled sparsity.
    pub fn linearize(&self, point: &StagePoint<'_, '_>, shift: Shift) -> Result<Jacobian, TrialFailure> {
        let values = self.linearize_values(point, shift)?;
        let sparsity = self.body.sparsity();
        Ok(Jacobian {
            row_offsets: sparsity.row_offsets().to_vec(),
            columns: sparsity.unknowns().to_vec(),
            values,
        })
    }
    /// `dF/dy + shift * dF/dy'` borrowing the compiled body's sparsity without copying it.
    pub fn linearize_stage(
        &self,
        point: &StagePoint<'_, '_>,
        shift: Shift,
    ) -> Result<StageJacobian<'r>, TrialFailure> {
        let values = self.linearize_values(point, shift)?;
        Ok(StageJacobian {
            body: self.body,
            jacobian: Jacobian::of_parts(Vec::new(), Vec::new(), values),
        })
    }
    /// `linearize_stage` reusing `scratch`'s Jacobian value and quad-slope buffers across steps.
    pub fn linearize_stage_in(
        &self,
        point: &StagePoint<'_, '_>,
        shift: Shift,
        scratch: &mut EvaluationScratch,
    ) -> Result<StageJacobian<'r>, TrialFailure> {
        let mut values = core::mem::take(&mut scratch.jac_values);
        if let Err(err) = self.linearize_values_into(point, shift, &mut values, &mut scratch.jac_quad_slopes)
        {
            scratch.jac_values = values;
            return Err(err);
        }
        Ok(StageJacobian {
            body: self.body,
            jacobian: Jacobian::of_parts(Vec::new(), Vec::new(), values),
        })
    }
    /// Recomputes `stage_jac` in place at `(point, shift)`, reusing both Jacobian and quad-slope buffers.
    /// On error, `stage_jac` is left unchanged.
    pub fn relinearize_stage_in(
        &self,
        point: &StagePoint<'_, '_>,
        shift: Shift,
        stage_jac: &mut StageJacobian<'r>,
        scratch: &mut EvaluationScratch,
    ) -> Result<(), TrialFailure> {
        let mut values = core::mem::take(&mut scratch.jac_values);
        let result = self.linearize_values_into(point, shift, &mut values, &mut scratch.jac_quad_slopes);
        match result {
            Ok(()) => {
                stage_jac.body = self.body;
                core::mem::swap(&mut stage_jac.jacobian.values, &mut values);
                scratch.jac_values = values;
                Ok(())
            }
            Err(err) => {
                scratch.jac_values = values;
                Err(err)
            }
        }
    }
    fn guard_inputs<'a>(
        &'a self,
        ticket: &'a StepTicket,
        state: &'a Candidate,
        unknowns: &'a [f64],
        chance: &'a Chance,
        factors: &'a [f64],
    ) -> Inputs<'a> {
        Inputs {
            parameters: &self.parameters.values,
            frame: &ticket.frame,
            unknowns,
            modes: &state.modes,
            draws: chance.draws(),
            factors,
        }
    }
    fn plain_gap(
        &self,
        ticket: &StepTicket,
        state: &Candidate,
        unknowns: &[f64],
        factors: &[f64],
        guard: usize,
    ) -> Result<f64, TrialFailure> {
        let inputs = self.guard_inputs(ticket, state, unknowns, &self.chance, factors);
        (self.body.guard_gap(guard, &inputs)).map_err(|undefined| self.undefined(ticket, undefined))
    }
    /// Layout order would read a guard that crosses later in the span, so each trial that only an earlier guard
    /// crossed would put a gap below zero at the bracket's top, and the bracket would halve. Roots on the line less
    /// than a floor apart keep stable order, hazards first.
    pub(crate) fn landing_guard(
        &self,
        ticket: &StepTicket,
        bottom: Option<&VerifiedStep>,
        top: &VerifiedStep,
    ) -> Result<Option<Trigger<'r>>, TrialFailure> {
        let base = self.accepted.state();
        let below_ns = bottom.map_or(0, |step| step.ticket().length_ns());
        let width = (top.ticket().length_ns() - below_ns) as f64;
        let floor = ticket.floor_ns.get() as f64;
        let hazards = (self.body.layout.hazards.iter())
            .filter(|hazard| hazard.armed(&base.modes))
            .map(Trigger::Hazard);
        let guards = (self.body.layout.guards.iter().enumerate())
            .filter(|(_, guard)| guard.armed(&base.modes))
            .map(|(guard, _)| Trigger::Plain(guard));
        let (below_ticket, below_state, below_unknowns) = match bottom {
            Some(step) => (step.ticket(), step.state(), step.coordinates()),
            None => (ticket, base, self.coordinates.as_slice()),
        };
        let mut above_factors: Option<Vec<f64>> = None;
        let mut below_factors: Option<Vec<f64>> = None;
        let mut earliest: Option<(f64, Trigger<'r>)> = None;
        for trigger in hazards.chain(guards) {
            let after = match trigger {
                Trigger::Hazard(hazard) => self.chance.gap(top.state(), hazard),
                Trigger::Plain(guard) => {
                    let factors = above_factors.get_or_insert_with(|| self.end_factors(top.ticket()));
                    self.plain_gap(top.ticket(), top.state(), top.coordinates(), factors, guard)?
                }
            };
            if after >= 0.0 {
                let before = match trigger {
                    Trigger::Hazard(hazard) => self.chance.gap(below_state, hazard),
                    Trigger::Plain(guard) => {
                        let factors = below_factors.get_or_insert_with(|| self.end_factors(below_ticket));
                        self.plain_gap(below_ticket, below_state, below_unknowns, factors, guard)?
                    }
                };
                let root = if before >= 0.0 {
                    0.0
                } else {
                    // The ratio lies in 0 to 1, so taking it first keeps every finite gap's root finite.
                    width * (before / (before - after))
                };
                if earliest.is_none_or(|(first, _)| root + floor < first) {
                    earliest = Some((root, trigger));
                }
            }
        }
        Ok(earliest.map(|(_, trigger)| trigger))
    }
    fn end_factors(&self, ticket: &StepTicket) -> Vec<f64> {
        self.chance
            .factors(&self.parameters.values, ticket.interval().end())
    }
    /// Whether an armed plain guard stands past its crossing at a stage before the end and not at the end. Each guard is
    /// read alone, so another guard's crossing at the end hides nothing. Stages run in the base's modes.
    pub(crate) fn crossed_inside<'s>(
        &self,
        ticket: &StepTicket,
        stages: impl Iterator<Item = (&'s [f64], u64)>,
        end: &Candidate,
        end_unknowns: &[f64],
    ) -> Result<bool, TrialFailure> {
        let base = self.accepted.state();
        if !(self.body.layout.guards.iter()).any(|layout| layout.armed(&base.modes)) {
            return Ok(false);
        }
        let mut points = Vec::new();
        for (unknowns, offset_ns) in stages {
            let at = ticket
                .interval()
                .start()
                .plus_ns(offset_ns)
                .ok_or(ticket.mismatch())?;
            points.push((unknowns, self.chance.factors(&self.parameters.values, at)));
        }
        let mut end_factors: Option<Vec<f64>> = None;
        let guards = self.body.layout.guards.iter().enumerate();
        for (guard, _) in guards.filter(|(_, layout)| layout.armed(&base.modes)) {
            let mut seen = false;
            for (unknowns, factors) in &points {
                seen |= self.plain_gap(ticket, base, unknowns, factors, guard)? >= 0.0;
            }
            if seen {
                let factors = end_factors.get_or_insert_with(|| self.end_factors(ticket));
                if self.plain_gap(ticket, end, end_unknowns, factors, guard)? < 0.0 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    pub(crate) fn gap(
        &self,
        ticket: &StepTicket,
        state: &Candidate,
        unknowns: &[f64],
        guard: Trigger<'_>,
    ) -> Result<f64, TrialFailure> {
        match guard {
            Trigger::Hazard(hazard) => Ok(self.chance.gap(state, hazard)),
            Trigger::Plain(guard) => {
                self.plain_gap(ticket, state, unknowns, &self.end_factors(ticket), guard)
            }
        }
    }
    /// A guard's gap on the accepted state, read with `ticket`'s frame and end.
    pub(crate) fn base_gap(&self, ticket: &StepTicket, guard: Trigger<'_>) -> Result<f64, TrialFailure> {
        self.gap(ticket, self.accepted.state(), &self.coordinates, guard)
    }
    pub(crate) fn fired(
        &self,
        ticket: &StepTicket,
        state: &mut Candidate,
        unknowns: &[f64],
        excursions: &mut Vec<ValidityExcursion>,
    ) -> Result<Firing, TrialFailure> {
        let at = ticket.interval().end();
        let guards = &self.body.layout.guards;
        let armed: Vec<bool> = guards.iter().map(|guard| guard.armed(&state.modes)).collect();
        let mut crossed = Vec::with_capacity(guards.len());
        let mut factors: Option<Vec<f64>> = None;
        for (guard, armed) in armed.into_iter().enumerate() {
            let hit = armed && {
                let factors = factors.get_or_insert_with(|| self.end_factors(ticket));
                self.plain_gap(ticket, state, unknowns, factors, guard)? >= 0.0
            };
            crossed.push(hit);
        }
        let mut sets = Vec::new();
        let fired = self.chance.fired(self.body, state, at, &mut sets);
        let mut edges = Vec::new();
        for guard in self.body.layout.fire(&mut state.modes, &crossed) {
            let context = self.body.layout.modes[guard.variable].variable.at;
            sets.extend(guard.sets.iter().map(|&set| (set, context)));
            if let Some(row) = guard.resets {
                let first_memory = state.amounts.len();
                state.memory[row.index() - first_memory] = 0.0;
                edges.extend(self.body.layout.rhythm_of(row));
            }
            state.fired = true;
        }
        edges.sort_unstable();
        edges.dedup();
        let mut latched = Vec::with_capacity(sets.len());
        if !sets.is_empty() {
            let factors = factors.get_or_insert_with(|| self.end_factors(ticket));
            let inputs = self.guard_inputs(ticket, self.accepted.state(), unknowns, &self.chance, factors);
            sets.sort_unstable();
            for (set, context) in sets {
                let row = self.body.layout.setters[set].row;
                let value = self
                    .body
                    .sample_setter(set, &inputs, context, at, excursions)
                    .map_err(|e| self.undefined(ticket, e))?;
                let domain = self.body.rows()[row.index()].admissible();
                if !domain.holds(crate::Compensated::exact(value)) {
                    let source = self.body.row_source(row);
                    return Err(ticket.refuse(NumericalRefusal::TrialDomain { source }));
                }
                state.memory[row.index() - state.amounts.len()] = value;
                let bits = value.to_bits();
                let effect = crate::LatchedValue { row, set, bits };
                latched.push(crate::Fired { at, effect });
            }
        }
        Ok((fired, edges, latched))
    }
    /// The longest span the record lets a step run: no law's interval and no forcing's knot period, because a
    /// span past a knot period aliases the forcing: its stages read the curve and nothing between them.
    pub(crate) fn longest_span_ns(&self) -> u64 {
        let knots = (self.body.layout.forcings.iter())
            .map(|forcing| period_ns(self.parameters.values[forcing.period.index()]));
        knots.fold(self.body.longest_step_ns(), u64::min)
    }
    /// Every law on `state` at the ticket's end, in its modes and on its draws.
    pub(crate) fn values_after_firing(
        &self,
        ticket: &StepTicket,
        state: &Candidate,
        unknowns: &[f64],
    ) -> Result<Vec<Option<f64>>, TrialFailure> {
        let chance = Chance::at(self.body, self.identity.seed(), state);
        let inputs = Inputs {
            parameters: &self.parameters.values,
            frame: &ticket.frame,
            unknowns,
            modes: &state.modes,
            draws: chance.draws(),
            factors: &chance.factors(&self.parameters.values, ticket.interval().end()),
        };
        (self.body.instance_values(&inputs)).map_err(|undefined| self.undefined(ticket, undefined))
    }
    fn factors(&self, point: &StagePoint<'_, '_>) -> Vec<f64> {
        let ticket = point.time.ticket;
        let at = SimTime::from_ns(ticket.interval.start().nanoseconds() + point.time.offset_ns);
        self.chance.factors(&self.parameters.values, at)
    }
}

pub(crate) struct RawEvaluation {
    pub(crate) columns: Vec<f64>,
    pub(crate) rows: Vec<f64>,
    pub(crate) residuals: Vec<f64>,
}

/// Binds one attempt: its digest covers the run identity and every other field.
#[derive(Clone, Debug)]
pub struct StepTicket {
    pub(crate) base: Digest,
    pub(crate) interval: Interval,
    pub(crate) span_ns: u64,
    pub(crate) due: Vec<InputId>,
    pub(crate) frame: DriveFrame,
    pub(crate) after_breakpoint: bool,
    pub(crate) attempt: u32,
    pub(crate) fence: SimTime,
    pub(crate) floor_ns: NonZeroU64,
    pub(crate) budget: u32,
    pub(crate) digest: Digest,
}
impl StepTicket {
    /// The floor and the budget are the identity's, so sealing the identity covers them.
    pub(crate) fn sealed(&self, identity: Digest) -> Digest {
        let Self {
            base,
            interval,
            span_ns,
            due,
            frame,
            after_breakpoint,
            attempt,
            fence,
            floor_ns: _,
            budget: _,
            digest: _,
        } = self;
        let mut out = Canonical::new("ng-contract ticket 1");
        base.seal(&mut out);
        identity.seal(&mut out);
        interval.start().seal(&mut out);
        interval.end().seal(&mut out);
        span_ns.seal(&mut out);
        due.seal(&mut out);
        frame.seal(&mut out);
        out.number(u64::from(*after_breakpoint));
        out.number(u64::from(*attempt));
        fence.seal(&mut out);
        out.digest()
    }
    pub fn interval(&self) -> Interval {
        self.interval
    }
    pub fn length_ns(&self) -> u64 {
        self.interval.length_ns()
    }
    /// How many refusals of this base came before this ticket.
    pub fn attempt(&self) -> u32 {
        self.attempt
    }
    /// True when a delivery starts or ends at this interval's start, or a guard fired there. A core restarts
    /// its numerical caches here, and `verify` checks that the proposal's `MethodHistory` starts at this
    /// instant.
    pub fn after_breakpoint(&self) -> bool {
        self.after_breakpoint
    }
    pub fn digest(&self) -> Digest {
        self.digest
    }
    /// A stage time inside this interval. An offset past the end is `BindingMismatch`.
    pub fn at(&self, offset_ns: u64) -> Result<StageTime<'_>, EngineFault> {
        if offset_ns > self.length_ns() {
            return Err(self.mismatch());
        }
        Ok(StageTime {
            ticket: self,
            offset_ns,
        })
    }
    pub fn fraction(&self, span_ns: u64) -> Ratio {
        Ratio::new(span_ns, self.length_ns()).expect("a ticket's length is not zero")
    }
    /// `1 / span` for a stage that spans `span_ns` of this interval. Zero is `BindingMismatch`.
    pub fn shift(&self, span_ns: u64) -> Result<Shift, EngineFault> {
        if span_ns == 0 {
            return Err(self.mismatch());
        }
        Ok(Shift {
            per_second: NANOSECONDS_PER_SECOND / span_ns as f64,
        })
    }
    /// A refusal of this attempt, or the fault `NoAdmissibleStep` when its retry would go below the floor
    /// or past the budget. The retry halves the committed span, not the interval: a cut's length depends on
    /// a waiting input past the retry's end, and a retry's end must not.
    ///
    /// A landing's trial takes this rule too. Its retry is a new attempt at a shorter span, which lands in turn
    /// or steps short of the crossing and loses nothing, since the integral keeps what it gained. A retried
    /// step is then at least the floor or ends at a breakpoint.
    pub fn refuse(&self, reason: NumericalRefusal) -> TrialFailure {
        let mut retry_ns = self.span_ns / 2;
        while retry_ns >= self.length_ns() {
            retry_ns /= 2;
        }
        let at = self.interval.start();
        if self.attempt >= self.budget || retry_ns < self.floor_ns.get() {
            return TrialFailure::EngineFault(EngineFault {
                kind: EngineFaultKind::NoAdmissibleStep,
                at,
                attempted_ns: self.length_ns(),
                last_refusal: Some(reason),
            });
        }
        TrialFailure::Refused(Refused {
            reason,
            ticket: self.digest,
            base: self.base,
            at,
            attempted_ns: self.length_ns(),
            retry_ns,
            attempt: self.attempt,
            fence: self.fence,
        })
    }
    pub fn mismatch(&self) -> EngineFault {
        EngineFault {
            kind: EngineFaultKind::BindingMismatch,
            at: self.interval.start(),
            attempted_ns: self.length_ns(),
            last_refusal: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct StageTime<'t> {
    pub(crate) ticket: &'t StepTicket,
    pub(crate) offset_ns: u64,
}

/// Reusable stage and linearization buffers passed to `CoupledProblem::reevaluate_in` and `linearize_stage_in`.
pub struct EvaluationScratch {
    stage: StageValues,
    jac_values: Vec<f64>,
    jac_quad_slopes: Vec<f64>,
}

/// Solver-writable trial coordinates. A problem's holds row `i` at slot `i`, and an admission system states its own.
pub struct SolveWorkspace {
    layout: Digest,
    unknowns: Vec<f64>,
    derivative: Vec<f64>,
}
impl SolveWorkspace {
    pub(crate) fn seeded(body: &CompiledBody, unknowns: Vec<f64>) -> Self {
        Self {
            layout: body.model_hash().digest(),
            derivative: vec![0.0; unknowns.len()],
            unknowns,
        }
    }
    pub(crate) fn layout(&self) -> Digest {
        self.layout
    }
    pub(crate) fn coordinates(&self) -> &[f64] {
        &self.unknowns
    }
    pub fn unknowns_mut(&mut self) -> &mut [f64] {
        &mut self.unknowns
    }
    pub fn derivative_mut(&mut self) -> &mut [f64] {
        &mut self.derivative
    }
    pub fn point<'w, 't>(&'w self, time: StageTime<'t>) -> StagePoint<'w, 't> {
        StagePoint {
            layout: self.layout,
            time,
            unknowns: &self.unknowns,
            derivative: &self.derivative,
        }
    }
}
pub struct StagePoint<'w, 't> {
    pub(crate) layout: Digest,
    pub(crate) time: StageTime<'t>,
    pub(crate) unknowns: &'w [f64],
    pub(crate) derivative: &'w [f64],
}

/// The derivative coefficient in `dF/dy + shift * dF/dy'`.
#[derive(Clone, Copy)]
pub struct Shift {
    per_second: f64,
}

pub struct Jacobian {
    row_offsets: Vec<usize>,
    columns: Vec<UnknownId>,
    pub(crate) values: Vec<f64>,
}
impl Jacobian {
    pub(crate) fn of_parts(row_offsets: Vec<usize>, columns: Vec<UnknownId>, values: Vec<f64>) -> Self {
        Self {
            row_offsets,
            columns,
            values,
        }
    }
    pub fn view(&self) -> SparseView<'_> {
        SparseView {
            row_offsets: &self.row_offsets,
            columns: &self.columns,
            values: &self.values,
        }
    }
}
pub struct StageJacobian<'r> {
    body: &'r CompiledBody,
    jacobian: Jacobian,
}
impl<'r> StageJacobian<'r> {
    pub fn view(&self) -> SparseView<'_> {
        let sparsity = self.body.sparsity();
        SparseView {
            row_offsets: sparsity.row_offsets(),
            columns: sparsity.unknowns(),
            values: &self.jacobian.values,
        }
    }
    pub fn factor(&self) -> Result<Factors<'r>, usize> {
        self.body.factor(&self.jacobian)
    }
}
/// Compressed rows on the compiled sparsity. View row `r` is `residuals()[r]`, its entries are
/// `row_offsets()[r]..row_offsets()[r + 1]`, and a column's `UnknownId::index` is its workspace slot.
pub struct SparseView<'a> {
    row_offsets: &'a [usize],
    columns: &'a [UnknownId],
    values: &'a [f64],
}
impl<'a> SparseView<'a> {
    pub fn row_offsets(&self) -> &'a [usize] {
        self.row_offsets
    }
    pub fn columns(&self) -> &'a [UnknownId] {
        self.columns
    }
    pub fn values(&self) -> &'a [f64] {
        self.values
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    fn measure<U>(value: f64) -> Measure<U> {
        Measure::new(value).expect("finite")
    }

    #[test]
    fn reevaluate_in_matches_reevaluate_and_keeps_previous_on_error() {
        let at = || Position::new(measure(0.0), measure(0.0), measure(0.0));
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at());
        let a = map.site::<VesselSegment>("artery", at());
        let b = map.site::<VesselSegment>("vein", at());
        map.contain(root.id(), a.id());
        map.contain(root.id(), b.id());
        map.unsupplied(&[a.id(), b.id()]);
        map.connect(Network::Vascular, a.id(), b.id());
        map.connect(Network::Vascular, b.id(), a.id());
        let mut schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        schema.partial_volume(measure(0.018)).expect("partial volume");
        for space in [Space::Cells, Space::Interstitium] {
            schema.leave_out(space, "bench");
        }
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Minutes, 1_000_000_000)?;
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let flow = cv.edge_parameter::<VascularEdge, Rate<Water>>(
                ParameterKey::new("cv.flow"),
                Admissible::finite(),
            );
            let circulation = ports.circulation(&mut cv);
            let law = cv.edge_kernel(|mut k| {
                let rate = k.edge_parameter(&flow);
                k.finish(rate, cv.every_mode(), class)
            });
            cv.transfer_along(&circulation, law);
            body.add(cv.finish());
            body.compile()
        })
        .expect("compiled");
        let mut packet = ParameterPacket::new();
        for (from, to, rate) in [(a.id(), b.id(), 2.0), (b.id(), a.id(), -0.5)] {
            packet
                .synthetic(
                    ParameterKey::new("cv.flow"),
                    Binding::Edge { from, to },
                    measure::<Rate<Water>>(rate),
                    "synthetic",
                )
                .expect("flow");
        }
        packet.start_rest(&body, |_| 10.0, "synthetic").expect("start");
        let bound = body.bind(packet).expect("bound");
        let system = body
            .initialization(
                bound,
                BoundaryPort::new(Vec::new()).expect("port"),
                InitializationRequest::at(SimTime::from_ns(0)),
            )
            .expect("system");
        let solved = system.workspace();
        let history = MethodHistory::new(Digest::of_canonical(b"test"), SimTime::from_ns(0), Vec::new());
        let origin = system.admit(solved, history).expect("admitted");
        let scales = ErrorScales::uniform(measure(1.0), measure(1e-3)).expect("scales");
        let resolution = DeclaredResolution::new(
            Digest::of_canonical(b"test core"),
            NonZeroU64::new(100_000).expect("nonzero"),
            4,
            ArithmeticProfile::contract_v1(),
            StageScheme::backward_euler_halved(),
            scales,
        );
        let identity = RunIdentity::new(
            body.model_hash(),
            origin.packet_hash(),
            Seed::new([7, 8, 9, 10]),
            resolution,
        );
        let head = AcceptedHead::admitted(origin, RecordHash::Blake2b);
        let base = Digest::of_canonical(b"base");
        let span_ns = 10_000_000;
        let Err(failure) = head.attempt(
            &body,
            &identity,
            base,
            Attempt::First { span_ns },
            |problem, ticket| {
                let mut ws = problem.workspace();
                let mut scratch = problem.evaluation_scratch();
                let time = ticket.at(span_ns)?;
                let mut via_reeval = problem.evaluate(&ws.point(time))?;
                let mut via_scratch = problem.evaluate(&ws.point(time))?;
                for step in 1..=3 {
                    ws.derivative_mut()[0] = step as f64;
                    ws.derivative_mut()[1] = -(step as f64);
                    problem.reevaluate(&ws.point(time), &mut via_reeval)?;
                    problem.reevaluate_in(&ws.point(time), &mut via_scratch, &mut scratch)?;
                    assert_eq!(
                        via_scratch
                            .residuals()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>(),
                        via_reeval
                            .residuals()
                            .iter()
                            .map(|v| v.to_bits())
                            .collect::<Vec<_>>(),
                    );
                }
                let before_bits: Vec<u64> = via_scratch.residuals().iter().map(|v| v.to_bits()).collect();
                ws.unknowns_mut()[0] = f64::NAN;
                assert!(
                    problem
                        .reevaluate_in(&ws.point(time), &mut via_scratch, &mut scratch)
                        .is_err()
                );
                let after_bits: Vec<u64> = via_scratch.residuals().iter().map(|v| v.to_bits()).collect();
                assert_eq!(after_bits, before_bits);
                Err(ticket.refuse(NumericalRefusal::IterationLimit))
            },
            |_| Ok(()),
        ) else {
            panic!("probe refuses after verifying reevaluate_in");
        };
        assert!(
            matches!(failure, TrialFailure::Refused(refused) if refused.reason() == NumericalRefusal::IterationLimit),
            "unexpected failure: {failure:?}"
        );
    }
}
