extern crate alloc;

#[allow(dead_code)]
mod body_common;

use body_common::{MILLISECOND, SECOND, count, every_column, finite, lead};
use core::fmt::Write;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Curve, HistorySegment, Running, Session};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const PASS: u64 = 600;
const FOUR_HOURS: u64 = 4 * 3_600;
const LIVER: &str = "liver bed";
/// Synthetic: the meal's water, and its glucose for each unit of that water. The gut's own meal holds less glucose a
/// unit of water than the blood does and thins the blood's glucose. This one holds more, which the first test checks.
/// It is small enough to leave the stomach, which the standing intake keeps filling, in the pass's first half.
const WATER: f64 = 54.0;
const GLUCOSE_A_WATER: f64 = 24.0;
/// The share of the meal's glucose under which what the gut's lumens still hold counts as absorbed.
const LEFT: f64 = 0.01;

const fn law(owner: &'static str, local: &'static str) -> LawName {
    LawName { owner, local }
}
const CROSSING: LawName = law(Hepatic::CARD, "cell membrane glucose");
const MADE: LawName = law(Hepatic::CARD, "glycogen made");
const BROKEN_DOWN: LawName = law(Hepatic::CARD, "glycogen broken down");
const ABSORBED: LawName = law(Gastrointestinal::CARD, "absorb amino acids");
const INTO_UREA: LawName = law(Hepatic::CARD, "amino acids into urea and glucose");
const URINE: LawName = law(Boundary::CARD, "urine");

fn at(seconds: u64) -> SimTime {
    SimTime::from_ns(anchor_moment().nanoseconds() + seconds * SECOND)
}

fn since(time: SimTime) -> f64 {
    (time.nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64
}

/// Every amount synthetic: water with the sodium and potassium the gut's meal holds for each unit of it and chloride
/// to match them, glucose, and a unit of amino acids for each of water.
fn meal() -> BoundaryEvent {
    let (sodium, potassium) = (WATER * 100.0 / 3.0, WATER * 5.0 / 3.0);
    let meal = Meal::new(at(65))
        .with(finite::<Water>(WATER))
        .with(finite::<Sodium>(sodium))
        .with(finite::<Potassium>(potassium))
        .with(finite::<Chloride>(sodium + potassium))
        .with(finite::<Glucose>(GLUCOSE_A_WATER * WATER))
        .with(finite::<AminoAcids>(WATER));
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"a meal")),
        at(5),
        BoundaryInput::Meal(meal),
    )
}

/// Every amount, and every column's gross extents since admission, at one moment of a pass.
struct Read {
    time: f64,
    amounts: Vec<f64>,
    gross: Vec<[f64; 2]>,
}

fn reached(head: &HistorySegment, column: ColumnId) -> [f64; 2] {
    let (forward, reverse) = head.exchange(column);
    let reached = |curve: Curve<'_>| lead(curve.on(head.interval()).expect("inside its segment")[1]);
    [reached(forward), reached(reverse)]
}

impl Read {
    fn of(body: &CompiledBody, session: &Session<'_, Running>) -> Self {
        let view = session.record().accepted();
        // A pass opens with no step accepted and on a store that keeps nothing, so every extent is zero there.
        let mut gross = vec![[0.0; 2]; body.columns().len()];
        if let Some(head) = session.conservation().head() {
            for column in every_column(body) {
                gross[column.index()] = reached(&head, column);
            }
        }
        Self {
            time: since(view.time()),
            amounts: (body.rows().iter())
                .map(|row| lead(view.value(row.id())))
                .collect(),
            gross,
        }
    }

    fn amount(&self, body: &CompiledBody, key: &str, space: Space, species: Species) -> f64 {
        let found: Vec<RowId> = (body.rows().iter())
            .filter(|row| {
                matches!(row.kind(), RowKind::Amount { site, space: at, species: held }
                    if site.key() == key && at == space && held == species)
            })
            .map(|row| row.id())
            .collect();
        assert_eq!(found.len(), 1, "{species:?} in the {key}'s {space:?}");
        self.amounts[found[0].index()]
    }
}

