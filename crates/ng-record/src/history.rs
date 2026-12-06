use crate::checkpoint::{
    BranchFork, Checkpoint, CheckpointError, HistoryStore, RecordFormat, Trailer, VerifiedBase, verify_base,
};
use crate::record::PatientRecord;
use crate::session::Session;
use alloc::collections::VecDeque;
use core::num::NonZeroU64;
use ng_contract::{
    AcceptedStateView, AdmissibleSet, ByteReader, ColumnId, Compensated, CompiledBody, ConservedBasis,
    DenseBasis, Digest, Dimensionless, Fired, Interval, LatchedValue, Malformed, Measure, QuantityId,
    RecordHash, RhythmId, RunIdentity, SimTime, Slot, VerifiedStep,
};

pub(crate) fn push_bits(bytes: &mut Vec<u8>, value: Compensated) {
    for limb in value.bits() {
        bytes.extend_from_slice(&limb.to_be_bytes());
    }
}

fn read_count(read: &mut ByteReader<'_>) -> Result<u64, Malformed> {
    let [whole, below] = [read.number()?, read.number()?];
    let count = f64::from_bits(whole) as u64;
    (below == 0 && (count as f64).to_bits() == whole)
        .then_some(count)
        .ok_or(Malformed)
}

const LIMBS: usize = 36;
const LIMB: i128 = (1 << 64) - 1;

struct ExactSum {
    limbs: [i128; LIMBS],
    low: usize,
    high: usize,
}
impl ExactSum {
    fn new() -> Self {
        Self {
            limbs: [0; LIMBS],
            low: LIMBS,
            high: 0,
        }
    }
    fn add(&mut self, part: f64, weight: i64) {
        let bits = part.to_bits();
        // A zero adds nothing, and would stretch the limbs each reading carries down to the first.
        if bits << 1 == 0 {
            return;
        }
        let biased = (bits >> 52) & 0x7ff;
        let fraction = bits & ((1 << 52) - 1);
        let mantissa = i128::from(if biased == 0 { fraction } else { fraction | 1 << 52 });
        let signed = if bits >> 63 == 1 { -mantissa } else { mantissa };
        let value = signed * i128::from(weight);
        let position = biased.max(1) as usize - 1;
        let (limb, offset) = (position / 64, position % 64);
        self.put(limb, (value & LIMB) << offset);
        self.put(limb + 1, (value >> 64) << offset);
        self.low = self.low.min(limb);
        self.high = self.high.max(limb + 2);
    }
    fn put(&mut self, limb: usize, value: i128) {
        self.limbs[limb] += value & LIMB;
        self.limbs[limb + 1] += value >> 64;
    }
    fn settled_negative(&mut self) -> bool {
        let reached = self.low..=self.high;
        let carry = |limbs: &mut [i128; LIMBS]| {
            for at in reached.clone() {
                let over = limbs[at] >> 64;
                limbs[at] &= LIMB;
                limbs[at + 1] += over;
            }
        };
        carry(&mut self.limbs);
        let negative = self.limbs[self.high + 1] < 0;
        if negative {
            for limb in &mut self.limbs[self.low..=self.high + 1] {
                *limb = -*limb;
            }
            carry(&mut self.limbs);
        }
        negative
    }
    fn nearest(&self) -> f64 {
        let limbs = &self.limbs;
        let Some(top) = (self.low..=self.high + 1).rev().find(|&at| limbs[at] != 0) else {
            return 0.0;
        };
        let highest = 64 * top + 63 - (limbs[top] as u64).leading_zeros() as usize;
        let bit = |at: usize| (limbs[at / 64] >> (at % 64)) & 1 == 1;
        let below = |at: usize| {
            let whole = self.low.min(at / 64)..at / 64;
            limbs[whole].iter().any(|&limb| limb != 0) || limbs[at / 64] & ((1 << (at % 64)) - 1) != 0
        };
        let bits_from = |shift: usize| {
            let (at, offset) = (shift / 64, shift % 64);
            let next = limbs
                .get(at + 1)
                .map_or(0, |&limb| (limb as u128) << (64 - offset));
            ((((limbs[at] as u128) >> offset) | next) & ((1 << 53) - 1)) as u64
        };
        if highest < 53 {
            return f64::from_bits(bits_from(0));
        }
        let mut shift = highest - 52;
        let mut mantissa = bits_from(shift);
        if bit(shift - 1) && (below(shift - 1) || mantissa & 1 == 1) {
            mantissa += 1;
            if mantissa == 1 << 53 {
                mantissa >>= 1;
                shift += 1;
            }
        }
        let biased = shift as u64 + 1;
        f64::from_bits(if biased >= 0x7ff {
            0x7ff << 52
        } else {
            biased << 52 | (mantissa & ((1 << 52) - 1))
        })
    }
    fn pair(mut self) -> Compensated {
        let sign = |negative: bool, magnitude: f64| if negative { -magnitude } else { magnitude };
        let negative = self.settled_negative();
        let hi = self.nearest();
        let Ok(high) = Measure::<Dimensionless>::new(sign(negative, hi)) else {
            return Compensated::from_bits([sign(negative, hi).to_bits(), 0]).expect("an infinite part");
        };
        self.add(hi, -1);
        let lo = sign(self.settled_negative(), self.nearest());
        let low =
            Measure::<Dimensionless>::new(sign(negative, lo)).expect("the rest is under half a last place");
        Compensated::of(&high).plus(Compensated::of(&low))
    }
}

fn exact_total(terms: impl Iterator<Item = (Compensated, i64)> + Clone) -> Compensated {
    let mut lone = terms.clone();
    if let (Some((value, weight @ (1 | -1))), None) = (lone.next(), lone.next()) {
        // A lone row of unit weight is its own total, read as the limbs would read it: most of the body's
        // combinations are one held pool each.
        let [hi, lo] =
            (value.scaled(weight).bits()).map(|part| Measure::<Dimensionless>::new(f64::from_bits(part)));
        if let (Ok(hi), Ok(lo)) = (hi, lo) {
            return Compensated::of(&hi).plus(Compensated::of(&lo));
        }
    }
    let mut sum = ExactSum::new();
    for (value, weight) in terms.clone() {
        for part in value.bits().map(f64::from_bits) {
            if !part.is_finite() {
                return terms.fold(Compensated::ZERO, |total, (value, weight)| {
                    total.plus(value.scaled(weight))
                });
            }
            sum.add(part, weight);
        }
    }
    sum.pair()
}

/// What one combination gains on one column as exchange. Only a column with a receipt crosses the boundary, so a column
/// inside the body that changed a combination shows in its inventory alone, and closure reports it.
fn exchanged<R>(weight: impl Fn(R) -> i64, terms: impl Iterator<Item = (R, i64)>, crosses: bool) -> i64 {
    if !crosses {
        return 0;
    }
    terms.map(|(row, coefficient)| coefficient * weight(row)).sum()
}

fn nonzero(dense: impl Iterator<Item = i64>) -> Vec<(usize, i64)> {
    dense.enumerate().filter(|&(_, net)| net != 0).collect()
}

#[inline(always)]
fn is_plain_finite(value: Compensated) -> bool {
    const NEG_ZERO: u64 = (-0.0f64).to_bits();
    let [hi, lo] = value.bits();
    f64::from_bits(hi).is_finite() & f64::from_bits(lo).is_finite() & (hi != NEG_ZERO) & (lo != NEG_ZERO)
}

#[inline(always)]
fn add_scaled(acc: Compensated, value: Compensated, factor: i64) -> Compensated {
    if value.bits() == [0, 0] && is_plain_finite(acc) {
        acc
    } else {
        acc.plus(value.scaled(factor))
    }
}

fn flowed(
    gross: &[(Compensated, Compensated)],
    nonzero: &[(usize, i64)],
    (inflow, outflow): (Compensated, Compensated),
) -> (Compensated, Compensated) {
    let (mut into, mut out_of) = (inflow, outflow);
    for &(column, net) in nonzero {
        let (forward, reverse) = gross[column];
        if net > 0 {
            into = add_scaled(into, forward, net);
            out_of = add_scaled(out_of, reverse, net);
        } else {
            out_of = add_scaled(out_of, forward, -net);
            into = add_scaled(into, reverse, -net);
        }
    }
    (into, out_of)
}

fn push_every_column(bytes: &mut Vec<u8>, incidence: &[Vec<(usize, i64)>], columns: usize) {
    for row in incidence {
        let mut row = row.iter().peekable();
        for column in 0..columns {
            let net = row.next_if(|&&(at, _)| at == column).map_or(0, |&(_, net)| net);
            bytes.extend_from_slice(&net.to_be_bytes());
        }
    }
}

