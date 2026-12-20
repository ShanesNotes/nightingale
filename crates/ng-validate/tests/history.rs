use core::cell::{Cell, RefCell};
use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_record::{
    AuthorizedInput, Checkpoint, CheckpointError, CompactLink, HistorySegment, HistoryStore, Running,
    Session, compact, expand,
};
use ng_solver::Core;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const MILLISECOND: u64 = 1_000_000;
const STEP: u64 = 100 * MILLISECOND;

struct Ticks(Cell<u64>);
impl WallClock for Ticks {
    fn elapsed_ns(&self) -> Option<u64> {
        self.0.set(self.0.get() + SECOND);
        Some(self.0.get())
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

#[derive(Default)]
struct Compacting {
    held: RefCell<Vec<(Digest, Vec<u8>)>>,
    given: RefCell<Vec<(Digest, Vec<u8>)>>,
}
impl HistoryStore for Compacting {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        let held = self.held.borrow();
        let at = held.iter().position(|(h, _)| h == seal)?;
        let prev = at.checked_sub(1).map(|i| CompactLink {
            seal: held[i].0,
            bytes: &held[i].1,
        });
        expand(prev, &held[at].1)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.given.borrow_mut().push((seal, link.to_vec()));
        let mut held = self.held.borrow_mut();
        if !held.iter().any(|(h, _)| *h == seal) {
            let kept = compact(held.last().map(|(s, b)| CompactLink { seal: *s, bytes: b }), link);
            held.push((seal, kept));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Counting {
    kept: MemoryStore,
    resolved: Cell<u64>,
    lost: RefCell<Vec<Digest>>,
    altered: RefCell<Vec<Digest>>,
}
impl HistoryStore for Counting {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.resolved.set(self.resolved.get() + 1);
        if self.lost.borrow().contains(seal) {
            return None;
        }
        let mut link = self.kept.resolve(seal)?;
        if self.altered.borrow().contains(seal) {
            let last = link.len() - 1;
            link[last] ^= 1;
        }
        Some(link)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.kept.keep(seal, link)
    }
}

#[derive(Default)]
struct Given<S> {
    kept: S,
    links: RefCell<Vec<(Digest, Vec<u8>)>>,
}
impl<S: HistoryStore> HistoryStore for Given<S> {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.kept.resolve(seal)
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        self.links.borrow_mut().push((seal, link.to_vec()));
        self.kept.keep(seal, link)
    }
}

#[derive(Default)]
struct Raw(RefCell<Vec<(Digest, Vec<u8>)>>);
impl HistoryStore for Raw {
    fn resolve(&self, seal: &Digest) -> Option<Vec<u8>> {
        self.0
            .borrow()
            .iter()
            .find(|(k, _)| k == seal)
            .map(|(_, l)| l.clone())
    }
    fn keep(&self, seal: Digest, link: &[u8]) -> Result<(), CheckpointError> {
        let mut ls = self.0.borrow_mut();
        if !ls.iter().any(|(k, _)| *k == seal) {
            ls.push((seal, link.to_vec()));
        }
        Ok(())
    }
}

fn twenty_minutes() -> TwoReservoirs {
    let end = SimTime::from_ns(1_200 * SECOND);
    let d = Delivery {
        id: b"inflow",
        from: SimTime::from_ns(0),
        to: end,
        amount: Measure::new(120.0).unwrap(),
    };
    TwoReservoirs::delivering([600.0, 424.0].map(|a| Measure::new(a).unwrap()), vec![d])
        .unwrap()
        .until(end)
}

fn to<'s>(s: Session<'s, Running>, secs: u64) -> Session<'s, Running> {
    run_until(s, SimTime::from_ns(secs * SECOND)).unwrap_or_else(|_| panic!("faulted"))
}

fn run_marked<'s>(
    case: &'s TwoReservoirs,
    store: &'s Counting,
    core: &'s Core,
    marks: &[SimTime],
) -> (Session<'s, Running>, Vec<Digest>) {
    let (mut s, mut seals) = (case.admit(core, store).unwrap(), Vec::new());
    for &m in marks {
        s = run_until(s, m).unwrap_or_else(|_| panic!("faulted"));
        seals.push(s.record().seal().digest());
    }
    (
        run_until(s, case.end()).unwrap_or_else(|_| panic!("faulted")),
        seals,
    )
}

fn values(seg: &HistorySegment, basis: &ConservedBasis) -> Vec<[u64; 2]> {
    let (pc, mut out) = (seg.interval(), Vec::new());
    for q in basis.ids() {
        for c in [seg.inventory(q), seg.inflow(q), seg.outflow(q)] {
            out.extend(c.on(pc).unwrap().iter().map(|v| v.bits()));
        }
    }
    out
}