/// Each pass resumes its checkpoint on a store that keeps nothing, so a column's extents at a read are its extents
/// since admission.
struct Start {
    body: CompiledBody,
    core: ng_solver::Core,
    saved: Checkpoint,
    identity: RunIdentity,
}

impl Start {
    fn on(events: Vec<BoundaryEvent>) -> Self {
        let body = whole_body().expect("compiled");
        let packet = body_packet(&body).expect("a packet");
        let core = ng_solver::Core::new(LONGEST_STEP);
        let (saved, identity) = {
            let lens = body_lens(&body).expect("a lens");
            let port = BoundaryPort::new(events).expect("the anchor's events");
            let admitted = admit_at(&body, packet, port, &core, &lens, anchor_moment(), &KeepsNothing)
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let session = admitted.session;
            (
                session.checkpoint().expect("a checkpoint"),
                session.record().identity().clone(),
            )
        };
        Self {
            body,
            core,
            saved,
            identity,
        }
    }

    /// A pass's reads: one at its opening, then one at each of `ends`.
    fn pass(&self, events: Vec<BoundaryEvent>, ends: &[u64]) -> Vec<Read> {
        let body = &self.body;
        let mut session =
            Session::resume(&self.saved, &self.identity, body, &self.core, &KeepsNothing).expect("resumed");
        for event in events {
            let input =
                AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), event);
            session.enqueue(input).expect("enqueued");
        }
        let mut reads = vec![Read::of(body, &session)];
        for &end in ends {
            session = match run_until(session, at(end)) {
                Ok(next) => next,
                Err(stopped) => panic!(
                    "faulted after {} s: {:?}",
                    since(stopped.record().accepted().time()),
                    stopped.fault()
                ),
            };
            reads.push(Read::of(body, &session));
        }
        reads
    }
}

/// Pools counted as one, each by a whole number, with every column that moves the count and by how much for each unit
/// of its extent.
struct Pools {
    rows: Vec<(RowId, i64)>,
    movers: Vec<(ColumnId, i64)>,
}

impl Pools {
    /// A column that moves the count and is none of `routes` is refused: a balance over the routes would leave it out.
    fn of(body: &CompiledBody, routes: &[LawName], counted: impl Fn(SiteId, Species, Space) -> i64) -> Self {
        let rows: Vec<(RowId, i64)> = (body.rows().iter())
            .filter_map(|row| match row.kind() {
                RowKind::Amount { site, species, space } => Some((row.id(), counted(site, species, space))),
                RowKind::Memory(_) | RowKind::Algebraic(_) => None,
            })
            .filter(|(_, count)| *count != 0)
            .collect();
        let on = |at: RowId| {
            (rows.iter())
                .find(|(row, _)| *row == at)
                .map_or(0, |(_, count)| *count)
        };
        let movers: Vec<(ColumnId, i64)> = (every_column(body).into_iter())
            .map(|column| {
                let terms = body.columns()[column.index()].terms();
                (
                    column,
                    terms.iter().map(|&(row, times)| times * on(row)).sum::<i64>(),
                )
            })
            .filter(|(_, net)| *net != 0)
            .collect();
        for (column, _) in &movers {
            let origin = body.columns()[column.index()].origin();
            assert!(
                routes.contains(&origin),
                "{origin:?} moves these pools and is no route of their balance"
            );
        }
        Self { rows, movers }
    }

    fn held(&self, read: &Read) -> f64 {
        (self.rows.iter())
            .map(|&(row, count)| count as f64 * read.amounts[row.index()])
            .sum()
    }

    /// The count's change from one read to another, as the terms of a sum.
    fn change(&self, [from, to]: [&Read; 2]) -> Vec<f64> {
        (self.rows.iter())
            .flat_map(|&(row, count)| {
                let count = count as f64;
                [
                    count * to.amounts[row.index()],
                    -count * from.amounts[row.index()],
                ]
            })
            .collect()
    }

