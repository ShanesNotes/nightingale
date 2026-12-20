use crate::body::{
    Bound, Code, ColumnId, Instance, Layout, ParameterId, ProgramId, RowKind, Target, UnknownId,
};
use crate::boundary::DriveFrame;
use crate::law::{Op, Validity};
use crate::pinned;
use crate::{
    Compensated, CompiledBody, Context, Crossing, ExcursionSide, LawName, SimTime, ValidityExcursion,
};
use alloc::collections::BTreeMap;
use core::num::NonZeroU32;
use core::ops::{Deref, DerefMut, Index, IndexMut, Range};

mod enclosure;
#[cfg(test)]
mod terms;
pub(crate) use enclosure::{Bounds, Jet};

#[derive(Debug)]
pub(crate) struct StageValues {
    pub(crate) columns: Vec<f64>,
    pub(crate) rows: Vec<f64>,
    pub(crate) residuals: Vec<f64>,
}
impl StageValues {
    pub(crate) fn with_capacity(columns: usize, rows: usize) -> Self {
        Self {
            columns: Vec::with_capacity(columns),
            rows: Vec::with_capacity(rows),
            residuals: Vec::with_capacity(rows),
        }
    }
}

#[inline]
fn reset_zeros(buf: &mut Vec<f64>, len: usize) {
    if buf.len() == len {
        buf.fill(0.0);
    } else {
        buf.clear();
        buf.resize(len, 0.0);
    }
}

struct SlopeScratch {
    values: [f64; STACK_SLOTS],
    slopes: [f64; STACK_SLOTS],
}

pub(crate) struct GuardSlopes {
    pub(crate) unknowns: Vec<(usize, f64)>,
    pub(crate) parameters: Vec<(usize, f64)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum OperatorDomain {
    Divisor,
    LogarithmArgument,
    NonFinite,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Undefined {
    pub(crate) law: LawName,
    pub(crate) domain: OperatorDomain,
}

pub(crate) struct NamedCode<'a> {
    pub(crate) law: LawName,
    pub(crate) code: &'a Code,
}

/// A smooth limit, with `sign` on its root, and the root's slopes in `a - b` and in `width`. Both slopes are zero
/// where the root is zero, the mean of the two one-sided derivatives, so a Newton step only loses speed.
fn smooth(a: f64, b: f64, width: f64, sign: f64) -> (f64, f64, f64) {
    let difference = a - b;
    let root = (difference * difference + width * width).sqrt();
    let (along, across) = if root == 0.0 {
        (0.0, 0.0)
    } else {
        (difference / root, width / root)
    };
    (0.5 * (a + b + sign * root), along, across)
}

#[inline(always)]
fn smooth_value(a: f64, b: f64, width: f64, sign: f64) -> f64 {
    let difference = a - b;
    let root = (difference * difference + width * width).sqrt();
    0.5 * (a + b + sign * root)
}

#[inline(always)]
fn is_finite_fp(value: f64) -> bool {
    value.abs() < f64::INFINITY
}

#[inline(always)]
fn all_finite_2(v: [f64; 2]) -> bool {
    is_finite_fp(v[0]) & is_finite_fp(v[1])
}

#[inline(always)]
fn all_pos_finite_2(v: [f64; 2]) -> bool {
    (v[0] > 0.0 && v[0] < f64::INFINITY) & (v[1] > 0.0 && v[1] < f64::INFINITY)
}

#[inline(always)]
fn all_finite_4(v: [f64; 4]) -> bool {
    is_finite_fp(v[0]) & is_finite_fp(v[1]) & is_finite_fp(v[2]) & is_finite_fp(v[3])
}

#[inline(always)]
fn all_pos_finite_4(v: [f64; 4]) -> bool {
    (v[0] > 0.0 && v[0] < f64::INFINITY)
        & (v[1] > 0.0 && v[1] < f64::INFINITY)
        & (v[2] > 0.0 && v[2] < f64::INFINITY)
        & (v[3] > 0.0 && v[3] < f64::INFINITY)
}

#[inline]
pub(crate) fn all_finite(values: &[f64]) -> bool {
    values.iter().fold(true, |ok, value| ok & is_finite_fp(*value))
}

const STACK_SLOTS: usize = 256;

struct Slots<'a>(&'a [f64]);
impl Index<u32> for Slots<'_> {
    type Output = f64;
    #[inline(always)]
    fn index(&self, slot: u32) -> &f64 {
        &self.0[slot as usize]
    }
}
struct SlotsMut<'a>(&'a mut [f64]);
impl Index<u32> for SlotsMut<'_> {
    type Output = f64;
    #[inline(always)]
    fn index(&self, slot: u32) -> &f64 {
        &self.0[slot as usize]
    }
}
impl IndexMut<u32> for SlotsMut<'_> {
    #[inline(always)]
    fn index_mut(&mut self, slot: u32) -> &mut f64 {
        &mut self.0[slot as usize]
    }
}
struct StackSlots<'a>(&'a [f64; STACK_SLOTS]);
impl Index<u32> for StackSlots<'_> {
    type Output = f64;
    #[inline(always)]
    fn index(&self, slot: u32) -> &f64 {
        &self.0[usize::from(slot as u8)]
    }
}
struct StackSlotsMut<'a>(&'a mut [f64; STACK_SLOTS]);
impl Index<u32> for StackSlotsMut<'_> {
    type Output = f64;
    #[inline(always)]
    fn index(&self, slot: u32) -> &f64 {
        &self.0[usize::from(slot as u8)]
    }
}
impl IndexMut<u32> for StackSlotsMut<'_> {
    #[inline(always)]
    fn index_mut(&mut self, slot: u32) -> &mut f64 {
        &mut self.0[usize::from(slot as u8)]
    }
}
struct Scratch(Vec<f64>);
impl Scratch {
    fn zeros(length: usize) -> Self {
        Self(vec![0.0; length])
    }
}
impl Index<u32> for Scratch {
    type Output = f64;
    #[inline(always)]
    fn index(&self, slot: u32) -> &f64 {
        &self.0[slot as usize]
    }
}
impl Deref for Scratch {
    type Target = [f64];
    fn deref(&self) -> &[f64] {
        &self.0
    }
}
impl DerefMut for Scratch {
    fn deref_mut(&mut self) -> &mut [f64] {
        &mut self.0
    }
}

#[derive(Clone, Copy)]
enum Instr {
    Zero,
    Add([u32; 2]),
    Subtract([u32; 2]),
    Multiply([u32; 2]),
    Divide([u32; 2]),
    Copy([u32; 1]),
    SmoothMax([u32; 3]),
    SmoothMin([u32; 3]),
    Exp([u32; 1]),
    Logistic([u32; 1]),
    Ln([u32; 1]),
    Relax([u32; 3]),
    Volume([u32; 1]),
    Upwind([u32; 5]),
    Expm1([u32; 1]),
}

#[derive(Clone, Copy)]
enum FastInstr {
    Zero,
    Add([u8; 2]),
    Subtract([u8; 2]),
    Multiply([u8; 2]),
    Divide([u8; 2]),
    Copy([u8; 1]),
    SmoothMax([u8; 3]),
    SmoothMin([u8; 3]),
    Exp([u8; 1]),
    Logistic([u8; 1]),
    Ln([u8; 1]),
    Relax([u8; 3]),
    Volume([u8; 1]),
    Upwind([u8; 5]),
    Expm1([u8; 1]),
}

#[derive(Clone, Copy)]
enum HoistedOp {
    Zero,
    Add([u8; 2]),
    Subtract([u8; 2]),
    Multiply([u8; 2]),
    Divide([u8; 2]),
    SmoothMax([u8; 3]),
    SmoothMin([u8; 3]),
    SmoothMaxZero([u8; 2]),
    Exp([u8; 1]),
    Expm1([u8; 1]),
    Logistic([u8; 1]),
    Ln([u8; 1]),
    Relax([u8; 3]),
    Volume([u8; 1]),
    Neg([u8; 1]),
    MulAdd([u8; 3]),
    MulSubL([u8; 3]),
    MulSubR([u8; 3]),
    SubMul([u8; 3]),
    AddMul([u8; 3]),
    AddAdd([u8; 3]),
    SubSub([u8; 3]),
    MulMul([u8; 3]),
    VolDiv([u8; 2]),
    DivMul([u8; 3]),
    SubDiv([u8; 3]),
    DivSubL([u8; 3]),
    DivSubR([u8; 3]),
}

#[derive(Clone, Copy)]
struct FastGeneral {
    steps_start: u32,
    steps_end: u32,
    raw_steps_start: u32,
    raw_steps_end: u32,
    bwd_fast_start: u32,
    bwd_fast_end: u32,
    param_start: u32,
    param_end: u32,
    unknown_start: u32,
    unknown_end: u32,
    other_start: u32,
    other_end: u32,
    program: u16,
    output: u8,
    jac_output: u8,
    bwd_max_slot: u8,
    hoist_finite: bool,
}

#[derive(Clone, Copy)]
enum FastKind {
    Zero,
    Upwind5([u16; 5]),
    ReadUnknown(u16),
    ReadParameter(u16),
    General(u32),
}

#[derive(Clone, Copy)]
struct FastInstance {
    kind: FastKind,
    mode_var: u16,
    mode_val: u16,
}
impl FastInstance {
    #[inline(always)]
    fn holds(&self, modes: &[usize]) -> bool {
        self.mode_var == u16::MAX || modes[usize::from(self.mode_var)] == usize::from(self.mode_val)
    }
}

#[derive(Clone, Copy)]
enum FastTarget {
    ColumnUnit(u32),
    ColumnScaled(ColumnId),
    Row {
        index: u32,
        rectified: bool,
        algebraic: bool,
    },
}

#[derive(Clone, Copy)]
struct TransportSolute {
    inst: u32,
    col: u32,
    from_amt: u16,
    to_amt: u16,
}

#[derive(Clone, Copy)]
struct TransportSoluteJac {
    j_from_flow: u32,
    j_to_flow: u32,
    j_from_from_amt: u32,
    j_to_from_amt: u32,
    j_from_from_water: u32,
    j_to_from_water: u32,
    j_from_to_amt: u32,
    j_to_to_amt: u32,
    j_from_to_water: u32,
    j_to_to_water: u32,
}

#[derive(Clone, Copy)]
struct TransportBatch {
    flow: u16,
    from_water: u16,
    to_water: u16,
    mode_var: u16,
    mode_val: u16,
    water_col: u32,
    water_j_from_flow: u32,
    water_j_to_flow: u32,
    solutes_start: u32,
    solutes_end: u32,
}
impl TransportBatch {
    #[inline(always)]
    fn holds(&self, modes: &[usize]) -> bool {
        self.mode_var == u16::MAX || modes[usize::from(self.mode_var)] == usize::from(self.mode_val)
    }
}

#[derive(Clone, Copy)]
enum FastOp {
    Single(u32),
    Batch(u32),
}

#[derive(Clone, Copy)]
enum StageUnfusedOp {
    Batch(u32),
    CopyUnknownToCol(u16, u16),
    CopyParamToCol(u16, u16),
    AddUnknownToRow(u16, u16),
    AddParamToRow(u16, u16),
    Single(u32),
}

#[derive(Clone, Copy)]
enum QuadStore {
    Columns([u16; 4]),
    RowsUnrectified([u16; 4]),
    RowsRectified([u16; 4]),
    Mixed([FastTarget; 4]),
}

#[derive(Clone, Copy)]
enum PairStore {
    Columns([u16; 2]),
    RowsUnrectified([u16; 2]),
    RowsRectified([u16; 2]),
    Mixed([FastTarget; 2]),
}

#[derive(Clone, Copy)]
enum ResidualColOp {
    NegPos(u16, u16),
    PosNeg(u16, u16),
    Neg(u16),
    Pos(u16),
    General(u32),
}

#[derive(Clone, Copy)]
enum StageFusedOp {
    Batch(u32),
    Single(u32),
    ColNegPos(u32, u16, u16),
    ColPosNeg(u32, u16, u16),
    ColumnGeneral(u32),
}

#[derive(Clone, Copy)]
enum JacFastOp {
    Batch(u32),
    QuadRowPos { off: u32, entry_start: u32, n_unk: u8 },
    QuadRowNeg { off: u32, entry_start: u32, n_unk: u8 },
    QuadColNegPos { off: u32, entry_start: u32, n_unk: u8 },
    QuadColPosNeg { off: u32, entry_start: u32, n_unk: u8 },
    QuadColNeg { off: u32, entry_start: u32, n_unk: u8 },
    QuadColPos { off: u32, entry_start: u32, n_unk: u8 },
    QuadColGeneral(u32),
    ConstColNegPos(u32, u32),
    ConstColPosNeg(u32, u32),
    ConstRowPos(u32),
    ConstRowNeg(u32),
    Single(u32),
}

#[derive(Clone, Copy)]
struct FastQuad {
    steps_start: u32,
    steps_end: u32,
    raw_steps_start: u32,
    raw_steps_end: u32,
    bwd_fast_start: u32,
    bwd_fast_end: u32,
    param_slots_start: u32,
    param_slots_end: u32,
    param_indices_start: u32,
    unknown_slots_start: u32,
    unknown_slots_end: u32,
    unknown_indices_start: u32,
    other_slots_start: u32,
    other_slots_end: u32,
    other_bounds_start: u32,
    targets: [FastTarget; 4],
    store: QuadStore,
    jac_slope_offsets: [u32; 4],
    output: u8,
    jac_output: u8,
    bwd_max_slot: u8,
    pub_safe: bool,
    jac_safe: bool,
}

#[derive(Clone, Copy)]
struct FastPair {
    steps_start: u32,
    steps_end: u32,
    raw_steps_start: u32,
    raw_steps_end: u32,
    bwd_fast_start: u32,
    bwd_fast_end: u32,
    param_slots_start: u32,
    param_slots_end: u32,
    param_indices_start: u32,
    unknown_slots_start: u32,
    unknown_slots_end: u32,
    unknown_indices_start: u32,
    other_slots_start: u32,
    other_slots_end: u32,
    other_bounds_start: u32,
    targets: [FastTarget; 2],
    store: PairStore,
    jac_slope_offsets: [u32; 2],
    output: u8,
    jac_output: u8,
    bwd_max_slot: u8,
    pub_safe: bool,
    jac_safe: bool,
}

struct FastTape {
    instances: Vec<FastInstance>,
    targets: Vec<FastTarget>,
    has_validity: Vec<bool>,
    batches: Vec<TransportBatch>,
    batch_solutes: Vec<TransportSolute>,
    batch_solutes_jac: Vec<TransportSoluteJac>,
    ops: Vec<FastOp>,
    fused_prefix_cols: usize,
    fused_stage: bool,
    stage_quads: Vec<FastQuad>,
    stage_pairs: Vec<FastPair>,
    quad_param_slots: Vec<u8>,
    quad_param_indices: Vec<[u16; 4]>,
    quad_unknown_slots: Vec<u8>,
    quad_unknown_indices: Vec<[u16; 4]>,
    quad_other_slots: Vec<u8>,
    quad_other_bounds: Vec<[Bound; 4]>,
    pair_param_indices: Vec<[u16; 2]>,
    pair_unknown_indices: Vec<[u16; 2]>,
    pair_other_bounds: Vec<[Bound; 2]>,
    residual_col_ops: Vec<ResidualColOp>,
    stage_prefix_ops: Vec<StageUnfusedOp>,
    stage_fused_ops: Vec<StageFusedOp>,
    stage_unfused_ops: Vec<StageUnfusedOp>,
    jac_ops: Vec<JacFastOp>,
    in_pub_quad: Vec<bool>,
    jac_quad_offset: Vec<u32>,
    jac_quad_slopes_len: usize,
    col_term_ranges: Vec<Range<u32>>,
    generals: Vec<FastGeneral>,
    steps: Vec<(u8, FastInstr)>,
    jac_steps: Vec<(u8, FastInstr)>,
    hoisted_steps: Vec<(u8, HoistedOp)>,
    bwd_fast_steps: Vec<(u8, FastInstr)>,
    parameters: Vec<(u8, u16)>,
    unknowns: Vec<(u8, u16)>,
    judged_ops: Vec<u8>,
    judged_ranges: Vec<Range<u32>>,
}

#[derive(Debug)]
pub(crate) struct PublishedEval {
    pub(crate) algebraic: Vec<f64>,
    pub(crate) excursions: Vec<ValidityExcursion>,
}

#[derive(Clone, Copy)]
struct ColumnTerm {
    column: u32,
    row: u32,
    coefficient: f64,
}

#[derive(Clone, Copy)]
pub(crate) enum FlatColumn {
    UnitPair {
        a: u32,
        a_neg: bool,
        b: u32,
        b_neg: bool,
    },
    General {
        start: u32,
        end: u32,
    },
}

