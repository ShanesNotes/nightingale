use crate::npy::NpyWriter;
use core::fmt;
use std::fs;
use std::io;
use std::path::Path;

#[inline]
fn tanh_alg(x: f64) -> f64 {
    x / (1.0 + x * x).sqrt()
}

#[inline]
fn softplus_alg(x: f64) -> f64 {
    0.5 * (x + (x * x + 1.0).sqrt())
}

#[inline]
fn compensate_add(hi: &mut f64, lo: &mut f64, delta: f64) {
    let s = *hi + delta;
    let v = s - *hi;
    let err = (*hi - (s - v)) + (delta - v);
    let t = *lo + err;
    let next_hi = s + t;
    let next_lo = t - (next_hi - s);
    *hi = next_hi;
    *lo = next_lo;
}

#[derive(Clone, Debug, PartialEq)]
pub struct RateMlp {
    pub input_dim: usize,
    pub w1: Vec<Vec<f64>>,
    pub b1: Vec<f64>,
    pub w2: Vec<f64>,
    pub b2: f64,
}

impl RateMlp {
    fn validate(&self, expected_inputs: usize) -> Result<(), StepperError> {
        if self.input_dim != expected_inputs {
            return Err(StepperError::InvalidSystem("mlp input_dim disagrees with system"));
        }
        if self.w1.is_empty() || self.w1.len() != self.b1.len() || self.w1.len() != self.w2.len() {
            return Err(StepperError::InvalidSystem("mlp hidden dimensions disagree"));
        }
        if !self.b2.is_finite() {
            return Err(StepperError::InvalidSystem("non-finite mlp output bias"));
        }
        for row in &self.w1 {
            if row.len() != self.input_dim || !row.iter().all(|w| w.is_finite()) {
                return Err(StepperError::InvalidSystem("invalid mlp w1 row"));
            }
        }
        if !self.b1.iter().all(|v| v.is_finite()) || !self.w2.iter().all(|v| v.is_finite()) {
            return Err(StepperError::InvalidSystem("non-finite mlp weights"));
        }
        Ok(())
    }