    /// What the columns of `route` added to the count from one read to another, as the terms of a sum.
    fn added(&self, body: &CompiledBody, route: LawName, [from, to]: [&Read; 2]) -> Vec<f64> {
        (self.movers.iter())
            .filter(|(column, _)| body.columns()[column.index()].origin() == route)
            .flat_map(|&(column, net)| {
                let (net, [forward, reverse], [was_forward, was_reverse]) =
                    (net as f64, to.gross[column.index()], from.gross[column.index()]);
                [
                    net * forward,
                    -net * reverse,
                    -net * was_forward,
                    net * was_reverse,
                ]
            })
            .collect()
    }
}

fn total(terms: &[f64]) -> f64 {
    terms.iter().sum()
}

/// What is left of a sum that a balance says is zero, and its bound. Each term is an amount or an extent read to its
/// leading binary64, times a whole count, added in binary64: three roundings a term, each of at most `2^-53` of the
/// terms' magnitudes together. The bound is twice that.
fn left(added: &[&[f64]], taken: &[&[f64]]) -> (f64, f64) {
    let terms: Vec<f64> = (added.iter().flat_map(|terms| terms.iter().copied()))
        .chain(taken.iter().flat_map(|terms| terms.iter().map(|term| -term)))
        .collect();
    let magnitude: f64 = terms.iter().map(|term| term.abs()).sum();
    (total(&terms), 3.0 * f64::EPSILON * terms.len() as f64 * magnitude)
}

fn one_column(body: &CompiledBody, route: LawName) -> ColumnId {
    let found: Vec<ColumnId> = (every_column(body).into_iter())
        .filter(|column| body.columns()[column.index()].origin() == route)
        .collect();
    assert_eq!(found.len(), 1, "{route:?}");
    found[0]
}

fn glycogen(body: &CompiledBody) -> Pools {
    Pools::of(body, &[MADE, BROKEN_DOWN], |site, species, space| {
        i64::from(site.key() == LIVER && species == Species::Glycogen && space == Space::Cells)
    })
}

fn nitrogen_in(species: Species) -> i64 {
    match species.makeup() {
        Makeup::Atoms { elements, .. } => (elements.iter())
            .filter(|(element, _)| *element == Element::Nitrogen)
            .map(|&(_, atoms)| atoms)
            .sum(),
        Makeup::Carried { .. } | Makeup::Energy => 0,
    }
}

/// The nitrogen of the amino acids past the gut's lumens, and the nitrogen of the urea, each counted by its species'
/// own atoms.
struct Nitrogen {
    amino_acids: Pools,
    urea: Pools,
}

/// One balance of each: the box's, with what the urine took, and the urea's own.
struct Balanced {
    absorbed: f64,
    made: f64,
    amino_acids: (f64, f64),
    urea: (f64, f64),
    report: String,
}

impl Nitrogen {
    fn of(body: &CompiledBody) -> Self {
        let lumen = |site: SiteId, space: Space| {
            space == Space::Lumen && ["stomach", "small intestine"].contains(&site.key())
        };
        Self {
            amino_acids: Pools::of(body, &[ABSORBED, INTO_UREA, URINE], |site, species, space| {
                if species == Species::AminoAcids && !lumen(site, space) {
                    nitrogen_in(species)
                } else {
                    0
                }
            }),
            urea: Pools::of(body, &[INTO_UREA, URINE], |_, species, _| {
                if species == Species::Urea {
                    nitrogen_in(species)
                } else {
                    0
                }
            }),
        }
    }