fn follows(link: &[u8]) -> Digest {
    ng_record::follows(link).unwrap()
}

fn loose(basis: &ConservedBasis) -> CertificatePolicy {
    let (w, r) = (
        |v| Measure::<Water>::new(v).unwrap(),
        || Measure::<Dimensionless>::new(1e-9).unwrap(),
    );
    let qs = basis
        .ids()
        .map(|q| QuantityPolicy::new(q, w(1e9), r(), w(1e9)).unwrap())
        .collect();
    let wins = SlidingWindows::new(NonZeroU64::new(10 * SECOND).unwrap(), 20 * SECOND).unwrap();
    CertificatePolicy::new(basis, qs, ExpectedDrift::Zero, wins).unwrap()
}

struct Branched<S> {
    store: Given<S>,
    after_the_head: usize,
    branch: usize,
    certificate: Result<String, String>,
}

fn branched<S: HistoryStore + Default + 'static>() -> Branched<S> {
    let (case, core, store) = (twenty_minutes(), Core::new(STEP), Given::<S>::default());
    let s20 = to(case.admit(&core, &store).unwrap(), 20);
    let (saved, id) = (s20.checkpoint().unwrap(), s20.record().identity().clone());
    let s40 = to(s20, 40);
    let head = s40.checkpoint().unwrap();
    drop(s40);
    let resumed = |cp: &Checkpoint| Session::resume(cp, &id, case.body(), &core, &store).unwrap();
    let after_the_head = store.links.borrow().len();
    drop(to(resumed(&head), 50));
    let branch = store.links.borrow().len();
    let mut sb = resumed(&saved);
    let from = sb.record().earliest_stamp();
    let ev = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"the branch's own")),
        from,
        BoundaryInput::Water(WaterDelivery {
            boundary: "exterior",
            amount: Measure::new(100.0).unwrap(),
            ends: SimTime::from_ns(from.nanoseconds() + 5 * SECOND),
        }),
    );
    sb.enqueue(AuthorizedInput::from_command_receipt(
        Digest::of_canonical(b"a command"),
        ev,
    ))
    .unwrap();
    let sb = to(sb, 30);
    let view = sb.conservation();
    let certificate = certify(&view, &loose(view.basis()))
        .map(|c| format!("{c:?}"))
        .map_err(|e| format!("{e:?}"));
    drop(sb);

    let links = store.links.borrow();
    let held_before = |at: usize, seal: Digest| links[..at].iter().any(|(g, _)| *g == seal);
    assert!(!held_before(links.len(), follows(&links[0].1)));
    assert!(!held_before(after_the_head, links[after_the_head].0));
    assert_eq!(follows(&links[after_the_head].1), links[after_the_head - 1].0);
    assert!(!held_before(branch, links[branch].0));
    assert!(
        held_before(branch, follows(&links[branch].1)) && follows(&links[branch].1) != links[branch - 1].0
    );
    drop(links);
    Branched {
        store,
        after_the_head,
        branch,
        certificate,
    }
}

#[test]
fn a_store_that_keeps_end_values_only_gives_back_every_link_of_a_slice_run() {
    let (body, core, store) = (
        arena_body().unwrap(),
        Core::new(10 * MILLISECOND),
        Compacting::default(),
    );
    let end = SimTime::from_ns(anchor_moment().nanoseconds() + 3 * SECOND);
    let spec = ArenaSpec {
        window: Interval::new(anchor_moment(), end).unwrap(),
        packet: arena_packet(&body).unwrap(),
        lens: arena_lens(&body).unwrap(),
        boundary: BoundaryPort::new(Vec::new()).unwrap(),
        seed: arena_seed(),
        repeats: NonZeroU32::new(2).unwrap(),
    };
    let arena = run(&body, &core, spec, &Ticks(Cell::new(0)), &store).unwrap();
    let s = arena.session();
    let (seal, rev, saved) = (s.record().seal(), s.record().revision(), s.checkpoint().unwrap());
    assert_eq!(
        Session::resume(&saved, s.record().identity(), &body, &core, &store)
            .unwrap()
            .record()
            .seal(),
        seal
    );
    let (given, held) = (store.given.borrow(), store.held.borrow());
    assert!(rev > 200 && given.len() as u64 == 2 * rev && held.len() as u64 == rev);
    for (sl, lk) in given.iter() {
        assert_eq!(store.resolve(sl).as_ref(), Some(lk));
    }
    for ((_, kp), (_, lk)) in held.iter().zip(given.iter()).skip(1) {
        assert!(kp.len() <= lk.len() / 2 + 1);
    }
}