#[derive(Clone)]
pub(crate) struct LedgerChunk {
    interval: Interval,
    quantities: Box<[QuantityStep]>,
    columns: Box<[ColumnStep]>,
    edges: Box<[[u64; 2]]>,
    latches: Box<[[[u64; 2]; 2]]>,
}
#[derive(Clone)]
struct QuantityStep {
    inventory: [Compensated; 2],
    inflow: [Compensated; 2],
    outflow: [Compensated; 2],
}
#[derive(Clone)]
struct ColumnStep {
    forward: [Compensated; 2],
    reverse: [Compensated; 2],
}
impl LedgerChunk {
    pub(crate) fn after(history: &History, body: &CompiledBody, step: &VerifiedStep) -> Self {
        let previous = history.chain.head().map(|head| &head.segment.chunk);
        let gross: Vec<(Compensated, Compensated)> = step.gross().collect();
        let step_col = |(forward, reverse): (Compensated, Compensated),
                        (from_forward, from_reverse): (Compensated, Compensated)| {
            let next_forward = if forward.bits() == [0, 0] {
                from_forward
            } else {
                from_forward.plus(forward)
            };
            let next_reverse = if reverse.bits() == [0, 0] {
                from_reverse
            } else {
                from_reverse.plus(reverse)
            };
            ColumnStep {
                forward: [from_forward, next_forward],
                reverse: [from_reverse, next_reverse],
            }
        };
        let columns = match previous {
            Some(chunk) => gross
                .iter()
                .zip(&*chunk.columns)
                .map(|(&cur, prev)| step_col(cur, (prev.forward[1], prev.reverse[1])))
                .collect(),
            None => gross
                .iter()
                .map(|&cur| step_col(cur, (Compensated::ZERO, Compensated::ZERO)))
                .collect(),
        };
        let basis = body.conserved_basis();
        let step_qty =
            |combination: &ng_contract::Combination,
             incidence: &[(usize, i64)],
             (start, inflow, outflow): (Compensated, Compensated, Compensated)| {
                let inventory =
                    exact_total((combination.terms().iter()).map(|&(row, weight)| (step.value(row), weight)));
                let (into, out_of) = flowed(&gross, incidence, (inflow, outflow));
                QuantityStep {
                    inventory: [start, inventory],
                    inflow: [inflow, into],
                    outflow: [outflow, out_of],
                }
            };
        let quantities = match previous {
            Some(chunk) => basis
                .combinations()
                .iter()
                .zip(&history.incidence)
                .zip(&*chunk.quantities)
                .map(|((combination, incidence), last)| {
                    step_qty(
                        combination,
                        incidence,
                        (last.inventory[1], last.inflow[1], last.outflow[1]),
                    )
                })
                .collect(),
            None => basis
                .combinations()
                .iter()
                .zip(&history.incidence)
                .zip(&history.opening)
                .map(|((combination, incidence), &open)| {
                    step_qty(
                        combination,
                        incidence,
                        (open, Compensated::ZERO, Compensated::ZERO),
                    )
                })
                .collect(),
        };
        let latches = match previous {
            Some(chunk) => chunk.latches.iter().map(|slot| [slot[1]; 2]).collect(),
            None => vec![[[0, 0]; 2]; body.latch_targets().len()].into_boxed_slice(),
        };
        let edges = match previous {
            Some(chunk) => chunk.edges.iter().map(|slot| [slot[1]; 2]).collect(),
            None => vec![[0; 2]; body.rhythms().len()].into_boxed_slice(),
        };
        Self {
            interval: step.ticket().interval(),
            quantities,
            columns,
            latches,
            edges,
        }
    }
    pub(crate) fn latched(mut self, writes: &[Fired<LatchedValue>]) -> Self {
        for write in writes {
            let [count, _] = self.latches[write.setter()][0];
            self.latches[write.setter()][1] = [count + 1, write.value().bits()[0]];
        }
        self
    }
    pub(crate) fn edged(mut self, reset: &[RhythmId]) -> Self {
        for rhythm in reset {
            self.edges[rhythm.index()][1] += 1;
        }
        self
    }
    pub(crate) fn is_finite(&self) -> bool {
        let Self {
            interval: _,
            quantities,
            columns,
            edges: _,
            latches: _,
        } = self;
        let mut finite = true;
        for QuantityStep {
            inventory,
            inflow,
            outflow,
        } in quantities
        {
            finite &= AdmissibleSet::Finite.holds(inventory[0])
                & AdmissibleSet::Finite.holds(inventory[1])
                & AdmissibleSet::Finite.holds(inflow[0])
                & AdmissibleSet::Finite.holds(inflow[1])
                & AdmissibleSet::Finite.holds(outflow[0])
                & AdmissibleSet::Finite.holds(outflow[1]);
        }
        for ColumnStep { forward, reverse } in columns {
            finite &= AdmissibleSet::Finite.holds(forward[0])
                & AdmissibleSet::Finite.holds(forward[1])
                & AdmissibleSet::Finite.holds(reverse[0])
                & AdmissibleSet::Finite.holds(reverse[1]);
        }
        finite
    }
    fn shape(&self) -> Shape {
        (
            self.quantities.len(),
            self.columns.len(),
            self.edges.len(),
            self.latches.len(),
        )
    }
    fn byte_len(&self) -> usize {
        let (quantities, columns, rhythms, setters) = self.shape();
        2 * INSTANT + (quantities * 6 + columns * 4 + (rhythms + setters) * 2) * VALUE
    }
    fn heap_bytes(&self) -> usize {
        size_of_val(&*self.quantities)
            + size_of_val(&*self.columns)
            + size_of_val(&*self.edges)
            + size_of_val(&*self.latches)
    }
    fn write(&self, bytes: &mut Vec<u8>) {
        let Self {
            interval,
            quantities,
            columns,
            latches,
            edges,
        } = self;
        let start = bytes.len();
        bytes.reserve(self.byte_len());
        let put_u64 = |slot: &mut [u8], at: usize, word: u64| {
            slot[at..at + 8].copy_from_slice(&word.to_be_bytes());
        };
        let put_pair = |slot: &mut [u8], at: usize, value: Compensated| {
            let [hi, lo] = value.bits();
            put_u64(slot, at, hi);
            put_u64(slot, at + 8, lo);
        };
        let mut head = [0u8; 16];
        put_u64(&mut head, 0, interval.start().nanoseconds());
        put_u64(&mut head, 8, interval.end().nanoseconds());
        bytes.extend_from_slice(&head);
        for QuantityStep {
            inventory,
            inflow,
            outflow,
        } in quantities
        {
            let mut buf = [0u8; 96];
            put_pair(&mut buf, 0, inventory[0]);
            put_pair(&mut buf, 16, inventory[1]);
            put_pair(&mut buf, 32, inflow[0]);
            put_pair(&mut buf, 48, inflow[1]);
            put_pair(&mut buf, 64, outflow[0]);
            put_pair(&mut buf, 80, outflow[1]);
            bytes.extend_from_slice(&buf);
        }
        for ColumnStep { forward, reverse } in columns {
            let mut buf = [0u8; 64];
            put_pair(&mut buf, 0, forward[0]);
            put_pair(&mut buf, 16, forward[1]);
            put_pair(&mut buf, 32, reverse[0]);
            put_pair(&mut buf, 48, reverse[1]);
            bytes.extend_from_slice(&buf);
        }
        for &[start_count, end_count] in edges {
            let mut buf = [0u8; 32];
            put_u64(&mut buf, 0, (start_count as f64).to_bits());
            put_u64(&mut buf, 16, (end_count as f64).to_bits());
            bytes.extend_from_slice(&buf);
        }
        for &[start_latch, end_latch] in latches {
            let mut buf = [0u8; 32];
            put_u64(&mut buf, 0, start_latch[0]);
            put_u64(&mut buf, 8, start_latch[1]);
            put_u64(&mut buf, 16, end_latch[0]);
            put_u64(&mut buf, 24, end_latch[1]);
            bytes.extend_from_slice(&buf);
        }
        debug_assert_eq!(bytes.len(), start + self.byte_len());
    }
    fn read(read: &mut ByteReader<'_>, shape: Shape) -> Result<Self, Malformed> {
        let (quantities, columns, rhythms, setters) = shape;
        let interval = Interval::new(read.time()?, read.time()?).ok_or(Malformed)?;
        let quantities = (0..quantities)
            .map(|_| {
                Ok(QuantityStep {
                    inventory: [read.compensated()?, read.compensated()?],
                    inflow: [read.compensated()?, read.compensated()?],
                    outflow: [read.compensated()?, read.compensated()?],
                })
            })
            .collect::<Result<_, Malformed>>()?;
        let columns = (0..columns)
            .map(|_| {
                Ok(ColumnStep {
                    forward: [read.compensated()?, read.compensated()?],
                    reverse: [read.compensated()?, read.compensated()?],
                })
            })
            .collect::<Result<_, Malformed>>()?;
        let edges = (0..rhythms)
            .map(|_| {
                let [start, end] = [read_count(read)?, read_count(read)?];
                let added = end.checked_sub(start).ok_or(Malformed)?;
                (added <= 1).then_some([start, end]).ok_or(Malformed)
            })
            .collect::<Result<_, Malformed>>()?;
        let latches = (0..setters)
            .map(|_| {
                let start = [read.number()?, read.number()?];
                let end = [read.number()?, read.number()?];
                let valid =
                    |[count, bits]: [u64; 2]| f64::from_bits(bits).is_finite() && (count != 0 || bits == 0);
                if valid(start) && valid(end) && (start == end || end[0].checked_sub(start[0]) == Some(1)) {
                    Ok([start, end])
                } else {
                    Err(Malformed)
                }
            })
            .collect::<Result<_, _>>()?;
        let chunk = Self {
            interval,
            quantities,
            columns,
            latches,
            edges,
        };
        if chunk.is_finite() {
            Ok(chunk)
        } else {
            Err(Malformed)
        }
    }
}

type Shape = (usize, usize, usize, usize);

/// A step's 96-byte chain witness: the seal it builds on, its image digest and its ledger digest.
/// Its own seal recomputes from these three digests and its revision under the run's hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Witness {
    previous: Digest,
    image: Digest,
    ledger: Digest,
}

const _: () = assert!(size_of::<Witness>() == 96);

impl Witness {
    pub const fn new(previous: Digest, image: Digest, ledger: Digest) -> Self {
        Self {
            previous,
            image,
            ledger,
        }
    }
    pub const fn previous(&self) -> Digest {
        self.previous
    }
    pub const fn image(&self) -> Digest {
        self.image
    }
    pub const fn ledger(&self) -> Digest {
        self.ledger
    }
    pub fn seal(&self, hash: RecordHash, revision: u64) -> Digest {
        linked_digests(hash, self.previous, revision, self.image, self.ledger)
    }
    pub fn from_link(hash: RecordHash, link: &[u8]) -> Option<Self> {
        let (previous, rest) = link.split_at_checked(32)?;
        let (image, bytes) = rest.split_at_checked(32)?;
        let previous = Digest::from_bytes(*previous.first_chunk()?);
        let image = Digest::from_bytes(*image.first_chunk()?);
        let ledger = Digest::for_record(bytes, hash);
        Some(Self {
            previous,
            image,
            ledger,
        })
    }
}

fn linked_digests(
    hash: RecordHash,
    previous: Digest,
    revision: u64,
    image: Digest,
    ledger: Digest,
) -> Digest {
    let mut bytes = [0u8; 104];
    bytes[..32].copy_from_slice(previous.as_bytes());
    bytes[32..40].copy_from_slice(&revision.to_be_bytes());
    bytes[40..72].copy_from_slice(image.as_bytes());
    bytes[72..104].copy_from_slice(ledger.as_bytes());
    Digest::for_record(&bytes, hash)
}

fn linked(hash: RecordHash, previous: Digest, revision: u64, image: Digest, ledger: &[u8]) -> Digest {
    linked_digests(hash, previous, revision, image, Digest::for_record(ledger, hash))
}

const LINK_HEAD: usize = 2 * size_of::<Digest>();
const INSTANT: usize = size_of::<u64>();
const LINK_VALUES: usize = LINK_HEAD + 2 * INSTANT;
const VALUE: usize = size_of::<[u64; 2]>();
const WHOLE: u8 = 0;
const ENDS: u8 = 1;

fn values(bytes: &[u8]) -> Option<&[[u8; VALUE]]> {
    let (values, rest) = bytes.as_chunks::<VALUE>();
    rest.is_empty().then_some(values)
}

fn ends(compact: &[u8]) -> Option<(&[u8], Vec<&[u8; VALUE]>)> {
    let (&form, rest) = compact.split_first()?;
    match form {
        WHOLE => {
            let pairs = values(rest.get(LINK_VALUES..)?)?;
            let ends = pairs.iter().skip(1).step_by(2).collect();
            (pairs.len() % 2 == 0).then_some((rest.get(LINK_HEAD + INSTANT..LINK_VALUES)?, ends))
        }
        ENDS => {
            let rest = rest.get(size_of::<Digest>()..)?;
            let (time, ends) = rest.split_at_checked(INSTANT)?;
            Some((time, values(ends)?.iter().collect()))
        }
        _ => None,
    }
}

/// A compact link and the seal it was kept under.
#[derive(Clone, Copy)]
pub struct CompactLink<'b> {
    pub seal: Digest,
    pub bytes: &'b [u8],
}

/// The seal of the link `link` follows, which opens it.
pub fn follows(link: &[u8]) -> Option<Digest> {
    link.first_chunk().map(|&seal| Digest::from_bytes(seal))
}