/// A read is split by where its value comes from, so a parameter or unknown is copied from the caller's slice with no
/// dispatch.
pub(crate) struct Tape {
    programs: Vec<Kernel>,
    instances: Vec<ReadRanges>,
    boundaries: Vec<(Kernel, ReadRanges)>,
    steps: Vec<(u32, Instr)>,
    parameters: Vec<(u32, u32)>,
    unknowns: Vec<(u32, u32)>,
    others: Vec<(u32, Bound)>,
    entries: Vec<u32>,
    entry_ranges: Vec<Range<u32>>,
    diagonals: Vec<u32>,
    longest: usize,
    parameters_needed: usize,
    unknowns_needed: usize,
    draws_needed: usize,
    factors_needed: usize,
    judged_total: usize,
    amounts_end: usize,
    memory_end: usize,
    contiguous_rows: bool,
    column_terms: Vec<ColumnTerm>,
    pub(crate) admissible: Vec<crate::AdmissibleSet>,
    pub(crate) flat_columns: Vec<FlatColumn>,
    pub(crate) flat_terms: Vec<(u32, i64)>,
    fast: Option<FastTape>,
}
struct Kernel {
    length: u32,
    steps: Range<u32>,
}
struct ReadRanges {
    parameters: Range<u32>,
    unknowns: Range<u32>,
    others: Range<u32>,
}
fn slot32(index: usize) -> u32 {
    u32::try_from(index).expect("a kernel fits in u32 slots")
}
fn range_u32(range: Range<usize>) -> Range<u32> {
    let start = u32::try_from(range.start).expect("tape offsets fit in u32");
    let end = u32::try_from(range.end).expect("tape offsets fit in u32");
    start..end
}
fn slice_range(range: &Range<u32>) -> Range<usize> {
    range.start as usize..range.end as usize
}
impl Tape {
    fn boundaries(layout: &Layout) -> impl Clone + Iterator<Item = (&Code, &Vec<Bound>)> {
        let guards = layout.guards.iter().map(|g| (&g.code, &g.inputs));
        guards.chain(layout.setters.iter().map(|s| (&s.code, &s.inputs)))
    }
    pub(crate) fn of(layout: &Layout) -> Self {
        let mut tape = Self {
            programs: Vec::with_capacity(layout.programs.len()),
            instances: Vec::with_capacity(layout.instances.len()),
            boundaries: Vec::with_capacity(layout.guards.len() + layout.setters.len()),
            steps: Vec::new(),
            parameters: Vec::new(),
            unknowns: Vec::new(),
            others: Vec::new(),
            entries: Vec::new(),
            entry_ranges: Vec::with_capacity(layout.instances.len()),
            diagonals: Vec::new(),
            longest: 0,
            parameters_needed: 0,
            unknowns_needed: 0,
            draws_needed: 0,
            factors_needed: 0,
            judged_total: 0,
            amounts_end: 0,
            memory_end: 0,
            contiguous_rows: false,
            column_terms: Vec::new(),
            admissible: layout.rows.iter().map(|row| row.admissible).collect(),
            flat_columns: Vec::with_capacity(layout.columns.len()),
            flat_terms: Vec::new(),
            fast: None,
        };
        for column in &layout.columns {
            let flat = match column.terms.as_slice() {
                [(a, ca @ (1 | -1)), (b, cb @ (1 | -1))] => FlatColumn::UnitPair {
                    a: u32::try_from(a.index()).expect("rows fit in u32"),
                    a_neg: *ca < 0,
                    b: u32::try_from(b.index()).expect("rows fit in u32"),
                    b_neg: *cb < 0,
                },
                terms => {
                    let start = u32::try_from(tape.flat_terms.len()).expect("terms fit in u32");
                    for &(row, coeff) in terms {
                        tape.flat_terms
                            .push((u32::try_from(row.index()).expect("rows fit in u32"), coeff));
                    }
                    let end = u32::try_from(tape.flat_terms.len()).expect("terms fit in u32");
                    FlatColumn::General { start, end }
                }
            };
            tape.flat_columns.push(flat);
        }
        for program in &layout.programs {
            let kernel = tape.lower(&program.code.ops);
            tape.programs.push(kernel);
        }
        let sparsity = &layout.sparsity;
        let entry = |row: usize, unknown: UnknownId| {
            let range = sparsity.offsets[row]..sparsity.offsets[row + 1];
            let found = sparsity.unknowns[range.clone()].binary_search(&unknown);
            let at =
                range.start + found.expect("the compiled sparsity holds every unknown a row's laws read");
            u32::try_from(at).expect("sparsity entries fit in u32")
        };
        for instance in &layout.instances {
            let start = tape.entries.len();
            for unknown in instance.inputs.iter().filter_map(Bound::unknown) {
                match instance.target {
                    Target::Column(column) => {
                        for &(row, _) in &layout.columns[column.index()].terms {
                            tape.entries.push(entry(row.index(), unknown));
                        }
                    }
                    Target::Row(row) => tape.entries.push(entry(row.index(), unknown)),
                }
            }
            tape.entry_ranges.push(range_u32(start..tape.entries.len()));
            let program = &layout.programs[instance.program.index()];
            tape.judged_total += program.code.judged.len();
            let reads = tape.bind(&program.code.ops, &instance.inputs);
            tape.instances.push(reads);
        }
        for (code, inputs) in Self::boundaries(layout) {
            let kernel = tape.lower(&code.ops);
            let reads = tape.bind(&code.ops, inputs);
            tape.boundaries.push((kernel, reads));
        }
        tape.diagonals = (layout.rows.iter().enumerate())
            .filter(|(_, row)| !matches!(row.kind, RowKind::Algebraic(_)))
            .map(|(at, row)| entry(at, row.unknown))
            .collect();
        tape.amounts_end = layout
            .rows
            .iter()
            .take_while(|row| matches!(row.kind, RowKind::Amount { .. }))
            .count();
        tape.memory_end = tape.amounts_end
            + layout.rows[tape.amounts_end..]
                .iter()
                .take_while(|row| matches!(row.kind, RowKind::Memory(_)))
                .count();
        tape.contiguous_rows = layout.rows[tape.memory_end..]
            .iter()
            .all(|row| matches!(row.kind, RowKind::Algebraic(_)));
        for (column, col) in layout.columns.iter().enumerate() {
            let column = u32::try_from(column).expect("columns fit in u32");
            for &(row, coefficient) in &col.terms {
                tape.column_terms.push(ColumnTerm {
                    column,
                    row: u32::try_from(row.index()).expect("rows fit in u32"),
                    coefficient: coefficient as f64,
                });
            }
        }
        tape.fast = tape.build_fast(layout);
        tape
    }
    fn build_fast(&self, layout: &Layout) -> Option<FastTape> {
        if self.longest > STACK_SLOTS
            || self.parameters_needed > usize::from(u16::MAX) + 1
            || self.unknowns_needed > usize::from(u16::MAX) + 1
            || layout.programs.len() > usize::from(u16::MAX) + 1
        {
            return None;
        }
        let mut steps = Vec::new();
        let mut jac_steps = Vec::new();
        let mut hoisted_steps = Vec::new();
        let mut program_fast = Vec::with_capacity(layout.programs.len());
        let mut program_alias = Vec::with_capacity(layout.programs.len());
        for program in &layout.programs {
            let ops = &program.code.ops;
            let mut alias = Vec::with_capacity(ops.len());
            let start = steps.len();
            for (at, op) in ops.iter().enumerate() {
                let at_u8 = at as u8;
                match *op {
                    Op::Input(_) => alias.push(at_u8),
                    Op::AsDimension([x]) => alias.push(alias[x]),
                    _ => {
                        alias.push(at_u8);
                        let instr = match *op {
                            Op::Zero(_) => FastInstr::Zero,
                            Op::Add([a, b]) => FastInstr::Add([alias[a], alias[b]]),
                            Op::Subtract([a, b]) | Op::Deviation([a, b]) => {
                                FastInstr::Subtract([alias[a], alias[b]])
                            }
                            Op::Multiply([a, b]) | Op::Scale([a, b]) | Op::ConductanceFlow([a, b]) => {
                                FastInstr::Multiply([alias[a], alias[b]])
                            }
                            Op::Divide([a, b]) => FastInstr::Divide([alias[a], alias[b]]),
                            Op::SmoothMax([a, b, w]) => FastInstr::SmoothMax([alias[a], alias[b], alias[w]]),
                            Op::SmoothMin([a, b, w]) => FastInstr::SmoothMin([alias[a], alias[b], alias[w]]),
                            Op::Exp([x]) => FastInstr::Exp([alias[x]]),
                            Op::Logistic([x]) => FastInstr::Logistic([alias[x]]),
                            Op::Ln([x]) => FastInstr::Ln([alias[x]]),
                            Op::Relax([a, b, c]) => FastInstr::Relax([alias[a], alias[b], alias[c]]),
                            Op::Volume([x]) => FastInstr::Volume([alias[x]]),
                            Op::Upwind([a, b, c, d, e]) => {
                                FastInstr::Upwind([alias[a], alias[b], alias[c], alias[d], alias[e]])
                            }
                            Op::Expm1([x]) => FastInstr::Expm1([alias[x]]),
                            Op::Input(_) | Op::AsDimension(_) => unreachable!(),
                        };
                        steps.push((at_u8, instr));
                    }
                }
            }
            let mut raw_max_use = vec![0_usize; ops.len()];
            raw_max_use[ops.len() - 1] = ops.len();
            for (at, op) in ops.iter().enumerate() {
                match *op {
                    Op::Input(_) | Op::Zero(_) => {}
                    Op::AsDimension([x])
                    | Op::Exp([x])
                    | Op::Expm1([x])
                    | Op::Logistic([x])
                    | Op::Ln([x])
                    | Op::Volume([x]) => raw_max_use[x] = at,
                    Op::Add([a, b])
                    | Op::Subtract([a, b])
                    | Op::Deviation([a, b])
                    | Op::Multiply([a, b])
                    | Op::Scale([a, b])
                    | Op::ConductanceFlow([a, b])
                    | Op::Divide([a, b]) => {
                        raw_max_use[a] = at;
                        raw_max_use[b] = at;
                    }
                    Op::SmoothMax([a, b, c]) | Op::SmoothMin([a, b, c]) | Op::Relax([a, b, c]) => {
                        raw_max_use[a] = at;
                        raw_max_use[b] = at;
                        raw_max_use[c] = at;
                    }
                    Op::Upwind(u) => {
                        for x in u {
                            raw_max_use[x] = at;
                        }
                    }
                }
            }
            let mut max_use = raw_max_use.clone();
            let mut jac_alias = Vec::with_capacity(ops.len());
            let jac_start = jac_steps.len();
            for (at, op) in ops.iter().enumerate() {
                let at_u8 = at as u8;
                match *op {
                    Op::Input(_) => jac_alias.push(at_u8),
                    Op::AsDimension([x]) => {
                        let target = jac_alias[x];
                        if max_use[usize::from(target)] == at && raw_max_use[at] > 0 {
                            jac_alias.push(target);
                            max_use[usize::from(target)] = raw_max_use[at];
                        } else {
                            jac_alias.push(at_u8);
                            jac_steps.push((at_u8, FastInstr::Copy([target])));
                        }
                    }
                    _ => {
                        jac_alias.push(at_u8);
                        let instr = match *op {
                            Op::Zero(_) => FastInstr::Zero,
                            Op::Add([a, b]) => FastInstr::Add([jac_alias[a], jac_alias[b]]),
                            Op::Subtract([a, b]) | Op::Deviation([a, b]) => {
                                FastInstr::Subtract([jac_alias[a], jac_alias[b]])
                            }
                            Op::Multiply([a, b]) | Op::Scale([a, b]) | Op::ConductanceFlow([a, b]) => {
                                FastInstr::Multiply([jac_alias[a], jac_alias[b]])
                            }
                            Op::Divide([a, b]) => FastInstr::Divide([jac_alias[a], jac_alias[b]]),
                            Op::SmoothMax([a, b, w]) => {
                                FastInstr::SmoothMax([jac_alias[a], jac_alias[b], jac_alias[w]])
                            }
                            Op::SmoothMin([a, b, w]) => {
                                FastInstr::SmoothMin([jac_alias[a], jac_alias[b], jac_alias[w]])
                            }
                            Op::Exp([x]) => FastInstr::Exp([jac_alias[x]]),
                            Op::Logistic([x]) => FastInstr::Logistic([jac_alias[x]]),
                            Op::Ln([x]) => FastInstr::Ln([jac_alias[x]]),
                            Op::Relax([a, b, c]) => {
                                FastInstr::Relax([jac_alias[a], jac_alias[b], jac_alias[c]])
                            }
                            Op::Volume([x]) => FastInstr::Volume([jac_alias[x]]),
                            Op::Upwind([a, b, c, d, e]) => FastInstr::Upwind([
                                jac_alias[a],
                                jac_alias[b],
                                jac_alias[c],
                                jac_alias[d],
                                jac_alias[e],
                            ]),
                            Op::Expm1([x]) => FastInstr::Expm1([jac_alias[x]]),
                            Op::Input(_) | Op::AsDimension(_) => unreachable!(),
                        };
                        jac_steps.push((at_u8, instr));
                    }
                }
            }
            let jac_output = *jac_alias.last().expect("a program has an output");
            let output = *alias.last().expect("a program has an output");
            let p_steps = &steps[start..steps.len()];
            let mut live = [false; STACK_SLOTS];
            live[usize::from(output)] = true;
            let mut has_upwind = false;
            for &(at, instr) in p_steps.iter().rev() {
                if !live[usize::from(at)] {
                    continue;
                }
                match instr {
                    FastInstr::Zero => {}
                    FastInstr::Add([a, b])
                    | FastInstr::Subtract([a, b])
                    | FastInstr::Multiply([a, b])
                    | FastInstr::Divide([a, b]) => {
                        live[usize::from(a)] = true;
                        live[usize::from(b)] = true;
                    }
                    FastInstr::SmoothMax([a, b, w])
                    | FastInstr::SmoothMin([a, b, w])
                    | FastInstr::Relax([a, b, w]) => {
                        live[usize::from(a)] = true;
                        live[usize::from(b)] = true;
                        live[usize::from(w)] = true;
                    }
                    FastInstr::Copy([x])
                    | FastInstr::Exp([x])
                    | FastInstr::Expm1([x])
                    | FastInstr::Logistic([x])
                    | FastInstr::Ln([x])
                    | FastInstr::Volume([x]) => {
                        live[usize::from(x)] = true;
                    }
                    FastInstr::Upwind(_) => {
                        has_upwind = true;
                    }
                }
            }
            let hoist_finite = !has_upwind && p_steps.iter().all(|&(at, _)| live[usize::from(at)]);
            let (hoisted_start, hoisted_end) = if hoist_finite {
                let h_start = hoisted_steps.len() as u32;
                let mut uses = [0_u16; STACK_SLOTS];
                let mut bump = |slot: u8| {
                    let entry = &mut uses[usize::from(slot)];
                    *entry = entry.saturating_add(1);
                };
                bump(output);
                for &(op, ..) in &program.code.judged {
                    bump(alias[op]);
                }
                for &(_, instr) in p_steps {
                    match instr {
                        FastInstr::Zero => {}
                        FastInstr::Add([a, b])
                        | FastInstr::Subtract([a, b])
                        | FastInstr::Multiply([a, b])
                        | FastInstr::Divide([a, b]) => {
                            bump(a);
                            bump(b);
                        }
                        FastInstr::SmoothMax([a, b, w])
                        | FastInstr::SmoothMin([a, b, w])
                        | FastInstr::Relax([a, b, w]) => {
                            bump(a);
                            bump(b);
                            bump(w);
                        }
                        FastInstr::Copy([x])
                        | FastInstr::Exp([x])
                        | FastInstr::Expm1([x])
                        | FastInstr::Logistic([x])
                        | FastInstr::Ln([x])
                        | FastInstr::Volume([x]) => {
                            bump(x);
                        }
                        FastInstr::Upwind(_) => unreachable!(),
                    }
                }
                let mut i = 0;
                while i < p_steps.len() {
                    let (s0, op0) = p_steps[i];
                    if i + 1 < p_steps.len() && uses[usize::from(s0)] == 1 {
                        let (s1, op1) = p_steps[i + 1];
                        let fused = match (op0, op1) {
                            (FastInstr::Zero, FastInstr::Subtract([a, b])) if a == s0 && b != s0 => {
                                Some(HoistedOp::Neg([b]))
                            }
                            (FastInstr::Zero, FastInstr::SmoothMax([a, b, w]))
                                if b == s0 && a != s0 && w != s0 =>
                            {
                                Some(HoistedOp::SmoothMaxZero([a, w]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Add([x, y])) if x == s0 && y != s0 => {
                                Some(HoistedOp::MulAdd([a, b, y]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Add([x, y])) if y == s0 && x != s0 => {
                                Some(HoistedOp::MulAdd([a, b, x]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Subtract([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::MulSubL([a, b, y]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Subtract([x, y]))
                                if y == s0 && x != s0 =>
                            {
                                Some(HoistedOp::MulSubR([a, b, x]))
                            }
                            (FastInstr::Subtract([a, b]), FastInstr::Multiply([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::SubMul([a, b, y]))
                            }
                            (FastInstr::Subtract([a, b]), FastInstr::Multiply([x, y]))
                                if y == s0 && x != s0 =>
                            {
                                Some(HoistedOp::SubMul([a, b, x]))
                            }
                            (FastInstr::Add([a, b]), FastInstr::Multiply([x, y])) if x == s0 && y != s0 => {
                                Some(HoistedOp::AddMul([a, b, y]))
                            }
                            (FastInstr::Add([a, b]), FastInstr::Multiply([x, y])) if y == s0 && x != s0 => {
                                Some(HoistedOp::AddMul([a, b, x]))
                            }
                            (FastInstr::Add([a, b]), FastInstr::Add([x, y])) if x == s0 && y != s0 => {
                                Some(HoistedOp::AddAdd([a, b, y]))
                            }
                            (FastInstr::Add([a, b]), FastInstr::Add([x, y])) if y == s0 && x != s0 => {
                                Some(HoistedOp::AddAdd([a, b, x]))
                            }
                            (FastInstr::Subtract([a, b]), FastInstr::Subtract([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::SubSub([a, b, y]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Multiply([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::MulMul([a, b, y]))
                            }
                            (FastInstr::Multiply([a, b]), FastInstr::Multiply([x, y]))
                                if y == s0 && x != s0 =>
                            {
                                Some(HoistedOp::MulMul([a, b, x]))
                            }
                            (FastInstr::Volume([w]), FastInstr::Divide([a, b])) if b == s0 && a != s0 => {
                                Some(HoistedOp::VolDiv([a, w]))
                            }
                            (FastInstr::Divide([a, b]), FastInstr::Multiply([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::DivMul([a, b, y]))
                            }
                            (FastInstr::Divide([a, b]), FastInstr::Multiply([x, y]))
                                if y == s0 && x != s0 =>
                            {
                                Some(HoistedOp::DivMul([a, b, x]))
                            }
                            (FastInstr::Subtract([a, b]), FastInstr::Divide([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::SubDiv([a, b, y]))
                            }
                            (FastInstr::Divide([a, b]), FastInstr::Subtract([x, y]))
                                if x == s0 && y != s0 =>
                            {
                                Some(HoistedOp::DivSubL([a, b, y]))
                            }
                            (FastInstr::Divide([a, b]), FastInstr::Subtract([x, y]))
                                if y == s0 && x != s0 =>
                            {
                                Some(HoistedOp::DivSubR([a, b, x]))
                            }
                            _ => None,
                        };
                        if let Some(op) = fused {
                            hoisted_steps.push((s1, op));
                            i += 2;
                            continue;
                        }
                    }
                    let op = match op0 {
                        FastInstr::Zero => HoistedOp::Zero,
                        FastInstr::Add(v) => HoistedOp::Add(v),
                        FastInstr::Subtract(v) => HoistedOp::Subtract(v),
                        FastInstr::Multiply(v) => HoistedOp::Multiply(v),
                        FastInstr::Divide(v) => HoistedOp::Divide(v),
                        FastInstr::SmoothMax(v) => HoistedOp::SmoothMax(v),
                        FastInstr::SmoothMin(v) => HoistedOp::SmoothMin(v),
                        FastInstr::Exp(v) => HoistedOp::Exp(v),
                        FastInstr::Expm1(v) => HoistedOp::Expm1(v),
                        FastInstr::Logistic(v) => HoistedOp::Logistic(v),
                        FastInstr::Ln(v) => HoistedOp::Ln(v),
                        FastInstr::Relax(v) => HoistedOp::Relax(v),
                        FastInstr::Volume(v) => HoistedOp::Volume(v),
                        FastInstr::Copy(_) | FastInstr::Upwind(_) => unreachable!(),
                    };
                    hoisted_steps.push((s0, op));
                    i += 1;
                }
                (h_start, hoisted_steps.len() as u32)
            } else {
                (start as u32, steps.len() as u32)
            };
            program_fast.push((
                start as u32,
                steps.len() as u32,
                jac_start as u32,
                jac_steps.len() as u32,
                hoisted_start,
                hoisted_end,
                output,
                jac_output,
                hoist_finite,
            ));
            program_alias.push(alias);
        }
        let mut instances = Vec::with_capacity(layout.instances.len());
        let mut generals = Vec::new();
        let mut parameters = Vec::new();
        let mut unknowns = Vec::new();
        let mut bwd_fast_steps = Vec::new();
        type BwdKey = (usize, Vec<u8>);
        let mut bwd_cache: BTreeMap<BwdKey, (u32, u32, u8)> = BTreeMap::new();
        let mut judged_ops = Vec::with_capacity(self.judged_total);
        let mut judged_ranges = if self.judged_total > 0 {
            Vec::with_capacity(layout.instances.len())
        } else {
            Vec::new()
        };
        for (at, instance) in layout.instances.iter().enumerate() {
            let (mode_var, mode_val) = match instance.mode {
                None => (u16::MAX, 0),
                Some((var, val)) => (u16::try_from(var).ok()?, u16::try_from(val).ok()?),
            };
            if mode_var == u16::MAX && instance.mode.is_some() {
                return None;
            }
            let pid = instance.program.index();
            let (
                fwd_start,
                fwd_end,
                jac_start,
                jac_end,
                run_start,
                run_end,
                output,
                jac_output,
                hoist_finite,
            ) = program_fast[pid];
            let alias = &program_alias[pid];
            let judged_start = judged_ops.len() as u32;
            for &(op, ..) in &layout.programs[pid].code.judged {
                judged_ops.push(alias[op]);
            }
            let judged_end = judged_ops.len() as u32;
            if self.judged_total > 0 {
                judged_ranges.push(judged_start..judged_end);
            }
            let reads = self.instance(at);
            let p_steps = &steps[fwd_start as usize..fwd_end as usize];
            let j_steps = &jac_steps[jac_start as usize..jac_end as usize];
            let kind = if judged_start == judged_end
                && reads.parameters.is_empty()
                && reads.unknowns.is_empty()
                && reads.others.is_empty()
                && matches!(p_steps, [(slot, FastInstr::Zero)] if *slot == output)
            {
                FastKind::Zero
            } else if judged_start == judged_end
                && reads.parameters.is_empty()
                && reads.others.is_empty()
                && reads.unknowns.len() == 5
                && matches!(p_steps, [(_, FastInstr::Upwind([0, 1, 2, 3, 4]))])
                && reads
                    .unknowns
                    .iter()
                    .enumerate()
                    .all(|(i, &(slot, _))| slot as usize == i)
                && output == p_steps[0].0
            {
                FastKind::Upwind5([
                    reads.unknowns[0].1 as u16,
                    reads.unknowns[1].1 as u16,
                    reads.unknowns[2].1 as u16,
                    reads.unknowns[3].1 as u16,
                    reads.unknowns[4].1 as u16,
                ])
            } else if judged_start == judged_end
                && p_steps.is_empty()
                && reads.others.is_empty()
                && reads.parameters.is_empty()
                && reads.unknowns.len() == 1
                && reads.unknowns[0].0 == u32::from(output)
            {
                FastKind::ReadUnknown(reads.unknowns[0].1 as u16)
            } else if judged_start == judged_end
                && p_steps.is_empty()
                && reads.others.is_empty()
                && reads.unknowns.is_empty()
                && reads.parameters.len() == 1
                && reads.parameters[0].0 == u32::from(output)
            {
                FastKind::ReadParameter(reads.parameters[0].1 as u16)
            } else {
                let param_start = parameters.len() as u32;
                for &(slot, index) in reads.parameters {
                    parameters.push((slot as u8, index as u16));
                }
                let param_end = parameters.len() as u32;
                let unknown_start = unknowns.len() as u32;
                let mut u_slots = Vec::with_capacity(reads.unknowns.len());
                for &(slot, index) in reads.unknowns {
                    let s = slot as u8;
                    u_slots.push(s);
                    unknowns.push((s, index as u16));
                }
                let unknown_end = unknowns.len() as u32;
                let (bwd_fast_start, bwd_fast_end, bwd_max_slot) =
                    *bwd_cache.entry((pid, u_slots.clone())).or_insert_with(|| {
                        let mut dep = [false; STACK_SLOTS];
                        let mut max_slot = jac_output;
                        for &u in &u_slots {
                            dep[usize::from(u)] = true;
                            max_slot = max_slot.max(u);
                        }
                        for &(slot, instr) in j_steps {
                            dep[usize::from(slot)] = fast_instr_depends(instr, &dep);
                        }
                        let mut live = [false; STACK_SLOTS];
                        live[usize::from(jac_output)] = true;
                        for &(slot, instr) in j_steps.iter().rev() {
                            if !live[usize::from(slot)] || !dep[usize::from(slot)] {
                                continue;
                            }
                            mark_fast_operands(instr, &mut live);
                        }
                        let bfs = bwd_fast_steps.len() as u32;
                        for &(slot, instr) in j_steps {
                            if live[usize::from(slot)] && dep[usize::from(slot)] {
                                max_slot = max_slot.max(slot).max(fast_instr_max_operand(instr));
                                bwd_fast_steps.push((slot, instr));
                            }
                        }
                        (bfs, bwd_fast_steps.len() as u32, max_slot)
                    });
                let other_range = &self.instances[at].others;
                let general_at = generals.len() as u32;
                generals.push(FastGeneral {
                    steps_start: run_start,
                    steps_end: run_end,
                    raw_steps_start: jac_start,
                    raw_steps_end: jac_end,
                    bwd_fast_start,
                    bwd_fast_end,
                    param_start,
                    param_end,
                    unknown_start,
                    unknown_end,
                    other_start: other_range.start,
                    other_end: other_range.end,
                    program: pid as u16,
                    output,
                    jac_output,
                    bwd_max_slot,
                    hoist_finite,
                });
                FastKind::General(general_at)
            };
            instances.push(FastInstance {
                kind,
                mode_var,
                mode_val,
            });
        }
        let mut targets = Vec::with_capacity(layout.instances.len());
        for instance in &layout.instances {
            let target = match instance.target {
                Target::Column(col) => {
                    if !instance.rectified && layout.columns[col.index()].reference_count == NonZeroU32::MIN {
                        FastTarget::ColumnUnit(col.index() as u32)
                    } else {
                        FastTarget::ColumnScaled(col)
                    }
                }
                Target::Row(row) => FastTarget::Row {
                    index: row.index() as u32,
                    rectified: instance.rectified,
                    algebraic: matches!(layout.rows[row.index()].kind, RowKind::Algebraic(_)),
                },
            };
            targets.push(target);
        }
        let unit_pair = |col_idx: usize| -> Option<(u16, u16, bool)> {
            let col = &layout.columns[col_idx];
            if col.reference_count != NonZeroU32::MIN {
                return None;
            }
            match col.terms.as_slice() {
                [(a, -1), (b, 1)] => Some((
                    u16::try_from(a.index()).ok()?,
                    u16::try_from(b.index()).ok()?,
                    false,
                )),
                [(a, 1), (b, -1)] => Some((
                    u16::try_from(b.index()).ok()?,
                    u16::try_from(a.index()).ok()?,
                    true,
                )),
                _ => None,
            }
        };
        let has_validity: Vec<bool> = layout
            .instances
            .iter()
            .map(|inst| !layout.programs[inst.program.index()].code.validity.is_empty())
            .collect();
        let mut batches = Vec::new();
        let mut batch_solutes = Vec::new();
        let mut batch_solutes_jac = Vec::new();
        let mut ops = Vec::with_capacity(layout.instances.len());
        let mut at = 0;
        while at < layout.instances.len() {
            let inst = instances[at];
            let no_judged =
                |idx: usize| self.judged_total == 0 || judged_ranges[idx].start == judged_ranges[idx].end;
            if !layout.instances[at].rectified
                && !has_validity[at]
                && no_judged(at)
                && let FastKind::ReadUnknown(flow) = inst.kind
                && let Target::Column(water_col) = layout.instances[at].target
                && let Some((from_water, to_water, water_swapped)) = unit_pair(water_col.index())
                && self.entries(at).len() == 2
            {
                let (b_mvar, b_mval) = (inst.mode_var, inst.mode_val);
                let solutes_start = batch_solutes.len() as u32;
                let mut next = at + 1;
                while next < layout.instances.len() {
                    let s_inst = instances[next];
                    if s_inst.mode_var == b_mvar
                        && s_inst.mode_val == b_mval
                        && !layout.instances[next].rectified
                        && !has_validity[next]
                        && no_judged(next)
                        && let FastKind::Upwind5([f, fa, fw, ta, tw]) = s_inst.kind
                        && f == flow
                        && fw == from_water
                        && tw == to_water
                        && let Target::Column(col) = layout.instances[next].target
                        && let Some((r_from, r_to, swapped)) = unit_pair(col.index())
                        && r_from == fa
                        && r_to == ta
                        && self.entries(next).len() == 10
                    {
                        let e = self.entries(next);
                        let pair = |k: usize| {
                            if swapped {
                                (e[2 * k + 1], e[2 * k])
                            } else {
                                (e[2 * k], e[2 * k + 1])
                            }
                        };
                        let (j_from_flow, j_to_flow) = pair(0);
                        let (j_from_from_amt, j_to_from_amt) = pair(1);
                        let (j_from_from_water, j_to_from_water) = pair(2);
                        let (j_from_to_amt, j_to_to_amt) = pair(3);
                        let (j_from_to_water, j_to_to_water) = pair(4);
                        batch_solutes.push(TransportSolute {
                            inst: next as u32,
                            col: col.index() as u32,
                            from_amt: fa,
                            to_amt: ta,
                        });
                        batch_solutes_jac.push(TransportSoluteJac {
                            j_from_flow,
                            j_to_flow,
                            j_from_from_amt,
                            j_to_from_amt,
                            j_from_from_water,
                            j_to_from_water,
                            j_from_to_amt,
                            j_to_to_amt,
                            j_from_to_water,
                            j_to_to_water,
                        });
                        next += 1;
                    } else {
                        break;
                    }
                }
                let solutes_end = batch_solutes.len() as u32;
                if solutes_end > solutes_start {
                    let we = self.entries(at);
                    let (water_j_from_flow, water_j_to_flow) = if water_swapped {
                        (we[1], we[0])
                    } else {
                        (we[0], we[1])
                    };
                    let batch_at = batches.len() as u32;
                    batches.push(TransportBatch {
                        flow,
                        from_water,
                        to_water,
                        mode_var: b_mvar,
                        mode_val: b_mval,
                        water_col: water_col.index() as u32,
                        water_j_from_flow,
                        water_j_to_flow,
                        solutes_start,
                        solutes_end,
                    });
                    ops.push(FastOp::Batch(batch_at));
                    at = next;
                    continue;
                }
            }
            ops.push(FastOp::Single(at as u32));
            at += 1;
        }
        let mut col_term_ranges = vec![0_u32..0_u32; layout.columns.len()];
        let mut term_at = 0_u32;
        for (col, range) in col_term_ranges.iter_mut().enumerate() {
            let start = term_at;
            while (term_at as usize) < self.column_terms.len()
                && self.column_terms[term_at as usize].column as usize == col
            {
                term_at += 1;
            }
            *range = start..term_at;
        }
        let mut residual_col_ops = Vec::with_capacity(layout.columns.len());
        for (col_idx, col) in layout.columns.iter().enumerate() {
            let op = match *col.terms.as_slice() {
                [(r0, -1), (r1, 1)]
                    if u16::try_from(r0.index()).is_ok() && u16::try_from(r1.index()).is_ok() =>
                {
                    ResidualColOp::NegPos(r0.index() as u16, r1.index() as u16)
                }
                [(r0, 1), (r1, -1)]
                    if u16::try_from(r0.index()).is_ok() && u16::try_from(r1.index()).is_ok() =>
                {
                    ResidualColOp::PosNeg(r0.index() as u16, r1.index() as u16)
                }
                [(r0, -1)] if u16::try_from(r0.index()).is_ok() => ResidualColOp::Neg(r0.index() as u16),
                [(r0, 1)] if u16::try_from(r0.index()).is_ok() => ResidualColOp::Pos(r0.index() as u16),
                _ => ResidualColOp::General(col_idx as u32),
            };
            residual_col_ops.push(op);
        }
        let fused_start_op = ops
            .iter()
            .position(|&op| matches!(op, FastOp::Batch(b) if batches[b as usize].mode_var == u16::MAX))
            .unwrap_or(ops.len());
        let mut fused_stage = false;
        let mut fused_prefix_cols = 0;
        if self.contiguous_rows && fused_start_op < ops.len() {
            let first_batch = match ops[fused_start_op] {
                FastOp::Batch(b) => batches[b as usize],
                FastOp::Single(_) => unreachable!(),
            };
            let first_col = first_batch.water_col as usize;
            let mut next_col = first_col;
            let mut ok = true;
            for &op in &ops[fused_start_op..] {
                match op {
                    FastOp::Batch(b) => {
                        let batch = batches[b as usize];
                        if batch.mode_var != u16::MAX || batch.water_col as usize != next_col {
                            ok = false;
                            break;
                        }
                        next_col += 1;
                        for s in &batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize] {
                            if s.col as usize != next_col {
                                ok = false;
                                break;
                            }
                            next_col += 1;
                        }
                        if !ok {
                            break;
                        }
                    }
                    FastOp::Single(idx) => {
                        let inst = instances[idx as usize];
                        if inst.mode_var != u16::MAX {
                            ok = false;
                            break;
                        }
                        match layout.instances[idx as usize].target {
                            Target::Column(col) if col.index() == next_col => {
                                next_col += 1;
                            }
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
            }
            if ok && next_col == layout.columns.len() {
                let prefix_ok = ops[..fused_start_op].iter().all(|&op| match op {
                    FastOp::Single(idx) => match layout.instances[idx as usize].target {
                        Target::Column(col) => col.index() < first_col,
                        Target::Row(_) => true,
                    },
                    FastOp::Batch(b) => {
                        let batch = batches[b as usize];
                        (batch.water_col as usize) < first_col
                            && batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize]
                                .iter()
                                .all(|s| (s.col as usize) < first_col)
                    }
                });
                if prefix_ok {
                    fused_prefix_cols = first_col;
                    fused_stage = true;
                }
            }
        }
        let mut col_writers = vec![0_u32; layout.columns.len()];
        let mut row_writers = vec![0_u32; layout.rows.len()];
        for &target in &targets {
            match target {
                FastTarget::ColumnUnit(col) => col_writers[col as usize] += 1,
                FastTarget::ColumnScaled(col) => col_writers[col.index()] += 1,
                FastTarget::Row { index, .. } => row_writers[index as usize] += 1,
            }
        }
        type QuadKey = (u16, Vec<u8>, Vec<u8>, Vec<u8>);
        let mut quad_buckets: BTreeMap<QuadKey, Vec<usize>> = BTreeMap::new();
        for &op in &ops {
            let FastOp::Single(at_u32) = op else { continue };
            let at = at_u32 as usize;
            let inst = instances[at];
            if inst.mode_var != u16::MAX {
                continue;
            }
            let FastKind::General(gi) = inst.kind else {
                continue;
            };
            let g = generals[gi as usize];
            if !g.hoist_finite {
                continue;
            }
            let disjoint = match targets[at] {
                FastTarget::ColumnUnit(col) => col_writers[col as usize] == 1,
                FastTarget::ColumnScaled(col) => col_writers[col.index()] == 1,
                FastTarget::Row { index, .. } => row_writers[index as usize] == 1,
            };
            if !disjoint {
                continue;
            }
            let p_slots: Vec<u8> = parameters[g.param_start as usize..g.param_end as usize]
                .iter()
                .map(|&(slot, _)| slot)
                .collect();
            let u_slots: Vec<u8> = unknowns[g.unknown_start as usize..g.unknown_end as usize]
                .iter()
                .map(|&(slot, _)| slot)
                .collect();
            let o_slots: Vec<u8> = self.others[g.other_start as usize..g.other_end as usize]
                .iter()
                .map(|&(slot, _)| slot as u8)
                .collect();
            quad_buckets
                .entry((g.program, p_slots, u_slots, o_slots))
                .or_default()
                .push(at);
        }
        let mut stage_quads = Vec::new();
        let mut stage_pairs = Vec::new();
        let mut quad_param_slots = Vec::new();
        let mut quad_param_indices = Vec::new();
        let mut quad_unknown_slots = Vec::new();
        let mut quad_unknown_indices = Vec::new();
        let mut quad_other_slots = Vec::new();
        let mut quad_other_bounds = Vec::new();
        let mut pair_param_indices = Vec::new();
        let mut pair_unknown_indices = Vec::new();
        let mut pair_other_bounds = Vec::new();
        let mut in_stage_quad = vec![false; layout.instances.len()];
        let mut in_pub_quad = vec![false; layout.instances.len()];
        let mut jac_quad_offset = vec![u32::MAX; layout.instances.len()];
        let mut jac_quad_slopes_len = 0_usize;
        for ((_, p_slots, u_slots, o_slots), bucket) in quad_buckets {
            let (chunks, rem) = bucket.as_chunks::<4>();
            let pair = (rem.len() >= 2).then(|| [rem[0], rem[1]]);
            if chunks.is_empty() && pair.is_none() {
                continue;
            }
            let param_slots_start = quad_param_slots.len() as u32;
            quad_param_slots.extend_from_slice(&p_slots);
            let param_slots_end = quad_param_slots.len() as u32;
            let unknown_slots_start = quad_unknown_slots.len() as u32;
            quad_unknown_slots.extend_from_slice(&u_slots);
            let unknown_slots_end = quad_unknown_slots.len() as u32;
            let other_slots_start = quad_other_slots.len() as u32;
            quad_other_slots.extend_from_slice(&o_slots);
            let other_slots_end = quad_other_slots.len() as u32;
            for &[a0, a1, a2, a3] in chunks {
                let gs = [a0, a1, a2, a3].map(|at| match instances[at].kind {
                    FastKind::General(gi) => generals[gi as usize],
                    _ => unreachable!(),
                });
                let param_indices_start = quad_param_indices.len() as u32;
                for k in 0..p_slots.len() {
                    quad_param_indices.push([
                        parameters[gs[0].param_start as usize + k].1,
                        parameters[gs[1].param_start as usize + k].1,
                        parameters[gs[2].param_start as usize + k].1,
                        parameters[gs[3].param_start as usize + k].1,
                    ]);
                }
                let unknown_indices_start = quad_unknown_indices.len() as u32;
                for k in 0..u_slots.len() {
                    quad_unknown_indices.push([
                        unknowns[gs[0].unknown_start as usize + k].1,
                        unknowns[gs[1].unknown_start as usize + k].1,
                        unknowns[gs[2].unknown_start as usize + k].1,
                        unknowns[gs[3].unknown_start as usize + k].1,
                    ]);
                }
                let other_bounds_start = quad_other_bounds.len() as u32;
                for k in 0..o_slots.len() {
                    quad_other_bounds.push([
                        self.others[gs[0].other_start as usize + k].1,
                        self.others[gs[1].other_start as usize + k].1,
                        self.others[gs[2].other_start as usize + k].1,
                        self.others[gs[3].other_start as usize + k].1,
                    ]);
                }
                let pub_safe = [a0, a1, a2, a3].iter().all(|&at| {
                    !has_validity[at]
                        && (self.judged_total == 0 || judged_ranges[at].start == judged_ranges[at].end)
                });
                let q_targets = [targets[a0], targets[a1], targets[a2], targets[a3]];
                let q_store = match q_targets {
                    [
                        FastTarget::ColumnUnit(c0),
                        FastTarget::ColumnUnit(c1),
                        FastTarget::ColumnUnit(c2),
                        FastTarget::ColumnUnit(c3),
                    ] if [c0, c1, c2, c3].into_iter().all(|c| u16::try_from(c).is_ok()) => {
                        QuadStore::Columns([c0 as u16, c1 as u16, c2 as u16, c3 as u16])
                    }
                    [
                        FastTarget::Row {
                            index: r0,
                            rectified: false,
                            ..
                        },
                        FastTarget::Row {
                            index: r1,
                            rectified: false,
                            ..
                        },
                        FastTarget::Row {
                            index: r2,
                            rectified: false,
                            ..
                        },
                        FastTarget::Row {
                            index: r3,
                            rectified: false,
                            ..
                        },
                    ] if [r0, r1, r2, r3].into_iter().all(|r| u16::try_from(r).is_ok()) => {
                        QuadStore::RowsUnrectified([r0 as u16, r1 as u16, r2 as u16, r3 as u16])
                    }
                    [
                        FastTarget::Row {
                            index: r0,
                            rectified: true,
                            ..
                        },
                        FastTarget::Row {
                            index: r1,
                            rectified: true,
                            ..
                        },
                        FastTarget::Row {
                            index: r2,
                            rectified: true,
                            ..
                        },
                        FastTarget::Row {
                            index: r3,
                            rectified: true,
                            ..
                        },
                    ] if [r0, r1, r2, r3].into_iter().all(|r| u16::try_from(r).is_ok()) => {
                        QuadStore::RowsRectified([r0 as u16, r1 as u16, r2 as u16, r3 as u16])
                    }
                    _ => QuadStore::Mixed(q_targets),
                };
                let jac_safe = !u_slots.is_empty()
                    && q_targets
                        .iter()
                        .all(|t| !matches!(t, FastTarget::ColumnScaled(_)));
                let mut jac_slope_offsets = [u32::MAX; 4];
                if jac_safe {
                    for (lane, &at) in [a0, a1, a2, a3].iter().enumerate() {
                        let off = jac_quad_slopes_len as u32;
                        jac_slope_offsets[lane] = off;
                        jac_quad_offset[at] = off;
                        jac_quad_slopes_len += u_slots.len();
                    }
                }
                for &at in &[a0, a1, a2, a3] {
                    in_stage_quad[at] = true;
                    if pub_safe {
                        in_pub_quad[at] = true;
                    }
                }
                stage_quads.push(FastQuad {
                    steps_start: gs[0].steps_start,
                    steps_end: gs[0].steps_end,
                    raw_steps_start: gs[0].raw_steps_start,
                    raw_steps_end: gs[0].raw_steps_end,
                    bwd_fast_start: gs[0].bwd_fast_start,
                    bwd_fast_end: gs[0].bwd_fast_end,
                    param_slots_start,
                    param_slots_end,
                    param_indices_start,
                    unknown_slots_start,
                    unknown_slots_end,
                    unknown_indices_start,
                    other_slots_start,
                    other_slots_end,
                    other_bounds_start,
                    targets: q_targets,
                    store: q_store,
                    jac_slope_offsets,
                    output: gs[0].output,
                    jac_output: gs[0].jac_output,
                    bwd_max_slot: gs[0].bwd_max_slot,
                    pub_safe,
                    jac_safe,
                });
            }
            if let Some([a0, a1]) = pair {
                let gs = [a0, a1].map(|at| match instances[at].kind {
                    FastKind::General(gi) => generals[gi as usize],
                    _ => unreachable!(),
                });
                let param_indices_start = pair_param_indices.len() as u32;
                for k in 0..p_slots.len() {
                    pair_param_indices.push([
                        parameters[gs[0].param_start as usize + k].1,
                        parameters[gs[1].param_start as usize + k].1,
                    ]);
                }
                let unknown_indices_start = pair_unknown_indices.len() as u32;
                for k in 0..u_slots.len() {
                    pair_unknown_indices.push([
                        unknowns[gs[0].unknown_start as usize + k].1,
                        unknowns[gs[1].unknown_start as usize + k].1,
                    ]);
                }
                let other_bounds_start = pair_other_bounds.len() as u32;
                for k in 0..o_slots.len() {
                    pair_other_bounds.push([
                        self.others[gs[0].other_start as usize + k].1,
                        self.others[gs[1].other_start as usize + k].1,
                    ]);
                }
                let pub_safe = [a0, a1].iter().all(|&at| {
                    !has_validity[at]
                        && (self.judged_total == 0 || judged_ranges[at].start == judged_ranges[at].end)
                });
                let p_targets = [targets[a0], targets[a1]];
                let p_store = match p_targets {
                    [FastTarget::ColumnUnit(c0), FastTarget::ColumnUnit(c1)]
                        if u16::try_from(c0).is_ok() && u16::try_from(c1).is_ok() =>
                    {
                        PairStore::Columns([c0 as u16, c1 as u16])
                    }
                    [
                        FastTarget::Row {
                            index: r0,
                            rectified: false,
                            ..
                        },
                        FastTarget::Row {
                            index: r1,
                            rectified: false,
                            ..
                        },
                    ] if u16::try_from(r0).is_ok() && u16::try_from(r1).is_ok() => {
                        PairStore::RowsUnrectified([r0 as u16, r1 as u16])
                    }
                    [
                        FastTarget::Row {
                            index: r0,
                            rectified: true,
                            ..
                        },
                        FastTarget::Row {
                            index: r1,
                            rectified: true,
                            ..
                        },
                    ] if u16::try_from(r0).is_ok() && u16::try_from(r1).is_ok() => {
                        PairStore::RowsRectified([r0 as u16, r1 as u16])
                    }
                    _ => PairStore::Mixed(p_targets),
                };
                let jac_safe = !u_slots.is_empty()
                    && p_targets
                        .iter()
                        .all(|t| !matches!(t, FastTarget::ColumnScaled(_)));
                let mut jac_slope_offsets = [u32::MAX; 2];
                if jac_safe {
                    for (lane, &at) in [a0, a1].iter().enumerate() {
                        let off = jac_quad_slopes_len as u32;
                        jac_slope_offsets[lane] = off;
                        jac_quad_offset[at] = off;
                        jac_quad_slopes_len += u_slots.len();
                    }
                }
                for &at in &[a0, a1] {
                    in_stage_quad[at] = true;
                    if pub_safe {
                        in_pub_quad[at] = true;
                    }
                }
                stage_pairs.push(FastPair {
                    steps_start: gs[0].steps_start,
                    steps_end: gs[0].steps_end,
                    raw_steps_start: gs[0].raw_steps_start,
                    raw_steps_end: gs[0].raw_steps_end,
                    bwd_fast_start: gs[0].bwd_fast_start,
                    bwd_fast_end: gs[0].bwd_fast_end,
                    param_slots_start,
                    param_slots_end,
                    param_indices_start,
                    unknown_slots_start,
                    unknown_slots_end,
                    unknown_indices_start,
                    other_slots_start,
                    other_slots_end,
                    other_bounds_start,
                    targets: p_targets,
                    store: p_store,
                    jac_slope_offsets,
                    output: gs[0].output,
                    jac_output: gs[0].jac_output,
                    bwd_max_slot: gs[0].bwd_max_slot,
                    pub_safe,
                    jac_safe,
                });
            }
        }
        let lower_unfused_op = |op: FastOp, out: &mut Vec<StageUnfusedOp>| match op {
            FastOp::Batch(b) => out.push(StageUnfusedOp::Batch(b)),
            FastOp::Single(at_u32) => {
                let at = at_u32 as usize;
                if in_stage_quad[at] {
                    return;
                }
                let inst = instances[at];
                match inst.kind {
                    FastKind::Zero => match targets[at] {
                        FastTarget::ColumnUnit(col) if col_writers[col as usize] == 1 => {}
                        FastTarget::Row { .. } => {}
                        _ => out.push(StageUnfusedOp::Single(at_u32)),
                    },
                    FastKind::ReadUnknown(u) if inst.mode_var == u16::MAX => match targets[at] {
                        FastTarget::ColumnUnit(col) if u16::try_from(col).is_ok() => {
                            out.push(StageUnfusedOp::CopyUnknownToCol(u, col as u16));
                        }
                        FastTarget::Row {
                            index,
                            rectified: false,
                            ..
                        } if u16::try_from(index).is_ok() => {
                            out.push(StageUnfusedOp::AddUnknownToRow(u, index as u16));
                        }
                        _ => out.push(StageUnfusedOp::Single(at_u32)),
                    },
                    FastKind::ReadParameter(p) if inst.mode_var == u16::MAX => match targets[at] {
                        FastTarget::ColumnUnit(col) if u16::try_from(col).is_ok() => {
                            out.push(StageUnfusedOp::CopyParamToCol(p, col as u16));
                        }
                        FastTarget::Row {
                            index,
                            rectified: false,
                            ..
                        } if u16::try_from(index).is_ok() => {
                            out.push(StageUnfusedOp::AddParamToRow(p, index as u16));
                        }
                        _ => out.push(StageUnfusedOp::Single(at_u32)),
                    },
                    _ => out.push(StageUnfusedOp::Single(at_u32)),
                }
            }
        };
        let mut stage_prefix_ops = Vec::new();
        let mut stage_fused_ops = Vec::new();
        let mut stage_unfused_ops = Vec::new();
        if fused_stage {
            for &op in &ops[..fused_start_op] {
                lower_unfused_op(op, &mut stage_prefix_ops);
            }
            for &op in &ops[fused_start_op..] {
                match op {
                    FastOp::Batch(b) => stage_fused_ops.push(StageFusedOp::Batch(b)),
                    FastOp::Single(at) => {
                        if in_stage_quad[at as usize] {
                            let col = match targets[at as usize] {
                                FastTarget::ColumnUnit(col) => col,
                                FastTarget::ColumnScaled(col) => col.index() as u32,
                                FastTarget::Row { .. } => unreachable!(),
                            };
                            let fop = match residual_col_ops[col as usize] {
                                ResidualColOp::NegPos(a, b) => StageFusedOp::ColNegPos(col, a, b),
                                ResidualColOp::PosNeg(a, b) => StageFusedOp::ColPosNeg(col, a, b),
                                _ => StageFusedOp::ColumnGeneral(col),
                            };
                            stage_fused_ops.push(fop);
                        } else {
                            stage_fused_ops.push(StageFusedOp::Single(at));
                        }
                    }
                }
            }
        } else {
            for &op in &ops {
                lower_unfused_op(op, &mut stage_unfused_ops);
            }
        }
        let mut jac_ops = Vec::with_capacity(ops.len());
        for &op in &ops {
            match op {
                FastOp::Batch(b) => jac_ops.push(JacFastOp::Batch(b)),
                FastOp::Single(at_u32) => {
                    let at = at_u32 as usize;
                    let inst = instances[at];
                    let q_off = jac_quad_offset[at];
                    if q_off != u32::MAX {
                        let n_unk_u32 = match inst.kind {
                            FastKind::General(gi) => {
                                let g = generals[gi as usize];
                                g.unknown_end - g.unknown_start
                            }
                            _ => unreachable!(),
                        };
                        if let Ok(n_unk) = u8::try_from(n_unk_u32) {
                            let entry_start = self.entry_ranges[at].start;
                            let jop = match targets[at] {
                                FastTarget::Row { algebraic: true, .. } => JacFastOp::QuadRowPos {
                                    off: q_off,
                                    entry_start,
                                    n_unk,
                                },
                                FastTarget::Row { algebraic: false, .. } => JacFastOp::QuadRowNeg {
                                    off: q_off,
                                    entry_start,
                                    n_unk,
                                },
                                FastTarget::ColumnUnit(col) => match residual_col_ops[col as usize] {
                                    ResidualColOp::NegPos(..) => JacFastOp::QuadColNegPos {
                                        off: q_off,
                                        entry_start,
                                        n_unk,
                                    },
                                    ResidualColOp::PosNeg(..) => JacFastOp::QuadColPosNeg {
                                        off: q_off,
                                        entry_start,
                                        n_unk,
                                    },
                                    ResidualColOp::Neg(..) => JacFastOp::QuadColNeg {
                                        off: q_off,
                                        entry_start,
                                        n_unk,
                                    },
                                    ResidualColOp::Pos(..) => JacFastOp::QuadColPos {
                                        off: q_off,
                                        entry_start,
                                        n_unk,
                                    },
                                    ResidualColOp::General(_) => JacFastOp::QuadColGeneral(at_u32),
                                },
                                FastTarget::ColumnScaled(_) => unreachable!(),
                            };
                            jac_ops.push(jop);
                        } else {
                            jac_ops.push(JacFastOp::QuadColGeneral(at_u32));
                        }
                        continue;
                    }
                    match inst.kind {
                        FastKind::Zero | FastKind::ReadParameter(_) => {}
                        FastKind::ReadUnknown(_) if inst.mode_var == u16::MAX => {
                            let entries = self.entries(at);
                            match targets[at] {
                                FastTarget::Row {
                                    rectified: false,
                                    algebraic,
                                    ..
                                } if entries.len() == 1 => {
                                    jac_ops.push(if algebraic {
                                        JacFastOp::ConstRowPos(entries[0])
                                    } else {
                                        JacFastOp::ConstRowNeg(entries[0])
                                    });
                                }
                                FastTarget::ColumnUnit(col) if entries.len() == 2 => {
                                    match residual_col_ops[col as usize] {
                                        ResidualColOp::NegPos(..) => {
                                            jac_ops.push(JacFastOp::ConstColNegPos(entries[0], entries[1]));
                                        }
                                        ResidualColOp::PosNeg(..) => {
                                            jac_ops.push(JacFastOp::ConstColPosNeg(entries[0], entries[1]));
                                        }
                                        _ => jac_ops.push(JacFastOp::Single(at_u32)),
                                    }
                                }
                                _ => jac_ops.push(JacFastOp::Single(at_u32)),
                            }
                        }
                        _ => jac_ops.push(JacFastOp::Single(at_u32)),
                    }
                }
            }
        }
        Some(FastTape {
            instances,
            targets,
            has_validity,
            batches,
            batch_solutes,
            batch_solutes_jac,
            ops,
            fused_prefix_cols,
            fused_stage,
            stage_quads,
            stage_pairs,
            quad_param_slots,
            quad_param_indices,
            quad_unknown_slots,
            quad_unknown_indices,
            quad_other_slots,
            quad_other_bounds,
            pair_param_indices,
            pair_unknown_indices,
            pair_other_bounds,
            residual_col_ops,
            stage_prefix_ops,
            stage_fused_ops,
            stage_unfused_ops,
            jac_ops,
            in_pub_quad,
            jac_quad_offset,
            jac_quad_slopes_len,
            col_term_ranges,
            generals,
            steps,
            jac_steps,
            hoisted_steps,
            bwd_fast_steps,
            parameters,
            unknowns,
            judged_ops,
            judged_ranges,
        })
    }
    pub(crate) fn clean_fixed(&self, parameters: &[f64], draws: &[f64]) -> bool {
        parameters.len() >= self.parameters_needed
            && draws.len() >= self.draws_needed
            && all_finite(parameters)
            && all_finite(draws)
    }
    #[inline]
    pub(crate) fn clean_factors(&self, factors: &[f64], unknowns_len: usize) -> bool {
        unknowns_len >= self.unknowns_needed && factors.len() >= self.factors_needed && all_finite(factors)
    }
    fn clean_inputs(&self, inputs: &Inputs<'_>) -> bool {
        self.clean_fixed(inputs.parameters, inputs.draws)
            && self.clean_factors(inputs.factors, inputs.unknowns.len())
            && all_finite(inputs.unknowns)
    }
    fn lower(&mut self, ops: &[Op]) -> Kernel {
        let start = self.steps.len();
        for (at, op) in ops.iter().enumerate() {
            let instr = match *op {
                Op::Input(_) => continue,
                Op::Zero(_) => Instr::Zero,
                Op::Add([a, b]) => Instr::Add([slot32(a), slot32(b)]),
                Op::Subtract([a, b]) | Op::Deviation([a, b]) => Instr::Subtract([slot32(a), slot32(b)]),
                Op::Multiply([a, b]) | Op::Scale([a, b]) | Op::ConductanceFlow([a, b]) => {
                    Instr::Multiply([slot32(a), slot32(b)])
                }
                Op::Divide([a, b]) => Instr::Divide([slot32(a), slot32(b)]),
                Op::AsDimension([x]) => Instr::Copy([slot32(x)]),
                Op::SmoothMax([a, b, w]) => Instr::SmoothMax([slot32(a), slot32(b), slot32(w)]),
                Op::SmoothMin([a, b, w]) => Instr::SmoothMin([slot32(a), slot32(b), slot32(w)]),
                Op::Exp([x]) => Instr::Exp([slot32(x)]),
                Op::Logistic([x]) => Instr::Logistic([slot32(x)]),
                Op::Ln([x]) => Instr::Ln([slot32(x)]),
                Op::Relax([a, b, c]) => Instr::Relax([slot32(a), slot32(b), slot32(c)]),
                Op::Volume([x]) => Instr::Volume([slot32(x)]),
                Op::Upwind([a, b, c, d, e]) => {
                    Instr::Upwind([slot32(a), slot32(b), slot32(c), slot32(d), slot32(e)])
                }
                Op::Expm1([x]) => Instr::Expm1([slot32(x)]),
            };
            self.steps.push((slot32(at), instr));
        }
        self.longest = self.longest.max(ops.len());
        Kernel {
            length: slot32(ops.len()),
            steps: range_u32(start..self.steps.len()),
        }
    }
    fn bind(&mut self, ops: &[Op], inputs: &[Bound]) -> ReadRanges {
        let (parameters, unknowns, others) = (self.parameters.len(), self.unknowns.len(), self.others.len());
        let mut bounds = inputs.iter();
        for (at, _) in (ops.iter().enumerate()).filter(|(_, op)| matches!(op, Op::Input(_))) {
            let at = slot32(at);
            match *bounds.next().expect("one bound per input") {
                Bound::Parameter(parameter) => {
                    let index = parameter.index();
                    self.parameters_needed = self.parameters_needed.max(index + 1);
                    self.parameters
                        .push((at, u32::try_from(index).expect("parameter index fits in u32")));
                }
                Bound::Unknown(unknown) => {
                    let index = unknown.index();
                    self.unknowns_needed = self.unknowns_needed.max(index + 1);
                    self.unknowns
                        .push((at, u32::try_from(index).expect("unknown index fits in u32")));
                }
                other => {
                    match other {
                        Bound::Draw(stream) => self.draws_needed = self.draws_needed.max(stream + 1),
                        Bound::Forcing(forcing) => self.factors_needed = self.factors_needed.max(forcing + 1),
                        _ => {}
                    }
                    self.others.push((at, other));
                }
            }
        }
        ReadRanges {
            parameters: range_u32(parameters..self.parameters.len()),
            unknowns: range_u32(unknowns..self.unknowns.len()),
            others: range_u32(others..self.others.len()),
        }
    }
    fn arithmetic(&self, kernel: &Kernel) -> Arithmetic<'_> {
        Arithmetic {
            length: kernel.length,
            steps: &self.steps[slice_range(&kernel.steps)],
        }
    }
    fn reads(&self, ranges: &ReadRanges) -> Reads<'_> {
        Reads {
            parameters: &self.parameters[slice_range(&ranges.parameters)],
            unknowns: &self.unknowns[slice_range(&ranges.unknowns)],
            others: &self.others[slice_range(&ranges.others)],
        }
    }
    fn program(&self, program: ProgramId) -> Arithmetic<'_> {
        self.arithmetic(&self.programs[program.index()])
    }
    fn instance(&self, at: usize) -> Reads<'_> {
        self.reads(&self.instances[at])
    }
    fn entries(&self, at: usize) -> &[u32] {
        &self.entries[slice_range(&self.entry_ranges[at])]
    }
    fn boundary(&self, index: usize) -> (Arithmetic<'_>, Reads<'_>) {
        let (kernel, reads) = &self.boundaries[index];
        (self.arithmetic(kernel), self.reads(reads))
    }
}

#[derive(Clone, Copy)]
struct Arithmetic<'t> {
    length: u32,
    steps: &'t [(u32, Instr)],
}

#[derive(Clone, Copy)]
struct Reads<'t> {
    parameters: &'t [(u32, u32)],
    unknowns: &'t [(u32, u32)],
    others: &'t [(u32, Bound)],
}
impl Reads<'_> {
    fn fill(&self, inputs: &Inputs<'_>, values: &mut [f64]) -> Option<(u32, Failure)> {
        let mut values = SlotsMut(values);
        let mut clean = true;
        for &(slot, index) in self.parameters {
            match inputs.parameters.get(index as usize) {
                Some(&value) => {
                    values[slot] = value;
                    clean &= value.is_finite();
                }
                None => clean = false,
            }
        }
        for &(slot, index) in self.unknowns {
            match inputs.unknowns.get(index as usize) {
                Some(&value) => {
                    values[slot] = value;
                    clean &= value.is_finite();
                }
                None => clean = false,
            }
        }
        for &(slot, bound) in self.others {
            match read(&bound, inputs) {
                Some(value) => {
                    values[slot] = value;
                    clean &= value.is_finite();
                }
                None => clean = false,
            }
        }
        (!clean).then(|| self.first_failure(inputs))
    }
    #[cold]
    #[inline(never)]
    fn first_failure(&self, inputs: &Inputs<'_>) -> (u32, Failure) {
        let failure = |value: Option<f64>, bound: Bound| match value {
            None => Some(Failure::PastItsSlice(bound)),
            Some(value) if !value.is_finite() => Some(Failure::NotFinite),
            Some(_) => None,
        };
        let parameters = (self.parameters.iter()).find_map(|&(slot, index)| {
            let bound = Bound::Parameter(ParameterId::at(index as usize));
            Some((
                slot,
                failure(inputs.parameters.get(index as usize).copied(), bound)?,
            ))
        });
        let unknowns = (self.unknowns.iter()).find_map(|&(slot, index)| {
            let bound = Bound::Unknown(UnknownId::at(index as usize));
            Some((
                slot,
                failure(inputs.unknowns.get(index as usize).copied(), bound)?,
            ))
        });
        let others = (self.others.iter())
            .find_map(|&(slot, bound)| Some((slot, failure(read(&bound, inputs), bound)?)));
        (parameters.into_iter().chain(unknowns).chain(others))
            .min_by_key(|&(slot, _)| slot)
            .expect("a read that is not clean")
    }
}

#[derive(Clone, Copy)]
enum Failure {
    PastItsSlice(Bound),
    NotFinite,
}

fn read(bound: &Bound, inputs: &Inputs<'_>) -> Option<f64> {
    match *bound {
        Bound::Parameter(parameter) => inputs.parameters.get(parameter.index()).copied(),
        Bound::Unknown(unknown) => inputs.unknowns.get(unknown.index()).copied(),
        Bound::Draw(stream) => inputs.draws.get(stream).copied(),
        Bound::Forcing(forcing) => inputs.factors.get(forcing).copied(),
        Bound::Boundary(_) | Bound::Gauge | Bound::Height(_) | Bound::Lasting(_) => {
            Some(CompiledBody::bound(bound, inputs))
        }
    }
}

#[inline(always)]
fn apply(instr: Instr, values: &[f64], partial_volume: f64) -> Result<f64, OperatorDomain> {
    let at = |slot: u32| values[slot as usize];
    let result = match instr {
        Instr::Zero => 0.0,
        Instr::Add([a, b]) => at(a) + at(b),
        Instr::Subtract([a, b]) => at(a) - at(b),
        Instr::Multiply([a, b]) => at(a) * at(b),
        Instr::Divide([a, b]) => {
            if at(b) <= 0.0 {
                return Err(OperatorDomain::Divisor);
            }
            at(a) / at(b)
        }
        Instr::Copy([x]) => at(x),
        Instr::SmoothMax([a, b, width]) => smooth(at(a), at(b), at(width), 1.0).0,
        Instr::SmoothMin([a, b, width]) => smooth(at(a), at(b), at(width), -1.0).0,
        Instr::Exp([x]) => pinned::exp(at(x)),
        Instr::Expm1([x]) => pinned::expm1(at(x)),
        Instr::Logistic([x]) => 1.0 / (1.0 + pinned::exp(-at(x))),
        Instr::Ln([x]) => pinned::ln(at(x)).ok_or(OperatorDomain::LogarithmArgument)?,
        Instr::Relax([target, current, speed]) => at(speed) * (at(target) - at(current)),
        Instr::Volume([amount]) => at(amount) * partial_volume,
        Instr::Upwind([flow, from, from_water, to, to_water]) => {
            let (amount, water) = if at(flow) >= 0.0 {
                (at(from), at(from_water))
            } else {
                (at(to), at(to_water))
            };
            if at(flow) == 0.0 {
                0.0
            } else if water <= 0.0 {
                return Err(OperatorDomain::Divisor);
            } else {
                at(flow) * (amount / water)
            }
        }
    };
    if !result.is_finite() {
        return Err(OperatorDomain::NonFinite);
    }
    Ok(result)
}

#[inline(always)]
fn apply_fast(
    instr: FastInstr,
    values: &[f64; STACK_SLOTS],
    partial_volume: f64,
) -> Result<f64, OperatorDomain> {
    let at = |slot: u8| values[usize::from(slot)];
    let result = match instr {
        FastInstr::Zero => return Ok(0.0),
        FastInstr::Add([a, b]) => at(a) + at(b),
        FastInstr::Subtract([a, b]) => at(a) - at(b),
        FastInstr::Multiply([a, b]) => at(a) * at(b),
        FastInstr::Divide([a, b]) => {
            let divisor = at(b);
            if divisor <= 0.0 {
                return Err(OperatorDomain::Divisor);
            }
            at(a) / divisor
        }
        FastInstr::Copy([x]) => at(x),
        FastInstr::SmoothMax([a, b, width]) => smooth_value(at(a), at(b), at(width), 1.0),
        FastInstr::SmoothMin([a, b, width]) => smooth_value(at(a), at(b), at(width), -1.0),
        FastInstr::Exp([x]) => pinned::exp(at(x)),
        FastInstr::Expm1([x]) => pinned::expm1(at(x)),
        FastInstr::Logistic([x]) => 1.0 / (1.0 + pinned::exp(-at(x))),
        FastInstr::Ln([x]) => pinned::ln(at(x)).ok_or(OperatorDomain::LogarithmArgument)?,
        FastInstr::Relax([target, current, speed]) => at(speed) * (at(target) - at(current)),
        FastInstr::Volume([amount]) => at(amount) * partial_volume,
        FastInstr::Upwind([flow, from, from_water, to, to_water]) => {
            let flow = at(flow);
            let (amount, water) = if flow > 0.0 {
                (at(from), at(from_water))
            } else if flow < 0.0 {
                (at(to), at(to_water))
            } else {
                return Ok(0.0);
            };
            if water <= 0.0 {
                return Err(OperatorDomain::Divisor);
            }
            flow * (amount / water)
        }
    };
    if !result.is_finite() {
        return Err(OperatorDomain::NonFinite);
    }
    Ok(result)
}

#[inline(always)]
fn forward_fast(
    steps: &[(u8, FastInstr)],
    partial_volume: f64,
    values: &mut [f64; STACK_SLOTS],
) -> Result<(), OperatorDomain> {
    for &(at, instr) in steps {
        let value = apply_fast(instr, values, partial_volume)?;
        values[usize::from(at)] = value;
    }
    Ok(())
}

/// Runs a live-to-output program without per-op finiteness checks; non-finite intermediates either trip a
/// domain guard below or propagate to `values[output]`, and any failure replays through `forward`.
#[inline(always)]
fn forward_fast_hoisted(
    steps: &[(u8, HoistedOp)],
    partial_volume: f64,
    values: &mut [f64; STACK_SLOTS],
) -> Result<(), ()> {
    for &(at, instr) in steps {
        let value = match instr {
            HoistedOp::Zero => 0.0,
            HoistedOp::Add([a, b]) => values[usize::from(a)] + values[usize::from(b)],
            HoistedOp::Subtract([a, b]) => values[usize::from(a)] - values[usize::from(b)],
            HoistedOp::Multiply([a, b]) => values[usize::from(a)] * values[usize::from(b)],
            HoistedOp::Divide([a, b]) => {
                let divisor = values[usize::from(b)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                values[usize::from(a)] / divisor
            }
            HoistedOp::SmoothMax([a, b, width]) => smooth_value(
                values[usize::from(a)],
                values[usize::from(b)],
                values[usize::from(width)],
                1.0,
            ),
            HoistedOp::SmoothMin([a, b, width]) => smooth_value(
                values[usize::from(a)],
                values[usize::from(b)],
                values[usize::from(width)],
                -1.0,
            ),
            HoistedOp::SmoothMaxZero([a, width]) => {
                smooth_value(values[usize::from(a)], 0.0, values[usize::from(width)], 1.0)
            }
            HoistedOp::Exp([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::exp(x)
            }
            HoistedOp::Expm1([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::expm1(x)
            }
            HoistedOp::Logistic([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                1.0 / (1.0 + pinned::exp(-x))
            }
            HoistedOp::Ln([x]) => {
                let x = values[usize::from(x)];
                if !(x > 0.0 && x < f64::INFINITY) {
                    return Err(());
                }
                pinned::ln_positive_finite(x)
            }
            HoistedOp::Relax([target, current, speed]) => {
                values[usize::from(speed)] * (values[usize::from(target)] - values[usize::from(current)])
            }
            HoistedOp::Volume([amount]) => values[usize::from(amount)] * partial_volume,
            HoistedOp::Neg([x]) => 0.0 - values[usize::from(x)],
            HoistedOp::MulAdd([a, b, c]) => {
                (values[usize::from(a)] * values[usize::from(b)]) + values[usize::from(c)]
            }
            HoistedOp::MulSubL([a, b, c]) => {
                (values[usize::from(a)] * values[usize::from(b)]) - values[usize::from(c)]
            }
            HoistedOp::MulSubR([a, b, c]) => {
                values[usize::from(c)] - (values[usize::from(a)] * values[usize::from(b)])
            }
            HoistedOp::SubMul([a, b, c]) => {
                (values[usize::from(a)] - values[usize::from(b)]) * values[usize::from(c)]
            }
            HoistedOp::AddMul([a, b, c]) => {
                (values[usize::from(a)] + values[usize::from(b)]) * values[usize::from(c)]
            }
            HoistedOp::AddAdd([a, b, c]) => {
                (values[usize::from(a)] + values[usize::from(b)]) + values[usize::from(c)]
            }
            HoistedOp::SubSub([a, b, c]) => {
                (values[usize::from(a)] - values[usize::from(b)]) - values[usize::from(c)]
            }
            HoistedOp::MulMul([a, b, c]) => {
                (values[usize::from(a)] * values[usize::from(b)]) * values[usize::from(c)]
            }
            HoistedOp::VolDiv([a, w]) => {
                let divisor = values[usize::from(w)] * partial_volume;
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                values[usize::from(a)] / divisor
            }
            HoistedOp::DivMul([a, b, c]) => {
                let divisor = values[usize::from(b)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                (values[usize::from(a)] / divisor) * values[usize::from(c)]
            }
            HoistedOp::SubDiv([a, b, c]) => {
                let divisor = values[usize::from(c)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                (values[usize::from(a)] - values[usize::from(b)]) / divisor
            }
            HoistedOp::DivSubL([a, b, c]) => {
                let divisor = values[usize::from(b)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                (values[usize::from(a)] / divisor) - values[usize::from(c)]
            }
            HoistedOp::DivSubR([a, b, c]) => {
                let divisor = values[usize::from(b)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                values[usize::from(c)] - (values[usize::from(a)] / divisor)
            }
        };
        values[usize::from(at)] = value;
    }
    Ok(())
}

/// Evaluates four same-program live-to-output instances in lockstep so baseline SSE2 packs binary64 arithmetic
/// and bytecode dispatch amortizes 4x; any domain or non-finite hit falls back to sequential evaluation.
#[inline(always)]
fn forward_fast_hoisted_4(
    steps: &[(u8, HoistedOp)],
    partial_volume: f64,
    values: &mut [[f64; 4]; STACK_SLOTS],
) -> Result<(), ()> {
    for &(at, instr) in steps {
        let value = match instr {
            HoistedOp::Zero => [0.0; 4],
            HoistedOp::Add([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] + y[0], x[1] + y[1], x[2] + y[2], x[3] + y[3]]
            }
            HoistedOp::Subtract([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] - y[0], x[1] - y[1], x[2] - y[2], x[3] - y[3]]
            }
            HoistedOp::Multiply([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] * y[0], x[1] * y[1], x[2] * y[2], x[3] * y[3]]
            }
            HoistedOp::Divide([a, b]) => {
                let (x, d) = (values[usize::from(a)], values[usize::from(b)]);
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1], x[2] / d[2], x[3] / d[3]]
            }
            HoistedOp::SmoothMax([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], 1.0),
                    smooth_value(x[1], y[1], z[1], 1.0),
                    smooth_value(x[2], y[2], z[2], 1.0),
                    smooth_value(x[3], y[3], z[3], 1.0),
                ]
            }
            HoistedOp::SmoothMin([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], -1.0),
                    smooth_value(x[1], y[1], z[1], -1.0),
                    smooth_value(x[2], y[2], z[2], -1.0),
                    smooth_value(x[3], y[3], z[3], -1.0),
                ]
            }
            HoistedOp::SmoothMaxZero([a, w]) => {
                let (x, z) = (values[usize::from(a)], values[usize::from(w)]);
                [
                    smooth_value(x[0], 0.0, z[0], 1.0),
                    smooth_value(x[1], 0.0, z[1], 1.0),
                    smooth_value(x[2], 0.0, z[2], 1.0),
                    smooth_value(x[3], 0.0, z[3], 1.0),
                ]
            }
            HoistedOp::Exp([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::exp(v[0]),
                    pinned::exp(v[1]),
                    pinned::exp(v[2]),
                    pinned::exp(v[3]),
                ]
            }
            HoistedOp::Expm1([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::expm1(v[0]),
                    pinned::expm1(v[1]),
                    pinned::expm1(v[2]),
                    pinned::expm1(v[3]),
                ]
            }
            HoistedOp::Logistic([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    1.0 / (1.0 + pinned::exp(-v[0])),
                    1.0 / (1.0 + pinned::exp(-v[1])),
                    1.0 / (1.0 + pinned::exp(-v[2])),
                    1.0 / (1.0 + pinned::exp(-v[3])),
                ]
            }
            HoistedOp::Ln([x]) => {
                let v = values[usize::from(x)];
                if !all_pos_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::ln_positive_finite(v[0]),
                    pinned::ln_positive_finite(v[1]),
                    pinned::ln_positive_finite(v[2]),
                    pinned::ln_positive_finite(v[3]),
                ]
            }
            HoistedOp::Relax([target, current, speed]) => {
                let (t, c, s) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                [
                    s[0] * (t[0] - c[0]),
                    s[1] * (t[1] - c[1]),
                    s[2] * (t[2] - c[2]),
                    s[3] * (t[3] - c[3]),
                ]
            }
            HoistedOp::Volume([amount]) => {
                let x = values[usize::from(amount)];
                [
                    x[0] * partial_volume,
                    x[1] * partial_volume,
                    x[2] * partial_volume,
                    x[3] * partial_volume,
                ]
            }
            HoistedOp::Neg([x]) => {
                let v = values[usize::from(x)];
                [0.0 - v[0], 0.0 - v[1], 0.0 - v[2], 0.0 - v[3]]
            }
            HoistedOp::MulAdd([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] * y[0]) + z[0],
                    (x[1] * y[1]) + z[1],
                    (x[2] * y[2]) + z[2],
                    (x[3] * y[3]) + z[3],
                ]
            }
            HoistedOp::MulSubL([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] * y[0]) - z[0],
                    (x[1] * y[1]) - z[1],
                    (x[2] * y[2]) - z[2],
                    (x[3] * y[3]) - z[3],
                ]
            }
            HoistedOp::MulSubR([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    z[0] - (x[0] * y[0]),
                    z[1] - (x[1] * y[1]),
                    z[2] - (x[2] * y[2]),
                    z[3] - (x[3] * y[3]),
                ]
            }
            HoistedOp::SubMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] - y[0]) * z[0],
                    (x[1] - y[1]) * z[1],
                    (x[2] - y[2]) * z[2],
                    (x[3] - y[3]) * z[3],
                ]
            }
            HoistedOp::AddMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] + y[0]) * z[0],
                    (x[1] + y[1]) * z[1],
                    (x[2] + y[2]) * z[2],
                    (x[3] + y[3]) * z[3],
                ]
            }
            HoistedOp::AddAdd([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] + y[0]) + z[0],
                    (x[1] + y[1]) + z[1],
                    (x[2] + y[2]) + z[2],
                    (x[3] + y[3]) + z[3],
                ]
            }
            HoistedOp::SubSub([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] - y[0]) - z[0],
                    (x[1] - y[1]) - z[1],
                    (x[2] - y[2]) - z[2],
                    (x[3] - y[3]) - z[3],
                ]
            }
            HoistedOp::MulMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [
                    (x[0] * y[0]) * z[0],
                    (x[1] * y[1]) * z[1],
                    (x[2] * y[2]) * z[2],
                    (x[3] * y[3]) * z[3],
                ]
            }
            HoistedOp::VolDiv([a, w]) => {
                let (x, z) = (values[usize::from(a)], values[usize::from(w)]);
                let d = [
                    z[0] * partial_volume,
                    z[1] * partial_volume,
                    z[2] * partial_volume,
                    z[3] * partial_volume,
                ];
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1], x[2] / d[2], x[3] / d[3]]
            }
            HoistedOp::DivMul([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [
                    (x[0] / d[0]) * z[0],
                    (x[1] / d[1]) * z[1],
                    (x[2] / d[2]) * z[2],
                    (x[3] / d[3]) * z[3],
                ]
            }
            HoistedOp::SubDiv([a, b, c]) => {
                let (x, y, d) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [
                    (x[0] - y[0]) / d[0],
                    (x[1] - y[1]) / d[1],
                    (x[2] - y[2]) / d[2],
                    (x[3] - y[3]) / d[3],
                ]
            }
            HoistedOp::DivSubL([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [
                    (x[0] / d[0]) - z[0],
                    (x[1] / d[1]) - z[1],
                    (x[2] / d[2]) - z[2],
                    (x[3] / d[3]) - z[3],
                ]
            }
            HoistedOp::DivSubR([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [
                    z[0] - (x[0] / d[0]),
                    z[1] - (x[1] / d[1]),
                    z[2] - (x[2] / d[2]),
                    z[3] - (x[3] / d[3]),
                ]
            }
        };
        values[usize::from(at)] = value;
    }
    Ok(())
}

