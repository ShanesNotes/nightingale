extern crate alloc;

use alloc::collections::BTreeMap;
use core::cell::RefCell;
use core::num::NonZeroU64;
use core::ops::RangeInclusive;
use ng_contract::*;
use ng_record::{
    AuthorizedInput, BranchId, Checkpoint, CheckpointError, HistoryStore, RetainedSpan, Running, Session,
    Step, Witness,
};
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MINUTE: u64 = 60 * SECOND;
const HEADER: usize = 128;

fn measure<U>(v: f64) -> Measure<U> {
    Measure::new(v).unwrap()
}

fn at(ns: u64) -> SimTime {
    SimTime::from_ns(ns)
}

fn ats(s: u64) -> SimTime {
    at(s * SECOND)
}

fn nz_s(s: u64) -> NonZeroU64 {
    NonZeroU64::new(s * SECOND).unwrap()
}

fn ref_core(s: u64) -> ReferenceIntegrator {
    ReferenceIntegrator::new(s * SECOND)
}

fn rolling_cfg(every_s: u64) -> RollingConfig {
    RollingConfig {
        build_id: String::from("nightingale-nc95-test"),
        checkpoint_every_ns: nz_s(every_s),
        late_inputs: Vec::new(),
        after_failure: AfterFailure::KeepToTheEnd,
    }
}

fn stopping_cfg(every_s: u64, late_inputs: Vec<ScheduledInput>) -> RollingConfig {
    RollingConfig {
        late_inputs,
        after_failure: AfterFailure::Stop,
        ..rolling_cfg(every_s)
    }
}

fn delivery(id: &'static [u8], from_s: u64, to_s: u64, rate: f64) -> Delivery {
    Delivery {
        id,
        from: ats(from_s),
        to: ats(to_s),
        amount: measure(rate * (to_s - from_s) as f64),
    }
}

fn res_case(specs: &[(&'static [u8], u64, u64, f64)]) -> TwoReservoirs {
    let ds = specs.iter().map(|&(id, f, t, r)| delivery(id, f, t, r)).collect();
    TwoReservoirs::delivering([measure(500.0), measure(500.0)], ds).unwrap()
}

fn resealed(mut bytes: Vec<u8>) -> Checkpoint {
    let raw = Digest::of_canonical(&bytes[40..]);
    bytes[8..40].copy_from_slice(raw.as_bytes());
    Checkpoint::from_bytes(bytes)
}

fn with_body_len(mut bytes: Vec<u8>) -> Checkpoint {
    let body_len = (bytes.len() - HEADER) as u64;
    bytes[40..48].copy_from_slice(&body_len.to_be_bytes());
    resealed(bytes)
}

fn trailer_offset(bytes: &[u8]) -> usize {
    let image_len = u64::from_be_bytes(*bytes[HEADER..].first_chunk().unwrap()) as usize;
    let b_start = HEADER + 8 + image_len;
    let forks = u64::from_be_bytes(*bytes[b_start + 32..].first_chunk().unwrap()) as usize;
    let o_start = b_start + 32 + 8 + forks * 48;
    let o_cnt = u64::from_be_bytes(*bytes[o_start..].first_chunk().unwrap()) as usize;
    o_start + 8 + o_cnt * 16 + 32
}

fn policy_for(
    basis: &ConservedBasis,
    win_s: u64,
    cov_s: u64,
    abs: f64,
    rel: f64,
    drift: f64,
) -> CertificatePolicy {
    let entries = basis
        .ids()
        .map(|q| QuantityPolicy::new(q, measure::<Water>(abs), measure(rel), measure::<Water>(drift)))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let wins = SlidingWindows::new(nz_s(win_s), cov_s * SECOND).unwrap();
    CertificatePolicy::new(basis, entries, ExpectedDrift::Zero, wins).unwrap()
}

fn pol(case: &TwoReservoirs, win_s: u64, cov_s: u64, drift: f64) -> CertificatePolicy {
    policy_for(case.body().conserved_basis(), win_s, cov_s, 1e-9, 1e-12, drift)
}

fn drift_policy(case: &TwoReservoirs) -> CertificatePolicy {
    pol(case, 40, 200, 10.0)
}

fn step_accepted<'m>(mut session: Session<'m, Running>) -> Session<'m, Running> {
    let mut attempt = session.step();
    session = loop {
        match attempt {
            Step::Accepted(next, _) => break next,
            Step::Refused(r) => attempt = r.retry(),
            Step::Faulted(s) => panic!("faulted: {:?}", s.fault()),
        }
    };
    session
}

fn completed(status: RollingStatus<'_>) -> Session<'_, Running> {
    match status {
        RollingStatus::Completed(s) => s,
        _ => panic!("expected completed"),
    }
}

fn ret_fr<'a>(store: &'a RollingStore, body: &'a CompiledBody, id: &RunIdentity) -> RetainedSpan<'a, 'a> {
    store.retained_flight_recorder(body, id).unwrap().unwrap()
}

fn eq_fail(a: &CertificateFailure, b: &CertificateFailure) {
    assert_eq!(
        (a.check(), a.quantity(), a.window(), a.residual().bits()),
        (b.check(), b.quantity(), b.window(), b.residual().bits())
    );
}

fn flip0(d: Digest) -> Digest {
    let mut b = *d.as_bytes();
    b[0] ^= 1;
    Digest::from_bytes(b)
}

fn roll_ok<'m, C: CoupledSolver>(
    case: &'m TwoReservoirs,
    core: &'m C,
    store: &'m RollingStore,
    end_s: u64,
    policy: &CertificatePolicy,
    ckpt_s: u64,
) -> RollingOutcome<'m> {
    let s = case.admit(core, store).unwrap();
    run_rolling(s, ats(end_s), policy, store, rolling_cfg(ckpt_s)).unwrap()
}

fn regen_from<'m, C: CoupledSolver>(
    body: &'m CompiledBody,
    core: &'m C,
    replay: &'m ReplayStore<'m>,
    ckpt: &Checkpoint,
    id: &RunIdentity,
    seals: &[Digest],
    log: Option<&EventLog>,
) -> Result<Regenerated<'m>, RegenerationError> {
    let src = RegenerationSource {
        from_checkpoint: ckpt,
        expected: id,
        expected_seals: seals,
        event_log: log,
    };
    regenerate(body, core, replay, src)
}

struct TamperedWitnessStore<'a> {
    inner: &'a RollingStore,
    altered: Option<(Digest, Witness)>,
    missing: Option<Digest>,
}
impl HistoryStore for TamperedWitnessStore<'_> {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.inner.resolve(seal)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.inner.keep(seal, link)
    }
    fn resolve_witness(&self, seal: &Digest) -> Option<Witness> {
        if self.missing == Some(*seal) {
            return None;
        }
        if let Some((t, r)) = self.altered
            && t == *seal
        {
            return Some(r);
        }
        self.inner.resolve_witness(seal)
    }
    fn keep_with_witness(&self, seal: Digest, link: &[u8], w: Witness) -> Result<(), CheckpointError> {
        self.inner.keep_with_witness(seal, link, w)
    }
}

struct FaultingCore {
    inner: ReferenceIntegrator,
    fault_after_s: u64,
}
impl CoupledSolver for FaultingCore {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if ticket.interval().end().nanoseconds() > self.fault_after_s * SECOND {
            return Err(ticket.mismatch().into());
        }
        self.inner.solve(problem, ticket)
    }
}

struct PerturbedCore {
    inner: ReferenceIntegrator,
    perturb_after_s: u64,
}
impl CoupledSolver for PerturbedCore {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        let base = self.inner.next_step(accepted);
        if accepted.time().nanoseconds() >= self.perturb_after_s * SECOND {
            base / 2
        } else {
            base
        }
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        self.inner.solve(problem, ticket)
    }
}

fn bed_schema() -> (Schema, SiteId, RateClass) {
    let pos = || Position::new(measure(0.0), measure(0.0), measure(0.0));
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", pos()).id();
    let vessel = map.site::<VesselSegment>("vessel", pos()).id();
    let bed = map.site::<CapillaryBed>("bed", pos()).id();
    map.contain(root, vessel);
    map.contain(root, bed);
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let mut sc = Schema::new(map.finish().unwrap()).unwrap();
    for sp in [Space::Plasma, Space::Cells, Space::Lumen] {
        sc.leave_out(sp, "bed only");
    }
    sc.carry::<Water, CapillaryBed>(Space::Interstitium);
    (sc, bed, RateClass::new(RateBand::Wave, 3_600 * SECOND).unwrap())
}

fn phase_slot() -> Slot {
    Slot::from(LawName {
        owner: "Boundary",
        local: "phase",
    })
}