/// A link as a history store may keep it. When `link` follows `previous`, only its image, its end time and each
/// curve's end value are kept; any other link is kept whole.
pub fn compact(previous: Option<CompactLink<'_>>, link: &[u8]) -> Vec<u8> {
    let pairs = link
        .get(LINK_VALUES..)
        .and_then(values)
        .filter(|pairs| pairs.len() % 2 == 0);
    let follows = previous.zip(pairs).is_some_and(|(previous, pairs)| {
        if link.get(..size_of::<Digest>()) != Some(previous.seal.as_bytes()) {
            return false;
        }
        let Some((&form, prev_rest)) = previous.bytes.split_first() else {
            return false;
        };
        match form {
            WHOLE => {
                let Some(prev_pairs) = prev_rest.get(LINK_VALUES..).and_then(values) else {
                    return false;
                };
                if prev_pairs.len() % 2 != 0 || prev_pairs.len() != pairs.len() {
                    return false;
                }
                if link.get(LINK_HEAD..LINK_HEAD + INSTANT) != prev_rest.get(LINK_HEAD + INSTANT..LINK_VALUES)
                {
                    return false;
                }
                let (cur_chunks, _) = pairs.as_chunks::<2>();
                let (prev_chunks, _) = prev_pairs.as_chunks::<2>();
                cur_chunks
                    .iter()
                    .zip(prev_chunks)
                    .all(|(cur, prev)| cur[0] == prev[1])
            }
            ENDS => {
                let Some(prev_rest) = prev_rest.get(size_of::<Digest>()..) else {
                    return false;
                };
                let Some((prev_time, prev_ends_bytes)) = prev_rest.split_at_checked(INSTANT) else {
                    return false;
                };
                let Some(prev_ends) = values(prev_ends_bytes) else {
                    return false;
                };
                if link.get(LINK_HEAD..LINK_HEAD + INSTANT) != Some(prev_time) {
                    return false;
                }
                if prev_ends.len() * 2 != pairs.len() {
                    return false;
                }
                let (cur_chunks, _) = pairs.as_chunks::<2>();
                cur_chunks
                    .iter()
                    .zip(prev_ends)
                    .all(|(cur, prev)| &cur[0] == prev)
            }
            _ => false,
        }
    });
    let (Some(pairs), true) = (pairs, follows) else {
        let mut whole = vec![0_u8; 1 + link.len()];
        whole[0] = WHOLE;
        whole[1..].copy_from_slice(link);
        return whole;
    };
    let header_len = 1 + size_of::<Digest>() + INSTANT;
    let mut kept = vec![0_u8; header_len + (pairs.len() / 2) * VALUE];
    kept[0] = ENDS;
    kept[1..1 + size_of::<Digest>()].copy_from_slice(&link[size_of::<Digest>()..LINK_HEAD]);
    kept[1 + size_of::<Digest>()..header_len].copy_from_slice(&link[LINK_HEAD + INSTANT..LINK_VALUES]);
    let (slots, _) = kept[header_len..].as_chunks_mut::<VALUE>();
    let (cur_chunks, _) = pairs.as_chunks::<2>();
    for (slot, cur) in slots.iter_mut().zip(cur_chunks) {
        *slot = cur[1];
    }
    kept
}

/// The exact link `compact` was given, from its compact form and the same `previous`. `None` when `compact`
/// is not a compact link or needs a `previous` it does not match in shape.
pub fn expand(previous: Option<CompactLink<'_>>, compact: &[u8]) -> Option<Vec<u8>> {
    let (&form, rest) = compact.split_first()?;
    match form {
        WHOLE => return Some(rest.to_vec()),
        ENDS => {}
        _ => return None,
    }
    let previous = previous?;
    let (start, starts) = ends(previous.bytes)?;
    let (image, rest) = rest.split_at_checked(size_of::<Digest>())?;
    let (end, held) = rest.split_at_checked(INSTANT)?;
    let mut values = values(held)?.iter();
    let mut link = Vec::with_capacity(LINK_VALUES + starts.len() * 2 * VALUE);
    link.extend_from_slice(previous.seal.as_bytes());
    for part in [image, start, end] {
        link.extend_from_slice(part);
    }
    for start in starts {
        link.extend_from_slice(start);
        link.extend_from_slice(values.next()?);
    }
    values.next().is_none().then_some(link)
}

pub(crate) struct Link {
    chunk: LedgerChunk,
    image: Digest,
    seal: Digest,
    witness: Witness,
    stored: Vec<u8>,
}
impl Link {
    pub(crate) fn seal(&self) -> Digest {
        self.seal
    }
}

/// The seal of revision 0 also covers the values bound for the run, because no later revision changes them.
#[derive(PartialEq)]
pub(crate) struct Origin {
    pub(crate) image: Digest,
    pub(crate) seal: Digest,
}

enum Chain {
    Opening,
    Grown {
        revision: NonZeroU64,
        opened: SimTime,
        head: Head,
    },
}
impl Chain {
    fn head(&self) -> Option<&Head> {
        match self {
            Self::Opening => None,
            Self::Grown { head, .. } => Some(head),
        }
    }
}

struct Head {
    segment: HistorySegment,
    image: Digest,
    seal: Digest,
    previous: Digest,
}

pub(crate) struct History {
    format: RecordFormat,
    opening: Vec<Compensated>,
    incidence: Vec<Vec<(usize, i64)>>,
    columns: usize,
    origin: Origin,
    chain: Chain,
    unkept: Vec<(Digest, Vec<u8>, Witness)>,
}
impl History {
    pub(crate) fn opening(
        format: RecordFormat,
        body: &CompiledBody,
        accepted: AcceptedStateView<'_>,
        run: Digest,
        image: Digest,
        parameters: Digest,
    ) -> Self {
        let combinations = body.conserved_basis().combinations();
        let opening = (combinations.iter())
            .map(|combination| {
                exact_total((combination.terms().iter()).map(|&(row, weight)| (accepted.value(row), weight)))
            })
            .collect();
        Self::from_opening(format, body, opening, run, image, parameters)
    }
    fn from_opening(
        format: RecordFormat,
        body: &CompiledBody,
        opening: Vec<Compensated>,
        run: Digest,
        image: Digest,
        parameters: Digest,
    ) -> Self {
        let combinations = body.conserved_basis().combinations();
        let incidence: Vec<Vec<(usize, i64)>> = (combinations.iter())
            .map(|combination| {
                let weight = |wanted| {
                    (combination.terms().iter())
                        .find(|term| term.0 == wanted)
                        .map_or(0, |term| term.1)
                };
                nonzero((body.columns().iter()).map(|column| {
                    let terms = (column.terms().iter()).map(|&(row, coefficient)| (row, coefficient));
                    exchanged(weight, terms, column.receipt().is_some())
                }))
            })
            .collect();
        let mut bytes = b"ng-record ledger opening 1".to_vec();
        for value in &opening {
            push_bits(&mut bytes, *value);
        }
        let columns = body.columns().len();
        push_every_column(&mut bytes, &incidence, columns);
        bytes.extend_from_slice(parameters.as_bytes());
        let seal = linked(format.hash(), run, 0, image, &bytes);
        Self {
            format,
            opening,
            incidence,
            columns,
            origin: Origin { image, seal },
            chain: Chain::Opening,
            unkept: Vec::new(),
        }
    }
    pub(crate) fn format(&self) -> RecordFormat {
        self.format
    }
    pub(crate) fn opening_values(&self) -> &[Compensated] {
        &self.opening
    }
    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }
    pub(crate) fn revision(&self) -> u64 {
        match &self.chain {
            Chain::Opening => 0,
            Chain::Grown { revision, .. } => revision.get(),
        }
    }
    pub(crate) fn seal(&self) -> Digest {
        self.chain.head().map_or(self.origin.seal, |head| head.seal)
    }
    pub(crate) fn previous(&self) -> Option<Digest> {
        self.chain.head().map(|head| head.previous)
    }
    pub(crate) fn head_image(&self) -> Digest {
        self.chain.head().map_or(self.origin.image, |head| head.image)
    }
    pub(crate) fn head_segment(&self) -> Option<&HistorySegment> {
        self.chain.head().map(|head| &head.segment)
    }
    pub(crate) fn opened(&self) -> Option<SimTime> {
        match &self.chain {
            Chain::Opening => None,
            Chain::Grown { opened, .. } => Some(*opened),
        }
    }
    pub(crate) fn head_link_bytes(&self) -> Option<Vec<u8>> {
        let head = self.chain.head()?;
        let mut stored = Vec::with_capacity(LINK_HEAD + head.segment.chunk.byte_len());
        stored.extend_from_slice(head.previous.as_bytes());
        stored.extend_from_slice(head.image.as_bytes());
        head.segment.chunk.write(&mut stored);
        debug_assert_eq!(
            linked(
                self.format.hash(),
                head.previous,
                self.revision(),
                head.image,
                &stored[LINK_HEAD..],
            ),
            head.seal
        );
        Some(stored)
    }
    pub(crate) fn oldest_unkept(&self) -> Option<Digest> {
        self.unkept.first().map(|(seal, _, _)| *seal)
    }
    pub(crate) fn unkept(&self) -> &[(Digest, Vec<u8>, Witness)] {
        &self.unkept
    }
    pub(crate) fn newest_unkept_before_head(&self) -> Option<Digest> {
        let head = self.seal();
        (self.unkept.iter().rev())
            .find(|(seal, _, _)| *seal != head)
            .map(|(seal, _, _)| *seal)
    }
    pub(crate) fn linked(&self, chunk: LedgerChunk, image: Digest) -> Link {
        let previous = self.seal();
        let mut stored = Vec::with_capacity(LINK_HEAD + chunk.byte_len());
        stored.extend_from_slice(previous.as_bytes());
        stored.extend_from_slice(image.as_bytes());
        chunk.write(&mut stored);
        debug_assert_eq!(stored.len(), LINK_HEAD + chunk.byte_len());
        let revision = self.revision() + 1;
        let hash = self.format.hash();
        let ledger = Digest::for_record(&stored[LINK_HEAD..], hash);
        let seal = linked_digests(hash, previous, revision, image, ledger);
        let witness = Witness::new(previous, image, ledger);
        Link {
            chunk,
            image,
            seal,
            witness,
            stored,
        }
    }
    pub(crate) fn push(&mut self, link: Link, store: &dyn HistoryStore) {
        let Link {
            chunk,
            image,
            seal,
            witness,
            stored,
        } = link;
        let revision = NonZeroU64::MIN.saturating_add(self.revision());
        let opened = match &self.chain {
            Chain::Opening => chunk.interval.start(),
            Chain::Grown { opened, .. } => *opened,
        };
        let previous = self.seal();
        let head = Head {
            segment: HistorySegment { chunk },
            image,
            seal,
            previous,
        };
        self.chain = Chain::Grown {
            revision,
            opened,
            head,
        };
        self.unkept.push((seal, stored, witness));
        self.keep_waiting(store);
    }
    pub(crate) fn keep_waiting(&mut self, store: &dyn HistoryStore) {
        let kept = (self.unkept.iter())
            .position(|(seal, link, witness)| store.keep_with_witness(*seal, link, *witness).is_err())
            .unwrap_or(self.unkept.len());
        self.unkept.drain(..kept);
    }
    fn before_head<'s>(&self, store: &'s dyn HistoryStore) -> Option<Walk<'s>> {
        let Chain::Grown { revision, head, .. } = &self.chain else {
            return None;
        };
        Some(Walk {
            store,
            format: self.format,
            shape: head.segment.chunk.shape(),
            origin: self.origin.seal,
            at: head.previous,
            revision: revision.get() - 1,
            done: false,
        })
    }
    pub(crate) fn holds(
        &self,
        seal: Digest,
        revision: u64,
        store: &dyn HistoryStore,
    ) -> Result<bool, CheckpointError> {
        let Some(head) = self.chain.head() else {
            return Ok(revision == 0 && seal == self.origin.seal);
        };
        let below = match self.revision().checked_sub(revision) {
            None => return Ok(false),
            Some(0) => return Ok(seal == head.seal),
            Some(below) => below,
        };
        let hash = self.format.hash();
        let shape = head.segment.chunk.shape();
        let mut at = head.previous;
        let mut step_rev = self.revision() - 1;
        for _ in 0..(below - 1) {
            let (previous, _) = verify_ancestor_step(store, hash, shape, at, step_rev)?;
            at = previous;
            step_rev -= 1;
        }
        if revision == 0 && at != self.origin.seal {
            return Err(CheckpointError::HistoryAltered { seal: at });
        }
        Ok(at == seal)
    }
    pub(crate) fn walked(
        body: &CompiledBody,
        start: Start,
        seal: Digest,
        revision: u64,
        trailer: Option<Trailer>,
        store: &dyn HistoryStore,
    ) -> Result<Self, CheckpointError> {
        let Start {
            format,
            run,
            opening,
            image,
            parameters,
        } = start;
        let mut history = Self::from_opening(format, body, opening, run, image, parameters);
        let shape = (
            body.conserved_basis().combinations().len(),
            body.columns().len(),
            body.rhythms().len(),
            body.latch_targets().len(),
        );
        if revision == 0 {
            if seal != history.origin.seal {
                return Err(CheckpointError::HistoryAltered { seal });
            }
            return Ok(history);
        }
        let hash = format.hash();
        let (newest, trailer_opened) = match trailer {
            Some(Trailer { opened, head_link }) => {
                let newest = parse_verified_link(hash, shape, seal, revision, &head_link)?;
                (newest, Some(opened))
            }
            None => {
                let newest = Walk {
                    store,
                    format,
                    shape,
                    origin: history.origin.seal,
                    at: seal,
                    revision,
                    done: false,
                }
                .read()?;
                (newest, None)
            }
        };
        let opened = if revision == 1 {
            if newest.previous != history.origin.seal {
                return Err(CheckpointError::HistoryAltered {
                    seal: newest.previous,
                });
            }
            let head_start = newest.chunk.interval.start();
            if let Some(opened) = trailer_opened
                && opened != head_start
            {
                return Err(CheckpointError::Malformed);
            }
            head_start
        } else if let Some(opened) = trailer_opened {
            let mut at = newest.previous;
            let mut step_rev = revision - 1;
            let mut first_start = None;
            while step_rev >= 1 {
                let (previous, start) = verify_ancestor_step(store, hash, shape, at, step_rev)?;
                if step_rev == 1 {
                    first_start = start;
                }
                at = previous;
                step_rev -= 1;
            }
            if at != history.origin.seal {
                return Err(CheckpointError::HistoryAltered { seal: at });
            }
            if let Some(start) = first_start
                && opened != start
            {
                return Err(CheckpointError::Malformed);
            }
            if opened >= newest.chunk.interval.start() {
                return Err(CheckpointError::Malformed);
            }
            opened
        } else {
            let mut at = newest.previous;
            let mut step_rev = revision - 1;
            while step_rev > 1 {
                let (previous, _) = verify_ancestor_step(store, hash, shape, at, step_rev)?;
                at = previous;
                step_rev -= 1;
            }
            let first = Walk {
                store,
                format,
                shape,
                origin: history.origin.seal,
                at,
                revision: 1,
                done: false,
            }
            .read()?;
            if first.previous != history.origin.seal {
                return Err(CheckpointError::HistoryAltered { seal: first.previous });
            }
            first.chunk.interval.start()
        };
        let Walked {
            chunk,
            image,
            seal,
            previous,
        } = newest;
        let head = Head {
            segment: HistorySegment { chunk },
            image,
            seal,
            previous,
        };
        history.chain = Chain::Grown {
            revision: NonZeroU64::new(revision).expect("revision > 0"),
            opened,
            head,
        };
        Ok(history)
    }
    pub(crate) fn digest(&self) -> Digest {
        let Self {
            format: _,
            opening,
            incidence,
            columns,
            origin: _,
            chain,
            unkept: _,
        } = self;
        let mut bytes = Vec::new();
        for value in opening {
            push_bits(&mut bytes, *value);
        }
        push_every_column(&mut bytes, incidence, *columns);
        if let Some(head) = chain.head() {
            head.segment.chunk.write(&mut bytes);
        }
        Digest::of_canonical(&bytes)
    }
}

