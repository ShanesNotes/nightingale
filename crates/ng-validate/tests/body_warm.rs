use core::fmt::Write;
use expect_test::expect;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Running, Session};
use ng_validate::*;

const MILLISECOND: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const LONGEST_STEP: u64 = 10 * MILLISECOND;
const WARM_STEP: u64 = SECOND;
/// The cool test's `COOL_ENDS`: from one admission in the body's room this base pass is the cool test's own, so the two
/// tests' bands are one.
const BASE_ENDS: u64 = 90 * SECOND;
const WARM_ENDS: u64 = 3_600 * SECOND;
/// The flow is held above its band from the first whole breath that opens once 12b's warm pass has ended
/// (`WARM_ENDS` in `body_run.rs`), which holds only the flow's rise.
const OPEN_BY: u64 = 30 * SECOND;
/// The cool test's bound on the skin arteriole's resistance against its closed form.
const FORM: f64 = 1e-6;

const WARMER: &str = "ticket 12's third box: \"a warmer room raises skin flow and then sweat\"";
const ORDER: &str = "ticket 12's seventh ruling: \"The warm pass shows the vessels open from the first breaths and \
                     then the sudomotor command passing its threshold.\"";
const PASSES: &str =
    "the glossary's sudomotor command: \"it rises as its weighted sum passes its threshold\"";
const SWEAT: &str = "the glossary's sweat rate: \"So it rises with that effect and as the skin warms.\"";
const DISCHARGED: &str = "ticket 12's third box: \"A pass discharges the vessels' part only once the skin \
                          arteriole's resistance reads the thermostat's command\"";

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

/// Ticket 12's warm room, synthetic: 12b's hottest probed room, otherwise the body's room (`body_room`).
fn warm_room(at: u64) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(b"the warm room"));
    let room = Room {
        air: finite(309.15),
        radiant: finite(309.15),
        humidity: finite(0.5),
        air_speed: finite(1.0),
        pressure: finite(760.0),
        oxygen: finite(0.21),
        carbon_dioxide: finite(0.0004),
        clothing: finite(0.6),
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
            let session =
                Session::admit(&body, &core, initial, identity.clone(), &KeepsNothing).expect("admitted");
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
    /// No pass keeps a link: the warm pass to its onset would hold about 27 GB of them at 12b's 10 MB a simulated
    /// second.
    fn session(&self) -> Session<'_, Running> {
        Session::resume(&self.saved, &self.identity, &self.body, &self.core, &KeepsNothing).expect("resumed")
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
    temperatures: [RowId; 3],
    sudomotor: RowId,
    effects: [RowId; 2],
    viscosity: RowId,
    debt: RowId,
    sweat: RowId,
    feeder: [f64; 9],
    weights: [f64; 3],
}

struct Moment {
    at: u64,
    phase: f64,
    flow: f64,
    head: f64,
    skin: f64,
    sum: f64,
    sudomotor: f64,
    effects: [f64; 2],
    viscosity: f64,
    debt: f64,
    sweat: f64,
}

impl Readers {
    fn of(admitted: &Admitted) -> Self {
        let (arteries, bed) = (
            site::<VesselSegment>("systemic arteries"),
            site::<CapillaryBed>("skin bed"),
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
        let skin = Context::Site(site::<TissueSite>("skin heat site"));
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
            temperatures: [
                admitted.row(field("MT", "tissue_temperature", skin)),
                admitted.row(field("MT", "core_temperature", Context::Body)),
                admitted.named("NS", "thermostat set point"),
            ],
            sudomotor: admitted.named("NS", "sudomotor command"),
            effects: ["effect acetylcholine", "effect norepinephrine"].map(effect),
            viscosity: admitted.row(field("HC", "viscosity", Context::Body)),
            debt: admitted.row(field("MT", "oxygen_debt_per_bed", Context::Site(bed))),
            sweat: admitted.row(field("MT", "sweat rate", Context::Body)),
            feeder: [
                admitted.bound("cv.resistance", &feeder),
                admitted.bound("cv.tone-gain", &feeder),
                admitted.parameter("cv.reference-viscosity-reciprocal"),
                admitted.bound("cv.debt-share", &at_bed),
                admitted.bound("cv.debt-half", &at_bed),
                admitted.bound("cv.skin-dilator-gain", &at_bed),
                admitted.parameter("cv.ln-two"),
                admitted.bound("cv.skin-width", &at_bed),
                admitted.parameter("ns.skin-reference"),
            ],
            weights: [
                "ns.sudomotor-core-width",
                "ns.sudomotor-skin-width",
                "ns.skin-reference",
            ]
            .map(|name| admitted.parameter(name)),
        }
    }

