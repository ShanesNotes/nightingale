use core::fmt::Write;
use expect_test::expect;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Curve, Running, Session};
use ng_validate::*;

const MILLISECOND: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const LONGEST_STEP: u64 = 10 * MILLISECOND;
const COOL_STEP: u64 = SECOND;
/// The shortest pass that shows the order: the shortest whole multiple of 10 s at which the shiver command leaves its
/// tail within a whole breath.
const COOL_ENDS: u64 = 100 * SECOND;
/// The warm room's bound on the skin arteriole's resistance against its closed form.
const FORM: f64 = 1e-6;
/// The muscle bed's oxygen bracket's slack in ticket 12's first box, a share of the form's two ends.
const BRACKET: f64 = 1e-5;
/// The gate's bound on the burns' respiratory quotient over a step (`gases.rs`): the glucose share that fixes their
/// quotient fixes their heat per oxygen.
const QUOTIENT: f64 = 1e-12;
/// The schema's partial volume (`body_schema`).
const PARTIAL_VOLUME: f64 = 1.0 / 55_508.0;

const DISCHARGED: &str = "ticket 12's third box: \"A pass discharges the vessels' part only once the skin \
                          arteriole's resistance reads the thermostat's command\"";
const NARROWS: &str =
    "ticket 12's third box: \"A cooler room narrows skin vessels and then starts shivering.\"";
const ORDER: &str = "ticket 12's seventh ruling: \"The cool pass shows the order of the commands and shivering's \
                     heat on the whole body.\"";
const SHIVER_OXYGEN: &str = "burn's doc comment: \"Given arrow 87, the muscle beds' demand also carries shivering's \
                             oxygen, `D_shiv` times the shiver drive `s`\", \"so there `D = D_bed + per W_breath + \
                             D_shiv s`\"";
const DRIVE: &str = "shiver_drive's doc comment: \"Arrow 87's shiver drive from the shiver command `u`, `(m(u) - \
                     m(0)) / (c - m(0))`\", \"`m(u) = c - smooth_max(c - u, 0, w)`\"";
const SHIVER_HEAT: &str = "burn's doc comment: \"The glucose burn takes a share `g` of the bed's oxygen rate and the \
                           fatty acid burn the rest\", \"Shivering's heat is the energy of the bed's own burns\"";

fn finite<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn lead(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let origin = || finite(0.0);
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(origin(), origin(), origin()))
        .id()
}

fn larger(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn smaller(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

/// Ticket 12's cool room, synthetic, otherwise the body's room (`body_room`).
fn cool_room(at: u64) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(b"the cool room"));
    let room = Room {
        air: finite(283.15),
        radiant: finite(283.15),
        humidity: finite(0.5),
        air_speed: finite(15.0),
        pressure: finite(760.0),
        oxygen: finite(0.21),
        carbon_dioxide: finite(0.0004),
        clothing: finite(0.0),
    };
    let at = SimTime::from_ns(anchor_moment().nanoseconds() + at);
    BoundaryEvent::new(id, at, BoundaryInput::Room(room))
}

struct Admitted {
    body: CompiledBody,
    core: ng_solver::Core,
    saved: Checkpoint,
    identity: RunIdentity,
    provenance: InitializationProvenance,
}