pub(crate) struct Walk<'s> {
    store: &'s dyn HistoryStore,
    format: RecordFormat,
    shape: Shape,
    origin: Digest,
    at: Digest,
    revision: u64,
    done: bool,
}
pub(crate) struct Walked {
    chunk: LedgerChunk,
    image: Digest,
    seal: Digest,
    previous: Digest,
}
fn parse_verified_link(
    hash: RecordHash,
    shape: Shape,
    at: Digest,
    revision: u64,
    link: &[u8],
) -> Result<Walked, CheckpointError> {
    let altered = CheckpointError::HistoryAltered { seal: at };
    let (previous, rest) = link.split_at_checked(32).ok_or(altered)?;
    let (image, bytes) = rest.split_at_checked(32).ok_or(altered)?;
    let previous = Digest::from_bytes(*previous.first_chunk().ok_or(altered)?);
    let image = Digest::from_bytes(*image.first_chunk().ok_or(altered)?);
    if linked(hash, previous, revision, image, bytes) != at {
        return Err(altered);
    }
    let mut read = ByteReader::new(bytes);
    let chunk = LedgerChunk::read(&mut read, shape).map_err(|_| altered)?;
    read.finish().map_err(|_| altered)?;
    Ok(Walked {
        chunk,
        image,
        seal: at,
        previous,
    })
}

fn verify_ancestor_step(
    store: &dyn HistoryStore,
    hash: RecordHash,
    shape: Shape,
    at: Digest,
    revision: u64,
) -> Result<(Digest, Option<SimTime>), CheckpointError> {
    if let Some(witness) = store.resolve_witness(&at) {
        if witness.seal(hash, revision) != at {
            return Err(CheckpointError::HistoryAltered { seal: at });
        }
        return Ok((witness.previous(), None));
    }
    let link = (store.resolve(&at)).ok_or(CheckpointError::HistoryMissing { seal: at })?;
    let walked = parse_verified_link(hash, shape, at, revision, &link)?;
    Ok((walked.previous, Some(walked.chunk.interval.start())))
}

impl Walk<'_> {
    fn read(&self) -> Result<Walked, CheckpointError> {
        let at = self.at;
        let Some(link) = self.store.resolve(&at) else {
            if let Some(witness) = self.store.resolve_witness(&at) {
                return if witness.seal(self.format.hash(), self.revision) == at {
                    Err(CheckpointError::HistoryTrimmed { seal: at })
                } else {
                    Err(CheckpointError::HistoryAltered { seal: at })
                };
            }
            return Err(CheckpointError::HistoryMissing { seal: at });
        };
        parse_verified_link(self.format.hash(), self.shape, at, self.revision, &link)
    }
}
impl Iterator for Walk<'_> {
    type Item = Result<Walked, CheckpointError>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if self.revision == 0 {
            self.done = true;
            let altered = CheckpointError::HistoryAltered { seal: self.at };
            return (self.at != self.origin).then_some(Err(altered));
        }
        let walked = self.read();
        match &walked {
            Ok(link) => {
                self.at = link.previous;
                self.revision -= 1;
            }
            Err(_) => self.done = true,
        }
        Some(walked)
    }
}

pub(crate) struct Start {
    pub(crate) format: RecordFormat,
    pub(crate) run: Digest,
    pub(crate) opening: Vec<Compensated>,
    pub(crate) image: Digest,
    pub(crate) parameters: Digest,
}

/// Run identity, branch and the accepted base this view was lent at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistorySeal {
    pub run: Digest,
    pub branch: Digest,
    pub base: Digest,
}

/// One immutable view of one record's history over one conserved basis: the head from memory and every older
/// segment through the session's store.
pub struct ConservationView<'r> {
    pub(crate) history: &'r History,
    pub(crate) store: &'r dyn HistoryStore,
    pub(crate) body: &'r CompiledBody,
    pub(crate) seal: HistorySeal,
}
impl<'r> ConservationView<'r> {
    pub fn seal(&self) -> HistorySeal {
        self.seal
    }
    pub fn basis(&self) -> &'r ConservedBasis {
        self.body.conserved_basis()
    }
    /// Not part of the basis, so one basis serves models that declare different rhythms.
    pub fn rhythms(&self) -> impl ExactSizeIterator<Item = (RhythmId, Slot)> + 'r {
        self.body.rhythms()
    }
    /// Admission to the accepted head; `None` before the first accepted step.
    pub fn span(&self) -> Option<Interval> {
        let Chain::Grown { opened, head, .. } = &self.history.chain else {
            return None;
        };
        Interval::new(*opened, head.segment.chunk.interval.end())
    }
    /// The last accepted segment; `None` before the first accepted step.
    pub fn head(&self) -> Option<HistorySegment> {
        self.history.chain.head().map(|head| head.segment.clone())
    }
    /// Every accepted segment, newest first, each starting where the one before it in time ends.
    pub fn newest_first(&self) -> NewestFirst<'r> {
        NewestFirst {
            head: self.head(),
            walk: self.history.before_head(self.store),
        }
    }
    /// Walks and checks every link once, newest first, and keeps a mark for each page of links so a cursor reads a
    /// page again only when it reaches it. Fails with the first error a walk newest first meets.
    pub fn in_time_order(&self) -> Result<TimeOrder<'r>, CheckpointError> {
        build_time_order(self.history, self.store, self.store)
    }
}

struct StoreOrUnkept<'a> {
    store: &'a dyn HistoryStore,
    unkept: &'a [(Digest, Vec<u8>, Witness)],
}
impl HistoryStore for StoreOrUnkept<'_> {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.store.resolve(seal).or_else(|| {
            (self.unkept.iter().rev())
                .find(|(held, _, _)| held == seal)
                .map(|(_, bytes, _)| bytes.clone())
        })
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.store.keep(seal, link)
    }
    fn resolve_witness(&self, seal: &Digest) -> Option<Witness> {
        self.store.resolve_witness(seal).or_else(|| {
            (self.unkept.iter().rev())
                .find(|(held, _, _)| held == seal)
                .map(|(_, _, witness)| *witness)
        })
    }
    fn keep_with_witness(&self, seal: Digest, link: &[u8], witness: Witness) -> Result<(), CheckpointError> {
        self.store.keep_with_witness(seal, link, witness)
    }
}

fn build_time_order<'s>(
    history: &History,
    walk_store: &dyn HistoryStore,
    order_store: &'s dyn HistoryStore,
) -> Result<TimeOrder<'s>, CheckpointError> {
    let mut order = TimeOrder {
        store: order_store,
        format: history.format,
        shape: (0, 0, 0, 0),
        origin: history.origin.seal,
        marks: Vec::new(),
        head: None,
    };
    let Chain::Grown { revision, head, .. } = &history.chain else {
        return Ok(order);
    };
    order.shape = head.segment.chunk.shape();
    let mut page: Option<Mark> = None;
    for (count, walked) in (0..).zip(history.before_head(walk_store).into_iter().flatten()) {
        let walked = walked?;
        let start = walked.chunk.interval.start();
        match &mut page {
            Some(mark) if mark.links < PAGE => {
                mark.links += 1;
                mark.oldest_start = start;
            }
            _ => {
                order.marks.extend(page.take());
                page = Some(Mark {
                    newest: walked.seal,
                    revision: revision.get() - 1 - count,
                    links: 1,
                    oldest_start: start,
                });
            }
        }
    }
    order.marks.extend(page);
    order.marks.reverse();
    order.head = Some((revision.get(), head.segment.clone()));
    Ok(order)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConservationRefusal {
    /// A session of another run, another branch, or another origin.
    OtherRun,
    /// A session whose accepted head does not follow the last revision read: skipped, repeated, or earlier.
    Gap { expected: Digest, found: Option<Digest> },
}

struct PageMark {
    newest: Digest,
    revision: u64,
    links: u64,
}

struct PartialPage {
    newest: Digest,
    previous: Digest,
    revision: u64,
    links: u64,
}

enum Prefix<'m> {
    Empty,
    Ready(Box<TimeOrder<'m>>, Vec<(Digest, Vec<u8>, Witness)>),
    Failed(CheckpointError),
    Done,
}

