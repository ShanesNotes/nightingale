mod chance_cores;

use chance_cores::{
    CountsEvaluations, DelaysEveryEvent, DifferencesItsJacobian, DrawsPerEvaluation, DrawsPerStep,
    JittersItsSpan, KeepsItsHistoryAcrossAFiring, LosesItsWayIfResumedAt, ReadingClock, RefusesByHash,
    RefusesEveryLanding, RefusesItsFirstTrial, TracesItsTickets, VerifiesDry,
};
use core::cell::{Cell, RefCell};
use core::num::NonZeroU64;
use ng_contract::*;
use ng_record::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const EVENT_TOLERANCE_NS: u64 = 500 * MILLISECOND;
const ONSET_PER_SECOND: f64 = 0.05;
const ONSET_INTEGRAL: &str = "onset-hazard";
const RETURN_INTEGRAL: &str = "return-hazard";
const SECOND_INTEGRAL: &str = "second-hazard";
const ONSET: &str = "ectopic-beat";
const RETURN: &str = "sinus-return";
const SECOND_STREAM: &str = "second-stream";
const PROBE: LawName = LawName {
    owner: "CV",
    local: "probe",
};
const HEADER: usize = 128;
const RAW_DIGEST: core::ops::Range<usize> = 8..40;

fn at(s: u64) -> SimTime {
    SimTime::from_ns(s * SECOND)
}
fn reference(ns: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(ns)
}
fn clock() -> ReadingClock {
    ReadingClock {
        readings: vec![0, 40, 90, 170, 900, 90_000],
        next: Cell::new(0),
    }
}

fn plan<'c>(clock: &'c ReadingClock, second: &'c dyn CoreFactory) -> ReplayPlan<'c> {
    ReplayPlan {
        clock,
        simulated_per_wall: SECOND,
        chunks: vec![7 * SECOND, 13 * SECOND + 1],
        resume_every: 60,
        chance: Some(ChancePlan {
            second_policy: second,
            reference: &|| ReferenceIntegrator::new(SECOND / 16),
            event_tolerance_ns: EVENT_TOLERANCE_NS,
        }),
    }
}

fn one_step(session: Session<'_, Running>) -> (Session<'_, Running>, StepReceipt) {
    let mut attempt = session.step();
    loop {
        attempt = match attempt {
            Step::Accepted(s, r) => return (s, r),
            Step::Refused(s) => s.retry(),
            Step::Faulted(s) => panic!("{:?}", s.fault()),
        };
    }
}

fn finished(mut session: Session<'_, Running>, end: SimTime) -> (Session<'_, Running>, Vec<Fired>) {
    let mut fired = Vec::new();
    while session.record().accepted().time() < end {
        let (next, r) = one_step(session);
        fired.extend_from_slice(r.fired());
        session = next;
    }
    (session, fired)
}

fn events(case: &dyn ReplayCase, core: &dyn CoupledSolver) -> Vec<Fired> {
    let store = MemoryStore::default();
    finished(case.admit(core, &store).expect("admitted"), case.end()).1
}

fn row(case: &ChanceCase, local: &'static str) -> RowId {
    case.memory(local).expect("declared")
}

fn two_vessels() -> Result<Schema, AdmissionError> {
    let pos = || {
        Ok::<_, AdmissionError>(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", pos()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", pos()?),
        map.site::<VesselSegment>("b", pos()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    Schema::new(map.finish()?)
}

fn holds_a_forcing() -> Result<(CompiledBody, RowId), AdmissionError> {
    let body = assemble(two_vessels()?, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let flow = laws.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, laws.every_mode(), wave)
        });
        laws.transfer_along(&route, flow);
        let scale = laws.parameter(ParameterKey::new("fixture.scale"), Admissible::finite());
        let wobble = laws.forcing(
            "wobble",
            ParameterKey::new("fixture.period"),
            ParameterKey::new("fixture.amplitude"),
        );
        let held = laws.algebraic::<Dimensionless>("held", Admissible::finite());
        let closure = laws.kernel(|mut k| {
            let (seen, sc, fac) = (k.algebraic(&held), k.parameter(&scale), k.forcing(&wobble));
            let tgt = k.scale(sc, fac);
            let res = k.subtract(seen, tgt);
            k.finish(res, laws.every_mode(), wave)
        });
        laws.residual(&held, closure);
        body.add(laws.finish());
        body.compile()
    })?;
    let r = body
        .rows()
        .iter()
        .find(|r| matches!(r.kind(), RowKind::Algebraic(_)))
        .unwrap()
        .id();
    Ok((body, r))
}

#[derive(Clone, Copy, PartialEq)]
enum Reads {
    LogarithmOfTheIntegral,
    TheIntegral,
    TheDraw,
    TheClimb,
}

fn reads_a_reset(reads: Reads) -> Result<(CompiledBody, ParameterPacket<SyntheticFixture>), AdmissionError> {
    let body = assemble(two_vessels()?, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let class = RateClass::new(RateBand::Beat, SECOND)?;
        let flow = laws.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, laws.every_mode(), class)
        });
        laws.transfer_along(&route, flow);
        let intg = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
        let probe = laws.state::<Dimensionless>(PROBE.local, Admissible::finite());
        let pace = laws.parameter(ParameterKey::new("fixture.pace"), Admissible::positive());
        let dice = laws.stream("dice");
        let [before, after] = laws.modes("rhythm", ["before", "after"]);
        let still = |holds| {
            laws.kernel(|mut k| {
                let r = k.zero::<Rate<Dimensionless>>();
                k.finish(r, holds, class)
            })
        };
        let (holds, rests, lo, hi) = match reads {
            Reads::TheClimb => (before.only(), after.only(), 0.0, 0.0),
            _ => (after.only(), before.only(), 1.0, 2.0),
        };
        let (idle_i, idle_p) = (still(after.only()), still(rests));
        let climb = laws.kernel(|mut k| {
            let r = k.parameter(&pace);
            k.finish(r, before.only(), class)
        });
        let rd = laws.kernel(|mut k| {
            let v = k.state(&intg);
            let fac = match reads {
                Reads::LogarithmOfTheIntegral => k.ln(v),
                Reads::TheIntegral | Reads::TheClimb => v,
                Reads::TheDraw => k.draw(&dice),
            };
            let p = k.parameter(&pace);
            let r = k.scale(p, fac);
            k.finish(r, holds, class)
        });
        if reads != Reads::LogarithmOfTheIntegral {
            laws.validity(
                &rd,
                ValidityRange::new(Measure::new(lo)?, Measure::new(hi)?, Basis::Fixture("s"))?,
            );
        }
        laws.memory_rate(&intg, climb);
        laws.memory_rate(&intg, idle_i);
        laws.memory_rate(&probe, rd);
        laws.memory_rate(&probe, idle_p);
        laws.hazard(HazardGuard::new(&intg, &dice, before.to(&after)?));
        body.add(laws.finish());
        body.compile()
    })?;
    let mut pkt = ParameterPacket::new();
    pkt.synthetic(
        ParameterKey::new("fixture.pace"),
        Binding::Body,
        Measure::<Rate<Dimensionless>>::new(1.0)?,
        "s",
    )?;
    for r in body.rows() {
        match r.kind() {
            RowKind::Memory(_) => pkt.start(r.kind(), Measure::<Dimensionless>::new(0.0)?, "s")?,
            _ => pkt.start(r.kind(), Measure::<Water>::new(100.0)?, "s")?,
        }
    }
    pkt.start_mode(
        LawName {
            owner: "CV",
            local: "rhythm",
        },
        "before",
        "s",
    )?;
    Ok((body, pkt))
}