impl Admitted {
    fn new() -> Self {
        let body = whole_body().expect("compiled");
        let core = ng_solver::Core::new(LONGEST_STEP);
        let (saved, identity, provenance) = {
            let links = MemoryStore::default();
            let (packet, lens) = (
                body_packet(&body).expect("a packet"),
                body_lens(&body).expect("a lens"),
            );
            let events = WholeBody::anchored(anchor_moment());
            let port = BoundaryPort::new(events).expect("awake");
            let (system, workspace) = solve_fixture(&body, packet, port, &lens, anchor_moment())
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let history = MethodHistory::new(core.resolution().policy(), anchor_moment(), Vec::new());
            let initial = system
                .admit(workspace, history)
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let provenance = initial.provenance().clone();
            let identity = RunIdentity::new(
                body.model_hash(),
                initial.packet_hash(),
                arena_seed(),
                core.resolution(),
            );
            let session = Session::admit(&body, &core, initial, identity.clone(), &links).expect("admitted");
            (session.checkpoint().expect("a checkpoint"), identity, provenance)
        };
        Self {
            body,
            core,
            saved,
            identity,
            provenance,
        }
    }
    fn session_in<'a>(&'a self, links: &'a MemoryStore) -> Session<'a, Running> {
        Session::resume(&self.saved, &self.identity, &self.body, &self.core, links).expect("resumed")
    }
    fn row(&self, kind: RowKind) -> RowId {
        (self.body.rows().iter())
            .find(|row| row.kind() == kind)
            .unwrap_or_else(|| panic!("no row {kind:?}"))
            .id()
    }
    fn named(&self, owner: &str, local: &str) -> RowId {
        (self.body.rows().iter())
            .find(|row| match row.kind() {
                RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                    slot.law.owner == owner && slot.law.local == local
                }
                _ => false,
            })
            .unwrap_or_else(|| panic!("no row {local}"))
            .id()
    }
    fn parameter(&self, name: &'static str) -> f64 {
        (self.provenance.values().iter())
            .find_map(|record| match record.name {
                ValueName::Parameter { key, .. } if key == ParameterKey::new(name) => {
                    Some(lead(record.value))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no parameter {name}"))
    }
    fn bound(&self, name: &'static str, bindings: &[Binding]) -> f64 {
        let at = |binding: &Binding| {
            (self.provenance.values().iter()).find_map(|record| match record.name {
                ValueName::Parameter { key, binding: there }
                    if key == ParameterKey::new(name) && there == *binding =>
                {
                    Some(lead(record.value))
                }
                _ => None,
            })
        };
        (bindings.iter())
            .find_map(at)
            .unwrap_or_else(|| panic!("no {name} at its bindings"))
    }
}

fn field(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName { owner, local },
        at,
    })
}

struct Readers {
    phase: RowId,
    flow: RowId,
    pressures: [RowId; 2],
    skin: RowId,
    commands: [RowId; 2],
    drive: RowId,
    effects: [RowId; 2],
    viscosity: RowId,
    debt: RowId,
    work: RowId,
    pump: RowId,
    cells: [RowId; 2],
    burns: Vec<(ColumnId, f64, f64, f64)>,
    per_oxygen: f64,
    feeder: [f64; 9],
    muscle: [f64; 6],
    cap: [f64; 2],
}

#[derive(Clone, Copy)]
struct Moment {
    at: u64,
    from: u64,
    phase: f64,
    flow: f64,
    head: f64,
    skin: f64,
    commands: [f64; 2],
    drive: f64,
    effects: [f64; 2],
    viscosity: f64,
    debt: f64,
    form: f64,
    taken: f64,
    made: f64,
}