    /// `sum` is the sudomotor command's weighted sum as `thermostat.rs` writes it.
    fn see(&self, session: &Session<'_, Running>) -> Moment {
        let view = session.record().accepted();
        let at = |row: RowId| lead(view.value(row));
        let [arterial, bed] = self.pressures.map(at);
        let [skin, core, set_point] = self.temperatures.map(at);
        let [core_width, skin_width, reference] = self.weights;
        Moment {
            at: view.time().nanoseconds() - anchor_moment().nanoseconds(),
            phase: at(self.phase),
            flow: at(self.flow),
            head: arterial - bed,
            skin,
            sum: (core - set_point) / core_width + (skin - reference) / skin_width,
            sudomotor: at(self.sudomotor),
            effects: self.effects.map(at),
            viscosity: at(self.viscosity),
            debt: at(self.debt),
            sweat: at(self.sweat),
        }
    }

    fn terms(&self, moment: &Moment) -> [f64; 6] {
        let [
            resistance,
            tone,
            reciprocal,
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
            reciprocal * moment.viscosity,
            (half + (owed - share * owed)) / (owed + half),
            1.0 + dilator * moment.effects[0],
            exp(ln_two * (moment.skin - reference) / width),
        ]
    }
    fn form(&self, moment: &Moment) -> f64 {
        let [base, constrictor, viscous, kept, dilator, warmth] = self.terms(moment);
        base * constrictor * viscous * kept / (dilator * warmth)
    }
}

fn mean(span: &[Moment], of: impl Fn(&Moment) -> f64) -> f64 {
    let length = (span[span.len() - 1].at - span[0].at) as f64;
    let area: f64 = (span.windows(2))
        .map(|two| 0.5 * (of(&two[0]) + of(&two[1])) * (two[1].at - two[0].at) as f64)
        .sum();
    area / length
}

/// Runs `session` to `end`, or to the close of the first whole breath after the step whose mean sudomotor command
/// passes `past`.
fn pass(readers: &Readers, mut session: Session<'_, Running>, end: u64, past: f64) -> Vec<Moment> {
    let anchor = anchor_moment().nanoseconds();
    let mut moments = vec![readers.see(&session)];
    let mut opened = None;
    while moments[moments.len() - 1].at < end {
        let now = moments[moments.len() - 1].at;
        session = match run_until(session, SimTime::from_ns(anchor + now + 1)) {
            Ok(reached) => reached,
            Err(stopped) => panic!("{:?}", stopped.fault()),
        };
        moments.push(readers.see(&session));
        let at = moments.len() - 1;
        if WARM_STEP <= moments[at].at && moments[at].phase < moments[at - 1].phase {
            let breath = opened.map(|from| mean(&moments[from..=at], |moment| moment.sudomotor));
            opened = Some(at);
            if breath.is_some_and(|command| command > past) {
                break;
            }
        }
    }
    moments
}

fn edges(moments: &[Moment]) -> Vec<usize> {
    (1..moments.len())
        .filter(|&at| moments[at].phase < moments[at - 1].phase)
        .collect()
}

struct Breath {
    window: [u64; 2],
    resistance: f64,
    flow: f64,
    sudomotor: f64,
    sum: f64,
    sweat: f64,
}

