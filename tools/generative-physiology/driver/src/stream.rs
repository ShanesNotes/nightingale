use crate::capture::lens_metadata_fields;
use crate::lens::observation_words;
use crate::spec::{RunSpec, hex};
use crate::teacher::{ObservedRun, TeachError};
use ng_validate::arena_body;

#[allow(
    clippy::disallowed_types,
    reason = "loopback sockets belong to the host transport"
)]
mod http;
#[allow(
    clippy::disallowed_types,
    reason = "only the pace controller compares elapsed time to patient time"
)]
mod pace;
use pace::Live;
pub use pace::Pace;

pub fn stream(spec: &RunSpec, port: u16, pace: Pace, wait_for_client: bool) -> Result<(), TeachError> {
    let body = arena_body()?;
    let core = spec.core().build()?;
    let run = ObservedRun::admit(spec, &body, core.as_ref())?;
    let metadata = format!(
        concat!(
            r#"{},"schema":"gp-observations/1","synthetic":true,"run_identity":"{}","lens_digest":"{}","#,
            r#""columns":["channel","collected_ns","available_ns","tag","hi","lo"]"#
        ),
        lens_metadata_fields(&body, spec, &run.lens),
        hex(&run.identity),
        hex(&run.lens.digest()),
    );
    let live = Live::new(metadata, run.start.nanoseconds(), pace, wait_for_client);
    http::serve(port, &live, || {
        run.observe(|time, _, rows| {
            live.publish_at(time.nanoseconds(), rows);
            Ok(())
        })
    })
}

fn frame(event: &str, fields: &str) -> String {
    format!("event: {event}\ndata: {{{fields}}}\n\n")
}

fn observation_frame(time_ns: u64, observation: &ng_observe::Observation) -> String {
    let [channel, collected, available, tag, hi, lo] = observation_words(observation);
    frame(
        "observation",
        &format!(
            r#""time_ns":"{time_ns}","row":["{channel}","{collected}","{available}","{tag}","{hi}","{lo}"]"#
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LensChoice, MemoryCap, Options, Outcome, Table, Teacher, digest_of_words, summary_value};
    use std::fs;

    #[test]
    fn the_observation_callback_visits_every_archived_head_and_seal_including_empty_batches() {
        let spec = RunSpec::parse("gp-run 1\ncore ng-solver cap-ms 10\nend-ms 2200\nevent at-ms 1200 trunk 1000 legs standing\nvariant none\n")
            .unwrap().with_lens(LensChoice::Bedside);
        let out = std::env::temp_dir().join(format!("gp-observation-heads-{}", std::process::id()));
        fs::create_dir(&out).unwrap();
        let options = Options {
            cap: MemoryCap::gb(8),
            source_commit: "unrecorded".into(),
        };
        let Outcome::Complete(path) = Teacher::new(spec.core())
            .unwrap()
            .run(&spec, &options, &out)
            .unwrap()
        else {
            panic!("expected a new capture");
        };
        let summary = fs::read_to_string(path.join("summary.txt")).unwrap();
        let steps = Table::<u64>::read(&path.join("steps.npy")).unwrap();
        fs::remove_dir_all(out).unwrap();
        let body = arena_body().unwrap();
        let core = spec.core().build().unwrap();
        let run = ObservedRun::admit(&spec, &body, core.as_ref()).unwrap();
        let mut expected = vec![(
            run.start.nanoseconds(),
            summary_value(&summary, "first_seal").unwrap().to_owned(),
        )];
        expected.extend(
            steps
                .iter()
                .map(|s| (s[1], hex(&digest_of_words(s[3..7].try_into().unwrap())))),
        );
        let mut seen = Vec::new();
        let mut empty = 0;
        let seal = run
            .observe(|time, seal, rows| {
                seen.push((time.nanoseconds(), hex(&seal)));
                empty += usize::from(rows.is_empty());
                Ok(())
            })
            .unwrap();
        assert!(empty > 0);
        assert_eq!(seen, expected);
        assert_eq!(hex(&seal), summary_value(&summary, "last_seal").unwrap());
    }
}