fn breathing_body() -> (CompiledBody, SiteId) {
    let (mut sc, bed, cls) = bed_schema();
    sc.boundary::<Water>("leak", BoundaryDirection::IntoBody, bed, Space::Interstitium)
        .unwrap();
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let phase = laws.state::<Dimensionless>("phase", Admissible::nonnegative());
        let pace =
            laws.parameter::<Rate<Dimensionless>>(ParameterKey::new("bd.pace"), Admissible::positive());
        let run = laws.kernel(|mut k| {
            let (p, m) = (k.parameter(&pace), k.room_air_speed());
            let v = k.scale(p, m);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.memory_rate(&phase, run);
        let thr = laws.parameter::<Dimensionless>(ParameterKey::new("bd.threshold"), Admissible::positive());
        let [tick, tock] = laws.modes("beat", ["tick", "tock"]);
        for (from, to) in [(&tick, &tock), (&tock, &tick)] {
            let past = laws.kernel(|mut k| {
                let (n, t) = (k.state(&phase), k.parameter(&thr));
                let g = k.subtract(n, t);
                k.finish(g, from.only(), cls)
            });
            laws.event(Guard::new(past, Crossing::Rising, from.to(to)?).resetting(&phase));
        }
        laws.rhythm(&phase);
        let route = ports.route::<Water>("leak")?.route;
        let drift = laws.parameter::<Rate<Water>>(ParameterKey::new("bd.drift"), Admissible::finite());
        let rate = laws.kernel(|mut k| {
            let (d, g) = (k.parameter(&drift), k.room_humidity());
            let v = k.scale(d, g);
            k.finish(v, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&route, rate));
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();
    (body, bed)
}

fn room_ev(tag: &[u8], s: u64, leaking: bool, breathing: bool) -> BoundaryEvent {
    let gate = |open: bool| measure(if open { 1.0 } else { 0.0 });
    let room = Room {
        air: measure(307.0),
        radiant: measure(308.0),
        humidity: gate(leaking),
        air_speed: gate(breathing),
        pressure: measure(765.0),
        oxygen: measure(0.21),
        carbon_dioxide: measure(0.0),
        clothing: measure(0.9),
    };
    BoundaryEvent::new(
        InputId::new(Digest::of_canonical(tag)),
        ats(s),
        BoundaryInput::Room(room),
    )
}

fn breathing_packet(bed: SiteId, leak_rate: f64) -> ParameterPacket<SyntheticFixture> {
    let mut p = ParameterPacket::new();
    let named = |local: &'static str| LawName {
        owner: "Boundary",
        local,
    };
    p.synthetic(
        ParameterKey::new("bd.pace"),
        Binding::Body,
        measure::<Rate<Dimensionless>>(0.5),
        "s",
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("bd.threshold"),
        Binding::Body,
        measure::<Dimensionless>(1.0),
        "s",
    )
    .unwrap();
    p.synthetic(
        ParameterKey::new("bd.drift"),
        Binding::Body,
        measure::<Rate<Water>>(leak_rate),
        "s",
    )
    .unwrap();
    let row = RowKind::Amount {
        site: bed,
        space: Space::Interstitium,
        species: Species::Water,
    };
    p.start(row, measure::<Water>(1_000.0), "s").unwrap();
    p.start(
        RowKind::Memory(named("phase").into()),
        measure::<Dimensionless>(0.0),
        "s",
    )
    .unwrap();
    p.start_mode(named("beat"), "tick", "s").unwrap();
    p
}

fn breath_policy(
    body: &CompiledBody,
    win_s: u64,
    cov_s: u64,
    set_s: u64,
    len_s: u64,
    stop_s: u64,
    rate: f64,
) -> CertificatePolicy {
    let basis = body.conserved_basis();
    let w_id = basis.ids().next().unwrap();
    let ew = EdgeWindows::new(phase_slot(), set_s * SECOND, nz_s(len_s), stop_s * SECOND);
    let er = vec![EdgeRate::new(w_id, measure::<Rate<Water>>(rate), None).unwrap()];
    policy_for(basis, win_s, cov_s, 1e-6, 1e-9, 1e9)
        .between_edges(ew, er)
        .unwrap()
}

fn sodium_body() -> (CompiledBody, ParameterPacket<SyntheticFixture>) {
    let (mut sc, bed, wave) = bed_schema();
    sc.carry::<Sodium, CapillaryBed>(Space::Interstitium);
    sc.boundary::<Water>("gut water", BoundaryDirection::IntoBody, bed, Space::Interstitium)
        .unwrap();
    sc.boundary::<Sodium>(
        "gut sodium",
        BoundaryDirection::IntoBody,
        bed,
        Space::Interstitium,
    )
    .unwrap();
    let body = assemble(sc, |mut b| {
        let (mut laws, ports) = b.boundary()?.parts();
        let BoundaryRoute { route: wr, drive: wd } = ports.route::<Water>("gut water")?;
        let wf = laws.kernel(|mut k| {
            let v = k.read(&wd);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.transfer(Transfer::new(&wr, wf));
        let BoundaryRoute { route, drive } = ports.route::<Sodium>("gut sodium")?;
        let sf = laws.kernel(|mut k| {
            let v = k.read(&drive);
            k.finish(v, laws.every_mode(), wave)
        });
        laws.transfer(Transfer::new(&route, sf));
        b.add(laws.finish());
        b.compile()
    })
    .unwrap();
    let mut p = ParameterPacket::new();
    let amt = |species| RowKind::Amount {
        site: bed,
        space: Space::Interstitium,
        species,
    };
    p.start(amt(Species::Water), measure::<Water>(1_000.0), "s")
        .unwrap();
    p.start(amt(Species::Sodium), measure::<Sodium>(100.0), "s")
        .unwrap();
    (body, p)
}

fn burst_then_sip() -> (TwoReservoirs, Vec<ScheduledInput>) {
    let case = res_case(&[(b"burst", 70, 110, 2.0), (b"sip", 150, 170, 0.25)]);
    let ev = case.events().unwrap();
    let mk = |at_revision, cmd: &[u8], e: &BoundaryEvent| ScheduledInput {
        at_revision,
        input: AuthorizedInput::from_command_receipt(Digest::of_canonical(cmd), e.clone()),
    };
    (
        case,
        vec![mk(30, b"cmd-burst", &ev[0]), mk(60, b"cmd-sip", &ev[1])],
    )
}

fn enqueue_and_step<'m>(mut s: Session<'m, Running>, inputs: &[ScheduledInput]) -> Session<'m, Running> {
    let rev = s.record().revision();
    for it in inputs.iter().filter(|i| i.at_revision == rev) {
        s.enqueue(it.input.clone()).unwrap();
    }
    step_accepted(s)
}

fn step_to<'m>(
    mut s: Session<'m, Running>,
    end: SimTime,
    inputs: &[ScheduledInput],
) -> (Session<'m, Running>, Vec<Digest>) {
    let mut seals = Vec::new();
    while s.record().accepted().time() < end {
        s = enqueue_and_step(s, inputs);
        seals.push(s.record().seal().digest());
    }
    (s, seals)
}

fn first_failing_head(
    case: &TwoReservoirs,
    inputs: &[ScheduledInput],
    policy: &CertificatePolicy,
    end: SimTime,
) -> (u64, Digest, CertificateFailure) {
    let (core, full) = (ref_core(2), MemoryStore::default());
    let mut s = case.admit_withheld(&core, &full).unwrap();
    let mut fold = CertificateFold::open(&s, policy).unwrap();
    while s.record().accepted().time() < end {
        s = enqueue_and_step(s, inputs);
        fold.advance(&s).unwrap();
        if let Some(f) = fold.failure() {
            return (s.record().revision(), s.record().seal().digest(), f);
        }
    }
    panic!("expected failure");
}

#[test]
fn a_rolling_run_trims_during_execution_and_keeps_only_witnesses_and_checkpoints_after_passing() {
    let case = res_case(&[(b"sip", 10, 30, 0.5), (b"sip2", 140, 160, 0.25)]);
    let (end, policy) = (ats(240), pol(&case, 60, 240, 50.0));
    let (u_core, u_store) = (ref_core(2), MemoryStore::default());
    let untrimmed = run_until(case.admit(&u_core, &u_store).unwrap(), end)
        .ok()
        .unwrap();
    let want_cert = certify(&untrimmed.conservation(), &policy).unwrap();

    let (r_core, r_store) = (ref_core(2), RollingStore::new());
    let mut s = case.admit(&r_core, &r_store).unwrap();
    r_store.record_checkpoint(&s).unwrap();
    let mut fold = CertificateFold::open(&s, &policy).unwrap();
    let (mut next_ckpt, mut peak, mut saw_trim) = (MINUTE, 0usize, false);
    while s.record().accepted().time() < end {
        s = step_accepted(s);
        fold.advance(&s).unwrap();
        if s.record().accepted().time().nanoseconds() >= next_ckpt {
            r_store.record_checkpoint(&s).unwrap();
            next_ckpt += MINUTE;
        }
        r_store.trim_before(fold.oldest_open_window_start(), fold.oldest_retained_revision());
        let live = r_store.listing();
        peak = peak.max(live.complete_link_revisions.len());
        if live.witness_count > 70 && live.complete_link_revisions.len() < live.witness_count {
            saw_trim = true;
        }
    }
    let steps = s.record().revision() as usize;
    assert!(saw_trim && steps > 100 && peak < steps);
    assert_eq!(
        format!("{:?}", fold.certificate().unwrap()),
        format!("{want_cert:?}")
    );

    r_store.finish();
    let lst = r_store.listing();
    assert_eq!((lst.witness_count, lst.witness_bytes), (steps, steps * 96));
    assert_eq!((lst.checkpoint_revisions.len(), lst.complete_link_bytes), (5, 0));
    assert!(lst.complete_link_revisions.is_empty() && lst.flight_recorder.is_none());

    let (hash, witnesses) = (s.record().record_hash(), r_store.witnesses());
    for (idx, entry) in witnesses.iter().enumerate() {
        let w = r_store.resolve_witness(&entry.seal).unwrap();
        assert_eq!(w.seal(hash, idx as u64 + 1), entry.seal);
    }
    assert!(matches!(
        certify(&s.conservation(), &policy).unwrap_err().check(),
        CertificateCheck::History(CheckpointError::HistoryTrimmed { .. })
    ));

    let last_seal = witnesses[witnesses.len() - 2].seal;
    let gw = r_store.resolve_witness(&last_seal).unwrap();
    let bw = Witness::new(gw.previous(), gw.image(), flip0(gw.ledger()));
    let tampered = TamperedWitnessStore {
        inner: &r_store,
        altered: Some((last_seal, bw)),
        missing: None,
    };
    let hc = r_store
        .checkpoint_at_or_before_revision(s.record().revision())
        .unwrap();
    Session::resume(
        &hc.checkpoint,
        s.record().identity(),
        case.body(),
        &r_core,
        &r_store,
    )
    .unwrap();
    let sp_err = ng_record::retained_span(
        case.body(),
        s.record().identity(),
        &hc.checkpoint,
        hc.seal,
        hc.revision,
        &tampered,
    )
    .err();
    assert_eq!(sp_err, Some(CheckpointError::HistoryAltered { seal: last_seal }));

    let p_case = res_case(&[]);
    let p_pol = pol(&p_case, 70, 140, 50.0);
    let (p_core, p_store) = (ref_core(1), RollingStore::new());
    let mut ps = p_case.admit(&p_core, &p_store).unwrap();
    p_store.record_checkpoint(&ps).unwrap();
    let mut pf = CertificateFold::open(&ps, &p_pol).unwrap();
    for idx in 1..=65 {
        ps = step_accepted(ps);
        pf.advance(&ps).unwrap();
        if idx == 65 {
            assert_eq!(pf.oldest_retained_revision(), Some(1));
            p_store.trim_before(None, pf.oldest_retained_revision());
            assert_eq!(p_store.listing().complete_link_revisions.first(), Some(&1));
        }
    }
    while ps.record().accepted().time() < ats(140) {
        ps = step_accepted(ps);
        pf.advance(&ps).unwrap();
        p_store.trim_before(pf.oldest_open_window_start(), pf.oldest_retained_revision());
    }
    assert!(pf.certificate().is_ok());
}

#[test]
fn a_trimmed_restore_checks_every_seal_head_link_and_opening_without_reparsing_discarded_ledgers() {
    let case = res_case(&[(b"sip", 10, 20, 1.0)]);
    let policy = pol(&case, 60, 180, 100.0);
    let (core, store) = (ref_core(3), RollingStore::new());
    let out = roll_ok(&case, &core, &store, 180, &policy, 30);
    assert!(out.certificate.is_ok() && out.listing.complete_link_revisions.is_empty());
    let finished = completed(out.status);
    let id = finished.record().identity().clone();
    let saved = store
        .checkpoint_at_or_before_revision(finished.record().revision())
        .unwrap();
    assert!(saved.revision > 10);

    store.reset_resolve_calls();
    let fresh = ref_core(3);
    let res = Session::resume(&saved.checkpoint, &id, case.body(), &fresh, &store).unwrap();
    assert_eq!(
        (store.resolve_calls(), res.record().revision()),
        (0, saved.revision)
    );
    assert_eq!(res.record().seal().digest(), saved.seal);
    assert_eq!(res.conservation().span().unwrap().start(), at(0));

    let earlier = store
        .checkpoint_at_or_before_revision(saved.revision - 5)
        .unwrap();
    assert!(earlier.revision > 0 && earlier.revision < saved.revision);
    store.reset_resolve_calls();
    let branch = |b: &[u8]| BranchId::new(Digest::of_canonical(b));
    let rew = finished
        .rewind(&earlier.checkpoint, branch(b"trimmed-fork"))
        .unwrap();
    assert_eq!(
        (store.resolve_calls(), rew.record().revision()),
        (0, earlier.revision)
    );
    assert_eq!(rew.record().seal().digest(), earlier.seal);

    let t_seal = store.witness_seals()[2];
    let gw = store.resolve_witness(&t_seal).unwrap();
    for bw in [
        Witness::new(flip0(gw.previous()), gw.image(), gw.ledger()),
        Witness::new(gw.previous(), flip0(gw.image()), gw.ledger()),
        Witness::new(gw.previous(), gw.image(), flip0(gw.ledger())),
    ] {
        let ts = TamperedWitnessStore {
            inner: &store,
            altered: Some((t_seal, bw)),
            missing: None,
        };
        assert_eq!(
            Session::resume(&saved.checkpoint, &id, case.body(), &fresh, &ts).err(),
            Some(CheckpointError::HistoryAltered { seal: t_seal })
        );
    }

    let mid_seal = store.witness_seals()[(earlier.revision as usize) + 1];
    let mg = store.resolve_witness(&mid_seal).unwrap();
    let mb = Witness::new(flip0(mg.previous()), mg.image(), mg.ledger());
    struct ToggleStore<'a>(&'a RollingStore, RefCell<Option<(Digest, Witness)>>);
    impl HistoryStore for ToggleStore<'_> {
        fn resolve(&self, s: &Digest) -> Option<Vec<u8>> {
            self.0.resolve(s)
        }
        fn keep(&self, s: Digest, l: &[u8]) -> Result<(), CheckpointError> {
            self.0.keep(s, l)
        }
        fn resolve_witness(&self, s: &Digest) -> Option<Witness> {
            if let Some((t, r)) = *self.1.borrow()
                && t == *s
            {
                return Some(r);
            }
            self.0.resolve_witness(s)
        }
    }
    let tog = ToggleStore(&store, RefCell::new(None));
    let r_rew = Session::resume(&saved.checkpoint, &id, case.body(), &fresh, &tog).unwrap();
    *tog.1.borrow_mut() = Some((mid_seal, mb));
    assert_eq!(
        r_rew
            .rewind(&earlier.checkpoint, branch(b"tampered-holds-fork"))
            .err(),
        Some(CheckpointError::HistoryAltered { seal: mid_seal })
    );

    let miss = TamperedWitnessStore {
        inner: &store,
        altered: None,
        missing: Some(t_seal),
    };
    assert_eq!(
        Session::resume(&saved.checkpoint, &id, case.body(), &fresh, &miss).err(),
        Some(CheckpointError::HistoryMissing { seal: t_seal })
    );

    let raw = saved.checkpoint.as_bytes();
    let off = trailer_offset(raw);
    let resume_err = |c: &Checkpoint| Session::resume(c, &id, case.body(), &fresh, &store).err();
    let head_start = res
        .conservation()
        .head()
        .unwrap()
        .interval()
        .start()
        .nanoseconds();
    for bad_t in [saved.time.nanoseconds() + 1, head_start] {
        let mut buf = raw.to_vec();
        buf[off..off + 8].copy_from_slice(&bad_t.to_be_bytes());
        assert_eq!(resume_err(&resealed(buf)), Some(CheckpointError::Malformed));
    }

    let mut sh = earlier.checkpoint.as_bytes().to_vec();
    let e_off = trailer_offset(&sh);
    sh[e_off..e_off + 8].copy_from_slice(&1_u64.to_be_bytes());
    assert_eq!(
        finished.rewind(&resealed(sh), branch(b"bad-opened-fork")).err(),
        Some(CheckpointError::Malformed)
    );

    let mut bad_hl = raw.to_vec();
    *bad_hl.last_mut().unwrap() ^= 1;
    assert_eq!(
        resume_err(&resealed(bad_hl)),
        Some(CheckpointError::HistoryAltered { seal: saved.seal })
    );

    let mut empty_hl = raw[..off + 8].to_vec();
    empty_hl.extend_from_slice(&0_u64.to_be_bytes());
    assert_eq!(
        resume_err(&with_body_len(empty_hl)),
        Some(CheckpointError::Malformed)
    );

    let mut r0_tr = store
        .checkpoint_at_revision(0)
        .unwrap()
        .checkpoint
        .as_bytes()
        .to_vec();
    r0_tr.extend_from_slice(&0_u64.to_be_bytes());
    r0_tr.extend_from_slice(&1_u64.to_be_bytes());
    r0_tr.push(0xAA);
    assert_eq!(
        resume_err(&with_body_len(r0_tr)),
        Some(CheckpointError::Malformed)
    );

    for partial in [1usize, 7, 15, 17] {
        let mut g = raw[..off].to_vec();
        g.extend(core::iter::repeat_n(0_u8, partial));
        assert_eq!(resume_err(&with_body_len(g)), Some(CheckpointError::Malformed));
    }

    let mut trailing = raw.to_vec();
    trailing.push(0);
    assert_eq!(
        resume_err(&Checkpoint::from_bytes(trailing)),
        Some(CheckpointError::TrailingContent)
    );

    // Earlier V2 checkpoints without trailer still load against untrimmed store and fail trimmed-only.
    let v2_case = res_case(&[]);
    let (v2_core, v2_mem) = (ref_core(4), MemoryStore::default());
    let mut v2_s = v2_case.admit(&v2_core, &v2_mem).unwrap();
    for _ in 0..5 {
        v2_s = step_accepted(v2_s);
    }
    let v2_id = v2_s.record().identity().clone();
    let v2_saved = v2_s.checkpoint().unwrap();
    let v2_raw = v2_saved.as_bytes();
    let v2_off = trailer_offset(v2_raw);
    assert!(v2_off < v2_raw.len());
    let legacy = with_body_len(v2_raw[..v2_off].to_vec());
    let v2_fresh = ref_core(4);
    let v2_res = Session::resume(&legacy, &v2_id, v2_case.body(), &v2_fresh, &v2_mem).unwrap();
    assert_eq!(v2_res.record().digests(), v2_s.record().digests());
    assert_eq!(v2_res.record().seal(), v2_s.record().seal());
    let resaved = step_accepted(v2_res).checkpoint().unwrap();
    assert!(trailer_offset(resaved.as_bytes()) < resaved.as_bytes().len());

    struct WitnessesOnly(Vec<(Digest, Witness)>);
    impl HistoryStore for WitnessesOnly {
        fn resolve(&self, _: &Digest) -> Option<Vec<u8>> {
            None
        }
        fn keep(&self, _: Digest, _: &[u8]) -> Result<(), CheckpointError> {
            Ok(())
        }
        fn resolve_witness(&self, s: &Digest) -> Option<Witness> {
            self.0.iter().find(|(k, _)| k == s).map(|(_, w)| *w)
        }
    }
    let v2_roll = RollingStore::new();
    let mut s2 = v2_case.admit(&v2_core, &v2_roll).unwrap();
    for _ in 0..5 {
        s2 = step_accepted(s2);
    }
    let _ = s2;
    let entries = v2_roll
        .witness_seals()
        .into_iter()
        .map(|s| (s, v2_roll.resolve_witness(&s).unwrap()))
        .collect();
    assert!(matches!(
        Session::resume(
            &legacy,
            &v2_id,
            v2_case.body(),
            &v2_fresh,
            &WitnessesOnly(entries)
        )
        .err(),
        Some(CheckpointError::HistoryTrimmed { .. })
    ));
}