#[inline(always)]
fn forward_fast_hoisted_2(
    steps: &[(u8, HoistedOp)],
    partial_volume: f64,
    values: &mut [[f64; 2]; STACK_SLOTS],
) -> Result<(), ()> {
    for &(at, instr) in steps {
        let value = match instr {
            HoistedOp::Zero => [0.0; 2],
            HoistedOp::Add([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] + y[0], x[1] + y[1]]
            }
            HoistedOp::Subtract([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] - y[0], x[1] - y[1]]
            }
            HoistedOp::Multiply([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] * y[0], x[1] * y[1]]
            }
            HoistedOp::Divide([a, b]) => {
                let (x, d) = (values[usize::from(a)], values[usize::from(b)]);
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1]]
            }
            HoistedOp::SmoothMax([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], 1.0),
                    smooth_value(x[1], y[1], z[1], 1.0),
                ]
            }
            HoistedOp::SmoothMin([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], -1.0),
                    smooth_value(x[1], y[1], z[1], -1.0),
                ]
            }
            HoistedOp::SmoothMaxZero([a, w]) => {
                let (x, z) = (values[usize::from(a)], values[usize::from(w)]);
                [
                    smooth_value(x[0], 0.0, z[0], 1.0),
                    smooth_value(x[1], 0.0, z[1], 1.0),
                ]
            }
            HoistedOp::Exp([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [pinned::exp(v[0]), pinned::exp(v[1])]
            }
            HoistedOp::Expm1([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [pinned::expm1(v[0]), pinned::expm1(v[1])]
            }
            HoistedOp::Logistic([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [1.0 / (1.0 + pinned::exp(-v[0])), 1.0 / (1.0 + pinned::exp(-v[1]))]
            }
            HoistedOp::Ln([x]) => {
                let v = values[usize::from(x)];
                if !all_pos_finite_2(v) {
                    return Err(());
                }
                [pinned::ln_positive_finite(v[0]), pinned::ln_positive_finite(v[1])]
            }
            HoistedOp::Relax([target, current, speed]) => {
                let (t, c, s) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                [s[0] * (t[0] - c[0]), s[1] * (t[1] - c[1])]
            }
            HoistedOp::Volume([amount]) => {
                let x = values[usize::from(amount)];
                [x[0] * partial_volume, x[1] * partial_volume]
            }
            HoistedOp::Neg([x]) => {
                let v = values[usize::from(x)];
                [0.0 - v[0], 0.0 - v[1]]
            }
            HoistedOp::MulAdd([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] * y[0]) + z[0], (x[1] * y[1]) + z[1]]
            }
            HoistedOp::MulSubL([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] * y[0]) - z[0], (x[1] * y[1]) - z[1]]
            }
            HoistedOp::MulSubR([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [z[0] - (x[0] * y[0]), z[1] - (x[1] * y[1])]
            }
            HoistedOp::SubMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] - y[0]) * z[0], (x[1] - y[1]) * z[1]]
            }
            HoistedOp::AddMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] + y[0]) * z[0], (x[1] + y[1]) * z[1]]
            }
            HoistedOp::AddAdd([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] + y[0]) + z[0], (x[1] + y[1]) + z[1]]
            }
            HoistedOp::SubSub([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] - y[0]) - z[0], (x[1] - y[1]) - z[1]]
            }
            HoistedOp::MulMul([a, b, c]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                [(x[0] * y[0]) * z[0], (x[1] * y[1]) * z[1]]
            }
            HoistedOp::VolDiv([a, w]) => {
                let (x, z) = (values[usize::from(a)], values[usize::from(w)]);
                let d = [z[0] * partial_volume, z[1] * partial_volume];
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1]]
            }
            HoistedOp::DivMul([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [(x[0] / d[0]) * z[0], (x[1] / d[1]) * z[1]]
            }
            HoistedOp::SubDiv([a, b, c]) => {
                let (x, y, d) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [(x[0] - y[0]) / d[0], (x[1] - y[1]) / d[1]]
            }
            HoistedOp::DivSubL([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [(x[0] / d[0]) - z[0], (x[1] / d[1]) - z[1]]
            }
            HoistedOp::DivSubR([a, b, c]) => {
                let (x, d, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(c)],
                );
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [z[0] - (x[0] / d[0]), z[1] - (x[1] / d[1])]
            }
        };
        values[usize::from(at)] = value;
    }
    Ok(())
}

