use core::num::NonZeroU64;
use ng_contract::*;

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;

const EVERY: [&str; 12] = [
    "clock cosine",
    "clock sine",
    "sleep",
    "void",
    "air",
    "radiant",
    "humidity",
    "air speed",
    "pressure",
    "oxygen",
    "carbon dioxide",
    "clothing",
];

const READS: [(&str, f64); 12] = [
    ("clock cosine", 0.25881904510252074),
    ("clock sine", 0.9659258262890683),
    ("sleep", 1.0),
    ("void", 0.0),
    ("air", 301.0),
    ("radiant", 302.0),
    ("humidity", 0.3),
    ("air speed", 4.0),
    ("pressure", 750.0),
    ("oxygen", 0.2),
    ("carbon dioxide", 0.05),
    ("clothing", 0.7),
];

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}
fn slot(local: &'static str) -> RowKind {
    RowKind::Algebraic(LawName { owner: "NS", local }.into())
}
fn event(name: &[u8], ns: u64, payload: BoundaryInput) -> BoundaryEvent {
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(name)),
        SimTime::from_ns(ns),
        payload,
    )
}
fn reads(names: &[&str]) -> Vec<(&'static str, f64)> {
    READS.into_iter().filter(|(n, _)| names.contains(n)).collect()
}

fn room(vs: [f64; 8]) -> Result<BoundaryInput, AdmissionError> {
    Ok(BoundaryInput::Room(Room {
        air: Measure::new(vs[0])?,
        radiant: Measure::new(vs[1])?,
        humidity: Measure::new(vs[2])?,
        air_speed: Measure::new(vs[3])?,
        pressure: Measure::new(vs[4])?,
        oxygen: Measure::new(vs[5])?,
        carbon_dioxide: Measure::new(vs[6])?,
        clothing: Measure::new(vs[7])?,
    }))
}

fn the_day(clock: u64) -> Result<Vec<BoundaryEvent>, AdmissionError> {
    Ok(vec![
        event(
            b"clock",
            0,
            BoundaryInput::Clock(Clock {
                since_midnight_ns: clock,
            }),
        ),
        event(b"sleep", 0, BoundaryInput::Sleep(Sleep::Nrem)),
        event(b"void", 0, BoundaryInput::Void(Gate::Shut)),
        event(b"room", 0, room([301.0, 302.0, 0.3, 4.0, 750.0, 0.2, 0.05, 0.7])?),
    ])
}

struct Bench {
    body: CompiledBody,
    parts: ImageParts,
    identity: RunIdentity,
}
impl Bench {
    fn admitted(
        body: CompiledBody,
        pkt: ParameterPacket<SyntheticFixture>,
        port: BoundaryPort,
    ) -> Result<Self, InitializationFailure> {
        Self::admitted_at(body, pkt, port, SimTime::from_ns(0))
    }
    fn admitted_at(
        body: CompiledBody,
        pkt: ParameterPacket<SyntheticFixture>,
        port: BoundaryPort,
        moment: SimTime,
    ) -> Result<Self, InitializationFailure> {
        let sys = body.initialization(body.bind(pkt)?, port, InitializationRequest::at(moment))?;
        let ws = sys.workspace();
        let rev = sys.admit(
            ws,
            MethodHistory::new(Digest::of_canonical(b"day inputs test"), moment, Vec::new()),
        )?;
        let res = DeclaredResolution::new(
            Digest::of_canonical(b"day inputs test"),
            NonZeroU64::MIN,
            4,
            ArithmeticProfile::contract_v1(),
            StageScheme::backward_euler_doubled(),
            ErrorScales::uniform(Measure::new(1.0)?, Measure::new(0.0)?)?,
        );
        let identity = RunIdentity::new(body.model_hash(), rev.packet_hash(), Seed::new([1, 2, 3, 4]), res);
        Ok(Self {
            body,
            parts: rev.into_parts(),
            identity,
        })
    }
    fn problem(&self) -> CoupledProblem<'_> {
        let p = &self.parts;
        let acc = AcceptedStateView::new(p.time, &p.state, &p.continuation, &p.dense);
        CoupledProblem::new(
            &self.body,
            p.parameters(),
            &self.identity,
            acc,
            Digest::of_canonical(b"base"),
        )
    }
    fn ticket(&self, span_ns: u64) -> Result<StepTicket, TrialFailure> {
        let mut issued = None;
        let refused = self
            .parts
            .pending
            .attempt(&self.problem(), Attempt::First { span_ns }, |t| {
                issued = Some(t.clone());
                Err::<(VerifiedStep, ()), _>(t.mismatch().into())
            });
        match (issued, refused) {
            (Some(t), _) => Ok(t),
            (None, Err(f)) => Err(f),
            (None, Ok(_)) => panic!(),
        }
    }
    fn read(&self) -> Vec<(&'static str, f64)> {
        let (prob, t) = (self.problem(), self.ticket(SECOND).unwrap());
        let mut ws = prob.workspace();
        ws.unknowns_mut().fill(0.0);
        ws.derivative_mut().fill(0.0);
        let stg = prob.evaluate(&ws.point(t.at(0).unwrap())).unwrap();
        self.body
            .rows()
            .iter()
            .map(|r| match r.kind() {
                RowKind::Algebraic(s) => s.law.local,
                _ => "",
            })
            .zip(stg.residuals().iter().map(|r| -r))
            .collect()
    }
}

