use core::cell::Cell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_observe::*;
use ng_record::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const SEED: [u64; 4] = [5, 6, 7, 8];
const SD: f64 = 2.0;
const RAW_DIGEST_END: usize = 40;
const LAST_FLAG: usize = 32;
const WINDOW: usize = LAST_FLAG + 40;
const SUM: usize = WINDOW + 8;
const SEEN: usize = SUM + 16;
const COUNT: usize = SEEN + 8;
const QUEUE: usize = COUNT + 8;
const HELD_BYTES: usize = 24;

fn seed() -> ObservationSeed {
    ObservationSeed::new(SEED)
}
fn count(v: u64) -> NonZeroU64 {
    NonZeroU64::new(v).expect("nz")
}
fn at(s: u64) -> SimTime {
    SimTime::from_ns(s * SECOND)
}
fn m<U>(v: f64) -> Measure<U> {
    Measure::new(v).expect("finite")
}
fn reference() -> ReferenceIntegrator {
    ReferenceIntegrator::new(8 * SECOND)
}

fn water_case() -> TwoReservoirs {
    let d = Delivery {
        id: b"input",
        from: at(40),
        to: at(60),
        amount: m(100.0),
    };
    TwoReservoirs::delivering([m(500_500.0), m(499_500.0)], vec![d])
        .unwrap()
        .until(at(200))
}
fn huge() -> TwoReservoirs {
    TwoReservoirs::delivering([m(8e307), m(8e307)], Vec::new())
        .unwrap()
        .until(at(40))
}
fn kind(body: &CompiledBody, row: RowId) -> RowKind {
    body.rows()[row.index()].kind()
}
fn bare(case: &TwoReservoirs) -> [ChannelSpec; 2] {
    case.rows()
        .map(|r| ChannelSpec::new("a synthetic method", kind(case.body(), r)))
}
fn lens(body: &CompiledBody, chs: Vec<ChannelSpec>, p: u64) -> ObservationLens {
    body.lens(chs, count(p)).expect("lens")
}
fn lab(case: &TwoReservoirs) -> ObservationLens {
    let [a, b] = bare(case);
    lens(
        case.body(),
        vec![
            a.averaged(count(5)).erring(m::<Water>(SD)),
            b.delayed(30 * SECOND),
        ],
        3 * SECOND,
    )
}

fn step(s: Session<'_, Running>) -> (Session<'_, Running>, StepReceipt) {
    let mut a = s.step();
    loop {
        a = match a {
            Step::Accepted(ns, r) => return (ns, r),
            Step::Refused(r) => r.retry(),
            Step::Faulted(f) => panic!("{:?}", f.fault()),
        };
    }
}

fn read(obs: &mut Observer<'_>, s: &Session<'_, Running>, l: &ObservationLens) -> Vec<Observation> {
    obs.advance(&s.observation(l).unwrap()).unwrap()
}

fn water_cmd(id: &[u8], from: SimTime) -> AuthorizedInput {
    let w = WaterDelivery {
        boundary: "exterior",
        amount: m(100.0),
        ends: SimTime::from_ns(from.nanoseconds() + 5 * SECOND),
    };
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(id)),
        from,
        BoundaryInput::Water(w),
    );
    AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a command"), ev)
}

struct Watched {
    seals: Vec<Seal>,
    digests: RecordDigests,
    fired: Vec<Fired>,
    observations: Vec<Observation>,
}

fn watched(
    case: &dyn ReplayCase,
    core: &dyn CoupledSolver,
    cfg: Option<(&ObservationLens, ObservationSeed)>,
) -> Watched {
    let store = MemoryStore::default();
    let mut s = case.admit(core, &store).unwrap();
    let mut obs = cfg.map(|(l, sd)| (l, Observer::new(l, sd)));
    let (mut seals, mut fired, mut observations) = (vec![s.record().seal()], Vec::new(), Vec::new());
    if let Some((l, o)) = &mut obs {
        observations.extend(read(o, &s, l));
    }
    while s.record().accepted().time() < case.end() {
        let (next, r) = step(s);
        s = next;
        seals.push(s.record().seal());
        fired.extend_from_slice(r.fired());
        if let Some((l, o)) = &mut obs {
            observations.extend(read(o, &s, l));
        }
    }
    Watched {
        seals,
        digests: s.record().digests(),
        fired,
        observations,
    }
}

fn same_run(a: &Watched, b: &Watched) {
    assert_eq!((&a.seals, &a.digests, &a.fired), (&b.seals, &b.digests, &b.fired));
}