#[test]
fn the_flight_recorder_keeps_the_failing_span_on_closure_drift_and_rhythm_failures_and_checks_it_locally() {
    let d_case = res_case(&[(b"burst", 70, 110, 2.0)]);
    let d_pol = pol(&d_case, 40, 200, 10.0);
    let (core, d_store) = (ref_core(2), RollingStore::new());
    let out = roll_ok(&d_case, &core, &d_store, 200, &d_pol, 20);
    let f_err = out.certificate.unwrap_err();
    assert_eq!(f_err.check(), CertificateCheck::Drift);
    let fr = out.listing.flight_recorder.unwrap();
    assert_eq!(
        fr.trigger,
        FlightRecorderTrigger::CertificateFailure(CertificateCheck::Drift)
    );
    assert!(fr.from_checkpoint_time <= f_err.window().unwrap().start());
    assert!(fr.from_checkpoint_revision > 0);
    assert_eq!(
        out.listing.complete_link_revisions,
        (fr.from_checkpoint_revision + 1..=fr.last_head_revision).collect::<Vec<_>>()
    );
    let fin = completed(out.status);
    assert_eq!(
        (fr.last_head_revision, fr.last_head_seal),
        (fin.record().revision(), fin.record().seal().digest())
    );
    let ret = ret_fr(&d_store, d_case.body(), fin.record().identity());
    eq_fail(&certify_flight_recorder(&ret, &d_pol).unwrap_err(), &f_err);

    let below = Delivery {
        id: b"below precision",
        from: ats(24),
        to: ats(120),
        amount: measure(1e-18 * 96.0),
    };
    let c_case = TwoReservoirs::delivering(
        [measure(1e18), measure(1e18)],
        vec![delivery(b"bulk", 0, 10, 1.0), below],
    )
    .unwrap();
    let c_pol = policy_for(c_case.body().conserved_basis(), 20, 100, 0.0, 0.0, 1e9);
    let c_store = RollingStore::new();
    let c_out = roll_ok(&c_case, &core, &c_store, 100, &c_pol, 10);
    let c_err = c_out.certificate.unwrap_err();
    assert_eq!(c_err.check(), CertificateCheck::Closure);
    assert_eq!(
        c_out.listing.flight_recorder.unwrap().trigger,
        FlightRecorderTrigger::CertificateFailure(CertificateCheck::Closure)
    );
    assert!(c_out.drift_tally.is_none());
    let c_fin = completed(c_out.status);
    let c_ret = ret_fr(&c_store, c_case.body(), c_fin.record().identity());
    eq_fail(&certify_flight_recorder(&c_ret, &c_pol).unwrap_err(), &c_err);

    let (breath, bed) = breathing_body();
    let e_pol = breath_policy(&breath, 10, 40, 0, 6, 10, 1.0);
    let evs = vec![
        room_ev(b"start", 0, false, true),
        room_ev(b"leak", 14, true, true),
    ];
    let (e_store, e_core) = (RollingStore::new(), ReferenceIntegrator::new(250_000_000));
    let es = admit_fixture(
        &breath,
        breathing_packet(bed, 5.0),
        BoundaryPort::new(evs).unwrap(),
        &e_core,
        &e_store,
    )
    .unwrap();
    let e_out = run_rolling(es, ats(40), &e_pol, &e_store, rolling_cfg(10)).unwrap();
    let e_err = e_out.certificate.unwrap_err();
    assert_eq!(e_err.check(), CertificateCheck::EdgeDrift);
    let e_fin = completed(e_out.status);
    let e_ret = ret_fr(&e_store, &breath, e_fin.record().identity());
    eq_fail(&certify_flight_recorder(&e_ret, &e_pol).unwrap_err(), &e_err);
}