macro_rules! follows {
    ($reads:ident, $laws:ident, $gain:ident, $wave:ident, $(($name:literal, $unit:ty, |$k:ident| $read:expr)),+) => {
        $(
            if $reads.contains(&$name) {
                let sl = $laws.algebraic::<$unit>($name, Admissible::finite());
                let res = $laws.kernel(|mut $k| {
                    let (v, g, now) = ($read, $k.parameter(&$gain), $k.algebraic(&sl));
                    let tgt = $k.scale(v, g);
                    let r = $k.subtract(now, tgt);
                    $k.finish(r, $laws.every_mode(), $wave)
                });
                $laws.residual(&sl, res);
            }
        )+
    };
}

fn reading(rds: &[&str]) -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    map.site::<TissueSite>("body", at()?);
    assemble(Schema::new(map.finish()?)?, |mut b| {
        let (mut laws, _) = b.nervous()?.parts();
        let gain = laws.parameter::<Dimensionless>(ParameterKey::new("ns.gain"), Admissible::positive());
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let plain = laws.algebraic::<Dimensionless>("plain", Admissible::finite());
        let res = laws.kernel(|mut k| {
            let (now, g) = (k.algebraic(&plain), k.parameter(&gain));
            let r = k.subtract(now, g);
            k.finish(r, laws.every_mode(), wave)
        });
        laws.residual(&plain, res);
        follows!(
            rds,
            laws,
            gain,
            wave,
            ("clock cosine", Dimensionless, |k| k.clock().0),
            ("clock sine", Dimensionless, |k| k.clock().1),
            ("sleep", Dimensionless, |k| k.asleep()),
            ("void", Dimensionless, |k| k.voiding()),
            ("air", Temperature, |k| k.room_air()),
            ("radiant", Temperature, |k| k.room_radiant()),
            ("humidity", Dimensionless, |k| k.room_humidity()),
            ("air speed", Dimensionless, |k| k.room_air_speed()),
            ("pressure", Pressure, |k| k.room_pressure()),
            ("oxygen", Dimensionless, |k| k.inspired_oxygen()),
            ("carbon dioxide", Dimensionless, |k| k.inspired_carbon_dioxide()),
            ("clothing", Dimensionless, |k| k.clothing())
        );
        b.add(laws.finish());
        b.compile()
    })
}