impl Readers {
    fn of(admitted: &Admitted) -> Self {
        let body = &admitted.body;
        let (arteries, bed, muscle) = (
            site::<VesselSegment>("systemic arteries"),
            site::<CapillaryBed>("skin bed"),
            site::<CapillaryBed>("muscle bed"),
        );
        let feeder = [
            Binding::Edge {
                from: arteries,
                to: bed,
            },
            Binding::Network(Network::Vascular),
        ];
        let at_bed = [Binding::Site(bed), Binding::Network(Network::Vascular)];
        let pressure = |site| admitted.row(field("CV", "blood pressure", Context::Site(site)));
        let effect = |local| {
            let junction = Context::Site(site::<Junction>("skin junction"));
            admitted.row(field(Receptor::CARD, local, junction))
        };
        let cells = |species| {
            admitted.row(RowKind::Amount {
                site: muscle,
                species,
                space: Space::Cells,
            })
        };
        let mut columns: Vec<ColumnId> = (body.instances().iter())
            .filter_map(|instance| match instance.target() {
                Target::Column(column) => Some(column),
                Target::Row(_) => None,
            })
            .collect();
        columns.sort();
        columns.dedup();
        let glucose = admitted.bound(
            "mt.glucose-share",
            &[Binding::Site(muscle), Binding::Class(Class::CapillaryBed)],
        );
        let burns = (columns.into_iter())
            .filter(|column| {
                let column = &body.columns()[column.index()];
                let origin = column.origin();
                origin.owner == "MT"
                    && ["glucose burn", "fatty acid burn"].contains(&origin.local)
                    && column.context() == Context::Site(muscle)
            })
            .map(|id| {
                let count = |species, space| {
                    (body.columns()[id.index()].terms().iter())
                        .filter(|(row, _)| {
                            body.rows()[row.index()].kind()
                                == RowKind::Amount {
                                    site: muscle,
                                    species,
                                    space,
                                }
                        })
                        .map(|&(_, count)| count as f64)
                        .sum::<f64>()
                };
                let share = match body.columns()[id.index()].origin().local {
                    "glucose burn" => glucose,
                    _ => 1.0 - glucose,
                };
                (
                    id,
                    count(Species::Oxygen, Space::Cells),
                    count(Species::Energy, Space::Thermal),
                    share,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(burns.len(), 2, "the muscle bed's glucose and fatty acid burns");
        let per_oxygen: f64 = (burns.iter())
            .map(|&(_, oxygen, energy, share)| share * energy / -oxygen)
            .sum();
        let at_muscle = [Binding::Site(muscle)];
        Self {
            phase: admitted.named("NS", "breath phase"),
            flow: admitted.row(field(
                "CV",
                "circulation",
                Context::Edge {
                    from: arteries,
                    to: bed,
                },
            )),
            pressures: [pressure(arteries), pressure(bed)],
            skin: admitted.row(field(
                "MT",
                "tissue_temperature",
                Context::Site(site::<TissueSite>("skin heat site")),
            )),
            commands: ["constrictor command", "shiver command"].map(|name| admitted.named("NS", name)),
            drive: admitted.named("NS", "shiver_drive"),
            effects: ["effect acetylcholine", "effect norepinephrine"].map(effect),
            viscosity: admitted.row(field("HC", "viscosity", Context::Body)),
            debt: admitted.row(field("MT", "oxygen_debt_per_bed", Context::Site(bed))),
            work: admitted.named("RS", "work_of_breathing"),
            pump: admitted.row(field(
                "FL",
                "paid pump work",
                Context::Site(site::<CapillaryBed>("muscle bed")),
            )),
            cells: [Species::Oxygen, Species::Water].map(cells),
            burns,
            per_oxygen,
            feeder: [
                admitted.bound("cv.resistance", &feeder),
                admitted.bound("cv.tone-gain", &feeder),
                admitted.parameter("cv.reference-viscosity"),
                admitted.bound("cv.debt-share", &at_bed),
                admitted.bound("cv.debt-half", &at_bed),
                admitted.bound("cv.skin-dilator-gain", &at_bed),
                admitted.parameter("cv.ln-two"),
                admitted.bound("cv.skin-width", &at_bed),
                admitted.parameter("ns.skin-reference"),
            ],
            muscle: [
                admitted.bound("mt.oxygen-demand", &at_muscle),
                admitted.bound("mt.shiver-demand", &at_muscle),
                admitted.bound("mt.oxygen-reach", &at_muscle),
                admitted.parameter("mt.oxygen-per-energy"),
                admitted.parameter("mt.tissue-oxygen-solubility"),
                admitted.parameter("mt.oxygen-rate-width-share"),
            ],
            cap: ["ns.shiver-cap", "ns.shiver-cap-width"].map(|name| admitted.parameter(name)),
        }
    }

    /// `form` is the muscle bed's oxygen rate as `burn.rs` writes it.
    fn see(&self, session: &Session<'_, Running>) -> Moment {
        let view = session.record().accepted();
        let at = |row: RowId| lead(view.value(row));
        let [arterial, bed] = self.pressures.map(at);
        let [oxygen, water] = self.cells.map(at);
        let [basal, shivering, reach, per, solubility, share] = self.muscle;
        let drive = at(self.drive);
        let demand = basal + per * (at(self.work) + at(self.pump)) + shivering * drive;
        let pressure = oxygen / (water * PARTIAL_VOLUME * solubility);
        let width = share * demand;
        let anchor = anchor_moment().nanoseconds();
        let now = view.time().nanoseconds() - anchor;
        let (mut from, mut taken, mut made) = (now, 0.0, 0.0);
        if let Some(head) = session.conservation().head() {
            let interval = head.interval();
            from = interval.start().nanoseconds() - anchor;
            for &(column, oxygen, energy, _) in &self.burns {
                let (forward, reverse) = head.exchange(column);
                let ends = |curve: Curve<'_>| curve.on(interval).expect("a segment holds its own interval");
                let (forward, reverse) = (ends(forward), ends(reverse));
                let extent = lead(forward[1].minus(forward[0]).minus(reverse[1].minus(reverse[0])));
                taken -= oxygen * extent;
                made += energy * extent;
            }
        }
        Moment {
            at: now,
            from,
            phase: at(self.phase),
            flow: at(self.flow),
            head: arterial - bed,
            skin: at(self.skin),
            commands: self.commands.map(at),
            drive,
            effects: self.effects.map(at),
            viscosity: at(self.viscosity),
            debt: at(self.debt),
            form: smooth_max(demand, 0.0, width) - smooth_max(demand - reach * pressure, 0.0, width),
            taken,
            made,
        }
    }

    fn terms(&self, moment: &Moment) -> [f64; 6] {
        let [
            resistance,
            tone,
            reference_viscosity,
            share,
            half,
            dilator,
            ln_two,
            width,
            reference,
        ] = self.feeder;
        let owed = moment.debt;
        [
            resistance,
            1.0 + tone * moment.effects[1],
            moment.viscosity / reference_viscosity,
            (half + (owed - share * owed)) / (owed + half),
            1.0 + dilator * moment.effects[0],
            exp(ln_two * (moment.skin - reference) / width),
        ]
    }
    fn form(&self, moment: &Moment) -> f64 {
        let [base, constrictor, viscous, kept, dilator, warmth] = self.terms(moment);
        base * constrictor * viscous * kept / (dilator * warmth)
    }
    fn drive_form(&self, command: f64) -> f64 {
        let [cap, width] = self.cap;
        let capped = |command: f64| cap - smooth_max(cap - command, 0.0, width);
        (capped(command) - capped(0.0)) / (cap - capped(0.0))
    }
}

fn pass(readers: &Readers, mut session: Session<'_, Running>) -> Vec<Moment> {
    let anchor = anchor_moment().nanoseconds();
    let mut moments = vec![readers.see(&session)];
    while moments[moments.len() - 1].at < COOL_ENDS {
        let now = moments[moments.len() - 1].at;
        session = match run_until(session, SimTime::from_ns(anchor + now + 1)) {
            Ok(reached) => reached,
            Err(stopped) => panic!("{:?}", stopped.fault()),
        };
        let moment = readers.see(&session);
        assert_eq!(
            moment.from, now,
            "the ledger's head is the step that ended at {} ns",
            moment.at
        );
        moments.push(moment);
    }
    moments
}

fn edges(moments: &[Moment]) -> Vec<usize> {
    (1..moments.len())
        .filter(|&at| moments[at].phase < moments[at - 1].phase)
        .collect()
}

struct Breath {
    edges: [usize; 2],
    window: [u64; 2],
    resistance: f64,
    flow: f64,
    commands: [f64; 2],
    drive: f64,
    made: f64,
    terms: [f64; 6],
}

fn whole_breaths(readers: &Readers, moments: &[Moment]) -> Vec<Breath> {
    let edges: Vec<usize> = (edges(moments).into_iter())
        .filter(|&at| COOL_STEP <= moments[at].at && moments[at].at <= COOL_ENDS)
        .collect();
    (edges.windows(2))
        .map(|pair| {
            let span = &moments[pair[0]..=pair[1]];
            let length = (span[span.len() - 1].at - span[0].at) as f64;
            let mean = |of: &dyn Fn(&Moment) -> f64| {
                let area: f64 = (span.windows(2))
                    .map(|two| 0.5 * (of(&two[0]) + of(&two[1])) * (two[1].at - two[0].at) as f64)
                    .sum();
                area / length
            };
            Breath {
                edges: [pair[0], pair[1]],
                window: [span[0].at, span[span.len() - 1].at],
                resistance: mean(&|moment| moment.head / moment.flow),
                flow: mean(&|moment| moment.flow),
                commands: [0, 1].map(|at| mean(&|moment| moment.commands[at])),
                drive: mean(&|moment| moment.drive),
                made: span[1..].iter().map(|moment| moment.made).sum::<f64>() * SECOND as f64 / length,
                terms: [0, 1, 2, 3, 4, 5].map(|at| mean(&|moment| readers.terms(moment)[at])),
            }
        })
        .collect()
}

struct Band {
    low: f64,
    high: f64,
    spread: f64,
    mean: f64,
}

impl Band {
    fn of(breaths: &[Breath], of: fn(&Breath) -> f64) -> Self {
        let spread = (breaths.windows(2))
            .map(|two| (of(&two[1]) - of(&two[0])).abs())
            .fold(0.0, larger);
        Self {
            low: breaths.iter().map(of).fold(f64::INFINITY, smaller) - spread,
            high: breaths.iter().map(of).fold(f64::NEG_INFINITY, larger) + spread,
            spread,
            mean: breaths.iter().map(of).sum::<f64>() / breaths.len() as f64,
        }
    }
}

fn worst_form(moments: &[Moment], held_and_form: &dyn Fn(&Moment) -> [f64; 2]) -> (usize, u64, f64) {
    let edges = edges(moments);
    let (at, off) = (edges.iter())
        .map(|&at| {
            let moment = &moments[at];
            let [held, form] = held_and_form(moment);
            (moment.at, (held - form).abs() / form)
        })
        .fold(
            (0, 0.0),
            |worst, next| if next.1 > worst.1 { next } else { worst },
        );
    (edges.len(), at, off)
}

fn seconds(ns: u64) -> f64 {
    ns as f64 / SECOND as f64
}

fn at_breath(at: Option<usize>) -> String {
    at.map_or("never by the pass's end".to_string(), |at| {
        format!("breath {}", at + 1)
    })
}

/// Ticket 12's third box on the whole body in a cool room: the skin's vessels narrow, then shivering starts, and its
/// heat is made in the muscle bed's own burns. Each criterion was stated before the plan's cool runs, or is a law's
/// form. After those runs a cool breath is compared with the base pass's whole band, widened by its breath-to-breath
/// spread, in place of the plan's breaths paired by ordinal, since the breath edges fall at different times in the two
/// passes. The heat made above the band alone passes a body whose drive stays near rest, since the base pass drifts up
/// to the band's top, so the chain from the shiver command to the heat is held by the laws' forms. Multiples chosen
/// after the first cool runs are recorded and not asserted. The cool pass is not certified here: the body's policy is
/// sized on the reference run.
#[test]
fn in_a_cool_room_the_skins_vessels_narrow_then_shivering_starts_and_the_muscle_beds_burns_make_its_heat() {
    let admitted = Admitted::new();
    let readers = Readers::of(&admitted);
    let base = {
        let links = MemoryStore::default();
        pass(&readers, admitted.session_in(&links))
    };
    let cool = {
        let links = MemoryStore::default();
        let mut session = admitted.session_in(&links);
        let named = Digest::of_canonical(&COOL_STEP.to_be_bytes());
        let input = AuthorizedInput::from_command_receipt(named, cool_room(COOL_STEP));
        session.enqueue(input).expect("enqueued");
        pass(&readers, session)
    };
    let (before, after) = (whole_breaths(&readers, &base), whole_breaths(&readers, &cool));
    assert!(
        !before.is_empty() && !after.is_empty(),
        "no whole breath after the step"
    );
    let [resistance, flow, made] = [
        Band::of(&before, |breath| breath.resistance),
        Band::of(&before, |breath| breath.flow),
        Band::of(&before, |breath| breath.made),
    ];
    let tail = 0.5 * admitted.parameter("ns.command-width");
    let leaves = |command: usize| (after.iter()).position(|breath| breath.commands[command] > tail);
    let (constrictor, shiver) = (leaves(0), leaves(1));
    let narrow = (0..after.len()).find(|&from| {
        (after[from..].iter()).all(|breath| breath.resistance > resistance.high && breath.flow < flow.low)
    });
    let held_resistance = |moment: &Moment| [moment.head / moment.flow, readers.form(moment)];
    let held_drive = |moment: &Moment| [moment.drive, readers.drive_form(moment.commands[1])];
    let forms = [&base, &cool].map(|moments| worst_form(moments, &held_resistance));
    let drives = [&base, &cool].map(|moments| worst_form(moments, &held_drive));
    let steps: Vec<(u64, f64, f64)> = shiver.map_or(Vec::new(), |at| {
        (after[at].edges[0] + 1..cool.len())
            .map(|step| {
                let (start, end) = (&cool[step - 1], &cool[step]);
                let rate = end.taken * SECOND as f64 / (end.at - start.at) as f64;
                let (low, high) = (smaller(start.form, end.form), larger(start.form, end.form));
                let slack = BRACKET * (start.form.abs() + end.form.abs());
                let heat = readers.per_oxygen * end.taken;
                (
                    end.at,
                    larger(rate - high, low - rate) / slack,
                    (end.made - heat).abs() / heat,
                )
            })
            .collect()
    });
    let mut report = String::new();
    writeln!(
        report,
        "the cool room from {:.3} s: air and radiant 283.15 K, air speed 15, no clothing, the rest as the body's room",
        seconds(COOL_STEP)
    )
    .expect("a string takes it");
    writeln!(
        report,
        "the base pass: {} whole breaths from {:.3} s to {:.3} s; the cool pass: {} from {:.3} s to {:.3} s",
        before.len(),
        seconds(before[0].window[0]),
        seconds(before[before.len() - 1].window[1]),
        after.len(),
        seconds(after[0].window[0]),
        seconds(after[after.len() - 1].window[1])
    )
    .expect("a string takes it");
    for (name, band) in [("resistance", &resistance), ("flow", &flow), ("heat made", &made)] {
        writeln!(
            report,
            "the base pass's {name}: mean {:.6e}, band {:.6e} to {:.6e} widened by its spread {:.3e}",
            band.mean, band.low, band.high, band.spread
        )
        .expect("a string takes it");
    }
    for (index, breath) in after.iter().enumerate() {
        writeln!(
            report,
            "breath {}: {:.3} s to {:.3} s; resistance x{:.6}, flow x{:.6}, heat made x{:.6} of the base pass's \
             mean; constrictor {:.6e}, shiver {:.6e}, drive {:.6e}",
            index + 1,
            seconds(breath.window[0]),
            seconds(breath.window[1]),
            breath.resistance / resistance.mean,
            breath.flow / flow.mean,
            breath.made / made.mean,
            breath.commands[0],
            breath.commands[1],
            breath.drive
        )
        .expect("a string takes it");
    }
    for ((count, at, off), name) in forms.iter().zip(["base", "cool"]) {
        writeln!(
            report,
            "the {name} pass's resistance against its closed form at {count} breath edges: worst {off:.3e} of the \
             form, at {:.3} s",
            seconds(*at)
        )
        .expect("a string takes it");
    }
    for ((count, at, off), name) in drives.iter().zip(["base", "cool"]) {
        writeln!(
            report,
            "the {name} pass's shiver drive against its closed form of the shiver command at {count} breath edges: \
             worst {off:.3e} of the form, at {:.3} s",
            seconds(*at)
        )
        .expect("a string takes it");
    }
    writeln!(
        report,
        "the vessels narrow from {}; the constrictor command leaves its tail at {} and the shiver command at {}, \
         past {tail:.3}",
        at_breath(narrow),
        at_breath(constrictor),
        at_breath(shiver)
    )
    .expect("a string takes it");
    let worst = steps.iter().map(|step| step.1).fold(f64::NEG_INFINITY, larger);
    writeln!(
        report,
        "from the shiver command's breath, the burns' oxygen against its form over {} steps: worst {worst:.3} of the \
         slack",
        steps.len()
    )
    .expect("a string takes it");
    let worst = steps.iter().map(|step| step.2).fold(0.0, larger);
    writeln!(
        report,
        "over the same steps, the burns' heat against their oxygen times the glucose share's heat per oxygen, {:.6e}: \
         worst {worst:.3e} of the form",
        readers.per_oxygen
    )
    .expect("a string takes it");
    let first = |passes: &dyn Fn(&Breath) -> bool| at_breath(after.iter().position(passes));
    writeln!(
        report,
        "recorded: of the base pass's mean, the resistance first passes x1.10 at {}, the flow x0.90 at {}, the heat \
         made x1.01 at {}",
        first(&|breath| breath.resistance / resistance.mean > 1.10),
        first(&|breath| breath.flow / flow.mean < 0.90),
        first(&|breath| breath.made / made.mean > 1.01)
    )
    .expect("a string takes it");
    if let Some(at) = narrow {
        let mean =
            |term: usize| before.iter().map(|breath| breath.terms[term]).sum::<f64>() / before.len() as f64;
        let ratios: Vec<String> = (0..6)
            .map(|term| format!("{:.6}", after[at].terms[term] / mean(term)))
            .collect();
        writeln!(
            report,
            "recorded: the vessels narrow at {}, before the constrictor command leaves its tail at {}; there the \
             form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) over the base \
             pass's mean {}",
            at_breath(narrow),
            at_breath(constrictor),
            ratios.join(", ")
        )
        .expect("a string takes it");
    }
    for ((_, at, off), name) in forms.iter().zip(["base", "cool"]) {
        assert!(
            *off <= FORM,
            "{DISCHARGED}: the {name} pass's resistance at the breath edge at {at} ns is {off:e} off its closed \
             form\n{report}"
        );
    }
    for ((_, at, off), name) in drives.iter().zip(["base", "cool"]) {
        assert!(
            *off <= FORM,
            "{DRIVE}: the {name} pass's shiver drive at the breath edge at {at} ns is {off:e} off its closed form of \
             the shiver command\n{report}"
        );
    }
    let shiver =
        shiver.unwrap_or_else(|| panic!("{NARROWS}: the shiver command never leaves its tail\n{report}"));
    assert!(
        narrow.is_some_and(|at| at < shiver),
        "{NARROWS}: the vessels narrow from {} and the shiver command leaves its tail at breath {}\n{report}",
        at_breath(narrow),
        shiver + 1
    );
    assert!(
        constrictor.is_some_and(|at| at < shiver),
        "{ORDER}: the constrictor command leaves its tail at {} and the shiver command at breath {}\n{report}",
        at_breath(constrictor),
        shiver + 1
    );
    for (index, breath) in after.iter().enumerate().skip(shiver) {
        assert!(
            breath.made > made.high,
            "{ORDER}: the muscle bed's heat made at breath {} is {:e}, not above the base pass's band to {:e}\n{report}",
            index + 1,
            breath.made,
            made.high
        );
    }
    for (at, outside, heat) in steps {
        assert!(
            outside <= 1.0,
            "{SHIVER_OXYGEN}: the muscle bed's burns' oxygen over the step to {at} ns leaves its form's bracket by \
             {outside:.3} of the slack\n{report}"
        );
        assert!(
            heat <= QUOTIENT,
            "{SHIVER_HEAT}: the muscle bed's burns' heat over the step to {at} ns is {heat:e} off their oxygen times \
             the glucose share's heat per oxygen\n{report}"
        );
    }
    expect![[r#"
        the cool room from 1.000 s: air and radiant 283.15 K, air speed 15, no clothing, the rest as the body's room
        the base pass: 18 whole breaths from 5.000 s to 95.001 s; the cool pass: 18 from 5.000 s to 95.001 s
        the base pass's resistance: mean 9.549096e-4, band 9.517503e-4 to 9.578386e-4 widened by its spread 7.370e-7
        the base pass's flow: mean 9.246359e4, band 9.227737e4 to 9.261821e4 widened by its spread 2.441e1
        the base pass's heat made: mean 3.438275e5, band 3.436990e5 to 3.439247e5 widened by its spread 2.005e1
        breath 1: 5.000 s to 10.000 s; resistance x1.071433, flow x0.938450, heat made x1.000099 of the base pass's mean; constrictor 4.898326e-3, shiver 2.479213e-3, drive 2.466894e-3
        breath 2: 10.000 s to 15.000 s; resistance x1.132178, flow x0.893029, heat made x1.000507 of the base pass's mean; constrictor 5.709227e-3, shiver 2.672769e-3, drive 2.659487e-3
        breath 3: 15.000 s to 20.001 s; resistance x1.194449, flow x0.850073, heat made x1.000942 of the base pass's mean; constrictor 6.811244e-3, shiver 2.894374e-3, drive 2.879989e-3
        breath 4: 20.001 s to 25.001 s; resistance x1.259173, flow x0.809600, heat made x1.001447 of the base pass's mean; constrictor 8.390383e-3, shiver 3.150597e-3, drive 3.134937e-3
        breath 5: 25.001 s to 30.001 s; resistance x1.326639, flow x0.771340, heat made x1.002048 of the base pass's mean; constrictor 1.082445e-2, shiver 3.450215e-3, drive 3.433063e-3
        breath 6: 30.001 s to 35.001 s; resistance x1.397692, flow x0.734770, heat made x1.002767 of the base pass's mean; constrictor 1.498429e-2, shiver 3.805226e-3, drive 3.786306e-3
        breath 7: 35.001 s to 40.001 s; resistance x1.474358, flow x0.699028, heat made x1.003629 of the base pass's mean; constrictor 2.316087e-2, shiver 4.232480e-3, drive 4.211430e-3
        breath 8: 40.001 s to 45.001 s; resistance x1.561907, flow x0.662278, heat made x1.004675 of the base pass's mean; constrictor 4.120228e-2, shiver 4.756420e-3, drive 4.732759e-3
        breath 9: 45.001 s to 50.001 s; resistance x1.670507, flow x0.621789, heat made x1.005969 of the base pass's mean; constrictor 7.653282e-2, shiver 5.413962e-3, drive 5.387021e-3
        breath 10: 50.001 s to 55.001 s; resistance x1.806343, flow x0.577608, heat made x1.007622 of the base pass's mean; constrictor 1.264080e-1, shiver 6.263420e-3, drive 6.232239e-3
        breath 11: 55.001 s to 60.001 s; resistance x1.963284, flow x0.533739, heat made x1.009816 of the base pass's mean; constrictor 1.825453e-1, shiver 7.401674e-3, drive 7.364805e-3
        breath 12: 60.001 s to 65.001 s; resistance x2.131763, flow x0.493467, heat made x1.012878 of the base pass's mean; constrictor 2.406367e-1, shiver 9.000604e-3, drive 8.955734e-3
        breath 13: 65.001 s to 70.001 s; resistance x2.301096, flow x0.458632, heat made x1.017440 of the base pass's mean; constrictor 2.990959e-1, shiver 1.139225e-2, drive 1.133539e-2
        breath 14: 70.001 s to 75.001 s; resistance x2.442212, flow x0.433117, heat made x1.024853 of the base pass's mean; constrictor 3.572715e-1, shiver 1.528610e-2, drive 1.520965e-2
        breath 15: 75.001 s to 80.001 s; resistance x2.543323, flow x0.416529, heat made x1.038301 of the base pass's mean; constrictor 4.148341e-1, shiver 2.235576e-2, drive 2.224354e-2
        breath 16: 80.001 s to 85.001 s; resistance x2.608598, flow x0.406498, heat made x1.065166 of the base pass's mean; constrictor 4.716031e-1, shiver 3.648331e-2, drive 3.629877e-2
        breath 17: 85.001 s to 90.001 s; resistance x2.648423, flow x0.400321, heat made x1.116031 of the base pass's mean; constrictor 5.274769e-1, shiver 6.324084e-2, drive 6.291622e-2
        breath 18: 90.001 s to 95.001 s; resistance x2.676288, flow x0.394628, heat made x1.191219 of the base pass's mean; constrictor 5.824074e-1, shiver 1.028104e-1, drive 1.022707e-1
        the base pass's resistance against its closed form at 20 breath edges: worst 4.836e-9 of the form, at 100.001 s
        the cool pass's resistance against its closed form at 20 breath edges: worst 1.445e-9 of the form, at 80.001 s
        the base pass's shiver drive against its closed form of the shiver command at 20 breath edges: worst 1.409e-13 of the form, at 25.001 s
        the cool pass's shiver drive against its closed form of the shiver command at 20 breath edges: worst 9.098e-14 of the form, at 5.000 s
        the vessels narrow from breath 1; the constrictor command leaves its tail at breath 9 and the shiver command at breath 17, past 0.050
        from the shiver command's breath, the burns' oxygen against its form over 2906 steps: worst -0.012 of the slack
        over the same steps, the burns' heat against their oxygen times the glucose share's heat per oxygen, 1.369048e4: worst 3.054e-16 of the form
        recorded: of the base pass's mean, the resistance first passes x1.10 at breath 2, the flow x0.90 at breath 2, the heat made x1.01 at breath 12
        recorded: the vessels narrow at breath 1, before the constrictor command leaves its tail at breath 9; there the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) over the base pass's mean 1.000000, 0.999593, 0.999985, 1.000000, 0.995825, 0.937064
    "#]].assert_eq(&report);
}