#[test]
fn the_flight_recorder_latches_on_engine_fault_store_failure_and_replay_divergence() {
    let case = res_case(&[]);
    let policy = pol(&case, 20, 100, 100.0);
    let f_core = FaultingCore {
        inner: ref_core(2),
        fault_after_s: 50,
    };
    let f_store = RollingStore::new();
    let fs = case.admit(&f_core, &f_store).unwrap();
    let f_id = fs.record().identity().clone();
    let f_out = run_rolling(fs, ats(100), &policy, &f_store, rolling_cfg(10)).unwrap();
    assert!(matches!(f_out.status, RollingStatus::Faulted(_)));
    let f_fr = f_out.listing.flight_recorder.unwrap();
    assert!(matches!(f_fr.trigger, FlightRecorderTrigger::EngineFault(_)));
    assert!(f_fr.from_checkpoint_revision < f_fr.last_head_revision);
    assert!(f_fr.from_checkpoint_time.nanoseconds() <= 30 * SECOND);
    assert_eq!(
        f_out.listing.complete_link_revisions,
        (f_fr.from_checkpoint_revision + 1..=f_fr.last_head_revision).collect::<Vec<_>>()
    );
    let f_ret = ret_fr(&f_store, case.body(), &f_id);
    assert!(certify_flight_recorder(&f_ret, &policy).is_ok());

    let (s_core, fail_store) = (ref_core(2), RollingStore::new());
    let mut s = case.admit(&s_core, &fail_store).unwrap();
    let s_id = s.record().identity().clone();
    fail_store.record_checkpoint(&s).unwrap();
    let mut fold = CertificateFold::open(&s, &policy).unwrap();
    let (mut next_ckpt, mut injected) = (20 * SECOND, false);
    while s.record().accepted().time() < ats(80) {
        if !injected && s.record().accepted().time() >= ats(36) {
            fail_store.fail_next_keep();
            injected = true;
        }
        s = step_accepted(s);
        fold.advance(&s).unwrap();
        if s.record().accepted().time().nanoseconds() >= next_ckpt {
            let _ = fail_store.record_checkpoint(&s);
            next_ckpt += 20 * SECOND;
        }
        fail_store.trim_before(fold.oldest_open_window_start(), fold.oldest_retained_revision());
    }
    fail_store.finish();
    let sl = fail_store.listing();
    let sfr = sl.flight_recorder.unwrap();
    assert!(matches!(sfr.trigger, FlightRecorderTrigger::StoreFailure { .. }));
    assert!(sfr.from_checkpoint_time <= ats(16));
    let second = fail_store
        .latch_flight_recorder(
            FlightRecorderTrigger::ReplayDivergence,
            Some(ats(60)),
            s.record().revision(),
            s.record().seal().digest(),
        )
        .unwrap();
    assert_eq!(
        (second.trigger, second.from_checkpoint_revision),
        (sfr.trigger, sfr.from_checkpoint_revision)
    );
    assert_eq!(
        sl.complete_link_revisions,
        (sfr.from_checkpoint_revision + 1..=sfr.last_head_revision).collect::<Vec<_>>()
    );
    let _ = ret_fr(&fail_store, case.body(), &s_id);

    let p_core = ref_core(2);
    let sh_core = PerturbedCore {
        inner: ref_core(2),
        perturb_after_s: 40,
    };
    let (d_store, sh_store) = (RollingStore::new(), MemoryStore::default());
    let mut pr = case.admit(&p_core, &d_store).unwrap();
    let mut sh = case.admit(&sh_core, &sh_store).unwrap();
    let d_id = pr.record().identity().clone();
    d_store.record_checkpoint(&pr).unwrap();
    let mut next_ckpt = 20 * SECOND;
    while pr.record().accepted().time() < ats(80) {
        pr = step_accepted(pr);
        sh = step_accepted(sh);
        if pr.record().seal() != sh.record().seal() {
            d_store.latch_flight_recorder(
                FlightRecorderTrigger::ReplayDivergence,
                Some(pr.record().accepted().time()),
                pr.record().revision(),
                pr.record().seal().digest(),
            );
        }
        if pr.record().accepted().time().nanoseconds() >= next_ckpt {
            d_store.record_checkpoint(&pr).unwrap();
            next_ckpt += 20 * SECOND;
        }
    }
    d_store.finish();
    let dfr = d_store.listing().flight_recorder.unwrap();
    assert_eq!(
        (dfr.trigger, dfr.from_checkpoint_time),
        (FlightRecorderTrigger::ReplayDivergence, ats(40))
    );
    let _ = ret_fr(&d_store, case.body(), &d_id);
}

#[test]
fn a_revision_between_checkpoints_replays_forward_and_regeneration_checks_every_witness() {
    let case = res_case(&[(b"sip", 12, 30, 0.5)]);
    let policy = pol(&case, 40, 120, 100.0);
    let (core, store) = (ref_core(3), RollingStore::new());
    let out = roll_ok(&case, &core, &store, 120, &policy, 30);
    let orig_cert = out.certificate.unwrap();
    assert!(out.listing.complete_link_revisions.is_empty());
    let fin = completed(out.status);
    let (id, seals) = (fin.record().identity().clone(), store.witness_seals());
    let trev = 15u64;
    assert!(!out.listing.checkpoint_revisions.contains(&trev));
    let prior = store.checkpoint_at_or_before_revision(trev).unwrap();
    assert!(prior.revision < trev);
    let (fresh, w_before) = (ref_core(3), store.listing().witness_count);
    let sink1 = MemoryStore::default();
    let rep1 = ReplayStore::from_rolling(&store, &sink1);
    let from = prior.revision as usize;
    let at_t = regen_from(
        case.body(),
        &fresh,
        &rep1,
        &prior.checkpoint,
        &id,
        &seals[from..trev as usize],
        Some(&out.event_log),
    )
    .unwrap();
    assert_eq!(
        (at_t.build.as_str(), at_t.steps_verified),
        ("nightingale-nc95-test", trev - prior.revision)
    );
    assert_eq!(
        (
            at_t.session.record().revision(),
            at_t.session.record().seal().digest()
        ),
        (trev, seals[(trev - 1) as usize])
    );

    let div = PerturbedCore {
        inner: ref_core(3),
        perturb_after_s: 0,
    };
    let sink2 = MemoryStore::default();
    let rep2 = ReplayStore::from_rolling(&store, &sink2);
    let ref_err = regen_from(
        case.body(),
        &div,
        &rep2,
        &prior.checkpoint,
        &id,
        &seals[from..trev as usize],
        Some(&out.event_log),
    )
    .err();
    assert!(matches!(&ref_err, Some(RegenerationError::Diverged(f)) if f.revision == prior.revision + 1));
    assert_eq!(store.listing().witness_count, w_before);

    let rev0 = store.checkpoint_at_revision(0).unwrap();
    let (r_sink, r_core) = (MemoryStore::default(), ref_core(3));
    let r_rep = ReplayStore::from_rolling(&store, &r_sink);
    let reg = regen_from(
        case.body(),
        &r_core,
        &r_rep,
        &rev0.checkpoint,
        &id,
        &seals,
        Some(&out.event_log),
    )
    .unwrap();
    assert_eq!(
        (reg.build.as_str(), reg.steps_verified),
        ("nightingale-nc95-test", seals.len() as u64)
    );
    assert_eq!(reg.session.record().digests(), fin.record().digests());
    let parsed = reg
        .session
        .conservation()
        .newest_first()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .len();
    assert_eq!(parsed, seals.len());
    let r_cert = certify(&reg.session.conservation(), &policy).unwrap();
    assert_eq!(format!("{r_cert:?}"), format!("{orig_cert:?}"));

    let bad_c = PerturbedCore {
        inner: ref_core(3),
        perturb_after_s: 30,
    };
    let b_sink = MemoryStore::default();
    let b_rep = ReplayStore::from_rolling(&store, &b_sink);
    match regen_from(
        case.body(),
        &bad_c,
        &b_rep,
        &rev0.checkpoint,
        &id,
        &seals,
        Some(&out.event_log),
    )
    .err()
    .unwrap()
    {
        RegenerationError::Diverged(f) => {
            assert_eq!(f.build, "nightingale-nc95-test");
            assert!(
                f.revision > 1 && f.actual_seal != f.expected_seal && f.actual_witness != f.expected_witness
            );
        }
        other => panic!("unexpected {other:?}"),
    }

    let miss_w = TamperedWitnessStore {
        inner: &store,
        altered: None,
        missing: Some(seals[4]),
    };
    let m_sink = MemoryStore::default();
    let m_rep = ReplayStore::new(&miss_w, &m_sink).with_originating_build(store.build_id());
    let m_src = RegenerationSource {
        from_checkpoint: &rev0.checkpoint,
        expected: &id,
        expected_seals: &seals,
        event_log: Some(&out.event_log),
    };
    assert_eq!(
        regenerate(case.body(), &r_core, &m_rep, m_src).err(),
        Some(RegenerationError::WitnessMissing { revision: 5 })
    );
}

#[test]
fn a_shared_rolling_store_serves_each_session_its_own_link_for_a_seal() {
    let case = res_case(&[(b"sip", 4, 30, 0.5)]);
    let core = ref_core(2);
    let other = PerturbedCore {
        inner: ref_core(2),
        perturb_after_s: 0,
    };
    let store = RollingStore::new();
    let mut a = case.admit(&core, &store).unwrap();
    let (mut seals, mut at5) = (Vec::new(), None);
    for _ in 0..10 {
        a = step_accepted(a);
        seals.push(a.record().seal().digest());
        if a.record().revision() == 5 {
            at5 = Some(a.checkpoint().unwrap());
        }
    }
    let id = a.record().identity().clone();
    let b = step_accepted(Session::resume(&at5.unwrap(), &id, case.body(), &other, &store).unwrap());
    assert_ne!(b.record().seal().digest(), seals[5]);
    assert!(
        a.conservation()
            .newest_first()
            .collect::<Result<Vec<_>, _>>()
            .is_ok()
    );
    assert!(
        b.conservation()
            .newest_first()
            .collect::<Result<Vec<_>, _>>()
            .is_ok()
    );
    store.trim_before(None, Some(7));
    assert_eq!(store.listing().complete_link_revisions, vec![7, 8, 9, 10]);

    // Custom LinkBackend round-trip + persistent failure.
    struct XorBackend {
        frames: BTreeMap<(u64, Digest), Vec<u8>>,
        fail_at: Option<u64>,
    }
    impl XorBackend {
        fn flip(bytes: &[u8]) -> Vec<u8> {
            bytes.iter().map(|b| b ^ 0x5A).collect()
        }
    }
    impl LinkBackend for XorBackend {
        fn get(&self, rev: u64, seal: &Digest) -> Option<Vec<u8>> {
            self.frames.get(&(rev, *seal)).map(|r| Self::flip(r))
        }
        fn put(&mut self, rev: u64, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
            if self.fail_at == Some(rev) {
                return Err(CheckpointError::StoreFailed { seal });
            }
            self.frames.insert((rev, seal), Self::flip(link));
            Ok(())
        }
        fn remove_below(&mut self, min_rev: u64) -> Vec<Digest> {
            let kept = self.frames.split_off(&(min_rev, Digest::from_bytes([0; 32])));
            core::mem::replace(&mut self.frames, kept)
                .into_keys()
                .map(|(_, s)| s)
                .collect()
        }
        fn retain_range(&mut self, revs: Option<RangeInclusive<u64>>) -> Vec<Digest> {
            let mut rem = Vec::new();
            match revs {
                Some(r) => self.frames.retain(|&(rv, s), _| {
                    let k = r.contains(&rv);
                    if !k {
                        rem.push(s);
                    }
                    k
                }),
                None => rem.extend(core::mem::take(&mut self.frames).into_keys().map(|(_, s)| s)),
            }
            rem
        }
        fn stored_bytes(&self) -> usize {
            self.frames.values().map(Vec::len).sum()
        }
        fn revisions(&self) -> Vec<u64> {
            self.frames.keys().map(|&(r, _)| r).collect()
        }
        fn latest(&self) -> Option<(u64, Digest)> {
            self.frames.keys().next_back().copied()
        }
    }
    let xb_case = res_case(&[(b"sip", 12, 30, 0.5)]);
    let xb_pol = pol(&xb_case, 40, 160, 100.0);
    let xb_store = RollingStore::with_backend(Box::new(XorBackend {
        frames: BTreeMap::new(),
        fail_at: None,
    }));
    let xb_out = roll_ok(&xb_case, &core, &xb_store, 160, &xb_pol, 20);
    assert!(xb_out.certificate.is_ok() && xb_out.listing.complete_link_revisions.is_empty());
    assert!(xb_out.listing.complete_link_bytes == 0 && xb_out.listing.witness_count > 64);

    let xf_store = RollingStore::with_backend(Box::new(XorBackend {
        frames: BTreeMap::new(),
        fail_at: Some(5),
    }));
    let xf_s = xb_case.admit(&core, &xf_store).unwrap();
    let xf_id = xf_s.record().identity().clone();
    let xf_err = run_rolling(xf_s, ats(10), &xb_pol, &xf_store, rolling_cfg(4)).err();
    assert!(matches!(
        xf_err,
        Some(RollingError::Checkpoint(CheckpointError::StoreFailed { .. }))
    ));
    let xfr = xf_store.flight_recorder().unwrap();
    assert!(matches!(xfr.trigger, FlightRecorderTrigger::StoreFailure { .. }) && xfr.last_head_revision == 4);
    let _ = ret_fr(&xf_store, xb_case.body(), &xf_id);
}