fn packet(starts: &[(&str, f64)]) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut pkt = ParameterPacket::new();
    pkt.synthetic(
        ParameterKey::new("ns.gain"),
        Binding::Body,
        Measure::<Dimensionless>::new(1.0)?,
        "s",
    )?;
    pkt.start(slot("plain"), Measure::<Dimensionless>::new(1.0)?, "s")?;
    for &(rd, v) in starts {
        let l = EVERY.into_iter().find(|&k| k == rd).unwrap();
        match l {
            "air" | "radiant" => pkt.start(slot(l), Measure::<Temperature>::new(v)?, "s")?,
            "pressure" => pkt.start(slot(l), Measure::<Pressure>::new(v)?, "s")?,
            _ => pkt.start(slot(l), Measure::<Dimensionless>::new(v)?, "s")?,
        }
    }
    Ok(pkt)
}

#[test]
fn each_lasting_input_reaches_the_law_that_reads_it() -> Result<(), InitializationFailure> {
    let bx = Bench::admitted(
        reading(&EVERY)?,
        packet(&READS)?,
        BoundaryPort::new(the_day(5 * HOUR)?)?,
    )?;
    let mut exp = vec![("plain", 1.0)];
    exp.extend(READS);
    let mut rd = bx.read();
    rd.sort_by_key(|(n, _)| EVERY.iter().position(|k| k == n));
    exp.sort_by_key(|(n, _)| EVERY.iter().position(|k| k == n));
    assert_eq!(rd, exp);

    let w_day = vec![
        event(b"sleep", 0, BoundaryInput::Sleep(Sleep::Awake)),
        event(b"void", 0, BoundaryInput::Void(Gate::Shut)),
    ];
    let w_bx = Bench::admitted(
        reading(&["sleep", "void"])?,
        packet(&[("sleep", 0.0), ("void", 0.0)])?,
        BoundaryPort::new(w_day)?,
    )?;
    let w_rd = w_bx.read();
    assert!(w_rd.contains(&("sleep", 0.0)) && w_rd.contains(&("void", 0.0)));

    let u_bx = Bench::admitted(reading(&[])?, packet(&[])?, BoundaryPort::new(the_day(0)?)?)?;
    assert_eq!(u_bx.read(), [("plain", 1.0)]);
    Ok(())
}

#[test]
fn admission_refuses_a_body_that_reads_a_lasting_input_the_day_never_states() -> Result<(), AdmissionError> {
    let names = ["sleep", "humidity"];
    let unstated = Some(
        AdmissionError::InputUnstated {
            input: Lasting::Humidity,
        }
        .into(),
    );
    for evs in [
        vec![event(b"sleep", 0, BoundaryInput::Sleep(Sleep::Nrem))],
        vec![
            event(b"sleep", 0, BoundaryInput::Sleep(Sleep::Nrem)),
            event(
                b"room",
                SECOND,
                room([303.0, 304.0, 0.35, 5.0, 745.0, 0.25, 0.06, 0.6])?,
            ),
        ],
    ] {
        assert_eq!(
            Bench::admitted(reading(&names)?, packet(&reads(&names))?, BoundaryPort::new(evs)?).err(),
            unstated
        );
    }
    Ok(())
}

#[test]
fn a_step_never_crosses_a_clock_edge_in_a_body_that_reads_the_clock() -> Result<(), InitializationFailure> {
    let t = 5 * HOUR + 20 * SECOND;
    let bx = Bench::admitted(
        reading(&["clock cosine"])?,
        packet(&reads(&["clock cosine"]))?,
        BoundaryPort::new(the_day(t)?)?,
    )?;
    assert_eq!(bx.ticket(HOUR).unwrap().length_ns(), 40 * SECOND);
    let blind = Bench::admitted(
        reading(&["sleep"])?,
        packet(&reads(&["sleep"]))?,
        BoundaryPort::new(the_day(t)?)?,
    )?;
    assert!(blind.ticket(HOUR).unwrap().length_ns() > 40 * SECOND);
    Ok(())
}