#[inline(always)]
fn forward_stack_hoisted(
    steps: &[(u32, Instr)],
    partial_volume: f64,
    values: &mut [f64; STACK_SLOTS],
) -> Result<(), ()> {
    let at = |values: &[f64; STACK_SLOTS], slot: u32| values[usize::from(slot as u8)];
    for &(slot, instr) in steps {
        let value = match instr {
            Instr::Zero => 0.0,
            Instr::Add([a, b]) => at(values, a) + at(values, b),
            Instr::Subtract([a, b]) => at(values, a) - at(values, b),
            Instr::Multiply([a, b]) => at(values, a) * at(values, b),
            Instr::Divide([a, b]) => {
                let divisor = at(values, b);
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                at(values, a) / divisor
            }
            Instr::Copy([x]) => at(values, x),
            Instr::SmoothMax([a, b, width]) => {
                smooth_value(at(values, a), at(values, b), at(values, width), 1.0)
            }
            Instr::SmoothMin([a, b, width]) => {
                smooth_value(at(values, a), at(values, b), at(values, width), -1.0)
            }
            Instr::Exp([x]) => {
                let x = at(values, x);
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::exp(x)
            }
            Instr::Expm1([x]) => {
                let x = at(values, x);
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::expm1(x)
            }
            Instr::Logistic([x]) => {
                let x = at(values, x);
                if !is_finite_fp(x) {
                    return Err(());
                }
                1.0 / (1.0 + pinned::exp(-x))
            }
            Instr::Ln([x]) => {
                let x = at(values, x);
                if !(x > 0.0 && x < f64::INFINITY) {
                    return Err(());
                }
                pinned::ln_positive_finite(x)
            }
            Instr::Relax([target, current, speed]) => {
                at(values, speed) * (at(values, target) - at(values, current))
            }
            Instr::Volume([amount]) => at(values, amount) * partial_volume,
            Instr::Upwind(_) => return Err(()),
        };
        values[usize::from(slot as u8)] = value;
    }
    Ok(())
}

fn fast_instr_depends(instr: FastInstr, dep: &[bool; STACK_SLOTS]) -> bool {
    match instr {
        FastInstr::Zero => false,
        FastInstr::Add([a, b])
        | FastInstr::Subtract([a, b])
        | FastInstr::Multiply([a, b])
        | FastInstr::Divide([a, b]) => dep[usize::from(a)] || dep[usize::from(b)],
        FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) | FastInstr::Relax([a, b, w]) => {
            dep[usize::from(a)] || dep[usize::from(b)] || dep[usize::from(w)]
        }
        FastInstr::Copy([x])
        | FastInstr::Exp([x])
        | FastInstr::Expm1([x])
        | FastInstr::Logistic([x])
        | FastInstr::Ln([x])
        | FastInstr::Volume([x]) => dep[usize::from(x)],
        FastInstr::Upwind(u) => u.iter().any(|&x| dep[usize::from(x)]),
    }
}

fn mark_fast_operands(instr: FastInstr, live: &mut [bool; STACK_SLOTS]) {
    match instr {
        FastInstr::Zero => {}
        FastInstr::Add([a, b])
        | FastInstr::Subtract([a, b])
        | FastInstr::Multiply([a, b])
        | FastInstr::Divide([a, b]) => {
            live[usize::from(a)] = true;
            live[usize::from(b)] = true;
        }
        FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) | FastInstr::Relax([a, b, w]) => {
            live[usize::from(a)] = true;
            live[usize::from(b)] = true;
            live[usize::from(w)] = true;
        }
        FastInstr::Copy([x])
        | FastInstr::Exp([x])
        | FastInstr::Expm1([x])
        | FastInstr::Logistic([x])
        | FastInstr::Ln([x])
        | FastInstr::Volume([x]) => {
            live[usize::from(x)] = true;
        }
        FastInstr::Upwind(u) => {
            for x in u {
                live[usize::from(x)] = true;
            }
        }
    }
}

fn fast_instr_max_operand(instr: FastInstr) -> u8 {
    match instr {
        FastInstr::Zero => 0,
        FastInstr::Add([a, b])
        | FastInstr::Subtract([a, b])
        | FastInstr::Multiply([a, b])
        | FastInstr::Divide([a, b]) => a.max(b),
        FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) | FastInstr::Relax([a, b, w]) => {
            a.max(b).max(w)
        }
        FastInstr::Copy([x])
        | FastInstr::Exp([x])
        | FastInstr::Expm1([x])
        | FastInstr::Logistic([x])
        | FastInstr::Ln([x])
        | FastInstr::Volume([x]) => x,
        FastInstr::Upwind([a, b, c, d, e]) => a.max(b).max(c).max(d).max(e),
    }
}

#[inline(always)]
fn forward_fast_unfused_hoisted(
    steps: &[(u8, FastInstr)],
    partial_volume: f64,
    values: &mut [f64; STACK_SLOTS],
) -> Result<(), ()> {
    for &(slot, instr) in steps {
        let value = match instr {
            FastInstr::Zero => 0.0,
            FastInstr::Add([a, b]) => values[usize::from(a)] + values[usize::from(b)],
            FastInstr::Subtract([a, b]) => values[usize::from(a)] - values[usize::from(b)],
            FastInstr::Multiply([a, b]) => values[usize::from(a)] * values[usize::from(b)],
            FastInstr::Divide([a, b]) => {
                let divisor = values[usize::from(b)];
                if !(divisor > 0.0 && divisor < f64::INFINITY) {
                    return Err(());
                }
                values[usize::from(a)] / divisor
            }
            FastInstr::Copy([x]) => values[usize::from(x)],
            FastInstr::SmoothMax([a, b, width]) => smooth_value(
                values[usize::from(a)],
                values[usize::from(b)],
                values[usize::from(width)],
                1.0,
            ),
            FastInstr::SmoothMin([a, b, width]) => smooth_value(
                values[usize::from(a)],
                values[usize::from(b)],
                values[usize::from(width)],
                -1.0,
            ),
            FastInstr::Exp([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::exp(x)
            }
            FastInstr::Expm1([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                pinned::expm1(x)
            }
            FastInstr::Logistic([x]) => {
                let x = values[usize::from(x)];
                if !is_finite_fp(x) {
                    return Err(());
                }
                1.0 / (1.0 + pinned::exp(-x))
            }
            FastInstr::Ln([x]) => {
                let x = values[usize::from(x)];
                if !(x > 0.0 && x < f64::INFINITY) {
                    return Err(());
                }
                pinned::ln_positive_finite(x)
            }
            FastInstr::Relax([target, current, speed]) => {
                values[usize::from(speed)] * (values[usize::from(target)] - values[usize::from(current)])
            }
            FastInstr::Volume([amount]) => values[usize::from(amount)] * partial_volume,
            FastInstr::Upwind(_) => return Err(()),
        };
        values[usize::from(slot)] = value;
    }
    Ok(())
}

#[inline(always)]
fn forward_fast_unfused_hoisted_4(
    steps: &[(u8, FastInstr)],
    partial_volume: f64,
    values: &mut [[f64; 4]; STACK_SLOTS],
) -> Result<(), ()> {
    for &(slot, instr) in steps {
        let value = match instr {
            FastInstr::Zero => [0.0; 4],
            FastInstr::Add([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] + y[0], x[1] + y[1], x[2] + y[2], x[3] + y[3]]
            }
            FastInstr::Subtract([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] - y[0], x[1] - y[1], x[2] - y[2], x[3] - y[3]]
            }
            FastInstr::Multiply([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] * y[0], x[1] * y[1], x[2] * y[2], x[3] * y[3]]
            }
            FastInstr::Divide([a, b]) => {
                let (x, d) = (values[usize::from(a)], values[usize::from(b)]);
                if !all_pos_finite_4(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1], x[2] / d[2], x[3] / d[3]]
            }
            FastInstr::Copy([x]) => values[usize::from(x)],
            FastInstr::SmoothMax([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], 1.0),
                    smooth_value(x[1], y[1], z[1], 1.0),
                    smooth_value(x[2], y[2], z[2], 1.0),
                    smooth_value(x[3], y[3], z[3], 1.0),
                ]
            }
            FastInstr::SmoothMin([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], -1.0),
                    smooth_value(x[1], y[1], z[1], -1.0),
                    smooth_value(x[2], y[2], z[2], -1.0),
                    smooth_value(x[3], y[3], z[3], -1.0),
                ]
            }
            FastInstr::Exp([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::exp(v[0]),
                    pinned::exp(v[1]),
                    pinned::exp(v[2]),
                    pinned::exp(v[3]),
                ]
            }
            FastInstr::Expm1([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::expm1(v[0]),
                    pinned::expm1(v[1]),
                    pinned::expm1(v[2]),
                    pinned::expm1(v[3]),
                ]
            }
            FastInstr::Logistic([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_4(v) {
                    return Err(());
                }
                [
                    1.0 / (1.0 + pinned::exp(-v[0])),
                    1.0 / (1.0 + pinned::exp(-v[1])),
                    1.0 / (1.0 + pinned::exp(-v[2])),
                    1.0 / (1.0 + pinned::exp(-v[3])),
                ]
            }
            FastInstr::Ln([x]) => {
                let v = values[usize::from(x)];
                if !all_pos_finite_4(v) {
                    return Err(());
                }
                [
                    pinned::ln_positive_finite(v[0]),
                    pinned::ln_positive_finite(v[1]),
                    pinned::ln_positive_finite(v[2]),
                    pinned::ln_positive_finite(v[3]),
                ]
            }
            FastInstr::Relax([target, current, speed]) => {
                let (t, c, s) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                [
                    s[0] * (t[0] - c[0]),
                    s[1] * (t[1] - c[1]),
                    s[2] * (t[2] - c[2]),
                    s[3] * (t[3] - c[3]),
                ]
            }
            FastInstr::Volume([amount]) => {
                let x = values[usize::from(amount)];
                [
                    x[0] * partial_volume,
                    x[1] * partial_volume,
                    x[2] * partial_volume,
                    x[3] * partial_volume,
                ]
            }
            FastInstr::Upwind(_) => return Err(()),
        };
        values[usize::from(slot)] = value;
    }
    Ok(())
}

#[inline(always)]
fn skip_zero_slope(slope: f64) -> bool {
    slope == 0.0
}

#[inline(always)]
fn divide_denominator_slope(slope: f64, numerator: f64, _output: f64, divisor: f64) -> f64 {
    slope * numerator / (divisor * divisor)
}

#[inline(always)]
fn expm1_slope(slope: f64, argument: f64, _output: f64) -> f64 {
    slope * pinned::exp(argument)
}

