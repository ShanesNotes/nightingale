extern crate alloc;

#[allow(dead_code)]
mod body_common;

use alloc::rc::Rc;
use body_common::{ANCHOR_CLOCK, RUN_CLOCK, SetPointLaw, error_scale, gate, leaking_packet};
use core::cell::Cell;
use core::fmt::Write;
use core::num::NonZeroU64;
use core::ops::RangeInclusive;
use expect_test::expect;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, CheckpointError, HistoryStore, Running, Session, Step};
use ng_validate::*;

const MILLISECOND: u64 = 1_000_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const LONGEST_STEP: u64 = 10 * MILLISECOND;
const WINDOW: u64 = 10 * SECOND;
const QUARTER: f64 = 0.25;
const LINK_CEILING: usize = 2_000_000_000;

const RULED_STOP: &str = "12c ruling 6: \"the body's day run certifies to the first refusal, latches the flight \
                          recorder, and steps on with no link kept, folding a trace of named rows into minute means\"";
const RULED_OWN_FAILURE: &str = "12c ruling 6: \"A stopped run hands back the fold's own first failure, never the \
                                 coverage failure a short span gives\"";
const RULED_CARRY_ON: &str = "12c ruling 6: \"it is carried on by a resume through the store adapter that reads the \
                              stopped store and writes to the one that keeps no link, since a restore verifies its \
                              ancestors\"";
const RULED_STORE_HOLDS: &str =
    "12c ruling 6: \"After the carrying on, the stopped store holds what it held at the stop.\"";
const CERTIFICATE: &str = "glossary, Certificate: \"The automatic check that every conserved quantity balances, that \
                           charge never drifts, and that every other quantity drifts over every sliding 24 h window \
                           no further than its within-subject variation allows\"";
const FLIGHT_RECORDER: &str = "glossary, Flight recorder: \"The links a history store keeps when a run fails: from the \
                               checkpoint before the failing window to the run's last head\"";
const LATCH: &str = "native-contract 95's Answer: \"latch `FlightRecorderSpan` immediately on the first trigger \
                     (closure, drift, edge-drift or stopped-rhythm failure even before `coverage_ns` is reached\"";
const KEPT_SPAN: &str = "native-contract 95's Answer: \"`RollingStore::finish` removes all complete links outside any \
                         latched flight recorder span\"";
const ROLLING_DAY: &str = "native-contract 95: \"During a run the history store keeps a rolling day of complete links, \
                           reaching back to the checkpoint before the oldest window still open\"";
const MINUTE_TRACE: &str = "glossary, Minute trace: \"folded from each accepted step while the run steps, never \
                            rebuilt from history\"";
const OBSERVES: &str = "crates/ng-contract/src/seam.rs: \"An implementor holds algorithm configuration, never accepted \
                        continuation\"; the day run's core stands only as an observer, by 12c-h's ruling: \"accepted \
                        as built if a run shows it cannot steer\"";

fn at(seconds: u64) -> SimTime {
    SimTime::from_ns(anchor_moment().nanoseconds() + seconds * SECOND)
}

fn seconds(time: SimTime) -> f64 {
    (time.nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64
}

fn finite<U>(value: f64) -> Measure<U> {
    Measure::new(value).expect("finite")
}

fn lead(value: Compensated) -> f64 {
    f64::from_bits(value.bits()[0])
}

struct Admitted {
    body: CompiledBody,
    core: ng_solver::Core,
    saved: Checkpoint,
    identity: RunIdentity,
    law: SetPointLaw,
}
impl Admitted {
    fn of(
        body: CompiledBody,
        packet: impl FnOnce(&CompiledBody) -> ParameterPacket<SyntheticFixture>,
        anchored: Vec<BoundaryEvent>,
    ) -> Self {
        let core = ng_solver::Core::new(LONGEST_STEP);
        let (saved, identity, law) = {
            let (packet, lens) = (packet(&body), body_lens(&body).expect("a lens"));
            let events = WholeBody::anchored(anchor_moment())
                .into_iter()
                .chain(anchored)
                .collect();
            let port = BoundaryPort::new(events).expect("awake");
            let (system, workspace) = solve_fixture(&body, packet, port, &lens, anchor_moment())
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let history = MethodHistory::new(core.resolution().policy(), anchor_moment(), Vec::new());
            let initial = system
                .admit(workspace, history)
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let law = SetPointLaw::of(initial.provenance());
            let identity = RunIdentity::new(
                body.model_hash(),
                initial.packet_hash(),
                arena_seed(),
                core.resolution(),
            );
            let session =
                Session::admit(&body, &core, initial, identity.clone(), &KeepsNothing).expect("admitted");
            (session.checkpoint().expect("a checkpoint"), identity, law)
        };
        Self {
            body,
            core,
            saved,
            identity,
            law,
        }
    }
    fn spec(&self, events: Vec<BoundaryEvent>, end: SimTime, rows: &[RowKind]) -> DayRunSpec<'_> {
        DayRunSpec {
            start: &self.saved,
            identity: &self.identity,
            events,
            end,
            rows: rows.to_vec(),
        }
    }
}

