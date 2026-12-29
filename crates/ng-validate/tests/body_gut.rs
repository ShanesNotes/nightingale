extern crate alloc;

#[allow(dead_code)]
mod body_common;

use body_common::{MILLISECOND, SECOND, count, every_column, finite, gate, lead};
use core::fmt::Write;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Curve, HistorySegment, Running, Session};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const PASS: u64 = 600;
const READS: [u64; 5] = [60, 120, 180, 300, 600];
const WATER_PER_VOLUME: f64 = 55_508.0;
const DRINK: f64 = 50.0 * WATER_PER_VOLUME;
const FOUR_HOURS: u64 = 4 * 3_600;
const STANDING: [Species; 4] = [
    Species::Water,
    Species::Sodium,
    Species::Potassium,
    Species::Chloride,
];
const FUELS: [Species; 3] = [Species::Glucose, Species::Triglyceride, Species::AminoAcids];
const UNABSORBED_WATER: f64 = 0.05;
/// Synthetic: the rate at which water leaves the central veins' blood in the liver bed's fast, and that fast's length
/// and reads.
const WATER_LOSS: f64 = 5.0 * WATER_PER_VOLUME;
const FAST: u64 = 51;
const FAST_READS: [u64; 5] = [10, 20, 30, 40, 50];
/// With the liver bed unmarked that loss emptied the bed, and a law that divides by its water refused, before the
/// blood's water had fallen this far. A fast at the body's own pace did so at about 175 (body ticket 39).
const EMPTIED_AT: f64 = 196.0 * WATER_PER_VOLUME;
/// Each amount and extent is read to its leading binary64 and summed in binary64, at most 16 reads and 16 operations
/// each off by at most `2^-53` of the sum of the terms' magnitudes; the bound is twice that.
const BOUND: f64 = 32.0 * f64::EPSILON;

fn at(seconds: u64) -> SimTime {
    SimTime::from_ns(anchor_moment().nanoseconds() + seconds * SECOND)
}

fn since(time: SimTime) -> f64 {
    (time.nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64
}

fn eaten(name: &[u8], from: u64, meal: Meal) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(name)),
        at(from),
        BoundaryInput::Meal(meal),
    )
}

fn drink() -> BoundaryEvent {
    eaten(b"a drink", 5, Meal::new(at(15)).with(finite::<Water>(DRINK)))
}

/// Every amount synthetic.
fn meal() -> BoundaryEvent {
    let meal = Meal::new(at(65))
        .with(finite::<Water>(864.0 * WATER_PER_VOLUME))
        .with(finite::<Sodium>(28_800.0))
        .with(finite::<Potassium>(1_440.0))
        .with(finite::<Chloride>(30_412.8))
        .with(finite::<Glucose>(43.2))
        .with(finite::<Triglyceride>(43.2))
        .with(finite::<AminoAcids>(43.2))
        .with(finite::<DietBase>(43.2))
        .with(finite::<Calcium>(43.2))
        .with(finite::<Phosphate>(43.2))
        .with(finite::<Magnesium>(43.2))
        .with(finite::<Iron>(8.64));
    eaten(b"a meal", 5, meal)
}

/// Each pass resumes its checkpoint on a store that keeps nothing, so a column's extents at a pass's head are its
/// extents since admission.
struct Start {
    body: CompiledBody,
    core: ng_solver::Core,
    saved: Checkpoint,
    identity: RunIdentity,
}

struct Pass {
    opened: Vec<f64>,
    reads: Vec<(f64, Vec<f64>)>,
    closed: Vec<f64>,
    gross: Vec<[f64; 2]>,
    worst: Vec<f64>,
    broke: Option<String>,
}

impl Start {
    fn on(events: Vec<BoundaryEvent>) -> Self {
        let body = whole_body().expect("compiled");
        let packet = body_packet(&body).expect("a packet");
        Self::of(body, packet, events)
    }