fn whole_breaths(moments: &[Moment], end: u64) -> Vec<Breath> {
    let edges: Vec<usize> = (edges(moments).into_iter())
        .filter(|&at| WARM_STEP <= moments[at].at && moments[at].at <= end)
        .collect();
    (edges.windows(2))
        .map(|pair| {
            let span = &moments[pair[0]..=pair[1]];
            Breath {
                window: [span[0].at, span[span.len() - 1].at],
                resistance: mean(span, |moment| moment.head / moment.flow),
                flow: mean(span, |moment| moment.flow),
                sudomotor: mean(span, |moment| moment.sudomotor),
                sum: mean(span, |moment| moment.sum),
                sweat: mean(span, |moment| moment.sweat),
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
    at.map_or("never".to_string(), |at| format!("breath {}", at + 1))
}

/// Ticket 12's third box on the whole body in a warm room, read as the cool room's clause is read: the skin's vessels
/// open from the first breaths, and then the sudomotor command passes its threshold. The onset is the cool test's: the
/// first whole breath whose mean command passes half of `ns.command-width`, the smooth maximum's value where the
/// weighted sum meets `ns.sudomotor-threshold`. A warm breath is compared with the base pass's whole band, widened by
/// its breath-to-breath spread, as in the cool test. The sweat rate rises from the first breath too, so no assertion
/// orders it after the flow. Neither pass is certified here: the body's policy is sized on the reference run.
#[test]
fn in_a_warm_room_the_skins_vessels_open_then_the_sudomotor_command_passes_its_threshold() {
    let admitted = Admitted::new();
    let readers = Readers::of(&admitted);
    let past = 0.5 * admitted.parameter("ns.command-width");
    let threshold = admitted.parameter("ns.sudomotor-threshold");
    let base = pass(&readers, admitted.session(), BASE_ENDS, f64::INFINITY);
    let warm = {
        let mut session = admitted.session();
        let named = Digest::of_canonical(&WARM_STEP.to_be_bytes());
        let input = AuthorizedInput::from_command_receipt(named, warm_room(WARM_STEP));
        session.enqueue(input).expect("enqueued");
        pass(&readers, session, WARM_ENDS, past)
    };
    let (before, after) = (whole_breaths(&base, BASE_ENDS), whole_breaths(&warm, WARM_ENDS));
    assert!(
        !before.is_empty() && !after.is_empty(),
        "no whole breath after the step"
    );
    let [resistance, flow] = [
        Band::of(&before, |breath| breath.resistance),
        Band::of(&before, |breath| breath.flow),
    ];
    let sweat = before
        .iter()
        .map(|breath| breath.sweat)
        .fold(f64::NEG_INFINITY, larger);
    let onset = after.iter().position(|breath| breath.sudomotor > past);
    let last = onset.unwrap_or(after.len() - 1);
    let stated = (after.iter())
        .position(|breath| OPEN_BY <= breath.window[0])
        .unwrap_or(after.len());
    let held =
        |holds: &dyn Fn(&Breath) -> bool| (0..=last).find(|&from| after[from..=last].iter().all(holds));
    let opens = held(&|breath| breath.resistance < resistance.low);
    let rises = held(&|breath| breath.flow > flow.high);
    let held_resistance = |moment: &Moment| [moment.head / moment.flow, readers.form(moment)];
    let forms = [&base, &warm].map(|moments| worst_form(moments, &held_resistance));
    let mut report = String::new();
    writeln!(
        report,
        "the warm room from {:.3} s: air and radiant 309.15 K, the rest as the body's room",
        seconds(WARM_STEP)
    )
    .expect("a string takes it");
    writeln!(
        report,
        "the base pass: {} whole breaths from {:.3} s to {:.3} s; the warm pass: {} from {:.3} s to {:.3} s",
        before.len(),
        seconds(before[0].window[0]),
        seconds(before[before.len() - 1].window[1]),
        after.len(),
        seconds(after[0].window[0]),
        seconds(after[after.len() - 1].window[1])
    )
    .expect("a string takes it");
    for (name, band) in [("resistance", &resistance), ("flow", &flow)] {
        writeln!(
            report,
            "the base pass's {name}: mean {:.6e}, band {:.6e} to {:.6e} widened by its spread {:.3e}",
            band.mean, band.low, band.high, band.spread
        )
        .expect("a string takes it");
    }
    writeln!(report, "the base pass's highest sweat rate: {sweat:.6e} a second").expect("a string takes it");
    let shown = [Some(0), onset].map(|at| at.map(|at| (at, &after[at])));
    for (at, breath) in shown.into_iter().flatten() {
        writeln!(
            report,
            "breath {}: {:.3} s to {:.3} s; resistance x{:.6}, flow x{:.6} of the base pass's mean; sudomotor \
             command {:.6e}, its weighted sum {:.6}, sweat rate {:.6e} a second",
            at + 1,
            seconds(breath.window[0]),
            seconds(breath.window[1]),
            breath.resistance / resistance.mean,
            breath.flow / flow.mean,
            breath.sudomotor,
            breath.sum,
            breath.sweat
        )
        .expect("a string takes it");
    }
    writeln!(
        report,
        "the sudomotor command passes {past:.3}, where its weighted sum meets its threshold {threshold:.3}, at {}; \
         to that breath the resistance stands below its band from {} and the flow above its band from {}",
        at_breath(onset),
        at_breath(opens),
        at_breath(rises)
    )
    .expect("a string takes it");
    for ((count, at, off), name) in forms.iter().zip(["base", "warm"]) {
        writeln!(
            report,
            "the {name} pass's resistance against its closed form at {count} breath edges: worst {off:.3e} of the \
             form, at {:.3} s",
            seconds(*at)
        )
        .expect("a string takes it");
    }
    for (index, breath) in after.iter().enumerate().take(last + 1) {
        assert!(
            breath.resistance < resistance.low,
            "{WARMER}: the skin arteriole's resistance at breath {} is {:e}, not below the base pass's band from \
             {:e}\n{report}",
            index + 1,
            breath.resistance,
            resistance.low
        );
    }
    for (index, breath) in after.iter().enumerate().take(last + 1).skip(stated) {
        assert!(
            breath.flow > flow.high,
            "{WARMER}: the skin bed's flow at breath {} is {:e}, not above the base pass's band to {:e}\n{report}",
            index + 1,
            breath.flow,
            flow.high
        );
    }
    let onset = onset.unwrap_or_else(|| {
        panic!(
            "{WARMER}: the sudomotor command does not pass its threshold by {:.3} s\n{report}",
            seconds(WARM_ENDS)
        )
    });
    assert!(
        stated < onset,
        "{ORDER}: the sudomotor command passes its threshold at breath {}, not after breath {}, from which the flow \
         is held\n{report}",
        onset + 1,
        stated + 1
    );
    assert!(
        after[onset].sum >= threshold,
        "{PASSES}: at breath {} the weighted sum's mean is {:e}, below its threshold {threshold:e}\n{report}",
        onset + 1,
        after[onset].sum
    );
    assert!(
        after[onset].sweat > sweat,
        "{SWEAT}: at breath {} the sweat rate is {:e}, not above the base pass's highest {sweat:e}\n{report}",
        onset + 1,
        after[onset].sweat
    );
    for ((_, at, off), name) in forms.iter().zip(["base", "warm"]) {
        assert!(
            *off <= FORM,
            "{DISCHARGED}: the {name} pass's resistance at the breath edge at {at} ns is {off:e} off its closed \
             form\n{report}"
        );
    }
    expect![[r#"
        the warm room from 1.000 s: air and radiant 309.15 K, the rest as the body's room
        the base pass: 17 whole breaths from 5.006 s to 88.580 s; the warm pass: 532 from 5.006 s to 2511.378 s
        the base pass's resistance: mean 5.295476e1, band 5.275825e1 to 5.314193e1 widened by its spread 5.517e-2
        the base pass's flow: mean 1.669203e0, band 1.621642e0 to 1.704943e0 widened by its spread 2.777e-2
        the base pass's highest sweat rate: 1.121612e-3 a second
        breath 1: 5.006 s to 10.037 s; resistance x0.987100, flow x1.007789 of the base pass's mean; sudomotor command 3.375985e-3, its weighted sum 0.262849, sweat rate 1.139507e-3 a second
        breath 532: 2506.740 s to 2511.378 s; resistance x0.252852, flow x3.084855 of the base pass's mean; sudomotor command 5.006538e-2, its weighted sum 1.000131, sweat rate 2.518454e-2 a second
        the sudomotor command passes 0.050, where its weighted sum meets its threshold 1.000, at breath 532; to that breath the resistance stands below its band from breath 1 and the flow above its band from breath 3
        the base pass's resistance against its closed form at 18 breath edges: worst 5.394e-9 of the form, at 44.786 s
        the warm pass's resistance against its closed form at 533 breath edges: worst 1.093e-8 of the form, at 2413.916 s
    "#]].assert_eq(&report);
}