fn declared<U: Dimension>(body: &CompiledBody, kind: RowKind) -> TracedRow<U> {
    TracedRow::new(body, kind).expect("the body's row in the dimension it is read in")
}

fn traced<U>(minute: &Minute, row: &TracedRow<U>) -> Compensated {
    let mean = minute.mean(row);
    Compensated::of(&mean.unwrap_or_else(|| panic!("{MINUTE_TRACE}: no mean of {:?}", row.kind())))
}

fn named(body: &CompiledBody, local: &str) -> RowKind {
    let found = (body.rows().iter()).find(|row| match row.kind() {
        RowKind::Memory(slot) | RowKind::Algebraic(slot) => slot.law.owner == "NS" && slot.law.local == local,
        RowKind::Amount { .. } => false,
    });
    found.unwrap_or_else(|| panic!("no row {local}")).kind()
}

struct Rows {
    core: TracedRow<Temperature>,
    skin: TracedRow<Temperature>,
    set_point: TracedRow<Reference<Temperature>>,
    sudomotor: TracedRow<Dimensionless>,
}
impl Rows {
    fn of(body: &CompiledBody) -> Self {
        let field = |owner, local, at| {
            RowKind::Algebraic(Slot {
                law: LawName { owner, local },
                at,
            })
        };
        let origin = || finite(0.0);
        let skin = AnatomyBuilder::new()
            .site::<TissueSite>("skin heat site", Position::new(origin(), origin(), origin()))
            .id();
        Self {
            core: declared(body, field("MT", "core_temperature", Context::Body)),
            skin: declared(body, field("MT", "tissue_temperature", Context::Site(skin))),
            set_point: declared(body, named(body, "thermostat set point")),
            sudomotor: declared(body, named(body, "sudomotor command")),
        }
    }
    fn kinds(&self) -> [RowKind; 4] {
        [
            self.core.kind(),
            self.skin.kind(),
            self.set_point.kind(),
            self.sudomotor.kind(),
        ]
    }
    fn means(&self, minute: &Minute) -> [Compensated; 4] {
        [
            traced(minute, &self.core),
            traced(minute, &self.skin),
            traced(minute, &self.set_point),
            traced(minute, &self.sudomotor),
        ]
    }
    fn bits(&self, minute: &Minute) -> Vec<[u64; 2]> {
        self.means(minute).into_iter().map(Compensated::bits).collect()
    }
    fn line(&self, minute: &Minute) -> String {
        let [core, skin, set_point, sudomotor] = self.means(minute).map(lead);
        format!(
            "minute from {:.0} s: core {core:.6}, skin {skin:.6}, set point {set_point:.6}, sudomotor {:.6e}\n",
            seconds(minute.start()),
            sudomotor
        )
    }
}

struct Weighed {
    links: MemoryLinks,
    most: Rc<Cell<usize>>,
}
impl LinkBackend for Weighed {
    fn get(&self, revision: u64, seal: &Digest) -> Option<Vec<u8>> {
        self.links.get(revision, seal)
    }
    fn put(&mut self, revision: u64, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.links.put(revision, seal, link)?;
        self.most.set(self.most.get().max(self.links.stored_bytes()));
        Ok(())
    }
    fn remove_below(&mut self, min_revision: u64) -> Vec<Digest> {
        self.links.remove_below(min_revision)
    }
    fn retain_range(&mut self, revisions: Option<RangeInclusive<u64>>) -> Vec<Digest> {
        self.links.retain_range(revisions)
    }
    fn stored_bytes(&self) -> usize {
        self.links.stored_bytes()
    }
    fn revisions(&self) -> Vec<u64> {
        self.links.revisions()
    }
    fn latest(&self) -> Option<(u64, Digest)> {
        self.links.latest()
    }
}

fn accepted<'m>(session: Session<'m, Running>) -> Session<'m, Running> {
    let mut step = session.step();
    loop {
        match step {
            Step::Accepted(next, _) => return next,
            Step::Refused(retrying) => step = retrying.retry(),
            Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
        }
    }
}

fn enqueued<'m>(mut session: Session<'m, Running>, events: &[BoundaryEvent]) -> Session<'m, Running> {
    for event in events {
        let input = AuthorizedInput::from_command_receipt(
            Digest::of_canonical(b"a test's own command"),
            event.clone(),
        );
        session.enqueue(input).expect("enqueued");
    }
    session
}

fn asleep(at_seconds: u64) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"asleep")),
        at(at_seconds),
        BoundaryInput::Sleep(Sleep::Nrem),
    )
}