#[inline(always)]
fn backward_4(
    steps: &[(u8, FastInstr)],
    values: &[[f64; 4]; STACK_SLOTS],
    partial_volume: f64,
    slopes: &mut [[f64; 4]; STACK_SLOTS],
) {
    for &(at, instr) in steps.iter().rev() {
        let s = slopes[usize::from(at)];
        if skip_zero_slope(s[0]) & skip_zero_slope(s[1]) & skip_zero_slope(s[2]) & skip_zero_slope(s[3]) {
            continue;
        }
        match instr {
            FastInstr::Zero | FastInstr::Upwind(_) => {}
            FastInstr::Add([a, b]) => {
                let sa = &mut slopes[usize::from(a)];
                for k in 0..4 {
                    sa[k] += s[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..4 {
                    sb[k] += s[k];
                }
            }
            FastInstr::Subtract([a, b]) => {
                let sa = &mut slopes[usize::from(a)];
                for k in 0..4 {
                    sa[k] += s[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..4 {
                    sb[k] -= s[k];
                }
            }
            FastInstr::Multiply([a, b]) => {
                let va = values[usize::from(a)];
                let vb = values[usize::from(b)];
                let sa = &mut slopes[usize::from(a)];
                for k in 0..4 {
                    sa[k] += s[k] * vb[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..4 {
                    sb[k] += s[k] * va[k];
                }
            }
            FastInstr::Divide([a, b]) => {
                let va = values[usize::from(a)];
                let d = values[usize::from(b)];
                let sa = &mut slopes[usize::from(a)];
                for k in 0..4 {
                    sa[k] += s[k] / d[k];
                }
                let vat = values[usize::from(at)];
                let sb = &mut slopes[usize::from(b)];
                for k in 0..4 {
                    sb[k] -= divide_denominator_slope(s[k], va[k], vat[k], d[k]);
                }
            }
            FastInstr::Copy([x]) => {
                let sx = &mut slopes[usize::from(x)];
                for k in 0..4 {
                    sx[k] += s[k];
                }
            }
            FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) => {
                let sign = if matches!(instr, FastInstr::SmoothMax(_)) {
                    1.0
                } else {
                    -1.0
                };
                let (va, vb, vw) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                let mut da = [0.0; 4];
                let mut db = [0.0; 4];
                let mut dw = [0.0; 4];
                for k in 0..4 {
                    let (_, along, across) = smooth(va[k], vb[k], vw[k], sign);
                    da[k] = s[k] * 0.5 * (1.0 + sign * along);
                    db[k] = s[k] * 0.5 * (1.0 - sign * along);
                    dw[k] = s[k] * 0.5 * sign * across;
                }
                let sa = &mut slopes[usize::from(a)];
                for k in 0..4 {
                    sa[k] += da[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..4 {
                    sb[k] += db[k];
                }
                let sw = &mut slopes[usize::from(w)];
                for k in 0..4 {
                    sw[k] += dw[k];
                }
            }
            FastInstr::Exp([x]) => {
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..4 {
                    sx[k] += s[k] * vat[k];
                }
            }
            FastInstr::Expm1([x]) => {
                let vx = values[usize::from(x)];
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..4 {
                    sx[k] += expm1_slope(s[k], vx[k], vat[k]);
                }
            }
            FastInstr::Logistic([x]) => {
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..4 {
                    sx[k] += s[k] * vat[k] * (1.0 - vat[k]);
                }
            }
            FastInstr::Ln([x]) => {
                let vx = values[usize::from(x)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..4 {
                    sx[k] += s[k] / vx[k];
                }
            }
            FastInstr::Relax([target, current, speed]) => {
                let (vt, vc, vs) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                let gap = [vt[0] - vc[0], vt[1] - vc[1], vt[2] - vc[2], vt[3] - vc[3]];
                let st = &mut slopes[usize::from(target)];
                for k in 0..4 {
                    st[k] += s[k] * vs[k];
                }
                let sc = &mut slopes[usize::from(current)];
                for k in 0..4 {
                    sc[k] -= s[k] * vs[k];
                }
                let ss = &mut slopes[usize::from(speed)];
                for k in 0..4 {
                    ss[k] += s[k] * gap[k];
                }
            }
            FastInstr::Volume([amount]) => {
                let sa = &mut slopes[usize::from(amount)];
                for k in 0..4 {
                    sa[k] += s[k] * partial_volume;
                }
            }
        }
    }
}

#[inline(always)]
fn forward_fast_unfused_hoisted_2(
    steps: &[(u8, FastInstr)],
    partial_volume: f64,
    values: &mut [[f64; 2]; STACK_SLOTS],
) -> Result<(), ()> {
    for &(slot, instr) in steps {
        let value = match instr {
            FastInstr::Zero => [0.0; 2],
            FastInstr::Add([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] + y[0], x[1] + y[1]]
            }
            FastInstr::Subtract([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] - y[0], x[1] - y[1]]
            }
            FastInstr::Multiply([a, b]) => {
                let (x, y) = (values[usize::from(a)], values[usize::from(b)]);
                [x[0] * y[0], x[1] * y[1]]
            }
            FastInstr::Divide([a, b]) => {
                let (x, d) = (values[usize::from(a)], values[usize::from(b)]);
                if !all_pos_finite_2(d) {
                    return Err(());
                }
                [x[0] / d[0], x[1] / d[1]]
            }
            FastInstr::Copy([x]) => values[usize::from(x)],
            FastInstr::SmoothMax([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], 1.0),
                    smooth_value(x[1], y[1], z[1], 1.0),
                ]
            }
            FastInstr::SmoothMin([a, b, w]) => {
                let (x, y, z) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                [
                    smooth_value(x[0], y[0], z[0], -1.0),
                    smooth_value(x[1], y[1], z[1], -1.0),
                ]
            }
            FastInstr::Exp([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [pinned::exp(v[0]), pinned::exp(v[1])]
            }
            FastInstr::Expm1([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [pinned::expm1(v[0]), pinned::expm1(v[1])]
            }
            FastInstr::Logistic([x]) => {
                let v = values[usize::from(x)];
                if !all_finite_2(v) {
                    return Err(());
                }
                [1.0 / (1.0 + pinned::exp(-v[0])), 1.0 / (1.0 + pinned::exp(-v[1]))]
            }
            FastInstr::Ln([x]) => {
                let v = values[usize::from(x)];
                if !all_pos_finite_2(v) {
                    return Err(());
                }
                [pinned::ln_positive_finite(v[0]), pinned::ln_positive_finite(v[1])]
            }
            FastInstr::Relax([target, current, speed]) => {
                let (t, c, s) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                [s[0] * (t[0] - c[0]), s[1] * (t[1] - c[1])]
            }
            FastInstr::Volume([amount]) => {
                let x = values[usize::from(amount)];
                [x[0] * partial_volume, x[1] * partial_volume]
            }
            FastInstr::Upwind(_) => return Err(()),
        };
        values[usize::from(slot)] = value;
    }
    Ok(())
}

#[inline(always)]
fn backward_2(
    steps: &[(u8, FastInstr)],
    values: &[[f64; 2]; STACK_SLOTS],
    partial_volume: f64,
    slopes: &mut [[f64; 2]; STACK_SLOTS],
) {
    for &(at, instr) in steps.iter().rev() {
        let s = slopes[usize::from(at)];
        if skip_zero_slope(s[0]) & skip_zero_slope(s[1]) {
            continue;
        }
        match instr {
            FastInstr::Zero | FastInstr::Upwind(_) => {}
            FastInstr::Add([a, b]) => {
                let sa = &mut slopes[usize::from(a)];
                for k in 0..2 {
                    sa[k] += s[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..2 {
                    sb[k] += s[k];
                }
            }
            FastInstr::Subtract([a, b]) => {
                let sa = &mut slopes[usize::from(a)];
                for k in 0..2 {
                    sa[k] += s[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..2 {
                    sb[k] -= s[k];
                }
            }
            FastInstr::Multiply([a, b]) => {
                let va = values[usize::from(a)];
                let vb = values[usize::from(b)];
                let sa = &mut slopes[usize::from(a)];
                for k in 0..2 {
                    sa[k] += s[k] * vb[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..2 {
                    sb[k] += s[k] * va[k];
                }
            }
            FastInstr::Divide([a, b]) => {
                let va = values[usize::from(a)];
                let d = values[usize::from(b)];
                let sa = &mut slopes[usize::from(a)];
                for k in 0..2 {
                    sa[k] += s[k] / d[k];
                }
                let vat = values[usize::from(at)];
                let sb = &mut slopes[usize::from(b)];
                for k in 0..2 {
                    sb[k] -= divide_denominator_slope(s[k], va[k], vat[k], d[k]);
                }
            }
            FastInstr::Copy([x]) => {
                let sx = &mut slopes[usize::from(x)];
                for k in 0..2 {
                    sx[k] += s[k];
                }
            }
            FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) => {
                let sign = if matches!(instr, FastInstr::SmoothMax(_)) {
                    1.0
                } else {
                    -1.0
                };
                let (va, vb, vw) = (
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                );
                let mut da = [0.0; 2];
                let mut db = [0.0; 2];
                let mut dw = [0.0; 2];
                for k in 0..2 {
                    let (_, along, across) = smooth(va[k], vb[k], vw[k], sign);
                    da[k] = s[k] * 0.5 * (1.0 + sign * along);
                    db[k] = s[k] * 0.5 * (1.0 - sign * along);
                    dw[k] = s[k] * 0.5 * sign * across;
                }
                let sa = &mut slopes[usize::from(a)];
                for k in 0..2 {
                    sa[k] += da[k];
                }
                let sb = &mut slopes[usize::from(b)];
                for k in 0..2 {
                    sb[k] += db[k];
                }
                let sw = &mut slopes[usize::from(w)];
                for k in 0..2 {
                    sw[k] += dw[k];
                }
            }
            FastInstr::Exp([x]) => {
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..2 {
                    sx[k] += s[k] * vat[k];
                }
            }
            FastInstr::Expm1([x]) => {
                let vx = values[usize::from(x)];
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..2 {
                    sx[k] += expm1_slope(s[k], vx[k], vat[k]);
                }
            }
            FastInstr::Logistic([x]) => {
                let vat = values[usize::from(at)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..2 {
                    sx[k] += s[k] * vat[k] * (1.0 - vat[k]);
                }
            }
            FastInstr::Ln([x]) => {
                let vx = values[usize::from(x)];
                let sx = &mut slopes[usize::from(x)];
                for k in 0..2 {
                    sx[k] += s[k] / vx[k];
                }
            }
            FastInstr::Relax([target, current, speed]) => {
                let (vt, vc, vs) = (
                    values[usize::from(target)],
                    values[usize::from(current)],
                    values[usize::from(speed)],
                );
                let gap = [vt[0] - vc[0], vt[1] - vc[1]];
                let st = &mut slopes[usize::from(target)];
                for k in 0..2 {
                    st[k] += s[k] * vs[k];
                }
                let sc = &mut slopes[usize::from(current)];
                for k in 0..2 {
                    sc[k] -= s[k] * vs[k];
                }
                let ss = &mut slopes[usize::from(speed)];
                for k in 0..2 {
                    ss[k] += s[k] * gap[k];
                }
            }
            FastInstr::Volume([amount]) => {
                let sa = &mut slopes[usize::from(amount)];
                for k in 0..2 {
                    sa[k] += s[k] * partial_volume;
                }
            }
        }
    }
}

#[inline(always)]
fn backward_1(
    steps: &[(u8, FastInstr)],
    values: &[f64; STACK_SLOTS],
    partial_volume: f64,
    slopes: &mut [f64; STACK_SLOTS],
) {
    for &(at, instr) in steps.iter().rev() {
        let s = slopes[usize::from(at)];
        if skip_zero_slope(s) {
            continue;
        }
        match instr {
            FastInstr::Zero | FastInstr::Upwind(_) => {}
            FastInstr::Add([a, b]) => {
                slopes[usize::from(a)] += s;
                slopes[usize::from(b)] += s;
            }
            FastInstr::Subtract([a, b]) => {
                slopes[usize::from(a)] += s;
                slopes[usize::from(b)] -= s;
            }
            FastInstr::Multiply([a, b]) => {
                let va = values[usize::from(a)];
                let vb = values[usize::from(b)];
                slopes[usize::from(a)] += s * vb;
                slopes[usize::from(b)] += s * va;
            }
            FastInstr::Divide([a, b]) => {
                let va = values[usize::from(a)];
                let d = values[usize::from(b)];
                slopes[usize::from(a)] += s / d;
                slopes[usize::from(b)] -= divide_denominator_slope(s, va, values[usize::from(at)], d);
            }
            FastInstr::Copy([x]) => {
                slopes[usize::from(x)] += s;
            }
            FastInstr::SmoothMax([a, b, w]) | FastInstr::SmoothMin([a, b, w]) => {
                let sign = if matches!(instr, FastInstr::SmoothMax(_)) {
                    1.0
                } else {
                    -1.0
                };
                let (_, along, across) = smooth(
                    values[usize::from(a)],
                    values[usize::from(b)],
                    values[usize::from(w)],
                    sign,
                );
                slopes[usize::from(a)] += s * 0.5 * (1.0 + sign * along);
                slopes[usize::from(b)] += s * 0.5 * (1.0 - sign * along);
                slopes[usize::from(w)] += s * 0.5 * sign * across;
            }
            FastInstr::Exp([x]) => {
                slopes[usize::from(x)] += s * values[usize::from(at)];
            }
            FastInstr::Expm1([x]) => {
                slopes[usize::from(x)] += expm1_slope(s, values[usize::from(x)], values[usize::from(at)]);
            }
            FastInstr::Logistic([x]) => {
                let vat = values[usize::from(at)];
                slopes[usize::from(x)] += s * vat * (1.0 - vat);
            }
            FastInstr::Ln([x]) => {
                slopes[usize::from(x)] += s / values[usize::from(x)];
            }
            FastInstr::Relax([target, current, speed]) => {
                let gap = values[usize::from(target)] - values[usize::from(current)];
                let vs = values[usize::from(speed)];
                slopes[usize::from(target)] += s * vs;
                slopes[usize::from(current)] -= s * vs;
                slopes[usize::from(speed)] += s * gap;
            }
            FastInstr::Volume([amount]) => {
                slopes[usize::from(amount)] += s * partial_volume;
            }
        }
    }
}

fn forward(
    arithmetic: Arithmetic<'_>,
    reads: Reads<'_>,
    inputs: &Inputs<'_>,
    partial_volume: f64,
    values: &mut [f64],
) -> Result<f64, OperatorDomain> {
    let failed = reads.fill(inputs, values);
    let steps = failed.map_or(arithmetic.steps, |(slot, _)| {
        &arithmetic.steps[..arithmetic.steps.partition_point(|&(at, _)| at < slot)]
    });
    for &(at, instr) in steps {
        let value = apply(instr, values, partial_volume)?;
        values[at as usize] = value;
    }
    match failed {
        None => Ok(values[arithmetic.length as usize - 1]),
        Some((_, Failure::NotFinite)) => Err(OperatorDomain::NonFinite),
        Some((_, Failure::PastItsSlice(bound))) => {
            CompiledBody::bound(&bound, inputs);
            unreachable!("a read past its slice panics in bound")
        }
    }
}

/// Reruns `forward` on prefixes rather than call `apply` itself: a second caller of `apply` stopped its inlining into
/// `forward` and cost every step 12.6% more instructions.
#[cold]
fn refused_at(arithmetic: Arithmetic<'_>, reads: Reads<'_>, inputs: &Inputs<'_>, partial_volume: f64) -> u32 {
    let mut values = Scratch::zeros(arithmetic.length as usize);
    let none = Arithmetic {
        length: arithmetic.length,
        steps: &[],
    };
    let mut read = arithmetic.length;
    if forward(none, reads, inputs, partial_volume, &mut values).is_err() {
        let slots = (reads.parameters.iter().map(|read| read.0))
            .chain(reads.unknowns.iter().map(|read| read.0))
            .chain(reads.others.iter().map(|read| read.0));
        read = slots
            .filter(|&slot| !values[slot].is_finite())
            .min()
            .unwrap_or(read);
    }
    let (parameters, unknowns, others): (Vec<_>, Vec<_>, Vec<_>) = (
        reads
            .parameters
            .iter()
            .copied()
            .filter(|at| at.0 < read)
            .collect(),
        reads.unknowns.iter().copied().filter(|at| at.0 < read).collect(),
        reads.others.iter().copied().filter(|at| at.0 < read).collect(),
    );
    let before = Reads {
        parameters: &parameters,
        unknowns: &unknowns,
        others: &others,
    };
    let steps = &arithmetic.steps[..arithmetic.steps.partition_point(|&(at, _)| at < read)];
    let prefix = |count: usize| Arithmetic {
        length: arithmetic.length,
        steps: &steps[..count],
    };
    if forward(prefix(steps.len()), before, inputs, partial_volume, &mut values).is_ok() {
        return read.min(arithmetic.length - 1);
    }
    let (mut passed, mut failed) = (0, steps.len());
    while failed - passed > 1 {
        let middle = passed + (failed - passed) / 2;
        if forward(prefix(middle), before, inputs, partial_volume, &mut values).is_err() {
            failed = middle;
        } else {
            passed = middle;
        }
    }
    steps[failed - 1].0
}

fn backward(arithmetic: Arithmetic<'_>, values: &[f64], partial_volume: f64, slopes: &mut [f64]) {
    let length = arithmetic.length as usize;
    slopes[..length].fill(0.0);
    slopes[length - 1] = 1.0;
    backward_in(arithmetic.steps, Slots(values), partial_volume, SlotsMut(slopes));
}

fn backward_stack(
    arithmetic: Arithmetic<'_>,
    values: &[f64; STACK_SLOTS],
    partial_volume: f64,
    slopes: &mut [f64; STACK_SLOTS],
) {
    let length = arithmetic.length as usize;
    slopes[..length].fill(0.0);
    slopes[length - 1] = 1.0;
    backward_in(
        arithmetic.steps,
        StackSlots(values),
        partial_volume,
        StackSlotsMut(slopes),
    );
}

#[inline(always)]
fn backward_in<V, M>(steps: &[(u32, Instr)], values: V, partial_volume: f64, mut slopes: M)
where
    V: Index<u32, Output = f64>,
    M: IndexMut<u32, Output = f64>,
{
    for &(at, instr) in steps.iter().rev() {
        let slope = slopes[at];
        if skip_zero_slope(slope) {
            continue;
        }
        match instr {
            Instr::Zero => {}
            Instr::Add([a, b]) => {
                slopes[a] += slope;
                slopes[b] += slope;
            }
            Instr::Subtract([a, b]) => {
                slopes[a] += slope;
                slopes[b] -= slope;
            }
            Instr::Multiply([a, b]) => {
                slopes[a] += slope * values[b];
                slopes[b] += slope * values[a];
            }
            Instr::Divide([a, b]) => {
                let divisor = values[b];
                slopes[a] += slope / divisor;
                slopes[b] -= divide_denominator_slope(slope, values[a], values[at], divisor);
            }
            Instr::Copy([x]) => slopes[x] += slope,
            Instr::SmoothMax([a, b, width]) | Instr::SmoothMin([a, b, width]) => {
                let sign = if matches!(instr, Instr::SmoothMax(_)) {
                    1.0
                } else {
                    -1.0
                };
                let (_, along, across) = smooth(values[a], values[b], values[width], sign);
                slopes[a] += slope * 0.5 * (1.0 + sign * along);
                slopes[b] += slope * 0.5 * (1.0 - sign * along);
                slopes[width] += slope * 0.5 * sign * across;
            }
            Instr::Exp([x]) => slopes[x] += slope * values[at],
            Instr::Expm1([x]) => slopes[x] += expm1_slope(slope, values[x], values[at]),
            Instr::Logistic([x]) => slopes[x] += slope * values[at] * (1.0 - values[at]),
            Instr::Ln([x]) => slopes[x] += slope / values[x],
            Instr::Relax([target, current, speed]) => {
                let gap = values[target] - values[current];
                slopes[target] += slope * values[speed];
                slopes[current] -= slope * values[speed];
                slopes[speed] += slope * gap;
            }
            Instr::Volume([amount]) => slopes[amount] += slope * partial_volume,
            Instr::Upwind([flow, from, from_water, to, to_water]) => {
                let (amount, water) = if values[flow] >= 0.0 {
                    (from, from_water)
                } else {
                    (to, to_water)
                };
                if values[water] > 0.0 {
                    let share = values[amount] / values[water];
                    slopes[flow] += slope * share;
                    slopes[amount] += slope * values[flow] / values[water];
                    slopes[water] -= slope * values[flow] * share / values[water];
                }
            }
        }
    }
}

pub(crate) struct Inputs<'a> {
    pub(crate) parameters: &'a [f64],
    pub(crate) frame: &'a DriveFrame,
    pub(crate) unknowns: &'a [f64],
    pub(crate) modes: &'a [usize],
    pub(crate) draws: &'a [f64],
    pub(crate) factors: &'a [f64],
}

fn excursion(
    law: LawName,
    context: Context,
    at: SimTime,
    value: f64,
    range: Validity,
) -> Option<ValidityExcursion> {
    let side = if value < f64::from_bits(range.lower) {
        ExcursionSide::Below
    } else if value > f64::from_bits(range.upper) {
        ExcursionSide::Above
    } else {
        return None;
    };
    Some(ValidityExcursion {
        law,
        context,
        at,
        side,
        value: Compensated::exact(value),
    })
}

/// A law's own value stays what a validity range judges.
fn positive_part(instance: &Instance, value: f64) -> f64 {
    if instance.rectified && value <= 0.0 {
        0.0
    } else {
        value
    }
}

struct Swept<'a> {
    at: usize,
    instance: &'a Instance,
    reads: Reads<'a>,
    slopes: &'a [f64],
    flat: bool,
}
impl Swept<'_> {
    fn slope(&self, slot: usize) -> f64 {
        if self.flat { 0.0 } else { self.slopes[slot] }
    }
}

impl CompiledBody {
    fn partial_volume(&self) -> f64 {
        (self.layout.schema.partial_volume.as_ref()).map_or(0.0, |coefficient| coefficient.value())
    }
    pub(crate) fn guard_gap(&self, guard: usize, inputs: &Inputs<'_>) -> Result<f64, Undefined> {
        self.boundary_value(guard, inputs, |_, _| {})
            .map(|value| self.guard_sign(guard) * value)
    }
    pub(crate) fn set_value(&self, set: usize, inputs: &Inputs<'_>) -> Result<f64, Undefined> {
        self.boundary_value(self.layout.guards.len() + set, inputs, |_, _| {})
    }
    pub(crate) fn sample_setter(
        &self,
        set: usize,
        inputs: &Inputs<'_>,
        context: Context,
        at: SimTime,
        excursions: &mut Vec<ValidityExcursion>,
    ) -> Result<f64, Undefined> {
        let index = self.layout.guards.len() + set;
        let NamedCode { law, code } = self.boundary_code(index);
        self.boundary_value(index, inputs, |value, operands| {
            for &range in &code.validity {
                excursions.extend(excursion(law, context, at, value, range));
            }
            for &(op, field, range) in &code.judged {
                excursions.extend(excursion(field, context, at, operands[op], range));
            }
        })
    }
    fn boundary_code(&self, index: usize) -> NamedCode<'_> {
        if let Some(guard) = self.layout.guards.get(index) {
            NamedCode {
                law: self.layout.modes[guard.variable].variable.law,
                code: &guard.code,
            }
        } else {
            let set = &self.layout.setters[index - self.layout.guards.len()];
            NamedCode {
                law: set.slot(&self.layout.rows).law,
                code: &set.code,
            }
        }
    }
    fn boundary_value(
        &self,
        guard: usize,
        inputs: &Inputs<'_>,
        judge: impl FnOnce(f64, &[f64]),
    ) -> Result<f64, Undefined> {
        let (arithmetic, reads) = self.tape.boundary(guard);
        let length = arithmetic.length as usize;
        let mut stack = [0.0; STACK_SLOTS];
        let mut heap = Vec::new();
        let values: &mut [f64] = if length <= STACK_SLOTS {
            &mut stack[..length]
        } else {
            heap.resize(length, 0.0);
            &mut heap
        };
        let value = forward(arithmetic, reads, inputs, self.partial_volume(), values)
            .map_err(|domain| self.guard_undefined(guard, inputs, domain))?;
        judge(value, values);
        Ok(value)
    }
    #[cold]
    fn guard_undefined(&self, guard: usize, inputs: &Inputs<'_>, domain: OperatorDomain) -> Undefined {
        let layout = self.boundary_code(guard);
        let mut law = layout.law;
        if !layout.code.origins.is_empty() {
            let (arithmetic, reads) = self.tape.boundary(guard);
            let op = refused_at(arithmetic, reads, inputs, self.partial_volume()) as usize;
            law = layout.code.origin(op).unwrap_or(law);
        }
        Undefined { law, domain }
    }
    fn guard_sign(&self, guard: usize) -> f64 {
        match self.layout.guards[guard].crossing {
            Crossing::Rising => 1.0,
            Crossing::Falling => -1.0,
        }
    }
    pub(crate) fn guard_slopes(&self, guard: usize, inputs: &Inputs<'_>) -> Result<GuardSlopes, Undefined> {
        self.boundary_slopes(guard, self.guard_sign(guard), inputs)
    }
    pub(crate) fn set_slopes(&self, set: usize, inputs: &Inputs<'_>) -> Result<GuardSlopes, Undefined> {
        self.boundary_slopes(self.layout.guards.len() + set, 1.0, inputs)
    }
    fn boundary_slopes(
        &self,
        guard: usize,
        sign: f64,
        inputs: &Inputs<'_>,
    ) -> Result<GuardSlopes, Undefined> {
        let (arithmetic, reads) = self.tape.boundary(guard);
        let length = arithmetic.length as usize;
        let (mut values_stack, mut slopes_stack) = ([0.0; STACK_SLOTS], [0.0; STACK_SLOTS]);
        let (mut values_heap, mut slopes_heap) = (Vec::new(), Vec::new());
        let (values, slopes): (&mut [f64], &mut [f64]) = if length <= STACK_SLOTS {
            (&mut values_stack[..length], &mut slopes_stack[..length])
        } else {
            values_heap.resize(length, 0.0);
            slopes_heap.resize(length, 0.0);
            (&mut values_heap, &mut slopes_heap)
        };
        let partial_volume = self.partial_volume();
        forward(arithmetic, reads, inputs, partial_volume, values)
            .map_err(|domain| self.guard_undefined(guard, inputs, domain))?;
        backward(arithmetic, values, partial_volume, slopes);
        let finite = |&(slot, index): &(u32, u32)| {
            let slot = slot as usize;
            if slopes[slot].is_finite() {
                Ok((index as usize, sign * slopes[slot]))
            } else {
                let layout = self.boundary_code(guard);
                let law = layout.law;
                let law = layout.code.origin(slot).unwrap_or(law);
                let domain = OperatorDomain::NonFinite;
                Err(Undefined { law, domain })
            }
        };
        let unknowns = reads.unknowns.iter().map(finite);
        let parameters = reads.parameters.iter().map(finite);
        Ok(GuardSlopes {
            unknowns: unknowns.collect::<Result<_, _>>()?,
            parameters: parameters.collect::<Result<_, _>>()?,
        })
    }
    pub(crate) fn guard_enclosure(
        &self,
        guard: usize,
        inputs: &Inputs<'_>,
        unknown: &dyn Fn(usize) -> Jet,
    ) -> Option<Jet> {
        let (arithmetic, reads) = self.tape.boundary(guard);
        let jet = enclosure::enclose(arithmetic, reads, inputs, unknown, self.partial_volume())?;
        Some(if self.guard_sign(guard) > 0.0 {
            jet
        } else {
            jet.negated()
        })
    }
    fn bound(bound: &Bound, inputs: &Inputs<'_>) -> f64 {
        match *bound {
            Bound::Parameter(parameter) => inputs.parameters[parameter.index()],
            Bound::Unknown(unknown) => inputs.unknowns[unknown.index()],
            Bound::Boundary(name) => inputs.frame.rate(name),
            Bound::Draw(stream) => inputs.draws[stream],
            Bound::Forcing(forcing) => inputs.factors[forcing],
            Bound::Gauge => 0.0,
            Bound::Height(axial) => inputs.frame.height(f64::from_bits(axial)),
            Bound::Lasting(input) => inputs.frame.lasting(input),
        }
    }
    #[cold]
    fn undefined(&self, at: usize, inputs: &Inputs<'_>, domain: OperatorDomain) -> Undefined {
        let instance = &self.layout.instances[at];
        let program = &self.layout.programs[instance.program.index()];
        if program.code.origins.is_empty() {
            return Undefined {
                law: program.law,
                domain,
            };
        }
        let (arithmetic, reads) = (self.tape.program(instance.program), self.tape.instance(at));
        let op = refused_at(arithmetic, reads, inputs, self.partial_volume()) as usize;
        self.undefined_at(instance, op, domain)
    }
    #[cold]
    fn undefined_at(&self, instance: &Instance, op: usize, domain: OperatorDomain) -> Undefined {
        let program = &self.layout.programs[instance.program.index()];
        let law = program.code.origin(op).unwrap_or(program.law);
        Undefined { law, domain }
    }
    pub(crate) fn instance_values(&self, inputs: &Inputs<'_>) -> Result<Vec<Option<f64>>, Undefined> {
        let partial_volume = self.partial_volume();
        if let Some(fast) = &self.tape.fast
            && self.tape.clean_inputs(inputs)
        {
            return self.instance_values_fast(fast, inputs, partial_volume);
        }
        let mut values = vec![0.0; self.tape.longest];
        let mut out = Vec::with_capacity(self.layout.instances.len() + self.tape.judged_total);
        let mut judged = Vec::with_capacity(self.tape.judged_total);
        for (at, instance) in self.layout.instances.iter().enumerate() {
            let program = &self.layout.programs[instance.program.index()];
            if !instance.holds(inputs.modes) {
                out.push(None);
                judged.extend(program.code.judged.iter().map(|_| None));
                continue;
            }
            let (arithmetic, reads) = (self.tape.program(instance.program), self.tape.instance(at));
            let value = forward(arithmetic, reads, inputs, partial_volume, &mut values);
            out.push(Some(value.map_err(|domain| self.undefined(at, inputs, domain))?));
            judged.extend(program.code.judged.iter().map(|&(op, ..)| Some(values[op])));
        }
        out.extend(judged);
        Ok(out)
    }
    #[inline(always)]
    fn eval_single_fast(
        &self,
        fast: &FastTape,
        at: usize,
        inst: FastInstance,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        values: &mut [f64; STACK_SLOTS],
    ) -> Result<f64, Undefined> {
        let parameters = inputs.parameters;
        let unknowns = inputs.unknowns;
        Ok(match inst.kind {
            FastKind::Zero => 0.0,
            FastKind::Upwind5(u) => {
                let flow = unknowns[usize::from(u[0])];
                let value = if flow > 0.0 {
                    let water = unknowns[usize::from(u[2])];
                    if water <= 0.0 {
                        return Err(self.undefined(at, inputs, OperatorDomain::Divisor));
                    }
                    flow * (unknowns[usize::from(u[1])] / water)
                } else if flow < 0.0 {
                    let water = unknowns[usize::from(u[4])];
                    if water <= 0.0 {
                        return Err(self.undefined(at, inputs, OperatorDomain::Divisor));
                    }
                    flow * (unknowns[usize::from(u[3])] / water)
                } else {
                    0.0
                };
                if !value.is_finite() {
                    return Err(self.undefined(at, inputs, OperatorDomain::NonFinite));
                }
                value
            }
            FastKind::ReadUnknown(u) => unknowns[usize::from(u)],
            FastKind::ReadParameter(p) => parameters[usize::from(p)],
            FastKind::General(general_at) => {
                let g = fast.generals[general_at as usize];
                for &(slot, index) in &fast.parameters[g.param_start as usize..g.param_end as usize] {
                    values[usize::from(slot)] = parameters[usize::from(index)];
                }
                for &(slot, index) in &fast.unknowns[g.unknown_start as usize..g.unknown_end as usize] {
                    values[usize::from(slot)] = unknowns[usize::from(index)];
                }
                let mut clean = true;
                if g.other_start != g.other_end {
                    for &(slot, bound) in &self.tape.others[g.other_start as usize..g.other_end as usize] {
                        match read(&bound, inputs) {
                            Some(value) if value.is_finite() => values[slot as usize] = value,
                            _ => clean = false,
                        }
                    }
                }
                if clean {
                    if g.hoist_finite {
                        if forward_fast_hoisted(
                            &fast.hoisted_steps[g.steps_start as usize..g.steps_end as usize],
                            partial_volume,
                            values,
                        )
                        .is_ok()
                        {
                            let out = values[usize::from(g.output)];
                            if out.abs() < f64::INFINITY {
                                return Ok(out);
                            }
                        }
                        let instance = &self.layout.instances[at];
                        let (arithmetic, reads) =
                            (self.tape.program(instance.program), self.tape.instance(at));
                        forward(arithmetic, reads, inputs, partial_volume, values)
                            .map_err(|domain| self.undefined(at, inputs, domain))?
                    } else {
                        forward_fast(
                            &fast.steps[g.steps_start as usize..g.steps_end as usize],
                            partial_volume,
                            values,
                        )
                        .map_err(|domain| self.undefined(at, inputs, domain))?;
                        values[usize::from(g.output)]
                    }
                } else {
                    let instance = &self.layout.instances[at];
                    let (arithmetic, reads) = (self.tape.program(instance.program), self.tape.instance(at));
                    forward(arithmetic, reads, inputs, partial_volume, values)
                        .map_err(|domain| self.undefined(at, inputs, domain))?
                }
            }
        })
    }
    fn instance_values_fast(
        &self,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
    ) -> Result<Vec<Option<f64>>, Undefined> {
        let mut values = [0.0; STACK_SLOTS];
        let mut out = Vec::with_capacity(fast.instances.len() + self.tape.judged_total);
        let has_judged = self.tape.judged_total > 0;
        let mut judged = Vec::with_capacity(self.tape.judged_total);
        let unknowns = inputs.unknowns;
        for &op in &fast.ops {
            match op {
                FastOp::Single(at) => {
                    let at = at as usize;
                    let inst = fast.instances[at];
                    if !inst.holds(inputs.modes) {
                        out.push(None);
                        if has_judged {
                            let range = &fast.judged_ranges[at];
                            judged.resize(judged.len() + (range.end - range.start) as usize, None);
                        }
                        continue;
                    }
                    let value = self.eval_single_fast(fast, at, inst, inputs, partial_volume, &mut values)?;
                    out.push(Some(value));
                    if has_judged {
                        let range = &fast.judged_ranges[at];
                        for &op in &fast.judged_ops[slice_range(range)] {
                            judged.push(Some(values[usize::from(op)]));
                        }
                    }
                }
                FastOp::Batch(batch_at) => {
                    let batch = fast.batches[batch_at as usize];
                    let solutes =
                        &fast.batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize];
                    if !batch.holds(inputs.modes) {
                        out.resize(out.len() + 1 + solutes.len(), None);
                        continue;
                    }
                    let flow = unknowns[usize::from(batch.flow)];
                    out.push(Some(flow));
                    if flow > 0.0 {
                        let water = unknowns[usize::from(batch.from_water)];
                        if water <= 0.0 {
                            return Err(self.undefined(
                                solutes[0].inst as usize,
                                inputs,
                                OperatorDomain::Divisor,
                            ));
                        }
                        for s in solutes {
                            let rate = flow * (unknowns[usize::from(s.from_amt)] / water);
                            if !rate.is_finite() {
                                return Err(self.undefined(
                                    s.inst as usize,
                                    inputs,
                                    OperatorDomain::NonFinite,
                                ));
                            }
                            out.push(Some(rate));
                        }
                    } else if flow < 0.0 {
                        let water = unknowns[usize::from(batch.to_water)];
                        if water <= 0.0 {
                            return Err(self.undefined(
                                solutes[0].inst as usize,
                                inputs,
                                OperatorDomain::Divisor,
                            ));
                        }
                        for s in solutes {
                            let rate = flow * (unknowns[usize::from(s.to_amt)] / water);
                            if !rate.is_finite() {
                                return Err(self.undefined(
                                    s.inst as usize,
                                    inputs,
                                    OperatorDomain::NonFinite,
                                ));
                            }
                            out.push(Some(rate));
                        }
                    } else {
                        out.resize(out.len() + solutes.len(), Some(0.0));
                    }
                }
            }
        }
        if has_judged {
            out.extend(judged);
        }
        Ok(out)
    }
    #[inline(always)]
    fn write_scaled_column(&self, columns: &mut [f64], column: ColumnId, value: f64) {
        columns[column.index()] = self.layout.columns[column.index()].turnovers(value);
    }
    #[inline(always)]
    fn store_target(&self, target: FastTarget, value: f64, columns: &mut [f64], rows: &mut [f64]) {
        match target {
            FastTarget::ColumnUnit(col) => columns[col as usize] = value,
            FastTarget::ColumnScaled(col) => self.write_scaled_column(columns, col, value),
            FastTarget::Row {
                index: row,
                rectified,
                ..
            } => {
                rows[row as usize] += if rectified && value <= 0.0 { 0.0 } else { value };
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn evaluate_stage(
        &self,
        inputs: &Inputs<'_>,
        derivative: &[f64],
    ) -> Result<StageValues, Undefined> {
        let clean = self.tape.clean_inputs(inputs);
        self.evaluate_stage_checked(inputs, derivative, clean)
    }
    #[cfg(test)]
    pub(crate) fn evaluate_stage_checked(
        &self,
        inputs: &Inputs<'_>,
        derivative: &[f64],
        clean: bool,
    ) -> Result<StageValues, Undefined> {
        let mut out = StageValues {
            columns: Vec::new(),
            rows: Vec::new(),
            residuals: Vec::new(),
        };
        self.evaluate_stage_into(inputs, derivative, clean, &mut out)?;
        Ok(out)
    }
    pub(crate) fn evaluate_stage_with(
        &self,
        inputs: &Inputs<'_>,
        derivative: &[f64],
        out: &mut StageValues,
    ) -> Result<(), Undefined> {
        let clean = self.tape.clean_inputs(inputs);
        self.evaluate_stage_into(inputs, derivative, clean, out)
    }
    #[inline(always)]
    fn load_quad_inputs(
        fast: &FastTape,
        quad: &FastQuad,
        inputs: &Inputs<'_>,
        values: &mut [[f64; 4]; STACK_SLOTS],
    ) -> Result<(), ()> {
        let parameters = inputs.parameters;
        let unknowns = inputs.unknowns;
        let p_slots = &fast.quad_param_slots[quad.param_slots_start as usize..quad.param_slots_end as usize];
        let p_idx = &fast.quad_param_indices
            [quad.param_indices_start as usize..quad.param_indices_start as usize + p_slots.len()];
        for (&slot, &[i0, i1, i2, i3]) in p_slots.iter().zip(p_idx) {
            values[usize::from(slot)] = [
                parameters[usize::from(i0)],
                parameters[usize::from(i1)],
                parameters[usize::from(i2)],
                parameters[usize::from(i3)],
            ];
        }
        let u_slots =
            &fast.quad_unknown_slots[quad.unknown_slots_start as usize..quad.unknown_slots_end as usize];
        let u_idx = &fast.quad_unknown_indices
            [quad.unknown_indices_start as usize..quad.unknown_indices_start as usize + u_slots.len()];
        for (&slot, &[i0, i1, i2, i3]) in u_slots.iter().zip(u_idx) {
            values[usize::from(slot)] = [
                unknowns[usize::from(i0)],
                unknowns[usize::from(i1)],
                unknowns[usize::from(i2)],
                unknowns[usize::from(i3)],
            ];
        }
        if quad.other_slots_start != quad.other_slots_end {
            let o_slots =
                &fast.quad_other_slots[quad.other_slots_start as usize..quad.other_slots_end as usize];
            let o_bounds = &fast.quad_other_bounds
                [quad.other_bounds_start as usize..quad.other_bounds_start as usize + o_slots.len()];
            for (&slot, &[b0, b1, b2, b3]) in o_slots.iter().zip(o_bounds) {
                let (Some(v0), Some(v1), Some(v2), Some(v3)) = (
                    read(&b0, inputs),
                    read(&b1, inputs),
                    read(&b2, inputs),
                    read(&b3, inputs),
                ) else {
                    return Err(());
                };
                let v = [v0, v1, v2, v3];
                if !all_finite_4(v) {
                    return Err(());
                }
                values[usize::from(slot)] = v;
            }
        }
        Ok(())
    }
    #[inline(always)]
    fn eval_quad_values(
        fast: &FastTape,
        quad: &FastQuad,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        values: &mut [[f64; 4]; STACK_SLOTS],
    ) -> Result<[f64; 4], ()> {
        Self::load_quad_inputs(fast, quad, inputs, values)?;
        forward_fast_hoisted_4(
            &fast.hoisted_steps[quad.steps_start as usize..quad.steps_end as usize],
            partial_volume,
            values,
        )?;
        let out = values[usize::from(quad.output)];
        if !all_finite_4(out) {
            return Err(());
        }
        Ok(out)
    }
    fn eval_jac_quads(
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        quad_slopes: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 4]; STACK_SLOTS];
        let mut slopes = [[0.0; 4]; STACK_SLOTS];
        for quad in &fast.stage_quads {
            if !quad.jac_safe {
                continue;
            }
            Self::load_quad_inputs(fast, quad, inputs, &mut values)?;
            forward_fast_unfused_hoisted_4(
                &fast.jac_steps[quad.raw_steps_start as usize..quad.raw_steps_end as usize],
                partial_volume,
                &mut values,
            )?;
            let out = values[usize::from(quad.jac_output)];
            if !all_finite_4(out) {
                return Err(());
            }
            let flat = [0, 1, 2, 3].map(|k| {
                matches!(
                    quad.targets[k],
                    FastTarget::Row { rectified: true, .. } if out[k] < 0.0
                )
            });
            let u_slots =
                &fast.quad_unknown_slots[quad.unknown_slots_start as usize..quad.unknown_slots_end as usize];
            if flat[0] & flat[1] & flat[2] & flat[3] {
                for off in quad.jac_slope_offsets {
                    quad_slopes[off as usize..off as usize + u_slots.len()].fill(0.0);
                }
                continue;
            }
            slopes[..=usize::from(quad.bwd_max_slot)].fill([0.0; 4]);
            slopes[usize::from(quad.jac_output)] = [
                if flat[0] { 0.0 } else { 1.0 },
                if flat[1] { 0.0 } else { 1.0 },
                if flat[2] { 0.0 } else { 1.0 },
                if flat[3] { 0.0 } else { 1.0 },
            ];
            backward_4(
                &fast.bwd_fast_steps[quad.bwd_fast_start as usize..quad.bwd_fast_end as usize],
                &values,
                partial_volume,
                &mut slopes,
            );
            let mut all_ok = true;
            for &slot in u_slots {
                all_ok &= all_finite_4(slopes[usize::from(slot)]);
            }
            if !all_ok {
                return Err(());
            }
            for lane in 0..4 {
                let dst = &mut quad_slopes[quad.jac_slope_offsets[lane] as usize
                    ..quad.jac_slope_offsets[lane] as usize + u_slots.len()];
                if flat[lane] {
                    dst.fill(0.0);
                } else {
                    for (out_slot, &slot) in dst.iter_mut().zip(u_slots) {
                        *out_slot = slopes[usize::from(slot)][lane];
                    }
                }
            }
        }
        Ok(())
    }
    fn eval_stage_quads(
        &self,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        columns: &mut [f64],
        rows: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 4]; STACK_SLOTS];
        for quad in &fast.stage_quads {
            let out = Self::eval_quad_values(fast, quad, inputs, partial_volume, &mut values)?;
            match quad.store {
                QuadStore::Columns(c) => {
                    columns[usize::from(c[0])] = out[0];
                    columns[usize::from(c[1])] = out[1];
                    columns[usize::from(c[2])] = out[2];
                    columns[usize::from(c[3])] = out[3];
                }
                QuadStore::RowsUnrectified(r) => {
                    rows[usize::from(r[0])] = 0.0 + out[0];
                    rows[usize::from(r[1])] = 0.0 + out[1];
                    rows[usize::from(r[2])] = 0.0 + out[2];
                    rows[usize::from(r[3])] = 0.0 + out[3];
                }
                QuadStore::RowsRectified(r) => {
                    rows[usize::from(r[0])] = if out[0] <= 0.0 { 0.0 } else { out[0] };
                    rows[usize::from(r[1])] = if out[1] <= 0.0 { 0.0 } else { out[1] };
                    rows[usize::from(r[2])] = if out[2] <= 0.0 { 0.0 } else { out[2] };
                    rows[usize::from(r[3])] = if out[3] <= 0.0 { 0.0 } else { out[3] };
                }
                QuadStore::Mixed(targets) => {
                    for (target, value) in targets.into_iter().zip(out) {
                        self.store_target(target, value, columns, rows);
                    }
                }
            }
        }
        Ok(())
    }
    fn eval_pub_quads(
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        first_algebraic: usize,
        algebraic: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 4]; STACK_SLOTS];
        for quad in &fast.stage_quads {
            if !quad.pub_safe {
                continue;
            }
            let out = Self::eval_quad_values(fast, quad, inputs, partial_volume, &mut values)?;
            for (target, value) in quad.targets.into_iter().zip(out) {
                if let FastTarget::Row {
                    index: row,
                    rectified,
                    ..
                } = target
                    && let Some(slot) = (row as usize).checked_sub(first_algebraic)
                {
                    algebraic[slot] += if rectified && value <= 0.0 { 0.0 } else { value };
                }
            }
        }
        Ok(())
    }
    #[inline(always)]
    fn load_pair_inputs(
        fast: &FastTape,
        pair: &FastPair,
        inputs: &Inputs<'_>,
        values: &mut [[f64; 2]; STACK_SLOTS],
    ) -> Result<(), ()> {
        let parameters = inputs.parameters;
        let unknowns = inputs.unknowns;
        let p_slots = &fast.quad_param_slots[pair.param_slots_start as usize..pair.param_slots_end as usize];
        let p_idx = &fast.pair_param_indices
            [pair.param_indices_start as usize..pair.param_indices_start as usize + p_slots.len()];
        for (&slot, &[i0, i1]) in p_slots.iter().zip(p_idx) {
            values[usize::from(slot)] = [parameters[usize::from(i0)], parameters[usize::from(i1)]];
        }
        let u_slots =
            &fast.quad_unknown_slots[pair.unknown_slots_start as usize..pair.unknown_slots_end as usize];
        let u_idx = &fast.pair_unknown_indices
            [pair.unknown_indices_start as usize..pair.unknown_indices_start as usize + u_slots.len()];
        for (&slot, &[i0, i1]) in u_slots.iter().zip(u_idx) {
            values[usize::from(slot)] = [unknowns[usize::from(i0)], unknowns[usize::from(i1)]];
        }
        if pair.other_slots_start != pair.other_slots_end {
            let o_slots =
                &fast.quad_other_slots[pair.other_slots_start as usize..pair.other_slots_end as usize];
            let o_bounds = &fast.pair_other_bounds
                [pair.other_bounds_start as usize..pair.other_bounds_start as usize + o_slots.len()];
            for (&slot, &[b0, b1]) in o_slots.iter().zip(o_bounds) {
                let (Some(v0), Some(v1)) = (read(&b0, inputs), read(&b1, inputs)) else {
                    return Err(());
                };
                let v = [v0, v1];
                if !all_finite_2(v) {
                    return Err(());
                }
                values[usize::from(slot)] = v;
            }
        }
        Ok(())
    }
    #[inline(always)]
    fn eval_pair_values(
        fast: &FastTape,
        pair: &FastPair,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        values: &mut [[f64; 2]; STACK_SLOTS],
    ) -> Result<[f64; 2], ()> {
        Self::load_pair_inputs(fast, pair, inputs, values)?;
        forward_fast_hoisted_2(
            &fast.hoisted_steps[pair.steps_start as usize..pair.steps_end as usize],
            partial_volume,
            values,
        )?;
        let out = values[usize::from(pair.output)];
        if !all_finite_2(out) {
            return Err(());
        }
        Ok(out)
    }
    fn eval_jac_pairs(
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        quad_slopes: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 2]; STACK_SLOTS];
        let mut slopes = [[0.0; 2]; STACK_SLOTS];
        for pair in &fast.stage_pairs {
            if !pair.jac_safe {
                continue;
            }
            Self::load_pair_inputs(fast, pair, inputs, &mut values)?;
            forward_fast_unfused_hoisted_2(
                &fast.jac_steps[pair.raw_steps_start as usize..pair.raw_steps_end as usize],
                partial_volume,
                &mut values,
            )?;
            let out = values[usize::from(pair.jac_output)];
            if !all_finite_2(out) {
                return Err(());
            }
            let flat = [0, 1].map(|k| {
                matches!(
                    pair.targets[k],
                    FastTarget::Row { rectified: true, .. } if out[k] < 0.0
                )
            });
            let u_slots =
                &fast.quad_unknown_slots[pair.unknown_slots_start as usize..pair.unknown_slots_end as usize];
            if flat[0] & flat[1] {
                for off in pair.jac_slope_offsets {
                    quad_slopes[off as usize..off as usize + u_slots.len()].fill(0.0);
                }
                continue;
            }
            slopes[..=usize::from(pair.bwd_max_slot)].fill([0.0; 2]);
            slopes[usize::from(pair.jac_output)] =
                [if flat[0] { 0.0 } else { 1.0 }, if flat[1] { 0.0 } else { 1.0 }];
            backward_2(
                &fast.bwd_fast_steps[pair.bwd_fast_start as usize..pair.bwd_fast_end as usize],
                &values,
                partial_volume,
                &mut slopes,
            );
            let mut all_ok = true;
            for &slot in u_slots {
                all_ok &= all_finite_2(slopes[usize::from(slot)]);
            }
            if !all_ok {
                return Err(());
            }
            for lane in 0..2 {
                let dst = &mut quad_slopes[pair.jac_slope_offsets[lane] as usize
                    ..pair.jac_slope_offsets[lane] as usize + u_slots.len()];
                if flat[lane] {
                    dst.fill(0.0);
                } else {
                    for (out_slot, &slot) in dst.iter_mut().zip(u_slots) {
                        *out_slot = slopes[usize::from(slot)][lane];
                    }
                }
            }
        }
        Ok(())
    }
    fn eval_stage_pairs(
        &self,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        columns: &mut [f64],
        rows: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 2]; STACK_SLOTS];
        for pair in &fast.stage_pairs {
            let out = Self::eval_pair_values(fast, pair, inputs, partial_volume, &mut values)?;
            match pair.store {
                PairStore::Columns(c) => {
                    columns[usize::from(c[0])] = out[0];
                    columns[usize::from(c[1])] = out[1];
                }
                PairStore::RowsUnrectified(r) => {
                    rows[usize::from(r[0])] = 0.0 + out[0];
                    rows[usize::from(r[1])] = 0.0 + out[1];
                }
                PairStore::RowsRectified(r) => {
                    rows[usize::from(r[0])] = if out[0] <= 0.0 { 0.0 } else { out[0] };
                    rows[usize::from(r[1])] = if out[1] <= 0.0 { 0.0 } else { out[1] };
                }
                PairStore::Mixed(targets) => {
                    for (target, value) in targets.into_iter().zip(out) {
                        self.store_target(target, value, columns, rows);
                    }
                }
            }
        }
        Ok(())
    }
    fn eval_pub_pairs(
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        first_algebraic: usize,
        algebraic: &mut [f64],
    ) -> Result<(), ()> {
        let mut values = [[0.0; 2]; STACK_SLOTS];
        for pair in &fast.stage_pairs {
            if !pair.pub_safe {
                continue;
            }
            let out = Self::eval_pair_values(fast, pair, inputs, partial_volume, &mut values)?;
            for (target, value) in pair.targets.into_iter().zip(out) {
                if let FastTarget::Row {
                    index: row,
                    rectified,
                    ..
                } = target
                    && let Some(slot) = (row as usize).checked_sub(first_algebraic)
                {
                    algebraic[slot] += if rectified && value <= 0.0 { 0.0 } else { value };
                }
            }
        }
        Ok(())
    }
    #[inline(always)]
    fn eval_unfused_ops(
        &self,
        ops: &[StageUnfusedOp],
        inputs: &Inputs<'_>,
        partial_volume: f64,
        values: &mut [f64; STACK_SLOTS],
        columns: &mut [f64],
        rows: &mut [f64],
    ) -> Result<(), Undefined> {
        let Some(fast) = self.tape.fast.as_ref() else {
            return Ok(());
        };
        let parameters = inputs.parameters;
        let unknowns = inputs.unknowns;
        for &op in ops {
            match op {
                StageUnfusedOp::CopyUnknownToCol(u, col) => {
                    columns[usize::from(col)] = unknowns[usize::from(u)];
                }
                StageUnfusedOp::CopyParamToCol(p, col) => {
                    columns[usize::from(col)] = parameters[usize::from(p)];
                }
                StageUnfusedOp::AddUnknownToRow(u, row) => {
                    rows[usize::from(row)] += unknowns[usize::from(u)];
                }
                StageUnfusedOp::AddParamToRow(p, row) => {
                    rows[usize::from(row)] += parameters[usize::from(p)];
                }
                StageUnfusedOp::Single(at) => {
                    let at = at as usize;
                    let inst = fast.instances[at];
                    if !inst.holds(inputs.modes) {
                        continue;
                    }
                    let value = self.eval_single_fast(fast, at, inst, inputs, partial_volume, values)?;
                    self.store_target(fast.targets[at], value, columns, rows);
                }
                StageUnfusedOp::Batch(batch_at) => {
                    let batch = fast.batches[batch_at as usize];
                    if !batch.holds(inputs.modes) {
                        continue;
                    }
                    let solutes =
                        &fast.batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize];
                    let flow = unknowns[usize::from(batch.flow)];
                    columns[batch.water_col as usize] = flow;
                    if flow > 0.0 {
                        let water = unknowns[usize::from(batch.from_water)];
                        if water <= 0.0 {
                            return Err(self.undefined(
                                solutes[0].inst as usize,
                                inputs,
                                OperatorDomain::Divisor,
                            ));
                        }
                        let mut check = 0.0;
                        for s in solutes {
                            let rate = flow * (unknowns[usize::from(s.from_amt)] / water);
                            check += rate;
                            columns[s.col as usize] = rate;
                        }
                        if !is_finite_fp(check) {
                            for s in solutes {
                                if !columns[s.col as usize].is_finite() {
                                    return Err(self.undefined(
                                        s.inst as usize,
                                        inputs,
                                        OperatorDomain::NonFinite,
                                    ));
                                }
                            }
                        }
                    } else if flow < 0.0 {
                        let water = unknowns[usize::from(batch.to_water)];
                        if water <= 0.0 {
                            return Err(self.undefined(
                                solutes[0].inst as usize,
                                inputs,
                                OperatorDomain::Divisor,
                            ));
                        }
                        let mut check = 0.0;
                        for s in solutes {
                            let rate = flow * (unknowns[usize::from(s.to_amt)] / water);
                            check += rate;
                            columns[s.col as usize] = rate;
                        }
                        if !is_finite_fp(check) {
                            for s in solutes {
                                if !columns[s.col as usize].is_finite() {
                                    return Err(self.undefined(
                                        s.inst as usize,
                                        inputs,
                                        OperatorDomain::NonFinite,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    #[inline(always)]
    fn apply_residual_col(&self, fast: &FastTape, op: ResidualColOp, rate: f64, residuals: &mut [f64]) {
        match op {
            ResidualColOp::NegPos(a, b) => {
                residuals[usize::from(a)] -= -rate;
                residuals[usize::from(b)] -= rate;
            }
            ResidualColOp::PosNeg(a, b) => {
                residuals[usize::from(a)] -= rate;
                residuals[usize::from(b)] -= -rate;
            }
            ResidualColOp::Neg(a) => {
                residuals[usize::from(a)] -= -rate;
            }
            ResidualColOp::Pos(a) => {
                residuals[usize::from(a)] -= rate;
            }
            ResidualColOp::General(col) => {
                for &ColumnTerm { row, coefficient, .. } in
                    &self.tape.column_terms[slice_range(&fast.col_term_ranges[col as usize])]
                {
                    residuals[row as usize] -= coefficient * rate;
                }
            }
        }
    }
    #[inline(always)]
    fn init_residuals_contiguous(&self, rows: &[f64], derivative: &[f64], out: &mut Vec<f64>) {
        let len = rows.len();
        if out.len() != len {
            out.clear();
            out.resize(len, 0.0);
        }
        let (a_end, m_end) = (self.tape.amounts_end, self.tape.memory_end);
        out[..a_end].copy_from_slice(&derivative[..a_end]);
        for ((dst, &value), &tangent) in out[a_end..m_end]
            .iter_mut()
            .zip(&rows[a_end..m_end])
            .zip(&derivative[a_end..m_end])
        {
            *dst = tangent - value;
        }
        out[m_end..].copy_from_slice(&rows[m_end..]);
    }
    pub(crate) fn evaluate_stage_into(
        &self,
        inputs: &Inputs<'_>,
        derivative: &[f64],
        clean: bool,
        out: &mut StageValues,
    ) -> Result<(), Undefined> {
        let partial_volume = self.partial_volume();
        if let Some(fast) = &self.tape.fast
            && clean
            && derivative.len() == self.layout.rows.len()
            && self.evaluate_stage_fast_into(fast, inputs, derivative, partial_volume, out)?
        {
            return Ok(());
        }
        let values = self.instance_values(inputs)?;
        let (columns, rows) = self.targets(&values);
        self.residuals_into(&columns, &rows, derivative, &mut out.residuals);
        out.columns = columns;
        out.rows = rows;
        Ok(())
    }
    fn evaluate_stage_fast_into(
        &self,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        derivative: &[f64],
        partial_volume: f64,
        out: &mut StageValues,
    ) -> Result<bool, Undefined> {
        reset_zeros(&mut out.columns, self.layout.columns.len());
        reset_zeros(&mut out.rows, self.layout.rows.len());
        let columns = out.columns.as_mut_slice();
        let rows = out.rows.as_mut_slice();
        if !fast.stage_quads.is_empty()
            && self
                .eval_stage_quads(fast, inputs, partial_volume, columns, rows)
                .is_err()
        {
            return Ok(false);
        }
        if !fast.stage_pairs.is_empty()
            && self
                .eval_stage_pairs(fast, inputs, partial_volume, columns, rows)
                .is_err()
        {
            return Ok(false);
        }
        let mut values = [0.0; STACK_SLOTS];
        let unknowns = inputs.unknowns;
        if fast.fused_stage {
            self.eval_unfused_ops(
                &fast.stage_prefix_ops,
                inputs,
                partial_volume,
                &mut values,
                columns,
                rows,
            )?;
            self.init_residuals_contiguous(rows, derivative, &mut out.residuals);
            let residuals = out.residuals.as_mut_slice();
            for (&rate, &col_op) in columns[..fast.fused_prefix_cols]
                .iter()
                .zip(&fast.residual_col_ops[..fast.fused_prefix_cols])
            {
                self.apply_residual_col(fast, col_op, rate, residuals);
            }
            for &op in &fast.stage_fused_ops {
                match op {
                    StageFusedOp::Batch(batch_at) => {
                        let batch = fast.batches[batch_at as usize];
                        let solutes =
                            &fast.batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize];
                        let flow = unknowns[usize::from(batch.flow)];
                        columns[batch.water_col as usize] = flow;
                        residuals[usize::from(batch.from_water)] -= -flow;
                        residuals[usize::from(batch.to_water)] -= flow;
                        if flow > 0.0 {
                            let water = unknowns[usize::from(batch.from_water)];
                            if water <= 0.0 {
                                return Err(self.undefined(
                                    solutes[0].inst as usize,
                                    inputs,
                                    OperatorDomain::Divisor,
                                ));
                            }
                            let mut check = 0.0;
                            for s in solutes {
                                let rate = flow * (unknowns[usize::from(s.from_amt)] / water);
                                check += rate;
                                columns[s.col as usize] = rate;
                                residuals[usize::from(s.from_amt)] -= -rate;
                                residuals[usize::from(s.to_amt)] -= rate;
                            }
                            if !is_finite_fp(check) {
                                for s in solutes {
                                    if !columns[s.col as usize].is_finite() {
                                        return Err(self.undefined(
                                            s.inst as usize,
                                            inputs,
                                            OperatorDomain::NonFinite,
                                        ));
                                    }
                                }
                            }
                        } else if flow < 0.0 {
                            let water = unknowns[usize::from(batch.to_water)];
                            if water <= 0.0 {
                                return Err(self.undefined(
                                    solutes[0].inst as usize,
                                    inputs,
                                    OperatorDomain::Divisor,
                                ));
                            }
                            let mut check = 0.0;
                            for s in solutes {
                                let rate = flow * (unknowns[usize::from(s.to_amt)] / water);
                                check += rate;
                                columns[s.col as usize] = rate;
                                residuals[usize::from(s.from_amt)] -= -rate;
                                residuals[usize::from(s.to_amt)] -= rate;
                            }
                            if !is_finite_fp(check) {
                                for s in solutes {
                                    if !columns[s.col as usize].is_finite() {
                                        return Err(self.undefined(
                                            s.inst as usize,
                                            inputs,
                                            OperatorDomain::NonFinite,
                                        ));
                                    }
                                }
                            }
                        } else {
                            let zero = 0.0_f64;
                            for s in solutes {
                                residuals[usize::from(s.from_amt)] -= -zero;
                                residuals[usize::from(s.to_amt)] -= zero;
                            }
                        }
                    }
                    StageFusedOp::Single(at) => {
                        let at = at as usize;
                        let inst = fast.instances[at];
                        let value =
                            self.eval_single_fast(fast, at, inst, inputs, partial_volume, &mut values)?;
                        let col = match fast.targets[at] {
                            FastTarget::ColumnUnit(col) => {
                                columns[col as usize] = value;
                                col as usize
                            }
                            FastTarget::ColumnScaled(col) => {
                                self.write_scaled_column(columns, col, value);
                                col.index()
                            }
                            FastTarget::Row { .. } => unreachable!(),
                        };
                        self.apply_residual_col(fast, fast.residual_col_ops[col], columns[col], residuals);
                    }
                    StageFusedOp::ColNegPos(col, a, b) => {
                        let rate = columns[col as usize];
                        residuals[usize::from(a)] -= -rate;
                        residuals[usize::from(b)] -= rate;
                    }
                    StageFusedOp::ColPosNeg(col, a, b) => {
                        let rate = columns[col as usize];
                        residuals[usize::from(a)] -= rate;
                        residuals[usize::from(b)] -= -rate;
                    }
                    StageFusedOp::ColumnGeneral(col) => {
                        let col = col as usize;
                        let rate = columns[col];
                        for &ColumnTerm { row, coefficient, .. } in
                            &self.tape.column_terms[slice_range(&fast.col_term_ranges[col])]
                        {
                            residuals[row as usize] -= coefficient * rate;
                        }
                    }
                }
            }
            return Ok(true);
        }
        self.eval_unfused_ops(
            &fast.stage_unfused_ops,
            inputs,
            partial_volume,
            &mut values,
            columns,
            rows,
        )?;
        if self.tape.contiguous_rows {
            self.init_residuals_contiguous(rows, derivative, &mut out.residuals);
            let residuals = out.residuals.as_mut_slice();
            for (&rate, &col_op) in columns.iter().zip(&fast.residual_col_ops) {
                self.apply_residual_col(fast, col_op, rate, residuals);
            }
        } else {
            self.residuals_into(columns, rows, derivative, &mut out.residuals);
        }
        Ok(true)
    }
    fn slopes(
        &self,
        inputs: &Inputs<'_>,
        mut each: impl FnMut(&Swept<'_>) -> Result<(), Undefined>,
    ) -> Result<(), Undefined> {
        let partial_volume = self.partial_volume();
        if let Some(fast) = &self.tape.fast
            && self.tape.clean_inputs(inputs)
        {
            return self.slopes_fast(fast, inputs, partial_volume, each);
        }
        let (mut values, mut slopes) = (vec![0.0; self.tape.longest], vec![0.0; self.tape.longest]);
        for (at, instance) in self.layout.instances.iter().enumerate() {
            if !instance.holds(inputs.modes) {
                continue;
            }
            let (arithmetic, reads) = (self.tape.program(instance.program), self.tape.instance(at));
            let value = forward(arithmetic, reads, inputs, partial_volume, &mut values)
                .map_err(|domain| self.undefined(at, inputs, domain))?;
            backward(arithmetic, &values, partial_volume, &mut slopes);
            let flat = positive_part(instance, value) != value;
            each(&Swept {
                at,
                instance,
                reads,
                slopes: &slopes,
                flat,
            })?;
        }
        Ok(())
    }
    #[inline(always)]
    fn slope_single_fast(
        &self,
        fast: &FastTape,
        at: usize,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        scratch: &mut SlopeScratch,
        mut each: impl FnMut(&Swept<'_>) -> Result<(), Undefined>,
    ) -> Result<(), Undefined> {
        let inst = fast.instances[at];
        let instance = &self.layout.instances[at];
        let (values, slopes) = (&mut scratch.values, &mut scratch.slopes);
        let (parameters, unknowns) = (inputs.parameters, inputs.unknowns);
        let reads = self.tape.instance(at);
        match inst.kind {
            FastKind::Zero => {
                each(&Swept {
                    at,
                    instance,
                    reads,
                    slopes,
                    flat: false,
                })?;
            }
            FastKind::Upwind5(u) => {
                let flow = unknowns[usize::from(u[0])];
                let mut upwind_slopes = [0.0; 5];
                let value = if flow >= 0.0 {
                    let (amount, water) = (unknowns[usize::from(u[1])], unknowns[usize::from(u[2])]);
                    let share = if water > 0.0 { amount / water } else { 0.0 };
                    let value = if flow == 0.0 {
                        0.0
                    } else if water <= 0.0 {
                        return Err(self.undefined(at, inputs, OperatorDomain::Divisor));
                    } else {
                        flow * share
                    };
                    if !value.is_finite() {
                        return Err(self.undefined(at, inputs, OperatorDomain::NonFinite));
                    }
                    if water > 0.0 {
                        upwind_slopes[0] += share;
                        upwind_slopes[1] += flow / water;
                        upwind_slopes[2] -= flow * share / water;
                    }
                    value
                } else {
                    let (amount, water) = (unknowns[usize::from(u[3])], unknowns[usize::from(u[4])]);
                    if water <= 0.0 {
                        return Err(self.undefined(at, inputs, OperatorDomain::Divisor));
                    }
                    let share = amount / water;
                    let value = flow * share;
                    if !value.is_finite() {
                        return Err(self.undefined(at, inputs, OperatorDomain::NonFinite));
                    }
                    upwind_slopes[0] += share;
                    upwind_slopes[3] += flow / water;
                    upwind_slopes[4] -= flow * share / water;
                    value
                };
                let flat = positive_part(instance, value) != value;
                each(&Swept {
                    at,
                    instance,
                    reads,
                    slopes: &upwind_slopes,
                    flat,
                })?;
            }
            FastKind::ReadUnknown(u) => {
                let value = unknowns[usize::from(u)];
                let flat = positive_part(instance, value) != value;
                let slot = reads.unknowns[0].0 as usize;
                slopes[slot] = 1.0;
                each(&Swept {
                    at,
                    instance,
                    reads,
                    slopes,
                    flat,
                })?;
            }
            FastKind::ReadParameter(p) => {
                let value = parameters[usize::from(p)];
                let flat = positive_part(instance, value) != value;
                let slot = reads.parameters[0].0 as usize;
                slopes[slot] = 1.0;
                each(&Swept {
                    at,
                    instance,
                    reads,
                    slopes,
                    flat,
                })?;
            }
            FastKind::General(general_at) => {
                let g = fast.generals[general_at as usize];
                let arithmetic = self.tape.program(instance.program);
                for &(slot, index) in &fast.parameters[g.param_start as usize..g.param_end as usize] {
                    values[usize::from(slot)] = parameters[usize::from(index)];
                }
                for &(slot, index) in &fast.unknowns[g.unknown_start as usize..g.unknown_end as usize] {
                    values[usize::from(slot)] = unknowns[usize::from(index)];
                }
                let mut clean = true;
                if g.other_start != g.other_end {
                    for &(slot, bound) in &self.tape.others[g.other_start as usize..g.other_end as usize] {
                        match read(&bound, inputs) {
                            Some(value) if value.is_finite() => values[slot as usize] = value,
                            _ => clean = false,
                        }
                    }
                }
                let value = if clean {
                    if g.hoist_finite {
                        if forward_stack_hoisted(arithmetic.steps, partial_volume, values).is_ok() {
                            let out = values[usize::from((arithmetic.length - 1) as u8)];
                            if out.abs() < f64::INFINITY {
                                out
                            } else {
                                forward(arithmetic, reads, inputs, partial_volume, values)
                                    .map_err(|domain| self.undefined(at, inputs, domain))?
                            }
                        } else {
                            forward(arithmetic, reads, inputs, partial_volume, values)
                                .map_err(|domain| self.undefined(at, inputs, domain))?
                        }
                    } else {
                        for &(slot, instr) in arithmetic.steps {
                            let val = apply(instr, values, partial_volume)
                                .map_err(|domain| self.undefined(at, inputs, domain))?;
                            values[usize::from(slot as u8)] = val;
                        }
                        values[usize::from((arithmetic.length - 1) as u8)]
                    }
                } else {
                    forward(arithmetic, reads, inputs, partial_volume, values)
                        .map_err(|domain| self.undefined(at, inputs, domain))?
                };
                backward_stack(arithmetic, values, partial_volume, slopes);
                let flat = positive_part(instance, value) != value;
                each(&Swept {
                    at,
                    instance,
                    reads,
                    slopes,
                    flat,
                })?;
            }
        }
        Ok(())
    }
    fn slopes_fast(
        &self,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        partial_volume: f64,
        mut each: impl FnMut(&Swept<'_>) -> Result<(), Undefined>,
    ) -> Result<(), Undefined> {
        let mut scratch = SlopeScratch {
            values: [0.0; STACK_SLOTS],
            slopes: [0.0; STACK_SLOTS],
        };
        for (at, &inst) in fast.instances.iter().enumerate() {
            if !inst.holds(inputs.modes) {
                continue;
            }
            self.slope_single_fast(fast, at, inputs, partial_volume, &mut scratch, &mut each)?;
        }
        Ok(())
    }
    #[inline(always)]
    fn jacobian_batch(
        &self,
        batch: TransportBatch,
        fast: &FastTape,
        inputs: &Inputs<'_>,
        values: &mut [f64],
    ) -> Result<(), Undefined> {
        if !batch.holds(inputs.modes) {
            return Ok(());
        }
        let unknowns = inputs.unknowns;
        let flow = unknowns[usize::from(batch.flow)];
        values[batch.water_j_from_flow as usize] -= -1.0;
        values[batch.water_j_to_flow as usize] -= 1.0;
        let range = batch.solutes_start as usize..batch.solutes_end as usize;
        let solutes = &fast.batch_solutes[range.clone()];
        let jac = &fast.batch_solutes_jac[range];
        if flow > 0.0 {
            let water = unknowns[usize::from(batch.from_water)];
            if water <= 0.0 {
                return Err(self.undefined(solutes[0].inst as usize, inputs, OperatorDomain::Divisor));
            }
            let alpha = flow / water;
            let mut check = alpha;
            for (s, j) in solutes.iter().zip(jac) {
                let share = unknowns[usize::from(s.from_amt)] / water;
                let value = flow * share;
                let d_water = 0.0 - flow * share / water;
                check += (value + share) + d_water;
                values[j.j_from_flow as usize] -= -share;
                values[j.j_to_flow as usize] -= share;
                values[j.j_from_from_amt as usize] -= -alpha;
                values[j.j_to_from_amt as usize] -= alpha;
                values[j.j_from_from_water as usize] -= -d_water;
                values[j.j_to_from_water as usize] -= d_water;
            }
            if !is_finite_fp(check) {
                for s in solutes {
                    let share = unknowns[usize::from(s.from_amt)] / water;
                    let value = flow * share;
                    if !value.is_finite() {
                        return Err(self.undefined(s.inst as usize, inputs, OperatorDomain::NonFinite));
                    }
                    let d_water = 0.0 - flow * share / water;
                    if !(share.is_finite() & alpha.is_finite() & d_water.is_finite()) {
                        let slot = if !share.is_finite() {
                            0
                        } else if !alpha.is_finite() {
                            1
                        } else {
                            2
                        };
                        return Err(self.undefined_at(
                            &self.layout.instances[s.inst as usize],
                            slot,
                            OperatorDomain::NonFinite,
                        ));
                    }
                }
            }
        } else if flow < 0.0 {
            let water = unknowns[usize::from(batch.to_water)];
            if water <= 0.0 {
                return Err(self.undefined(solutes[0].inst as usize, inputs, OperatorDomain::Divisor));
            }
            let alpha = flow / water;
            let mut check = alpha;
            for (s, j) in solutes.iter().zip(jac) {
                let share = unknowns[usize::from(s.to_amt)] / water;
                let value = flow * share;
                let d_water = 0.0 - flow * share / water;
                check += (value + share) + d_water;
                values[j.j_from_flow as usize] -= -share;
                values[j.j_to_flow as usize] -= share;
                values[j.j_from_to_amt as usize] -= -alpha;
                values[j.j_to_to_amt as usize] -= alpha;
                values[j.j_from_to_water as usize] -= -d_water;
                values[j.j_to_to_water as usize] -= d_water;
            }
            if !is_finite_fp(check) {
                for s in solutes {
                    let share = unknowns[usize::from(s.to_amt)] / water;
                    let value = flow * share;
                    if !value.is_finite() {
                        return Err(self.undefined(s.inst as usize, inputs, OperatorDomain::NonFinite));
                    }
                    let d_water = 0.0 - flow * share / water;
                    if !(share.is_finite() & alpha.is_finite() & d_water.is_finite()) {
                        let slot = if !share.is_finite() {
                            0
                        } else if !alpha.is_finite() {
                            3
                        } else {
                            4
                        };
                        return Err(self.undefined_at(
                            &self.layout.instances[s.inst as usize],
                            slot,
                            OperatorDomain::NonFinite,
                        ));
                    }
                }
            }
        } else {
            let water = unknowns[usize::from(batch.from_water)];
            if water > 0.0 {
                for (s, j) in solutes.iter().zip(jac) {
                    let share = unknowns[usize::from(s.from_amt)] / water;
                    if !share.is_finite() {
                        return Err(self.undefined_at(
                            &self.layout.instances[s.inst as usize],
                            0,
                            OperatorDomain::NonFinite,
                        ));
                    }
                    values[j.j_from_flow as usize] -= -share;
                    values[j.j_to_flow as usize] -= share;
                }
            }
        }
        Ok(())
    }
    pub(crate) fn jacobian(&self, inputs: &Inputs<'_>, shift: f64) -> Result<Vec<f64>, Undefined> {
        let clean = self.tape.clean_inputs(inputs);
        self.jacobian_checked(inputs, shift, clean)
    }
    pub(crate) fn jacobian_into(
        &self,
        inputs: &Inputs<'_>,
        shift: f64,
        values: &mut Vec<f64>,
        quad_slopes: &mut Vec<f64>,
    ) -> Result<(), Undefined> {
        let clean = self.tape.clean_inputs(inputs);
        self.jacobian_checked_into(inputs, shift, clean, values, quad_slopes)
    }
    pub(crate) fn jacobian_checked(
        &self,
        inputs: &Inputs<'_>,
        shift: f64,
        clean: bool,
    ) -> Result<Vec<f64>, Undefined> {
        let mut values = Vec::new();
        let mut quad_slopes = Vec::new();
        self.jacobian_checked_into(inputs, shift, clean, &mut values, &mut quad_slopes)?;
        Ok(values)
    }
    pub(crate) fn jacobian_checked_into(
        &self,
        inputs: &Inputs<'_>,
        shift: f64,
        clean: bool,
        values: &mut Vec<f64>,
        quad_slopes: &mut Vec<f64>,
    ) -> Result<(), Undefined> {
        enum TargetKind<'a> {
            Column(&'a crate::body::Column),
            Row(f64),
        }
        let scatter = |swept: &Swept<'_>, values: &mut [f64]| -> Result<(), Undefined> {
            let mut entries = self.tape.entries(swept.at).iter();
            let mut next = || *entries.next().expect("an entry per unknown read and term") as usize;
            let target = match swept.instance.target {
                Target::Column(column) => TargetKind::Column(&self.layout.columns[column.index()]),
                Target::Row(row) => TargetKind::Row(match self.layout.rows[row.index()].kind {
                    RowKind::Algebraic(_) => 1.0,
                    RowKind::Amount { .. } | RowKind::Memory(_) => -1.0,
                }),
            };
            for &(slot, _) in swept.reads.unknowns {
                let slot = slot as usize;
                let slope = swept.slope(slot);
                if !slope.is_finite() {
                    return Err(self.undefined_at(swept.instance, slot, OperatorDomain::NonFinite));
                }
                match target {
                    TargetKind::Column(column) => {
                        let slope = column.turnovers(slope);
                        for &(_, coefficient) in &column.terms {
                            values[next()] -= coefficient as f64 * slope;
                        }
                    }
                    TargetKind::Row(sign) => {
                        values[next()] += sign * slope;
                    }
                }
            }
            Ok(())
        };
        reset_zeros(values, self.layout.sparsity.unknowns.len());
        let mut fast_done = false;
        if let Some(fast) = &self.tape.fast
            && clean
        {
            let partial_volume = self.partial_volume();
            if quad_slopes.len() != fast.jac_quad_slopes_len {
                quad_slopes.clear();
                quad_slopes.resize(fast.jac_quad_slopes_len, 0.0);
            }
            let quads_ok = (fast.stage_quads.is_empty()
                || Self::eval_jac_quads(fast, inputs, partial_volume, quad_slopes).is_ok())
                && (fast.stage_pairs.is_empty()
                    || Self::eval_jac_pairs(fast, inputs, partial_volume, quad_slopes).is_ok());
            if quads_ok {
                fast_done = true;
                let mut scratch = SlopeScratch {
                    values: [0.0; STACK_SLOTS],
                    slopes: [0.0; STACK_SLOTS],
                };
                let all_entries = self.tape.entries.as_slice();
                for &op in &fast.jac_ops {
                    match op {
                        JacFastOp::Batch(batch_at) => {
                            self.jacobian_batch(fast.batches[batch_at as usize], fast, inputs, values)?;
                        }
                        JacFastOp::QuadRowPos {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            for (&slope, &entry) in
                                quad_slopes[off..off + n].iter().zip(&all_entries[es..es + n])
                            {
                                values[entry as usize] += slope;
                            }
                        }
                        JacFastOp::QuadRowNeg {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            for (&slope, &entry) in
                                quad_slopes[off..off + n].iter().zip(&all_entries[es..es + n])
                            {
                                values[entry as usize] += -slope;
                            }
                        }
                        JacFastOp::QuadColNegPos {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            let entries = &all_entries[es..es + 2 * n];
                            for (&slope, &[e0, e1]) in
                                quad_slopes[off..off + n].iter().zip(entries.as_chunks::<2>().0)
                            {
                                values[e0 as usize] -= -slope;
                                values[e1 as usize] -= slope;
                            }
                        }
                        JacFastOp::QuadColPosNeg {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            let entries = &all_entries[es..es + 2 * n];
                            for (&slope, &[e0, e1]) in
                                quad_slopes[off..off + n].iter().zip(entries.as_chunks::<2>().0)
                            {
                                values[e0 as usize] -= slope;
                                values[e1 as usize] -= -slope;
                            }
                        }
                        JacFastOp::QuadColNeg {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            for (&slope, &entry) in
                                quad_slopes[off..off + n].iter().zip(&all_entries[es..es + n])
                            {
                                values[entry as usize] -= -slope;
                            }
                        }
                        JacFastOp::QuadColPos {
                            off,
                            entry_start,
                            n_unk,
                        } => {
                            let (off, es, n) = (off as usize, entry_start as usize, usize::from(n_unk));
                            for (&slope, &entry) in
                                quad_slopes[off..off + n].iter().zip(&all_entries[es..es + n])
                            {
                                values[entry as usize] -= slope;
                            }
                        }
                        JacFastOp::ConstColNegPos(e0, e1) => {
                            values[e0 as usize] -= -1.0;
                            values[e1 as usize] -= 1.0;
                        }
                        JacFastOp::ConstColPosNeg(e0, e1) => {
                            values[e0 as usize] -= 1.0;
                            values[e1 as usize] -= -1.0;
                        }
                        JacFastOp::ConstRowPos(e0) => {
                            values[e0 as usize] += 1.0;
                        }
                        JacFastOp::ConstRowNeg(e0) => {
                            values[e0 as usize] += -1.0;
                        }
                        JacFastOp::QuadColGeneral(at) => {
                            let at = at as usize;
                            let inst = fast.instances[at];
                            let off = fast.jac_quad_offset[at] as usize;
                            let n_unk = match inst.kind {
                                FastKind::General(gi) => {
                                    let g = fast.generals[gi as usize];
                                    (g.unknown_end - g.unknown_start) as usize
                                }
                                _ => unreachable!(),
                            };
                            let lane_slopes = &quad_slopes[off..off + n_unk];
                            let entries = self.tape.entries(at);
                            match fast.targets[at] {
                                FastTarget::Row { algebraic, .. } => {
                                    let sign = if algebraic { 1.0 } else { -1.0 };
                                    for (&slope, &entry) in lane_slopes.iter().zip(entries) {
                                        values[entry as usize] += sign * slope;
                                    }
                                }
                                FastTarget::ColumnUnit(col) => {
                                    let terms = &self.tape.column_terms
                                        [slice_range(&fast.col_term_ranges[col as usize])];
                                    let mut e = entries.iter();
                                    for &slope in lane_slopes {
                                        for &ColumnTerm { coefficient, .. } in terms {
                                            let entry =
                                                *e.next().expect("an entry per unknown read and term");
                                            values[entry as usize] -= coefficient * slope;
                                        }
                                    }
                                }
                                FastTarget::ColumnScaled(_) => unreachable!(),
                            }
                        }
                        JacFastOp::Single(at) => {
                            let at = at as usize;
                            let inst = fast.instances[at];
                            if !inst.holds(inputs.modes) {
                                continue;
                            }
                            match inst.kind {
                                FastKind::Zero | FastKind::ReadParameter(_) => {}
                                FastKind::ReadUnknown(u) => match fast.targets[at] {
                                    FastTarget::Row {
                                        rectified, algebraic, ..
                                    } => {
                                        let value = inputs.unknowns[usize::from(u)];
                                        let slope = if rectified && value < 0.0 { 0.0 } else { 1.0 };
                                        let sign = if algebraic { 1.0 } else { -1.0 };
                                        values[self.tape.entries(at)[0] as usize] += sign * slope;
                                    }
                                    FastTarget::ColumnUnit(col) => {
                                        let terms = &self.tape.column_terms
                                            [slice_range(&fast.col_term_ranges[col as usize])];
                                        let entries = self.tape.entries(at);
                                        for (&ColumnTerm { coefficient, .. }, &entry) in
                                            terms.iter().zip(entries)
                                        {
                                            values[entry as usize] -= coefficient;
                                        }
                                    }
                                    FastTarget::ColumnScaled(_) => {
                                        self.slope_single_fast(
                                            fast,
                                            at,
                                            inputs,
                                            partial_volume,
                                            &mut scratch,
                                            |swept| scatter(swept, values),
                                        )?;
                                    }
                                },
                                FastKind::General(general_at) => {
                                    let g = fast.generals[general_at as usize];
                                    let unk =
                                        &fast.unknowns[g.unknown_start as usize..g.unknown_end as usize];
                                    if unk.is_empty() {
                                        self.eval_single_fast(
                                            fast,
                                            at,
                                            inst,
                                            inputs,
                                            partial_volume,
                                            &mut scratch.values,
                                        )?;
                                        continue;
                                    }
                                    let arithmetic =
                                        self.tape.arithmetic(&self.tape.programs[usize::from(g.program)]);
                                    for &(slot, index) in
                                        &fast.parameters[g.param_start as usize..g.param_end as usize]
                                    {
                                        scratch.values[usize::from(slot)] =
                                            inputs.parameters[usize::from(index)];
                                    }
                                    for &(slot, index) in unk {
                                        scratch.values[usize::from(slot)] =
                                            inputs.unknowns[usize::from(index)];
                                    }
                                    let mut read_clean = true;
                                    if g.other_start != g.other_end {
                                        for &(slot, bound) in
                                            &self.tape.others[g.other_start as usize..g.other_end as usize]
                                        {
                                            match read(&bound, inputs) {
                                                Some(v) if v.is_finite() => scratch.values[slot as usize] = v,
                                                _ => read_clean = false,
                                            }
                                        }
                                    }
                                    let mut used_fast_raw = false;
                                    let value = if read_clean {
                                        if g.hoist_finite {
                                            if forward_fast_unfused_hoisted(
                                                &fast.jac_steps
                                                    [g.raw_steps_start as usize..g.raw_steps_end as usize],
                                                partial_volume,
                                                &mut scratch.values,
                                            )
                                            .is_ok()
                                            {
                                                let out = scratch.values[usize::from(g.jac_output)];
                                                if is_finite_fp(out) {
                                                    used_fast_raw = true;
                                                    out
                                                } else {
                                                    forward(
                                                        arithmetic,
                                                        self.tape.instance(at),
                                                        inputs,
                                                        partial_volume,
                                                        &mut scratch.values,
                                                    )
                                                    .map_err(|domain| self.undefined(at, inputs, domain))?
                                                }
                                            } else {
                                                forward(
                                                    arithmetic,
                                                    self.tape.instance(at),
                                                    inputs,
                                                    partial_volume,
                                                    &mut scratch.values,
                                                )
                                                .map_err(|domain| self.undefined(at, inputs, domain))?
                                            }
                                        } else {
                                            for &(slot, instr) in arithmetic.steps {
                                                let val = apply(instr, &scratch.values, partial_volume)
                                                    .map_err(|domain| self.undefined(at, inputs, domain))?;
                                                scratch.values[usize::from(slot as u8)] = val;
                                            }
                                            scratch.values[usize::from((arithmetic.length - 1) as u8)]
                                        }
                                    } else {
                                        forward(
                                            arithmetic,
                                            self.tape.instance(at),
                                            inputs,
                                            partial_volume,
                                            &mut scratch.values,
                                        )
                                        .map_err(|domain| self.undefined(at, inputs, domain))?
                                    };
                                    let run_backward = |scratch: &mut SlopeScratch| {
                                        if used_fast_raw {
                                            scratch.slopes[..=usize::from(g.bwd_max_slot)].fill(0.0);
                                            scratch.slopes[usize::from(g.jac_output)] = 1.0;
                                            backward_1(
                                                &fast.bwd_fast_steps
                                                    [g.bwd_fast_start as usize..g.bwd_fast_end as usize],
                                                &scratch.values,
                                                partial_volume,
                                                &mut scratch.slopes,
                                            );
                                        } else {
                                            backward_stack(
                                                arithmetic,
                                                &scratch.values,
                                                partial_volume,
                                                &mut scratch.slopes,
                                            );
                                        }
                                    };
                                    match fast.targets[at] {
                                        FastTarget::Row {
                                            rectified, algebraic, ..
                                        } => {
                                            let sign = if algebraic { 1.0 } else { -1.0 };
                                            let entries = self.tape.entries(at);
                                            if rectified && value < 0.0 {
                                                let zero = sign * 0.0;
                                                for &entry in entries {
                                                    values[entry as usize] += zero;
                                                }
                                            } else {
                                                run_backward(&mut scratch);
                                                let mut finite = true;
                                                for &(slot, _) in unk {
                                                    finite &= is_finite_fp(scratch.slopes[usize::from(slot)]);
                                                }
                                                if finite {
                                                    for (&(slot, _), &entry) in unk.iter().zip(entries) {
                                                        values[entry as usize] +=
                                                            sign * scratch.slopes[usize::from(slot)];
                                                    }
                                                } else {
                                                    scatter(
                                                        &Swept {
                                                            at,
                                                            instance: &self.layout.instances[at],
                                                            reads: self.tape.instance(at),
                                                            slopes: &scratch.slopes,
                                                            flat: false,
                                                        },
                                                        values,
                                                    )?;
                                                }
                                            }
                                        }
                                        FastTarget::ColumnUnit(col) => {
                                            run_backward(&mut scratch);
                                            let mut finite = true;
                                            for &(slot, _) in unk {
                                                finite &= is_finite_fp(scratch.slopes[usize::from(slot)]);
                                            }
                                            if finite {
                                                let entries = self.tape.entries(at);
                                                match fast.residual_col_ops[col as usize] {
                                                    ResidualColOp::NegPos(..) => {
                                                        for (&(slot, _), &[e0, e1]) in
                                                            unk.iter().zip(entries.as_chunks::<2>().0)
                                                        {
                                                            let slope = scratch.slopes[usize::from(slot)];
                                                            values[e0 as usize] -= -slope;
                                                            values[e1 as usize] -= slope;
                                                        }
                                                    }
                                                    ResidualColOp::PosNeg(..) => {
                                                        for (&(slot, _), &[e0, e1]) in
                                                            unk.iter().zip(entries.as_chunks::<2>().0)
                                                        {
                                                            let slope = scratch.slopes[usize::from(slot)];
                                                            values[e0 as usize] -= slope;
                                                            values[e1 as usize] -= -slope;
                                                        }
                                                    }
                                                    ResidualColOp::Neg(..) => {
                                                        for (&(slot, _), &entry) in unk.iter().zip(entries) {
                                                            values[entry as usize] -=
                                                                -scratch.slopes[usize::from(slot)];
                                                        }
                                                    }
                                                    ResidualColOp::Pos(..) => {
                                                        for (&(slot, _), &entry) in unk.iter().zip(entries) {
                                                            values[entry as usize] -=
                                                                scratch.slopes[usize::from(slot)];
                                                        }
                                                    }
                                                    ResidualColOp::General(_) => {
                                                        let terms = &self.tape.column_terms[slice_range(
                                                            &fast.col_term_ranges[col as usize],
                                                        )];
                                                        let mut e = entries.iter();
                                                        for &(slot, _) in unk {
                                                            let slope = scratch.slopes[usize::from(slot)];
                                                            for &ColumnTerm { coefficient, .. } in terms {
                                                                let entry = *e.next().expect(
                                                                    "an entry per unknown read and term",
                                                                );
                                                                values[entry as usize] -= coefficient * slope;
                                                            }
                                                        }
                                                    }
                                                }
                                            } else {
                                                scatter(
                                                    &Swept {
                                                        at,
                                                        instance: &self.layout.instances[at],
                                                        reads: self.tape.instance(at),
                                                        slopes: &scratch.slopes,
                                                        flat: false,
                                                    },
                                                    values,
                                                )?;
                                            }
                                        }
                                        FastTarget::ColumnScaled(_) => {
                                            let instance = &self.layout.instances[at];
                                            let flat = positive_part(instance, value) != value;
                                            if !flat {
                                                run_backward(&mut scratch);
                                            }
                                            scatter(
                                                &Swept {
                                                    at,
                                                    instance,
                                                    reads: self.tape.instance(at),
                                                    slopes: &scratch.slopes,
                                                    flat,
                                                },
                                                values,
                                            )?;
                                        }
                                    }
                                }
                                FastKind::Upwind5(_) => {
                                    self.slope_single_fast(
                                        fast,
                                        at,
                                        inputs,
                                        partial_volume,
                                        &mut scratch,
                                        |swept| scatter(swept, values),
                                    )?;
                                }
                            }
                        }
                    }
                }
            }
        }
        if !fast_done {
            self.slopes(inputs, |swept| scatter(swept, values))?;
        }
        for &entry in &self.tape.diagonals {
            values[entry as usize] += shift;
        }
        Ok(())
    }
    /// `dF/dp` per row, for one fit: every slot it fills moves together.
    pub(crate) fn parameter_slopes(
        &self,
        inputs: &Inputs<'_>,
        slots: &[ParameterId],
    ) -> Result<Vec<f64>, Undefined> {
        let mut slopes = vec![0.0; self.layout.rows.len()];
        self.slopes(inputs, |swept| {
            let fitted = (swept.reads.parameters.iter())
                .filter(|&&(_, parameter)| slots.contains(&ParameterId::at(parameter as usize)));
            let slope: f64 = fitted.map(|&(slot, _)| swept.slope(slot as usize)).sum();
            match swept.instance.target {
                Target::Column(column) => {
                    let column = &self.layout.columns[column.index()];
                    let slope = column.turnovers(slope);
                    for &(row, coefficient) in &column.terms {
                        slopes[row.index()] -= coefficient as f64 * slope;
                    }
                }
                Target::Row(row) => {
                    let sign = match self.layout.rows[row.index()].kind {
                        RowKind::Algebraic(_) => 1.0,
                        RowKind::Amount { .. } | RowKind::Memory(_) => -1.0,
                    };
                    slopes[row.index()] += sign * slope;
                }
            }
            Ok(())
        })?;
        Ok(slopes)
    }
    pub(crate) fn targets(&self, values: &[Option<f64>]) -> (Vec<f64>, Vec<f64>) {
        let mut columns = vec![0.0; self.layout.columns.len()];
        let mut rows = vec![0.0; self.layout.rows.len()];
        for (instance, value) in self.layout.instances.iter().zip(values) {
            let Some(value) = *value else { continue };
            match instance.target {
                Target::Column(column) => self.write_scaled_column(&mut columns, column, value),
                Target::Row(row) => rows[row.index()] += positive_part(instance, value),
            }
        }
        (columns, rows)
    }
    #[cfg(test)]
    pub(crate) fn residuals(&self, columns: &[f64], rows: &[f64], derivative: &[f64]) -> Vec<f64> {
        let mut residuals = Vec::with_capacity(rows.len());
        self.residuals_into(columns, rows, derivative, &mut residuals);
        residuals
    }
    fn residuals_into(&self, columns: &[f64], rows: &[f64], derivative: &[f64], residuals: &mut Vec<f64>) {
        residuals.clear();
        residuals.reserve(rows.len());
        if self.tape.contiguous_rows && rows.len() == self.layout.rows.len() && derivative.len() == rows.len()
        {
            residuals.extend_from_slice(&derivative[..self.tape.amounts_end]);
            for (&value, &tangent) in rows[self.tape.amounts_end..self.tape.memory_end]
                .iter()
                .zip(&derivative[self.tape.amounts_end..self.tape.memory_end])
            {
                residuals.push(tangent - value);
            }
            residuals.extend_from_slice(&rows[self.tape.memory_end..]);
        } else {
            for (row, (&value, &tangent)) in self.layout.rows.iter().zip(rows.iter().zip(derivative)) {
                residuals.push(match row.kind {
                    RowKind::Amount { .. } => tangent,
                    RowKind::Memory(_) => tangent - value,
                    RowKind::Algebraic(_) => value,
                });
            }
        }
        if columns.len() == self.layout.columns.len() {
            for &ColumnTerm {
                column,
                row,
                coefficient,
            } in &self.tape.column_terms
            {
                residuals[row as usize] -= coefficient * columns[column as usize];
            }
        } else {
            for (column, &rate) in self.layout.columns.iter().zip(columns) {
                for &(row, coefficient) in &column.terms {
                    residuals[row.index()] -= coefficient as f64 * rate;
                }
            }
        }
    }
    fn push_validity(
        &self,
        instance: &Instance,
        value: f64,
        unknowns: &[f64],
        at: SimTime,
        excursions: &mut Vec<ValidityExcursion>,
    ) {
        let program = &self.layout.programs[instance.program.index()];
        let value = match instance.target {
            Target::Row(row) if program.code.defines => unknowns[row.index()],
            _ => value,
        };
        for &range in &program.code.validity {
            excursions.extend(excursion(program.law, instance.context, at, value, range));
        }
    }
    fn push_judged(&self, tail: &[Option<f64>], at: SimTime, excursions: &mut Vec<ValidityExcursion>) {
        let judged = (self.layout.instances.iter()).flat_map(|instance| {
            let program = &self.layout.programs[instance.program.index()];
            (program.code.judged.iter()).map(move |&(_, law, range)| (instance.context, law, range))
        });
        let mut reported: Vec<(LawName, Context, Validity)> = Vec::new();
        for ((context, law, range), value) in judged.zip(tail) {
            if let Some(value) = *value
                && !reported.contains(&(law, context, range))
            {
                reported.push((law, context, range));
                excursions.extend(excursion(law, context, at, value, range));
            }
        }
    }
    pub(crate) fn excursions(
        &self,
        values: &[Option<f64>],
        unknowns: &[f64],
        at: SimTime,
    ) -> Vec<ValidityExcursion> {
        let mut excursions = Vec::new();
        for (instance, value) in self.layout.instances.iter().zip(values) {
            let Some(value) = *value else { continue };
            self.push_validity(instance, value, unknowns, at, &mut excursions);
        }
        let tail = &values[self.layout.instances.len().min(values.len())..];
        self.push_judged(tail, at, &mut excursions);
        excursions
    }
    pub(crate) fn evaluate_published_checked(
        &self,
        inputs: &Inputs<'_>,
        first_algebraic: usize,
        at: SimTime,
        clean: bool,
    ) -> Result<PublishedEval, Undefined> {
        let algebraic_rows = self.layout.rows.len() - first_algebraic;
        let partial_volume = self.partial_volume();
        if let Some(fast) = &self.tape.fast
            && clean
        {
            let mut algebraic = vec![0.0; algebraic_rows];
            let quads_ok = (fast.stage_quads.is_empty()
                || Self::eval_pub_quads(fast, inputs, partial_volume, first_algebraic, &mut algebraic)
                    .is_ok())
                && (fast.stage_pairs.is_empty()
                    || Self::eval_pub_pairs(fast, inputs, partial_volume, first_algebraic, &mut algebraic)
                        .is_ok());
            if quads_ok {
                let mut excursions = Vec::new();
                let mut judged_tail = vec![None; self.tape.judged_total];
                let mut values = [0.0; STACK_SLOTS];
                let unknowns = inputs.unknowns;
                for &op in &fast.ops {
                    match op {
                        FastOp::Batch(batch_at) => {
                            const SAFE_BOUND: f64 = 1e100;
                            const SAFE_WATER: f64 = 1e-100;
                            let batch = fast.batches[batch_at as usize];
                            if !batch.holds(inputs.modes) {
                                continue;
                            }
                            let solutes =
                                &fast.batch_solutes[batch.solutes_start as usize..batch.solutes_end as usize];
                            let flow = unknowns[usize::from(batch.flow)];
                            if flow > 0.0 {
                                let water = unknowns[usize::from(batch.from_water)];
                                if water <= 0.0 {
                                    return Err(self.undefined(
                                        solutes[0].inst as usize,
                                        inputs,
                                        OperatorDomain::Divisor,
                                    ));
                                }
                                let mut safe = water >= SAFE_WATER && flow <= SAFE_BOUND;
                                if safe {
                                    for s in solutes {
                                        safe &= unknowns[usize::from(s.from_amt)].abs() <= SAFE_BOUND;
                                    }
                                }
                                if !safe {
                                    for s in solutes {
                                        let rate = flow * (unknowns[usize::from(s.from_amt)] / water);
                                        if !rate.is_finite() {
                                            return Err(self.undefined(
                                                s.inst as usize,
                                                inputs,
                                                OperatorDomain::NonFinite,
                                            ));
                                        }
                                    }
                                }
                            } else if flow < 0.0 {
                                let water = unknowns[usize::from(batch.to_water)];
                                if water <= 0.0 {
                                    return Err(self.undefined(
                                        solutes[0].inst as usize,
                                        inputs,
                                        OperatorDomain::Divisor,
                                    ));
                                }
                                let mut safe = water >= SAFE_WATER && -flow <= SAFE_BOUND;
                                if safe {
                                    for s in solutes {
                                        safe &= unknowns[usize::from(s.to_amt)].abs() <= SAFE_BOUND;
                                    }
                                }
                                if !safe {
                                    for s in solutes {
                                        let rate = flow * (unknowns[usize::from(s.to_amt)] / water);
                                        if !rate.is_finite() {
                                            return Err(self.undefined(
                                                s.inst as usize,
                                                inputs,
                                                OperatorDomain::NonFinite,
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                        FastOp::Single(idx) => {
                            let idx = idx as usize;
                            if fast.in_pub_quad[idx] {
                                continue;
                            }
                            let inst = fast.instances[idx];
                            if !inst.holds(inputs.modes) {
                                continue;
                            }
                            let algebraic_slot = match fast.targets[idx] {
                                FastTarget::Row {
                                    index: row,
                                    rectified,
                                    ..
                                } => (row as usize)
                                    .checked_sub(first_algebraic)
                                    .map(|slot| (slot, rectified)),
                                FastTarget::ColumnUnit(_) | FastTarget::ColumnScaled(_) => None,
                            };
                            let has_judged = self.tape.judged_total > 0 && {
                                let r = &fast.judged_ranges[idx];
                                r.start != r.end
                            };
                            if algebraic_slot.is_none()
                                && !fast.has_validity[idx]
                                && !has_judged
                                && matches!(
                                    inst.kind,
                                    FastKind::Zero | FastKind::ReadUnknown(_) | FastKind::ReadParameter(_)
                                )
                            {
                                continue;
                            }
                            let value =
                                self.eval_single_fast(fast, idx, inst, inputs, partial_volume, &mut values)?;
                            if let Some((slot, rectified)) = algebraic_slot {
                                algebraic[slot] += if rectified && value <= 0.0 { 0.0 } else { value };
                            }
                            if fast.has_validity[idx] {
                                self.push_validity(
                                    &self.layout.instances[idx],
                                    value,
                                    unknowns,
                                    at,
                                    &mut excursions,
                                );
                            }
                            if has_judged {
                                let jrange = &fast.judged_ranges[idx];
                                for j in jrange.start as usize..jrange.end as usize {
                                    judged_tail[j] = Some(values[usize::from(fast.judged_ops[j])]);
                                }
                            }
                        }
                    }
                }
                if self.tape.judged_total > 0 {
                    self.push_judged(&judged_tail, at, &mut excursions);
                }
                return Ok(PublishedEval {
                    algebraic,
                    excursions,
                });
            }
        }
        let published = self.instance_values(inputs)?;
        let mut algebraic = vec![0.0; algebraic_rows];
        for (instance, value) in self.layout.instances.iter().zip(&published) {
            let Some(value) = *value else { continue };
            if let Target::Row(row) = instance.target
                && let Some(slot) = row.index().checked_sub(first_algebraic)
            {
                algebraic[slot] += if instance.rectified && value <= 0.0 {
                    0.0
                } else {
                    value
                };
            }
        }
        let excursions = self.excursions(&published, inputs.unknowns, at);
        Ok(PublishedEval {
            algebraic,
            excursions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Inputs, Instr};
    use crate::body::{Bound, Target};
    use crate::boundary::DriveFrame;
    use crate::law::Op;
    use crate::*;
    use core::fmt::Write;

    const NOT_FINITE_OR_EDGE: [f64; 7] = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0,
        -0.0,
        -1.0,
        1e-310,
    ];

    fn measure<U: Dimension>(value: f64) -> Measure<U> {
        Measure::new(value).expect("finite")
    }

    fn memory(local: &'static str) -> RowKind {
        RowKind::Memory(LawName { owner: "NS", local }.into())
    }

    fn algebraic(local: &'static str) -> RowKind {
        RowKind::Algebraic(LawName { owner: "NS", local }.into())
    }

    fn reads_before_a_divide() -> (CompiledBody, BoundParameters) {
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let body = assemble(schema, |mut body| {
            let (mut laws, _ports) = body.nervous()?.parts();
            let x = laws.state::<Dimensionless>("x", Admissible::finite());
            let y = laws.state::<Dimensionless>("y", Admissible::finite());
            let z = laws.state::<Dimensionless>("z", Admissible::finite());
            let u = laws.state::<Dimensionless>("u", Admissible::finite());
            let v = laws.state::<Dimensionless>("v", Admissible::finite());
            let q = laws.algebraic::<Dimensionless>("q", Admissible::finite());
            let p = laws.parameter::<Dimensionless>(ParameterKey::new("ns.p"), Admissible::positive());
            let speed =
                laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.speed"), Admissible::positive());
            let tail = laws.parameter::<Dimensionless>(ParameterKey::new("ns.tail"), Admissible::positive());
            let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
            let x_rate = laws.kernel(|mut k| {
                let rate = k.parameter(&speed);
                let read = k.state(&x);
                let numerator = k.parameter(&p);
                let divisor = k.state(&y);
                let quotient = k.divide(numerator, divisor);
                let quotient = k.as_dimension::<_, Dimensionless>(quotient);
                let sum = k.add(read, quotient);
                let scaled = k.scale(rate, sum);
                k.finish(scaled, laws.every_mode(), wave)
            });
            laws.memory_rate(&x, x_rate);
            let y_rate = laws.kernel(|mut k| {
                let rate = k.parameter(&speed);
                let read = k.state(&y);
                let log = k.ln(read);
                let scaled = k.scale(rate, log);
                k.finish(scaled, laws.every_mode(), wave)
            });
            laws.memory_rate(&y, y_rate);
            let z_rate = laws.kernel(|mut k| {
                let rate = k.parameter(&speed);
                let held = k.state(&y);
                let relaxed = k.relax(held, held, rate);
                let read = k.state(&x);
                let square = k.scale(read, read);
                let rate = k.parameter(&speed);
                let scaled = k.scale(rate, square);
                let sum = k.add(relaxed, scaled);
                k.finish(sum, laws.every_mode(), wave)
            });
            laws.memory_rate(&z, z_rate);
            let u_rate = laws.kernel(|mut k| {
                let rate = k.parameter(&speed);
                let held = k.state(&u);
                let numerator = k.parameter(&p);
                let divisor = k.state(&y);
                let quotient = k.divide(numerator, divisor);
                let quotient = k.as_dimension::<_, Dimensionless>(quotient);
                let late = k.parameter(&tail);
                let inner = k.add(quotient, late);
                let sum = k.add(held, inner);
                let scaled = k.scale(rate, sum);
                k.finish(scaled, laws.every_mode(), wave)
            });
            laws.memory_rate(&u, u_rate);
            let v_rate = laws.kernel(|mut k| {
                let rate = k.parameter(&speed);
                let numerator = k.parameter(&p);
                let divisor = k.state(&v);
                let quotient = k.divide(numerator, divisor);
                let quotient = k.as_dimension::<_, Dimensionless>(quotient);
                let nothing = k.subtract(quotient, quotient);
                let scaled = k.scale(rate, nothing);
                k.finish(scaled, laws.every_mode(), wave)
            });
            laws.memory_rate(&v, v_rate);
            let q_residual = laws.kernel(|mut k| {
                let read = k.algebraic(&q);
                k.finish(read, laws.every_mode(), wave)
            });
            laws.residual(&q, q_residual);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let mut packet: ParameterPacket<SyntheticFixture> = ParameterPacket::new();
        let synthetic = "synthetic";
        let dimensionless = |value| measure::<Dimensionless>(value);
        (packet.synthetic(
            ParameterKey::new("ns.p"),
            Binding::Body,
            dimensionless(0.5),
            synthetic,
        ))
        .expect("once");
        let speed = measure::<Rate<Dimensionless>>(0.7);
        (packet.synthetic(ParameterKey::new("ns.speed"), Binding::Body, speed, synthetic)).expect("once");
        (packet.synthetic(
            ParameterKey::new("ns.tail"),
            Binding::Body,
            dimensionless(0.3),
            synthetic,
        ))
        .expect("once");
        for (local, start) in [("x", 0.4), ("y", 1.5), ("z", -0.75), ("u", 0.6), ("v", 2.0)] {
            (packet.start(memory(local), dimensionless(start), synthetic)).expect("once");
        }
        (packet.start(algebraic("q"), dimensionless(0.25), synthetic)).expect("once");
        let bound = body.bind(packet).expect("bound");
        (body, bound)
    }

    fn outcome(body: &CompiledBody, modes: &[usize], parameters: &[f64], unknowns: &[f64]) -> String {
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters,
            frame: &frame,
            unknowns,
            modes,
            draws: &[],
            factors: &[],
        };
        let hex = |value: f64| format!("{:016x}", value.to_bits());
        let listed = |values: &[f64]| {
            values
                .iter()
                .map(|value| hex(*value))
                .collect::<Vec<_>>()
                .join(",")
        };
        let values = match body.instance_values(&inputs) {
            Ok(values) => (values.iter())
                .map(|value| value.map_or_else(|| "none".to_string(), hex))
                .collect::<Vec<_>>()
                .join(","),
            Err(undefined) => format!("{undefined:?}"),
        };
        let jacobian = match body.jacobian(&inputs, 2.0) {
            Ok(values) => listed(&values),
            Err(undefined) => format!("{undefined:?}"),
        };
        let fits = (0..parameters.len()).map(|slot| {
            match body.parameter_slopes(&inputs, &[ParameterId::at(slot)]) {
                Ok(values) => listed(&values),
                Err(undefined) => format!("{undefined:?}"),
            }
        });
        format!(
            "values {values}; jacobian {jacobian}; fits {}",
            fits.collect::<Vec<_>>().join(" | ")
        )
    }

    fn failed(law: &str, domain: &str) -> String {
        format!("values Undefined {{ law: LawName {{ owner: \"NS\", local: \"{law}\" }}, domain: {domain} }}")
    }

    #[test]
    fn a_value_that_is_not_finite_fails_at_the_read_that_takes_it() {
        let (body, bound) = reads_before_a_divide();
        let rows = body.rows();
        let slot = |kind: RowKind| rows.iter().position(|row| row.kind() == kind).expect("a row");
        let (u, v, y, q) = (
            slot(memory("u")),
            slot(memory("v")),
            slot(memory("y")),
            slot(algebraic("q")),
        );
        let start: Vec<f64> = rows.iter().map(|row| bound.starts[row.id().index()]).collect();
        let (modes, parameters) = (&bound.modes, &bound.values);
        let tail = parameters.len() - 1;
        let mut trace = String::new();
        let mut named = |label: &str, parameters: &[f64], unknowns: &[f64]| {
            let seen = outcome(&body, modes, parameters, unknowns);
            writeln!(trace, "{label}: {seen}").expect("a string takes it");
            seen
        };
        named("start", parameters, &start);
        for at in 0..start.len() {
            for value in NOT_FINITE_OR_EDGE {
                let mut unknowns = start.clone();
                unknowns[at] = value;
                named(
                    &format!("unknown {at} {:016x}", value.to_bits()),
                    parameters,
                    &unknowns,
                );
            }
            for other in (0..start.len()).filter(|other| *other != at) {
                let mut unknowns = start.clone();
                (unknowns[at], unknowns[other]) = (f64::NAN, -1.0);
                named(&format!("unknown {at} nan, {other} -1"), parameters, &unknowns);
            }
        }
        for at in 0..parameters.len() {
            for value in NOT_FINITE_OR_EDGE {
                let mut changed = parameters.clone();
                changed[at] = value;
                named(
                    &format!("parameter {at} {:016x}", value.to_bits()),
                    &changed,
                    &start,
                );
            }
        }
        let mut unknowns = start.clone();
        (unknowns[u], unknowns[y]) = (f64::NAN, -1.0);
        let seen = named("a read before a failing divide", parameters, &unknowns);
        assert!(seen.starts_with(&failed("u", "NonFinite")), "{seen}");
        let (mut changed, mut unknowns) = (parameters.clone(), start.clone());
        (changed[tail], unknowns[y]) = (f64::NAN, -1.0);
        let seen = named("a failing divide before a read", &changed, &unknowns);
        assert!(seen.starts_with(&failed("u", "Divisor")), "{seen}");
        unknowns[u] = f64::NAN;
        let seen = named("the lowest failing read, whatever its kind", &changed, &unknowns);
        assert!(seen.starts_with(&failed("u", "NonFinite")), "{seen}");
        let mut unknowns = start.clone();
        unknowns[q] = f64::NAN;
        let seen = named("a bare read", parameters, &unknowns);
        assert!(seen.starts_with(&failed("q", "NonFinite")), "{seen}");
        let mut unknowns = start.clone();
        unknowns[v] = 1e-200;
        let seen = named(
            "a zero slope over a divisor that squares to zero",
            parameters,
            &unknowns,
        );
        assert!(!seen.contains("jacobian Undefined"), "{seen}");
        let mut unknowns = start.clone();
        unknowns[y] = -1.0;
        let seen = named(
            "a missing read after a failing divide",
            &parameters[..tail],
            &unknowns,
        );
        assert!(seen.starts_with(&failed("u", "Divisor")), "{seen}");
        let digest = Digest::of_canonical(trace.as_bytes());
        let hex: String = digest
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hex, "8453b3441150be769319c476693feb6df57840ddda2117f3954bd6b7158db5d8",
            "{trace}"
        );
    }

    #[test]
    #[should_panic(expected = "index out of bounds")]
    fn a_missing_read_with_nothing_failing_before_it_panics() {
        let (body, bound) = reads_before_a_divide();
        let start: Vec<f64> = body
            .rows()
            .iter()
            .map(|row| bound.starts[row.id().index()])
            .collect();
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters: &bound.values[..bound.values.len() - 1],
            frame: &frame,
            unknowns: &start,
            modes: &bound.modes,
            draws: &[],
            factors: &[],
        };
        let _ = body.instance_values(&inputs);
    }
    fn switching() -> CompiledBody {
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
            let (mut ns, _) = body.nervous()?.parts();
            let x = ns.state::<Dimensionless>("x", Admissible::finite());
            let threshold =
                ns.parameter::<Dimensionless>(ParameterKey::new("threshold"), Admissible::positive());
            let speed =
                ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("speed"), Admissible::positive());
            let [a, b] = ns.modes("switch", ["a", "b"]);
            for mode in [&a, &b] {
                let rate = ns.kernel(|mut k| {
                    let (zero, current, speed) = (k.zero(), k.state(&x), k.parameter(&speed));
                    let rate = k.relax(zero, current, speed);
                    k.finish(rate, mode.only(), class)
                });
                ns.memory_rate(&x, rate);
            }
            let entering = ns.kernel(|mut k| {
                let (value, threshold) = (k.state(&x), k.parameter(&threshold));
                let gap = k.subtract(value, threshold);
                k.finish(gap, a.only(), class)
            });
            ns.event(Guard::new(entering, Crossing::Rising, a.to(&b)?));
            let leaving = ns.kernel(|mut k| {
                let (zero, value, threshold) = (k.zero(), k.state(&x), k.parameter(&threshold));
                let negative = k.subtract(zero, value);
                let gap = k.subtract(negative, threshold);
                k.finish(gap, b.only(), class)
            });
            ns.event(Guard::new(leaving, Crossing::Rising, b.to(&a)?));
            body.add(ns.finish());
            body.compile()
        })
        .expect("compiled")
    }

    fn lowered(op: &Op) -> Option<(&'static str, Vec<usize>)> {
        Some(match op {
            Op::Input(_) => return None,
            Op::Zero(_) => ("zero", Vec::new()),
            Op::Add(operands) => ("add", operands.to_vec()),
            Op::Subtract(operands) | Op::Deviation(operands) => ("subtract", operands.to_vec()),
            Op::Multiply(operands) | Op::Scale(operands) | Op::ConductanceFlow(operands) => {
                ("multiply", operands.to_vec())
            }
            Op::Divide(operands) => ("divide", operands.to_vec()),
            Op::AsDimension(operand) => ("copy", operand.to_vec()),
            Op::SmoothMax(operands) => ("smooth max", operands.to_vec()),
            Op::SmoothMin(operands) => ("smooth min", operands.to_vec()),
            Op::Exp(operand) => ("exp", operand.to_vec()),
            Op::Logistic(operand) => ("logistic", operand.to_vec()),
            Op::Ln(operand) => ("ln", operand.to_vec()),
            Op::Relax(operands) => ("relax", operands.to_vec()),
            Op::Volume(operand) => ("volume", operand.to_vec()),
            Op::Upwind(operands) => ("upwind", operands.to_vec()),
            Op::Expm1(operand) => ("expm1", operand.to_vec()),
        })
    }

    fn named(instr: Instr) -> (&'static str, Vec<usize>) {
        let list = |slots: &[u32]| slots.iter().map(|&slot| slot as usize).collect();
        match instr {
            Instr::Zero => ("zero", Vec::new()),
            Instr::Add(operands) => ("add", list(&operands)),
            Instr::Subtract(operands) => ("subtract", list(&operands)),
            Instr::Multiply(operands) => ("multiply", list(&operands)),
            Instr::Divide(operands) => ("divide", list(&operands)),
            Instr::Copy(operand) => ("copy", list(&operand)),
            Instr::SmoothMax(operands) => ("smooth max", list(&operands)),
            Instr::SmoothMin(operands) => ("smooth min", list(&operands)),
            Instr::Exp(operand) => ("exp", list(&operand)),
            Instr::Logistic(operand) => ("logistic", list(&operand)),
            Instr::Ln(operand) => ("ln", list(&operand)),
            Instr::Relax(operands) => ("relax", list(&operands)),
            Instr::Volume(operand) => ("volume", list(&operand)),
            Instr::Upwind(operands) => ("upwind", list(&operands)),
            Instr::Expm1(operand) => ("expm1", list(&operand)),
        }
    }

    fn reads_back(body: &CompiledBody) {
        let (layout, tape) = (&body.layout, &body.tape);
        assert_eq!(tape.programs.len(), layout.programs.len());
        assert_eq!(tape.instances.len(), layout.instances.len());
        let boundaries = || super::Tape::boundaries(layout).zip(&tape.boundaries);
        assert_eq!(tape.boundaries.len(), layout.guards.len() + layout.setters.len());
        let programs = (layout.programs.iter().map(|program| &program.code)).zip(&tape.programs);
        let kernels = boundaries().map(|((code, _), (kernel, _))| (code, kernel));
        for (code, kernel) in programs.chain(kernels) {
            let kernel = tape.arithmetic(kernel);
            assert_eq!(kernel.length as usize, code.ops.len());
            let expected: Vec<_> = (code.ops.iter().enumerate())
                .filter_map(|(slot, op)| Some((slot, lowered(op)?)))
                .collect();
            let found: Vec<_> = kernel
                .steps
                .iter()
                .map(|&(slot, instr)| (slot as usize, named(instr)))
                .collect();
            assert_eq!(found, expected);
        }
        let instances = (layout.instances.iter())
            .map(|instance| {
                (
                    &layout.programs[instance.program.index()].code.ops,
                    &instance.inputs,
                )
            })
            .zip(&tape.instances);
        let reads = boundaries().map(|((code, inputs), (_, reads))| ((&code.ops, inputs), reads));
        for ((ops, inputs), ranges) in instances.chain(reads) {
            let reads = tape.reads(ranges);
            let parameters = (reads.parameters.iter())
                .map(|&(slot, index)| (slot as usize, Bound::Parameter(ParameterId::at(index as usize))));
            let unknowns = (reads.unknowns.iter())
                .map(|&(slot, index)| (slot as usize, Bound::Unknown(UnknownId::at(index as usize))));
            let mut found: Vec<(usize, Bound)> = parameters
                .chain(unknowns)
                .chain(reads.others.iter().map(|&(slot, bound)| (slot as usize, bound)))
                .collect();
            found.sort_by_key(|&(slot, _)| slot);
            let slots = (ops.iter().enumerate()).filter(|(_, op)| matches!(op, Op::Input(_)));
            let expected: Vec<(usize, Bound)> =
                slots.map(|(slot, _)| slot).zip(inputs.iter().copied()).collect();
            assert_eq!(found, expected);
        }
        let sparsity = &layout.sparsity;
        let holds = |entry: usize, row: usize, unknown: UnknownId| {
            (sparsity.offsets[row]..sparsity.offsets[row + 1]).contains(&entry)
                && sparsity.unknowns[entry] == unknown
        };
        for (at, instance) in layout.instances.iter().enumerate() {
            let targets: Vec<usize> = match instance.target {
                Target::Column(column) => (layout.columns[column.index()].terms.iter())
                    .map(|(row, _)| row.index())
                    .collect(),
                Target::Row(row) => vec![row.index()],
            };
            let reads = instance.inputs.iter().filter_map(Bound::unknown);
            let expected: Vec<(usize, UnknownId)> = reads
                .flat_map(|unknown| targets.iter().map(move |&row| (row, unknown)))
                .collect();
            let entries = tape.entries(at);
            assert_eq!(entries.len(), expected.len());
            for (&entry, &(row, unknown)) in entries.iter().zip(&expected) {
                assert!(
                    holds(entry as usize, row, unknown),
                    "instance {at}: entry {entry} is not row {row}'s {unknown:?}"
                );
            }
        }
        let differential =
            (layout.rows.iter().enumerate()).filter(|(_, row)| !matches!(row.kind, RowKind::Algebraic(_)));
        let expected: Vec<(usize, UnknownId)> = differential.map(|(at, row)| (at, row.unknown)).collect();
        assert_eq!(tape.diagonals.len(), expected.len());
        for (&entry, &(row, unknown)) in tape.diagonals.iter().zip(&expected) {
            assert!(
                holds(entry as usize, row, unknown),
                "diagonal {entry} is not row {row}'s own entry"
            );
        }
    }

    #[test]
    fn the_tape_reads_back_its_layout() {
        reads_back(&reads_before_a_divide().0);
        let switching = switching();
        assert_eq!(switching.layout.guards.len(), 2);
        reads_back(&switching);
    }

    const STORE_SPEED: f64 = 0.001;

    fn stored() -> (CompiledBody, BoundParameters) {
        let origin = || Position::new(measure(0.0), measure(0.0), measure(0.0));
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", origin()).id();
        let vessel = map.site::<VesselSegment>("vessel", origin()).id();
        let bed = map.site::<CapillaryBed>("bed", origin()).id();
        map.contain(root, vessel);
        map.contain(root, bed);
        map.connect(Network::Vascular, vessel, bed);
        map.connect(Network::Vascular, bed, vessel);
        let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        for space in [Space::Plasma, Space::Interstitium, Space::Lumen] {
            schema.leave_out(space, "the bench reacts in the cells alone");
        }
        schema.carry::<Glucose, CapillaryBed>(Space::Cells);
        schema.carry::<Glycogen, CapillaryBed>(Space::Cells);
        schema.carry::<Oxygen, CapillaryBed>(Space::Cells);
        schema.carry::<CarbonDioxide, CapillaryBed>(Space::Cells);
        schema.carry::<Energy, CapillaryBed>(Space::Thermal);
        (schema.energy_content::<Glucose>(measure(1_000.0))).expect("a content");
        (schema.energy_content::<Glycogen>(measure(900.0))).expect("a content");
        let body = assemble(schema, |mut body| {
            let held = HeldDeclaration::<Metabolism>::new(Vec::new(), Vec::new(), "synthetic");
            let (mut laws, _) = body.hold(held)?.parts();
            let class = RateClass::new(RateBand::Minutes, 10_000_000_000)?;
            let stored = Proportions::<Glycogen, 19>::making(Space::Cells)
                .uses::<Glucose, 20>(Space::Cells)
                .uses::<Oxygen, 6>(Space::Cells)
                .makes::<CarbonDioxide, 6>(Space::Cells)
                .makes::<Water, 25>(Space::Cells)
                .energy_into(Space::Thermal);
            let store = laws.reaction::<CapillaryBed, Glycogen, 19>("store", stored);
            let speed = laws.site_parameter::<CapillaryBed, Quotient<Rate<Glycogen>, Glucose>>(
                ParameterKey::new("mt.store-speed"),
                Admissible::nonnegative(),
            );
            let fuel = store.amount::<Glucose>();
            let rate = laws.site_kernel(|mut k| {
                let (fuel, speed) = (k.at_site(&fuel), k.site_parameter(&speed));
                let rate = k.multiply(speed, fuel);
                let rate = k.as_dimension::<_, Rate<Glycogen>>(rate);
                k.finish(rate, laws.every_mode(), class)
            });
            laws.react_at(&store, rate);
            let burnt = Proportions::<Glucose>::using(Space::Cells)
                .uses::<Oxygen, 6>(Space::Cells)
                .makes::<CarbonDioxide, 6>(Space::Cells)
                .makes::<Water, 6>(Space::Cells)
                .energy_into(Space::Thermal);
            let burn = laws.reaction::<CapillaryBed, Glucose, 1>("burn", burnt);
            let still = laws.site_parameter::<CapillaryBed, Rate<Glucose>>(
                ParameterKey::new("mt.burn-rate"),
                Admissible::nonnegative(),
            );
            let rate = laws.site_kernel(|mut k| {
                let still = k.site_parameter(&still);
                k.finish(still, laws.every_mode(), class)
            });
            laws.react_at(&burn, rate);
            body.add(laws.finish());
            body.compile()
        })
        .expect("compiled");
        let mut packet: ParameterPacket<SyntheticFixture> = ParameterPacket::new();
        let beds = Binding::Class(Class::CapillaryBed);
        let speed = measure::<Quotient<Rate<Glycogen>, Glucose>>(STORE_SPEED);
        (packet.synthetic(ParameterKey::new("mt.store-speed"), beds, speed, "synthetic")).expect("once");
        let still = measure::<Rate<Glucose>>(0.0);
        (packet.synthetic(ParameterKey::new("mt.burn-rate"), beds, still, "synthetic")).expect("once");
        (packet.start_rest(&body, |_| 100.0, "synthetic")).expect("a start for each row");
        let bound = body.bind(packet).expect("bound");
        (body, bound)
    }

    fn still_residuals(
        body: &CompiledBody,
        modes: &[usize],
        parameters: &[f64],
        unknowns: &[f64],
    ) -> Vec<f64> {
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters,
            frame: &frame,
            unknowns,
            modes,
            draws: &[],
            factors: &[],
        };
        let values = body.instance_values(&inputs).expect("defined");
        let (columns, rows) = body.targets(&values);
        body.residuals(&columns, &rows, &vec![0.0; unknowns.len()])
    }

    #[test]
    fn the_slopes_of_a_reaction_counting_its_reference_nineteen_times_match_central_differences() {
        let (body, bound) = stored();
        let (modes, parameters) = (&bound.modes, &bound.values);
        let start: Vec<f64> = body
            .rows()
            .iter()
            .map(|row| bound.starts[row.id().index()])
            .collect();
        let row_of = |wanted: Species| {
            (body.rows().iter())
                .position(|row| matches!(row.kind(), RowKind::Amount { species, .. } if species == wanted))
                .expect("a pool at the bed")
        };
        let (glucose, glycogen) = (row_of(Species::Glucose), row_of(Species::Glycogen));
        let speed = (body.parameters().iter())
            .position(|slot| slot.key() == ParameterKey::new("mt.store-speed"))
            .expect("the store's speed");
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters,
            frame: &frame,
            unknowns: &start,
            modes,
            draws: &[],
            factors: &[],
        };
        let jacobian = body.jacobian(&inputs, 0.0).expect("defined");
        let slopes = (body.parameter_slopes(&inputs, &[ParameterId::at(speed)])).expect("defined");
        let sparsity = body.sparsity();
        let entry = |row: usize| {
            (sparsity.offsets[row]..sparsity.offsets[row + 1])
                .find(|&at| sparsity.unknowns[at] == UnknownId::at(glucose))
                .map_or(0.0, |at| jacobian[at])
        };
        let near = |difference: f64, slope: f64| (difference - slope).abs() <= 1e-9 * difference.abs();
        let nudged = |values: &[f64], at: usize, by: f64| {
            let mut nudged = values.to_vec();
            nudged[at] += by;
            nudged
        };
        let (more, less) = (nudged(&start, glucose, 1.0), nudged(&start, glucose, -1.0));
        let (up, down) = (
            still_residuals(&body, modes, parameters, &more),
            still_residuals(&body, modes, parameters, &less),
        );
        for row in 0..start.len() {
            let difference = (up[row] - down[row]) / 2.0;
            assert!(
                near(difference, entry(row)),
                "row {row} against glucose: a central difference of {difference}, an entry of {}",
                entry(row)
            );
        }
        let step = STORE_SPEED / 10.0;
        let (faster, slower) = (nudged(parameters, speed, step), nudged(parameters, speed, -step));
        let (up, down) = (
            still_residuals(&body, modes, &faster, &start),
            still_residuals(&body, modes, &slower, &start),
        );
        for row in 0..start.len() {
            let difference = (up[row] - down[row]) / (2.0 * step);
            assert!(
                near(difference, slopes[row]),
                "row {row} against the speed: a central difference of {difference}, a slope of {}",
                slopes[row]
            );
        }
        assert!(
            (entry(glycogen) + STORE_SPEED).abs() <= 1e-12 * STORE_SPEED,
            "glycogen is made at the speed per glucose held, not {}",
            -entry(glycogen)
        );
    }

    #[test]
    fn fast_tape_matches_general_evaluation_bit_for_bit() {
        let mut map = AnatomyBuilder::new();
        let origin = || Position::new(measure(0.0), measure(0.0), measure(0.0));
        let root = map.site::<TissueSite>("body", origin()).id();
        let a = map.site::<VesselSegment>("a", origin()).id();
        let b = map.site::<VesselSegment>("b", origin()).id();
        map.contain(root, a);
        map.contain(root, b);
        map.connect(Network::Vascular, a, b);
        let mut schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        for space in [Space::Plasma, Space::Interstitium, Space::Cells] {
            schema.leave_out(space, "vascular lumen only");
        }
        schema.carry::<Sodium, VesselSegment>(Space::Lumen);
        schema
            .partial_volume(Measure::new(1.0).expect("finite"))
            .expect("partial volume");
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Wave, 1_000_000_000)?;
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let route = ports.circulation(&mut cv);
            let e = cv.edge_parameter::<_, Elastance>(ParameterKey::new("cv.e"), Admissible::positive());
            let k = cv.edge_parameter::<_, Conductance<Water>>(
                ParameterKey::new("cv.g"),
                Admissible::nonnegative(),
            );
            let flow = cv.edge_kernel(|mut f| {
                let u = f.at_edge(&route.from_amount());
                let d = f.at_edge(&route.to_amount());
                let u = f.volume(u);
                let d = f.volume(d);
                let diff = f.subtract(u, d);
                let elastance = f.edge_parameter(&e);
                let pressure = f.multiply(elastance, diff);
                let head = f.as_dimension::<_, Pressure>(pressure);
                let conductance = f.edge_parameter(&k);
                let q = f.conductance_flow(conductance, head);
                f.finish(q, cv.every_mode(), class)
            });
            cv.transfer_along(&route, flow);
            body.add(cv.finish());
            body.compile()
        })
        .expect("compiled");
        let fast = body.tape.fast.as_ref().expect("fast tape");
        assert_eq!(fast.batches.len(), 1);
        assert!(fast.fused_stage);
        assert!(
            fast.instances
                .iter()
                .any(|inst| matches!(inst.kind, super::FastKind::Upwind5(_)))
        );
        let mut packet: ParameterPacket<SyntheticFixture> = ParameterPacket::new();
        packet
            .synthetic(
                ParameterKey::new("cv.e"),
                Binding::Network(Network::Vascular),
                measure::<Elastance>(1.0),
                "synthetic",
            )
            .expect("once");
        packet
            .synthetic(
                ParameterKey::new("cv.g"),
                Binding::Network(Network::Vascular),
                measure::<Conductance<Water>>(0.5),
                "synthetic",
            )
            .expect("once");
        packet.start_rest(&body, |_| 10.0, "synthetic").expect("starts");
        let bound = body.bind(packet).expect("bound");
        let frame = DriveFrame::default();
        let mut slow_params = bound.values.clone();
        slow_params.push(f64::NAN);
        let cases: &[[f64; 5]] = &[
            [10.0, 4.0, 2.0, 1.0, 3.0],
            [4.0, 10.0, 2.0, 1.0, -3.0],
            [5.0, 5.0, 2.0, 1.0, 0.0],
            [5.0, 5.0, -0.0, -0.0, -0.0],
            [0.0, 0.0, 2.0, 1.0, 2.5],
            [10.0, 0.0, 2.0, 1.0, -2.5],
            [0.0, 10.0, 2.0, 1.0, 2.5],
            [10.0, 4.0, 0.0, 0.0, 3.0],
            [10.0, 4.0, 0.0, 0.0, -3.0],
            [1e-200, 1e-200, 1e200, 1e200, 1e200],
        ];
        for deriv_val in [0.25, -0.0, 0.0] {
            let derivative = vec![deriv_val; body.rows().len()];
            for case in cases {
                let mut unknowns = vec![0.0; body.rows().len()];
                for (dst, &src) in unknowns.iter_mut().zip(case) {
                    *dst = src;
                }
                let fast_in = Inputs {
                    parameters: &bound.values,
                    frame: &frame,
                    unknowns: &unknowns,
                    modes: &bound.modes,
                    draws: &[],
                    factors: &[],
                };
                let slow_in = Inputs {
                    parameters: &slow_params,
                    ..fast_in
                };
                let fv = body.instance_values(&fast_in);
                let sv = body.instance_values(&slow_in);
                match (&fv, &sv) {
                    (Ok(a), Ok(b)) => {
                        let bits =
                            |xs: &[Option<f64>]| xs.iter().map(|v| v.map(f64::to_bits)).collect::<Vec<_>>();
                        assert_eq!(bits(a), bits(b), "values differ on {case:?}");
                        let (fc, fr) = body.targets(a);
                        let fres: Vec<u64> = body
                            .residuals(&fc, &fr, &derivative)
                            .into_iter()
                            .map(f64::to_bits)
                            .collect();
                        let (sc, sr) = body.targets(b);
                        let sres: Vec<u64> = body
                            .residuals(&sc, &sr, &derivative)
                            .into_iter()
                            .map(f64::to_bits)
                            .collect();
                        assert_eq!(fres, sres, "residuals differ on {case:?}");
                    }
                    (Err(a), Err(b)) => assert_eq!(
                        (a.law, format!("{:?}", a.domain)),
                        (b.law, format!("{:?}", b.domain))
                    ),
                    _ => panic!("mismatch on {case:?}: {fv:?} vs {sv:?}"),
                }
                let fs = body.evaluate_stage(&fast_in, &derivative);
                let ss = body.evaluate_stage(&slow_in, &derivative);
                match (&fs, &ss) {
                    (Ok(f), Ok(s)) => {
                        let bits = |xs: &[f64]| xs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                        assert_eq!(
                            bits(&f.columns),
                            bits(&s.columns),
                            "stage cols differ on {case:?} deriv={deriv_val:?}"
                        );
                        assert_eq!(
                            bits(&f.rows),
                            bits(&s.rows),
                            "stage rows differ on {case:?} deriv={deriv_val:?}"
                        );
                        assert_eq!(
                            bits(&f.residuals),
                            bits(&s.residuals),
                            "stage res differ on {case:?} deriv={deriv_val:?}"
                        );
                    }
                    (Err(a), Err(b)) => assert_eq!(
                        (a.law, format!("{:?}", a.domain)),
                        (b.law, format!("{:?}", b.domain))
                    ),
                    _ => panic!("stage mismatch on {case:?}: {fs:?} vs {ss:?}"),
                }
                let fj = body.jacobian(&fast_in, 1.5);
                let sj = body.jacobian(&slow_in, 1.5);
                match (&fj, &sj) {
                    (Ok(a), Ok(b)) => {
                        let bits = |xs: &[f64]| xs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                        assert_eq!(bits(a), bits(b), "jacobian differ on {case:?}");
                    }
                    (Err(a), Err(b)) => assert_eq!(
                        (a.law, format!("{:?}", a.domain)),
                        (b.law, format!("{:?}", b.domain))
                    ),
                    _ => panic!("jacobian mismatch on {case:?}: {fj:?} vs {sj:?}"),
                }
            }
        }
    }

    #[test]
    fn fast_tape_matches_general_rectified_hazard_at_zero() {
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
            let (mut ns, _) = body.nervous()?.parts();
            let [a, b] = ns.modes("rhythm", ["a", "b"]);
            let x = ns.state::<Dimensionless>("x", Admissible::finite());
            let rx = ns.algebraic::<Rate<Dimensionless>>("rx", Admissible::finite());
            let gain =
                ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.gain"), Admissible::finite());
            let still = ns.kernel(|mut k| {
                let z = k.zero::<Rate<Dimensionless>>();
                k.finish(z, ns.every_mode(), class)
            });
            ns.memory_rate(&x, still);
            let still_r = ns.kernel(|mut k| {
                let r = k.algebraic(&rx);
                k.finish(r, ns.every_mode(), class)
            });
            ns.residual(&rx, still_r);

            let du = ns.stream("du");
            let iu = ns.state::<Dimensionless>("iu", Admissible::nonnegative());
            let ru = ns.kernel(|mut k| {
                let r = k.algebraic(&rx);
                k.finish(r, ns.every_mode(), class)
            });
            ns.memory_rate(&iu, ru);
            ns.hazard(crate::HazardGuard::new(&iu, &du, a.to(&b)?));

            let dp = ns.stream("dp");
            let ip = ns.state::<Dimensionless>("ip", Admissible::nonnegative());
            let rp = ns.kernel(|mut k| {
                let r = k.parameter(&gain);
                k.finish(r, ns.every_mode(), class)
            });
            ns.memory_rate(&ip, rp);
            ns.hazard(crate::HazardGuard::new(&ip, &dp, a.to(&b)?));

            let dg = ns.stream("dg");
            let ig = ns.state::<Dimensionless>("ig", Admissible::nonnegative());
            let rg = ns.kernel(|mut k| {
                let (v, g) = (k.state(&x), k.parameter(&gain));
                let r = k.scale(g, v);
                k.finish(r, ns.every_mode(), class)
            });
            ns.memory_rate(&ig, rg);
            ns.hazard(crate::HazardGuard::new(&ig, &dg, a.to(&b)?));

            body.add(ns.finish());
            body.compile()
        })
        .expect("compiled");
        let fast = body.tape.fast.as_ref().expect("fast tape");
        assert!(
            fast.instances
                .iter()
                .any(|inst| matches!(inst.kind, super::FastKind::ReadUnknown(_)))
        );
        assert!(
            fast.instances
                .iter()
                .any(|inst| matches!(inst.kind, super::FastKind::ReadParameter(_)))
        );
        assert!(
            fast.instances
                .iter()
                .any(|inst| matches!(inst.kind, super::FastKind::General(_)))
        );
        let frame = DriveFrame::default();
        let modes = vec![0];
        let x_slot = body
            .rows()
            .iter()
            .position(|row| row.kind() == memory("x"))
            .expect("x row");
        let rx_slot = body
            .rows()
            .iter()
            .position(|row| row.kind() == algebraic("rx"))
            .expect("rx row");
        for &gain_val in &[2.0, 0.0, -0.0, -2.0] {
            for &x_val in &[0.0, -0.0, -1.0, 1.0] {
                let mut unknowns = vec![0.0; body.rows().len()];
                unknowns[x_slot] = x_val;
                unknowns[rx_slot] = x_val;
                let fast_params = [gain_val];
                let slow_params = [gain_val, f64::NAN];
                let fast_in = Inputs {
                    parameters: &fast_params,
                    frame: &frame,
                    unknowns: &unknowns,
                    modes: &modes,
                    draws: &[],
                    factors: &[],
                };
                let slow_in = Inputs {
                    parameters: &slow_params,
                    ..fast_in
                };
                let fj: Vec<u64> = body
                    .jacobian(&fast_in, 1.0)
                    .expect("fast jacobian")
                    .into_iter()
                    .map(f64::to_bits)
                    .collect();
                let sj: Vec<u64> = body
                    .jacobian(&slow_in, 1.0)
                    .expect("slow jacobian")
                    .into_iter()
                    .map(f64::to_bits)
                    .collect();
                assert_eq!(fj, sj, "jacobian mismatch at gain={gain_val}, x={x_val}");
                let fp: Vec<u64> = body
                    .parameter_slopes(&fast_in, &[ParameterId::at(0)])
                    .expect("fast parameter slopes")
                    .into_iter()
                    .map(f64::to_bits)
                    .collect();
                let sp: Vec<u64> = body
                    .parameter_slopes(&slow_in, &[ParameterId::at(0)])
                    .expect("slow parameter slopes")
                    .into_iter()
                    .map(f64::to_bits)
                    .collect();
                assert_eq!(fp, sp, "parameter slopes mismatch at gain={gain_val}, x={x_val}");
            }
        }
    }

    #[test]
    fn wide_kernel_past_u16_slots_compiles_and_evaluates() {
        const LEAVES: usize = 65_536;
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
            let (mut ns, _) = body.nervous()?.parts();
            let x = ns.state::<Dimensionless>("x", Admissible::finite());
            let pace =
                ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.pace"), Admissible::finite());
            let wide = ns.kernel(|mut k| {
                let p = k.parameter(&pace);
                let mut layer = vec![p; LEAVES];
                while layer.len() > 1 {
                    let mut next = Vec::with_capacity(layer.len() / 2);
                    for &[a, b] in layer.as_chunks::<2>().0 {
                        next.push(k.add(a, b));
                    }
                    layer = next;
                }
                let total = k.add(layer[0], p);
                k.finish(total, ns.every_mode(), class)
            });
            ns.memory_rate(&x, wide);
            body.add(ns.finish());
            body.compile()
        })
        .expect("compiled");
        assert!(body.tape.longest > usize::from(u16::MAX));
        assert!(body.tape.fast.is_none());
        let frame = DriveFrame::default();
        let params = [1.0];
        let unknowns = [0.0];
        let inputs = Inputs {
            parameters: &params,
            frame: &frame,
            unknowns: &unknowns,
            modes: &[],
            draws: &[],
            factors: &[],
        };
        let expected = (LEAVES + 1) as f64;
        let values = body.instance_values(&inputs).expect("values");
        assert_eq!(values[0], Some(expected));
        let slopes = body
            .parameter_slopes(&inputs, &[ParameterId::at(0)])
            .expect("parameter slopes");
        assert_eq!(slopes[0], -expected);
    }

    #[test]
    fn hoisted_finiteness_refuses_intermediate_overflow_before_absorbing_ops_and_dead_slots() {
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", Position::new(measure(0.0), measure(0.0), measure(0.0)));
        let schema = Schema::new(map.finish().expect("an anatomy")).expect("a schema");
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
            let (mut ns, _) = body.nervous()?.parts();
            let x = ns.state::<Dimensionless>("x", Admissible::finite());
            let y = ns.state::<Dimensionless>("y", Admissible::finite());
            let z = ns.state::<Dimensionless>("z", Admissible::finite());
            let w = ns.state::<Dimensionless>("w", Admissible::finite());
            let d = ns.state::<Dimensionless>("d", Admissible::finite());
            let s = ns.state::<Dimensionless>("s", Admissible::finite());
            let pace =
                ns.parameter::<Rate<Dimensionless>>(ParameterKey::new("ns.pace"), Admissible::positive());
            let one = ns.parameter::<Dimensionless>(ParameterKey::new("ns.one"), Admissible::positive());
            let div_inf = ns.kernel(|mut k| {
                let a = k.state(&x);
                let big = k.scale(a, a);
                let num = k.parameter(&one);
                let q = k.divide(num, big);
                let q = k.as_dimension::<_, Dimensionless>(q);
                let p = k.parameter(&pace);
                let rate = k.scale(p, q);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&x, div_inf);
            let log_inf = ns.kernel(|mut k| {
                let a = k.state(&y);
                let big = k.scale(a, a);
                let sig = k.logistic(big);
                let p = k.parameter(&pace);
                let rate = k.scale(p, sig);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&y, log_inf);
            let exp_neg_inf = ns.kernel(|mut k| {
                let a = k.state(&z);
                let big = k.scale(a, a);
                let z0 = k.zero();
                let neg = k.subtract(z0, big);
                let e = k.exp(neg);
                let p = k.parameter(&pace);
                let rate = k.scale(p, e);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&z, exp_neg_inf);
            let ln_inf = ns.kernel(|mut k| {
                let a = k.state(&w);
                let big = k.scale(a, a);
                let l = k.ln(big);
                let p = k.parameter(&pace);
                let rate = k.scale(p, l);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&w, ln_inf);
            let expm1_neg_inf = ns.kernel(|mut k| {
                let a = k.state(&d);
                let big = k.scale(a, a);
                let z0 = k.zero();
                let neg = k.subtract(z0, big);
                let e = k.expm1(neg);
                let p = k.parameter(&pace);
                let rate = k.scale(p, e);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&d, expm1_neg_inf);
            let smooth_inf = ns.kernel(|mut k| {
                let a = k.state(&s);
                let big = k.scale(a, a);
                let o1 = k.parameter(&one);
                let o2 = k.parameter(&one);
                let m = k.smooth_min(big, o1, o2);
                let p = k.parameter(&pace);
                let rate = k.scale(p, m);
                k.finish(rate, ns.every_mode(), class)
            });
            ns.memory_rate(&s, smooth_inf);
            body.add(ns.finish());
            body.compile()
        })
        .expect("compiled");
        assert!(body.tape.fast.is_some());
        let frame = DriveFrame::default();
        let params = [1.0, 1.0];
        let deriv = [0.0; 6];
        for at in 0..6 {
            let mut unknowns = [1.0; 6];
            unknowns[at] = 1e200;
            let inputs = Inputs {
                parameters: &params,
                frame: &frame,
                unknowns: &unknowns,
                modes: &[],
                draws: &[],
                factors: &[],
            };
            let stage_err = body
                .evaluate_stage(&inputs, &deriv)
                .expect_err("stage must refuse intermediate overflow");
            assert!(
                matches!(stage_err.domain, super::OperatorDomain::NonFinite),
                "at={at}: {:?}",
                stage_err.domain
            );
            let jac_err = body
                .jacobian(&inputs, 1.0)
                .expect_err("jacobian must refuse intermediate overflow");
            assert!(
                matches!(jac_err.domain, super::OperatorDomain::NonFinite),
                "at={at}: {:?}",
                jac_err.domain
            );
            let pub_err = body
                .evaluate_published_checked(&inputs, 6, SimTime::from_ns(0), true)
                .expect_err("published must refuse intermediate overflow");
            assert!(
                matches!(pub_err.domain, super::OperatorDomain::NonFinite),
                "at={at}: {:?}",
                pub_err.domain
            );
        }
    }

    #[test]
    fn fast_quad_stage_published_and_jacobian_match_general_including_error_order() {
        let at = |z: f64| Position::new(measure(0.0), measure(0.0), measure(z));
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at(0.0));
        let names = ["v0", "v1", "v2", "v3", "v4", "v5"];
        let sites: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, &name)| {
                let s = map.site::<VesselSegment>(name, at(i as f64 * 0.1));
                map.contain(root.id(), s.id());
                s
            })
            .collect();
        let ids: Vec<_> = sites.iter().map(|s| s.id()).collect();
        map.unsupplied(&ids);
        for i in 0..5 {
            map.connect(Network::Vascular, ids[i], ids[i + 1]);
        }
        let mut schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        schema
            .partial_volume(Measure::new(0.018).expect("pv"))
            .expect("pv");
        for space in [Space::Cells, Space::Interstitium] {
            schema.leave_out(space, "quad test");
        }
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Minutes, 1_000_000_000)?;
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let gain = cv.edge_parameter::<VascularEdge, Rate<Water>>(
                ParameterKey::new("cv.gain"),
                Admissible::positive(),
            );
            let width = cv.edge_parameter::<VascularEdge, Dimensionless>(
                ParameterKey::new("cv.w"),
                Admissible::positive(),
            );
            let bias = cv.site_parameter::<VesselSegment, Dimensionless>(
                ParameterKey::new("cv.bias"),
                Admissible::positive(),
            );
            let (tone_out, _) = cv.site_field::<VesselSegment, Dimensionless>("tone", Admissible::finite());
            let tone = cv.site_kernel(|mut k| {
                let b = k.site_parameter(&bias);
                let z = k.zero();
                let sm = k.smooth_max(b, z, b);
                let val = k.exp(sm);
                k.finish(val, cv.every_mode(), class)
            });
            cv.define_at(&tone_out, tone);
            let circulation = ports.circulation(&mut cv);
            let from_water = circulation.from_amount::<Water>();
            let to_water = circulation.to_amount::<Water>();
            let law = cv.edge_kernel(|mut k| {
                let a = k.at_edge(&from_water);
                let b = k.at_edge(&to_water);
                let va = k.volume(a);
                let vb = k.volume(b);
                let r = k.divide(va, vb);
                let r = k.as_dimension::<_, Dimensionless>(r);
                let l = k.ln(r);
                let e = k.expm1(l);
                let s = k.logistic(e);
                let w = k.edge_parameter(&width);
                let z0 = k.zero();
                let sm = k.smooth_max(s, z0, w);
                let exp_v = k.exp(sm);
                let g = k.edge_parameter(&gain);
                let rate = k.scale(g, exp_v);
                k.finish(rate, cv.every_mode(), class)
            });
            cv.transfer_along(&circulation, law);
            body.add(cv.finish());
            body.compile()
        })
        .expect("compiled");
        let fast = body.tape.fast.as_ref().expect("fast tape");
        assert_eq!(fast.stage_quads.len(), 2);
        assert!(fast.stage_quads.iter().all(|q| q.jac_safe && q.pub_safe));
        let first_algebraic = body
            .rows()
            .iter()
            .position(|row| matches!(row.kind(), RowKind::Algebraic(_)))
            .expect("algebraic rows");
        assert_eq!(body.rows().len() - first_algebraic, 6);
        let params: Vec<f64> = (0..body.parameters().len())
            .map(|i| 0.5 + 0.13 * i as f64)
            .collect();
        let mut slow_params = params.clone();
        slow_params.push(f64::NAN);
        let unknowns: Vec<f64> = (0..body.rows().len()).map(|i| 1.0 + 0.27 * i as f64).collect();
        let deriv: Vec<f64> = (0..body.rows().len()).map(|i| -0.05 * i as f64).collect();
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters: &params,
            frame: &frame,
            unknowns: &unknowns,
            modes: &[],
            draws: &[],
            factors: &[],
        };
        let slow_inputs = Inputs {
            parameters: &slow_params,
            ..inputs
        };
        let fast_stage = body
            .evaluate_stage_checked(&inputs, &deriv, true)
            .expect("fast stage");
        let slow_stage = body
            .evaluate_stage_checked(&slow_inputs, &deriv, false)
            .expect("slow stage");
        let bits = |xs: &[f64]| xs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&fast_stage.columns), bits(&slow_stage.columns));
        assert_eq!(bits(&fast_stage.rows), bits(&slow_stage.rows));
        assert_eq!(bits(&fast_stage.residuals), bits(&slow_stage.residuals));
        let fast_jac = body.jacobian_checked(&inputs, 3.5, true).expect("fast jac");
        let slow_jac = body.jacobian_checked(&slow_inputs, 3.5, false).expect("slow jac");
        assert_eq!(bits(&fast_jac), bits(&slow_jac));
        let fast_pub = body
            .evaluate_published_checked(&inputs, first_algebraic, SimTime::from_ns(0), true)
            .expect("fast pub");
        let slow_pub = body
            .evaluate_published_checked(&slow_inputs, first_algebraic, SimTime::from_ns(0), false)
            .expect("slow pub");
        assert_eq!(fast_pub.algebraic.len(), 6);
        assert!(fast_pub.algebraic.iter().all(|&v| v != 0.0));
        assert_eq!(bits(&fast_pub.algebraic), bits(&slow_pub.algebraic));

        let mut bad_unknowns = unknowns.clone();
        bad_unknowns[2] = 0.0;
        let bad_inputs = Inputs {
            unknowns: &bad_unknowns,
            ..inputs
        };
        let bad_slow_inputs = Inputs {
            parameters: &slow_params,
            ..bad_inputs
        };
        let fast_err = body
            .evaluate_stage_checked(&bad_inputs, &deriv, true)
            .expect_err("zero divisor refused");
        let slow_err = body
            .evaluate_stage_checked(&bad_slow_inputs, &deriv, false)
            .expect_err("zero divisor refused");
        assert_eq!(fast_err.law, slow_err.law);
        assert_eq!(format!("{:?}", fast_err.domain), format!("{:?}", slow_err.domain));
        let fast_jerr = body
            .jacobian_checked(&bad_inputs, 3.5, true)
            .expect_err("zero divisor jac refused");
        let slow_jerr = body
            .jacobian_checked(&bad_slow_inputs, 3.5, false)
            .expect_err("zero divisor jac refused");
        assert_eq!(fast_jerr.law, slow_jerr.law);
        assert_eq!(
            format!("{:?}", fast_jerr.domain),
            format!("{:?}", slow_jerr.domain)
        );
        let fast_perr = body
            .evaluate_published_checked(&bad_inputs, first_algebraic, SimTime::from_ns(0), true)
            .expect_err("zero divisor pub refused");
        let slow_perr = body
            .evaluate_published_checked(&bad_slow_inputs, first_algebraic, SimTime::from_ns(0), false)
            .expect_err("zero divisor pub refused");
        assert_eq!(fast_perr.law, slow_perr.law);
        assert_eq!(
            format!("{:?}", fast_perr.domain),
            format!("{:?}", slow_perr.domain)
        );
    }

    #[test]
    fn fast_jacobian_preserves_copy_accumulation_order() {
        let at = |z: f64| Position::new(measure(0.0), measure(0.0), measure(z));
        let mut map = AnatomyBuilder::new();
        let root = map.site::<TissueSite>("body", at(0.0));
        let names = ["v0", "v1", "v2", "v3", "v4", "v5"];
        let sites: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, &name)| {
                let s = map.site::<VesselSegment>(name, at(i as f64 * 0.1));
                map.contain(root.id(), s.id());
                s
            })
            .collect();
        let ids: Vec<_> = sites.iter().map(|s| s.id()).collect();
        map.unsupplied(&ids);
        for i in 0..5 {
            map.connect(Network::Vascular, ids[i], ids[i + 1]);
        }
        let mut schema = Schema::new(map.finish().expect("anatomy")).expect("schema");
        schema
            .partial_volume(Measure::new(0.018).expect("pv"))
            .expect("pv");
        for space in [Space::Cells, Space::Interstitium] {
            schema.leave_out(space, "copy ad order test");
        }
        let body = assemble(schema, |mut body| {
            let class = RateClass::new(RateBand::Minutes, 1_000_000_000)?;
            let (mut cv, ports) = body.cardiovascular()?.parts();
            let p_big = cv.parameter::<Rate<Water>>(ParameterKey::new("cv.big"), Admissible::finite());
            let p_neg_big =
                cv.parameter::<Rate<Water>>(ParameterKey::new("cv.neg_big"), Admissible::finite());
            let p_unit = cv.parameter::<Rate<Water>>(ParameterKey::new("cv.unit"), Admissible::finite());
            let p_small = cv.parameter::<Dimensionless>(ParameterKey::new("cv.small"), Admissible::finite());
            let circulation = ports.circulation(&mut cv);
            let from_water = circulation.from_amount::<Water>();
            let to_water = circulation.to_amount::<Water>();
            let law = cv.edge_kernel(|mut k| {
                let a = k.at_edge(&from_water);
                let b = k.at_edge(&to_water);
                let va = k.volume(a);
                let vb = k.volume(b);
                let q = k.divide(va, vb);
                let c = k.as_dimension::<_, Dimensionless>(q);
                let big = k.parameter(&p_big);
                let neg_big = k.parameter(&p_neg_big);
                let unit = k.parameter(&p_unit);
                let small = k.parameter(&p_small);
                let t1 = k.scale(big, c);
                let t2 = k.scale(neg_big, c);
                let cancel = k.add(t1, t2);
                let direct = k.scale(q, small);
                let direct_d = k.as_dimension::<_, Dimensionless>(direct);
                let direct_r = k.scale(unit, direct_d);
                let rate = k.add(cancel, direct_r);
                k.finish(rate, cv.every_mode(), class)
            });
            cv.transfer_along(&circulation, law);
            body.add(cv.finish());
            body.compile()
        })
        .expect("compiled");
        let fast = body.tape.fast.as_ref().expect("fast tape");
        assert_eq!(fast.stage_quads.len(), 1);
        assert!(fast.stage_quads[0].jac_safe);
        let small = -0.62000124000248_f64;
        let params: Vec<f64> = body
            .parameters()
            .iter()
            .map(|p| {
                if p.key() == ParameterKey::new("cv.big") {
                    1e20
                } else if p.key() == ParameterKey::new("cv.neg_big") {
                    -1e20
                } else if p.key() == ParameterKey::new("cv.unit") {
                    1.0
                } else if p.key() == ParameterKey::new("cv.small") {
                    small
                } else {
                    panic!("unexpected parameter {:?}", p.key())
                }
            })
            .collect();
        let mut slow_params = params.clone();
        slow_params.push(f64::NAN);
        let unknowns: Vec<f64> = (0..body.rows().len()).map(|i| 1.0 + 0.1 * i as f64).collect();
        let frame = DriveFrame::default();
        let inputs = Inputs {
            parameters: &params,
            frame: &frame,
            unknowns: &unknowns,
            modes: &[],
            draws: &[],
            factors: &[],
        };
        let slow_inputs = Inputs {
            parameters: &slow_params,
            ..inputs
        };
        let fast_jac = body.jacobian_checked(&inputs, 0.0, true).expect("fast jac");
        let slow_jac = body.jacobian_checked(&slow_inputs, 0.0, false).expect("slow jac");
        let bits = |xs: &[f64]| xs.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&fast_jac), bits(&slow_jac));
        assert_eq!(fast_jac.len(), 16);
        assert!(fast_jac.iter().all(|&v| v != 0.0));
        assert_eq!(fast_jac[0].to_bits(), (small / unknowns[1]).to_bits());
    }
}