    /// "Nitrogen absorbed equals urea nitrogen made plus the change in stores" (body ticket 14): the nitrogen absorbed
    /// is the urea nitrogen made, the change in the amino acids' and what the urine took of them; and the urea nitrogen
    /// made is the change in the urea's and what the urine took of it.
    fn balanced(&self, body: &CompiledBody, name: &str, reads: [&Read; 2]) -> Balanced {
        let (amino_acids, urea) = (&self.amino_acids, &self.urea);
        let absorbed = amino_acids.added(body, ABSORBED, reads);
        let used = amino_acids.added(body, INTO_UREA, reads);
        let made = urea.added(body, INTO_UREA, reads);
        let (kept, stored) = (amino_acids.change(reads), urea.change(reads));
        let (lost, passed) = (
            amino_acids.added(body, URINE, reads),
            urea.added(body, URINE, reads),
        );
        let balanced = Balanced {
            absorbed: total(&absorbed),
            made: total(&made),
            amino_acids: left(&[&absorbed, &lost], &[&made, &kept]),
            urea: left(&[&made, &passed], &[&stored]),
            report: String::new(),
        };
        let mut report = String::new();
        writeln!(
            report,
            "{name}, {} s to {} s: nitrogen absorbed {:e}, urea nitrogen made {:e} from {:e} of amino acids', the amino \
             acids' change {:+e}, the urea's change {:+e}, the urine's take of the amino acids' {:e} and of the urea's \
             {:e}; the amino acids' balance is off by {:e} against {:e}, the urea's by {:e} against {:e}",
            reads[0].time,
            reads[1].time,
            balanced.absorbed,
            balanced.made,
            -total(&used),
            total(&kept),
            total(&stored),
            -total(&lost),
            -total(&passed),
            balanced.amino_acids.0,
            balanced.amino_acids.1,
            balanced.urea.0,
            balanced.urea.1
        )
        .expect("a string takes it");
        Balanced { report, ..balanced }
    }
}

impl Balanced {
    fn holds(&self) -> bool {
        self.absorbed > 0.0
            && self.made > 0.0
            && self.amino_acids.0.abs() <= self.amino_acids.1
            && self.urea.0.abs() <= self.urea.1
    }
}

/// What one pass shows of the liver's glycogen: the glucose that crossed into its cells, the glycogen made, the store
/// at the pass's two ends, and whether the store's change is what its two reactions made and broke down.
struct Fed {
    crossed: f64,
    made: f64,
    glycogen: [f64; 2],
    closes: bool,
}

/// "Run: glycogen rises after a meal" (body ticket 14), ten minutes in. The metabolic card's held feed gives the
/// liver's cells less glucose as the meal's arrives, so the rise is small beside the store.
#[test]
fn a_meal_with_more_glucose_than_the_blood_raises_the_livers_glycogen() {
    let start = Start::on(WholeBody::anchored(anchor_moment()));
    let body = &start.body;
    let plain = start.pass(Vec::new(), &[PASS]);
    let fed = start.pass(vec![meal()], &[PASS]);
    let blood = |species| fed[0].amount(body, "systemic arteries", Space::Lumen, species);
    let in_the_blood = blood(Species::Glucose) / blood(Species::Water);
    let store = glycogen(body);
    let crossing = one_column(body, CROSSING);
    let into_cells = count(body, crossing, |site, species, space| {
        site.key() == LIVER && species == Species::Glucose && space == Space::Cells
    });
    let mut report = String::new();
    let [without, with] = [("no meal", &plain), ("a meal", &fed)].map(|(name, reads)| {
        let ends = [&reads[0], &reads[1]];
        let crossed = into_cells * (ends[1].gross[crossing.index()][0] - ends[1].gross[crossing.index()][1]);
        let made = store.added(body, MADE, ends);
        let broken_down = store.added(body, BROKEN_DOWN, ends);
        let change = store.change(ends);
        let (off, bound) = left(&[&made, &broken_down], &[&change]);
        writeln!(
            report,
            "{name}, to {} s: {crossed:e} of glucose crossed into the liver's cells; glycogen {:e} to {:e}, change \
             {:+e}, made {:e}, broken down {:e}, off by {off:e} against {bound:e}",
            ends[1].time,
            store.held(ends[0]),
            store.held(ends[1]),
            total(&change),
            total(&made),
            -total(&broken_down)
        )
        .expect("a string takes it");
        Fed {
            crossed,
            made: total(&made),
            glycogen: ends.map(|read| store.held(read)),
            closes: off.abs() <= bound,
        }
    });
    assert!(
        GLUCOSE_A_WATER > in_the_blood,
        "the blood holds {in_the_blood} of glucose a unit of water"
    );
    assert!(without.closes && with.closes, "{report}");
    assert!(with.crossed > without.crossed, "{report}");
    assert!(with.made > without.made, "{report}");
    assert!(
        with.glycogen[1] > with.glycogen[0] && with.glycogen[1] > without.glycogen[1],
        "{report}"
    );
}