#[test]
fn the_whole_body_runs_its_day_to_120_s_with_sleep_at_30_s_certified_and_folds_two_minutes() {
    let start = Admitted::of(
        whole_body().expect("compiled"),
        |body| body_packet(body).expect("a packet"),
        Vec::new(),
    );
    let rows = Rows::of(&start.body);
    let most = Rc::new(Cell::new(0));
    let store = RollingStore::with_backend(Box::new(Weighed {
        links: MemoryLinks::default(),
        most: Rc::clone(&most),
    }));
    let spec = start.spec(vec![asleep(30)], at(120), &rows.kinds());
    let run = body_day_run(&start.body, &start.core, &store, spec).expect("the day runs");
    let DayEnd::Completed(certificate) = run.ended else {
        panic!("{CERTIFICATE}: the body is refused before 120 s");
    };
    if let Err(failure) = certificate {
        panic!("{CERTIFICATE}: refused at the end by {:?}", failure.check());
    }
    assert!(run.reached >= at(120), "{RULED_STOP}: the run reaches its end");
    assert_eq!(
        store.listing().flight_recorder,
        None,
        "{FLIGHT_RECORDER}: no run failed"
    );
    assert!(
        0 < most.get() && most.get() < LINK_CEILING,
        "{ROLLING_DAY}: the store held at most {} bytes of complete links at once",
        most.get()
    );
    let minutes = run.minutes.minutes();
    assert_eq!(
        minutes.iter().map(Minute::start).collect::<Vec<_>>(),
        [at(0), at(60)],
        "{MINUTE_TRACE}: a minute for each whole minute of the run"
    );
    let mut report = format!(
        "reached {:.3} s certified: {} accepted steps, {} refused attempts; at most {} bytes of complete links at once\n",
        seconds(run.reached),
        run.accepted,
        run.refused,
        most.get()
    );
    for minute in minutes {
        report.push_str(&rows.line(minute));
    }
    expect![[r#"
        reached 120.000 s certified: 23339 accepted steps, 1374 refused attempts; at most 1811589264 bytes of complete links at once
        minute from 0 s: core 310.135725, skin 306.130271, set point 309.783426, sudomotor 3.320077e-3
        minute from 60 s: core 310.135706, skin 306.113322, set point 309.780816, sudomotor 3.324017e-3
    "#]].assert_eq(&report);
}

fn opens(body: &CompiledBody) -> BoundaryEvent {
    let policy = body_certificate(body, SlidingWindows::new(NonZeroU64::MIN, 1).expect("windows"))
        .expect("the body's policy");
    let (windows, _) = policy.edges().expect("windows between breath edges");
    gate(windows.settling_ns(), Gate::Open)
}

fn policy(body: &CompiledBody, end: SimTime) -> CertificatePolicy {
    let length = end.nanoseconds() - anchor_moment().nanoseconds();
    let windows = SlidingWindows::new(NonZeroU64::new(WINDOW).expect("a window"), length).expect("windows");
    body_certificate(body, windows).expect("the body's policy")
}

fn first_failure(
    start: &Admitted,
    events: &[BoundaryEvent],
    end: SimTime,
) -> (u64, Digest, CertificateFailure) {
    let policy = policy(&start.body, end);
    let full = MemoryStore::default();
    let resumed = Session::resume(&start.saved, &start.identity, &start.body, &start.core, &full);
    let mut session = enqueued(resumed.expect("resumed"), events);
    let mut fold = CertificateFold::open(&session, &policy).expect("fold");
    while session.record().accepted().time() < end {
        session = accepted(session);
        fold.advance(&session).expect("same session");
        if let Some(failure) = fold.failure() {
            return (
                session.record().revision(),
                session.record().seal().digest(),
                failure,
            );
        }
    }
    panic!("the leaking body is refused before {} s", seconds(end));
}

struct Bare {
    reached: SimTime,
    seal: Digest,
    accepted: u64,
    refused: u64,
    minutes: MinuteTrace,
}

fn uninterrupted(start: &Admitted, events: &[BoundaryEvent], end: SimTime, rows: &Rows) -> Bare {
    let mut minutes = MinuteTrace::new(&start.body, &rows.kinds()).expect("traced rows");
    let resumed = Session::resume(
        &start.saved,
        &start.identity,
        &start.body,
        &start.core,
        &KeepsNothing,
    );
    let mut session = enqueued(resumed.expect("resumed"), events);
    let from = session.record().revision();
    let mut refused = 0;
    minutes.see(session.record().accepted());
    while session.record().accepted().time() < end {
        let mut step = session.step();
        session = loop {
            match step {
                Step::Accepted(next, _) => break next,
                Step::Refused(retrying) => {
                    refused += 1;
                    step = retrying.retry();
                }
                Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
            }
        };
        minutes.see(session.record().accepted());
    }
    let record = session.record();
    Bare {
        reached: record.accepted().time(),
        seal: record.seal().digest(),
        accepted: record.revision() - from,
        refused,
        minutes,
    }
}

#[test]
fn the_leaking_body_stops_at_its_first_failure_and_is_carried_on_to_61_s_with_no_link_kept() {
    let start = Admitted::of(
        whole_body_leaking().expect("compiled"),
        |body| leaking_packet(body, QUARTER),
        vec![gate(0, Gate::Shut)],
    );
    let (rows, events, end) = (Rows::of(&start.body), vec![opens(&start.body)], at(61));
    let (first_revision, first_seal, own) = first_failure(&start, &events, end);
    let store = RollingStore::new();
    let spec = start.spec(events.clone(), end, &rows.kinds());
    let run = body_day_run(&start.body, &start.core, &store, spec).expect("the day runs");
    let DayEnd::Stopped(stop) = run.ended else {
        panic!("{RULED_STOP}: the leaking body is not stopped");
    };
    assert_eq!(
        (stop.head.revision, stop.head.seal),
        (first_revision, first_seal),
        "{RULED_STOP}: the run stops at the head where the fold first fails"
    );
    let failure = stop.failure;
    assert_eq!(
        (
            failure.check(),
            failure.quantity(),
            failure.window(),
            failure.residual().bits(),
            failure.allowance().map(|allowance| allowance.bits())
        ),
        (
            own.check(),
            own.quantity(),
            own.window(),
            own.residual().bits(),
            own.allowance().map(|allowance| allowance.bits())
        ),
        "{RULED_OWN_FAILURE}"
    );
    let window = failure.window().expect("a failure of the leak names its window");
    let span = stop.listing.flight_recorder.clone().expect(LATCH);
    assert_eq!(
        span.trigger,
        FlightRecorderTrigger::CertificateFailure(failure.check()),
        "{LATCH}"
    );
    let before = (stop.listing.checkpoint_revisions.iter())
        .filter_map(|&revision| store.checkpoint_at_revision(revision))
        .filter(|saved| saved.time <= window.start())
        .last()
        .expect("a checkpoint before the failing window");
    assert_eq!(
        (
            span.from_checkpoint_revision,
            span.from_checkpoint_seal,
            span.last_head_revision,
            span.last_head_seal
        ),
        (before.revision, before.seal, stop.head.revision, stop.head.seal),
        "{FLIGHT_RECORDER}"
    );
    assert_eq!(
        stop.listing.complete_link_revisions,
        (span.from_checkpoint_revision + 1..=stop.head.revision).collect::<Vec<_>>(),
        "{KEPT_SPAN}"
    );
    assert!(run.reached >= end, "{RULED_CARRY_ON}: carried on to the end");
    assert_eq!(store.listing(), stop.listing, "{RULED_STORE_HOLDS}");
    assert_eq!(
        (store.resolve(&run.seal), store.resolve_witness(&run.seal)),
        (None, None),
        "{RULED_CARRY_ON}: the last head made after the stop resolves in no store, so the carrying on kept no link"
    );
    let alone = uninterrupted(&start, &events, end, &rows);
    let bits = |trace: &MinuteTrace| -> Vec<(SimTime, Vec<[u64; 2]>)> {
        let minutes = trace.minutes().iter();
        minutes
            .map(|minute| (minute.start(), rows.bits(minute)))
            .collect()
    };
    assert_eq!(
        bits(&run.minutes),
        bits(&alone.minutes),
        "{RULED_STOP}; {MINUTE_TRACE}: the stopped run's minute means are an uninterrupted run's, bit for bit"
    );
    assert_eq!(
        run.minutes.minutes().len(),
        1,
        "{MINUTE_TRACE}: one whole minute in 61 s, closed before the run's end"
    );
    assert_eq!(
        (run.reached, run.seal, run.accepted, run.refused),
        (alone.reached, alone.seal, alone.accepted, alone.refused),
        "{OBSERVES}: the day run ends on the bare core's last head, with its accepted steps and refused attempts"
    );
    let mut report = format!(
        "stopped at {:.3} s on {:?} of {:?} over {:.3} s to {:.3} s: changed {:.4e} against {:.4e}\n",
        seconds(stop.head.time),
        failure.check(),
        failure
            .quantity()
            .expect("a failure of the leak names its quantity")
            .book(),
        seconds(window.start()),
        seconds(window.end()),
        lead(failure.residual()),
        failure.allowance().map_or(f64::NAN, lead)
    );
    writeln!(
        report,
        "flight recorder from revision {} to revision {}; carried on to {:.3} s: {} accepted steps, {} refused attempts",
        span.from_checkpoint_revision,
        span.last_head_revision,
        seconds(run.reached),
        run.accepted,
        run.refused
    )
    .expect("a string takes it");
    for minute in run.minutes.minutes() {
        report.push_str(&rows.line(minute));
    }
    expect![[r#"
        stopped at 24.001 s on EdgeDrift of Of(Vasopressin) over 12.000 s to 24.001 s: changed 2.6938e-2 against 6.0001e-3
        flight recorder from revision 0 to revision 4685; carried on to 61.000 s: 11877 accepted steps, 694 refused attempts
        minute from 0 s: core 310.135716, skin 306.130243, set point 309.783801, sudomotor 3.318386e-3
    "#]].assert_eq(&report);
}

/// 23:00 and 06:30, and the day's end, in seconds after the anchor at 06:55.
const ASLEEP: u64 = 57_900;
const WAKES: u64 = 84_900;
const DAY: u64 = 86_400;
/// The set point admits on the set point's target and then lags it, so nothing is asserted of the first hour.
const SETTLED: usize = 60;
/// (d)'s floor, a model default set before any run: a seventh of 0.07 K, the core's daily range at the lower
/// projection that nightingale#266 states.
const SWING_FLOOR: f64 = 1e-2;
/// (c)'s margin in minutes either side of a sign change of the predicted set point difference: nightingale#266
/// projects the core trailing the set point by up to 278 minutes on the day's harmonic.
const CROSSING_MARGIN: usize = 300;
/// A 1,440th of a day's turn as its cosine and sine rounded to nearest.
const MINUTE_TURN: (f64, f64) = (0.9999904807207345, 0.004363309284746571);
/// A turn rounds each part by under 3.4e-16, so a day's 1,439 turns stay within 4.9e-13 of the contract's pair, which
/// moves the set point's target by under 1e-12 K, inside `error_scale`'s 1e-9 K floor.
const CLOCK_ROUNDING: f64 = 1e-12;

fn awake(at_seconds: u64) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"awake")),
        at(at_seconds),
        BoundaryInput::Sleep(Sleep::Awake),
    )
}