/// A live conservation view minted by one `Session`, bound to its run, branch, fork ancestry and origin. Advances
/// one accepted step at a time and serves trailing segments in time order from the session's store while holding
/// at most one page of decoded segments and one mark per page across the open window.
pub struct ConservationFeed<'m> {
    store: &'m dyn HistoryStore,
    body: &'m CompiledBody,
    format: RecordFormat,
    shape: Shape,
    origin: Digest,
    run: Digest,
    branch: Digest,
    ancestry: Vec<BranchFork>,
    admission: SimTime,
    last_revision: u64,
    last_seal: Digest,
    head_end: Option<SimTime>,
    pending_before_head: Option<Digest>,
    pages: VecDeque<PageMark>,
    partial: Option<PartialPage>,
    trailing: Vec<(u64, HistorySegment)>,
    tracking_trailing: bool,
    prefix: Prefix<'m>,
}
impl<'m> ConservationFeed<'m> {
    pub(crate) fn from_record(record: &PatientRecord<'m>, store: &'m dyn HistoryStore) -> Self {
        let body = record.body();
        let history = record.history();
        let format = history.format();
        let shape = (
            body.conserved_basis().combinations().len(),
            body.columns().len(),
            body.rhythms().len(),
            body.latch_targets().len(),
        );
        let origin = history.origin().seal;
        let run = record.identity().digest();
        let branch = record.branch().id();
        let ancestry = record.branch().forks().to_vec();
        let last_revision = history.revision();
        let last_seal = history.seal();
        let pending_before_head = history.newest_unkept_before_head();
        let (admission, head_end, pages, partial, prefix) = match &history.chain {
            Chain::Opening => (
                record.accepted().time(),
                None,
                VecDeque::new(),
                None,
                Prefix::Empty,
            ),
            Chain::Grown {
                revision,
                opened,
                head,
            } => {
                let end = Some(head.segment.interval().end());
                let backing = StoreOrUnkept {
                    store,
                    unkept: history.unkept(),
                };
                match build_time_order(history, &backing, store) {
                    Ok(order) => {
                        let pages = (order.marks.iter())
                            .map(|mark| PageMark {
                                newest: mark.newest,
                                revision: mark.revision,
                                links: mark.links,
                            })
                            .collect();
                        let partial = Some(PartialPage {
                            newest: head.seal,
                            previous: head.previous,
                            revision: revision.get(),
                            links: 1,
                        });
                        (
                            *opened,
                            end,
                            pages,
                            partial,
                            Prefix::Ready(Box::new(order), history.unkept().to_vec()),
                        )
                    }
                    Err(error) => (*opened, end, VecDeque::new(), None, Prefix::Failed(error)),
                }
            }
        };
        Self {
            store,
            body,
            format,
            shape,
            origin,
            run,
            branch,
            ancestry,
            admission,
            last_revision,
            last_seal,
            head_end,
            pending_before_head,
            pages,
            partial,
            trailing: Vec::new(),
            tracking_trailing: true,
            prefix,
        }
    }
    pub fn seal(&self) -> HistorySeal {
        HistorySeal {
            run: self.run,
            branch: self.branch,
            base: self.last_seal,
        }
    }
    pub fn basis(&self) -> &'m ConservedBasis {
        self.body.conserved_basis()
    }
    pub fn rhythms(&self) -> impl ExactSizeIterator<Item = (RhythmId, Slot)> + 'm {
        self.body.rhythms()
    }
    pub fn admission(&self) -> SimTime {
        self.admission
    }
    pub fn span(&self) -> Option<Interval> {
        Interval::new(self.admission, self.head_end?)
    }
    pub fn revision(&self) -> u64 {
        self.last_revision
    }
    /// The newest pre-head link still waiting for the history store to accept it, if any.
    pub fn pending_before_head(&self) -> Option<Digest> {
        self.pending_before_head
    }
    /// Advances by one accepted step of the same run, branch and fork ancestry. Refuses another run, another
    /// branch or ancestry, or any skipped or repeated revision without changing this view.
    pub fn advance<'s, S>(
        &mut self,
        session: &'s Session<'m, S>,
    ) -> Result<AcceptedStep<'_, 'm, 's>, ConservationRefusal> {
        let record = session.record();
        let history = record.history();
        if record.identity().digest() != self.run
            || record.branch().id() != self.branch
            || record.branch().forks() != self.ancestry.as_slice()
            || history.origin().seal != self.origin
            || history.format() != self.format
        {
            return Err(ConservationRefusal::OtherRun);
        }
        let expected = self.last_seal;
        let found = history.previous();
        if found != Some(expected) || history.revision() != self.last_revision + 1 {
            return Err(ConservationRefusal::Gap { expected, found });
        }
        let revision = history.revision();
        let seal = history.seal();
        let segment = history.head_segment().expect("a revision above zero has a head");
        self.store = session.store();
        self.last_revision = revision;
        self.last_seal = seal;
        self.head_end = Some(segment.interval().end());
        self.pending_before_head = history.newest_unkept_before_head();
        if self.tracking_trailing {
            match &mut self.partial {
                Some(page) if page.links < PAGE => {
                    page.newest = seal;
                    page.previous = expected;
                    page.revision = revision;
                    page.links += 1;
                }
                slot => {
                    if let Some(full) = slot.take() {
                        self.pages.push_back(PageMark {
                            newest: full.newest,
                            revision: full.revision,
                            links: full.links,
                        });
                    }
                    *slot = Some(PartialPage {
                        newest: seal,
                        previous: expected,
                        revision,
                        links: 1,
                    });
                }
            }
        }
        Ok(AcceptedStep {
            feed: self,
            revision,
            segment,
            unkept: history.unkept(),
        })
    }
    /// Replays the verified prefix once, oldest first from `from`, handing each accepted step to `visit`.
    /// Does nothing at admission or on a second call.
    pub fn take_prefix(
        &mut self,
        from: SimTime,
        mut visit: impl FnMut(&mut AcceptedStep<'_, 'm, '_>) -> bool,
    ) -> Result<(), CheckpointError> {
        match core::mem::replace(&mut self.prefix, Prefix::Done) {
            Prefix::Empty | Prefix::Done => Ok(()),
            Prefix::Failed(error) => Err(error),
            Prefix::Ready(order, unkept) => {
                if from > self.admission && self.head_end.is_some_and(|end| end >= from) {
                    let backing = StoreOrUnkept {
                        store: self.store,
                        unkept: &unkept,
                    };
                    if let Err(error) = self.prime_trailing(&backing) {
                        self.pages.shrink_to_fit();
                        return Err(error);
                    }
                }
                let backing = StoreOrUnkept {
                    store: self.store,
                    unkept: &unkept,
                };
                let mut result = Ok(());
                for item in order.cursor(from, &backing) {
                    match item {
                        Ok((revision, segment)) => {
                            let mut step = AcceptedStep {
                                feed: self,
                                revision,
                                segment: &segment,
                                unkept: &unkept,
                            };
                            if !visit(&mut step) {
                                break;
                            }
                        }
                        Err(error) => {
                            result = Err(error);
                            break;
                        }
                    }
                }
                self.pages.shrink_to_fit();
                if self.trailing.is_empty() {
                    self.trailing.shrink_to_fit();
                }
                result
            }
        }
    }
    /// Drops all trailing page marks and buffered segments once fixed windows are permanently finished.
    pub fn release_trailing(&mut self) {
        self.tracking_trailing = false;
        self.pages.clear();
        self.pages.shrink_to_fit();
        self.partial = None;
        self.trailing.clear();
        self.trailing.shrink_to_fit();
    }
    /// The oldest revision whose complete link this feed may still read from its store, accounting for
    /// 64-link page boundaries. `None` once trailing pages are no longer needed.
    pub fn oldest_retained_revision(&self) -> Option<u64> {
        if !self.tracking_trailing {
            return None;
        }
        if let Some(mark) = self.pages.front() {
            return Some(mark.revision - mark.links + 1);
        }
        self.partial.as_ref().map(|page| page.revision - page.links + 1)
    }
    /// Heap and inline bytes currently held by this view.
    pub fn memory_bytes(&self) -> usize {
        let trailing_heap: usize = self
            .trailing
            .iter()
            .map(|(_, segment)| segment.chunk.heap_bytes())
            .sum();
        let prefix_bytes = match &self.prefix {
            Prefix::Ready(order, unkept) => {
                size_of::<TimeOrder<'m>>()
                    + order.marks.capacity() * size_of::<Mark>()
                    + order
                        .head
                        .as_ref()
                        .map_or(0, |(_, segment)| segment.chunk.heap_bytes())
                    + unkept.capacity() * size_of::<(Digest, Vec<u8>, Witness)>()
                    + unkept.iter().map(|(_, bytes, _)| bytes.capacity()).sum::<usize>()
            }
            Prefix::Empty | Prefix::Failed(_) | Prefix::Done => 0,
        };
        size_of::<Self>()
            + self.ancestry.capacity() * size_of::<BranchFork>()
            + self.pages.capacity() * size_of::<PageMark>()
            + self.trailing.capacity() * size_of::<(u64, HistorySegment)>()
            + trailing_heap
            + prefix_bytes
    }
    fn load_page_from(
        &mut self,
        store: &dyn HistoryStore,
        newest: Digest,
        mut revision: u64,
        links: u64,
    ) -> Result<(), CheckpointError> {
        let walk = Walk {
            store,
            format: self.format,
            shape: self.shape,
            origin: self.origin,
            at: newest,
            revision,
            done: false,
        };
        self.trailing.clear();
        let take = usize::try_from(links).unwrap_or(usize::MAX);
        self.trailing.reserve(take);
        for walked in walk.take(take) {
            match walked {
                Ok(walked) => {
                    self.trailing
                        .push((revision, HistorySegment { chunk: walked.chunk }));
                }
                Err(error) => {
                    self.trailing.clear();
                    return Err(error);
                }
            }
            revision -= 1;
        }
        Ok(())
    }
    fn prime_trailing(&mut self, store: &dyn HistoryStore) -> Result<(), CheckpointError> {
        if !self.tracking_trailing || !self.trailing.is_empty() {
            return Ok(());
        }
        if let Some(mark) = self.pages.pop_front() {
            return self.load_page_from(store, mark.newest, mark.revision, mark.links);
        }
        let Some(page) = self.partial.as_ref() else {
            return Ok(());
        };
        if page.links > 1 {
            let count = page.links - 1;
            let (start_seal, start_revision) = (page.previous, page.revision - 1);
            self.load_page_from(store, start_seal, start_revision, count)?;
            if let Some(page) = &mut self.partial {
                page.links = 1;
            }
        }
        Ok(())
    }
    fn next_trailing_with_head(
        &mut self,
        head_revision: u64,
        head_segment: &HistorySegment,
        unkept: &[(Digest, Vec<u8>, Witness)],
    ) -> Result<Option<(u64, HistorySegment)>, CheckpointError> {
        if !self.tracking_trailing {
            return Ok(None);
        }
        if (self.trailing.last()).is_some_and(|(revision, _)| *revision <= head_revision) {
            return Ok(self.trailing.pop());
        }
        if !self.trailing.is_empty() {
            return Ok(None);
        }
        if let Some(mark) = self.pages.front() {
            let oldest = mark.revision - mark.links + 1;
            if oldest > head_revision {
                return Ok(None);
            }
            let mark = self.pages.pop_front().expect("checked front");
            let backing = StoreOrUnkept {
                store: self.store,
                unkept,
            };
            self.load_page_from(&backing, mark.newest, mark.revision, mark.links)?;
            return Ok((self.trailing.last())
                .is_some_and(|(revision, _)| *revision <= head_revision)
                .then(|| self.trailing.pop())
                .flatten());
        }
        let Some(page) = self.partial.as_ref() else {
            return Ok(None);
        };
        let oldest = page.revision - page.links + 1;
        if oldest > head_revision {
            return Ok(None);
        }
        if page.links == 1 {
            debug_assert_eq!(page.revision, head_revision);
            let revision = page.revision;
            self.partial = None;
            return Ok(Some((revision, head_segment.clone())));
        }
        let count = page.links - 1;
        let (start_seal, start_revision) = (page.previous, page.revision - 1);
        let backing = StoreOrUnkept {
            store: self.store,
            unkept,
        };
        self.load_page_from(&backing, start_seal, start_revision, count)?;
        if let Some(page) = &mut self.partial {
            page.links = 1;
        }
        Ok((self.trailing.last())
            .is_some_and(|(revision, _)| *revision <= head_revision)
            .then(|| self.trailing.pop())
            .flatten())
    }
}