struct Clock(Cell<u64>);
impl WallClock for Clock {
    fn elapsed_ns(&self) -> Option<u64> {
        self.0.set(self.0.get() + 1);
        Some(self.0.get() * 16 * SECOND)
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

fn plan(clock: &Clock) -> ReplayPlan<'_> {
    ReplayPlan {
        clock,
        simulated_per_wall: 1,
        chunks: vec![11 * SECOND],
        resume_every: 100,
        chance: None,
    }
}

struct CutAtTheGrid(ReferenceIntegrator, u64);
impl CoupledSolver for CutAtTheGrid {
    fn resolution(&self) -> DeclaredResolution {
        self.0.resolution()
    }
    fn next_step(&self, a: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(a).min(self.1 - a.time().nanoseconds() % self.1)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.0.solve(p, t)
    }
}

struct RefusesSome(ReferenceIntegrator, Cell<u64>);
impl CoupledSolver for RefusesSome {
    fn resolution(&self) -> DeclaredResolution {
        self.0.resolution()
    }
    fn next_step(&self, a: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(a)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if Digest::of_canonical(&t.length_ns().to_be_bytes()).as_bytes()[0].is_multiple_of(3) {
            self.1.set(self.1.get() + 1);
            return Err(t.refuse(NumericalRefusal::IterationLimit));
        }
        self.0.solve(p, t)
    }
}

struct StopsFrom(ReferenceIntegrator, SimTime);
impl CoupledSolver for StopsFrom {
    fn resolution(&self) -> DeclaredResolution {
        self.0.resolution()
    }
    fn next_step(&self, a: AcceptedStateView<'_>) -> u64 {
        self.0.next_step(a)
    }
    fn solve(&self, p: &CoupledProblem<'_>, t: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if t.interval().start() < self.1 {
            return self.0.solve(p, t);
        }
        if t.attempt() == 0 {
            Err(t.refuse(NumericalRefusal::IterationLimit))
        } else {
            Err(t.mismatch().into())
        }
    }
}

fn resealed(saved: &ObserverCheckpoint, edit: impl FnOnce(&mut Vec<u8>)) -> ObserverCheckpoint {
    let mut bytes = saved.as_bytes().to_vec();
    let mut body = bytes.split_off(RAW_DIGEST_END);
    edit(&mut body);
    bytes[RAW_DIGEST_END - 32..].copy_from_slice(Digest::of_canonical(&body).as_bytes());
    bytes.extend_from_slice(&body);
    ObserverCheckpoint::from_bytes(bytes)
}

fn word_at(body: &mut [u8], at: usize, word: u64) {
    body[at..at + 8].copy_from_slice(&word.to_be_bytes());
}