fn restated(minute: u64) -> BoundaryEvent {
    let mut named = b"the clock restated at 06:55:00 at minute ".to_vec();
    named.extend(minute.to_be_bytes());
    let since_midnight_ns = anchor_moment().nanoseconds() % (24 * 3_600 * SECOND);
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(&named)),
        at(60 * minute),
        BoundaryInput::Clock(Clock { since_midnight_ns }),
    )
}

fn turned(minutes: usize) -> Vec<(f64, f64)> {
    let (cosine, sine) = MINUTE_TURN;
    let mut pairs = vec![ANCHOR_CLOCK];
    while pairs.len() < minutes {
        let &(c, s) = pairs.last().expect("the anchor's pair");
        pairs.push((c * cosine - s * sine, s * cosine + c * sine));
    }
    pairs
}

/// The set point's law over a minute that holds the set point's target at `G`: from `A` the set point ends at
/// `G + (A - G) q` with a mean of `G + (A - G) phi`.
struct Minutely {
    q: f64,
    phi: f64,
}
impl Minutely {
    fn of(law: &SetPointLaw) -> Self {
        let q = exp(-60.0 * law.speed);
        Self {
            q,
            phi: (1.0 - q) / (60.0 * law.speed),
        }
    }
    fn means(&self, targets: &[f64], from: f64) -> Vec<f64> {
        let mut at = from;
        (targets.iter())
            .map(|&target| {
                let mean = target + (at - target) * self.phi;
                at = target + (at - target) * self.q;
                mean
            })
            .collect()
    }
    fn next(&self, mean: f64, [target, next_target]: [f64; 2]) -> f64 {
        self.q * mean + (self.phi - self.q) * target + (1.0 - self.phi) * next_target
    }
}