#[test]
fn a_cursor_starts_before_its_instant_and_reaches_the_step_that_holds_it_within_a_page() {
    let (case, store, core) = (twenty_minutes(), Counting::default(), Core::new(STEP));
    let (s, _) = run_marked(&case, &store, &core, &[]);
    let view = s.conservation();
    let mut newest = view.newest_first().collect::<Result<Vec<_>, _>>().unwrap();
    newest.reverse();
    let steps = newest.len() as u64;
    assert_eq!(steps, 12_000);

    let before = store.resolved.get();
    let order = view.in_time_order().unwrap();
    let passed = store.resolved.get();
    assert_eq!(passed - before, steps - 1);

    let (mut served, mut most_held) = (0, 0);
    for (item, exp) in order.from(newest[0].interval().start()).zip(&newest) {
        let (rev, seg) = item.unwrap();
        served += 1;
        let held = store.resolved.get() - passed - served.min(steps - 1);
        most_held = most_held.max(held);
        assert!(held <= 64 && rev == served && seg.interval() == exp.interval());
        assert_eq!(values(&seg, view.basis()), values(exp, view.basis()));
    }
    assert_eq!((served, most_held), (steps, 63));
    let first_cursor = store.resolved.get() - passed;
    assert_eq!(first_cursor, steps - 1);

    let late = SimTime::from_ns(newest[0].interval().start().nanoseconds() + 400 * SECOND);
    let read = order.from(late).count() as u64;
    let second_cursor = store.resolved.get() - passed - first_cursor;
    assert!(read < steps && second_cursor < read && store.resolved.get() - before <= 3 * (steps - 1));

    let adm = newest[0].interval().start().nanoseconds();
    let mut instants = vec![adm, adm + 1];
    for seg in newest.iter().step_by(37).chain(newest.last()) {
        let st = seg.interval().start().nanoseconds();
        instants.extend([st, st + 1, seg.interval().end().nanoseconds()]);
    }
    for inst in instants {
        let at = SimTime::from_ns(inst);
        let svd: Vec<_> = order.from(at).map(Result::unwrap).collect();
        let first = svd[0].0;
        assert!(newest[first as usize - 1].interval().start() < at || first == 1);
        assert!(
            svd.iter()
                .position(|(_, seg)| at <= seg.interval().end())
                .is_some_and(|h| h < 64)
        );
        assert_eq!(
            svd.iter().map(|(r, _)| *r).collect::<Vec<_>>(),
            (first..=steps).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_walk_in_time_order_refuses_the_link_a_walk_newest_first_refuses() {
    let (case, store, core) = (twenty_minutes(), Counting::default(), Core::new(STEP));
    let (s, seals) = run_marked(
        &case,
        &store,
        &core,
        &[SimTime::from_ns(300 * SECOND), SimTime::from_ns(900 * SECOND)],
    );
    let view = s.conservation();
    let (older, newer) = (seals[0], seals[1]);
    let refusal = |lost: &[Digest], altered: &[Digest]| {
        *store.lost.borrow_mut() = lost.to_vec();
        *store.altered.borrow_mut() = altered.to_vec();
        let (nf, ito) = (
            view.newest_first().find_map(Result::err),
            view.in_time_order().err(),
        );
        assert_eq!(ito, nf);
        ito
    };
    assert_eq!(
        refusal(&[older], &[]),
        Some(CheckpointError::HistoryMissing { seal: older })
    );
    assert_eq!(
        refusal(&[], &[older]),
        Some(CheckpointError::HistoryAltered { seal: older })
    );
    assert_eq!(
        refusal(&[older], &[newer]),
        Some(CheckpointError::HistoryAltered { seal: newer })
    );
    assert_eq!(
        refusal(&[newer], &[older]),
        Some(CheckpointError::HistoryMissing { seal: newer })
    );
    assert_eq!(refusal(&[], &[]), None);
}

#[test]
fn the_memory_store_gives_back_every_link_byte_for_byte_the_first_after_a_resumed_head_and_a_branchs_first_among_them()
 {
    let run = branched::<MemoryStore>();
    for (seal, link) in run.store.links.borrow().iter() {
        assert_eq!(run.store.kept.resolve(seal).as_ref(), Some(link));
    }
    let raw = branched::<Raw>();
    assert!(raw.certificate.is_ok() && run.certificate == raw.certificate);
}

#[test]
fn the_memory_store_keeps_each_link_that_follows_one_it_holds_in_fewer_bytes_than_it_was_given() {
    let run = branched::<MemoryStore>();
    let links = run.store.links.borrow();
    let mut checked = Vec::new();
    for (at, (seal, link)) in links.iter().enumerate() {
        let hb = |s: Digest| links[..at].iter().any(|(g, _)| *g == s);
        if !hb(*seal) && hb(follows(link)) {
            assert!(run.store.kept.kept_len(seal).unwrap() < link.len());
            checked.push(at);
        }
    }
    assert!(checked.contains(&run.after_the_head) && checked.contains(&run.branch));
}
