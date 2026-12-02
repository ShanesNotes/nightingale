use ng_contract::*;
use ng_record::{Running, Session, Step};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const HELD: f64 = 500.0;
const MEANS: &str = "glossary, Minute trace: \"One mean per whole minute of each row a run names, from the run's \
                     first head, with each accepted step's value held over its length\"";
const FOLDED: &str = "glossary, Minute trace: \"It is folded from each accepted step while the run steps\"";
const DIMENSION: &str = "crates/ng-contract/src/lens.rs, `ChannelSpec::erring`: \"The standard deviation of a \
                         reading, in its row's dimension\"";

fn values(head: AcceptedStateView<'_>, ids: [RowId; 2]) -> [f64; 2] {
    ids.map(|id| f64::from_bits(head.value(id).bits()[0]))
}

fn step_accepted<'m>(session: Session<'m, Running>) -> Session<'m, Running> {
    let mut step = session.step();
    loop {
        match step {
            Step::Accepted(next, _) => return next,
            Step::Refused(retrying) => step = retrying.retry(),
            Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
        }
    }
}

#[test]
fn a_row_held_constant_has_that_constant_as_each_whole_minutes_mean_whatever_the_steps_length() {
    let lumen = || Measure::<Water>::new(HELD).expect("finite");
    let held = Compensated::of(&lumen()).bits()[0];
    let case = TwoReservoirs::delivering([lumen(), lumen()], Vec::new()).expect("case");
    let (body, ids) = (case.body(), case.rows());
    let kinds = ids.map(|id| {
        let row = body.rows().iter().find(|row| row.id() == id);
        row.expect("a lumen").kind()
    });
    let rows = kinds.map(|kind| TracedRow::<Water>::new(body, kind).expect("the lumens are rows of water"));
    for step_s in [2, 7, 90, 150] {
        let core = ReferenceIntegrator::new(step_s * SECOND);
        let mut session = case.admit(&core, &KeepsNothing).expect("admitted");
        let mut trace = MinuteTrace::new(body, &kinds).expect("the lumens are rows");
        let mut heads = vec![session.record().accepted().time().nanoseconds()];
        let mut closed_at = Vec::new();
        trace.see(session.record().accepted());
        while session.record().accepted().time() < SimTime::from_ns(150 * SECOND) {
            session = step_accepted(session);
            let head = session.record().accepted();
            assert!(
                ids.iter().all(|&id| head.value(id).bits()[0] == held),
                "{step_s} s steps: the fixture holds both lumens at {HELD}"
            );
            let before = trace.minutes().len();
            trace.see(head);
            heads.push(head.time().nanoseconds());
            closed_at.extend((before..trace.minutes().len()).map(|_| head.time().nanoseconds()));
        }
        let (first, last) = (heads[0], heads[heads.len() - 1]);
        let starts: Vec<u64> = (0..(last - first) / MINUTE).map(|k| first + k * MINUTE).collect();
        let traced: Vec<u64> = (trace.minutes().iter())
            .map(|minute| minute.start().nanoseconds())
            .collect();
        assert_eq!(traced, starts, "{step_s} s steps: {MEANS}");
        let ends_at = |start: &u64| heads.iter().find(|&&time| time >= start + MINUTE).copied();
        assert_eq!(
            closed_at.iter().map(|&time| Some(time)).collect::<Vec<_>>(),
            starts.iter().map(ends_at).collect::<Vec<_>>(),
            "{step_s} s steps: {FOLDED}, so each minute is handed back at the first head at or past its end"
        );
        for minute in trace.minutes() {
            for row in &rows {
                let mean = minute.mean(row).expect("a traced row");
                assert_eq!(
                    Compensated::of(&mean).bits()[0],
                    held,
                    "{step_s} s steps, the minute from {} s: {MEANS}; a row held at {HELD} over the whole minute \
                     has {HELD} as its mean, not {:e}",
                    minute.start().nanoseconds() / SECOND,
                    f64::from_bits(Compensated::of(&mean).bits()[0])
                );
            }
        }
    }
}