    fn of(body: CompiledBody, packet: ParameterPacket<SyntheticFixture>, events: Vec<BoundaryEvent>) -> Self {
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

    fn pass(&self, events: Vec<BoundaryEvent>, end: u64, reads: &[u64]) -> Pass {
        let body = &self.body;
        let lumens = Lumen::every(body);
        let mut session =
            Session::resume(&self.saved, &self.identity, body, &self.core, &KeepsNothing).expect("resumed");
        for event in events {
            let input =
                AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), event);
            session.enqueue(input).expect("enqueued");
        }
        let values = |session: &Session<'_, Running>| -> Vec<f64> {
            let view = session.record().accepted();
            body.rows().iter().map(|row| lead(view.value(row.id()))).collect()
        };
        let mut pass = Pass {
            opened: values(&session),
            reads: Vec::new(),
            closed: Vec::new(),
            gross: Vec::new(),
            worst: vec![0.0; lumens.len()],
            broke: None,
        };
        while session.record().accepted().time() < at(end) {
            let now = session.record().accepted().time();
            session = match run_until(session, SimTime::from_ns(now.nanoseconds() + 1)) {
                Ok(next) => next,
                Err(stopped) => panic!(
                    "faulted after {} s: {:?}",
                    since(stopped.record().accepted().time()),
                    stopped.fault()
                ),
            };
            let head = session.conservation().head().expect("an accepted step");
            let view = session.record().accepted();
            let now = since(view.time());
            for (lumen, worst) in lumens.iter().zip(&mut pass.worst) {
                let (residual, bound) =
                    lumen.balance(&pass.opened, &|row| lead(view.value(row)), &|column| {
                        gross(&head, column)
                    });
                let within = residual.abs() <= bound;
                if pass.broke.is_none() && !within {
                    pass.broke = Some(format!(
                        "the {:?} lumens at {now} s: residual {residual:e}, bound {bound:e}",
                        lumen.species
                    ));
                }
                if residual.abs() / bound > *worst {
                    *worst = residual.abs() / bound;
                }
            }
            while pass.reads.len() < reads.len() && now >= reads[pass.reads.len()] as f64 {
                pass.reads.push((now, values(&session)));
            }
        }
        let head = session.conservation().head().expect("an accepted step");
        pass.closed = values(&session);
        pass.gross = vec![[0.0; 2]; body.columns().len()];
        for column in every_column(body) {
            pass.gross[column.index()] = gross(&head, column);
        }
        pass
    }
}

impl Pass {
    fn closing(&self) -> impl Fn(RowId) -> f64 + '_ {
        |row| self.closed[row.index()]
    }
    fn extents(&self) -> impl Fn(ColumnId) -> [f64; 2] + '_ {
        |column| self.gross[column.index()]
    }
}

fn gross(head: &HistorySegment, column: ColumnId) -> [f64; 2] {
    let (forward, reverse) = head.exchange(column);
    let reached = |curve: Curve<'_>| lead(curve.on(head.interval()).expect("inside its segment")[1]);
    [reached(forward), reached(reverse)]
}

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Delivered,
    Emptied,
    Absorbed,
    Fecal,
}

struct Lumen {
    species: Species,
    rows: [RowId; 2],
    routes: Vec<(Route, ColumnId, [i64; 2])>,
}

