use ng_contract::{
    AdmissionError, AnatomyBuilder, Cardiovascular, ChannelSpec, CompiledBody, Context, LawName, Measure,
    Metabolism, ObservationLens, ObservationSeed, Owner, Position, RowKind, SiteClass, SiteId, Slot,
    VesselSegment,
};
use ng_observe::{Observation, ObservedValue, Observer};
use std::num::NonZeroU64;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LensChoice {
    Arena,
    Bedside,
}

impl FromStr for LensChoice {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "arena" => Ok(Self::Arena),
            "bedside" => Ok(Self::Bedside),
            _ => Err("the lens must be arena or bedside"),
        }
    }
}

impl LensChoice {
    pub fn name(self) -> &'static str {
        match self {
            Self::Arena => "arena",
            Self::Bedside => "bedside",
        }
    }

    pub(crate) fn for_observer(
        self,
        body: &CompiledBody,
        admission: ObservationLens,
    ) -> Result<ObservationLens, AdmissionError> {
        match self {
            Self::Arena => Ok(admission),
            Self::Bedside => bedside_lens(body),
        }
    }
}

pub(crate) fn site<C: SiteClass>(key: &'static str) -> SiteId {
    let origin = || Measure::new(0.0).expect("zero is finite");
    AnatomyBuilder::new()
        .site::<C>(key, Position::new(origin(), origin(), origin()))
        .id()
}

pub(crate) fn heart_rate() -> RowKind {
    RowKind::Algebraic(
        LawName {
            owner: Cardiovascular::CARD,
            local: "rate",
        }
        .into(),
    )
}

pub(crate) fn arterial_pressure() -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName {
            owner: Cardiovascular::CARD,
            local: "blood pressure",
        },
        at: Context::Site(site::<VesselSegment>("systemic arteries")),
    })
}

fn bedside_lens(body: &CompiledBody) -> Result<ObservationLens, AdmissionError> {
    let mut channels = vec![
        ChannelSpec::new("synthetic heart rate", heart_rate()),
        ChannelSpec::new("synthetic arterial line", arterial_pressure()),
    ];
    let core = RowKind::Algebraic(
        LawName {
            owner: Metabolism::CARD,
            local: "core_temperature",
        }
        .into(),
    );
    if body.rows().iter().any(|row| row.kind() == core) {
        channels.push(ChannelSpec::new("synthetic core temperature probe", core));
    }
    body.lens(channels, NonZeroU64::new(10_000_000).expect("a nonzero grid"))
}

pub(crate) fn observer(lens: &ObservationLens) -> Observer<'_> {
    Observer::new(lens, ObservationSeed::new([5; 4]))
}

pub(crate) fn resume_observer<'l>(
    lens: &'l ObservationLens,
    saved: &ng_observe::ObserverCheckpoint,
) -> Result<Observer<'l>, ng_record::ObservationRefusal> {
    Observer::resume(lens, ObservationSeed::new([5; 4]), saved)
}

pub fn observation_words(observation: &Observation) -> [u64; 6] {
    let (tag, [hi, lo]) = match observation.value() {
        ObservedValue::Present(value) => (0, value.bits()),
        ObservedValue::NotCollected => (1, [0, 0]),
        ObservedValue::Pending => (2, [0, 0]),
        ObservedValue::InvalidSignal => (3, [0, 0]),
    };
    [
        observation.channel() as u64,
        observation.collected().nanoseconds(),
        observation.available().nanoseconds(),
        tag,
        hi,
        lo,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunSpec;
    use crate::teacher::ObservedRun;
    use ng_contract::Digest;
    use ng_observe::chained;
    use ng_validate::{arena_body, whole_body};

    #[test]
    fn lens_rows_match_the_observer_digest_for_all_four_tags_and_nonzero_low_limbs() {
        let spec = RunSpec::parse("gp-run 1\ncore ng-solver cap-ms 10\nend-ms 1000\nvariant none\n").unwrap();
        let body = arena_body().unwrap();
        let core = spec.core().build().unwrap();
        let mut run = ObservedRun::admit(&spec, &body, core.as_ref()).unwrap();
        let pressure = arterial_pressure();
        run.lens = body
            .lens(
                vec![
                    ChannelSpec::new("synthetic window", pressure).averaged(NonZeroU64::new(2).unwrap()),
                    ChannelSpec::new("synthetic delay", pressure).delayed(41_000_003),
                    ChannelSpec::new("synthetic delay past clock end", pressure).delayed(u64::MAX),
                ],
                NonZeroU64::new(10_000_000).unwrap(),
            )
            .unwrap();
        let mut digest = Digest::of_canonical(b"synthetic observations");
        let mut tags = [false; 4];
        let mut nonzero_low = false;
        run.observe(|_, _, rows| {
            if !rows.is_empty() {
                let mut bytes = digest.as_bytes().to_vec();
                for observation in rows {
                    let words = observation_words(observation);
                    tags[words[3] as usize] = true;
                    nonzero_low |= words[3] == 0 && f64::from_bits(words[5]) != 0.0;
                    for word in words {
                        bytes.extend_from_slice(&word.to_be_bytes());
                    }
                }
                digest = chained(digest, rows);
                assert_eq!(Digest::of_canonical(&bytes), digest);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(tags, [true; 4]);
        assert!(nonzero_low);
    }

    #[test]
    fn bedside_reads_the_core_temperature_only_on_the_body_that_produces_it() {
        for (body, expected) in [
            (
                arena_body().unwrap(),
                vec![("CV", "rate", "1/s"), ("CV", "blood pressure", "mmHg")],
            ),
            (
                whole_body().unwrap(),
                vec![
                    ("CV", "rate", "1/s"),
                    ("CV", "blood pressure", "mmHg"),
                    ("MT", "core_temperature", "K"),
                ],
            ),
        ] {
            let lens = bedside_lens(&body).unwrap();
            assert_eq!(lens.period_ns(), 10_000_000);
            let channels: Vec<_> = lens
                .channels()
                .iter()
                .map(|ch| {
                    assert!(!ch.integrated());
                    assert_eq!(ch.window(), 1);
                    let RowKind::Algebraic(slot) = body.rows()[ch.row().index()].kind() else {
                        panic!("expected a solved row");
                    };
                    (slot.law.owner, slot.law.local, ch.unit().unwrap().symbol())
                })
                .collect();
            assert_eq!(channels, expected);
        }
    }
}