/// The trace holds each step's end over its length and no step passes `LONGEST_STEP`, so each of the two means is off
/// its law's by under `speed * distance * step / 2`: the slack is twice that, plus `error_scale` for rounding.
fn off_its_law(law: &SetPointLaw, targets: &[f64], set_points: &[f64]) -> Vec<String> {
    let (minutely, step) = (Minutely::of(law), LONGEST_STEP as f64 / SECOND as f64);
    (SETTLED..set_points.len())
        .filter_map(|m| {
            let predicted = minutely.next(set_points[m - 1], [targets[m - 1], targets[m]]);
            let distance = (targets[m - 1] - set_points[m - 1]).abs() + (targets[m] - predicted).abs();
            let slack = law.speed * step * distance + error_scale(predicted);
            let off = set_points[m] - predicted;
            (off.abs() > slack).then(|| {
                format!(
                    "minute {m}: {:.9} against {predicted:.9}, off {off:+.3e} beyond {slack:.3e}",
                    set_points[m]
                )
            })
        })
        .collect()
}

const PAIR_ROWS: [&str; 5] = ["core", "skin", "set point", "sudomotor", "constrictor"];
struct PairRows {
    rows: Rows,
    constrictor: TracedRow<Dimensionless>,
}
impl PairRows {
    fn of(body: &CompiledBody) -> Self {
        Self {
            rows: Rows::of(body),
            constrictor: declared(body, named(body, "constrictor command")),
        }
    }
    fn kinds(&self) -> Vec<RowKind> {
        let mut kinds = self.rows.kinds().to_vec();
        kinds.push(self.constrictor.kind());
        kinds
    }
    fn means(&self, minute: &Minute) -> [f64; 5] {
        let [core, skin, set_point, sudomotor] = self.rows.means(minute).map(lead);
        [
            core,
            skin,
            set_point,
            sudomotor,
            lead(traced(minute, &self.constrictor)),
        ]
    }
}

struct Pass {
    ended: String,
    accepted: u64,
    refused: u64,
    means: Vec<[f64; 5]>,
}