#[test]
fn a_complete_closure_passing_run_rechecks_loosened_drift_from_worst_drift_and_requires_rerun_on_failure() {
    let case = res_case(&[(b"meal", 30, 70, 1.0)]);
    let basis = case.body().conserved_basis();
    let water = basis.ids().next().unwrap();
    let (tight, loose, still_tight) = (
        pol(&case, 40, 120, 10.0),
        pol(&case, 40, 120, 100.0),
        pol(&case, 40, 120, 20.0),
    );
    let (core, store) = (ref_core(2), RollingStore::new());
    let out = roll_ok(&case, &core, &store, 120, &tight, 30);
    assert_eq!(out.certificate.unwrap_err().check(), CertificateCheck::Drift);
    let tally = out.drift_tally.unwrap();
    assert_eq!(tally.recheck(&tight, &loose), DriftRecheck::Passes);
    assert_eq!(
        tally.recheck(&tight, &still_tight),
        DriftRecheck::NeedsRerun { quantity: water }
    );

    let fin = completed(out.status);
    let rev0 = store.checkpoint_at_revision(0).unwrap();
    let (r_sink, r_core, seals) = (MemoryStore::default(), ref_core(2), store.witness_seals());
    let r_rep = ReplayStore::from_rolling(&store, &r_sink);
    let reg = regen_from(
        case.body(),
        &r_core,
        &r_rep,
        &rev0.checkpoint,
        fin.record().identity(),
        &seals,
        Some(&out.event_log),
    )
    .unwrap();
    let l_cert = certify(&reg.session.conservation(), &loose).unwrap();
    assert_eq!(
        certify(&reg.session.conservation(), &still_tight)
            .unwrap_err()
            .check(),
        CertificateCheck::Drift
    );
    assert_eq!(l_cert.recheck_drift(&loose, &loose), DriftRecheck::Passes);
    assert_eq!(
        l_cert.recheck_drift(&loose, &still_tight),
        DriftRecheck::NeedsRerun { quantity: water }
    );
    assert_eq!(
        l_cert.recheck_drift(&pol(&case, 40, 120, 101.0), &loose),
        DriftRecheck::IncompatiblePolicy
    );
    for incompatible in [
        pol(&case, 50, 120, 100.0),
        policy_for(basis, 40, 120, 2e-9, 1e-12, 100.0),
        policy_for(basis, 40, 120, 1e-9, 2e-12, 100.0),
        pol(&case, 40, 120, 100.0)
            .admitting_row_rounding(case.body(), 7)
            .unwrap(),
        pol(&case, 40, 120, 100.0)
            .between_edges(
                EdgeWindows::new(phase_slot(), 0, nz_s(10), 20 * SECOND),
                Vec::new(),
            )
            .unwrap(),
    ] {
        assert_eq!(
            l_cert.recheck_drift(&loose, &incompatible),
            DriftRecheck::IncompatiblePolicy
        );
    }
}

#[test]
fn a_retained_span_refuses_tampered_prefix_witnesses_trimmed_span_links_and_reproduces_stopped_rhythm() {
    let (breath, bed) = breathing_body();
    let policy = breath_policy(&breath, 20, 40, 0, 6, 9, 100.0);
    let evs = vec![room_ev(b"go", 0, false, true), room_ev(b"hold", 18, false, false)];
    let (store, core) = (RollingStore::new(), ReferenceIntegrator::new(250_000_000));
    let s = admit_fixture(
        &breath,
        breathing_packet(bed, 0.0),
        BoundaryPort::new(evs).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let out = run_rolling(s, ats(30), &policy, &store, rolling_cfg(5)).unwrap();
    let fin = completed(out.status);
    let id = fin.record().identity();
    let fr = out.listing.flight_recorder.unwrap();
    assert_eq!(
        fr.trigger,
        FlightRecorderTrigger::CertificateFailure(CertificateCheck::RhythmStopped)
    );
    assert!(fr.from_checkpoint_revision > 0);
    let ret = ret_fr(&store, &breath, id);
    let l_err = certify_flight_recorder(&ret, &policy).unwrap_err();
    assert_eq!(l_err.check(), CertificateCheck::RhythmStopped);
    assert_eq!(l_err.window(), Interval::new(ats(18), ats(30)));

    let from_c = store.checkpoint_at_revision(fr.from_checkpoint_revision).unwrap();
    let e_seal = store.witness_seals()[0];
    let gw = store.resolve_witness(&e_seal).unwrap();
    let bad_p = TamperedWitnessStore {
        inner: &store,
        altered: Some((
            e_seal,
            Witness::new(gw.previous(), gw.image(), flip0(gw.ledger())),
        )),
        missing: None,
    };
    assert_eq!(
        ng_record::retained_span(
            &breath,
            id,
            &from_c.checkpoint,
            fr.last_head_seal,
            fr.last_head_revision,
            &bad_p
        )
        .err(),
        Some(CheckpointError::HistoryAltered { seal: e_seal })
    );

    struct TrimmedSpan<'a>(&'a RollingStore, Digest);
    impl HistoryStore for TrimmedSpan<'_> {
        fn resolve(&self, s: &Digest) -> Option<Vec<u8>> {
            if *s == self.1 { None } else { self.0.resolve(s) }
        }
        fn keep(&self, s: Digest, l: &[u8]) -> Result<(), CheckpointError> {
            self.0.keep(s, l)
        }
        fn resolve_witness(&self, s: &Digest) -> Option<Witness> {
            self.0.resolve_witness(s)
        }
    }
    let miss_sp = TrimmedSpan(&store, fr.last_head_seal);
    assert_eq!(
        ng_record::retained_span(
            &breath,
            id,
            &from_c.checkpoint,
            fr.last_head_seal,
            fr.last_head_revision,
            &miss_sp
        )
        .err(),
        Some(CheckpointError::HistoryTrimmed {
            seal: fr.last_head_seal
        })
    );
    assert_eq!(
        ng_record::retained_span(
            &breath,
            id,
            &from_c.checkpoint,
            fr.from_checkpoint_seal,
            fr.from_checkpoint_revision - 1,
            &store,
        )
        .err(),
        Some(CheckpointError::NotOnThisBranch)
    );
}

#[test]
fn a_passing_settled_rhythm_run_does_not_latch_the_flight_recorder_and_trims_all_links() {
    let (breath, bed) = breathing_body();
    let policy = breath_policy(&breath, 10, 40, 10, 10, 15, 100.0);
    let evs = vec![room_ev(b"steady", 0, false, true)];
    let (store, core) = (RollingStore::new(), ReferenceIntegrator::new(250_000_000));
    let s = admit_fixture(
        &breath,
        breathing_packet(bed, 0.0),
        BoundaryPort::new(evs).unwrap(),
        &core,
        &store,
    )
    .unwrap();
    let out = run_rolling(s, ats(40), &policy, &store, rolling_cfg(10)).unwrap();
    assert!(out.certificate.is_ok() && out.listing.flight_recorder.is_none());
    assert!(out.listing.complete_link_revisions.is_empty() && out.listing.witness_count > 0);
}

#[test]
fn a_flight_recorder_suffix_uses_its_last_edge_for_open_tails_and_never_falsely_stops_healthy_breathing() {
    let (breath, bed) = breathing_body();
    let s_pol = breath_policy(&breath, 10, 20, 0, 6, 9, 100.0);
    let s_evs = vec![room_ev(b"go", 0, false, true), room_ev(b"hold", 18, false, false)];
    let (s_store, core) = (RollingStore::new(), ReferenceIntegrator::new(250_000_000));
    let ss = admit_fixture(
        &breath,
        breathing_packet(bed, 0.0),
        BoundaryPort::new(s_evs).unwrap(),
        &core,
        &s_store,
    )
    .unwrap();
    let s_out = run_rolling(ss, ats(30), &s_pol, &s_store, rolling_cfg(5)).unwrap();
    let s_fin = completed(s_out.status);
    let f_err = s_out.certificate.unwrap_err();
    let s_ret = ret_fr(&s_store, &breath, s_fin.record().identity());
    let l_err = certify_flight_recorder(&s_ret, &s_pol).unwrap_err();
    assert_eq!(
        (f_err.check(), l_err.check()),
        (CertificateCheck::RhythmStopped, CertificateCheck::RhythmStopped)
    );
    assert_eq!(
        (l_err.window(), f_err.window()),
        (Interval::new(ats(18), ats(30)), l_err.window())
    );

    let h_store = RollingStore::new();
    let mut hs = admit_fixture(
        &breath,
        breathing_packet(bed, 0.0),
        BoundaryPort::new(vec![room_ev(b"steady", 0, false, true)]).unwrap(),
        &core,
        &h_store,
    )
    .unwrap();
    let mut ck15 = None;
    while hs.record().accepted().time() < ats(23) {
        hs = step_accepted(hs);
        if ck15.is_none() && hs.record().accepted().time() >= ats(15) {
            ck15 = Some(hs.checkpoint().unwrap());
        }
    }
    let h_ret = ng_record::retained_span(
        &breath,
        hs.record().identity(),
        &ck15.unwrap(),
        hs.record().seal().digest(),
        hs.record().revision(),
        &h_store,
    )
    .unwrap();
    let span = h_ret.span().unwrap();
    assert!(h_ret.from_revision() > 0 && span.length_ns() > 5 * SECOND && span.length_ns() < 10 * SECOND);

    let h_pol = breath_policy(&breath, 4, 20, 0, 10, 5, 100.0);
    let cert = certify_flight_recorder(&h_ret, &h_pol).unwrap();
    let rhy = cert.rhythm().unwrap();
    assert_eq!((rhy.judged(), rhy.last_close()), (0, None));

    let sf_pol = breath_policy(&breath, 10, 20, 0, 10, 5, 100.0);
    assert_eq!(
        certify_flight_recorder(&h_ret, &sf_pol).unwrap_err().check(),
        CertificateCheck::Coverage
    );
}