impl Lumen {
    fn every(body: &CompiledBody) -> Vec<Self> {
        let columns = every_column(body);
        let row = |key: &str, species: Species| {
            (body.rows().iter())
                .find(|row| {
                    matches!(row.kind(), RowKind::Amount { site, species: held, space: Space::Lumen }
                        if site.key() == key && held == species)
                })
                .unwrap_or_else(|| panic!("no {species:?} in the {key}"))
                .id()
        };
        (Meal::SPECIES.into_iter())
            .map(|species| {
                let rows = [row("stomach", species), row("small intestine", species)];
                let mut routes = Vec::new();
                for &column in &columns {
                    let placed = &body.columns()[column.index()];
                    let on = |at: RowId| -> i64 {
                        (placed.terms().iter())
                            .filter(|(row, _)| *row == at)
                            .map(|(_, count)| count)
                            .sum()
                    };
                    let counts = rows.map(on);
                    if counts == [0, 0] {
                        continue;
                    }
                    let local = placed.origin().local;
                    let route = if (placed.receipt())
                        .is_some_and(|receipt| Meal::BOUNDARIES.contains(&receipt.boundary()))
                    {
                        Route::Delivered
                    } else if local.starts_with("transit ") {
                        Route::Emptied
                    } else if local.starts_with("absorb ") || local.starts_with("chyle ") {
                        Route::Absorbed
                    } else if local.starts_with("feces ") {
                        Route::Fecal
                    } else {
                        panic!(
                            "{:?} moves the {species:?} lumens and is no route of a meal",
                            placed.origin()
                        )
                    };
                    routes.push((route, column, counts));
                }
                Self {
                    species,
                    rows,
                    routes,
                }
            })
            .collect()
    }

    fn moved(&self, kind: Route, gross: &dyn Fn(ColumnId) -> [f64; 2]) -> f64 {
        (self.routes.iter())
            .filter(|(route, ..)| *route == kind)
            .map(|&(_, column, [stomach, intestine])| {
                let [forward, reverse] = gross(column);
                let into = match kind {
                    Route::Delivered => stomach + intestine,
                    Route::Emptied => -stomach,
                    Route::Absorbed | Route::Fecal => -(stomach + intestine),
                };
                into as f64 * (forward - reverse)
            })
            .sum()
    }

    fn balance(
        &self,
        opened: &[f64],
        closed: &dyn Fn(RowId) -> f64,
        gross: &dyn Fn(ColumnId) -> [f64; 2],
    ) -> (f64, f64) {
        let (opened, closed) = (self.rows.map(|row| opened[row.index()]), self.rows.map(closed));
        let residual = opened[0] + opened[1] + self.moved(Route::Delivered, gross)
            - self.moved(Route::Absorbed, gross)
            - self.moved(Route::Fecal, gross)
            - closed[0]
            - closed[1];
        let terms = (opened.iter().chain(&closed))
            .map(|amount| amount.abs())
            .sum::<f64>()
            + (self.routes.iter())
                .map(|&(_, column, _)| gross(column).iter().sum::<f64>())
                .sum::<f64>();
        (residual, BOUND * terms)
    }
}

fn worst_balances(lumens: &[Lumen], passes: &[(&str, &Pass)], report: &mut String) {
    for (name, pass) in passes {
        let shares: Vec<String> = (lumens.iter().zip(&pass.worst))
            .map(|(lumen, worst)| format!("{:?} {worst:.4}", lumen.species))
            .collect();
        writeln!(
            report,
            "{name}: the worst balance over its bound, {}; first miss {:?}",
            shares.join(", "),
            pass.broke
        )
        .expect("a string takes it");
    }
}

fn pool(body: &CompiledBody, key: &str, space: Space, species: Species) -> RowKind {
    let kind = (body.rows().iter()).map(|row| row.kind()).find(|kind| {
        matches!(*kind, RowKind::Amount { site, space: at, species: held }
                if site.key() == key && at == space && held == species)
    });
    kind.unwrap_or_else(|| panic!("no {species:?} in the {key}'s {space:?}"))
}

