use ng_contract::*;
use ng_record::{Running, Session, Step};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const HELD: f64 = 500.0;
const MEANS: &str = "glossary, Minute trace: \"One mean per whole minute of each row a run names, from the run's \
                     first head, with each accepted step's value held over its length\"";
const FOLDED: &str = "glossary, Minute trace: \"It is folded from each accepted step while the run steps\"";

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
            for kind in kinds {
                let mean = minute.mean::<Water>(kind).expect("a traced row");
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