#[test]
fn a_charge_drift_failure_refuses_drift_recheck_pass_even_when_other_bounds_loosen() {
    let (body, packet) = sodium_body();
    let basis = body.conserved_basis();
    let charge_id = basis.ids().find(|q| q.book() == Book::Charge).unwrap();
    let mk_pol = |na_drift: f64| {
        let qs = basis
            .ids()
            .map(|q| match q.book() {
                Book::Of(Species::Water) => {
                    QuantityPolicy::new::<Water>(q, measure(1e-9), measure(1e-12), measure(100.0)).unwrap()
                }
                Book::Of(Species::Sodium) => {
                    QuantityPolicy::new::<Sodium>(q, measure(1e-9), measure(1e-12), measure(na_drift))
                        .unwrap()
                }
                Book::Charge => QuantityPolicy::charge(q, measure(1e-9), measure(1e-12)).unwrap(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        let wins = SlidingWindows::new(nz_s(20), 60 * SECOND).unwrap();
        CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, wins).unwrap()
    };
    let (tight, loose) = (mk_pol(0.25), mk_pol(100.0));
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"na-load")),
        ats(10),
        BoundaryInput::Sodium(Delivered {
            boundary: "gut sodium",
            amount: measure::<Sodium>(2.0),
            ends: ats(50),
        }),
    );
    let (core, store) = (ref_core(2), RollingStore::new());
    let s = admit_fixture(&body, packet, BoundaryPort::new(vec![ev]).unwrap(), &core, &store).unwrap();
    let out = run_rolling(s, ats(60), &tight, &store, rolling_cfg(20)).unwrap();
    assert_eq!(out.certificate.unwrap_err().check(), CertificateCheck::Drift);
    assert_eq!(
        out.drift_tally.unwrap().recheck(&tight, &loose),
        DriftRecheck::NeedsRerun { quantity: charge_id }
    );
}

#[test]
fn run_rolling_refuses_foreign_store_hash_mismatch_and_empty_or_mismatched_build_id() {
    let case = res_case(&[]);
    let (policy, core) = (pol(&case, 10, 20, 100.0), ref_core(2));
    let cfg_id = |id: &str| RollingConfig {
        build_id: String::from(id),
        ..rolling_cfg(10)
    };

    let (sa, sb) = (RollingStore::new(), RollingStore::new());
    let fa = case.admit(&core, &sa).unwrap();
    assert!(matches!(
        run_rolling(fa, ats(20), &policy, &sb, rolling_cfg(10)).err(),
        Some(RollingError::ForeignStore)
    ));
    assert!(sb.listing().checkpoint_revisions.is_empty() && sb.listing().witness_count == 0);

    let sha_s = RollingStore::with_hash(RecordHash::Sha256);
    let v2s = case.admit(&core, &sha_s).unwrap();
    assert!(matches!(
        run_rolling(v2s, ats(20), &policy, &sha_s, rolling_cfg(10)).err(),
        Some(RollingError::HashMismatch)
    ));

    let emp_s = RollingStore::new();
    let es = case.admit(&core, &emp_s).unwrap();
    assert!(matches!(
        run_rolling(es, ats(20), &policy, &emp_s, cfg_id("")).err(),
        Some(RollingError::EmptyBuildId)
    ));

    let shared = RollingStore::new();
    let out1 = run_rolling(
        case.admit(&core, &shared).unwrap(),
        ats(20),
        &policy,
        &shared,
        cfg_id("build-alpha"),
    )
    .unwrap();
    assert_eq!(out1.build_id, "build-alpha");
    assert_eq!(shared.build_id().as_deref(), Some("build-alpha"));
    assert_eq!(out1.listing.build_id.as_deref(), Some("build-alpha"));

    assert!(matches!(
        run_rolling(
            case.admit(&core, &shared).unwrap(),
            ats(20),
            &policy,
            &shared,
            cfg_id("build-beta")
        )
        .err(),
        Some(RollingError::BuildMismatch)
    ));

    let fin = completed(out1.status);
    let rev0 = shared.checkpoint_at_revision(0).unwrap();
    let sink = MemoryStore::default();
    let no_build = ReplayStore::new(&shared, &sink);
    let src = RegenerationSource {
        from_checkpoint: &rev0.checkpoint,
        expected: fin.record().identity(),
        expected_seals: &shared.witness_seals(),
        event_log: None,
    };
    assert_eq!(
        regenerate(case.body(), &core, &no_build, src).err(),
        Some(RegenerationError::BuildMissing)
    );
}

#[test]
fn a_store_failure_on_the_final_step_flushes_or_fails_instead_of_claiming_zero_witnesses() {
    let case = res_case(&[]);
    let (policy, core, store) = (pol(&case, 2, 2, 100.0), ref_core(2), RollingStore::new());
    let s = case.admit(&core, &store).unwrap();
    store.fail_next_keep();
    let out = run_rolling(s, ats(2), &policy, &store, rolling_cfg(10)).unwrap();
    let fin = completed(out.status);
    assert_eq!(
        (fin.record().oldest_unkept(), out.listing.witness_count),
        (None, 1)
    );
    assert!(matches!(
        out.listing.flight_recorder.as_ref().map(|fr| fr.trigger),
        Some(FlightRecorderTrigger::StoreFailure { .. })
    ));
    assert!(certify_flight_recorder(&ret_fr(&store, case.body(), fin.record().identity()), &policy).is_ok());
}

#[test]
fn an_admit_withheld_run_logs_late_inputs_and_regenerates_from_any_checkpoint_using_its_event_log() {
    let case = res_case(&[(b"late-sip", 20, 40, 1.0)]);
    let evs = case.events().unwrap();
    assert_eq!(evs.len(), 1);
    let late = AuthorizedInput::from_command_receipt(Digest::of_canonical(b"cmd-late-sip"), evs[0].clone());
    let (policy, core, store) = (pol(&case, 20, 60, 100.0), ref_core(2), RollingStore::new());
    let s = case.admit_withheld(&core, &store).unwrap();
    let cfg = RollingConfig {
        build_id: String::from("nightingale-event-log-test"),
        checkpoint_every_ns: nz_s(8),
        late_inputs: vec![ScheduledInput {
            at_revision: 5,
            input: late,
        }],
        after_failure: AfterFailure::KeepToTheEnd,
    };
    let out = run_rolling(s, ats(60), &policy, &store, cfg).unwrap();
    assert!(out.certificate.is_ok() && out.build_id == "nightingale-event-log-test");
    let fin = completed(out.status);
    let id = fin.record().identity().clone();
    assert_eq!(out.step_trace.len(), out.listing.witness_count);
    assert_eq!(out.event_log.identity().digest(), id.digest());
    assert_eq!(out.event_log.events().len(), 1);
    assert_eq!(
        (
            out.event_log.events()[0].revision,
            out.event_log.events()[0].input.event().at()
        ),
        (5, ats(20))
    );

    let (seals, rev0, ck4) = (
        store.witness_seals(),
        store.checkpoint_at_revision(0).unwrap(),
        store.checkpoint_at_revision(4).unwrap(),
    );
    let s_full = MemoryStore::default();
    let rep_full = ReplayStore::from_rolling(&store, &s_full);
    let r_full = regen_from(
        case.body(),
        &core,
        &rep_full,
        &rev0.checkpoint,
        &id,
        &seals,
        Some(&out.event_log),
    )
    .unwrap();
    assert_eq!(r_full.build, "nightingale-event-log-test");
    assert_eq!(r_full.session.record().digests(), fin.record().digests());

    let s_mid = MemoryStore::default();
    let rep_mid = ReplayStore::from_rolling(&store, &s_mid);
    let r_mid = regen_from(
        case.body(),
        &core,
        &rep_mid,
        &ck4.checkpoint,
        &id,
        &seals[4..],
        Some(&out.event_log),
    )
    .unwrap();
    assert_eq!(r_mid.session.record().digests(), fin.record().digests());

    let s_omit = MemoryStore::default();
    let rep_omit = ReplayStore::from_rolling(&store, &s_omit);
    assert!(matches!(
        regen_from(case.body(), &core, &rep_omit, &ck4.checkpoint, &id, &seals[4..], None).err(),
        Some(RegenerationError::Diverged(f)) if f.build == "nightingale-event-log-test"
    ));

    let o_case = TwoReservoirs::delivering([measure(400.0), measure(600.0)], Vec::new()).unwrap();
    let o_store = MemoryStore::default();
    let wrong_log = EventLog::new(o_case.admit(&core, &o_store).unwrap().record().identity().clone());
    let s_wrong = MemoryStore::default();
    let rep_wrong = ReplayStore::from_rolling(&store, &s_wrong);
    assert_eq!(
        regen_from(
            case.body(),
            &core,
            &rep_wrong,
            &rev0.checkpoint,
            &id,
            &seals,
            Some(&wrong_log)
        )
        .err(),
        Some(RegenerationError::Checkpoint(CheckpointError::IdentityMismatch))
    );
}

#[test]
fn retained_span_streams_in_bounded_pages_and_refuses_invented_windows_on_one_window_suffix() {
    let case = res_case(&[(b"slow-drift", 20, 180, 1.0)]);
    let (policy, core, store) = (pol(&case, 20, 180, 5.0), ref_core(1), RollingStore::new());
    let out = roll_ok(&case, &core, &store, 180, &policy, 10);
    let f_err = out.certificate.unwrap_err();
    let fin = completed(out.status);
    let fr = out.listing.flight_recorder.unwrap();
    assert!(fr.last_head_revision - fr.from_checkpoint_revision > 140);
    let ret = ret_fr(&store, case.body(), fin.record().identity());
    let seg_b = ret
        .from(ret.span().unwrap().start())
        .next()
        .unwrap()
        .unwrap()
        .1
        .heap_bytes();
    assert!(ret.memory_bytes() < seg_b * 10 + 4096);
    let l_err = certify_flight_recorder(&ret, &policy).unwrap_err();
    assert_eq!((l_err.check(), l_err.window()), (f_err.check(), f_err.window()));

    let one_w = pol(&case, 10, 10, 5.0);
    let ck20 = store.checkpoint_at_revision(20).unwrap();
    let suf = ng_record::retained_span(
        case.body(),
        fin.record().identity(),
        &ck20.checkpoint,
        fin.record().seal().digest(),
        fin.record().revision(),
        &store,
    )
    .unwrap();
    assert!(suf.from_revision() > 0);
    assert_eq!(
        certify_flight_recorder(&suf, &one_w).unwrap_err().check(),
        CertificateCheck::Coverage
    );
}