fn column(body: &CompiledBody, law: LawName, (from, to): (&str, &str), species: Species) -> ColumnId {
    let found: Vec<ColumnId> = (every_column(body).into_iter())
        .filter(|column| {
            let placed = &body.columns()[column.index()];
            let moves = |&(row, _): &(RowId, i64)| {
                matches!(body.rows()[row.index()].kind(), RowKind::Amount { species: moved, .. } if moved == species)
            };
            placed.origin() == law
                && matches!(placed.context(), Context::Edge { from: at, to: into }
                    if at.key() == from && into.key() == to)
                && placed.terms().iter().any(moves)
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{law:?} from the {from} to the {to} moving {species:?}"
    );
    found[0]
}

fn blood_water(body: &CompiledBody) -> Vec<RowId> {
    let holds = |site: SiteId, space: Space| {
        (body.rows().iter()).any(|row| {
            row.kind()
                == RowKind::Amount {
                    site,
                    species: Species::Hemoglobin,
                    space,
                }
        })
    };
    let blood: Vec<RowId> = (body.rows().iter())
        .filter(|row| match row.kind() {
            RowKind::Amount {
                site,
                species: Species::Water,
                space: space @ (Space::Plasma | Space::Lumen),
            } => holds(site, space),
            _ => false,
        })
        .map(|row| row.id())
        .collect();
    assert_eq!(blood.len(), 21, "a plasma or a vessel lumen holding hemoglobin");
    blood
}

#[test]
fn a_drink_reaches_the_blood_after_the_stomach_and_the_small_intestine() {
    let start = Start::on(WholeBody::anchored(anchor_moment()));
    let body = &start.body;
    let steady = start.pass(Vec::new(), PASS, &READS);
    let drunk = start.pass(vec![drink()], PASS, &READS);
    let water = |key: &str| pool(body, key, Space::Lumen, Species::Water);
    let blood = blood_water(body);
    let row = |kind: RowKind| {
        (body.rows().iter())
            .find(|row| row.kind() == kind)
            .expect("a row")
            .id()
    };
    let (stomach, intestine) = (row(water("stomach")), row(water("small intestine")));
    let places = |rows: &[f64]| {
        [
            rows[stomach.index()],
            rows[intestine.index()],
            blood.iter().map(|row| rows[row.index()]).sum::<f64>(),
        ]
    };
    let mut report = String::new();
    let mut excess: Vec<[f64; 3]> = Vec::new();
    for ((time, with), (_, without)) in drunk.reads.iter().zip(&steady.reads) {
        let [with, without] = [places(with), places(without)];
        let more = [with[0] - without[0], with[1] - without[1], with[2] - without[2]];
        writeln!(
            report,
            "drink less steady at {time:.3} s: stomach {:+.4}, small intestine {:+.4}, blood {:+.4}, the blood's \
             share of the drink {:.4}",
            more[0],
            more[1],
            more[2],
            more[2] / DRINK
        )
        .expect("a string takes it");
        excess.push(more);
    }
    let series = |place: usize| -> Vec<f64> { excess.iter().map(|more| more[place]).collect() };
    let (stomach, intestine, blood) = (series(0), series(1), series(2));
    let peak = |series: &[f64]| {
        (0..series.len())
            .reduce(|best, at| if series[at] > series[best] { at } else { best })
            .expect("read")
    };
    assert_eq!(excess.len(), READS.len(), "{report}");
    assert!(stomach[0] > intestine[0] && intestine[0] > blood[0], "{report}");
    assert!(blood[0] < 0.1 * DRINK, "{report}");
    assert!(stomach.windows(2).all(|pair| pair[1] < pair[0]), "{report}");
    assert!(peak(&intestine) > peak(&stomach), "{report}");
    assert!(
        // Open cell membranes draw a small osmotic share of the free-water drink into cells.
        blood.windows(2).all(|pair| pair[1] > pair[0]) && blood[READS.len() - 1] > 0.85 * DRINK,
        "{report}"
    );
}

#[test]
fn a_meal_leaves_the_lumens_only_by_absorption_chyle_and_the_fecal_exit() {
    let start = Start::on(WholeBody::anchored(anchor_moment()));
    let body = &start.body;
    let lumens = Lumen::every(body);
    let steady = start.pass(Vec::new(), PASS, &[]);
    let fed = start.pass(vec![meal()], PASS, &[]);
    let mut report = String::new();
    worst_balances(&lumens, &[("steady", &steady), ("meal", &fed)], &mut report);
    let undelivered: Vec<(Species, f64, f64)> = (lumens.iter())
        .filter(|lumen| !STANDING.contains(&lumen.species))
        .map(|lumen| {
            let admitted = lumen
                .rows
                .iter()
                .map(|row| steady.opened[row.index()])
                .sum::<f64>();
            (
                lumen.species,
                lumen.moved(Route::Absorbed, &steady.extents()),
                admitted,
            )
        })
        .collect();
    writeln!(report, "steady, absorbed against admitted: {undelivered:?}").expect("a string takes it");
    let fuel_fecal: Vec<f64> = (lumens.iter())
        .filter(|lumen| FUELS.contains(&lumen.species))
        .map(|lumen| lumen.moved(Route::Fecal, &fed.extents()))
        .collect();
    let fat = (lumens.iter())
        .find(|lumen| lumen.species == Species::Triglyceride)
        .expect("fat");
    let chyle = fat.moved(Route::Absorbed, &fed.extents());
    let lymph = LawName {
        owner: Fluids::CARD,
        local: "lymph",
    };
    let (mut gut_lymph, mut every_lymph, mut lymph_terms) = (0.0, 0.0, 0.0);
    for column in every_column(body) {
        let placed = &body.columns()[column.index()];
        if placed.origin() != lymph {
            continue;
        }
        let from = (placed.terms().iter()).find_map(|&(row, sign)| match body.rows()[row.index()].kind() {
            RowKind::Amount {
                site,
                species: Species::Triglyceride,
                ..
            } if sign < 0 => Some((site.key(), -sign as f64)),
            _ => None,
        });
        let Some((from, sign)) = from else {
            continue;
        };
        let [forward, reverse] = fed.gross[column.index()];
        every_lymph += sign * (forward - reverse);
        lymph_terms += forward + reverse;
        if from == "gut bed" {
            gut_lymph += sign * (forward - reverse);
        }
    }
    writeln!(
        report,
        "meal: fuels' fecal extents {fuel_fecal:?}; chyle {chyle}; lymph triglyceride from the gut bed {gut_lymph}, \
         from every bed {every_lymph}, bound {}",
        BOUND * lymph_terms
    )
    .expect("a string takes it");
    let (gut, portal, liver) = (
        pool(body, "gut bed", Space::Plasma, Species::Glucose),
        pool(body, "portal vein", Space::Lumen, Species::Glucose),
        pool(body, "liver bed", Space::Plasma, Species::Glucose),
    );
    let glucose = |law, edge| column(body, law, edge, Species::Glucose);
    let (circulation, sinusoids) = (
        LawName {
            owner: Cardiovascular::CARD,
            local: "circulation",
        },
        LawName {
            owner: Hepatic::CARD,
            local: "sinusoids",
        },
    );
    let absorbed = glucose(
        LawName {
            owner: Gastrointestinal::CARD,
            local: "absorb glucose",
        },
        ("small intestine", "gut bed"),
    );
    let gut_in = glucose(circulation, ("systemic arteries", "gut bed"));
    let gut_out = glucose(circulation, ("gut bed", "portal vein"));
    let portal_out = glucose(sinusoids, ("portal vein", "liver bed"));
    let liver_in = glucose(sinusoids, ("systemic arteries", "liver bed"));
    let across_the_wall = |local: &'static str| {
        let law = LawName {
            owner: Fluids::CARD,
            local,
        };
        let found: Vec<ColumnId> = (every_column(body).into_iter())
            .filter(|column| body.columns()[column.index()].origin() == law)
            .filter(|column| {
                count(body, *column, |site, species, space| {
                    RowKind::Amount { site, species, space } == gut
                }) != 0.0
            })
            .collect();
        assert_eq!(found.len(), 1, "{law:?} at the gut bed's plasma glucose");
        found[0]
    };
    let (exchanged, filtered) = (across_the_wall("exchange glucose"), across_the_wall("starling"));
    let into = |column: ColumnId, kind: RowKind| {
        let on = count(body, column, |site, species, space| {
            RowKind::Amount { site, species, space } == kind
        });
        on * ((fed.gross[column.index()][0] - fed.gross[column.index()][1])
            - (steady.gross[column.index()][0] - steady.gross[column.index()][1]))
    };
    let closes = |kind: RowKind, columns: &[ColumnId]| {
        let row = (body.rows().iter())
            .find(|row| row.kind() == kind)
            .expect("a row")
            .id();
        let bound = |pass: &Pass| {
            let terms = (pass.opened[row.index()].abs() + pass.closed[row.index()].abs())
                + (columns.iter())
                    .map(|column| pass.gross[column.index()].iter().sum::<f64>())
                    .sum::<f64>();
            BOUND * terms
        };
        let change = (fed.closed[row.index()] - fed.opened[row.index()])
            - (steady.closed[row.index()] - steady.opened[row.index()]);
        let moved = columns.iter().map(|column| into(*column, kind)).sum::<f64>();
        (change - moved, bound(&fed) + bound(&steady))
    };
    let (gut_residual, gut_bound) = closes(gut, &[absorbed, gut_in, gut_out, exchanged, filtered]);
    let (portal_residual, portal_bound) = closes(portal, &[gut_out, portal_out]);
    let portal_row = (body.rows().iter())
        .find(|row| row.kind() == portal)
        .expect("a row")
        .id()
        .index();
    let portal_stored = (fed.closed[portal_row] - fed.opened[portal_row])
        - (steady.closed[portal_row] - steady.opened[portal_row]);
    let (from_portal, from_arteries) = (into(portal_out, liver), into(liver_in, liver));
    let taken = into(gut_in, gut);
    writeln!(
        report,
        "arrow 104, meal less steady at {PASS} s: absorbed {:+.9}, arteries into the gut bed {taken:+.9}, gut bed into \
         the portal vein {:+.9}, portal vein stored {portal_stored:+.9}, portal vein into the liver bed \
         {from_portal:+.9}, arteries into the liver bed {from_arteries:+.9}; the gut bed's plasma closes to \
         {gut_residual:e} of {gut_bound:e}, the portal vein to {portal_residual:e} of {portal_bound:e}; the portal's \
         excess (delivered plus stored) less the gut bed's from the arteries {:+.9}",
        into(absorbed, gut),
        -into(gut_out, gut),
        from_portal + portal_stored - taken
    )
    .expect("a string takes it");
    assert!(steady.broke.is_none() && fed.broke.is_none(), "{report}");
    assert!(fuel_fecal.iter().all(|extent| *extent == 0.0), "{report}");
    assert!(
        undelivered
            .iter()
            .all(|(_, absorbed, admitted)| absorbed <= admitted),
        "{report}"
    );
    assert!(chyle > 0.0, "{report}");
    assert!((gut_lymph - every_lymph).abs() <= BOUND * lymph_terms, "{report}");
    assert!(
        gut_residual.abs() <= gut_bound && portal_residual.abs() <= portal_bound,
        "{report}"
    );
    assert!(from_portal > from_arteries, "{report}");
    assert!(from_portal + portal_stored - taken > 0.0, "{report}");
}