#[test]
fn a_lasting_input_the_day_stated_before_the_anchor_moment_reads_at_it_with_the_clock_moved_on()
-> Result<(), InitializationFailure> {
    let names = ["clock cosine", "clock sine", "sleep", "air", "humidity"];
    let starts = [
        ("clock cosine", 1.0),
        ("clock sine", 0.0),
        ("sleep", 0.0),
        ("air", 305.0),
        ("humidity", 0.45),
    ];
    let mut pkt = packet(&starts)?;
    pkt.day(Day::new(vec![
        event(
            b"clock",
            0,
            BoundaryInput::Clock(Clock {
                since_midnight_ns: 18 * HOUR,
            }),
        ),
        event(b"asleep", 0, BoundaryInput::Sleep(Sleep::Nrem)),
        event(
            b"room",
            0,
            room([303.0, 304.0, 0.35, 5.0, 745.0, 0.25, 0.06, 0.6])?,
        ),
        event(b"awake", HOUR, BoundaryInput::Sleep(Sleep::Awake)),
        event(
            b"warmer",
            2 * HOUR,
            room([305.0, 306.0, 0.45, 6.0, 755.0, 0.15, 0.1, 0.8])?,
        ),
    ])?)?;
    let bx = Bench::admitted_at(
        reading(&names)?,
        pkt,
        BoundaryPort::new(Vec::new())?,
        SimTime::from_ns(6 * HOUR),
    )?;
    let mut rd = bx.read();
    rd.sort_by_key(|(n, _)| EVERY.iter().position(|k| k == n));
    let mut exp = vec![("plain", 1.0)];
    exp.extend(starts);
    assert_eq!(rd, exp);
    Ok(())
}

#[test]
fn bind_refuses_a_day_event_the_body_would_refuse_on_its_port() -> Result<(), AdmissionError> {
    let dr = BoundaryInput::Water(Delivered {
        boundary: "gut water",
        amount: Measure::new(1.0)?,
        ends: SimTime::from_ns(HOUR),
    });
    let mut held = packet(&[])?;
    held.day(Day::new(vec![event(b"drink", 0, dr)])?)?;
    assert_eq!(
        reading(&[])?.bind(held).err(),
        Some(AdmissionError::UnknownBoundary { name: "gut water" })
    );
    Ok(())
}

#[test]
fn compile_refuses_a_law_that_sets_its_row_to_an_input_and_takes_one_that_scales_a_parameter_by_it() {
    let def = |scaled: bool| -> Result<CompiledBody, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        map.site::<TissueSite>("body", at()?);
        assemble(Schema::new(map.finish()?)?, |mut b| {
            let (mut laws, _) = b.nervous()?.parts();
            let gain = laws.parameter::<Dimensionless>(ParameterKey::new("ns.gain"), Admissible::positive());
            let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
            let plain = laws.algebraic::<Dimensionless>("plain", Admissible::finite());
            let r1 = laws.kernel(|mut k| {
                let (now, g) = (k.algebraic(&plain), k.parameter(&gain));
                let r = k.subtract(now, g);
                k.finish(r, laws.every_mode(), wave)
            });
            laws.residual(&plain, r1);
            let fld = laws.algebraic::<Dimensionless>("field", Admissible::finite());
            let r2 = laws.kernel(|mut k| {
                let (cos, _) = k.clock();
                let tgt = if scaled {
                    let g = k.parameter(&gain);
                    k.scale(g, cos)
                } else {
                    cos
                };
                let now = k.algebraic(&fld);
                let r = k.subtract(now, tgt);
                k.finish(r, laws.every_mode(), wave)
            });
            laws.residual(&fld, r2);
            b.add(laws.finish());
            b.compile()
        })
    };
    assert_eq!(
        def(false).err(),
        Some(
            CompileDefect::UnscaledInput {
                law: LawName {
                    owner: "NS",
                    local: "field"
                }
            }
            .into()
        )
    );
    assert!(def(true).is_ok());
}