#[test]
fn a_shared_store_anchors_and_advances_the_flight_recorder_on_one_chain_only() {
    let case = res_case(&[(b"sip", 4, 30, 0.5)]);
    let ca = ref_core(2);
    let cb = PerturbedCore {
        inner: ref_core(2),
        perturb_after_s: 0,
    };
    let store = RollingStore::new();
    let mut a = case.admit(&ca, &store).unwrap();
    store.record_checkpoint(&a).unwrap();
    let mut ck5 = None;
    for _ in 0..8 {
        a = step_accepted(a);
        if a.record().revision() == 5 {
            ck5 = Some(a.checkpoint().unwrap());
        }
        if a.record().revision() == 6 {
            store.record_checkpoint(&a).unwrap();
        }
    }
    let id = a.record().identity().clone();
    let mut b = Session::resume(&ck5.unwrap(), &id, case.body(), &cb, &store).unwrap();
    for _ in 0..3 {
        b = step_accepted(b);
        if b.record().revision() == 6 {
            store.record_checkpoint(&b).unwrap();
        }
    }
    let (b8_rev, b8_seal) = (b.record().revision(), b.record().seal().digest());
    let b6_t = store
        .checkpoint_at_revision(6)
        .unwrap()
        .time
        .max(b.record().accepted().time());
    let latched = store
        .latch_flight_recorder(
            FlightRecorderTrigger::ReplayDivergence,
            Some(b6_t),
            b8_rev,
            b8_seal,
        )
        .unwrap();
    assert_eq!(latched.from_checkpoint_revision, 6);
    assert_ne!(
        latched.from_checkpoint_seal,
        store.checkpoint_at_revision(6).unwrap().seal
    );

    a = step_accepted(a);
    let _ = store.latch_flight_recorder(
        FlightRecorderTrigger::ReplayDivergence,
        Some(a.record().accepted().time()),
        a.record().revision(),
        a.record().seal().digest(),
    );
    let fr = store.flight_recorder().unwrap();
    assert_eq!((fr.last_head_revision, fr.last_head_seal), (b8_rev, b8_seal));
    let ret = ret_fr(&store, case.body(), &id);
    assert_eq!((ret.from_revision(), ret.seal().base), (6, b8_seal));
}

#[test]
fn a_v1_sha256_run_imports_hashes_trims_and_resumes_ngcheck1_checkpoints_without_changing_format() {
    const V1_CKPT_0: &str = concat!(
        "6e67636865636b317eec50e01192ec46e1ad708a19df68054e7b5a9de08e5a533e0464b8d9e8150200000000",
        "0000022ba1c6ba75453ca162c2f45bb119873c60aa461d311d3b5ba20434a4b0f99c6b250000000000000000",
        "cc271c2eef942faa880aa857bdd7e44896ef41dba4f523f2d05f7508b0175e93000000000000000000000000",
        "000001c300000000000000136e672d636f6e747261637420696d616765203100000000000000000000000000",
        "000002411e8c50000000000000000000000000411e7cb0000000000000000000000000000000000000000000",
        "00000000000000000000000000000000000000000000000000000000000000a88b7bcf57bfea7e58366db917",
        "ca9c5fd0dafc1ce80c51bc6427ea54e75116e300000000000000000000000000000000000000000000000000",
        "0000000000000000000000000000000000000000000001c96c6d5be8d08a12e7b5cdc1b207fa6b2430974c86",
        "803d8891675e76fd992c2000000009502f9000000000000000000000000000000000086578746572696f7240",
        "590000000000000000000df8475800000000000000000000000000000000000000000000000001bf6870b53f",
        "d7c4e2b637b73fd906a4e2584c26516a6033c97fd4aac7bb0eb775a16338610d4e12a796c536301a21e90758",
        "99055e98f9dd1f2dad6b4805c3c92c00000000000000033ff00000000000003ff00000000000003f50624dd2",
        "f1a9fc0000000000000002411e8c5000000000411e7cb00000000000000000000000023ff00000000000003f",
        "f00000000000000000000000000000a1c6ba75453ca162c2f45bb119873c60aa461d311d3b5ba20434a4b0f9",
        "9c6b2500000000000000000000000000000001412e848000000000000000000000000077797bb700bdb46ebb",
        "d4c246f6554d9cc633d75ad39c870f07440f238d632e1d",
    );
    let hex = |c: u8| (c as char).to_digit(16).unwrap() as u8;
    let v1_bytes: Vec<u8> = V1_CKPT_0
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| hex(p[0]) * 16 + hex(p[1]))
        .collect();
    let v1_zero = Checkpoint::from_bytes(v1_bytes);
    let case = TwoReservoirs::delivering(
        [measure(500_500.0), measure(499_500.0)],
        vec![delivery(b"input", 40, 60, 5.0)],
    )
    .unwrap()
    .until(ats(200));
    let (core, tmp) = (ref_core(8), MemoryStore::default());
    let id = case.admit(&core, &tmp).unwrap().record().identity().clone();
    let store = RollingStore::with_hash(RecordHash::Sha256);
    let s = Session::resume(&v1_zero, &id, case.body(), &core, &store).unwrap();
    assert_eq!(s.record().record_hash(), RecordHash::Sha256);
    let policy = policy_for(case.body().conserved_basis(), 40, 160, 1e-6, 1e-9, 200.0);
    let out = run_rolling(s, ats(160), &policy, &store, rolling_cfg(40)).unwrap();
    assert!(out.certificate.is_ok() && out.listing.complete_link_revisions.is_empty());
    let fin = completed(out.status);
    let last_c = store
        .checkpoint_at_or_before_revision(fin.record().revision())
        .unwrap();
    let l_raw = last_c.checkpoint.as_bytes();
    assert!(last_c.revision > 5 && &l_raw[..8] == b"ngcheck1" && trailer_offset(l_raw) == l_raw.len());

    store.reset_resolve_calls();
    let fresh = ref_core(8);
    let res = Session::resume(&last_c.checkpoint, &id, case.body(), &fresh, &store).unwrap();
    assert_eq!(
        (
            res.record().revision(),
            res.record().seal().digest(),
            store.resolve_calls()
        ),
        (last_c.revision, last_c.seal, 2)
    );

    let imp_src = MemoryStore::default();
    let sv1 = step_accepted(Session::resume(&v1_zero, &id, case.body(), &core, &imp_src).unwrap());
    let seal1 = sv1.record().seal().digest();
    let imp = RollingStore::with_hash(RecordHash::Sha256);
    imp.keep(seal1, &imp_src.resolve(&seal1).unwrap()).unwrap();
    assert_eq!(
        imp.resolve_witness(&seal1).unwrap().seal(RecordHash::Sha256, 1),
        seal1
    );
}

#[test]
fn a_one_window_run_keeps_trimming_after_its_single_window_closes() {
    let case = res_case(&[]);
    let (policy, core, store) = (pol(&case, 20, 20, 100.0), ref_core(2), RollingStore::new());
    let mut s = case.admit(&core, &store).unwrap();
    store.record_checkpoint(&s).unwrap();
    let mut fold = CertificateFold::open(&s, &policy).unwrap();
    let (mut next_ckpt, mut trimmed) = (20 * SECOND, false);
    while s.record().accepted().time() < ats(100) {
        s = step_accepted(s);
        fold.advance(&s).unwrap();
        if s.record().accepted().time().nanoseconds() >= next_ckpt {
            store.record_checkpoint(&s).unwrap();
            next_ckpt += 20 * SECOND;
        }
        store.trim_before(fold.oldest_open_window_start(), fold.oldest_retained_revision());
        if s.record().accepted().time() >= ats(60) {
            assert_eq!(
                (fold.oldest_open_window_start(), fold.oldest_retained_revision()),
                (None, None)
            );
            if store.listing().complete_link_revisions.len() < 12 {
                trimmed = true;
            }
        }
    }
    assert!(trimmed && fold.certificate().is_ok());
}

#[test]
fn run_rolling_with_replay_latches_replay_divergence_before_trimming() {
    let case = res_case(&[]);
    let policy = pol(&case, 20, 100, 100.0);
    let (c1, c2, ok_s, sh_s) = (
        ref_core(2),
        ref_core(2),
        RollingStore::new(),
        MemoryStore::default(),
    );
    let ok_out = run_rolling_with_replay(
        case.admit(&c1, &ok_s).unwrap(),
        case.admit(&c2, &sh_s).unwrap(),
        ats(100),
        &policy,
        &ok_s,
        rolling_cfg(20),
    )
    .unwrap();
    assert!(
        ok_out.certificate.is_ok()
            && ok_out.listing.flight_recorder.is_none()
            && ok_out.listing.complete_link_revisions.is_empty()
    );

    let pc = ref_core(2);
    let dc = PerturbedCore {
        inner: ref_core(2),
        perturb_after_s: 40,
    };
    let (ds, dsh) = (RollingStore::new(), MemoryStore::default());
    let pr = case.admit(&pc, &ds).unwrap();
    let id = pr.record().identity().clone();
    let d_out = run_rolling_with_replay(
        pr,
        case.admit(&dc, &dsh).unwrap(),
        ats(100),
        &policy,
        &ds,
        rolling_cfg(20),
    )
    .unwrap();
    let fr = d_out.listing.flight_recorder.unwrap();
    assert_eq!(fr.trigger, FlightRecorderTrigger::ReplayDivergence);
    assert!(fr.from_checkpoint_time <= ats(20));
    assert_eq!(
        d_out.listing.complete_link_revisions,
        (fr.from_checkpoint_revision + 1..=fr.last_head_revision).collect::<Vec<_>>()
    );
    let _ = ret_fr(&ds, case.body(), &id);
}

#[test]
fn checkpoint_before_never_falls_back_past_window_start_and_missing_base_surfaces_error() {
    let case = res_case(&[(b"drift", 10, 60, 1.0)]);
    let (core, store) = (ref_core(2), RollingStore::new());
    let mut s = case.admit(&core, &store).unwrap();
    while s.record().accepted().time() < ats(20) {
        s = step_accepted(s);
    }
    store.record_checkpoint(&s).unwrap();
    assert!(store.checkpoint_before(ats(10)).is_none());
    let (rev, seal) = (s.record().revision(), s.record().seal().digest());
    assert!(
        store
            .latch_flight_recorder(
                FlightRecorderTrigger::CertificateFailure(CertificateCheck::Drift),
                Some(ats(10)),
                rev,
                seal,
            )
            .is_none()
    );
    store.finish();
    assert!(!store.listing().complete_link_revisions.is_empty());
    assert!(matches!(
        store.retained_flight_recorder(case.body(), s.record().identity()),
        Err(CheckpointError::HistoryMissing { .. })
    ));

    let r_store = RollingStore::new();
    let mut seed = case.admit(&core, &r_store).unwrap();
    while seed.record().accepted().time() < ats(20) {
        seed = step_accepted(seed);
    }
    let ck20 = seed.checkpoint().unwrap();
    let res = Session::resume(&ck20, seed.record().identity(), case.body(), &core, &r_store).unwrap();
    let err = run_rolling(res, ats(60), &pol(&case, 20, 60, 5.0), &r_store, rolling_cfg(20)).err();
    assert!(matches!(err, Some(RollingError::MissingCheckpoint { needed_at }) if needed_at < ats(20)));
}