fn pass(start: &Admitted, rows: &PairRows, events: Vec<BoundaryEvent>, end: SimTime) -> Pass {
    let store = RollingStore::new();
    let spec = start.spec(events, end, &rows.kinds());
    let run = body_day_run(&start.body, &start.core, &store, spec).expect("the day runs");
    let ended = match &run.ended {
        DayEnd::Completed(Ok(_)) => "completed certified".to_string(),
        DayEnd::Completed(Err(failure)) => format!("completed, refused at its end on {:?}", failure.check()),
        DayEnd::Stopped(stop) => format!(
            "stopped at {:.3} s on {:?} of {:?}",
            seconds(stop.head.time),
            stop.failure.check(),
            stop.failure.quantity().map(|quantity| quantity.book())
        ),
    };
    Pass {
        ended,
        accepted: run.accepted,
        refused: run.refused,
        means: (run.minutes.minutes().iter())
            .map(|minute| rows.means(minute))
            .collect(),
    }
}

#[test]
#[ignore = "two passes of the whole body through a day: a job's evidence, not the merge proof's"]
fn the_set_points_daily_swing_shows_in_core_temperature() {
    let start = Admitted::of(
        whole_body().expect("compiled"),
        |body| body_packet(body).expect("a packet"),
        Vec::new(),
    );
    let rows = PairRows::of(&start.body);
    let minutes = (DAY / 60) as usize;
    let clock = turned(minutes);
    for (turns, (pair, written)) in clock.iter().zip(RUN_CLOCK).enumerate() {
        assert!(
            (pair.0 - written.0).abs() <= CLOCK_ROUNDING && (pair.1 - written.1).abs() <= CLOCK_ROUNDING,
            "the anchor's pair turned {turns} times is {pair:?}, written out {written:?}"
        );
    }
    let slept = vec![asleep(ASLEEP), awake(WAKES)];
    let restatements = (1..minutes as u64).map(restated);
    let held_events = slept.iter().cloned().chain(restatements).collect();
    let (running, held) = std::thread::scope(|threads| {
        let running = threads.spawn(|| pass(&start, &rows, slept, at(DAY)));
        let held = pass(&start, &rows, held_events, at(DAY));
        (running.join().expect("the running pass returns"), held)
    });
    let law = &start.law;
    let asleep_at = |minute: usize| f64::from(u8::from((ASLEEP..WAKES).contains(&(60 * minute as u64))));
    let running_targets: Vec<f64> = (0..minutes).map(|m| law.target(clock[m], asleep_at(m))).collect();
    let held_targets: Vec<f64> = (0..minutes)
        .map(|m| law.target(ANCHOR_CLOCK, asleep_at(m)))
        .collect();
    let both = running.means.len().min(held.means.len());
    let row = |pass: &Pass, at: usize| {
        pass.means[..both]
            .iter()
            .map(|means| means[at])
            .collect::<Vec<_>>()
    };
    let mut failures = Vec::new();
    for (named, pass, targets) in [
        ("(a) the control's", &held, &held_targets),
        ("(b) the running pass's", &running, &running_targets),
    ] {
        let off = off_its_law(law, targets, &row(pass, 2));
        if let Some(first) = off.first() {
            failures.push(format!(
                "{named} set point leaves its law's prediction in {} of {} minutes after the first hour; the first, {first}",
                off.len(),
                both.saturating_sub(SETTLED)
            ));
        }
    }
    let differences: Vec<f64> = (running_targets.iter().zip(&held_targets))
        .map(|(running, held)| running - held)
        .collect();
    let predicted = Minutely::of(law).means(&differences[..both], 0.0);
    let crossings: Vec<usize> = (1..both)
        .filter(|&m| predicted[m - 1] * predicted[m] < 0.0)
        .collect();
    let near = |m: usize| {
        crossings
            .iter()
            .any(|&crossing| m.abs_diff(crossing) <= CROSSING_MARGIN)
    };
    let core: Vec<f64> = (row(&running, 0).iter().zip(row(&held, 0)))
        .map(|(running, held)| running - held)
        .collect();
    let (checked, dropped): (Vec<usize>, Vec<usize>) = (SETTLED..both).partition(|&m| !near(m));
    let unlike: Vec<usize> = (checked.iter().copied())
        .filter(|&m| core[m] * predicted[m] <= 0.0)
        .collect();
    if let Some(&first) = unlike.first() {
        failures.push(format!(
            "(c) the core's difference lacks the predicted set point difference's sign in {} of {} minutes; the first, minute {first}: {:+.3e} against {:+.3e}",
            unlike.len(),
            checked.len(),
            core[first],
            predicted[first]
        ));
    }
    let after = || (SETTLED..both).map(|m| (m, core[m]));
    let lowest = after()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, f64::NAN));
    let highest = after()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((0, f64::NAN));
    let range = highest.1 - lowest.1;
    if range.is_nan() || range < SWING_FLOOR {
        failures.push(format!(
            "(d) the core's difference ranges over {range:.4e} K after the first hour, under {SWING_FLOOR:.1e} K"
        ));
    }
    let mut report = String::new();
    for (named, pass) in [("running pass", &running), ("control", &held)] {
        writeln!(
            report,
            "{named}: {}; {} accepted steps, {} refused attempts; {} minutes traced",
            pass.ended,
            pass.accepted,
            pass.refused,
            pass.means.len()
        )
        .expect("a string takes it");
    }
    for hour in 0..both / 60 {
        let (ran, kept) = (running.means[60 * hour], held.means[60 * hour]);
        write!(report, "{:02}:55", (6 + hour) % 24).expect("a string takes it");
        for (at, name) in PAIR_ROWS.into_iter().enumerate() {
            let (ran, kept) = (ran[at], kept[at]);
            let line = if at < 3 {
                format!("; {name} {ran:.6} {kept:.6} {:+.3e}", ran - kept)
            } else {
                format!("; {name} {ran:.6e} {kept:.6e} {:+.3e}", ran - kept)
            };
            report.push_str(&line);
        }
        report.push('\n');
    }
    let peak = |values: &[f64]| (0..values.len()).max_by(|&a, &b| values[a].total_cmp(&values[b]));
    let (set_point_peak, core_peak) = (peak(&predicted).unwrap_or(0), peak(&core).unwrap_or(0));
    writeln!(
        report,
        "the core's difference after the first hour: smallest {:+.4e} K at minute {}, largest {:+.4e} K at minute {}, range {range:.4e} K\n\
         the predicted set point difference peaks at minute {set_point_peak}, the core's difference at minute {core_peak}: {} minutes later\n\
         (c) leaves out {} minutes within {CROSSING_MARGIN} of the predicted difference's crossings at minutes {crossings:?}",
        lowest.1,
        lowest.0,
        highest.1,
        highest.0,
        core_peak as i64 - set_point_peak as i64,
        dropped.len()
    )
    .expect("a string takes it");
    assert!(failures.is_empty(), "{}\n{report}", failures.join("\n"));
    expect![[r#"
        running pass: stopped at 540.654 s on Drift of Some(Of(Chloride)); 16764189 accepted steps, 972029 refused attempts; 1440 minutes traced
        control: stopped at 545.917 s on Drift of Some(Of(Chloride)); 16786974 accepted steps, 974142 refused attempts; 1440 minutes traced
        06:55; core 310.135724 310.135724 +0.000e0; skin 306.130262 306.130262 +0.000e0; set point 309.783801 309.783801 +0.000e0; sudomotor 3.318429e-3 3.318429e-3 +0.000e0; constrictor 4.158727e-3 4.158727e-3 +0.000e0
        07:55; core 310.130693 310.130339 +3.533e-4; skin 306.074121 306.076297 -2.176e-3; set point 309.802997 309.783801 +1.920e-2; sudomotor 3.192501e-3 3.271807e-3 -7.931e-5; constrictor 4.439199e-3 4.292545e-3 +1.467e-4
        08:55; core 310.134764 310.132381 +2.383e-3; skin 306.220012 306.228173 -8.162e-3; set point 309.858136 309.783801 +7.433e-2; sudomotor 3.050932e-3 3.346947e-3 -2.960e-4; constrictor 4.556337e-3 4.018389e-3 +5.379e-4
        09:55; core 310.154804 310.147742 +7.063e-3; skin 306.281366 306.296685 -1.532e-2; set point 309.943167 309.783801 +1.594e-1; sudomotor 2.847145e-3 3.449039e-3 -6.019e-4; constrictor 5.005162e-3 3.820108e-3 +1.185e-3
        10:55; core 310.161914 310.147466 +1.445e-2; skin 306.302221 306.322978 -2.076e-2; set point 310.049160 309.783801 +2.654e-1; sudomotor 2.565185e-3 3.460219e-3 -8.950e-4; constrictor 6.143247e-3 3.783906e-3 +2.359e-3
        11:55; core 310.174254 310.149821 +2.443e-2; skin 306.141177 306.167877 -2.670e-2; set point 310.165199 309.783801 +3.814e-1; sudomotor 2.284958e-3 3.398630e-3 -1.114e-3; constrictor 9.390049e-3 4.003250e-3 +5.387e-3
        12:55; core 310.203792 310.167342 +3.645e-2; skin 306.306513 306.332904 -2.639e-2; set point 310.279725 309.783801 +4.959e-1; sudomotor 2.150663e-3 3.562621e-3 -1.412e-3; constrictor 1.114391e-2 3.660706e-3 +7.483e-3
        13:55; core 310.208491 310.156439 +5.205e-2; skin 305.973544 306.023144 -4.960e-2; set point 310.382035 309.783801 +5.982e-1; sudomotor 1.933305e-3 3.362882e-3 -1.430e-3; constrictor 3.638121e-2 4.200800e-3 +3.218e-2
        14:55; core 310.213888 310.139345 +7.454e-2; skin 306.011947 306.107497 -9.555e-2; set point 310.463596 309.783801 +6.798e-1; sudomotor 1.831040e-3 3.324333e-3 -1.493e-3; constrictor 6.995741e-2 4.172988e-3 +6.578e-2
        15:55; core 310.240869 310.144461 +9.641e-2; skin 306.037388 306.131039 -9.365e-2; set point 310.518918 309.783801 +7.351e-1; sudomotor 1.797129e-3 3.357535e-3 -1.560e-3; constrictor 8.545677e-2 4.098241e-3 +8.136e-2
        16:55; core 310.260176 310.139031 +1.211e-1; skin 306.106708 306.196902 -9.019e-2; set point 310.545814 309.783801 +7.620e-1; sudomotor 1.796282e-3 3.362736e-3 -1.566e-3; constrictor 7.836670e-2 4.025896e-3 +7.434e-2
        17:55; core 310.275564 310.135521 +1.400e-1; skin 306.049383 306.109927 -6.054e-2; set point 310.545061 309.783801 +7.613e-1; sudomotor 1.809800e-3 3.308646e-3 -1.499e-3; constrictor 7.708318e-2 4.195357e-3 +7.289e-2
        18:55; core 310.279913 310.127000 +1.529e-1; skin 305.961989 305.981159 -1.917e-2; set point 310.519606 309.783801 +7.358e-1; sudomotor 1.837788e-3 3.217908e-3 -1.380e-3; constrictor 7.160862e-2 4.500544e-3 +6.711e-2
        19:55; core 310.279362 310.121296 +1.581e-1; skin 306.113669 306.067127 +4.654e-2; set point 310.473555 309.783801 +6.898e-1; sudomotor 1.923447e-3 3.229882e-3 -1.306e-3; constrictor 3.182665e-2 4.377107e-3 +2.745e-2
        20:55; core 310.277566 310.119997 +1.576e-1; skin 306.223672 306.141745 +8.193e-2; set point 310.411238 309.783801 +6.274e-1; sudomotor 2.035267e-3 3.255700e-3 -1.220e-3; constrictor 1.652777e-2 4.248985e-3 +1.228e-2
        21:55; core 310.272399 310.118356 +1.540e-1; skin 306.122874 306.032015 +9.086e-2; set point 310.336579 309.783801 +5.528e-1; sudomotor 2.138523e-3 3.203295e-3 -1.065e-3; constrictor 1.301707e-2 4.468062e-3 +8.549e-3
        22:55; core 310.266955 310.118736 +1.482e-1; skin 306.404483 306.302489 +1.020e-1; set point 310.252904 309.783801 +4.691e-1; sudomotor 2.352161e-3 3.319458e-3 -9.673e-4; constrictor 7.459761e-3 3.986956e-3 +3.473e-3
        23:55; core 310.281485 310.138766 +1.427e-1; skin 306.297883 306.201597 +9.629e-2; set point 310.021564 309.642186 +3.794e-1; sudomotor 3.018201e-3 4.149996e-3 -1.132e-3; constrictor 4.533703e-3 3.277585e-3 +1.256e-3
        00:55; core 310.273474 310.135621 +1.379e-1; skin 306.410648 306.315700 +9.495e-2; set point 309.820572 309.533838 +2.867e-1; sudomotor 3.999801e-3 5.135768e-3 -1.136e-3; constrictor 3.241269e-3 2.790188e-3 +4.511e-4
        01:55; core 310.248338 310.117944 +1.304e-1; skin 306.298868 306.195987 +1.029e-1; set point 309.653300 309.458246 +1.951e-1; sudomotor 5.049238e-3 5.664214e-3 -6.150e-4; constrictor 2.824605e-3 2.705919e-3 +1.187e-4
        02:55; core 310.217664 310.101245 +1.164e-1; skin 306.343205 306.224454 +1.188e-1; set point 309.514858 309.405507 +1.094e-1; sudomotor 6.504032e-3 6.203173e-3 +3.009e-4; constrictor 2.491039e-3 2.585485e-3 -9.445e-5
        03:55; core 310.171795 310.077724 +9.407e-2; skin 306.373552 306.242769 +1.308e-1; set point 309.404472 309.368712 +3.576e-2; sudomotor 7.857254e-3 6.440789e-3 +1.416e-3; constrictor 2.324430e-3 2.538740e-3 -2.143e-4
        04:55; core 310.122316 310.056167 +6.615e-2; skin 306.125305 306.002695 +1.226e-1; set point 309.324078 309.343042 -1.896e-2; sudomotor 8.006713e-3 6.131410e-3 +1.875e-3; constrictor 2.393588e-3 2.691098e-3 -2.975e-4
        05:55; core 310.073370 310.033318 +4.005e-2; skin 306.157166 306.060978 +9.619e-2; set point 309.276764 309.325132 -4.837e-2; sudomotor 8.045762e-3 6.144615e-3 +1.901e-3; constrictor 2.379195e-3 2.663560e-3 -2.844e-4
        the core's difference after the first hour: smallest +3.5331e-4 K at minute 60, largest +1.5897e-1 K at minute 800, range 1.5862e-1 K
        the predicted set point difference peaks at minute 628, the core's difference at minute 800: 172 minutes later
        (c) leaves out 443 minutes within 300 of the predicted difference's crossings at minutes [1297]
    "#]].assert_eq(&report);
}