/// One accepted step lent by `ConservationFeed`, paired with that feed's trailing cursor.
pub struct AcceptedStep<'f, 'm, 's> {
    feed: &'f mut ConservationFeed<'m>,
    revision: u64,
    segment: &'s HistorySegment,
    unkept: &'s [(Digest, Vec<u8>, Witness)],
}
impl<'m, 's> AcceptedStep<'_, 'm, 's> {
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn segment(&self) -> &'s HistorySegment {
        self.segment
    }
    pub fn next_trailing(&mut self) -> Result<Option<(u64, HistorySegment)>, CheckpointError> {
        self.feed
            .next_trailing_with_head(self.revision, self.segment, self.unkept)
    }
}

const PAGE: u64 = 64;

struct Mark {
    newest: Digest,
    revision: u64,
    links: u64,
    oldest_start: SimTime,
}

/// A complete history, checked once from the head to admission, that lends its accepted segments in the order a
/// session accepted them. It holds one mark for each page of links and the head.
pub struct TimeOrder<'r> {
    store: &'r dyn HistoryStore,
    format: RecordFormat,
    shape: Shape,
    origin: Digest,
    marks: Vec<Mark>,
    head: Option<(u64, HistorySegment)>,
}
impl TimeOrder<'_> {
    /// Each accepted segment with its revision, oldest first, from the oldest of the last page whose oldest segment
    /// starts before `instant`, or from admission when none does. It reads each link of a page through the store
    /// again, checked as `newest_first` checks it, when it reaches that page, and holds one page at most. A link
    /// lost after `in_time_order` fails here only if this cursor reaches its page; if several pages lose links
    /// mid-walk, the oldest damaged page reached reports its newest lost link.
    pub fn from(&self, instant: SimTime) -> OldestFirst<'_> {
        self.cursor(instant, self.store)
    }
    fn cursor<'a>(&'a self, instant: SimTime, store: &'a dyn HistoryStore) -> OldestFirst<'a> {
        let before = |start: SimTime| start < instant;
        let page = match &self.head {
            Some((_, head)) if before(head.interval().start()) => self.marks.len(),
            _ => (self.marks.partition_point(|mark| before(mark.oldest_start))).saturating_sub(1),
        };
        OldestFirst {
            order: self,
            store,
            page,
            held: Vec::new(),
            head: self.head.clone(),
        }
    }
}
pub struct OldestFirst<'t> {
    order: &'t TimeOrder<'t>,
    store: &'t dyn HistoryStore,
    page: usize,
    held: Vec<(u64, HistorySegment)>,
    head: Option<(u64, HistorySegment)>,
}
impl Iterator for OldestFirst<'_> {
    type Item = Result<(u64, HistorySegment), CheckpointError>;
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(held) = self.held.pop() {
            return Some(Ok(held));
        }
        let order = self.order;
        let Some(mark) = order.marks.get(self.page) else {
            return self.head.take().map(Ok);
        };
        self.page += 1;
        let walk = Walk {
            store: self.store,
            format: order.format,
            shape: order.shape,
            origin: order.origin,
            at: mark.newest,
            revision: mark.revision,
            done: false,
        };
        let mut revision = mark.revision;
        for walked in walk.take(usize::try_from(mark.links).unwrap_or(usize::MAX)) {
            match walked {
                Ok(walked) => self.held.push((revision, HistorySegment { chunk: walked.chunk })),
                Err(error) => {
                    (self.page, self.head) = (order.marks.len(), None);
                    self.held.clear();
                    return Some(Err(error));
                }
            }
            revision -= 1;
        }
        self.held.pop().map(Ok)
    }
}
pub struct NewestFirst<'r> {
    head: Option<HistorySegment>,
    walk: Option<Walk<'r>>,
}
impl Iterator for NewestFirst<'_> {
    type Item = Result<HistorySegment, CheckpointError>;
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(head) = self.head.take() {
            return Some(Ok(head));
        }
        let walked = self.walk.as_mut()?.next()?;
        Some(walked.map(|walked| HistorySegment { chunk: walked.chunk }))
    }
}
#[derive(Clone)]
pub struct HistorySegment {
    chunk: LedgerChunk,
}
impl HistorySegment {
    pub fn interval(&self) -> Interval {
        self.chunk.interval
    }
    pub fn basis(&self) -> DenseBasis {
        DenseBasis::CHORD
    }
    pub fn inventory(&self, quantity: QuantityId) -> Curve<'_> {
        self.curve(&self.chunk.quantities[quantity.index()].inventory)
    }
    /// Cumulative gross inflow since admission.
    pub fn inflow(&self, quantity: QuantityId) -> Curve<'_> {
        self.curve(&self.chunk.quantities[quantity.index()].inflow)
    }
    /// Cumulative gross outflow since admission.
    pub fn outflow(&self, quantity: QuantityId) -> Curve<'_> {
        self.curve(&self.chunk.quantities[quantity.index()].outflow)
    }
    /// One column's cumulative gross forward and reverse extents since admission.
    pub fn exchange(&self, column: ColumnId) -> (Curve<'_>, Curve<'_>) {
        let step = &self.chunk.columns[column.index()];
        (self.curve(&step.forward), self.curve(&step.reverse))
    }
    /// The value this setter wrote at the segment's end, including a write that repeated its last value.
    pub fn latched(&self, setter: usize) -> Option<Compensated> {
        let &[[old_count, _], [new_count, bits]] = self.chunk.latches.get(setter)?;
        Compensated::from_bits([bits, 0]).filter(|_| new_count != old_count)
    }
    pub fn ends_on_edge(&self, rhythm: RhythmId) -> bool {
        (self.chunk.edges.get(rhythm.index())).is_some_and(|&[start, end]| end > start)
    }
    pub fn heap_bytes(&self) -> usize {
        self.chunk.heap_bytes()
    }
    fn curve<'s>(&self, coefficients: &'s [Compensated; 2]) -> Curve<'s> {
        Curve {
            interval: self.chunk.interval,
            coefficients,
        }
    }
}
/// One quantity's or one column's curve over one segment, compensated, in Bernstein form.
pub struct Curve<'s> {
    interval: Interval,
    coefficients: &'s [Compensated; 2],
}
impl Curve<'_> {
    /// The Bernstein coefficients of this curve restricted to `piece`; `None` outside the segment. Same
    /// degree, so two curves on one piece subtract coefficient by coefficient, and the hull of the result
    /// bounds the difference.
    pub fn on(&self, piece: Interval) -> Option<Vec<Compensated>> {
        let inside = self.interval.start() <= piece.start() && piece.end() <= self.interval.end();
        inside.then(|| vec![self.at(piece.start()), self.at(piece.end())])
    }
    fn at(&self, instant: SimTime) -> Compensated {
        let reached = instant.nanoseconds() - self.interval.start().nanoseconds();
        let [start, end] = *self.coefficients;
        Compensated::between(start, end, reached, self.interval.length_ns())
    }
}

/// A verified contiguous span of complete links anchored to a verified checkpoint whose prefix chains back
/// to admission through witnesses or links. Built without running any core so a flight recorder's span can
/// be checked from the store alone while streaming at `O(PAGE)` memory.
pub struct RetainedSpan<'m, 's> {
    body: &'m CompiledBody,
    store: &'s dyn HistoryStore,
    format: RecordFormat,
    shape: Shape,
    origin: Digest,
    seal: HistorySeal,
    opened: SimTime,
    from_revision: u64,
    span: Option<Interval>,
    base_head: Option<(u64, HistorySegment)>,
    marks: Vec<Mark>,
    head: Option<(u64, HistorySegment)>,
}
impl<'m, 's> RetainedSpan<'m, 's> {
    pub fn seal(&self) -> HistorySeal {
        self.seal
    }
    pub fn basis(&self) -> &'m ConservedBasis {
        self.body.conserved_basis()
    }
    pub fn rhythms(&self) -> impl ExactSizeIterator<Item = (RhythmId, Slot)> + 'm {
        self.body.rhythms()
    }
    pub fn opened(&self) -> SimTime {
        self.opened
    }
    pub fn from_revision(&self) -> u64 {
        self.from_revision
    }
    pub fn span(&self) -> Option<Interval> {
        self.span
    }
    /// Each accepted segment in this span with its revision, oldest first, reading at most one `PAGE` of
    /// links from the store at a time.
    pub fn from(&self, instant: SimTime) -> RetainedCursor<'_> {
        if self
            .head
            .as_ref()
            .is_some_and(|(_, segment)| segment.interval().start() < instant)
        {
            return RetainedCursor {
                span: self,
                base_head: None,
                page: self.marks.len(),
                held: Vec::new(),
                head: self.head.clone(),
            };
        }
        let pos = self.marks.partition_point(|mark| mark.oldest_start < instant);
        if pos > 0 {
            RetainedCursor {
                span: self,
                base_head: None,
                page: pos - 1,
                held: Vec::new(),
                head: self.head.clone(),
            }
        } else {
            RetainedCursor {
                span: self,
                base_head: self.base_head.clone(),
                page: 0,
                held: Vec::new(),
                head: self.head.clone(),
            }
        }
    }
    /// Heap and inline bytes held by this paged span index (excluding transient cursor pages).
    pub fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            + self.marks.capacity() * size_of::<Mark>()
            + self.base_head.as_ref().map_or(0, |(_, seg)| seg.heap_bytes())
            + self.head.as_ref().map_or(0, |(_, seg)| seg.heap_bytes())
    }
}

pub struct RetainedCursor<'t> {
    span: &'t RetainedSpan<'t, 't>,
    base_head: Option<(u64, HistorySegment)>,
    page: usize,
    held: Vec<(u64, HistorySegment)>,
    head: Option<(u64, HistorySegment)>,
}
impl Iterator for RetainedCursor<'_> {
    type Item = Result<(u64, HistorySegment), CheckpointError>;
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(base) = self.base_head.take() {
            return Some(Ok(base));
        }
        if let Some(held) = self.held.pop() {
            return Some(Ok(held));
        }
        let span = self.span;
        let Some(mark) = span.marks.get(self.page) else {
            return self.head.take().map(Ok);
        };
        self.page += 1;
        let walk = Walk {
            store: span.store,
            format: span.format,
            shape: span.shape,
            origin: span.origin,
            at: mark.newest,
            revision: mark.revision,
            done: false,
        };
        let mut revision = mark.revision;
        for walked in walk.take(usize::try_from(mark.links).unwrap_or(usize::MAX)) {
            match walked {
                Ok(walked) => self.held.push((revision, HistorySegment { chunk: walked.chunk })),
                Err(error) => {
                    (self.page, self.head) = (span.marks.len(), None);
                    self.held.clear();
                    return Some(Err(error));
                }
            }
            revision -= 1;
        }
        self.held.pop().map(Ok)
    }
}