#[test]
fn a_store_failure_on_step_one_of_a_continued_rolling_run_anchors_to_its_open_window() {
    let case = res_case(&[]);
    let (policy, core, store) = (pol(&case, 30, 40, 100.0), ref_core(2), RollingStore::new());
    let mut s = case.admit(&core, &store).unwrap();
    store.record_checkpoint(&s).unwrap();
    while s.record().revision() < 10 {
        s = step_accepted(s);
    }
    store.fail_next_keep();
    let out = run_rolling(s, ats(40), &policy, &store, rolling_cfg(20)).unwrap();
    let fr = out.listing.flight_recorder.unwrap();
    assert!(matches!(fr.trigger, FlightRecorderTrigger::StoreFailure { .. }));
    assert_eq!((fr.from_checkpoint_revision, fr.from_checkpoint_time), (0, at(0)));
    assert_eq!(
        out.listing.complete_link_revisions,
        (1..=fr.last_head_revision).collect::<Vec<_>>()
    );
}

#[test]
fn a_store_failure_on_a_shared_store_latches_the_failing_chains_head_and_extends_on_retry() {
    let case = res_case(&[(b"sip", 4, 30, 0.5)]);
    let ca = ref_core(2);
    let cb = PerturbedCore {
        inner: ref_core(2),
        perturb_after_s: 0,
    };
    let store = RollingStore::new();
    let mut a = case.admit(&ca, &store).unwrap();
    store.record_checkpoint(&a).unwrap();
    let mut ck5 = None;
    while a.record().revision() < 10 {
        a = step_accepted(a);
        if a.record().revision() == 5 {
            ck5 = Some(a.checkpoint().unwrap());
        }
    }
    let id = a.record().identity().clone();
    let mut b = step_accepted(Session::resume(&ck5.unwrap(), &id, case.body(), &cb, &store).unwrap());
    assert_eq!(b.record().revision(), 6);
    store.record_checkpoint(&b).unwrap();
    let b6 = b.record().seal().digest();

    store.fail_next_keep();
    b = step_accepted(b);
    let b7 = b.record().seal().digest();
    let fr = store.flight_recorder().unwrap();
    assert_eq!(fr.trigger, FlightRecorderTrigger::StoreFailure { seal: b7 });
    assert_eq!((fr.last_head_revision, fr.last_head_seal), (6, b6));

    b.flush_store().unwrap();
    let fr2 = store.flight_recorder().unwrap();
    assert_eq!((fr2.last_head_revision, fr2.last_head_seal), (7, b7));
    let ret = ret_fr(&store, case.body(), &id);
    assert_eq!((ret.from_revision(), ret.seal().base), (6, b7));
}

#[test]
fn trim_before_with_no_open_window_still_preserves_links_after_the_latest_checkpoint() {
    let case = res_case(&[]);
    let (core, store) = (ref_core(2), RollingStore::new());
    let mut s = case.admit(&core, &store).unwrap();
    store.record_checkpoint(&s).unwrap();
    while s.record().revision() < 15 {
        s = step_accepted(s);
        if s.record().revision() == 5 {
            store.record_checkpoint(&s).unwrap();
        }
    }
    store.trim_before(None, Some(10));
    assert_eq!(
        store.listing().complete_link_revisions,
        (6..=15).collect::<Vec<_>>()
    );
    let fr = store
        .latch_flight_recorder(
            FlightRecorderTrigger::ReplayDivergence,
            None,
            15,
            s.record().seal().digest(),
        )
        .unwrap();
    assert_eq!(fr.from_checkpoint_revision, 5);
    store.finish();
    let _ = ret_fr(&store, case.body(), s.record().identity());
}

#[test]
fn latching_with_no_target_and_no_checkpoint_retains_links_and_surfaces_history_missing() {
    let case = res_case(&[]);
    let (core, store) = (ref_core(2), RollingStore::new());
    let mut s = case.admit(&core, &store).unwrap();
    for _ in 0..5 {
        s = step_accepted(s);
    }
    let head = s.record().seal().digest();
    assert!(
        store
            .latch_flight_recorder(FlightRecorderTrigger::ReplayDivergence, None, 5, head)
            .is_none()
    );
    store.finish();
    assert_eq!(store.listing().complete_link_revisions, vec![1, 2, 3, 4, 5]);
    assert_eq!(
        store
            .retained_flight_recorder(case.body(), s.record().identity())
            .err(),
        Some(CheckpointError::HistoryMissing { seal: head })
    );
}

#[test]
fn a_stopped_run_ends_at_the_folds_first_failure_and_keeps_the_flight_recorders_span_to_that_head() {
    let (case, inputs) = burst_then_sip();
    let (policy, end) = (drift_policy(&case), ats(200));
    let (f_rev, f_seal, _) = first_failing_head(&case, &inputs, &policy, end);
    let (core, store) = (ref_core(2), RollingStore::new());
    let s = case.admit_withheld(&core, &store).unwrap();
    let out = run_rolling(s, end, &policy, &store, stopping_cfg(20, inputs.clone())).unwrap();
    let RollingStatus::Stopped { head, unsent } = out.status else {
        panic!("expected stopped");
    };
    assert_eq!((head.revision, head.seal), (f_rev, f_seal));
    assert_eq!(
        (
            out.step_trace.last().map(|st| st.revision),
            out.listing.witness_count as u64
        ),
        (Some(head.revision), head.revision)
    );
    assert_eq!(out.listing.checkpoint_revisions.last(), Some(&head.revision));
    let span = out.listing.flight_recorder.clone().unwrap();
    assert_eq!(
        span.trigger,
        FlightRecorderTrigger::CertificateFailure(CertificateCheck::Drift)
    );
    let win = out.certificate.as_ref().unwrap_err().window().unwrap();
    let before = out
        .listing
        .checkpoint_revisions
        .iter()
        .filter_map(|&r| store.checkpoint_at_revision(r))
        .filter(|sv| sv.time <= win.start())
        .last()
        .unwrap();
    assert_eq!(
        (span.from_checkpoint_revision, span.from_checkpoint_seal),
        (before.revision, before.seal)
    );
    assert_eq!(
        (span.last_head_revision, span.last_head_seal),
        (head.revision, head.seal)
    );
    assert_eq!(
        out.listing.complete_link_revisions,
        (span.from_checkpoint_revision + 1..=head.revision).collect::<Vec<_>>()
    );
    let ret = ret_fr(&store, case.body(), out.event_log.identity());
    assert_eq!(
        certify_flight_recorder(&ret, &policy).unwrap_err().window(),
        Some(win)
    );

    // Carrying on from stopped head with KeepsNothing matches uninterrupted run bit-for-bit.
    assert_eq!(
        (
            out.event_log.events().len(),
            unsent.iter().map(|i| i.at_revision).collect::<Vec<_>>()
        ),
        (1, vec![60])
    );
    let (id, nothing) = (out.event_log.identity(), KeepsNothing);
    assert!(matches!(
        Session::resume(&head.checkpoint, id, case.body(), &core, &nothing).err(),
        Some(CheckpointError::HistoryMissing { .. })
    ));
    let replay = ReplayStore::from_rolling(&store, &nothing);
    let resumed = Session::resume(&head.checkpoint, id, case.body(), &core, &replay).unwrap();
    let (carried, after_stop) = step_to(resumed, end, &unsent);
    let (uninterrupted, _) = step_to(case.admit_withheld(&core, &nothing).unwrap(), end, &inputs);
    assert!(carried.record().accepted().time() >= end && !after_stop.is_empty());
    assert_eq!(
        (carried.record().seal().digest(), carried.record().digests()),
        (
            uninterrupted.record().seal().digest(),
            uninterrupted.record().digests()
        )
    );
    assert_eq!(store.listing(), out.listing);
    for seal in &after_stop {
        assert_eq!((replay.resolve(seal), replay.resolve_witness(seal)), (None, None));
    }
}

#[test]
fn a_run_stopped_before_its_coverage_span_hands_back_the_folds_own_failure_with_its_quantity_and_window() {
    let (case, inputs) = burst_then_sip();
    let (policy, end) = (drift_policy(&case), ats(200));
    let (_, _, own) = first_failing_head(&case, &inputs, &policy, end);
    let (core, store) = (ref_core(2), RollingStore::new());
    let out = run_rolling(
        case.admit_withheld(&core, &store).unwrap(),
        end,
        &policy,
        &store,
        stopping_cfg(20, inputs),
    )
    .unwrap();
    let RollingStatus::Stopped { head, .. } = out.status else {
        panic!("expected stopped");
    };
    assert!(head.time < end);
    let fail = out.certificate.unwrap_err();
    eq_fail(&fail, &own);
    assert_eq!(fail.check(), CertificateCheck::Drift);
}

#[test]
fn a_stop_whose_store_refused_the_failing_heads_link_once_flushes_it_and_checkpoints_that_head() {
    struct RefusesOnce {
        links: MemoryLinks,
        revision: u64,
        refused: bool,
    }
    impl LinkBackend for RefusesOnce {
        fn get(&self, r: u64, s: &Digest) -> Option<Vec<u8>> {
            self.links.get(r, s)
        }
        fn put(&mut self, r: u64, s: Digest, l: &[u8]) -> Result<(), CheckpointError> {
            if r == self.revision && !self.refused {
                self.refused = true;
                return Err(CheckpointError::StoreFailed { seal: s });
            }
            self.links.put(r, s, l)
        }
        fn remove_below(&mut self, m: u64) -> Vec<Digest> {
            self.links.remove_below(m)
        }
        fn retain_range(&mut self, rs: Option<RangeInclusive<u64>>) -> Vec<Digest> {
            self.links.retain_range(rs)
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
    let (case, inputs) = burst_then_sip();
    let (policy, end) = (drift_policy(&case), ats(200));
    let (f_rev, f_seal, _) = first_failing_head(&case, &inputs, &policy, end);
    let core = ref_core(2);
    let store = RollingStore::with_backend(Box::new(RefusesOnce {
        links: MemoryLinks::default(),
        revision: f_rev,
        refused: false,
    }));
    let out = run_rolling(
        case.admit_withheld(&core, &store).unwrap(),
        end,
        &policy,
        &store,
        stopping_cfg(20, inputs),
    )
    .unwrap();
    let RollingStatus::Stopped { head, .. } = out.status else {
        panic!("expected stopped");
    };
    assert_eq!((head.revision, head.seal), (f_rev, f_seal));
    assert!(matches!(
        out.listing.flight_recorder.map(|sp| sp.trigger),
        Some(FlightRecorderTrigger::StoreFailure { .. })
    ));
    assert_eq!(
        (
            out.listing.complete_link_revisions.last(),
            out.listing.checkpoint_revisions.last()
        ),
        (Some(&head.revision), Some(&head.revision))
    );
}

#[test]
fn a_stop_keeps_only_its_spans_links_while_an_older_window_is_still_open() {
    let case = res_case(&[(b"burst", 74, 114, 2.0)]);
    let (policy, core, store) = (drift_policy(&case), ref_core(2), RollingStore::new());
    let out = run_rolling(
        case.admit(&core, &store).unwrap(),
        ats(200),
        &policy,
        &store,
        stopping_cfg(20, Vec::new()),
    )
    .unwrap();
    let RollingStatus::Stopped { head, .. } = out.status else {
        panic!("expected stopped");
    };
    let span = out.listing.flight_recorder.unwrap();
    assert_eq!(
        out.listing.complete_link_revisions,
        (span.from_checkpoint_revision + 1..=head.revision).collect::<Vec<_>>()
    );
}