    fn eval(&self, z: &[f64], m: &[f64], traits: &[f64], drive: &[f64]) -> f64 {
        let mut out = self.b2;
        for (h, w_row) in self.w1.iter().enumerate() {
            let mut acc = self.b1[h];
            let mut offset = 0usize;
            for slice in [z, m, traits, drive] {
                for &val in slice {
                    acc += w_row[offset] * val;
                    offset += 1;
                }
            }
            out += self.w2[h] * tanh_alg(acc);
        }
        softplus_alg(out)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reaction {
    pub stoich: Vec<(usize, i32)>,
    pub donor_km: Vec<(usize, f64)>,
    pub base_rate: f64,
    pub w_pool: Vec<(usize, f64)>,
    pub w_mem: Vec<(usize, f64)>,
    pub w_trait: Vec<(usize, f64)>,
    pub w_drive: Vec<(usize, f64)>,
    pub bias: f64,
    pub mlp: Option<RateMlp>,
}

impl Reaction {
    fn eval(&self, z: &[f64], m: &[f64], traits: &[f64], drive: &[f64]) -> f64 {
        let mut gate = 1.0;
        for &(pool, km) in &self.donor_km {
            let amount = z[pool];
            if amount <= 0.0 || !amount.is_finite() {
                return 0.0;
            }
            gate *= amount / (amount + km);
        }
        let mut lin = self.bias;
        for &(idx, w) in &self.w_pool {
            lin += w * z[idx];
        }
        for &(idx, w) in &self.w_mem {
            lin += w * m[idx];
        }
        for &(idx, w) in &self.w_trait {
            lin += w * traits[idx];
        }
        for &(idx, w) in &self.w_drive {
            lin += w * drive[idx];
        }
        let mlp_factor = match &self.mlp {
            Some(mlp) => mlp.eval(z, m, traits, drive),
            None => 1.0,
        };
        let rate = self.base_rate * softplus_alg(lin) * mlp_factor * gate;
        if rate < 0.0 { 0.0 } else { rate }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryLaw {
    pub target: usize,
    pub decay: f64,
    pub bias: f64,
    pub w_pool: Vec<(usize, f64)>,
    pub w_mem: Vec<(usize, f64)>,
    pub w_trait: Vec<(usize, f64)>,
    pub w_drive: Vec<(usize, f64)>,
}

impl MemoryLaw {
    fn eval(&self, z: &[f64], m: &[f64], traits: &[f64], drive: &[f64]) -> f64 {
        let mut drive_sum = self.bias;
        for &(idx, w) in &self.w_pool {
            drive_sum += w * z[idx];
        }
        for &(idx, w) in &self.w_mem {
            drive_sum += w * m[idx];
        }
        for &(idx, w) in &self.w_trait {
            drive_sum += w * traits[idx];
        }
        for &(idx, w) in &self.w_drive {
            drive_sum += w * drive[idx];
        }
        -self.decay * m[self.target] + tanh_alg(drive_sum)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SupportBounds {
    pub min_z: Vec<f64>,
    pub max_z: Vec<f64>,
}

impl SupportBounds {
    pub fn is_outside(&self, z: &[f64]) -> bool {
        self.min_z
            .iter()
            .zip(&self.max_z)
            .zip(z)
            .any(|((&lo, &hi), &val)| val < lo || val > hi || !val.is_finite())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParticleState {
    pub z0: Vec<f64>,
    pub z: Vec<f64>,
    pub z_comp: Vec<f64>,
    pub m: Vec<f64>,
    pub extents: Vec<f64>,
    pub extents_comp: Vec<f64>,
    pub t_ns: u64,
    pub excursions: u64,
    pub halvings: u64,
}

impl ParticleState {
    pub fn new(z0: Vec<f64>, m0: Vec<f64>, n_reactions: usize) -> Self {
        let n_pools = z0.len();
        Self {
            z: z0.clone(),
            z0,
            z_comp: vec![0.0; n_pools],
            m: m0,
            extents: vec![0.0; n_reactions],
            extents_comp: vec![0.0; n_reactions],
            t_ns: 0,
            excursions: 0,
            halvings: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StepperError {
    InvalidSystem(&'static str),
    NegativePool {
        particle: usize,
        pool: usize,
        time_ns: u64,
        value: f64,
    },
    NonFinite {
        particle: usize,
        time_ns: u64,
    },
    LedgerViolation {
        particle: usize,
        pool: usize,
        residual: f64,
        bound: f64,
    },
    Io(String),
    Parse(String),
}

impl fmt::Display for StepperError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSystem(msg) => write!(f, "invalid stoichiometric system: {msg}"),
            Self::NegativePool {
                particle,
                pool,
                time_ns,
                value,
            } => write!(
                f,
                "particle {particle} pool {pool} turned negative ({value}) at {time_ns} ns"
            ),
            Self::NonFinite { particle, time_ns } => {
                write!(f, "particle {particle} reached non-finite state at {time_ns} ns")
            }
            Self::LedgerViolation {
                particle,
                pool,
                residual,
                bound,
            } => write!(
                f,
                "particle {particle} pool {pool} ledger residual {residual} exceeds bound {bound}"
            ),
            Self::Io(msg) => write!(f, "rollout io error: {msg}"),
            Self::Parse(msg) => write!(f, "rollout spec parse error: {msg}"),
        }
    }
}

impl From<io::Error> for StepperError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

struct Scratch {
    k1_r: Vec<f64>,
    k2_r: Vec<f64>,
    k3_r: Vec<f64>,
    k4_r: Vec<f64>,
    delta_e: Vec<f64>,
    k1_m: Vec<f64>,
    k2_m: Vec<f64>,
    k3_m: Vec<f64>,
    k4_m: Vec<f64>,
    z_tmp: Vec<f64>,
    m_tmp: Vec<f64>,
    z_next: Vec<f64>,
    z_next_comp: Vec<f64>,
    m_next: Vec<f64>,
    trial_z: Vec<f64>,
    trial_z_comp: Vec<f64>,
    trial_m: Vec<f64>,
    trial_extents: Vec<f64>,
    trial_ext_comp: Vec<f64>,
    trial_halvings: u64,
    inv_abs: Vec<f64>,
    inv_net: Vec<f64>,
    inv_lo: Vec<f64>,
}

impl Scratch {
    fn new(n_pools: usize, n_memories: usize, n_reactions: usize) -> Self {
        Self {
            k1_r: vec![0.0; n_reactions],
            k2_r: vec![0.0; n_reactions],
            k3_r: vec![0.0; n_reactions],
            k4_r: vec![0.0; n_reactions],
            delta_e: vec![0.0; n_reactions],
            k1_m: vec![0.0; n_memories],
            k2_m: vec![0.0; n_memories],
            k3_m: vec![0.0; n_memories],
            k4_m: vec![0.0; n_memories],
            z_tmp: vec![0.0; n_pools],
            m_tmp: vec![0.0; n_memories],
            z_next: vec![0.0; n_pools],
            z_next_comp: vec![0.0; n_pools],
            m_next: vec![0.0; n_memories],
            trial_z: vec![0.0; n_pools],
            trial_z_comp: vec![0.0; n_pools],
            trial_m: vec![0.0; n_memories],
            trial_extents: vec![0.0; n_reactions],
            trial_ext_comp: vec![0.0; n_reactions],
            trial_halvings: 0,
            inv_abs: vec![0.0; n_pools],
            inv_net: vec![0.0; n_pools],
            inv_lo: vec![0.0; n_pools],
        }
    }
}

#[derive(Clone, Copy)]
struct Inputs<'a> {
    traits: &'a [f64],
    drive: &'a [f64],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSpec {
    pub system: StoichSystem,
    pub states: Vec<ParticleState>,
    pub traits: Vec<Vec<f64>>,
    pub drive: Vec<f64>,
    pub until_ns: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoichSystem {
    pub n_pools: usize,
    pub n_memories: usize,
    pub n_traits: usize,
    pub n_drives: usize,
    pub dt_ns: u64,
    pub max_halvings: u32,
    pub reactions: Vec<Reaction>,
    pub memory_laws: Vec<MemoryLaw>,
    pub support: Option<SupportBounds>,
}

impl StoichSystem {
    pub fn validate(&self) -> Result<(), StepperError> {
        if self.n_pools == 0 || self.dt_ns == 0 {
            return Err(StepperError::InvalidSystem("pools and dt_ns must be nonzero"));
        }
        if self.max_halvings > 16 {
            return Err(StepperError::InvalidSystem("max_halvings above 16"));
        }
        let total_inputs = self.n_pools + self.n_memories + self.n_traits + self.n_drives;
        for rxn in &self.reactions {
            if rxn.stoich.is_empty() {
                return Err(StepperError::InvalidSystem("reaction has empty stoichiometry"));
            }
            if !rxn.base_rate.is_finite() || rxn.base_rate < 0.0 || !rxn.bias.is_finite() {
                return Err(StepperError::InvalidSystem("invalid reaction scalar parameters"));
            }
            for &(pool, delta) in &rxn.stoich {
                if pool >= self.n_pools || delta == 0 {
                    return Err(StepperError::InvalidSystem("invalid reaction pool or zero delta"));
                }
                if delta < 0 && !rxn.donor_km.iter().any(|&(d, _)| d == pool) {
                    return Err(StepperError::InvalidSystem(
                        "donor pool missing Michaelis-Menten gate",
                    ));
                }
            }
            for &(pool, km) in &rxn.donor_km {
                if pool >= self.n_pools || !km.is_finite() || km <= 0.0 {
                    return Err(StepperError::InvalidSystem("invalid donor km"));
                }
            }
            for &(idx, w) in &rxn.w_pool {
                if idx >= self.n_pools || !w.is_finite() {
                    return Err(StepperError::InvalidSystem("invalid w_pool"));
                }
            }
            for &(idx, w) in &rxn.w_mem {
                if idx >= self.n_memories || !w.is_finite() {
                    return Err(StepperError::InvalidSystem("invalid w_mem"));
                }
            }
            for &(idx, w) in &rxn.w_trait {
                if idx >= self.n_traits || !w.is_finite() {
                    return Err(StepperError::InvalidSystem("invalid w_trait"));
                }
            }
            for &(idx, w) in &rxn.w_drive {
                if idx >= self.n_drives || !w.is_finite() {
                    return Err(StepperError::InvalidSystem("invalid w_drive"));
                }
            }
            if let Some(mlp) = &rxn.mlp {
                mlp.validate(total_inputs)?;
            }
        }
        for law in &self.memory_laws {
            if law.target >= self.n_memories || !law.decay.is_finite() || !law.bias.is_finite() {
                return Err(StepperError::InvalidSystem("invalid memory law scalar"));
            }
            if law
                .w_pool
                .iter()
                .any(|&(i, w)| i >= self.n_pools || !w.is_finite())
                || law
                    .w_mem
                    .iter()
                    .any(|&(i, w)| i >= self.n_memories || !w.is_finite())
                || law
                    .w_trait
                    .iter()
                    .any(|&(i, w)| i >= self.n_traits || !w.is_finite())
                || law
                    .w_drive
                    .iter()
                    .any(|&(i, w)| i >= self.n_drives || !w.is_finite())
            {
                return Err(StepperError::InvalidSystem("invalid memory law weights"));
            }
        }
        if let Some(bounds) = &self.support {
            if bounds.min_z.len() != self.n_pools || bounds.max_z.len() != self.n_pools {
                return Err(StepperError::InvalidSystem("support bounds width mismatch"));
            }
            for (&lo, &hi) in bounds.min_z.iter().zip(&bounds.max_z) {
                if !lo.is_finite() || !hi.is_finite() || lo > hi {
                    return Err(StepperError::InvalidSystem("invalid support interval"));
                }
            }
        }
        Ok(())
    }

    fn check_particle(
        &self,
        particle: usize,
        state: &ParticleState,
        traits: &[f64],
        drive: &[f64],
    ) -> Result<(), StepperError> {
        if state.z0.len() != self.n_pools
            || state.z.len() != self.n_pools
            || state.z_comp.len() != self.n_pools
            || state.m.len() != self.n_memories
            || state.extents.len() != self.reactions.len()
            || state.extents_comp.len() != self.reactions.len()
            || traits.len() != self.n_traits
            || drive.len() != self.n_drives
        {
            return Err(StepperError::InvalidSystem("particle state dimension mismatch"));
        }
        for (pool, &v) in state.z.iter().enumerate() {
            if !v.is_finite() || !state.z_comp[pool].is_finite() {
                return Err(StepperError::InvalidSystem("non-finite initial pool"));
            }
            if v < 0.0 {
                return Err(StepperError::NegativePool {
                    particle,
                    pool,
                    time_ns: state.t_ns,
                    value: v,
                });
            }
        }
        Ok(())
    }

    fn eval_rhs(
        &self,
        z: &[f64],
        m: &[f64],
        traits: &[f64],
        drive: &[f64],
        out_r: &mut [f64],
        out_m: &mut [f64],
    ) {
        for (slot, rxn) in out_r.iter_mut().zip(&self.reactions) {
            *slot = rxn.eval(z, m, traits, drive);
        }
        out_m.fill(0.0);
        for law in &self.memory_laws {
            out_m[law.target] += law.eval(z, m, traits, drive);
        }
    }

    fn build_stage(
        &self,
        base: (&[f64], &[f64]),
        k: (&[f64], &[f64]),
        step_s: f64,
        out_z: &mut [f64],
        out_m: &mut [f64],
    ) -> Result<(), usize> {
        let (base_z, base_m) = base;
        let (k_r, k_m) = k;
        out_z.copy_from_slice(base_z);
        for (rxn, &rate) in self.reactions.iter().zip(k_r) {
            let ext = step_s * rate;
            for &(pool, delta) in &rxn.stoich {
                out_z[pool] += f64::from(delta) * ext;
            }
        }
        for ((out, &base_val), &dm) in out_m.iter_mut().zip(base_m).zip(k_m) {
            *out = base_val + step_s * dm;
        }
        for (pool, &val) in out_z.iter().enumerate() {
            if !val.is_finite() || val < 0.0 {
                return Err(pool);
            }
        }
        if !out_m.iter().all(|v| v.is_finite()) {
            return Err(usize::MAX);
        }
        Ok(())
    }

    fn rk4_try_step(
        &self,
        particle: usize,
        start_t_ns: u64,
        inputs: Inputs<'_>,
        span_ns: u64,
        depth: u32,
        scratch: &mut Scratch,
    ) -> Result<(), StepperError> {
        let h = (span_ns as f64) * 1e-9;
        let half = 0.5 * h;
        let Inputs { traits, drive } = inputs;

        let attempt = (|| -> Result<(), (Option<usize>, f64)> {
            self.eval_rhs(
                &scratch.trial_z,
                &scratch.trial_m,
                traits,
                drive,
                &mut scratch.k1_r,
                &mut scratch.k1_m,
            );
            if let Err(bad) = self.build_stage(
                (&scratch.trial_z, &scratch.trial_m),
                (&scratch.k1_r, &scratch.k1_m),
                half,
                &mut scratch.z_tmp,
                &mut scratch.m_tmp,
            ) {
                return Err(if bad == usize::MAX {
                    (None, f64::NAN)
                } else {
                    (Some(bad), scratch.z_tmp[bad])
                });
            }

            self.eval_rhs(
                &scratch.z_tmp,
                &scratch.m_tmp,
                traits,
                drive,
                &mut scratch.k2_r,
                &mut scratch.k2_m,
            );
            if let Err(bad) = self.build_stage(
                (&scratch.trial_z, &scratch.trial_m),
                (&scratch.k2_r, &scratch.k2_m),
                half,
                &mut scratch.z_tmp,
                &mut scratch.m_tmp,
            ) {
                return Err(if bad == usize::MAX {
                    (None, f64::NAN)
                } else {
                    (Some(bad), scratch.z_tmp[bad])
                });
            }

            self.eval_rhs(
                &scratch.z_tmp,
                &scratch.m_tmp,
                traits,
                drive,
                &mut scratch.k3_r,
                &mut scratch.k3_m,
            );
            if let Err(bad) = self.build_stage(
                (&scratch.trial_z, &scratch.trial_m),
                (&scratch.k3_r, &scratch.k3_m),
                h,
                &mut scratch.z_tmp,
                &mut scratch.m_tmp,
            ) {
                return Err(if bad == usize::MAX {
                    (None, f64::NAN)
                } else {
                    (Some(bad), scratch.z_tmp[bad])
                });
            }

            self.eval_rhs(
                &scratch.z_tmp,
                &scratch.m_tmp,
                traits,
                drive,
                &mut scratch.k4_r,
                &mut scratch.k4_m,
            );

            let sixth = h / 6.0;
            scratch.z_next.copy_from_slice(&scratch.trial_z);
            scratch.z_next_comp.copy_from_slice(&scratch.trial_z_comp);
            for r in 0..self.reactions.len() {
                let de = sixth
                    * (scratch.k1_r[r] + 2.0 * scratch.k2_r[r] + 2.0 * scratch.k3_r[r] + scratch.k4_r[r]);
                scratch.delta_e[r] = de;
                for &(pool, delta) in &self.reactions[r].stoich {
                    compensate_add(
                        &mut scratch.z_next[pool],
                        &mut scratch.z_next_comp[pool],
                        f64::from(delta) * de,
                    );
                }
            }
            for j in 0..self.n_memories {
                scratch.m_next[j] = scratch.trial_m[j]
                    + sixth
                        * (scratch.k1_m[j] + 2.0 * scratch.k2_m[j] + 2.0 * scratch.k3_m[j] + scratch.k4_m[j]);
            }
            for (pool, &val) in scratch.z_next.iter().enumerate() {
                if !val.is_finite() || !scratch.z_next_comp[pool].is_finite() || val < 0.0 {
                    return Err((Some(pool), val));
                }
            }
            if !scratch.m_next.iter().all(|v| v.is_finite()) || !scratch.delta_e.iter().all(|v| v.is_finite())
            {
                return Err((None, f64::NAN));
            }
            Ok(())
        })();

        match attempt {
            Ok(()) => {
                scratch.trial_z.copy_from_slice(&scratch.z_next);
                scratch.trial_z_comp.copy_from_slice(&scratch.z_next_comp);
                scratch.trial_m.copy_from_slice(&scratch.m_next);
                for (r, &de) in scratch.delta_e.iter().enumerate() {
                    compensate_add(&mut scratch.trial_extents[r], &mut scratch.trial_ext_comp[r], de);
                }
                Ok(())
            }
            Err((bad_pool, bad_val)) => {
                if depth < self.max_halvings && span_ns >= 2 {
                    scratch.trial_halvings += 1;
                    let first = span_ns / 2;
                    let second = span_ns - first;
                    self.rk4_try_step(particle, start_t_ns, inputs, first, depth + 1, scratch)?;
                    self.rk4_try_step(particle, start_t_ns + first, inputs, second, depth + 1, scratch)
                } else if let Some(pool) = bad_pool
                    && bad_val.is_finite()
                {
                    Err(StepperError::NegativePool {
                        particle,
                        pool,
                        time_ns: start_t_ns,
                        value: bad_val,
                    })
                } else {
                    Err(StepperError::NonFinite {
                        particle,
                        time_ns: start_t_ns,
                    })
                }
            }
        }
    }

    fn verify_ledger(&self, particle: usize, z0: &[f64], scratch: &mut Scratch) -> Result<f64, StepperError> {
        scratch.inv_net.copy_from_slice(z0);
        scratch.inv_lo.fill(0.0);
        for (pool, slot) in scratch.inv_abs.iter_mut().enumerate() {
            *slot = z0[pool].abs() + scratch.trial_z[pool].abs() + 1.0;
        }
        for (r, rxn) in self.reactions.iter().enumerate() {
            let ext = scratch.trial_extents[r];
            let ext_lo = scratch.trial_ext_comp[r];
            for &(pool, delta) in &rxn.stoich {
                let b = f64::from(delta);
                compensate_add(&mut scratch.inv_net[pool], &mut scratch.inv_lo[pool], b * ext);
                compensate_add(&mut scratch.inv_net[pool], &mut scratch.inv_lo[pool], b * ext_lo);
                scratch.inv_abs[pool] += b.abs() * (ext.abs() + ext_lo.abs());
            }
        }
        let mut max_ratio = 0.0;
        for pool in 0..self.n_pools {
            let residual = ((scratch.trial_z[pool] - scratch.inv_net[pool])
                + (scratch.trial_z_comp[pool] - scratch.inv_lo[pool]))
                .abs();
            let bound = 64.0 * f64::EPSILON * scratch.inv_abs[pool];
            if !residual.is_finite() || residual > bound {
                return Err(StepperError::LedgerViolation {
                    particle,
                    pool,
                    residual,
                    bound,
                });
            }
            let ratio = residual / bound;
            if ratio > max_ratio {
                max_ratio = ratio;
            }
        }
        Ok(max_ratio)
    }

    /// Advances a single particle on the fixed `dt_ns` grid without clipping at `until_ns` (`L5`), verifying runtime conservation (`L2`).
    pub fn advance_particle(
        &self,
        particle: usize,
        state: &mut ParticleState,
        traits: &[f64],
        drive: &[f64],
        until_ns: u64,
    ) -> Result<f64, StepperError> {
        self.validate()?;
        self.check_particle(particle, state, traits, drive)?;
        let mut scratch = Scratch::new(self.n_pools, self.n_memories, self.reactions.len());
        self.advance_particle_with_scratch(particle, state, traits, drive, until_ns, &mut scratch)
    }

    fn advance_particle_with_scratch(
        &self,
        particle: usize,
        state: &mut ParticleState,
        traits: &[f64],
        drive: &[f64],
        until_ns: u64,
        scratch: &mut Scratch,
    ) -> Result<f64, StepperError> {
        let mut worst_ratio = 0.0;
        while let Some(next_ns) = state.t_ns.checked_add(self.dt_ns) {
            if next_ns > until_ns {
                break;
            }
            scratch.trial_z.copy_from_slice(&state.z);
            scratch.trial_z_comp.copy_from_slice(&state.z_comp);
            scratch.trial_m.copy_from_slice(&state.m);
            scratch.trial_extents.copy_from_slice(&state.extents);
            scratch.trial_ext_comp.copy_from_slice(&state.extents_comp);
            scratch.trial_halvings = state.halvings;
            self.rk4_try_step(
                particle,
                state.t_ns,
                Inputs { traits, drive },
                self.dt_ns,
                0,
                scratch,
            )?;
            let ratio = self.verify_ledger(particle, &state.z0, scratch)?;
            if ratio > worst_ratio {
                worst_ratio = ratio;
            }
            // Atomic commit only after all halving substeps and ledger verification succeed (I4/L2).
            state.z.copy_from_slice(&scratch.trial_z);
            state.z_comp.copy_from_slice(&scratch.trial_z_comp);
            state.m.copy_from_slice(&scratch.trial_m);
            state.extents.copy_from_slice(&scratch.trial_extents);
            state.extents_comp.copy_from_slice(&scratch.trial_ext_comp);
            state.halvings = scratch.trial_halvings;
            state.t_ns = next_ns;
            if let Some(bounds) = &self.support
                && bounds.is_outside(&state.z)
            {
                state.excursions += 1;
            }
        }
        Ok(worst_ratio)
    }

    /// Steps each particle sequentially with zero cross-particle reduction so `batch=1 == batch=N` bit-for-bit.
    pub fn rollout_batch(
        &self,
        states: &mut [ParticleState],
        traits: &[Vec<f64>],
        drive: &[f64],
        until_ns: u64,
    ) -> Result<f64, StepperError> {
        self.validate()?;
        if states.len() != traits.len() {
            return Err(StepperError::InvalidSystem("states and traits lengths disagree"));
        }
        let mut scratch = Scratch::new(self.n_pools, self.n_memories, self.reactions.len());
        let mut worst_ratio = 0.0;
        for (particle, (state, p_traits)) in states.iter_mut().zip(traits).enumerate() {
            self.check_particle(particle, state, p_traits, drive)?;
            let ratio =
                self.advance_particle_with_scratch(particle, state, p_traits, drive, until_ns, &mut scratch)?;
            if ratio > worst_ratio {
                worst_ratio = ratio;
            }
        }
        Ok(worst_ratio)
    }
}

pub fn slice_benchmark_fixture(
    particles: usize,
    dt_ms: u64,
) -> (StoichSystem, Vec<ParticleState>, Vec<Vec<f64>>, Vec<f64>) {
    let n_pools = 16;
    let n_memories = 8;
    let n_traits = 8;
    let n_drives = 2;
    let mut reactions = Vec::with_capacity(24);
    for r in 0..24usize {
        let donor = r % n_pools;
        let acceptor = (r + 1 + (r / n_pools)) % n_pools;
        let mem = r % n_memories;
        let tr = r % n_traits;
        let dr = r % n_drives;
        reactions.push(Reaction {
            stoich: vec![(donor, -1), (acceptor, 1)],
            donor_km: vec![(donor, 5.0 + 0.5 * ((r % 5) as f64))],
            base_rate: 0.08 + 0.005 * ((r % 7) as f64),
            w_pool: vec![(donor, 0.01), (acceptor, -0.005)],
            w_mem: vec![(mem, 0.15)],
            w_trait: vec![(tr, 0.25)],
            w_drive: vec![(dr, 0.1)],
            bias: -0.2 + 0.05 * ((r % 4) as f64),
            mlp: None,
        });
    }
    let mut memory_laws = Vec::with_capacity(n_memories);
    for m_idx in 0..n_memories {
        memory_laws.push(MemoryLaw {
            target: m_idx,
            decay: 0.05 + 0.01 * (m_idx as f64),
            bias: 0.1,
            w_pool: vec![(m_idx % n_pools, 0.002)],
            w_mem: vec![((m_idx + 1) % n_memories, 0.05)],
            w_trait: vec![(m_idx % n_traits, 0.1)],
            w_drive: vec![(m_idx % n_drives, 0.2)],
        });
    }
    let system = StoichSystem {
        n_pools,
        n_memories,
        n_traits,
        n_drives,
        dt_ns: dt_ms * 1_000_000,
        max_halvings: 8,
        reactions,
        memory_laws,
        support: Some(SupportBounds {
            min_z: vec![1.0; n_pools],
            max_z: vec![5_000.0; n_pools],
        }),
    };
    let mut states = Vec::with_capacity(particles);
    let mut traits = Vec::with_capacity(particles);
    for p in 0..particles {
        let mut z0 = Vec::with_capacity(n_pools);
        for i in 0..n_pools {
            z0.push(120.0 + 15.0 * (i as f64) + 3.0 * ((p % 11) as f64));
        }
        let m0 = (0..n_memories)
            .map(|j| 0.1 * ((j + 1) as f64) + 0.01 * ((p % 7) as f64))
            .collect();
        let tr = (0..n_traits)
            .map(|k| 0.5 + 0.05 * (((p + k) % 9) as f64))
            .collect();
        states.push(ParticleState::new(z0, m0, system.reactions.len()));
        traits.push(tr);
    }
    let drive = vec![1.0, 0.25];
    (system, states, traits, drive)
}

pub fn write_rollout_tables(
    out_dir: &Path,
    system: &StoichSystem,
    states: &[ParticleState],
) -> Result<(), StepperError> {
    fs::create_dir_all(out_dir)?;
    let z_path = out_dir.join("states.npy");
    let e_path = out_dir.join("extents.npy");
    let m_path = out_dir.join("memories.npy");
    let _ = fs::remove_file(&z_path);
    let _ = fs::remove_file(&e_path);
    let _ = fs::remove_file(&m_path);
    let mut z_writer = NpyWriter::<f64>::create(&z_path, system.n_pools)?;
    let mut e_writer = NpyWriter::<f64>::create(&e_path, system.reactions.len())?;
    let mut m_writer = NpyWriter::<f64>::create(&m_path, system.n_memories)?;
    for s in states {
        z_writer.push(&s.z)?;
        e_writer.push(&s.extents)?;
        m_writer.push(&s.m)?;
    }
    z_writer.finish()?;
    e_writer.finish()?;
    m_writer.finish()?;
    Ok(())
}

/// Parses canonical `gp-stoich-rk4 1` text specs emitted by Python callers.
pub fn parse_spec_file(text: &str) -> Result<ParsedSpec, StepperError> {
    let mut lines = text.lines();
    let header = lines
        .next()
        .ok_or_else(|| StepperError::Parse("empty file".to_string()))?;
    if header.trim() != "gp-stoich-rk4 1" {
        return Err(StepperError::Parse(
            "missing 'gp-stoich-rk4 1' header".to_string(),
        ));
    }
    let mut n_pools = None;
    let mut n_memories = None;
    let mut n_traits = None;
    let mut n_drives = None;
    let mut dt_ns = None;
    let mut until_ns = None;
    let mut max_halvings = 8u32;
    let mut reactions = Vec::new();
    let mut memory_laws = Vec::new();
    let mut drive: Option<Vec<f64>> = None;
    let mut raw_particles: Vec<(Vec<f64>, Vec<f64>, Vec<f64>)> = Vec::new();
    let mut support: Option<SupportBounds> = None;

    let parse_f64_list = |vals: &str| -> Result<Vec<f64>, StepperError> {
        vals.split_whitespace()
            .map(|w| {
                w.parse::<f64>()
                    .map_err(|_| StepperError::Parse(format!("bad float: {w}")))
            })
            .collect()
    };
    let parse_pair_f64 = |vals: &str| -> Result<Vec<(usize, f64)>, StepperError> {
        if vals.trim() == "none" || vals.trim().is_empty() {
            return Ok(Vec::new());
        }
        vals.split_whitespace()
            .map(|w| {
                let (idx, v) = w
                    .split_once(':')
                    .ok_or_else(|| StepperError::Parse(format!("expected idx:val, got {w}")))?;
                Ok((
                    idx.parse()
                        .map_err(|_| StepperError::Parse(format!("bad idx: {idx}")))?,
                    v.parse()
                        .map_err(|_| StepperError::Parse(format!("bad val: {v}")))?,
                ))
            })
            .collect()
    };
    let parse_pair_i32 = |vals: &str| -> Result<Vec<(usize, i32)>, StepperError> {
        vals.split_whitespace()
            .map(|w| {
                let (idx, v) = w
                    .split_once(':')
                    .ok_or_else(|| StepperError::Parse(format!("expected idx:delta, got {w}")))?;
                Ok((
                    idx.parse()
                        .map_err(|_| StepperError::Parse(format!("bad idx: {idx}")))?,
                    v.parse()
                        .map_err(|_| StepperError::Parse(format!("bad int: {v}")))?,
                ))
            })
            .collect()
    };

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (kw, rest) = line
            .split_once(' ')
            .ok_or_else(|| StepperError::Parse(format!("line missing args: {line}")))?;
        match kw {
            "dims" => {
                let parts: Vec<usize> = rest
                    .split_whitespace()
                    .map(|w| {
                        w.parse()
                            .map_err(|_| StepperError::Parse(format!("bad dim: {w}")))
                    })
                    .collect::<Result<_, _>>()?;
                let [p, m, t, d] = parts.as_slice() else {
                    return Err(StepperError::Parse("dims requires 4 integers".to_string()));
                };
                n_pools = Some(*p);
                n_memories = Some(*m);
                n_traits = Some(*t);
                n_drives = Some(*d);
            }
            "dt_ns" => {
                dt_ns = Some(
                    rest.trim()
                        .parse()
                        .map_err(|_| StepperError::Parse("bad dt_ns".to_string()))?,
                )
            }
            "until_ns" => {
                until_ns = Some(
                    rest.trim()
                        .parse()
                        .map_err(|_| StepperError::Parse("bad until_ns".to_string()))?,
                )
            }
            "max_halvings" => {
                max_halvings = rest
                    .trim()
                    .parse()
                    .map_err(|_| StepperError::Parse("bad max_halvings".to_string()))?
            }
            "drive" => drive = Some(parse_f64_list(rest)?),
            "support" => {
                let (lo_s, hi_s) = rest
                    .split_once('|')
                    .ok_or_else(|| StepperError::Parse("support requires '|' separator".to_string()))?;
                support = Some(SupportBounds {
                    min_z: parse_f64_list(lo_s)?,
                    max_z: parse_f64_list(hi_s)?,
                });
            }
            "reaction" => {
                let segs: Vec<&str> = rest.split('|').collect();
                let [sto, don, base_bias, wp, wm, wt, wd] = segs.as_slice() else {
                    return Err(StepperError::Parse(
                        "reaction requires 7 '|' segments".to_string(),
                    ));
                };
                let bb = parse_f64_list(base_bias)?;
                let [base_rate, bias] = bb.as_slice() else {
                    return Err(StepperError::Parse(
                        "reaction scalar segment requires base_rate bias".to_string(),
                    ));
                };
                reactions.push(Reaction {
                    stoich: parse_pair_i32(sto)?,
                    donor_km: parse_pair_f64(don)?,
                    base_rate: *base_rate,
                    w_pool: parse_pair_f64(wp)?,
                    w_mem: parse_pair_f64(wm)?,
                    w_trait: parse_pair_f64(wt)?,
                    w_drive: parse_pair_f64(wd)?,
                    bias: *bias,
                    mlp: None,
                });
            }
            "memory" => {
                let segs: Vec<&str> = rest.split('|').collect();
                let [tgt_decay_bias, wp, wm, wt, wd] = segs.as_slice() else {
                    return Err(StepperError::Parse("memory requires 5 '|' segments".to_string()));
                };
                let head: Vec<&str> = tgt_decay_bias.split_whitespace().collect();
                let [t_s, d_s, b_s] = head.as_slice() else {
                    return Err(StepperError::Parse(
                        "memory scalar segment requires target decay bias".to_string(),
                    ));
                };
                memory_laws.push(MemoryLaw {
                    target: t_s
                        .parse()
                        .map_err(|_| StepperError::Parse("bad target".to_string()))?,
                    decay: d_s
                        .parse()
                        .map_err(|_| StepperError::Parse("bad decay".to_string()))?,
                    bias: b_s
                        .parse()
                        .map_err(|_| StepperError::Parse("bad bias".to_string()))?,
                    w_pool: parse_pair_f64(wp)?,
                    w_mem: parse_pair_f64(wm)?,
                    w_trait: parse_pair_f64(wt)?,
                    w_drive: parse_pair_f64(wd)?,
                });
            }
            "particle" => {
                let segs: Vec<&str> = rest.split('|').collect();
                let [z_s, m_s, t_s] = segs.as_slice() else {
                    return Err(StepperError::Parse(
                        "particle requires 3 '|' segments".to_string(),
                    ));
                };
                raw_particles.push((parse_f64_list(z_s)?, parse_f64_list(m_s)?, parse_f64_list(t_s)?));
            }
            other => return Err(StepperError::Parse(format!("unknown line keyword {other}"))),
        }
    }

    let system = StoichSystem {
        n_pools: n_pools.ok_or_else(|| StepperError::Parse("missing dims".to_string()))?,
        n_memories: n_memories.ok_or_else(|| StepperError::Parse("missing dims".to_string()))?,
        n_traits: n_traits.ok_or_else(|| StepperError::Parse("missing dims".to_string()))?,
        n_drives: n_drives.ok_or_else(|| StepperError::Parse("missing dims".to_string()))?,
        dt_ns: dt_ns.ok_or_else(|| StepperError::Parse("missing dt_ns".to_string()))?,
        max_halvings,
        reactions,
        memory_laws,
        support,
    };
    system.validate()?;
    let mut states = Vec::with_capacity(raw_particles.len());
    let mut traits = Vec::with_capacity(raw_particles.len());
    for (z0, m0, tr) in raw_particles {
        states.push(ParticleState::new(z0, m0, system.reactions.len()));
        traits.push(tr);
    }
    let n_drives_val = system.n_drives;
    Ok(ParsedSpec {
        system,
        states,
        traits,
        drive: drive.unwrap_or_else(|| vec![0.0; n_drives_val]),
        until_ns: until_ns.ok_or_else(|| StepperError::Parse("missing until_ns".to_string()))?,
    })
}

pub fn particle_state_bits_equal(a: &ParticleState, b: &ParticleState) -> bool {
    a.t_ns == b.t_ns
        && a.excursions == b.excursions
        && a.halvings == b.halvings
        && a.z.len() == b.z.len()
        && a.z.iter().zip(&b.z).all(|(x, y)| x.to_bits() == y.to_bits())
        && a.z_comp.len() == b.z_comp.len()
        && a.z_comp
            .iter()
            .zip(&b.z_comp)
            .all(|(x, y)| x.to_bits() == y.to_bits())
        && a.m.len() == b.m.len()
        && a.m.iter().zip(&b.m).all(|(x, y)| x.to_bits() == y.to_bits())
        && a.extents.len() == b.extents.len()
        && a.extents
            .iter()
            .zip(&b.extents)
            .all(|(x, y)| x.to_bits() == y.to_bits())
        && a.extents_comp.len() == b.extents_comp.len()
        && a.extents_comp
            .iter()
            .zip(&b.extents_comp)
            .all(|(x, y)| x.to_bits() == y.to_bits())
}