#[test]
#[ignore = "a four-hour pass of the whole body: a job's evidence, not the merge proof's"]
fn a_meal_empties_and_is_absorbed_over_four_hours() {
    let anchor = anchor_moment();
    let start = Start::on(vec![
        body_awake(anchor),
        body_room(anchor),
        body_clock(anchor),
        body_standing_intake(anchor, 0),
    ]);
    let lumens = Lumen::every(&start.body);
    let reads: Vec<u64> = core::iter::once(65)
        .chain((1..=FOUR_HOURS / PASS).map(|read| read * PASS))
        .collect();
    let fed = start.pass(vec![meal()], FOUR_HOURS, &reads);
    let water = (lumens.iter())
        .find(|lumen| lumen.species == Species::Water)
        .expect("water");
    let stomach = water.rows[0].index();
    let delivered = fed.reads[0].1[stomach];
    let below = (fed.reads.iter()).find(|(_, rows)| rows[stomach] < 0.01 * delivered);
    let (emptied, fecal) = (
        water.moved(Route::Emptied, &fed.extents()),
        water.moved(Route::Fecal, &fed.extents()),
    );
    let (_, bound) = water.balance(&fed.opened, &fed.closing(), &fed.extents());
    let mut report = String::new();
    worst_balances(&lumens, &[("meal-fast", &fed)], &mut report);
    writeln!(
        report,
        "meal-fast: stomach water {delivered} at {:.3} s, {} at {FOUR_HOURS} s, first under 0.01 of it at {:?} h; \
         the stomach emptied {emptied} water and the fecal exit took {fecal}, {UNABSORBED_WATER} of it {}, off by \
         {:e} against {bound:e}",
        fed.reads[0].0,
        fed.closed[stomach],
        below.map(|(time, _)| time / 3_600.0),
        UNABSORBED_WATER * emptied,
        fecal - UNABSORBED_WATER * emptied
    )
    .expect("a string takes it");
    assert!(fed.broke.is_none(), "{report}");
    assert!(fed.closed[stomach] < 0.01 * delivered, "{report}");
    assert!((fecal - UNABSORBED_WATER * emptied).abs() <= bound, "{report}");
}