fn resealed(mut bytes: Vec<u8>) -> Checkpoint {
    let raw = Digest::of_canonical(&bytes[RAW_DIGEST.end..]);
    bytes[RAW_DIGEST].copy_from_slice(raw.as_bytes());
    Checkpoint::from_bytes(bytes)
}

fn forged(saved: &Checkpoint, at: usize, value: u64) -> Checkpoint {
    let mut bytes = saved.as_bytes().to_vec();
    bytes[at..at + 8].copy_from_slice(&value.to_be_bytes());
    resealed(bytes)
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

fn late_inputs_match(case_fn: fn() -> Result<ChanceCase, AdmissionError>) {
    let names: [&'static [u8]; 3] = [b"a", b"b", b"c"];
    let mut rng = Random(0x9E37_79B9_7F4A_7C15);
    let (mut same, mut quiet) = (0, 0);
    for round in 0..120 {
        let deliveries = (0..1 + rng.below(3))
            .map(|n| {
                let fr = SECOND + rng.below(40 * SECOND);
                let to = fr + (1 + rng.below(30)) * SECOND;
                Delivery {
                    id: names[n as usize],
                    from: SimTime::from_ns(fr),
                    to: SimTime::from_ns(to),
                    amount: Measure::new((10 * (1 + fr % 50)) as f64).unwrap(),
                }
            })
            .collect();
        let case = case_fn()
            .unwrap()
            .delivering(deliveries)
            .seeded(Seed::new([rng.below(1 << 40), rng.below(1 << 40), 3, 4]))
            .until(at(60));
        let iv = (1 + rng.below(40)) * SECOND / 2;
        let salt = rng.below(u64::MAX);
        let clk = clock();
        let fine = || reference(SECOND);
        let pl = plan(&clk, &fine);
        let tone = case.tone_slot();
        let honest = move || reference(iv);
        let refusing = move || RefusesByHash {
            inner: reference(iv),
            salt,
        };
        let jagged = move || DrawsPerStep {
            interval_ns: iv,
            tone,
            reach: 1.5,
        };
        let factories: [&dyn CoreFactory; 3] = [&honest, &refusing, &jagged];
        match replay_gate(ReplayGate::LateAdmission, &case, factories[round % 3], &pl) {
            Ok(_) => same += 1,
            Err(
                ReplayFailure::NoLateBoundary { .. }
                | ReplayFailure::Faulted { .. }
                | ReplayFailure::MissingEvidence { .. },
            ) => quiet += 1,
            Err(e) => panic!("round {round}: {e:?}"),
        }
    }
    assert!(same > 60 && same + quiet == 120);
}

#[test]
fn a_core_that_draws_per_evaluation_fails_the_extra_evaluation_gate() {
    let case = ChanceCase::ectopy().unwrap();
    let tone = case.tone_slot();
    let clk = clock();
    let fine = || reference(SECOND / 4);
    let cores = move || DrawsPerEvaluation {
        interval_ns: SECOND,
        tone,
        reach: 0.5,
        solves: Cell::new(0),
    };
    assert!(matches!(
        replay_gate(ReplayGate::ExtraEvaluation, &case, &cores, &plan(&clk, &fine)),
        Err(ReplayFailure::Diverged {
            gate: ReplayGate::ExtraEvaluation,
            ..
        })
    ));
}

#[test]
fn a_core_that_draws_per_step_passes_every_bit_gate_and_fails_the_step_policy_gate() {
    let case = ChanceCase::ectopy().unwrap();
    let tone = case.tone_slot();
    let clk = clock();
    let fine = || reference(SECOND / 4);
    let pl = plan(&clk, &fine);
    let cores = move || DrawsPerStep {
        interval_ns: SECOND / 4,
        tone,
        reach: 1.5,
    };
    for g in [
        ReplayGate::Pace,
        ReplayGate::Resume,
        ReplayGate::LateAdmission,
        ReplayGate::Rewind,
        ReplayGate::ExtraEvaluation,
        ReplayGate::NonPerturbation,
    ] {
        assert!(replay_gate(g, &case, &cores, &pl).is_ok());
    }
    assert!(matches!(
        replay_gate(ReplayGate::StepPolicy, &case, &cores, &pl),
        Err(ReplayFailure::EventMoved { .. })
    ));
}

#[test]
fn a_core_that_delays_every_event_alike_fails_against_a_reference_policy() {
    let case = ChanceCase::ectopy().unwrap();
    let tone = case.tone_slot();
    let clk = clock();
    let delayed = move |iv| DelaysEveryEvent {
        interval_ns: iv,
        tone,
        by: 0.5,
        from: at(0),
    };
    let sec = move || delayed(SECOND / 16);
    let pl = plan(&clk, &sec);
    assert!(matches!(
        replay_gate(ReplayGate::StepPolicy, &case, &move || delayed(SECOND / 4), &pl),
        Err(ReplayFailure::EventMoved { .. })
    ));
    assert!(matches!(
        replay_gate(ReplayGate::StepPolicy, &case, &|| reference(SECOND), &pl),
        Err(ReplayFailure::EventMoved { .. })
    ));
}

#[test]
fn a_core_that_refuses_every_landing_faults_and_publishes_nothing_past_the_crossing() {
    let store = MemoryStore::default();
    let case = ChanceCase::ectopy().unwrap();
    let honest = events(&case, &reference(SECOND));
    let core = RefusesEveryLanding {
        inner: reference(SECOND),
        interval_ns: SECOND,
    };
    let mut s = case.admit(&core, &store).unwrap();
    loop {
        let mut att = s.step();
        s = loop {
            att = match att {
                Step::Accepted(nx, _) => break nx,
                Step::Refused(rf) => rf.retry(),
                Step::Faulted(st) => {
                    assert_eq!(st.fault().kind(), EngineFaultKind::NoAdmissibleStep);
                    assert!(st.record().accepted().time() < honest[0].at());
                    return;
                }
            };
        };
        assert!(s.record().accepted().time() < case.end());
    }
}

#[test]
fn a_core_that_keeps_its_history_across_a_firing_is_a_method_mismatch() {
    let store = MemoryStore::default();
    let case = ChanceCase::ectopy().unwrap().delivering(Vec::new());
    let cr_kh = KeepsItsHistoryAcrossAFiring { interval_ns: SECOND };
    let mut s = case.admit(&cr_kh, &store).unwrap();
    loop {
        let mut att = s.step();
        s = loop {
            att = match att {
                Step::Accepted(nx, _) => break nx,
                Step::Refused(rf) => rf.retry(),
                Step::Faulted(st) => {
                    assert_eq!(st.fault().kind(), EngineFaultKind::MethodMismatch);
                    return;
                }
            };
        };
        assert!(s.record().accepted().time() < case.end());
    }
}

#[test]
fn stream_ordinals_draws_resets_and_excursions_tables() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let (cr1, cr_q) = (reference(SECOND), reference(SECOND / 4));
    let ectopy = ChanceCase::ectopy().unwrap();
    let fired = events(&ectopy, &cr1);
    let ords = |l: &str| {
        fired
            .iter()
            .filter(|e| e.stream().local == l)
            .map(Fired::ordinal)
            .collect::<Vec<_>>()
    };
    let (on_o, ret_o) = (ords(ONSET), ords(RETURN));
    assert!(
        on_o.len() >= 2
            && on_o == (0..on_o.len() as u64).collect::<Vec<_>>()
            && ret_o == (0..ret_o.len() as u64).collect::<Vec<_>>()
    );
    let mut draws: Vec<_> = fired.iter().map(|e| e.threshold().bits()).collect();
    let n_dr = draws.len();
    draws.sort_unstable();
    draws.dedup();
    assert!(n_dr >= 4 && draws.len() == n_dr);

    let (on_r, ret_r) = (row(&ectopy, ONSET_INTEGRAL), row(&ectopy, RETURN_INTEGRAL));
    let mut s = ectopy.admit(&cr1, &store).unwrap();
    let mut idle = ret_r;
    let (mut moved, mut held_cnt) = (0, 0);
    while s.record().accepted().time() < ectopy.end() {
        let b4 = s.record().accepted().value(idle).bits();
        let (nx, r) = one_step(s);
        s = nx;
        match r.fired().first() {
            None => {
                assert_eq!(s.record().accepted().value(idle).bits(), b4);
                held_cnt += 1;
            }
            Some(ev) => {
                idle = if ev.entered().value == "sinus" {
                    ret_r
                } else {
                    on_r
                };
                moved += 1;
            }
        }
    }
    assert!(moved >= 2 && held_cnt >= 20);

    let rc24 = ChanceCase::racing().unwrap().until(at(2_400));
    let is_overdue = |p: &[Fired]| {
        p[0].entered().value == "sinus"
            && p[1].stream().local == SECOND_STREAM
            && p[1].at().nanoseconds() - p[0].at().nanoseconds() <= MILLISECOND
    };
    assert!(events(&rc24, &reference(SECOND)).windows(2).any(is_overdue));

    let rc_quiet = ChanceCase::racing()
        .unwrap()
        .delivering(Vec::new())
        .until(at(2_400));
    let mut sr = rc_quiet.admit(&cr1, &store).unwrap();
    let mut rfired = Vec::new();
    while sr.record().accepted().time() < rc_quiet.end() {
        let b4 = sr.record().accepted().time().nanoseconds();
        let (nx, r) = one_step(sr);
        sr = nx;
        if r.fired().is_empty() {
            assert_eq!(sr.record().accepted().time().nanoseconds() - b4, SECOND);
        }
        rfired.extend_from_slice(r.fired());
    }
    assert!(rfired.windows(2).any(is_overdue));

    let ec_f = events(
        &ChanceCase::echoing().unwrap().until(at(2_400)),
        &reference(SECOND),
    );
    let mut echoes = 0;
    for p in ec_f.windows(2) {
        let dt = p[1].at().nanoseconds() - p[0].at().nanoseconds();
        if p[0].stream().local == ONSET && p[1].stream().local == SECOND_STREAM && dt <= MILLISECOND {
            assert!(dt > 0);
            echoes += 1;
        }
    }
    assert!(echoes > 0);

    let (ln_b, ln_p) = reads_a_reset(Reads::LogarithmOfTheIntegral)?;
    let mut sln = admit_fixture(&ln_b, ln_p, BoundaryPort::new(Vec::new())?, &cr1, &store)?;
    'ln_loop: loop {
        let mut att = sln.step();
        sln = loop {
            att = match att {
                Step::Accepted(nx, r) => {
                    assert!(r.fired().is_empty());
                    break nx;
                }
                Step::Refused(rf) => rf.retry(),
                Step::Faulted(st) => {
                    assert_eq!(st.fault().kind(), EngineFaultKind::NoAdmissibleStep);
                    let Some(NumericalRefusal::TrialDomain { source }) = st.fault().last_refusal() else {
                        panic!()
                    };
                    assert_eq!(
                        ln_b.refusal_sources()[source.index()],
                        RefusalSource::LogarithmArgument { law: PROBE }
                    );
                    break 'ln_loop;
                }
            };
        };
    }

    let first_exc = |rds: Reads| -> Result<(ValidityExcursion, Fired), InitializationFailure> {
        let (b, p) = reads_a_reset(rds)?;
        let mut sx = admit_fixture(&b, p, BoundaryPort::new(Vec::new())?, &cr1, &store)?;
        loop {
            let (nx, r) = one_step(sx);
            sx = nx;
            let Some(ev) = r.fired().first() else {
                assert!(r.excursions().is_empty());
                continue;
            };
            let exc = r.excursions().first().unwrap();
            assert_eq!(
                (exc.law(), exc.side(), exc.at()),
                (PROBE, ExcursionSide::Below, ev.at())
            );
            return Ok((*exc, *ev));
        }
    };
    assert_eq!(
        first_exc(Reads::TheIntegral)?.0.value().bits(),
        Compensated::ZERO.bits()
    );
    let (dr_exc, dr_ev) = first_exc(Reads::TheDraw)?;
    assert!(
        (f64::from_bits(dr_exc.value().bits()[0]) - exp(-f64::from_bits(dr_ev.threshold().bits()[0]))).abs()
            > 1e-9
    );

    let (cl_b, cl_p) = reads_a_reset(Reads::TheClimb)?;
    let mut scl = admit_fixture(&cl_b, cl_p, BoundaryPort::new(Vec::new())?, &cr1, &store)?;
    loop {
        let (nx, r) = one_step(scl);
        scl = nx;
        if let Some(ev) = r.fired().first() {
            let [exc] = r.excursions() else { panic!() };
            assert_eq!(
                (exc.law(), exc.side(), exc.at()),
                (PROBE, ExcursionSide::Above, ev.at())
            );
            assert!(ev.threshold().at_most(exc.value()));
            break;
        }
    }

    let rlx = ChanceCase::relaxing().unwrap();
    let rlx_i = row(&rlx, ONSET_INTEGRAL);
    let mut srlx = rlx.admit(&cr_q, &store).unwrap();
    let (mut last_v, mut flat_cnt) = (Compensated::ZERO, 0);
    while srlx.record().accepted().time() < rlx.end() {
        let (nx, r) = one_step(srlx);
        srlx = nx;
        let now = srlx.record().accepted().value(rlx_i);
        if r.fired().is_empty() {
            assert!(last_v.at_most(now));
            flat_cnt += u32::from(now.bits() == last_v.bits() && now.bits() != Compensated::ZERO.bits());
        }
        last_v = now;
    }
    assert!(flat_cnt > 0);

    let mut s_lim = ectopy.admit(&cr1, &store).unwrap();
    loop {
        let (nx, r) = one_step(s_lim);
        s_lim = nx;
        if !r.fired().is_empty() {
            let acc = s_lim.record().accepted();
            assert_eq!(acc.value(on_r).bits(), Compensated::ZERO.bits());
            assert!(
                !acc.last_segment()
                    .sample(on_r, acc.time())
                    .unwrap()
                    .at_most(Compensated::ZERO)
            );
            break;
        }
    }

    let mut raced_cnt = 0;
    for sd in 0..64 {
        let c = ChanceCase::racing()
            .unwrap()
            .delivering(Vec::new())
            .seeded(Seed::new([sd, 1, 2, 3]))
            .until(at(120));
        let coarse = reference(16 * SECOND).with_floor(NonZeroU64::new(300 * SECOND).unwrap());
        let Some(loser) = events(&c, &reference(SECOND))
            .into_iter()
            .find(|e| e.stream().local == SECOND_STREAM)
        else {
            continue;
        };
        if loser.ordinal() != 0 {
            continue;
        }
        let sec_r = row(&c, SECOND_INTEGRAL);
        let mut sc = c.admit(&coarse, &store).unwrap();
        let mut lost = false;
        while sc.record().accepted().time() < c.end() {
            let (nx, r) = one_step(sc);
            sc = nx;
            assert!(r.fired().len() <= 1);
            let Some(ev) = r.fired().first() else { continue };
            if lost && ev.stream().local == SECOND_STREAM {
                assert_eq!(
                    (ev.ordinal(), ev.threshold().bits()),
                    (0, loser.threshold().bits())
                );
                raced_cnt += 1;
                break;
            }
            lost = lost
                || (ev.stream().local == ONSET
                    && loser.threshold().at_most(sc.record().accepted().value(sec_r)));
            if !lost {
                break;
            }
        }
    }
    assert!(raced_cnt > 0);

    let mut fence_found = 0;
    for sd in 0..400 {
        let base = ChanceCase::ectopy().unwrap();
        let tone = base.tone_slot();
        let stp = at(5 + sd % 40);
        let d = Delivery {
            id: b"in",
            from: stp,
            to: at(100),
            amount: Measure::new(10.0).unwrap(),
        };
        let c = base.delivering(vec![d]).seeded(Seed::new([sd, 1, 2, 3]));
        let cr_dps = DrawsPerStep {
            interval_ns: 8 * SECOND,
            tone,
            reach: 1.5,
        };
        let mut sf = c.admit(&cr_dps, &store).unwrap();
        while sf.record().accepted().time() < stp {
            let (nx, r) = one_step(sf);
            sf = nx;
            let (hd, earl) = (sf.record().accepted().time(), sf.record().earliest_stamp());
            if hd < stp && earl == stp {
                assert!(!r.fired().is_empty());
                fence_found += 1;
                let late = BoundaryEvent::new(
                    InputId::new(Digest::of_canonical(b"b")),
                    SimTime::from_ns(hd.nanoseconds() + 1),
                    BoundaryInput::Water(WaterDelivery {
                        boundary: "exterior",
                        amount: Measure::new(1.0).unwrap(),
                        ends: at(100),
                    }),
                );
                assert!(matches!(
                    sf.enqueue(AuthorizedInput::from_command_receipt(
                        Digest::of_canonical(b"c"),
                        late
                    )),
                    Err(AdmissionError::EventBeforeFence { .. })
                ));
                break;
            }
        }
    }
    assert!(fence_found > 0);

    let (land64, fine8) = (
        events(&ectopy, &reference(64 * SECOND)),
        events(&ectopy, &reference(SECOND / 8)),
    );
    assert!(!land64.is_empty());
    for (a, b) in land64.iter().zip(&fine8) {
        assert_eq!((a.stream(), a.ordinal()), (b.stream(), b.ordinal()));
        assert_ne!(a.at().nanoseconds() % (64 * SECOND), 0);
    }

    let mut cmp_ev = 0;
    for w in 0..24 {
        let sd = Seed::new([w, 5, 6, 7]);
        let (lone, sh) = (
            events(&ChanceCase::ectopy().unwrap().seeded(sd), &reference(SECOND)),
            events(&ChanceCase::ectopy_and_bystander().unwrap().seeded(sd), &cr1),
        );
        let upto = sh
            .iter()
            .position(|e| e.stream().local == "bystander-stream")
            .unwrap_or(sh.len());
        assert_eq!(lone[..upto], sh[..upto]);
        cmp_ev += upto;
    }
    assert!(cmp_ev >= 24);

    let rlx_w = ChanceCase::relaxing_within(ValidityRange::new(
        Measure::new(0.0)?,
        Measure::new(1.0)?,
        Basis::Fixture("s"),
    )?)?;
    let mut srw = rlx_w.admit(&cr_q, &store)?;
    let mut below = 0;
    while srw.record().accepted().time() < rlx_w.end() {
        let (nx, r) = one_step(srw);
        srw = nx;
        below += r
            .excursions()
            .iter()
            .filter(|e| e.side() == ExcursionSide::Below)
            .count();
    }
    assert!(below > 0);

    for cf in [ChanceCase::ectopy, ChanceCase::relaxing] {
        let dc = DifferencesItsJacobian {
            inner: reference(SECOND / 4),
            compared: Cell::new(0),
        };
        assert!(events(&cf()?, &dc).len() >= 2 && dc.compared.get() > 100);
    }

    let mut sdg = ectopy.admit(&cr1, &store)?;
    let dg0 = sdg.record().digests();
    let mut fc = 0;
    while fc < 2 {
        let (nx, r) = one_step(sdg);
        sdg = nx;
        fc += r.fired().len();
        if fc == 1 {
            assert_ne!(sdg.record().digests().modes, dg0.modes);
        }
    }
    assert!(sdg.record().digests().modes == dg0.modes && sdg.record().digests().streams != dg0.streams);

    let (lone12, sh12) = (
        events(&ChanceCase::ectopy()?.until(at(1_200)), &reference(SECOND)),
        events(&ChanceCase::racing()?.until(at(1_200)), &reference(SECOND)),
    );
    let mut dr_cmp = 0;
    for ev in sh12.iter().filter(|e| e.stream().local != SECOND_STREAM) {
        if let Some(kn) = lone12
            .iter()
            .find(|k| k.stream() == ev.stream() && k.ordinal() == ev.ordinal())
        {
            assert_eq!(kn.threshold().bits(), ev.threshold().bits());
            dr_cmp += 1;
        }
    }
    assert!(dr_cmp >= 4 && lone12 != sh12);
    assert_ne!(
        fired,
        events(
            &ChanceCase::ectopy()?.seeded(Seed::new([9, 9, 9, 9])),
            &reference(SECOND)
        )
    );
    Ok(())
}