#[test]
fn non_perturbation_grid_sampling_and_gap_refusal_tables() {
    let (case, core) = (water_case(), reference());
    let [a, b] = bare(&case);
    let (l1, l2) = (
        lens(case.body(), vec![a], 4 * SECOND),
        lens(case.body(), vec![b.averaged(count(3))], 5 * SECOND),
    );
    assert_ne!(l1.digest(), l2.digest());
    let (det, w1, w2) = (
        watched(&case, &core, None),
        watched(&case, &core, Some((&l1, seed()))),
        watched(&case, &core, Some((&l2, seed()))),
    );
    same_run(&det, &w1);
    same_run(&det, &w2);
    assert!(!w1.observations.is_empty() && !w2.observations.is_empty() && w1.observations != w2.observations);

    let clock = Clock(Cell::new(0));
    let ev = replay_gate(ReplayGate::NonPerturbation, &case, &reference, &plan(&clock)).unwrap();
    assert_eq!((ev.runs().len(), ev.observed().len()), (3, 2));
    assert!(ev.runs().iter().all(|r| *r == ev.runs()[0]) && ev.observed()[0] != ev.observed()[1]);
    let ch_ev = replay_gate(
        ReplayGate::NonPerturbation,
        &ChanceCase::ectopy().unwrap(),
        &reference,
        &plan(&clock),
    )
    .unwrap();
    assert!(!ch_ev.fired().is_empty() && ch_ev.runs().iter().all(|r| *r == ch_ev.runs()[0]));

    let calls = Cell::new(0);
    let bad = || {
        calls.set(calls.get() + 1);
        CutAtTheGrid(reference(), if calls.get() == 1 { u64::MAX } else { 3 * SECOND })
    };
    assert!(matches!(
        replay_gate(ReplayGate::NonPerturbation, &case, &bad, &plan(&clock)),
        Err(ReplayFailure::Diverged {
            gate: ReplayGate::NonPerturbation,
            ..
        })
    ));
    replay_gate(
        ReplayGate::NonPerturbation,
        &case,
        &|| CutAtTheGrid(reference(), 3 * SECOND),
        &plan(&clock),
    )
    .unwrap();
    assert_eq!(
        replay_gate(
            ReplayGate::NonPerturbation,
            &water_case().until(at(8)),
            &reference,
            &plan(&clock)
        )
        .err(),
        Some(ReplayFailure::MissingEvidence {
            gate: ReplayGate::NonPerturbation
        })
    );

    let store = MemoryStore::default();
    let [ca, _] = bare(&case);
    let l1s = lens(case.body(), vec![ca], SECOND);
    let s0 = case.admit(&core, &store).unwrap();
    let (mut obs, exp_seal) = (Observer::new(&l1s, seed()), s0.observation(&l1s).unwrap().seal());
    read(&mut obs, &s0, &l1s);
    let (s2, _) = step(step(s0).0);
    let v2 = s2.observation(&l1s).unwrap();
    assert_eq!(
        obs.advance(&v2).err(),
        Some(ObservationRefusal::Gap {
            expected: exp_seal,
            found: v2.previous()
        })
    );

    let s0 = case.admit(&core, &store).unwrap();
    let mut obs = Observer::new(&l1s, seed());
    read(&mut obs, &s0, &l1s);
    let (s1, _) = step(s0);
    read(&mut obs, &s1, &l1s);
    let cp = obs.checkpoint();
    assert!(matches!(
        obs.advance(&s1.observation(&l1s).unwrap()),
        Err(ObservationRefusal::Gap { .. })
    ));
    assert_eq!(obs.checkpoint().as_bytes(), cp.as_bytes());

    let (mut sf, mut obsf) = (case.admit(&core, &store).unwrap(), Observer::new(&l1s, seed()));
    read(&mut obsf, &sf, &l1s);
    (sf, _) = step(sf);
    let saved = sf.checkpoint().unwrap();
    let (mut fk1, mut fk2) = (
        sf.rewind(&saved, BranchId::new(Digest::of_canonical(b"1")))
            .unwrap(),
        sf.rewind(&saved, BranchId::new(Digest::of_canonical(b"2")))
            .unwrap(),
    );
    fk2.enqueue(water_cmd(b"only here", sf.record().earliest_stamp()))
        .unwrap();
    read(&mut obsf, &fk1, &l1s);
    (fk1, _) = step(fk1);
    (fk2, _) = step(step(fk2).0);
    read(&mut obsf, &fk1, &l1s);
    assert_eq!((fk1.record().revision(), fk2.record().revision()), (2, 3));
    assert!(matches!(
        obsf.advance(&fk2.observation(&l1s).unwrap()),
        Err(ObservationRefusal::Gap { .. })
    ));

    let [ga, gb] = bare(&case);
    let lg = lens(case.body(), vec![ga, gb], 3 * SECOND);
    let (mut sg, mut instants) = (case.admit(&core, &store).unwrap(), Vec::new());
    loop {
        for (t, vals) in sg.observation(&lg).unwrap().samples() {
            assert_eq!(vals.len(), 2);
            instants.push(t.nanoseconds());
        }
        if sg.record().accepted().time() >= case.end() {
            break;
        }
        (sg, _) = step(sg);
    }
    let head_ns = sg.record().accepted().time().nanoseconds();
    assert_eq!(
        instants,
        (0..=head_ns / (3 * SECOND))
            .map(|i| i * 3 * SECOND)
            .collect::<Vec<_>>()
    );

    let (ec120, rs_core) = (
        ChanceCase::ectopy().unwrap().until(at(120)),
        RefusesSome(reference(), Cell::new(0)),
    );
    let plain = watched(&ec120, &rs_core, None);
    assert!(rs_core.1.get() > 0);
    let (f0, hz_row) = (
        plain.fired.first().unwrap(),
        ec120.memory("onset-hazard").unwrap(),
    );
    let hz_lens = lens(
        ec120.body(),
        vec![ChannelSpec::new("m", kind(ec120.body(), hz_row))],
        f0.at().nanoseconds(),
    );
    let seen = watched(&ec120, &rs_core, Some((&hz_lens, seed())));
    same_run(&plain, &seen);
    let exp_grid: Vec<u64> = (0..=seen.digests.time.nanoseconds() / f0.at().nanoseconds())
        .map(|i| i * f0.at().nanoseconds())
        .collect();
    assert!(exp_grid.len() > 2);
    assert_eq!(
        seen.observations
            .iter()
            .map(|o| o.collected().nanoseconds())
            .collect::<Vec<_>>(),
        exp_grid
    );
    assert_eq!(
        seen.observations
            .iter()
            .find(|o| o.collected() == f0.at())
            .map(Observation::value),
        Some(ObservedValue::Present(Compensated::ZERO))
    );

    let (mut se, mut obse) = (case.admit(&core, &store).unwrap(), Observer::new(&l1s, seed()));
    read(&mut obse, &se, &l1s);
    let sl = se.observation(&l1s).unwrap().seal();
    let stp = se.record().earliest_stamp();
    se.enqueue(water_cmd(b"between", stp)).unwrap();
    assert_eq!(se.observation(&l1s).unwrap().seal(), sl);
    (se, _) = step(se);
    assert_eq!(se.observation(&l1s).unwrap().previous(), Some(sl));
    read(&mut obse, &se, &l1s);

    let [aa, _] = bare(&case);
    let la12 = lens(case.body(), vec![aa.averaged(count(12))], SECOND);
    let mut sa = case.admit(&core, &store).unwrap();
    for _ in 0..3 {
        (sa, _) = step(sa);
    }
    let mut obsa = Observer::new(&la12, seed());
    let o1 = read(&mut obsa, &sa, &la12);
    assert_eq!(
        (o1.len(), o1[0].value(), o1[0].collected()),
        (1, ObservedValue::NotCollected, at(24))
    );
    (sa, _) = step(sa);
    assert!(read(&mut obsa, &sa, &la12).is_empty());
    (sa, _) = step(sa);
    let o2 = read(&mut obsa, &sa, &la12);
    assert!(o2[0].collected() == at(36) && matches!(o2[0].value(), ObservedValue::Present(_)));
}

