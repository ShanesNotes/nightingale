extern crate alloc;

use alloc::rc::Rc;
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
const LEAK_NOTE: &str = "synthetic: a test's leak";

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
}
impl Admitted {
    fn of(
        body: CompiledBody,
        packet: impl FnOnce(&CompiledBody) -> ParameterPacket<SyntheticFixture>,
        anchored: Vec<BoundaryEvent>,
    ) -> Self {
        let core = ng_solver::Core::new(LONGEST_STEP);
        let (saved, identity) = {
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
            let identity = RunIdentity::new(
                body.model_hash(),
                initial.packet_hash(),
                arena_seed(),
                core.resolution(),
            );
            let session =
                Session::admit(&body, &core, initial, identity.clone(), &KeepsNothing).expect("admitted");
            (session.checkpoint().expect("a checkpoint"), identity)
        };
        Self {
            body,
            core,
            saved,
            identity,
        }
    }
    fn spec(&self, events: Vec<BoundaryEvent>, end: SimTime, rows: &Rows) -> DayRunSpec<'_> {
        DayRunSpec {
            start: &self.saved,
            identity: &self.identity,
            events,
            end,
            rows: rows.kinds().to_vec(),
        }
    }
}

struct Rows {
    core: TracedRow<Temperature>,
    skin: TracedRow<Temperature>,
    set_point: TracedRow<Reference<Temperature>>,
    sudomotor: TracedRow<Dimensionless>,
}
impl Rows {
    fn of(body: &CompiledBody) -> Self {
        fn declared<U: Dimension>(body: &CompiledBody, kind: RowKind) -> TracedRow<U> {
            TracedRow::new(body, kind).expect("the body's row in the dimension it is read in")
        }
        let field = |owner, local, at| {
            RowKind::Algebraic(Slot {
                law: LawName { owner, local },
                at,
            })
        };
        let named = |local: &str| {
            let found = (body.rows().iter()).find(|row| match row.kind() {
                RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                    slot.law.owner == "NS" && slot.law.local == local
                }
                RowKind::Amount { .. } => false,
            });
            found.unwrap_or_else(|| panic!("no row {local}")).kind()
        };
        let origin = || finite(0.0);
        let skin = AnatomyBuilder::new()
            .site::<TissueSite>("skin heat site", Position::new(origin(), origin(), origin()))
            .id();
        Self {
            core: declared(body, field("MT", "core_temperature", Context::Body)),
            skin: declared(body, field("MT", "tissue_temperature", Context::Site(skin))),
            set_point: declared(body, named("thermostat set point")),
            sudomotor: declared(body, named("sudomotor command")),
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
        fn traced<U>(minute: &Minute, row: &TracedRow<U>) -> Compensated {
            let mean = minute.mean(row);
            Compensated::of(&mean.unwrap_or_else(|| panic!("{MINUTE_TRACE}: no mean of {:?}", row.kind())))
        }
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
    let spec = start.spec(vec![asleep(30)], at(120), &rows);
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
        reached 120.000 s certified: 23335 accepted steps, 1371 refused attempts; at most 1803460912 bytes of complete links at once
        minute from 0 s: core 310.141788, skin 306.136843, set point 309.783426, sudomotor 3.349842e-3
        minute from 60 s: core 310.141761, skin 306.119886, set point 309.780816, sudomotor 3.353812e-3
    "#]].assert_eq(&report);
}

fn gate(at_ns: u64, gate: Gate) -> BoundaryEvent {
    let id = InputId::new(Digest::of_canonical(&[u8::from(gate == Gate::Open)]));
    BoundaryEvent::new(
        id,
        SimTime::from_ns(anchor_moment().nanoseconds() + at_ns),
        BoundaryInput::Void(gate),
    )
}

fn leaking_packet(body: &CompiledBody, rate: f64) -> ParameterPacket<SyntheticFixture> {
    let mut packet = body_packet_with_the_drive_scale_held(body, finite(rate)).expect("a packet");
    let (key, body) = (ParameterKey::new, Binding::Body);
    let stated = [
        packet.synthetic(
            key("bd.oxygen-leak"),
            body,
            finite::<Rate<Oxygen>>(5.82),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.carbon-dioxide-leak"),
            body,
            finite::<Rate<CarbonDioxide>>(5.39e1),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.nitrogen-gas-leak"),
            body,
            finite::<Rate<NitrogenGas>>(1.73e2),
            LEAK_NOTE,
        ),
        packet.synthetic(
            key("bd.vasopressin-leak"),
            body,
            finite::<Rate<Vasopressin>>(-7e-3),
            LEAK_NOTE,
        ),
    ];
    for stated in stated {
        stated.expect("once");
    }
    packet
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
    let spec = start.spec(events.clone(), end, &rows);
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
        stopped at 24.001 s on EdgeDrift of Of(Vasopressin) over 12.000 s to 24.001 s: changed 2.6950e-2 against 4.8001e-3
        flight recorder from revision 0 to revision 4684; carried on to 61.000 s: 11875 accepted steps, 693 refused attempts
        minute from 0 s: core 310.141783, skin 306.136815, set point 309.783801, sudomotor 3.348134e-3
    "#]].assert_eq(&report);
}