#[test]
fn chance_replay_gates_checkpoints_and_forcing_admission_tables() -> Result<(), InitializationFailure> {
    let store = MemoryStore::default();
    let (cr1, cr1000) = (reference(SECOND), reference(1_000 * SECOND));
    let ectopy = ChanceCase::ectopy()?;
    let tone = ectopy.tone_slot();
    let clk = clock();
    let fine = || reference(SECOND / 4);
    let pl = plan(&clk, &fine);

    let ev_ex = replay_gate(
        ReplayGate::ExtraEvaluation,
        &ectopy,
        &|| CountsEvaluations {
            inner: reference(SECOND),
            evaluations: Cell::new(0),
        },
        &pl,
    )
    .unwrap();
    assert!(!ev_ex.fired().is_empty() && ev_ex.runs()[0].streams == ev_ex.runs()[1].streams);

    let ev_sp = replay_gate(ReplayGate::StepPolicy, &ectopy, &|| reference(SECOND), &pl).unwrap();
    assert!(ev_sp.fired().len() >= 2 && ev_sp.tolerance_ns() == Some(EVENT_TOLERANCE_NS));

    assert!(
        replay_gates(
            &ectopy,
            &|| JittersItsSpan {
                inner: reference(SECOND / 2),
                spread_ns: SECOND / 4
            },
            &plan(&clock(), &fine)
        )
        .is_ok()
    );

    let last16 = events(&ectopy, &reference(SECOND / 16))
        .last()
        .unwrap()
        .at()
        .nanoseconds();
    let stalled = ChanceCase::ectopy()?.until(SimTime::from_ns(last16 + 5 * SECOND));
    assert!(matches!(
        replay_gate(
            ReplayGate::StepPolicy,
            &stalled,
            &move || DelaysEveryEvent {
                interval_ns: SECOND / 8,
                tone,
                by: 1.0,
                from: SimTime::from_ns(last16 - SECOND)
            },
            &pl
        ),
        Err(ReplayFailure::EventsDiffer { .. })
    ));

    let long_f = events(&ChanceCase::ectopy()?.until(at(2_400)), &reference(SECOND / 16));
    let wait_p = long_f
        .windows(2)
        .find(|p| {
            p[0].entered().value == "sinus"
                && p[1].at().nanoseconds() - p[0].at().nanoseconds() >= 16 * SECOND
        })
        .unwrap();
    let hurried = ChanceCase::ectopy()?.until(SimTime::from_ns(wait_p[1].at().nanoseconds() - 2 * SECOND));
    let from_h = SimTime::from_ns(wait_p[0].at().nanoseconds() + SECOND);
    assert!(matches!(
        replay_gate(
            ReplayGate::StepPolicy,
            &hurried,
            &move || DelaysEveryEvent {
                interval_ns: SECOND / 8,
                tone,
                by: -1.0,
                from: from_h
            },
            &pl
        ),
        Err(ReplayFailure::EventsDiffer { .. })
    ));

    let two_r = ChanceCase::two_rhythms()?
        .delivering(Vec::new())
        .seeded(Seed::new([37, 8, 9, 10]));
    let ord_of = |l: &[Fired]| l.iter().map(|e| (e.stream(), e.ordinal())).collect::<Vec<_>>();
    assert_ne!(
        ord_of(&events(&two_r, &reference(SECOND))),
        ord_of(&events(&two_r, &reference(SECOND / 16)))
    );
    assert!(replay_gate(ReplayGate::StepPolicy, &two_r, &|| reference(SECOND), &pl).is_ok());

    let c64 = reference(64 * SECOND);
    let fl_ns = c64.resolution().minimum_interval_ns().get() as f64;
    let mut swapped = 0;
    for w in 0..64 {
        let c = ChanceCase::two_rhythms()?
            .steady()
            .delivering(Vec::new())
            .until(at(64))
            .seeded(Seed::new([w, 11, 12, 13]));
        let fd = events(&c, &c64);
        let f_st = |st: &str| fd.iter().find(|e| e.stream().local == st && e.ordinal() == 0);
        let (r1, r2) = (f_st("ectopic-beat"), f_st("second-there"));
        for ev in [r1, r2].into_iter().flatten() {
            let truth = f64::from_bits(ev.threshold().bits()[0]) / ONSET_PER_SECOND * SECOND as f64;
            assert!((ev.at().nanoseconds() as f64 - truth).abs() <= fl_ns + 1.0);
        }
        if let (Some(a), Some(b)) = (r1, r2) {
            swapped += usize::from(b.at() < a.at());
        }
    }
    assert!(swapped >= 8);

    let strad = ChanceCase::ectopy()?.until(SimTime::from_ns(last16 - SECOND / 8));
    assert_eq!(
        events(&strad, &reference(SECOND)).len(),
        events(&strad, &reference(SECOND / 16)).len() + 1
    );
    for dist in [EVENT_TOLERANCE_NS, u64::MAX] {
        let mut p2 = plan(&clk, &fine);
        p2.chance.as_mut().unwrap().event_tolerance_ns = dist;
        assert!(replay_gate(ReplayGate::StepPolicy, &strad, &|| reference(SECOND), &p2).is_ok());
    }

    let same_f = || reference(SECOND);
    assert_eq!(
        replay_gate(ReplayGate::StepPolicy, &ectopy, &same_f, &plan(&clk, &same_f)).err(),
        Some(ReplayFailure::MissingEvidence {
            gate: ReplayGate::StepPolicy
        })
    );
    assert_eq!(
        replay_gate(
            ReplayGate::StepPolicy,
            &ectopy,
            &|| reference(SECOND),
            &ReplayPlan {
                chance: None,
                ..plan(&clk, &fine)
            }
        )
        .err(),
        Some(ReplayFailure::MissingEvidence {
            gate: ReplayGate::StepPolicy
        })
    );
    let short1 = ChanceCase::ectopy()?.until(at(1));
    for g in [
        ReplayGate::Pace,
        ReplayGate::Resume,
        ReplayGate::LateAdmission,
        ReplayGate::Rewind,
        ReplayGate::ExtraEvaluation,
        ReplayGate::StepPolicy,
        ReplayGate::NonPerturbation,
    ] {
        assert_eq!(
            replay_gate(g, &short1, &fine, &plan(&clock(), &fine)).err(),
            Some(ReplayFailure::MissingEvidence { gate: g })
        );
    }

    let tr_core = || TracesItsTickets {
        inner: RefusesByHash {
            inner: reference(64 * SECOND),
            salt: 7,
        },
        trace: RefCell::new(Vec::new()),
    };
    let seeded_ec = |w| ChanceCase::ectopy().unwrap().seeded(Seed::new([w, 2, 3, 4]));
    let first_t = |w| {
        events(&seeded_ec(w).delivering(Vec::new()), &tr_core())[0]
            .at()
            .nanoseconds()
    };
    let w_pick = (0..64)
        .find(|&w| (20 * SECOND..60 * SECOND).contains(&first_t(w)))
        .unwrap();
    let cross_t = first_t(w_pick);
    let mut ref_cnt = 0;
    for stp in [cross_t - 5 * SECOND, cross_t + 5 * SECOND] {
        let d = Delivery {
            id: b"s",
            from: SimTime::from_ns(stp),
            to: at(100),
            amount: Measure::new(10.0)?,
        };
        let c = seeded_ec(w_pick).delivering(vec![d]).until(at(120));
        let wh = tr_core();
        let mut s_wh = c.admit_withheld(&wh, &store).unwrap();
        let mut arr = None;
        while s_wh.record().accepted().time() < c.end() {
            (s_wh, _) = one_step(s_wh);
            if s_wh.record().earliest_stamp() <= SimTime::from_ns(stp) {
                arr = Some(s_wh.record().revision());
            }
        }
        let arr = arr.unwrap();
        let run_tr = |cr: &TracesItsTickets, known: bool| {
            let mut sx = if known {
                c.admit(cr, &store)
            } else {
                c.admit_withheld(cr, &store)
            }
            .unwrap();
            let mut rows = Vec::new();
            while sx.record().accepted().time() < c.end() {
                if !known && sx.record().revision() == arr {
                    let ev = c.events().unwrap().remove(0);
                    sx.enqueue(AuthorizedInput::from_command_receipt(
                        Digest::of_canonical(b"c"),
                        ev,
                    ))
                    .unwrap();
                }
                (sx, _) = one_step(sx);
                rows.push((sx.record().accepted().time(), sx.record().seal()));
            }
            (rows, sx.record().digests())
        };
        let (kc, lc) = (tr_core(), tr_core());
        assert_eq!(run_tr(&kc, true), run_tr(&lc, false));
        assert_eq!(*kc.trace.borrow(), *lc.trace.borrow());
        ref_cnt += kc.trace.borrow().iter().filter(|t| t.2 > 0).count();
    }
    assert!(ref_cnt > 0);

    let ec_nodel = ChanceCase::ectopy()?.delivering(Vec::new());
    let mut s_res = ec_nodel.admit(&cr1, &store).unwrap();
    let pre_fire = loop {
        let h = s_res.record().accepted().time();
        let (nx, r) = one_step(s_res);
        s_res = nx;
        if !r.fired().is_empty() {
            break h;
        }
    };
    assert!(pre_fire > at(1));
    assert!(matches!(
        replay_gate(
            ReplayGate::Resume,
            &ec_nodel,
            &move || LosesItsWayIfResumedAt {
                inner: reference(SECOND),
                head: pre_fire,
                first: Cell::new(true)
            },
            &ReplayPlan {
                resume_every: u64::MAX,
                ..plan(&clk, &fine)
            }
        ),
        Err(ReplayFailure::Faulted { .. })
    ));

    let saved = s_res.checkpoint().unwrap();
    let id = s_res.record().identity().clone();
    let body = ec_nodel.body();
    let amts = body
        .rows()
        .iter()
        .filter(|r| matches!(r.kind(), RowKind::Amount { .. }))
        .count();
    let mems = body
        .rows()
        .iter()
        .filter(|r| matches!(r.kind(), RowKind::Memory(_)))
        .count();
    let algs = body.rows().len() - amts - mems;
    let modes_pos = HEADER
        + 8
        + (8 + "ng-contract image 1".len())
        + 8
        + ((8 + 16 * amts) + (8 + 8 * mems) + (8 + 8 * algs))
        + 8;
    let ords_pos = modes_pos + 16;
    let flag_pos = ords_pos + 16;
    for (pl_i, val, exp_e) in [
        (modes_pos, 99, CheckpointError::Malformed),
        (modes_pos, 1, CheckpointError::SealMismatch),
        (ords_pos, 55, CheckpointError::SealMismatch),
        (flag_pos, 0, CheckpointError::SealMismatch),
        (flag_pos, 2, CheckpointError::Malformed),
    ] {
        assert_eq!(
            Session::resume(&forged(&saved, pl_i, val), &id, body, &cr1, &store).err(),
            Some(exp_e)
        );
    }
    let bm_pos = HEADER + u64::from_be_bytes(*saved.as_bytes()[HEADER..].first_chunk().unwrap()) as usize;
    assert!(matches!(
        Session::resume(&forged(&saved, bm_pos, 0), &id, body, &cr1, &store).err(),
        Some(CheckpointError::HistoryAltered { .. })
    ));
    let mut sh_b = saved.as_bytes().to_vec();
    sh_b.drain(ords_pos..ords_pos + 8);
    for pos in [RAW_DIGEST.end, HEADER] {
        let low = u64::from_be_bytes(*sh_b[pos..pos + 8].first_chunk().unwrap()) - 8;
        sh_b[pos..pos + 8].copy_from_slice(&low.to_be_bytes());
    }
    sh_b[ords_pos - 8..ords_pos].copy_from_slice(&1_u64.to_be_bytes());
    assert_eq!(
        Session::resume(&resealed(sh_b), &id, body, &cr1, &store).err(),
        Some(CheckpointError::Malformed)
    );

    let res_ok = Session::resume(&saved, &id, body, &cr1, &store).unwrap();
    let (cont, rc_c) = one_step(s_res);
    let (res_s, rc_r) = one_step(res_ok);
    let (fk_s, rc_f) = one_step(
        cont.rewind(&saved, BranchId::new(Digest::of_canonical(b"fk")))
            .unwrap(),
    );
    assert!(
        cont.record().digests() == res_s.record().digests()
            && cont.record().digests() == fk_s.record().digests()
    );
    assert!(rc_c.after_breakpoint() && rc_r.after_breakpoint() && rc_f.after_breakpoint());

    let mut slong = ectopy.admit(&c64, &store).unwrap();
    let (mut st_cnt, mut fr_cnt) = (0, 0);
    while slong.record().accepted().time() < ectopy.end() {
        let nx_t = slong.record().accepted().time().nanoseconds() + 1;
        let (r_s, evs) = finished(slong, SimTime::from_ns(nx_t));
        slong = r_s;
        fr_cnt += evs.len();
        st_cnt += 1;
        assert!(st_cnt < 400);
    }
    assert!(fr_cnt >= 8);

    let mut sknot = ectopy.admit(&cr1000, &store).unwrap();
    let mut max_sp = 0;
    while sknot.record().accepted().time() < at(120) {
        let fr = sknot.record().accepted().time().nanoseconds();
        sknot = finished(sknot, SimTime::from_ns(fr + 1)).0;
        max_sp = max_sp.max(sknot.record().accepted().time().nanoseconds() - fr);
    }
    assert!(max_sp <= 10 * SECOND);

    let rf_ev = events(
        &ectopy,
        &RefusesItsFirstTrial {
            inner: reference(SECOND),
            interval_ns: SECOND,
            seen: Cell::new(None),
        },
    );
    let hn_ev = events(&ectopy, &reference(SECOND));
    assert_eq!(rf_ev.len(), hn_ev.len());
    for (a, b) in rf_ev.iter().zip(&hn_ev) {
        assert!(
            (a.stream(), a.ordinal()) == (b.stream(), b.ordinal())
                && a.at().nanoseconds().abs_diff(b.at().nanoseconds()) <= EVENT_TOLERANCE_NS
        );
    }

    let (mut s_bp, fd0) = finished(ec_nodel.admit(&cr1, &store).unwrap(), at(1));
    assert!(fd0.is_empty());
    let f0_at = events(&ec_nodel, &reference(SECOND))[0].at();
    let mut last_rc = None;
    while s_bp.record().accepted().time() < f0_at {
        let (nx, r) = one_step(s_bp);
        last_rc = Some(r);
        s_bp = nx;
    }
    assert_eq!(last_rc.unwrap().fired()[0].at(), f0_at);
    let Step::Accepted(s_bp, r_bp1) = s_bp.step() else {
        panic!()
    };
    assert!(r_bp1.after_breakpoint());
    let Step::Accepted(_, r_bp2) = s_bp.step() else {
        panic!()
    };
    assert!(!r_bp2.after_breakpoint());

    let cr_disc = RefusesItsFirstTrial {
        inner: reference(SECOND),
        interval_ns: SECOND,
        seen: Cell::new(None),
    };
    let mut s_disc = ectopy.admit(&cr_disc, &store).unwrap();
    loop {
        let b4 = s_disc.record().digests();
        match s_disc.step() {
            Step::Accepted(nx, _) => s_disc = nx,
            Step::Refused(rf) => {
                assert_eq!(rf.record().digests(), b4);
                break;
            }
            Step::Faulted(st) => panic!("{:?}", st.fault()),
        }
    }

    let (f_body, f_held) = holds_a_forcing()?;
    let p_key = ParameterKey::new("fixture.period");
    for sec in [1.5e-9, 1e-12, 1e100, 0.1 + 0.2] {
        let mut p = ParameterPacket::<SyntheticFixture>::new();
        p.synthetic(
            ParameterKey::new("fixture.scale"),
            Binding::Body,
            Measure::<Dimensionless>::new(3.0)?,
            "s",
        )?;
        p.synthetic(
            ParameterKey::new("fixture.amplitude"),
            Binding::Body,
            Measure::<Dimensionless>::new(0.5)?,
            "s",
        )?;
        p.synthetic(p_key, Binding::Body, Measure::<Time>::new(sec)?, "s")?;
        assert_eq!(
            f_body.bind(p).err(),
            Some(AdmissionError::ForcingPeriod { key: p_key })
        );
    }

    let s_per = ectopy.admit(&cr1, &store).unwrap();
    let sv_per = s_per.checkpoint().unwrap();
    let id_per = s_per.record().identity().clone();
    let held_b = 10.0_f64.to_bits().to_be_bytes();
    let per_at = (0..sv_per.as_bytes().len() - 8)
        .find(|&i| sv_per.as_bytes()[i..i + 8] == held_b)
        .unwrap();
    for sec in [1.5e-9_f64, 0.0, 1e100] {
        assert_eq!(
            Session::resume(
                &forged(&sv_per, per_at, sec.to_bits()),
                &id_per,
                ectopy.body(),
                &cr1,
                &store
            )
            .err(),
            Some(CheckpointError::Malformed)
        );
    }

    let all_ev = replay_gates(&ectopy, &|| reference(SECOND), &plan(&clock(), &fine)).unwrap();
    assert!(!all_ev.of(ReplayGate::Resume).fired().is_empty());
    let np_ev = all_ev.of(ReplayGate::NonPerturbation);
    assert!(
        np_ev.gate() == ReplayGate::NonPerturbation
            && !np_ev.fired().is_empty()
            && np_ev.observed().len() == 2
    );

    late_inputs_match(ChanceCase::ectopy);
    late_inputs_match(ChanceCase::fed);

    let fed_times = |c: ChanceCase| {
        let c = c.until(at(120));
        let mut sx = c.admit(&cr1, &store).unwrap();
        let mut out = Vec::new();
        while sx.record().accepted().time() < c.end() {
            let nx_t = sx.record().accepted().time().nanoseconds() + 1;
            let (r_s, evs) = finished(sx, SimTime::from_ns(nx_t));
            sx = r_s;
            out.extend(evs.iter().map(Fired::at));
        }
        out
    };
    assert_ne!(
        fed_times(ChanceCase::fed()?.delivering(Vec::new())),
        fed_times(ChanceCase::fed()?)
    );

    let mut s_pos = ectopy.admit(&cr1, &store).unwrap();
    let pos_ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"sit")),
        at(200),
        BoundaryInput::Posture(Posture::new(Measure::new(0.75)?, Legs::SeatedDependent)?),
    );
    s_pos
        .enqueue(AuthorizedInput::from_command_receipt(
            Digest::of_canonical(b"c"),
            pos_ev,
        ))
        .unwrap();
    let sv_pos = s_pos.checkpoint().unwrap();
    let id_pos = s_pos.record().identity().clone();
    assert!(Session::resume(&sv_pos, &id_pos, ectopy.body(), &cr1, &store).is_ok());
    let pb = sv_pos.as_bytes();
    let tr_at = (128..pb.len() - 8)
        .rev()
        .find(|&i| pb[i..i + 8] == 0.75_f64.to_bits().to_be_bytes())
        .unwrap();
    for (pl_i, bad) in [(tr_at, 1.5_f64), (tr_at + 16, 0.25)] {
        let mut fg = pb.to_vec();
        fg[pl_i..pl_i + 8].copy_from_slice(&bad.to_bits().to_be_bytes());
        assert_eq!(
            Session::resume(&resealed(fg), &id_pos, ectopy.body(), &cr1, &store).err(),
            Some(CheckpointError::Malformed)
        );
    }

    let vd = VerifiesDry {
        inner: reference(SECOND),
        checked: Cell::new(0),
    };
    let vd_f = events(&ectopy, &vd);
    assert!(!vd_f.is_empty() && vd.checked.get() > vd_f.len() as u64);

    let f_pkt = |held_v: f64| -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
        let mut p = ParameterPacket::new();
        p.synthetic(
            ParameterKey::new("fixture.scale"),
            Binding::Body,
            Measure::<Dimensionless>::new(3.0)?,
            "s",
        )?;
        p.synthetic(
            ParameterKey::new("fixture.amplitude"),
            Binding::Body,
            Measure::<Dimensionless>::new(0.5)?,
            "s",
        )?;
        p.synthetic(
            ParameterKey::new("fixture.period"),
            Binding::Body,
            Measure::<Time>::new(1.0)?,
            "s",
        )?;
        for r in f_body.rows() {
            match r.kind() {
                RowKind::Algebraic(_) => p.start(r.kind(), Measure::<Dimensionless>::new(held_v)?, "s")?,
                _ => p.start(r.kind(), Measure::<Water>::new(100.0)?, "s")?,
            }
        }
        Ok(p)
    };
    let val_1s = |iv| -> Result<Compensated, InitializationFailure> {
        let cr_iv = reference(iv);
        let sx = admit_fixture(
            &f_body,
            f_pkt(3.0)?,
            BoundaryPort::new(Vec::new())?,
            &cr_iv,
            &store,
        )?;
        Ok(finished(sx, at(1)).0.record().accepted().value(f_held))
    };
    let (v_lg, v_sh) = (val_1s(SECOND)?, val_1s(SECOND / 4)?);
    let diff = v_lg.minus(v_sh);
    let eps = Compensated::of(&Measure::<Dimensionless>::new(1e-6)?);
    assert!(diff.at_most(eps) && Compensated::ZERO.minus(diff).at_most(eps));
    assert_ne!(
        v_lg.bits(),
        Compensated::of(&Measure::<Dimensionless>::new(3.0)?).bits()
    );

    assert!(
        admit_fixture(
            &f_body,
            f_pkt(3.0)?,
            BoundaryPort::new(Vec::new())?,
            &reference(SECOND),
            &store
        )
        .is_ok()
    );
    assert!(matches!(
        admit_fixture(
            &f_body,
            f_pkt(3.0001)?,
            BoundaryPort::new(Vec::new())?,
            &reference(SECOND),
            &store
        )
        .err(),
        Some(InitializationFailure::Inconsistent { .. })
    ));

    let dr_mean = assemble(two_vessels()?, |mut body| {
        let (mut laws, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut laws);
        let wave = RateClass::new(RateBand::Wave, 3_600_000_000_000)?;
        let flow = laws.edge_kernel(|mut k| {
            let z = k.zero::<Rate<Water>>();
            k.finish(z, laws.every_mode(), wave)
        });
        laws.transfer_along(&route, flow);
        let off = laws.parameter(ParameterKey::new("fixture.offset"), Admissible::finite());
        let pace = laws.parameter(ParameterKey::new("fixture.pace"), Admissible::finite());
        let dice = laws.stream("dice");
        let intg = laws.state::<Dimensionless>("integral", Admissible::nonnegative());
        let [a, b] = laws.modes("rhythm", ["a", "b"]);
        let rate = laws.kernel(|mut k| {
            let (dr, o, p) = (k.draw(&dice), k.parameter(&off), k.parameter(&pace));
            let ab = k.subtract(dr, o);
            let lg = k.ln(ab);
            let r = k.scale(p, lg);
            k.finish(r, laws.every_mode(), wave)
        });
        laws.memory_rate(&intg, rate);
        laws.hazard(HazardGuard::new(&intg, &dice, a.to(&b)?));
        body.add(laws.finish());
        body.compile()
    })?;
    let dm_pkt = |off_v: f64| -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
        let mut p = ParameterPacket::new();
        p.synthetic(
            ParameterKey::new("fixture.offset"),
            Binding::Body,
            Measure::<Dimensionless>::new(off_v)?,
            "s",
        )?;
        p.synthetic(
            ParameterKey::new("fixture.pace"),
            Binding::Body,
            Measure::<Rate<Dimensionless>>::new(1.0)?,
            "s",
        )?;
        p.start_mode(
            LawName {
                owner: "CV",
                local: "rhythm",
            },
            "a",
            "s",
        )?;
        for r in dr_mean.rows() {
            match r.kind() {
                RowKind::Memory(_) => p.start(r.kind(), Measure::<Dimensionless>::new(0.0)?, "s")?,
                _ => p.start(r.kind(), Measure::<Water>::new(100.0)?, "s")?,
            }
        }
        Ok(p)
    };
    assert!(
        admit_fixture(
            &dr_mean,
            dm_pkt(0.4999)?,
            BoundaryPort::new(Vec::new())?,
            &reference(SECOND),
            &store
        )
        .is_ok()
    );
    assert!(matches!(
        admit_fixture(
            &dr_mean,
            dm_pkt(0.5001)?,
            BoundaryPort::new(Vec::new())?,
            &reference(SECOND),
            &store
        )
        .err(),
        Some(InitializationFailure::Undefined { .. })
    ));
    Ok(())
}