#[test]
fn observer_checkpoint_error_windows_and_delays_tables() {
    let (case, core, store) = (water_case(), reference(), MemoryStore::default());
    let l_lab = lab(&case);
    let whole = watched(&case, &core, Some((&l_lab, seed())));
    let (mut s, mut obs) = (case.admit(&core, &store).unwrap(), Observer::new(&l_lab, seed()));
    let mut acc_obs = read(&mut obs, &s, &l_lab);
    while s.record().accepted().time() < at(100) {
        (s, _) = step(s);
        acc_obs.extend(read(&mut obs, &s, &l_lab));
        let rec_cp = Checkpoint::from_bytes(s.checkpoint().unwrap().as_bytes().to_vec());
        let obs_cp = ObserverCheckpoint::from_bytes(obs.checkpoint().as_bytes().to_vec());
        let fresh = reference();
        let mut rs = Session::resume(&rec_cp, s.record().identity(), case.body(), &fresh, &store).unwrap();
        let (mut robs, mut rest) = (
            Observer::resume(&l_lab, seed(), &obs_cp).unwrap(),
            acc_obs.clone(),
        );
        while rs.record().accepted().time() < case.end() {
            (rs, _) = step(rs);
            rest.extend(read(&mut robs, &rs, &l_lab));
        }
        assert_eq!(rest, whole.observations);
    }

    let (mut sr, mut obsr) = (case.admit(&core, &store).unwrap(), Observer::new(&l_lab, seed()));
    let mut obsr_out = read(&mut obsr, &sr, &l_lab);
    for _ in 0..6 {
        (sr, _) = step(sr);
        obsr_out.extend(read(&mut obsr, &sr, &l_lab));
    }
    let (saved_s, kept_o) = (sr.checkpoint().unwrap(), obsr.checkpoint());
    while sr.record().accepted().time() < at(150) {
        (sr, _) = step(sr);
        read(&mut obsr, &sr, &l_lab);
    }
    let (mut fork, mut forked_o) = (
        sr.rewind(&saved_s, BranchId::new(Digest::of_canonical(b"fk")))
            .unwrap(),
        Observer::resume(&l_lab, seed(), &kept_o).unwrap(),
    );
    while fork.record().accepted().time() < case.end() {
        (fork, _) = step(fork);
        obsr_out.extend(read(&mut forked_o, &fork, &l_lab));
    }
    assert_eq!(obsr_out, whole.observations);

    let (mut sg, mut obsg) = (case.admit(&core, &store).unwrap(), Observer::new(&l_lab, seed()));
    read(&mut obsg, &sg, &l_lab);
    let saved_g = obsg.checkpoint();
    (sg, _) = step(step(sg).0);
    assert!(matches!(
        Observer::resume(&l_lab, seed(), &saved_g)
            .unwrap()
            .advance(&sg.observation(&l_lab).unwrap()),
        Err(ObservationRefusal::Gap { .. })
    ));

    let fresh_cp = Observer::new(&l_lab, seed()).checkpoint();
    let mut res_new = Observer::resume(&l_lab, seed(), &fresh_cp).unwrap();
    let (s_new, _) = step(case.admit(&core, &store).unwrap());
    assert_eq!(
        read(&mut res_new, &s_new, &l_lab),
        read(&mut Observer::new(&l_lab, seed()), &s_new, &l_lab)
    );

    let ec = ChanceCase::ectopy().unwrap().until(at(120));
    let [ea, eb] = ec.rows().map(|r| ChannelSpec::new("m", kind(ec.body(), r)));
    let [ea2, _] = ec.rows().map(|r| ChannelSpec::new("m", kind(ec.body(), r)));
    let (lo1, lo2) = (
        lens(ec.body(), vec![ea.erring(m::<Water>(SD))], SECOND),
        lens(
            ec.body(),
            vec![eb.erring(m::<Water>(SD)), ea2.erring(m::<Water>(SD))],
            SECOND,
        ),
    );
    let (edet, ef1, ef2, eres) = (
        watched(&ec, &core, None),
        watched(&ec, &core, Some((&lo1, seed()))),
        watched(&ec, &core, Some((&lo2, seed()))),
        watched(&ec, &core, Some((&lo1, ObservationSeed::new([9; 4])))),
    );
    assert!(!edet.fired.is_empty());
    for w in [&ef1, &ef2, &eres] {
        same_run(&edet, w);
    }
    assert_ne!(ef1.observations, eres.observations);
    assert_eq!(
        ef1.observations
            .iter()
            .map(Observation::value)
            .collect::<Vec<_>>(),
        ef2.observations
            .iter()
            .filter(|o| o.channel() == 1)
            .map(Observation::value)
            .collect::<Vec<_>>()
    );

    let [ba, bb] = bare(&case);
    let l_err = lens(
        case.body(),
        vec![ba.erring(m::<Water>(SD)), bb.erring(m::<Water>(SD))],
        SECOND,
    );
    let [ch1, ch2] = l_err.channels() else { panic!("2") };
    let err_at = |ch: &Channel, idx| ch.error(seed(), SimTime::from_ns(idx * SECOND));
    assert!(
        err_at(ch1, 3) == err_at(ch1, 3)
            && err_at(ch1, 3) != err_at(ch1, 4)
            && err_at(ch1, 3) != err_at(ch2, 3)
    );
    assert_ne!(
        ch1.error(ObservationSeed::new([1, 2, 3, 4]), at(3)),
        err_at(ch1, 3)
    );
    let (mut sum, mut sq) = (0.0, 0.0);
    for idx in 0..200_000_u64 {
        let dr = f64::from_bits(err_at(ch1, idx).bits()[0]) / SD;
        assert!(dr.abs() < 6.0);
        sum += dr;
        sq += dr * dr;
    }
    assert!((sum / 2e5).abs() < 4.0 / 2e5_f64.sqrt() && (sq / 2e5 - 1.0).abs() < 0.02);

    let (f0, hz_row) = (edet.fired.first().unwrap(), ec.memory("onset-hazard").unwrap());
    let l_hz = lens(
        ec.body(),
        vec![ChannelSpec::new("m", kind(ec.body(), hz_row))],
        f0.at().nanoseconds(),
    );
    let mut s_hz = ec.admit(&core, &store).unwrap();
    while s_hz.record().accepted().time() < f0.at() {
        (s_hz, _) = step(s_hz);
    }
    let acc_hz = s_hz.record().accepted();
    assert_eq!(
        (acc_hz.time(), acc_hz.value(hz_row)),
        (f0.at(), Compensated::ZERO)
    );
    assert!(
        f0.threshold()
            .at_most(acc_hz.last_segment().sample(hz_row, f0.at()).unwrap())
    );
    assert_eq!(
        s_hz.observation(&l_hz).unwrap().samples(),
        vec![(f0.at(), vec![Compensated::ZERO])]
    );

    let [wa, _] = bare(&case);
    let lw4 = lens(case.body(), vec![wa.averaged(count(4))], SECOND);
    let (mut sw, mut obsw, mut raw_v, mut wins) = (
        case.admit(&core, &store).unwrap(),
        Observer::new(&lw4, seed()),
        Vec::new(),
        Vec::new(),
    );
    loop {
        let vw = sw.observation(&lw4).unwrap();
        raw_v.extend(vw.samples().into_iter().map(|(t, v)| (t, v[0])));
        wins.extend(obsw.advance(&vw).unwrap());
        if sw.record().accepted().time() >= case.end() {
            break;
        }
        (sw, _) = step(sw);
    }
    assert!(raw_v.iter().any(|(_, v)| v.bits()[1] != 0));
    assert_eq!(
        (wins[0].collected(), wins[0].value(), wins[1].collected()),
        (at(0), ObservedValue::NotCollected, at(4))
    );
    for o in &wins[1..] {
        let ObservedValue::Present(mean) = o.value() else {
            panic!("{o:?}")
        };
        let end = raw_v.iter().position(|(t, _)| *t == o.collected()).unwrap();
        let s_val = raw_v[end - 3..=end]
            .iter()
            .fold(Compensated::ZERO, |ac, (_, v)| ac.plus(*v));
        assert_eq!(
            mean.bits(),
            Compensated::between(Compensated::ZERO, s_val, 1, 4).bits()
        );
    }

    let delay = 11 * SECOND + 1;
    let [da, _] = bare(&case);
    let ld = lens(case.body(), vec![da.delayed(delay)], 2 * SECOND);
    let (mut sd_s, mut obsd) = (case.admit(&core, &store).unwrap(), Observer::new(&ld, seed()));
    let (mut d_steps, mut d_heads) = (
        vec![read(&mut obsd, &sd_s, &ld)],
        vec![sd_s.record().accepted().time()],
    );
    while sd_s.record().accepted().time() < at(40) {
        (sd_s, _) = step(sd_s);
        d_heads.push(sd_s.record().accepted().time());
        d_steps.push(read(&mut obsd, &sd_s, &ld));
    }
    let shown: Vec<_> = (0..d_steps.len())
        .flat_map(|i| d_steps[i].iter().map(move |o| (i, *o)))
        .filter(|(_, o)| o.collected() == at(2))
        .collect();
    let [(hi, pend), (ri, res_o)] = shown[..] else {
        panic!("{shown:?}")
    };
    assert_eq!(
        (pend.value(), pend.available(), res_o.available()),
        (
            ObservedValue::Pending,
            res_o.available(),
            SimTime::from_ns(2 * SECOND + delay)
        )
    );
    assert!(
        matches!(res_o.value(), ObservedValue::Present(_))
            && d_heads[hi] < res_o.available()
            && d_heads[ri - 1] < res_o.available()
            && res_o.available() <= d_heads[ri]
    );

    let [mx_a, _] = bare(&case);
    let mx_obs = watched(
        &case,
        &core,
        Some((&lens(case.body(), vec![mx_a.delayed(u64::MAX)], SECOND), seed())),
    )
    .observations;
    assert_eq!(
        (mx_obs[0].value(), mx_obs[0].available()),
        (ObservedValue::Pending, SimTime::from_ns(u64::MAX))
    );
    assert_eq!(
        (mx_obs[1].collected(), mx_obs[1].available(), mx_obs[1].value()),
        (at(1), at(1), ObservedValue::InvalidSignal)
    );

    let [ca1, cb1] = bare(&case);
    let lc = lens(
        case.body(),
        vec![ca1.averaged(count(4)), cb1.averaged(count(u64::MAX))],
        3,
    );
    let [sh_c, lg_c] = lc.channels() else { panic!("2") };
    assert!(
        sh_c.closes(SimTime::from_ns(12))
            && sh_c.closes(SimTime::from_ns(24))
            && !sh_c.closes(SimTime::from_ns(9))
            && !sh_c.closes(SimTime::from_ns(15))
    );
    assert!(
        lg_c.closes(SimTime::from_ns(0))
            && !lg_c.closes(SimTime::from_ns(3))
            && !lg_c.closes(SimTime::from_ns(u64::MAX))
    );

    let [due_a, _] = bare(&case);
    let l_due = lens(case.body(), vec![due_a.delayed(6 * SECOND)], 2 * SECOND);
    let (mut s_due, mut obs_due) = (case.admit(&core, &store).unwrap(), Observer::new(&l_due, seed()));
    read(&mut obs_due, &s_due, &l_due);
    (s_due, _) = step(s_due);
    assert_eq!(s_due.record().accepted().time(), at(8));
    let rel_t: Vec<_> = read(&mut obs_due, &s_due, &l_due)
        .iter()
        .filter(|o| matches!(o.value(), ObservedValue::Present(_)))
        .map(Observation::available)
        .collect();
    assert_eq!(rel_t, vec![at(6), at(8)]);

    let h_case = huge();
    let [ha, _] = bare(&h_case);
    let lh = lens(h_case.body(), vec![ha.averaged(count(20))], SECOND);
    let (mut sh, mut obsh) = (h_case.admit(&core, &store).unwrap(), Observer::new(&lh, seed()));
    let mut h_obs = read(&mut obsh, &sh, &lh);
    for _ in 0..3 {
        (sh, _) = step(sh);
        h_obs.extend(read(&mut obsh, &sh, &lh));
        obsh = Observer::resume(&lh, seed(), &obsh.checkpoint()).unwrap();
    }
    assert_eq!(
        (
            h_obs.last().map(Observation::collected),
            h_obs.last().map(Observation::value)
        ),
        (Some(at(20)), Some(ObservedValue::InvalidSignal))
    );

    let [he_a, _] = bare(&h_case);
    let he_vals: Vec<_> = watched(
        &h_case,
        &core,
        Some((
            &lens(h_case.body(), vec![he_a.erring(m::<Water>(1.7e308))], SECOND),
            seed(),
        )),
    )
    .observations
    .iter()
    .map(Observation::value)
    .collect();
    assert!(he_vals.contains(&ObservedValue::InvalidSignal));
    assert!(he_vals.iter().all(|v| match v {
        ObservedValue::Present(x) => AdmissibleSet::Finite.holds(*x),
        other => *other == ObservedValue::InvalidSignal,
    }));
}