/// Verifies `from_checkpoint` and its chain back to admission through witnesses or links, then verifies
/// every complete link from `from_checkpoint` through `(head_seal, head_revision)` and indexes them in
/// `PAGE`-sized marks without holding every decoded chunk in memory or running a core.
pub fn retained_span<'m, 's>(
    body: &'m CompiledBody,
    expected: &RunIdentity,
    from_checkpoint: &Checkpoint,
    head_seal: Digest,
    head_revision: u64,
    store: &'s dyn HistoryStore,
) -> Result<RetainedSpan<'m, 's>, CheckpointError> {
    if expected.model() != body.model_hash() {
        return Err(CheckpointError::IdentityMismatch);
    }
    let VerifiedBase {
        format,
        origin,
        branch,
        opened,
        revision: base_revision,
        seal: base_seal,
        head: base_head,
    } = verify_base(from_checkpoint, expected, body, store)?;
    if head_revision < base_revision {
        return Err(CheckpointError::NotOnThisBranch);
    }
    let shape = (
        body.conserved_basis().combinations().len(),
        body.columns().len(),
        body.rhythms().len(),
        body.latch_targets().len(),
    );
    let mut marks = Vec::new();
    let (head, span) = if head_revision == base_revision {
        if head_seal != base_seal {
            return Err(CheckpointError::HistoryAltered { seal: head_seal });
        }
        let span = base_head.as_ref().map(HistorySegment::interval);
        (None, span)
    } else {
        let newest = Walk {
            store,
            format,
            shape,
            origin,
            at: head_seal,
            revision: head_revision,
            done: false,
        }
        .read()?;
        let span_end = newest.chunk.interval.end();
        let mut span_start = newest.chunk.interval.start();
        let mut at = newest.previous;
        let mut rev = head_revision - 1;
        let head = Some((head_revision, HistorySegment { chunk: newest.chunk }));
        let mut page: Option<Mark> = None;
        while rev > base_revision {
            let walked = Walk {
                store,
                format,
                shape,
                origin,
                at,
                revision: rev,
                done: false,
            }
            .read()?;
            let start = walked.chunk.interval.start();
            span_start = start;
            match &mut page {
                Some(mark) if mark.links < PAGE => {
                    mark.links += 1;
                    mark.oldest_start = start;
                }
                _ => {
                    marks.extend(page.take());
                    page = Some(Mark {
                        newest: at,
                        revision: rev,
                        links: 1,
                        oldest_start: start,
                    });
                }
            }
            at = walked.previous;
            rev -= 1;
        }
        marks.extend(page.take());
        if at != base_seal {
            return Err(CheckpointError::HistoryAltered { seal: at });
        }
        marks.reverse();
        if let Some(seg) = &base_head {
            span_start = seg.interval().start();
        }
        (head, Interval::new(span_start, span_end))
    };
    Ok(RetainedSpan {
        body,
        store,
        format,
        shape,
        origin,
        seal: HistorySeal {
            run: expected.digest(),
            branch,
            base: head_seal,
        },
        opened,
        from_revision: base_revision,
        span,
        base_head: base_head.map(|seg| (base_revision, seg)),
        marks,
        head,
    })
}

#[cfg(test)]
mod tests {
    use super::{ExactSum, exact_total, exchanged, flowed, nonzero, push_every_column};
    use ng_contract::{Compensated, Dimensionless, Measure};

    fn two_to(power: i32) -> f64 {
        f64::from_bits(((1023 + power) as u64) << 52)
    }
    fn exact(value: f64) -> Compensated {
        Compensated::of(&Measure::<Dimensionless>::new(value).expect("finite"))
    }
    fn pair(hi: f64, lo: f64) -> Compensated {
        Compensated::from_bits([hi.to_bits(), lo.to_bits()]).expect("a normalized pair")
    }
    fn total(terms: &[(Compensated, i64)]) -> Compensated {
        exact_total(terms.iter().copied())
    }
    fn fold(terms: &[(Compensated, i64)]) -> Compensated {
        (terms.iter()).fold(Compensated::ZERO, |sum, &(value, weight)| {
            sum.plus(value.scaled(weight))
        })
    }
    fn finite(value: Compensated) -> bool {
        value.at_most(value)
    }

    #[test]
    fn an_exact_total_reads_one_value_however_its_rows_split_it() {
        let rows = [
            pair(1000.0, 3.8173233833909553e-17),
            pair(599.9999999999999, -2.158212844549645e-14),
            pair(85.0, 2.096380695060251e-20),
        ];
        let moved = exact(7.506156663584488e-24);
        let after = [rows[0], rows[1].minus(moved), rows[2].plus(moved)];
        assert_eq!(
            after[1].plus(moved).bits(),
            rows[1].bits(),
            "the second row holds the transfer exactly"
        );
        assert_eq!(
            after[2].minus(moved).bits(),
            rows[2].bits(),
            "the third row holds the transfer exactly"
        );
        let [before, after] = [rows, after].map(|rows| rows.map(|row| (row, 1)));
        let folded = fold(&after).minus(fold(&before));
        assert_eq!(
            folded.bits(),
            exact(-two_to(-96)).bits(),
            "the fold moves by one last place"
        );
        assert_eq!(
            total(&after).bits(),
            total(&before).bits(),
            "the exact total does not"
        );
    }

    #[test]
    fn an_exact_total_cancels_weighs_and_keeps_its_low_part() {
        let cancelled = total(&[(exact(1e16), 1), (exact(1.0), 3), (exact(-1e16), 1)]);
        assert_eq!(cancelled.bits(), exact(3.0).bits(), "rows of both signs cancel");
        let weighed = total(&[(exact(1.0).plus(exact(two_to(-80))), 1000), (exact(-1000.0), 1)]);
        assert_eq!(
            weighed.bits(),
            exact(1000.0 * two_to(-80)).bits(),
            "a weight multiplies the low part too"
        );
        let negative = total(&[(exact(-2.5), 2), (exact(two_to(-200)), -1)]);
        assert_eq!(negative.bits(), pair(-5.0, -two_to(-200)).bits());
        let low = total(&[(exact(1.0), 1), (exact(two_to(-60)), 1)]);
        assert_eq!(low.bits(), pair(1.0, two_to(-60)).bits(), "the low part stays");
        let rounded = total(&[(exact(1.0), 1), (exact(two_to(-60)), 1), (exact(two_to(-120)), 1)]);
        assert_eq!(
            rounded.bits(),
            pair(1.0, two_to(-60)).bits(),
            "rounded once below the pair's last place"
        );
    }

    #[test]
    fn an_exact_total_breaks_a_tie_to_even() {
        let even = total(&[(exact(1.0), 1), (exact(two_to(-53)), 1)]);
        assert_eq!(
            even.bits(),
            pair(1.0, two_to(-53)).bits(),
            "a tie in the high part keeps the even float"
        );
        let odd = 1.0 + two_to(-52);
        let up = total(&[(exact(odd), 1), (exact(two_to(-53)), 1)]);
        assert_eq!(
            up.bits(),
            pair(1.0 + two_to(-51), -two_to(-53)).bits(),
            "and rounds an odd one up"
        );
        let low = total(&[(exact(1.0), 1), (exact(two_to(-60)), 1), (exact(two_to(-113)), 1)]);
        assert_eq!(
            low.bits(),
            pair(1.0, two_to(-60)).bits(),
            "a tie in the low part keeps the even float"
        );
        let negative = total(&[
            (exact(-1.0), 1),
            (exact(-two_to(-60)), 1),
            (exact(-two_to(-113)), 1),
        ]);
        assert_eq!(negative.bits(), pair(-1.0, -two_to(-60)).bits(), "on either sign");
        let odd = two_to(-60) + two_to(-112);
        let up = total(&[(exact(1.0), 1), (exact(odd), 1), (exact(two_to(-113)), 1)]);
        assert_eq!(
            up.bits(),
            pair(1.0, two_to(-60) + two_to(-111)).bits(),
            "and a tie in the low part rounds an odd one up"
        );
    }

    #[test]
    fn an_exact_total_holds_the_smallest_and_largest_parts() {
        let smallest = f64::from_bits(1);
        assert_eq!(
            total(&[(exact(smallest), 3)]).bits(),
            exact(f64::from_bits(3)).bits()
        );
        let subnormal = total(&[(exact(two_to(-1022)), 1), (exact(-smallest), 1)]);
        assert_eq!(
            subnormal.bits(),
            exact(two_to(-1022) - smallest).bits(),
            "below the smallest normal"
        );
        let largest = total(&[(exact(f64::MAX), 1), (exact(1.0), 1), (exact(f64::MAX), -1)]);
        assert_eq!(
            largest.bits(),
            exact(1.0).bits(),
            "the largest part cancels exactly"
        );
        assert_eq!(total(&[(exact(f64::MAX), 1)]).bits(), exact(f64::MAX).bits());
        assert!(
            !finite(total(&[(exact(f64::MAX), 2)])),
            "a sum past the finite range is not finite"
        );
        let overflowed = exact(f64::MAX).scaled(2);
        assert!(
            !finite(total(&[(exact(1.0), 1), (overflowed, 1)])),
            "a row that is not finite gives a total that is not"
        );
        let nan = overflowed.minus(overflowed);
        assert!(
            !finite(total(&[(nan, 1), (exact(1.0), 1)])),
            "nor does a part that is not a number"
        );
    }

    #[test]
    fn an_exact_total_past_the_finite_range_is_not_finite_where_the_fold_reads_a_finite_one() {
        let heavy = [
            (exact(two_to(970)), (1 << 53) - 2),
            (exact(two_to(970)), (1 << 53) + 1),
        ];
        let below = two_to(970) - two_to(917);
        let light = [two_to(1023), two_to(1023) - two_to(971), below]
            .into_iter()
            .chain([two_to(915); 4])
            .map(|row| (exact(row), 1))
            .collect::<Vec<_>>();
        for (terms, rows) in [(&heavy[..], "weights past 2^53"), (&light[..], "unit weights")] {
            assert!(finite(fold(terms)), "the fold reads {rows} as finite");
            assert!(!finite(total(terms)), "2^1024 - 2^970 from {rows} is not finite");
            let negated: Vec<_> = terms.iter().map(|&(row, weight)| (row, -weight)).collect();
            assert!(!finite(total(&negated)), "nor its negative from {rows}");
        }
    }