#[test]
fn a_changing_row_has_as_each_whole_minutes_mean_each_accepted_steps_value_at_its_end_held_over_its_length() {
    let measure = |value: f64| Measure::<Water>::new(value).expect("finite");
    let ramp = Delivery {
        id: b"ramp",
        from: SimTime::from_ns(10 * SECOND),
        to: SimTime::from_ns(250 * SECOND),
        amount: measure(360.0),
    };
    let case = TwoReservoirs::delivering([measure(500.0), measure(400.0)], vec![ramp]).expect("case");
    let (body, ids) = (case.body(), case.rows());
    let kinds = ids.map(|id| {
        let row = body.rows().iter().find(|row| row.id() == id);
        row.expect("a lumen").kind()
    });
    let rows = kinds.map(|kind| TracedRow::<Water>::new(body, kind).expect("the lumens are rows of water"));
    for step_s in [2, 7, 90, 150] {
        let core = ReferenceIntegrator::new(step_s * SECOND);
        let mut session = case.admit(&core, &KeepsNothing).expect("admitted");
        let mut trace = MinuteTrace::new(body, &kinds).expect("the lumens are rows");
        let first = session.record().accepted();
        let mut heads = vec![(first.time().nanoseconds(), values(first, ids))];
        trace.see(first);
        while session.record().accepted().time() < SimTime::from_ns(330 * SECOND) {
            session = step_accepted(session);
            let head = session.record().accepted();
            let now = values(head, ids);
            assert_ne!(
                now,
                heads[heads.len() - 1].1,
                "{step_s} s steps: the fixture changes a lumen at each step"
            );
            heads.push((head.time().nanoseconds(), now));
            trace.see(head);
        }
        let start = heads[0].0;
        let whole = (heads[heads.len() - 1].0 - start) / MINUTE;
        let recomputed: Vec<(u64, [u64; 2])> = (0..whole)
            .map(|k| {
                let (from, to) = (start + k * MINUTE, start + (k + 1) * MINUTE);
                let mut sums = [0.0; 2];
                for step in heads.windows(2) {
                    let (inside_from, inside_to) = (step[0].0.max(from), step[1].0.min(to));
                    if inside_to > inside_from {
                        for (sum, value) in sums.iter_mut().zip(step[1].1) {
                            *sum += value * (inside_to - inside_from) as f64;
                        }
                    }
                }
                (from, sums.map(|sum| (sum / MINUTE as f64).to_bits()))
            })
            .collect();
        let traced: Vec<(u64, [u64; 2])> = (trace.minutes().iter())
            .map(|minute| {
                let mean = |row| Compensated::of(&minute.mean(row).expect("a traced row")).bits()[0];
                (minute.start().nanoseconds(), rows.each_ref().map(mean))
            })
            .collect();
        assert_eq!(
            traced, recomputed,
            "{step_s} s steps: {MEANS}, so each whole minute's mean is the sum over the accepted steps of each \
             step's value at its end times the part of its length inside that minute, over 60 s"
        );
    }
}

#[test]
fn a_lumen_declared_in_another_dimension_than_the_bodys_is_refused_naming_its_kind() {
    let lumen = || Measure::<Water>::new(HELD).expect("finite");
    let case = TwoReservoirs::delivering([lumen(), lumen()], Vec::new()).expect("case");
    let body = case.body();
    for id in case.rows() {
        let row = body.rows().iter().find(|row| row.id() == id);
        let kind = row.expect("a lumen").kind();
        assert!(
            TracedRow::<Water>::new(body, kind).is_ok(),
            "{DIMENSION}: a lumen declared as water is admitted"
        );
        let refused = TracedRow::<Temperature>::new(body, kind).err();
        assert!(
            matches!(refused, Some(DayRunError::RowInAnotherDimension(row)) if row == kind),
            "{DIMENSION}: a lumen declared as a temperature is refused as a row in another dimension, naming its \
             kind, not {refused:?}"
        );
    }
}

#[test]
fn a_trace_asked_for_a_row_the_body_lacks_is_refused_naming_its_kind() {
    let lumen = || Measure::<Water>::new(HELD).expect("finite");
    let case = TwoReservoirs::delivering([lumen(), lumen()], Vec::new()).expect("case");
    let body = case.body();
    let held = body.rows().iter().find(|row| row.id() == case.rows()[0]);
    let held = held.expect("a lumen").kind();
    let lacked = RowKind::Algebraic(Slot {
        law: LawName {
            owner: "MT",
            local: "core_temperature",
        },
        at: Context::Body,
    });
    assert!(
        body.rows().iter().all(|row| row.kind() != lacked),
        "the fixture holds no core temperature"
    );
    let refused = MinuteTrace::new(body, &[held, lacked]).err();
    assert!(
        matches!(refused, Some(DayRunError::MissingRow(row)) if row == lacked),
        "{MEANS}: a trace asked for a row the body lacks is refused naming that row's kind, not {refused:?}"
    );
    let declared = TracedRow::<Temperature>::new(body, lacked).err();
    assert!(
        matches!(declared, Some(DayRunError::MissingRow(row)) if row == lacked),
        "{MEANS}: a declaration of a row the body lacks is refused naming that row's kind, not {declared:?}"
    );
}