/// Body ticket 39's run, on a synthetic loss in place of hours of fasting: the loss opens as the standing intake ends,
/// a second in.
#[test]
fn a_fast_past_the_blood_water_loss_that_emptied_the_liver_bed_leaves_water_in_it() {
    let anchor = anchor_moment();
    let body = whole_body_losing_water().expect("compiled");
    let mut packet = body_packet(&body).expect("a packet");
    let stated = packet.synthetic(
        ParameterKey::new("bd.water-loss"),
        Binding::Body,
        finite::<Rate<Water>>(WATER_LOSS),
        "synthetic: a test's water loss",
    );
    stated.expect("once");
    let events = vec![
        body_awake(anchor),
        body_room(anchor),
        body_clock(anchor),
        body_standing_intake(anchor, 0),
        gate(0, Gate::Shut),
    ];
    let start = Start::of(body, packet, events);
    let body = &start.body;
    let fast = start.pass(vec![gate(SECOND, Gate::Open)], FAST, &FAST_READS);
    let blood = blood_water(body);
    let liver = pool(body, "liver bed", Space::Plasma, Species::Water);
    let liver = (body.rows().iter())
        .find(|row| row.kind() == liver)
        .expect("a row")
        .id()
        .index();
    let lost = |rows: &[f64]| -> f64 {
        (blood.iter())
            .map(|row| fast.opened[row.index()] - rows[row.index()])
            .sum()
    };
    let seen: Vec<(f64, &Vec<f64>)> = (fast.reads.iter())
        .map(|(time, rows)| (*time, rows))
        .chain([(FAST as f64, &fast.closed)])
        .collect();
    let mut report = String::new();
    for (time, rows) in &seen {
        writeln!(
            report,
            "at {time:.3} s the blood's water has fallen by {:.3} and the liver bed's plasma holds {:.3}",
            lost(rows),
            rows[liver]
        )
        .expect("a string takes it");
    }
    assert_eq!(seen.len(), FAST_READS.len() + 1, "{report}");
    assert!(lost(&fast.closed) > EMPTIED_AT, "{report}");
    assert!(seen.iter().all(|(_, rows)| rows[liver] > 0.0), "{report}");
}