    struct Draws(u64);
    impl Draws {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, limit: u64) -> u64 {
            self.next() % limit
        }
        fn float(&mut self, power: i32) -> f64 {
            let mantissa = self.next() >> 11 | 1 << 52;
            f64::from_bits(((1023 + power) as u64) << 52 | (mantissa & ((1 << 52) - 1)))
        }
        fn value(&mut self, power: i32) -> Compensated {
            let below = self.below(40) as i32;
            let low = self.float(power - 54 - below);
            let low = if self.next() & 1 == 1 { -low } else { low };
            exact(self.float(power)).plus(exact(low))
        }
    }

    #[test]
    fn a_lone_row_of_unit_weight_reads_as_the_limbs_read_it() {
        let mut draws = Draws(0x51_7CC1_B727_220A);
        let zero_low = pair(5.0, -0.0);
        let rows = (0..2_000).map(|_| {
            let power = draws.below(80) as i32 - 40;
            draws.value(power)
        });
        for row in rows.chain([zero_low, Compensated::ZERO.minus(zero_low)]) {
            for weight in [1, -1] {
                let mut limbs = ExactSum::new();
                for part in row.bits().map(f64::from_bits) {
                    limbs.add(part, weight);
                }
                let read = limbs.pair();
                assert_eq!(total(&[(row, weight)]).bits(), read.bits(), "{row:?} at {weight}");
            }
        }
    }

    #[test]
    fn the_fold_and_the_exact_total_agree_where_the_fold_is_exact() {
        let mut draws = Draws(0x9E37_79B9_7F4A_7C15);
        for _ in 0..2_000 {
            let terms: Vec<_> = (0..1 + draws.below(12))
                .map(|_| (exact((draws.next() >> 24) as f64), draws.below(7) as i64 - 3))
                .collect();
            assert_eq!(total(&terms).bits(), fold(&terms).bits(), "{terms:?}");
        }
    }

    fn last_place(value: Compensated) -> f64 {
        f64::from_bits((((value.bits()[0] >> 52) & 0x7ff) - 105) << 52)
    }

    #[test]
    fn a_row_update_rounds_under_4_last_places_at_a_unit_coefficient_and_under_7_at_any_other() {
        let mut draws = Draws(0x2545_F491_4F6C_DD1D);
        let (mut unit, mut other) = (0.0f64, 0.0f64);
        for _ in 0..200_000 {
            let power = draws.below(60) as i32 - 30;
            let row = draws.value(power);
            let coefficient = match draws.below(3) {
                0 => 1,
                1 => -1,
                _ => (2 + draws.below(9) as i64) * if draws.next() & 1 == 1 { 1 } else { -1 },
            };
            let smaller = draws.below(64) as i32 + 4;
            let transfer = draws.value(power - smaller);
            let transfer = if draws.next() & 1 == 1 {
                transfer
            } else {
                Compensated::ZERO.minus(transfer)
            };
            let exact_after = total(&[(row, 1), (transfer, coefficient)]);
            if !Compensated::ZERO.at_most(exact_after) {
                continue;
            }
            let after = row.plus(transfer.scaled(coefficient));
            let error = total(&[(after, 1), (row, -1), (transfer, -coefficient)]).abs();
            let larger = if row.at_most(exact_after) {
                exact_after
            } else {
                row
            };
            let error_hi = f64::from_bits(error.bits()[0]);
            let used = error_hi / last_place(larger);
            if coefficient.abs() == 1 {
                let own = error_hi / last_place(exact_after);
                assert!(
                    error.at_most(exact(4.0 * last_place(exact_after))),
                    "{own} last places at a unit coefficient"
                );
                unit = if own > unit { own } else { unit };
            } else {
                assert!(
                    error.at_most(exact(7.0 * last_place(larger))),
                    "{used} last places at {coefficient}"
                );
                other = if used > other { used } else { other };
            }
        }
        assert!(
            unit > 0.5 && other > 0.5,
            "the draws reach the rounding: {unit} {other}"
        );
    }

    const FUEL: usize = 0;
    const CARBON_DIOXIDE: usize = 1;
    fn carbon(row: usize) -> i64 {
        i64::from(row == FUEL || row == CARBON_DIOXIDE)
    }
    fn gained(terms: &[(usize, i64)]) -> i64 {
        terms
            .iter()
            .map(|&(row, coefficient)| coefficient * carbon(row))
            .sum()
    }

    #[test]
    fn carbon_a_reaction_makes_inside_the_body_leaves_closure_open_instead_of_counting_as_exchange() {
        let burn_making_carbon = [(FUEL, -1), (CARBON_DIOXIDE, 2)];
        let fuel_supply = [(FUEL, 1)];
        let inventory = gained(&burn_making_carbon) + gained(&fuel_supply);
        let exchange = exchanged(carbon, burn_making_carbon.into_iter(), false)
            + exchanged(carbon, fuel_supply.into_iter(), true);
        assert_eq!(
            (inventory, exchange),
            (2, 1),
            "one unit of each: the supply crosses the boundary, the burn's extra carbon does not"
        );
    }

    #[test]
    fn the_nonzero_columns_flow_and_seal_with_the_bits_of_every_column() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut draw = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let columns = 48;
        for _ in 0..64 {
            let dense: Vec<i64> = (0..columns)
                .map(|column| match draw() % 8 {
                    _ if column == columns - 1 => [-2, -1, 1, 3][(draw() % 4) as usize],
                    0 => -1,
                    1 => 2,
                    _ => 0,
                })
                .collect();
            let sparse = nonzero(dense.iter().copied());
            let mut bytes = Vec::new();
            push_every_column(&mut bytes, core::slice::from_ref(&sparse), columns);
            let every: Vec<u8> = dense.iter().flat_map(|net| net.to_be_bytes()).collect();
            assert_eq!(bytes, every, "the seal reads every column's weight");
            let (mut sparse_flow, mut dense_flow) = (
                (Compensated::ZERO, Compensated::ZERO),
                (Compensated::ZERO, Compensated::ZERO),
            );
            for _ in 0..4 {
                let mut amount = || {
                    let scale = two_to((draw() % 80) as i32 - 40);
                    exact(scale * (1.0 + (draw() >> 12) as f64 / two_to(52)))
                };
                let gross: Vec<(Compensated, Compensated)> =
                    (0..columns).map(|_| (amount(), amount())).collect();
                sparse_flow = flowed(&gross, &sparse, sparse_flow);
                let (mut into, mut out_of) = dense_flow;
                for (&(forward, reverse), &net) in gross.iter().zip(&dense) {
                    if net > 0 {
                        into = into.plus(forward.scaled(net));
                        out_of = out_of.plus(reverse.scaled(net));
                    } else if net < 0 {
                        out_of = out_of.plus(forward.scaled(-net));
                        into = into.plus(reverse.scaled(-net));
                    }
                }
                dense_flow = (into, out_of);
                assert_eq!(
                    (sparse_flow.0.bits(), sparse_flow.1.bits()),
                    (dense_flow.0.bits(), dense_flow.1.bits()),
                    "the walk over nonzero columns adds the dense walk's terms in its order"
                );
            }
        }
    }

    #[test]
    fn compact_and_chunk_write_roundtrip_without_allocation_mismatch() {
        use super::{
            ColumnStep, CompactLink, ENDS, LINK_HEAD, LedgerChunk, QuantityStep, WHOLE, compact, expand,
        };
        use ng_contract::{Digest, Interval, SimTime};

        let seal0 = Digest::of_canonical(b"s0");
        let seal1 = Digest::of_canonical(b"s1");
        let seal2 = Digest::of_canonical(b"s2");
        let img1 = Digest::of_canonical(b"i1");
        let img2 = Digest::of_canonical(b"i2");
        let img3 = Digest::of_canonical(b"i3");
        let v0 = exact(1.0);
        let v1 = exact(2.5);
        let v2 = exact(4.75);
        let v3 = exact(9.25);
        let build_chunk = |t0, t1, s0: Compensated, s1: Compensated, step_idx: u64| {
            let shift = |base: Compensated, delta| {
                if ng_contract::AdmissibleSet::Finite.holds(base) {
                    base.plus(exact(delta))
                } else {
                    base
                }
            };
            LedgerChunk {
                interval: Interval::new(SimTime::from_ns(t0), SimTime::from_ns(t1)).expect("interval"),
                quantities: vec![QuantityStep {
                    inventory: [s0, s1],
                    inflow: [shift(s0, 0.125), shift(s1, 0.125)],
                    outflow: [shift(s0, 0.25), shift(s1, 0.25)],
                }]
                .into_boxed_slice(),
                columns: vec![ColumnStep {
                    forward: [shift(s0, 0.375), shift(s1, 0.375)],
                    reverse: [shift(s0, 0.5), shift(s1, 0.5)],
                }]
                .into_boxed_slice(),
                edges: vec![[step_idx, step_idx + 1]].into_boxed_slice(),
                latches: vec![[
                    [step_idx, (step_idx as f64).to_bits()],
                    [step_idx + 1, ((step_idx + 1) as f64).to_bits()],
                ]]
                .into_boxed_slice(),
            }
        };
        let make_link = |prev: Digest, image: Digest, chunk: &LedgerChunk| {
            let mut out = Vec::with_capacity(LINK_HEAD + chunk.byte_len());
            out.extend_from_slice(prev.as_bytes());
            out.extend_from_slice(image.as_bytes());
            chunk.write(&mut out);
            assert_eq!(out.len(), LINK_HEAD + chunk.byte_len());
            out
        };
        let c1 = build_chunk(0, 10, v0, v1, 0);
        assert!(c1.is_finite());
        let l1 = make_link(seal0, img1, &c1);
        let k1 = compact(None, &l1);
        assert_eq!(k1[0], WHOLE);
        assert_eq!(expand(None, &k1).as_deref(), Some(l1.as_slice()));

        let c2 = build_chunk(10, 20, v1, v2, 1);
        let l2 = make_link(seal1, img2, &c2);
        let k2 = compact(
            Some(CompactLink {
                seal: seal1,
                bytes: &k1,
            }),
            &l2,
        );
        assert_eq!(k2[0], ENDS);
        assert_eq!(
            expand(
                Some(CompactLink {
                    seal: seal1,
                    bytes: &k1
                }),
                &k2
            )
            .as_deref(),
            Some(l2.as_slice())
        );

        let c3 = build_chunk(20, 30, v2, v3, 2);
        let l3 = make_link(seal2, img3, &c3);
        let k3 = compact(
            Some(CompactLink {
                seal: seal2,
                bytes: &k2,
            }),
            &l3,
        );
        assert_eq!(k3[0], ENDS);
        assert_eq!(
            expand(
                Some(CompactLink {
                    seal: seal2,
                    bytes: &k2
                }),
                &k3
            )
            .as_deref(),
            Some(l3.as_slice())
        );
        let assert_chunk_roundtrip = |link: &[u8], expected: &LedgerChunk| {
            let mut reader = ng_contract::ByteReader::new(&link[LINK_HEAD..]);
            let decoded = LedgerChunk::read(&mut reader, expected.shape()).expect("decode chunk");
            reader.finish().expect("trailing bytes");
            assert_eq!(decoded.interval, expected.interval);
            assert_eq!(decoded.edges, expected.edges);
            assert_eq!(decoded.latches, expected.latches);
            assert_eq!(decoded.quantities.len(), expected.quantities.len());
            for (actual, want) in decoded.quantities.iter().zip(expected.quantities.iter()) {
                assert_eq!(
                    actual.inventory.map(Compensated::bits),
                    want.inventory.map(Compensated::bits)
                );
                assert_eq!(
                    actual.inflow.map(Compensated::bits),
                    want.inflow.map(Compensated::bits)
                );
                assert_eq!(
                    actual.outflow.map(Compensated::bits),
                    want.outflow.map(Compensated::bits)
                );
            }
            assert_eq!(decoded.columns.len(), expected.columns.len());
            for (actual, want) in decoded.columns.iter().zip(expected.columns.iter()) {
                assert_eq!(
                    actual.forward.map(Compensated::bits),
                    want.forward.map(Compensated::bits)
                );
                assert_eq!(
                    actual.reverse.map(Compensated::bits),
                    want.reverse.map(Compensated::bits)
                );
            }
        };
        assert_chunk_roundtrip(&l1, &c1);
        assert_chunk_roundtrip(&l2, &c2);
        assert_chunk_roundtrip(&l3, &c3);

        let bad_prev = make_link(seal1, img2, &build_chunk(10, 20, v2, v2, 1));
        assert_eq!(
            compact(
                Some(CompactLink {
                    seal: seal1,
                    bytes: &k1
                }),
                &bad_prev
            )[0],
            WHOLE
        );

        let inf = Compensated::from_bits([f64::INFINITY.to_bits(), 0]).expect("inf");
        let nonfinite = build_chunk(0, 10, v0, inf, 0);
        assert!(!nonfinite.is_finite());
    }
}