/// "Run: nitrogen absorbed equals urea nitrogen made plus the change in stores" (body ticket 14), ten minutes into a
/// meal.
#[test]
fn the_nitrogen_absorbed_is_the_urea_nitrogen_made_and_the_change_in_the_amino_acids() {
    let start = Start::on(WholeBody::anchored(anchor_moment()));
    let body = &start.body;
    let fed = start.pass(vec![meal()], &[PASS]);
    let balanced = Nitrogen::of(body).balanced(body, "a meal", [&fed[0], &fed[1]]);
    assert!(balanced.holds(), "{}", balanced.report);
}

/// "Run: glycogen rises after a meal and falls overnight" (body ticket 14), in one pass with the standing intake kept
/// up. A fast with no meal raises the store by itself as the blood loses water, so only with the intake standing is the
/// fall the meal's.
#[test]
#[ignore = "a four-hour pass of the whole body: a job's evidence, not the merge proof's"]
fn the_livers_glycogen_rises_as_a_meal_is_absorbed_and_falls_once_it_has_been() {
    let start = Start::on(WholeBody::anchored(anchor_moment()));
    let body = &start.body;
    let ends: Vec<u64> = (1..=FOUR_HOURS / PASS).map(|read| read * PASS).collect();
    let fed = start.pass(vec![meal()], &ends);
    let store = glycogen(body);
    let in_the_lumens = |read: &Read| {
        ["stomach", "small intestine"]
            .map(|key| read.amount(body, key, Space::Lumen, Species::Glucose))
            .iter()
            .sum::<f64>()
    };
    let held: Vec<f64> = fed.iter().map(|read| store.held(read)).collect();
    let last = held.len() - 1;
    let absorbed = (1..=last).find(|&read| in_the_lumens(&fed[read]) < LEFT * GLUCOSE_A_WATER * WATER);
    let peak = (0..=last)
        .reduce(|best, read| if held[read] > held[best] { read } else { best })
        .expect("read");
    let mut report = String::new();
    for (read, held) in fed.iter().zip(&held) {
        writeln!(
            report,
            "at {} s the liver holds {held:e} of glycogen and the gut's lumens {:e} of glucose",
            read.time,
            in_the_lumens(read)
        )
        .expect("a string takes it");
    }
    let whole = [&fed[0], &fed[last]];
    let (made, broken_down, change) = (
        store.added(body, MADE, whole),
        store.added(body, BROKEN_DOWN, whole),
        store.change(whole),
    );
    let (off, bound) = left(&[&made, &broken_down], &[&change]);
    writeln!(
        report,
        "the store peaks at read {peak} and the meal's glucose is absorbed by read {absorbed:?}; over the pass the \
         store's change {:+e} is off what was made and broken down by {off:e} against {bound:e}",
        total(&change)
    )
    .expect("a string takes it");
    let balanced = Nitrogen::of(body).balanced(body, "a meal", whole);
    report.push_str(&balanced.report);
    let Some(absorbed) = absorbed else {
        panic!("the meal's glucose is still in the gut's lumens\n{report}")
    };
    assert!(0 < peak && peak < last, "{report}");
    assert!(held[..=peak].windows(2).all(|pair| pair[1] > pair[0]), "{report}");
    assert!(held[peak..].windows(2).all(|pair| pair[1] < pair[0]), "{report}");
    assert!(held[last] < held[absorbed], "{report}");
    assert!(off.abs() <= bound, "{report}");
    assert!(balanced.holds(), "{report}");
}