#[test]
fn lens_units_validation_and_checkpoint_tampering_tables() -> Result<(), AdmissionError> {
    use CanonicalUnit::{MillimetreOfMercury, MolePerSecond, PerSecond};
    let slice = arena_body()?;
    for l in [arena_lens(&slice)?, body_lens(&whole_body()?)?] {
        let [r, p, f] = l.channels() else { panic!("3") };
        let units = [r, p, f].map(Channel::unit);
        assert_eq!(
            units,
            [Some(PerSecond), Some(MillimetreOfMercury), Some(MolePerSecond)]
        );
        assert_eq!(
            units.map(|u| u.map(CanonicalUnit::symbol)),
            [Some("1/s"), Some("mmHg"), Some("mol/s")]
        );
    }
    let pwr = RowKind::Algebraic(
        LawName {
            owner: Cardiovascular::CARD,
            local: "wall power",
        }
        .into(),
    );
    assert_eq!(
        slice
            .lens(vec![ChannelSpec::new("m", pwr)], count(SECOND))?
            .channels()[0]
            .unit(),
        None
    );

    let sc = SliceCase::new().unwrap();
    let stock = arena_lens(sc.body())?;
    let [rate, pressure, flow] = stock.channels() else {
        panic!("3")
    };
    let ch_of = |r| ChannelSpec::new("m", kind(sc.body(), r));
    let l_sl = lens(
        sc.body(),
        vec![
            ch_of(flow.row()).delayed(1),
            ch_of(pressure.row()).averaged(count(2)),
            ch_of(rate.row()),
        ],
        SECOND,
    );
    let (store, sl_core) = (MemoryStore::default(), ng_solver::Core::new(10_000_000));
    let s_sl = sc.admit(&sl_core, &store).unwrap();
    let (inst, fl_val, rt_val) = (
        s_sl.record().accepted().time(),
        s_sl.record().accepted().value(flow.row()),
        s_sl.record().accepted().value(rate.row()),
    );
    let desc = |o: &Observation| {
        (
            l_sl.channels()[o.channel()].row(),
            l_sl.channels()[o.channel()].unit(),
            o.value(),
        )
    };
    let mut obs_sl = Observer::new(&l_sl, seed());
    let rds = read(&mut obs_sl, &s_sl, &l_sl);
    assert_eq!(
        rds.iter().map(desc).collect::<Vec<_>>(),
        [
            (flow.row(), Some(MolePerSecond), ObservedValue::Pending),
            (
                pressure.row(),
                Some(MillimetreOfMercury),
                ObservedValue::NotCollected
            ),
            (rate.row(), Some(PerSecond), ObservedValue::Present(rt_val))
        ]
    );
    let due = inst.plus_ns(1).unwrap();
    assert!(rds.iter().all(|o| o.collected() == inst) && rds[0].available() == due);
    let (s_sl, _) = step(s_sl);
    assert_eq!(
        obs_sl.advance(&s_sl.observation(&stock).unwrap()).err(),
        Some(ObservationRefusal::OtherLens)
    );
    let rds2 = read(&mut obs_sl, &s_sl, &l_sl);
    assert_eq!(
        (
            rds2.len(),
            desc(&rds2[0]),
            rds2[0].collected(),
            rds2[0].available()
        ),
        (
            1,
            (flow.row(), Some(MolePerSecond), ObservedValue::Present(fl_val)),
            inst,
            due
        )
    );

    let (case, other_c) = (water_case(), TwoReservoirs::closed().unwrap());
    let r0 = kind(case.body(), case.rows()[0]);
    let mk_ch = || ChannelSpec::new("m", r0);
    let dg = |ch, p| lens(case.body(), vec![ch], p).digest();
    let base = dg(mk_ch(), SECOND);
    assert_eq!(base, dg(mk_ch(), SECOND));
    for d in [
        dg(mk_ch(), 2 * SECOND),
        dg(mk_ch().averaged(count(2)), SECOND),
        dg(mk_ch().delayed(1), SECOND),
        dg(mk_ch().erring(m::<Water>(1.0)), SECOND),
        dg(ChannelSpec::new("other", r0), SECOND),
        lens(
            other_c.body(),
            vec![ChannelSpec::new("m", kind(other_c.body(), other_c.rows()[0]))],
            SECOND,
        )
        .digest(),
    ] {
        assert_ne!(base, d);
    }

    let bad_row = RowKind::Memory(
        LawName {
            owner: "CV",
            local: "no such slot",
        }
        .into(),
    );
    assert_eq!(
        case.body()
            .lens(vec![ChannelSpec::new("m", bad_row)], count(SECOND))
            .err(),
        Some(AdmissionError::UnknownChannel { row: bad_row })
    );
    let [a, b] = bare(&case);
    assert_eq!(
        case.body()
            .lens(vec![a.erring(m::<Pressure>(1.0))], count(SECOND))
            .err(),
        Some(AdmissionError::ChannelDimension { row: r0 })
    );
    let [a, _] = bare(&case);
    assert_eq!(
        case.body()
            .lens(vec![a.erring(m::<Water>(-1.0))], count(SECOND))
            .err(),
        Some(AdmissionError::NegativeChannelError { row: r0 })
    );
    assert!(
        case.body()
            .lens(vec![b.erring(m::<Water>(0.0))], count(SECOND))
            .is_ok()
    );
    let ([a1, _], [a2, _]) = (bare(&case), bare(&case));
    assert_eq!(
        case.body().lens(vec![a1, a2], count(SECOND)).err(),
        Some(AdmissionError::DuplicateChannel { row: r0 })
    );
    let ([a1, _], [a2, _]) = (bare(&case), bare(&case));
    assert!(
        case.body()
            .lens(vec![a1, a2.averaged(count(2))], count(SECOND))
            .is_ok()
    );

    let l_dev = lens(
        case.body(),
        vec![
            ChannelSpec::new("left", r0).erring(m::<Water>(SD)),
            ChannelSpec::new("right", r0).erring(m::<Water>(SD)),
        ],
        SECOND,
    );
    let [dl, dr] = l_dev.channels() else { panic!("2") };
    assert_eq!(
        (dl.method(), dr.method(), dl.row()),
        ("left", "right", case.rows()[0])
    );
    assert_ne!(dl.error(seed(), at(3)), dr.error(seed(), at(3)));

    let core = reference();
    let [oa, _] = bare(&other_c);
    let s_own = case.admit(&core, &store).unwrap();
    assert_eq!(
        s_own.observation(&lens(other_c.body(), vec![oa], SECOND)).err(),
        Some(ObservationRefusal::OtherLens)
    );

    let [sa, sb] = bare(&case);
    let (l_own, l_oth) = (
        lens(case.body(), vec![sa], SECOND),
        lens(case.body(), vec![sb], SECOND),
    );
    assert_eq!(
        Observer::new(&l_own, seed())
            .advance(&s_own.observation(&l_oth).unwrap())
            .err(),
        Some(ObservationRefusal::OtherLens)
    );
    let cp_own = Observer::new(&l_own, seed()).checkpoint();
    assert_eq!(
        Observer::resume(&l_oth, seed(), &cp_own).err(),
        Some(ObservationRefusal::OtherLens)
    );
    assert_eq!(
        Observer::resume(&l_own, ObservationSeed::new([9; 4]), &cp_own).err(),
        Some(ObservationRefusal::OtherLens)
    );

    let st_core = StopsFrom(reference(), at(8));
    let (s_st, _) = step(case.admit(&st_core, &store).unwrap());
    let (hd_st, smp_st) = (
        s_st.record().seal().digest(),
        s_st.observation(&l_own).unwrap().samples(),
    );
    assert_eq!(smp_st.len(), 8);
    let Step::Refused(ret) = s_st.step() else {
        panic!("refused")
    };
    assert_eq!(
        (
            ret.observation(&l_own).unwrap().seal(),
            ret.observation(&l_own).unwrap().samples()
        ),
        (hd_st, smp_st.clone())
    );
    let Step::Faulted(flt) = ret.retry() else {
        panic!("fault")
    };
    assert_eq!(
        (
            flt.observation(&l_own).unwrap().seal(),
            flt.observation(&l_own).unwrap().samples()
        ),
        (hd_st, smp_st)
    );

    let l_lab = lab(&case);
    let (mut s_tp, mut o_tp) = (case.admit(&core, &store).unwrap(), Observer::new(&l_lab, seed()));
    read(&mut o_tp, &s_tp, &l_lab);
    for _ in 0..3 {
        (s_tp, _) = step(s_tp);
        read(&mut o_tp, &s_tp, &l_lab);
    }
    let bytes = o_tp.checkpoint().as_bytes().to_vec();
    assert!(bytes.len() > 100);
    let malf = Some(ObservationRefusal::Malformed);
    for idx in 0..bytes.len() {
        let mut flp = bytes.clone();
        flp[idx] ^= 1;
        assert_eq!(
            Observer::resume(&l_lab, seed(), &ObserverCheckpoint::from_bytes(flp)).err(),
            malf
        );
        assert_eq!(
            Observer::resume(
                &l_lab,
                seed(),
                &ObserverCheckpoint::from_bytes(bytes[..idx].to_vec())
            )
            .err(),
            malf
        );
    }

    let saved_after = |l: &ObservationLens| {
        let (mut s, mut o) = (case.admit(&core, &store).unwrap(), Observer::new(l, seed()));
        read(&mut o, &s, l);
        for _ in 0..2 {
            (s, _) = step(s);
            read(&mut o, &s, l);
        }
        o.checkpoint()
    };
    let [wa, _] = bare(&case);
    let lw7 = lens(case.body(), vec![wa.averaged(count(7))], SECOND);
    let sv7 = saved_after(&lw7);
    let res7 = |ed: &dyn Fn(&mut Vec<u8>)| Observer::resume(&lw7, seed(), &resealed(&sv7, ed)).err();
    assert_eq!((res7(&|_| ()), res7(&|b| word_at(b, SEEN, 6))), (None, None));
    for bad in [
        (&|b: &mut Vec<u8>| word_at(b, SEEN, 7)) as &dyn Fn(&mut Vec<u8>),
        &|b| word_at(b, SEEN, u64::MAX),
        &|b| word_at(b, SUM, f64::INFINITY.to_bits()),
        &|b| word_at(b, WINDOW, 2),
        &|b| word_at(b, LAST_FLAG, 2),
        &|b| b.push(0),
    ] {
        assert_eq!(res7(bad), malf);
    }

    let [ha, _] = bare(&case);
    let l_max = lens(case.body(), vec![ha.averaged(count(u64::MAX))], SECOND);
    let (s_mx, mut o_mx) = (case.admit(&core, &store).unwrap(), Observer::new(&l_max, seed()));
    read(&mut o_mx, &s_mx, &l_max);
    let mut r_mx = Observer::resume(
        &l_max,
        seed(),
        &resealed(&o_mx.checkpoint(), |b| word_at(b, SEEN, u64::MAX - 1)),
    )
    .unwrap();
    assert_eq!(read(&mut r_mx, &step(s_mx).0, &l_max), Vec::new());

    let [qa, _] = bare(&case);
    let lq = lens(case.body(), vec![qa.delayed(30 * SECOND)], 3 * SECOND);
    let svq = saved_after(&lq);
    let resq = |ed: &dyn Fn(&mut Vec<u8>)| Observer::resume(&lq, seed(), &resealed(&svq, ed)).err();
    let q_body = &svq.as_bytes()[RAW_DIGEST_END..];
    let held_n = u64::from_be_bytes(*q_body[COUNT..].first_chunk().unwrap()) as usize;
    assert!(held_n > 1 && resq(&|_| ()).is_none());
    let last_pos = QUEUE + (held_n - 1) * HELD_BYTES;
    let prev_t = u64::from_be_bytes(*q_body[last_pos - HELD_BYTES..].first_chunk().unwrap());
    for bad in [
        (&|b: &mut Vec<u8>| word_at(b, last_pos, 0)) as &dyn Fn(&mut Vec<u8>),
        &|b| word_at(b, last_pos, prev_t),
        &|b| word_at(b, last_pos, u64::MAX),
        &|b| word_at(b, QUEUE + 8, f64::INFINITY.to_bits()),
        &|b| word_at(b, COUNT, u64::MAX),
    ] {
        assert_eq!(resq(bad), malf);
    }
    Ok(())
}
