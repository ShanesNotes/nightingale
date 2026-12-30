extern crate alloc;

mod body_common;

use alloc::collections::BTreeMap;
use body_common::{
    ANCHOR_CLOCK, CEILINGS, Counted, Counts, Figure, Leak, MILLISECOND, QUARTER, RULE, RUN_CLOCK, SECOND,
    SetPointLaw, Sits, WATER_PER_VOLUME, WIDEST, at_bed, burned, burns, count, error_scale, every_column,
    finite, gate, holds, lead, leaking_packet, liver_reacts, over_ceilings, pays_work, site,
    structural_counts,
};
use core::cell::Cell;
use core::fmt::Write;
use core::num::NonZeroU64;
use expect_test::expect;
use ng_contract::*;
use ng_record::{AuthorizedInput, Checkpoint, Curve, Running, Session, Step};
use ng_validate::*;

const LONGEST_STEP: u64 = 10 * MILLISECOND;
const PACKET: &str = "ab05d6a60dc8885fe1fdbf2c6ffc84ab97fd932a73641c3916dd32630a4c9b26";
const ADMITTED_SEAL: &str = "336a629521bfb2964abbce0e4e4a5dbf6978827ecbc976f69f06ffe469097226";

/// The body's admission costs minutes, so one solve serves every check, each from a checkpoint of the admitted start.
struct Start {
    body: CompiledBody,
    core: Counted,
    workspace: AdmissionWorkspace,
    saved: Checkpoint,
    identity: RunIdentity,
    links: MemoryStore,
    provenance: InitializationProvenance,
}
impl Start {
    fn admitted() -> Self {
        let body = whole_body().expect("compiled");
        Self::admitted_with(body, |body| body_packet(body).expect("a packet"), Vec::new())
    }
    /// The held run's own admission: admission seals the packet it admits and a run resumes only under its own, so
    /// the held run cannot branch from the controlled run's state.
    fn held() -> Self {
        Self::held_at(body_breath().expect("the breath").rate)
    }
    fn held_at(rate: Measure<Rate<Dimensionless>>) -> Self {
        let body = whole_body().expect("compiled");
        let packet =
            |body: &CompiledBody| body_packet_with_the_drive_scale_held(body, rate).expect("a packet");
        Self::admitted_with(body, packet, Vec::new())
    }
    fn breath_at_rest() -> Self {
        let body = whole_body().expect("compiled");
        let packet = |body: &CompiledBody| body_packet_breath_at_rest(body).expect("a packet");
        Self::admitted_with(body, packet, Vec::new())
    }
    /// The leaking body held at `rate` with its gate shut, so one admission carries the run with no leak and the run
    /// that opens the gate.
    fn leaking(rate: f64) -> Self {
        let body = whole_body_leaking().expect("compiled");
        let packet = |body: &CompiledBody| leaking_packet(body, rate);
        Self::admitted_with(body, packet, vec![gate(0, Gate::Shut)])
    }
    fn admitted_with(
        body: CompiledBody,
        packet: impl FnOnce(&CompiledBody) -> ParameterPacket<SyntheticFixture>,
        anchored: Vec<BoundaryEvent>,
    ) -> Self {
        let core = Counted::new(LONGEST_STEP);
        let links = MemoryStore::default();
        let (workspace, saved, identity, provenance) = {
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
                .admit(workspace.clone(), history)
                .unwrap_or_else(|refused| panic!("admission refused: {refused:?}"));
            let provenance = initial.provenance().clone();
            let identity = RunIdentity::new(
                body.model_hash(),
                initial.packet_hash(),
                arena_seed(),
                core.resolution(),
            );
            let session = Session::admit(&body, &core, initial, identity.clone(), &links).expect("admitted");
            (
                workspace,
                session.checkpoint().expect("a checkpoint"),
                identity,
                provenance,
            )
        };
        Self {
            body,
            core,
            workspace,
            saved,
            identity,
            links,
            provenance,
        }
    }
    fn session(&self) -> Session<'_, Running> {
        self.session_in(&self.links)
    }
    fn session_in<'a>(&'a self, links: &'a MemoryStore) -> Session<'a, Running> {
        let Self {
            body,
            core,
            saved,
            identity,
            ..
        } = self;
        Session::resume(saved, identity, body, core, links).expect("resumed")
    }
    fn held_pools(&self) -> Vec<(RowId, RowKind)> {
        let pools = self.body.conserved_basis().coverage().pools().iter();
        pools
            .map(|pool| (pool.row(), self.body.rows()[pool.row().index()].kind()))
            .collect()
    }
}

fn closings(provenance: &InitializationProvenance) -> String {
    let beat = anchor_moment().nanoseconds() as f64 / SECOND as f64;
    let shut = |from: &'static str, to: &'static str| {
        let crossing = (provenance.crossings().iter())
            .rfind(|crossing| {
                crossing.enters == "shut"
                    && matches!(crossing.variable.at, Context::Edge { from: at, to: into }
                        if at.key() == from && into.key() == to)
            })
            .unwrap_or_else(|| panic!("no closing of {from} to {to}"));
        f64::from_bits(Compensated::of(&crossing.at()).bits()[0]) - beat
    };
    format!(
        "aortic valve shuts {:.9} s into the beat, leg veins {:.9} s\n",
        shut("left ventricle", "systemic arteries"),
        shut("leg veins", "central veins")
    )
}

fn until<'s>(session: Session<'s, Running>, after: u64) -> Session<'s, Running> {
    match run_until(session, SimTime::from_ns(anchor_moment().nanoseconds() + after)) {
        Ok(reached) => reached,
        Err(stopped) => panic!("{:?}", stopped.fault()),
    }
}

fn hex(digest: Digest) -> String {
    digest
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn field(owner: &'static str, local: &'static str, at: Context) -> RowKind {
    RowKind::Algebraic(Slot {
        law: LawName { owner, local },
        at,
    })
}

fn value(start: &Start, session: &Session<'_, Running>, kind: RowKind) -> f64 {
    let row = (start.body.rows().iter())
        .find(|row| row.kind() == kind)
        .unwrap_or_else(|| panic!("no row {kind:?}"));
    lead(session.record().accepted().value(row.id()))
}

fn concentration(start: &Start, session: &Session<'_, Running>, key: &'static str, species: Species) -> f64 {
    let lumen = |species| RowKind::Amount {
        site: site::<VesselSegment>(key),
        species,
        space: Space::Lumen,
    };
    value(start, session, lumen(species)) / (value(start, session, lumen(Species::Water)) / WATER_PER_VOLUME)
}

fn body_gas(start: &Start, session: &Session<'_, Running>, gas: Species) -> f64 {
    let view = session.record().accepted();
    (start.body.rows().iter())
        .filter(|row| matches!(row.kind(), RowKind::Amount { species, .. } if species == gas))
        .map(|row| lead(view.value(row.id())))
        .sum()
}

fn aortic_flow(start: &Start, session: &Session<'_, Running>) -> f64 {
    let at = Context::Edge {
        from: site::<VesselSegment>("left ventricle"),
        to: site::<VesselSegment>("systemic arteries"),
    };
    let valves = LawName {
        owner: "CV",
        local: "valves",
    };
    value(start, session, RowKind::Memory(Slot { law: valves, at }))
}

/// One accepted step at a time until `end` after admission. `each` sees every step's session and, at a step where
/// the aortic valve's flow leaves zero, how long it stood at zero before.
fn beats<'s>(
    start: &Start,
    mut session: Session<'s, Running>,
    end: u64,
    mut each: impl FnMut(&Session<'_, Running>, Option<u64>),
) -> Session<'s, Running> {
    let at = |session: &Session<'_, Running>| session.record().accepted().time().nanoseconds();
    let mut closed = (aortic_flow(start, &session) == 0.0).then(|| at(&session));
    while at(&session) < anchor_moment().nanoseconds() + end {
        let before = at(&session);
        session = until(session, before + 1 - anchor_moment().nanoseconds());
        let (flow, now) = (aortic_flow(start, &session), at(&session));
        let opened = closed.filter(|_| flow > 0.0).map(|since| now - since);
        each(&session, opened);
        closed = match (flow > 0.0, closed) {
            (true, _) => None,
            (false, None) => Some(now),
            (false, since) => since,
        };
    }
    session
}

/// The beats' onsets among the valve's openings: those after a closure at least half the longest, because the valve
/// also closes and opens again briefly within an ejection.
fn onsets(openings: &[(u64, u64)]) -> Vec<u64> {
    let longest = openings.iter().map(|(_, closed)| *closed).max().unwrap_or(0);
    (openings.iter())
        .filter(|(_, closed)| 2 * closed >= longest)
        .map(|(at, _)| *at)
        .collect()
}

fn the_body_admits_at_06_55(start: &Start) {
    let at = start.session().record().accepted().time().nanoseconds();
    assert_eq!(at, (6 * 3_600 + 55 * 60) * SECOND);
    assert_eq!(hex(start.identity.packet().digest()), PACKET);
    assert_eq!(hex(start.session().record().seal().digest()), ADMITTED_SEAL);
    expect![[r#"
        aortic valve shuts 0.285421448 s into the beat, leg veins 0.283480678 s
    "#]]
    .assert_eq(&closings(&start.provenance));
    let force = value(start, &start.session(), field("MS", "pump_force", Context::Body));
    let fitted = lead(Compensated::of(&body_breath().expect("the breath").rest_force));
    assert!(
        (force - fitted).abs() <= 1e-9 * fitted,
        "the pump's force at admission is {force}, the fitted rest {fitted}"
    );
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

fn rate_factor(start: &Start, scale: f64) -> f64 {
    let bend = lead(parameter(start, "ns.breath-split-bend"));
    let intercept = lead(parameter(start, "ns.breath-split-intercept"));
    let width = lead(parameter(start, "ns.breath-split-width"));
    let above = 0.5 * (intercept + (intercept * intercept + 4.0 * (bend - intercept) * scale).sqrt());
    smooth_max(1.0, scale / above, width)
}

fn depth_factor(start: &Start, scale: f64) -> f64 {
    scale / rate_factor(start, scale)
}

fn parameter(start: &Start, name: &'static str) -> Compensated {
    body_common::parameter(&start.provenance, name)
}

fn named(start: &Start, owner: &str, local: &str) -> RowId {
    (start.body.rows().iter())
        .find(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local == local
            }
            _ => false,
        })
        .unwrap_or_else(|| panic!("no row {local}"))
        .id()
}

struct Chemoreflex {
    scale: RowId,
    brain: RowId,
    arteries: [RowId; 4],
    set_points: [RowId; 2],
    rest: Compensated,
    gains: [f64; 2],
    widths: [f64; 2],
    offset: f64,
    smoothing: f64,
}

#[derive(Clone, Copy)]
struct Sensed {
    scale: Compensated,
    acidity: f64,
    saturation: f64,
    oxygen: f64,
    pressure: f64,
    measure: f64,
    set_points: [f64; 2],
}

impl Chemoreflex {
    fn of(start: &Start) -> Self {
        let find = |kind: RowKind| {
            (start.body.rows().iter())
                .find(|row| row.kind() == kind)
                .unwrap_or_else(|| panic!("no row {kind:?}"))
                .id()
        };
        let arteries = Context::Site(site::<VesselSegment>("systemic arteries"));
        let value = |name| lead(parameter(start, name));
        Self {
            scale: named(start, "NS", "drive scale"),
            brain: find(field(
                "BC",
                "acidity",
                Context::Site(site::<CapillaryBed>("brain bed")),
            )),
            arteries: [
                "oxygen saturation",
                "bicarbonate",
                "acidity",
                "oxygen partial pressure",
            ]
            .map(|local| find(field("BC", local, arteries))),
            set_points: [
                named(start, "NS", "central set point"),
                named(start, "NS", "peripheral set point"),
            ],
            rest: parameter(start, "ns.drive-scale-rest"),
            gains: ["ns.central-gain", "ns.peripheral-gain"].map(value),
            widths: ["ns.central-width", "ns.peripheral-width"].map(value),
            offset: value("ns.peripheral-offset"),
            smoothing: value("ns.peripheral-smoothing"),
        }
    }
    fn read(&self, view: &AcceptedStateView<'_>) -> Sensed {
        let at = |row: RowId| lead(view.value(row));
        let [saturation, bicarbonate, acidity, oxygen] = self.arteries.map(at);
        let pressure =
            bicarbonate / exp((acidity - PK) * core::f64::consts::LN_10) / CARBON_DIOXIDE_SOLUBILITY;
        let smooth = smooth_max(pressure - self.offset, 0.0, self.smoothing);
        Sensed {
            scale: view.value(self.scale),
            acidity: at(self.brain),
            saturation,
            oxygen,
            pressure,
            measure: (1.0 - saturation) * smooth,
            set_points: self.set_points.map(at),
        }
    }
    fn arms(&self, sensed: &Sensed) -> [f64; 2] {
        let [central, peripheral] = sensed.set_points;
        [
            -self.gains[0] * (sensed.acidity - central) / self.widths[0],
            self.gains[1] * (sensed.measure - peripheral) / self.widths[1],
        ]
    }
}

/// Admission makes the drive scale one in the admitted beat's mean, through each set point's mean over the beat, and
/// not at an instant: the brain bed's acidity swings with the beat, so a fit at the instant would miss one by that
/// ripple, 7e-3. The run's first beat, to the heart's first phase reset, is not the admitted orbit's, since the breath
/// starts inside it, so its mean, by the trapezoid over accepted states, is held to 1e-4 of the rest. The set points'
/// change gives the mean on the solver's own quadrature, since each set point follows its sensor at the stated speed
/// and the scale is linear in each sensor's distance from its set point, and the two methods differ by 1.6e-5.
fn the_drive_scale_at_admission_and_over_the_first_beat(start: &Start) -> String {
    let reflex = Chemoreflex::of(start);
    let beat = named(start, "CV", "phase");
    let held = |session: &Session<'_, Running>, row: RowId| session.record().accepted().value(row);
    let mut session = start.session();
    let sensed = reflex.read(&session.record().accepted());
    let (rest, admitted) = (lead(reflex.rest), lead(sensed.scale));
    let form = rest + reflex.arms(&sensed).iter().sum::<f64>();
    assert!(
        (admitted - form).abs() <= 1e-12,
        "the drive scale admits at {admitted}, its form at the admitted rows {form}"
    );
    let from = reflex.set_points.map(|row| held(&session, row));
    let (mut area, mut last) = (0.0, (0, admitted));
    loop {
        let phase = lead(held(&session, beat));
        session = until(session, last.0 + 1);
        let now = session.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
        let value = lead(held(&session, reflex.scale));
        area += 0.5 * (last.1 + value) * (now - last.0) as f64;
        last = (now, value);
        if lead(held(&session, beat)) < phase {
            break;
        }
    }
    let seconds = last.0 as f64 / SECOND as f64;
    let speed = lead(parameter(start, "ns.chemo-set-point-speed"));
    let [central, peripheral] =
        [0, 1].map(|at| lead(held(&session, reflex.set_points[at]).minus(from[at])) / (speed * seconds));
    let followed =
        rest + reflex.gains[1] * peripheral / reflex.widths[1] - reflex.gains[0] * central / reflex.widths[0];
    let mean = area / last.0 as f64;
    assert!(
        (mean - rest).abs() <= 1e-4,
        "the drive scale's mean over the first beat is {mean}, its rest {rest}"
    );
    format!(
        "drive scale at admission {admitted:.12}; over the first beat, to {seconds:.9} s, {mean:.12} by the trapezoid and {followed:.12} from the set points\n"
    )
}

#[derive(Default)]
struct Minute {
    attempts: u64,
    refused: BTreeMap<String, u64>,
}

fn counted_until<'s>(
    start: &Start,
    mut session: Session<'s, Running>,
    after: u64,
    minute: &mut Minute,
    watch: &mut Watch,
) -> Session<'s, Running> {
    let row = |row: RowId| format!("{:?}", start.body.rows()[row.index()].kind());
    while session.record().accepted().time().nanoseconds() < anchor_moment().nanoseconds() + after {
        let mut attempt = session.step();
        minute.attempts += 1;
        session = loop {
            match attempt {
                Step::Accepted(next, _) => break next,
                Step::Refused(retrying) => {
                    let reason = match retrying.refused().reason() {
                        NumericalRefusal::Accuracy { row: at } => format!("Accuracy {}", row(at)),
                        NumericalRefusal::StageResidual { row: at } => format!("StageResidual {}", row(at)),
                        other => format!("{other:?}"),
                    };
                    *minute.refused.entry(reason).or_default() += 1;
                    attempt = retrying.retry();
                    minute.attempts += 1;
                }
                Step::Faulted(faulted) => panic!("{:?}", faulted.fault()),
            }
        };
        watch.see(&session);
    }
    session
}

/// The books whose inventories move with each breath: the gases the lungs hold, and vasopressin and energy with the
/// circulation's breath-scale swing.
const BREATHING_BOOKS: [Book; 7] = [
    Book::Of(Species::Vasopressin),
    Book::Of(Species::Water),
    Book::Element(Element::Oxygen),
    Book::Element(Element::Carbon),
    Book::Element(Element::Hydrogen),
    Book::Of(Species::NitrogenGas),
    Book::Energy,
];
const DRY: f64 = 650.0;

struct Figures {
    from_admission: f64,
    steady: f64,
    inside_a_breath: f64,
}

fn larger(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

fn widen((low, high): (f64, f64), x: f64) -> (f64, f64) {
    (if x < low { x } else { low }, if x > high { x } else { high })
}

#[derive(Clone)]
struct Moment {
    at: u64,
    phase: f64,
    venous: f64,
    aortic: f64,
    alveolar: [f64; 2],
    volume: f64,
    wet: f64,
    plasma: [f64; 3],
    work: f64,
    ventilation_scale: f64,
    latched_peak: Compensated,
    inventories: Vec<f64>,
    sensed: Sensed,
    set_point: Compensated,
}

struct Watch {
    phase: RowId,
    venous: RowId,
    aortic: RowId,
    lung: [RowId; 3],
    lung_water: RowId,
    plasma: [RowId; 4],
    work: RowId,
    ventilation_scale: RowId,
    latched_peak: RowId,
    books: Vec<(Book, Vec<(RowId, i64)>)>,
    reflex: Chemoreflex,
    set_point: RowId,
    moments: Vec<Moment>,
}
impl Watch {
    fn new(start: &Start) -> Self {
        let body = &start.body;
        let find = |kind: RowKind| {
            (body.rows().iter())
                .find(|row| row.kind() == kind)
                .unwrap_or_else(|| panic!("no row {kind:?}"))
                .id()
        };
        let phase = (body.rows().iter())
            .find(|row| matches!(row.kind(), RowKind::Memory(slot) if slot.law.owner == "NS" && slot.law.local == "breath phase"))
            .expect("the breath's phase")
            .id();
        let algebraic = |local: &str| {
            (body.rows().iter())
                .find(|row| matches!(row.kind(), RowKind::Algebraic(slot) if slot.law.owner == "RS" && slot.law.local == local))
                .unwrap_or_else(|| panic!("no row {local}"))
                .id()
        };
        let venous = Context::Edge {
            from: site::<VesselSegment>("central veins"),
            to: site::<VesselSegment>("right atrium"),
        };
        let aortic = Context::Edge {
            from: site::<VesselSegment>("left ventricle"),
            to: site::<VesselSegment>("systemic arteries"),
        };
        let valves = LawName {
            owner: "CV",
            local: "valves",
        };
        let lung = site::<CapillaryBed>("pulmonary bed");
        let gas = |species| {
            find(RowKind::Amount {
                site: lung,
                species,
                space: Space::Gas,
            })
        };
        let plasma = |species| {
            find(RowKind::Amount {
                site: lung,
                species,
                space: Space::Plasma,
            })
        };
        let books = (body.conserved_basis().combinations().iter())
            .filter(|combination| BREATHING_BOOKS.contains(&combination.book()))
            .filter(|combination| holds(body, (combination.book(), Sits::Anywhere), combination.id()))
            .map(|combination| (combination.book(), combination.terms().to_vec()))
            .collect();
        Self {
            phase,
            venous: find(field("CV", "circulation", venous)),
            aortic: find(RowKind::Memory(Slot {
                law: valves,
                at: aortic,
            })),
            lung: [Species::Oxygen, Species::CarbonDioxide, Species::NitrogenGas].map(gas),
            lung_water: gas(Species::Water),
            plasma: [
                plasma(Species::Oxygen),
                plasma(Species::Hemoglobin),
                plasma(Species::Water),
                find(field("BC", "oxygen partial pressure", Context::Site(lung))),
            ],
            work: algebraic("work_of_breathing"),
            ventilation_scale: named(start, "NS", "ventilation_scale"),
            latched_peak: named(start, "NS", "latched drive peak"),
            books,
            reflex: Chemoreflex::of(start),
            set_point: named(start, "NS", "thermostat set point"),
            moments: Vec::new(),
        }
    }
    fn see(&mut self, session: &Session<'_, Running>) {
        let view = session.record().accepted();
        let at = |row: RowId| lead(view.value(row));
        let [o, c, n] = self.lung.map(at);
        let dry = o + c + n;
        let [oxygen, carrier, water, pressure] = self.plasma.map(at);
        let inventories = (self.books.iter())
            .map(|(_, terms)| terms.iter().map(|(row, count)| *count as f64 * at(*row)).sum())
            .collect();
        self.moments.push(Moment {
            at: view.time().nanoseconds() - anchor_moment().nanoseconds(),
            phase: at(self.phase),
            venous: at(self.venous),
            aortic: at(self.aortic),
            alveolar: [DRY * o / dry, DRY * c / dry],
            volume: dry,
            wet: WATER_VOLUME * at(self.lung_water) / dry,
            plasma: [
                oxygen / (water / WATER_PER_VOLUME),
                carrier / (water / WATER_PER_VOLUME),
                pressure,
            ],
            work: at(self.work),
            ventilation_scale: at(self.ventilation_scale),
            latched_peak: view.value(self.latched_peak),
            inventories,
            sensed: self.reflex.read(&view),
            set_point: view.value(self.set_point),
        });
    }
    fn edges(&self) -> Vec<usize> {
        (1..self.moments.len())
            .filter(|&at| self.moments[at].phase < self.moments[at - 1].phase)
            .collect()
    }
    fn onsets(&self) -> Vec<usize> {
        let mut openings = Vec::new();
        let mut closed: Option<usize> = None;
        for (at, moment) in self.moments.iter().enumerate() {
            match (moment.aortic > 0.0, closed) {
                (true, Some(since)) => {
                    openings.push((at as u64, moment.at - self.moments[since].at));
                    closed = None;
                }
                (false, None) => closed = Some(at),
                _ => {}
            }
        }
        onsets(&openings).into_iter().map(|at| at as usize).collect()
    }
    fn mean(&self, from: usize, to: usize, of: impl Fn(&Moment) -> f64) -> f64 {
        let moments = &self.moments[from..=to];
        let area: f64 = (moments.windows(2))
            .map(|pair| 0.5 * (of(&pair[0]) + of(&pair[1])) * (pair[1].at - pair[0].at) as f64)
            .sum();
        area / (moments[moments.len() - 1].at - moments[0].at) as f64
    }
    fn figures(&self, steady: u64) -> Vec<(Book, Figures)> {
        let steady = (self.moments.iter())
            .position(|moment| moment.at >= steady * SECOND)
            .expect("the steady stretch's start");
        let ten = (self.moments.iter())
            .position(|moment| moment.at >= 10 * SECOND)
            .expect("ten seconds");
        let edges: Vec<usize> = self.edges().into_iter().filter(|&edge| edge >= steady).collect();
        BREATHING_BOOKS
            .map(|book| {
                let mut most = [0.0_f64; 3];
                for (index, _) in self.books.iter().enumerate().filter(|(_, (of, _))| *of == book) {
                    let held = |at: usize| self.moments[at].inventories[index];
                    most[0] = larger(most[0], (held(ten) - held(0)).abs());
                    let mut later = steady;
                    for at in steady..self.moments.len() {
                        while later < self.moments.len()
                            && self.moments[later].at < self.moments[at].at + 10 * SECOND
                        {
                            later += 1;
                        }
                        if later == self.moments.len() {
                            break;
                        }
                        most[1] = larger(most[1], (held(later) - held(at)).abs());
                    }
                    for pair in edges.windows(2) {
                        let (low, high) = (pair[0]..=pair[1])
                            .map(held)
                            .fold((f64::INFINITY, f64::NEG_INFINITY), widen);
                        most[2] = larger(most[2], high - low);
                    }
                }
                let [from_admission, steady, inside_a_breath] = most;
                (
                    book,
                    Figures {
                        from_admission,
                        steady,
                        inside_a_breath,
                    },
                )
            })
            .into_iter()
            .collect()
    }
}

const SATURATED_VAPOUR_SHARE: f64 = (700.0 - DRY) / DRY;

fn the_alveolar_water_share_over_whole_breaths(watch: &Watch) -> String {
    let steady = (watch.moments.iter())
        .position(|moment| moment.at >= 20 * SECOND)
        .expect("twenty seconds");
    let edges: Vec<usize> = watch.edges().into_iter().filter(|&edge| edge >= steady).collect();
    let (from, to) = (edges[0], edges[edges.len() - 1]);
    let share = watch.mean(from, to, |moment| moment.wet) / SATURATED_VAPOUR_SHARE;
    format!(
        "alveolar water over whole breaths from {:.3} s: {share:.5} of the saturated vapour share\n",
        watch.moments[from].at as f64 / SECOND as f64
    )
}

/// The breath has started once the alveolar oxygen pressure swings over the minute; then each whole breath swings
/// both gases, and each moves venous return's beat means, since the central veins and the right atrium sit inside
/// the pleural space and the beds that fill them outside it.
fn each_breath_swings_the_alveolar_gases_and_venous_return(watch: &Watch) -> String {
    let after = (watch.moments.iter())
        .position(|moment| moment.at >= 5 * SECOND)
        .expect("five seconds");
    let (least, most) = (watch.moments[after..].iter())
        .map(|moment| moment.alveolar[0])
        .fold((f64::INFINITY, f64::NEG_INFINITY), widen);
    assert!(
        most - least >= 1.0,
        "the alveolar oxygen pressure stays within {least} to {most}: no breath"
    );
    let edges = watch.edges();
    let onsets = watch.onsets();
    let beats: Vec<(usize, usize, f64)> = (onsets.windows(2))
        .map(|pair| {
            (
                pair[0],
                pair[1],
                watch.mean(pair[0], pair[1], |moment| moment.venous),
            )
        })
        .collect();
    let first = edges.first().copied().expect("a breath edge");
    let mut report = format!(
        "before the first breath edge: alveolar oxygen {:.3}, carbon dioxide {:.3}, venous return {:.2}\n",
        watch.mean(0, first, |moment| moment.alveolar[0]),
        watch.mean(0, first, |moment| moment.alveolar[1]),
        watch.mean(0, first, |moment| moment.venous)
    );
    for pair in edges.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let swing = |gas: usize| {
            let (low, high) = (watch.moments[from..=to].iter())
                .map(|moment| moment.alveolar[gas])
                .fold((f64::INFINITY, f64::NEG_INFINITY), widen);
            high - low
        };
        let (oxygen, carbon_dioxide) = (swing(0), swing(1));
        let (shallow, deep) = (watch.moments[from..=to].iter())
            .map(|moment| moment.volume)
            .fold((f64::INFINITY, f64::NEG_INFINITY), widen);
        let at = watch.moments[from].at as f64 / SECOND as f64;
        assert!(
            oxygen >= 1.0 && carbon_dioxide >= 0.5,
            "the breath from {at} s swings alveolar oxygen by {oxygen} and carbon dioxide by {carbon_dioxide}"
        );
        let means: Vec<f64> = (beats.iter())
            .filter(|(begins, ends, _)| *begins >= from && *ends <= to)
            .map(|(_, _, mean)| *mean)
            .collect();
        let (low, high) = means
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |range, &x| widen(range, x));
        let mean = watch.mean(from, to, |moment| moment.venous);
        assert!(
            means.len() >= 2 && high - low >= 0.02 * mean,
            "the breath from {at} s holds venous return's beat means {means:?}"
        );
        let means = [0, 1].map(|gas| watch.mean(from, to, |moment| moment.alveolar[gas]));
        writeln!(
            report,
            "breath from {at:.3} s: alveolar oxygen {:.3} swinging {oxygen:.3}, carbon dioxide {:.3} swinging {carbon_dioxide:.3}, venous return's beat means {low:.2} to {high:.2} around {mean:.2}, tidal volume {:.1}",
            means[0], means[1], deep - shallow
        )
        .expect("a string takes it");
    }
    report
}

/// The work of breathing admits at the breath's stated mean and its memory then follows the pump's work, which over
/// the minute's last two whole breaths meets the stated mean within 1%: the packet's mechanics leave out only the
/// heads' smooth width and the gases' net uptake.
fn the_work_of_breathing_follows_the_pump_from_the_stated_mean(watch: &Watch) -> String {
    let edges = watch.edges();
    let (from, to) = (edges[edges.len() - 3], edges[edges.len() - 1]);
    let stated = watch.moments[0].work;
    let held = watch.mean(from, to, |moment| moment.work);
    assert!(
        (held - stated).abs() <= 0.01 * stated,
        "the work of breathing means {held} over the last whole breaths, the stated mean {stated}"
    );
    format!(
        "work of breathing: stated {stated:.1}, over two whole breaths from {:.3} s {held:.1}\n",
        watch.moments[from].at as f64 / SECOND as f64
    )
}

fn the_pulmonary_plasma_stays_under_capacity_at_the_highest_alveolar_oxygen(watch: &Watch) -> String {
    let highest = (watch.moments.iter())
        .max_by(|a, b| a.alveolar[0].total_cmp(&b.alveolar[0]))
        .expect("a moment");
    let [oxygen, carrier, pressure] = highest.plasma;
    let bound = oxygen - SOLUBILITY * pressure;
    assert!(
        bound < HEME * carrier,
        "at alveolar oxygen {} the pulmonary plasma holds {oxygen}, over capacity {} plus dissolved {}",
        highest.alveolar[0],
        HEME * carrier,
        SOLUBILITY * pressure
    );
    format!(
        "highest alveolar oxygen {:.3} ({:.3} times P50) at {:.3} s: plasma oxygen pressure {pressure:.3} ({:.3} times P50), bound {:.6} of capacity\n",
        highest.alveolar[0],
        highest.alveolar[0] / P50,
        highest.at as f64 / SECOND as f64,
        pressure / P50,
        bound / (HEME * carrier)
    )
}

fn the_first_minute_moves_no_held_pool_and_saves_a_branch(
    start: &Start,
) -> (Session<'_, Running>, Minute, Watch, Checkpoint) {
    let pools = start.held_pools();
    assert_eq!(pools.len(), 203);
    let amounts = |session: &Session<'_, Running>| -> Vec<[u64; 2]> {
        let view = session.record().accepted();
        pools.iter().map(|(row, _)| view.value(*row).bits()).collect()
    };
    let mut session = start.session();
    let admitted = amounts(&session);
    for ((_, kind), amount) in pools.iter().zip(&admitted) {
        let guess = body_start_guess(*kind).expect("a finite guess");
        assert_eq!(*amount, guess.bits(), "{kind:?} moved at admission");
    }
    let mut minute = Minute::default();
    let mut watch = Watch::new(start);
    watch.see(&session);
    let mut branch = None;
    for mark in 1..=6 {
        if 10 * mark == ASLEEP {
            let before = ASLEEP * SECOND - LONGEST_STEP;
            session = counted_until(start, session, before, &mut minute, &mut watch);
            branch = Some(session.checkpoint().expect("a checkpoint"));
        }
        session = counted_until(start, session, 10 * mark * SECOND, &mut minute, &mut watch);
        for ((_, kind), (now, then)) in pools.iter().zip(amounts(&session).iter().zip(&admitted)) {
            assert_eq!(now, then, "{kind:?} moved by {} s", 10 * mark);
        }
    }
    (
        session,
        minute,
        watch,
        branch.expect("the minute passes sleep's stamp"),
    )
}

fn the_certificate_passes_on_ten_second_windows_over_the_first_minute_with_its_held_support(
    start: &Start,
    minute: &Session<'_, Running>,
    watch: &Watch,
) -> String {
    let certificate = certified(start, minute);
    let mut report = format!(
        "steps {}, quantities {}, held routes {}\n",
        minute.record().revision(),
        certificate.results().len(),
        certificate.support().len()
    );
    let moved =
        |support: &&HeldSupport| lead(support.most_inflow()) != 0.0 || lead(support.most_outflow()) != 0.0;
    for support in certificate.support().iter().filter(moved) {
        let route = support.route();
        writeln!(report, "{} {} moved", route.card(), route.name()).expect("a string takes it");
    }
    expect![[r#"
        steps 11683, quantities 254, held routes 43
        MT bone bed fatty acid feed moved
        MT bone bed glucose feed moved
        MT brain bed fatty acid feed moved
        MT brain bed glucose feed moved
        MT coronary bed fatty acid feed moved
        MT coronary bed glucose feed moved
        MT fat bed fatty acid feed moved
        MT fat bed glucose feed moved
        MT glomerular bed fatty acid feed moved
        MT glomerular bed glucose feed moved
        MT gut bed fatty acid feed moved
        MT gut bed glucose feed moved
        MT liver bed fatty acid feed moved
        MT liver bed glucose feed moved
        MT muscle bed fatty acid feed moved
        MT muscle bed glucose feed moved
        MT peritubular bed fatty acid feed moved
        MT peritubular bed glucose feed moved
        MT pulmonary bed fatty acid feed moved
        MT pulmonary bed glucose feed moved
        MT skin bed fatty acid feed moved
        MT skin bed glucose feed moved
    "#]]
    .assert_eq(&report);
    let figures = watch.figures(20);
    let mut report = String::new();
    for (book, sits, _) in RULE {
        let (worst, _) = worst_change(start, &certificate, book, sits);
        if let Some((_, figures)) = (figures.iter()).find(|(of, _)| *of == book && sits == Sits::Anywhere) {
            writeln!(report, "{book:?}: {}", line(worst, figures)).expect("a string takes it");
        }
    }
    report
}

fn certified(start: &Start, minute: &Session<'_, Running>) -> Certificate {
    let reached = minute.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
    let window = NonZeroU64::new(10 * SECOND).expect("a window");
    let windows = SlidingWindows::new(window, reached).expect("windows");
    let policy = body_certificate(&start.body, windows).expect("a policy");
    certify(&minute.conservation(), &policy).unwrap_or_else(|failed| {
        panic!(
            "{:?} {:?} {:?}: changed {:.6e} against {:?}",
            failed.check(),
            failed.quantity(),
            failed.window(),
            lead(failed.residual()),
            failed.allowance().map(lead)
        )
    })
}

fn worst_change(start: &Start, certificate: &Certificate, book: Book, sits: Sits) -> (f64, Option<Interval>) {
    (certificate.results().iter())
        .filter(|result| holds(&start.body, (book, sits), result.quantity()))
        .map(|result| (lead(result.worst_drift()).abs(), Some(result.drift_window())))
        .fold((0.0, None), |most, x| {
            if most.1.is_none() || x.0 > most.0 { x } else { most }
        })
}

fn line(worst: f64, figures: &Figures) -> String {
    let Figures {
        from_admission,
        steady,
        inside_a_breath,
    } = figures;
    format!(
        "worst {worst:.4e}, from admission {from_admission:.4e}, steady {steady:.4e}, inside a breath {inside_a_breath:.4e}"
    )
}

const ADMITTED_CLOSINGS: &str = "aortic valve shuts 0.285421448 s into the beat, leg veins 0.283480678 s\n";

/// No rest law reads the drive scale, so both admissions shut each valve at the same instants, and every row but the
/// scale and every parameter admission calibrates, matched by key and binding, admits within admission's tolerance of
/// the controlled run's.
fn the_held_body_admits_where_the_controlled_body_does(start: &Start, held: &Start) -> String {
    let [controlled, holding] = [start, held].map(|each| closings(&each.provenance));
    assert_eq!([controlled.as_str(), holding.as_str()], [ADMITTED_CLOSINGS; 2]);
    let tolerance = *start.provenance.tolerance();
    let scale = Chemoreflex::of(start).scale;
    let (ours, theirs) = (start.session(), held.session());
    let (ours, theirs) = (ours.record().accepted(), theirs.record().accepted());
    let mut most = (0.0, 0.0, None);
    for row in (start.body.rows().iter()).filter(|row| row.id() != scale) {
        let (x, y) = (lead(ours.value(row.id())), lead(theirs.value(row.id())));
        // Read at a unit size, which is stricter than admission's for the rows the packet sizes larger.
        let share = (x - y).abs() / tolerance.at(x, 1.0);
        if share > most.0 {
            most = (share, (x - y).abs(), Some(row.kind()));
        }
    }
    let (share, difference, at) = most;
    assert!(
        share <= 1.0,
        "the held admission's {at:?} is {difference} from the controlled one's, {share} of admission's tolerance"
    );
    let calibrated = |each: &Start| -> Vec<ValueRecord> {
        (each.provenance.values().iter())
            .filter(|record| matches!(record.provenance, ValueProvenance::Calibrated { .. }))
            .copied()
            .collect()
    };
    let (fitted, refitted) = (calibrated(start), calibrated(held));
    assert_eq!(
        fitted.len(),
        refitted.len(),
        "the two admissions calibrate different parameters"
    );
    let mut most = (0.0, 0.0, 0.0, None);
    for record in &fitted {
        let again = (refitted.iter())
            .find(|again| again.name == record.name)
            .unwrap_or_else(|| panic!("the held admission does not calibrate {:?}", record.name));
        let (x, y) = (lead(record.value), lead(again.value));
        let share = (x - y).abs() / tolerance.at(x, 1.0);
        if share > most.0 {
            most = (share, (x - y).abs(), (x - y).abs() / x.abs(), Some(record.name));
        }
    }
    let (fitted_share, fitted_difference, relative, fitted_at) = most;
    assert!(
        fitted_share <= 1.0,
        "the held admission calibrates {fitted_at:?} {fitted_difference} from the controlled one, {fitted_share} of \
         admission's tolerance"
    );
    format!(
        "controlled admission: {controlled}held admission: {holding}largest difference over every row but the drive scale {difference:.3e}, {share:.3e} of admission's tolerance, at {at:?}; over the {} calibrated parameters {fitted_difference:.3e}, {relative:.3e} of its value and {fitted_share:.3e} of admission's tolerance, at {fitted_at:?}\n",
        fitted.len()
    )
}

fn the_held_minute(held: &Start) -> (Session<'_, Running>, Watch) {
    let (mut minute, mut watch) = (Minute::default(), Watch::new(held));
    let session = held.session();
    watch.see(&session);
    let session = counted_until(held, session, WALK[1] * SECOND, &mut minute, &mut watch);
    (session, watch)
}

fn the_held_runs_drive_scale_is_its_rest_at_every_step(held: &Start, watch: &Watch) -> String {
    let rest = parameter(held, "ns.drive-scale-rest").bits();
    let peak = parameter(held, "ns.drive-peak").bits();
    let (r1, d1) = (rate_factor(held, 1.0), depth_factor(held, 1.0));
    assert_eq!(
        (r1, d1),
        (1.0, 1.0),
        "the split at unity gives R(1)={r1}, D(1)={d1}"
    );
    let off: Vec<f64> = (watch.moments.iter())
        .filter(|moment| moment.sensed.scale.bits() != rest)
        .map(|moment| moment.at as f64 / SECOND as f64)
        .collect();
    assert!(
        off.is_empty(),
        "the held run's drive scale leaves its rest at {off:?} s"
    );
    let peak_off: Vec<f64> = (watch.moments.iter())
        .filter(|moment| moment.latched_peak.bits() != peak)
        .map(|moment| moment.at as f64 / SECOND as f64)
        .collect();
    assert!(
        peak_off.is_empty(),
        "the held run's latched drive peak leaves its rest at {peak_off:?} s"
    );
    format!(
        "held run: the drive scale and latched drive peak hold their rest's bits at all {} accepted steps; R(1) {r1}, D(1) {d1}\n",
        watch.moments.len()
    )
}

/// By 30 s the drive scale has stood over one for ten seconds, so the controlled run has ventilated more than the held
/// run long enough to bring its carbon dioxide under the held run's.
const WALK: [u64; 2] = [40, 60];

fn tidal(watch: &Watch, breath: &[usize]) -> f64 {
    let (shallow, deep) = (watch.moments[breath[0]..=breath[1]].iter())
        .map(|moment| moment.volume)
        .fold((f64::INFINITY, f64::NEG_INFINITY), widen);
    deep - shallow
}

struct Walked {
    breaths: usize,
    length: f64,
    ventilation: f64,
    alveolar: [f64; 2],
    arterial: f64,
    scale: f64,
    deviations: [f64; 2],
    arms: [f64; 2],
}

fn walked(watch: &Watch, [from, to]: [u64; 2]) -> Walked {
    let inside = |at: &usize| (from * SECOND..=to * SECOND).contains(&watch.moments[*at].at);
    let edges: Vec<usize> = watch.edges().into_iter().filter(inside).collect();
    let (from, to) = (edges[0], edges[edges.len() - 1]);
    let span = (watch.moments[to].at - watch.moments[from].at) as f64 / SECOND as f64;
    let tidal: f64 = (edges.windows(2)).map(|pair| tidal(watch, pair)).sum();
    let mean = |of: &dyn Fn(&Sensed) -> f64| watch.mean(from, to, |moment| of(&moment.sensed));
    let arm = |at: usize| mean(&|sensed| watch.reflex.arms(sensed)[at]);
    Walked {
        breaths: edges.len() - 1,
        length: span / (edges.len() - 1) as f64,
        ventilation: tidal / span,
        alveolar: [0, 1].map(|gas| watch.mean(from, to, |moment| moment.alveolar[gas])),
        arterial: mean(&|sensed| sensed.pressure),
        scale: mean(&|sensed| lead(sensed.scale)),
        deviations: [
            mean(&|sensed| sensed.acidity - sensed.set_points[0]),
            mean(&|sensed| sensed.measure - sensed.set_points[1]),
        ],
        arms: [arm(0), arm(1)],
    }
}

/// One quantity's means in two runs over the same stretch of the clock, so both end together whatever each run's
/// breath. The stretch cuts a breath at each end. Putting the mean of the whole breath beside a cut piece in place of
/// the piece's samples moves that run's mean by at most the piece's share of the stretch times the farthest any of its
/// samples sits from that mean: `reach` sums this over both ends of both runs, so a margin past it holds however the
/// cut breaths are counted.
struct Compared {
    means: [f64; 2],
    spans: [f64; 2],
    reach: f64,
}
impl Compared {
    fn margin(&self) -> f64 {
        self.means[0] - self.means[1]
    }
}

fn compared(ours: &Watch, theirs: &Watch, [from, to]: [u64; 2], of: impl Fn(&Moment) -> f64) -> Compared {
    let one = |watch: &Watch| {
        let moments = &watch.moments;
        let first = (moments.iter())
            .position(|moment| moment.at >= from * SECOND)
            .expect("the stretch's start");
        let last = (moments.iter())
            .rposition(|moment| moment.at <= to * SECOND)
            .expect("the stretch's end");
        let edges: Vec<usize> = (watch.edges().into_iter())
            .filter(|edge| (first..=last).contains(edge))
            .collect();
        assert!(edges.len() >= 2, "no whole breath from {from} s to {to} s");
        let span = |a: usize, b: usize| (moments[b].at - moments[a].at) as f64;
        let cut = |[a, b]: [usize; 2], [whole, next]: [usize; 2]| {
            let beside = watch.mean(whole, next, &of);
            let farthest = (a..=b)
                .map(|at| (of(&moments[at]) - beside).abs())
                .fold(0.0, larger);
            span(a, b) * farthest
        };
        let n = edges.len();
        let reach = cut([first, edges[0]], [edges[0], edges[1]])
            + cut([edges[n - 1], last], [edges[n - 2], edges[n - 1]]);
        let whole = span(first, last);
        (watch.mean(first, last, &of), whole / SECOND as f64, reach / whole)
    };
    let [(ours, our_span, our_reach), (theirs, their_span, their_reach)] = [ours, theirs].map(one);
    Compared {
        means: [ours, theirs],
        spans: [our_span, their_span],
        reach: our_reach + their_reach,
    }
}

/// The breath's own under-ventilation is the perturbation. Each link is judged by means over whole breaths inside the
/// common span and its two neighbouring starts, since the scale's ripple with the beat is more than the central arm
/// moves it in a minute. The arterial carbon dioxide link also keeps the clock-span comparison as a robustness check.
fn every_link_moves_its_reader_the_way_the_loop_needs(
    start: &Start,
    controlled: &Watch,
    held: &Watch,
) -> String {
    let period = (lead(parameter(start, "ns.inspiration-length"))
        + lead(parameter(start, "ns.expiration-length")))
        / lead(parameter(start, "ns.breath-rate"));
    let (ours, theirs) = (walked(controlled, WALK), walked(held, WALK));
    let [ours_earlier, ours_later] =
        [WALK[0] - 5, WALK[0] + 5].map(|from| walked(controlled, [from, WALK[1]]));
    let [theirs_earlier, theirs_later] = [WALK[0] - 5, WALK[0] + 5].map(|from| walked(held, [from, WALK[1]]));
    let (our_rate, our_depth) = (rate_factor(start, ours.scale), depth_factor(start, ours.scale));
    let expected_length = period / our_rate;
    let arterial = |from: u64| compared(controlled, held, [from, WALK[1]], |moment| moment.sensed.pressure);
    let (judged, [earlier, later]) = (arterial(WALK[0]), [WALK[0] - 5, WALK[0] + 5].map(arterial));
    let oxygen = compared(controlled, held, WALK, |moment| moment.sensed.oxygen).means;
    let saturation = compared(controlled, held, WALK, |moment| moment.sensed.saturation).means;
    let [central, peripheral] = ours.deviations;
    let held_central = theirs.deviations[0];
    let links = [
        (
            "under-ventilation to the central sensor",
            format!(
                "acidity {central:+.3e} from its set point against held {held_central:+.3e}; from {} s {:+.3e} against {:+.3e}, from {} s {:+.3e} against {:+.3e} (central arm sign is checked on the fixture)",
                WALK[0] - 5,
                ours_earlier.deviations[0],
                theirs_earlier.deviations[0],
                WALK[0] + 5,
                ours_later.deviations[0],
                theirs_later.deviations[0],
            ),
            central > held_central
                && ours_earlier.deviations[0] > theirs_earlier.deviations[0]
                && ours_later.deviations[0] > theirs_later.deviations[0],
        ),
        (
            "under-ventilation to the peripheral sensor",
            format!("x_p {peripheral:+.3e} from its set point"),
            peripheral > 0.0,
        ),
        (
            "the sensors to the drive scale",
            format!(
                "{:.6}, its central arm {:+.3e} and peripheral arm {:+.3e}; from {} s {:.6}, from {} s {:.6}",
                ours.scale,
                ours.arms[0],
                ours.arms[1],
                WALK[0] - 5,
                ours_earlier.scale,
                WALK[0] + 5,
                ours_later.scale
            ),
            ours.scale > 1.0 && ours_earlier.scale > 1.0 && ours_later.scale > 1.0 && ours.arms[1] > 0.0,
        ),
        (
            "the drive scale to the breath",
            format!(
                "{:.4} s a breath against period / R(C) {expected_length:.4} s (R(C) {our_rate:.6}, D(C) {our_depth:.6}), period {period:.4} s, held {:.4} s",
                ours.length, theirs.length
            ),
            our_depth > 1.0
                && (ours.length - expected_length).abs() <= 1e-3
                && (theirs.length - period).abs() <= 1e-3,
        ),
        (
            "the breath to ventilation",
            format!(
                "{:.2} a second against held {:.2}",
                ours.ventilation, theirs.ventilation
            ),
            ours.ventilation > theirs.ventilation,
        ),
        (
            "ventilation to alveolar carbon dioxide",
            format!(
                "{:.4} against held {:.4}; alveolar oxygen {:.4} against held {:.4}",
                ours.alveolar[1], theirs.alveolar[1], ours.alveolar[0], theirs.alveolar[0]
            ),
            ours.alveolar[1] < theirs.alveolar[1],
        ),
        (
            "alveolar to arterial carbon dioxide",
            format!(
                "over whole breaths from {} s to {} s, {:.4} against held {:.4}, by {:+.3e}; from {} s by {:+.3e}, from {} s by {:+.3e}; over the clock {:.4} s and {:.4} s, {:.4} against held {:.4}, by {:+.3e} where the cut breaths reach {:.3e}; from {} s by {:+.3e}, from {} s by {:+.3e}; arterial oxygen pressure {:.4} against held {:.4}, saturation {:.6} against held {:.6}",
                WALK[0],
                WALK[1],
                ours.arterial,
                theirs.arterial,
                ours.arterial - theirs.arterial,
                WALK[0] - 5,
                ours_earlier.arterial - theirs_earlier.arterial,
                WALK[0] + 5,
                ours_later.arterial - theirs_later.arterial,
                judged.spans[0],
                judged.spans[1],
                judged.means[0],
                judged.means[1],
                judged.margin(),
                judged.reach,
                WALK[0] - 5,
                earlier.margin(),
                WALK[0] + 5,
                later.margin(),
                oxygen[0],
                oxygen[1],
                saturation[0],
                saturation[1]
            ),
            ours.arterial < theirs.arterial
                && ours_earlier.arterial < theirs_earlier.arterial
                && ours_later.arterial < theirs_later.arterial
                && judged.margin() < -judged.reach
                && earlier.margin() < 0.0
                && later.margin() < 0.0,
        ),
    ];
    let mut report = format!(
        "sign walk over whole breaths from {} s to {} s: {} controlled breaths, {} held\n",
        WALK[0], WALK[1], ours.breaths, theirs.breaths
    );
    for (link, reading, _) in &links {
        writeln!(report, "{link}: {reading}").expect("a string takes it");
    }
    let wrong: Vec<&str> = (links.iter())
        .filter(|(_, _, right)| !right)
        .map(|(link, _, _)| *link)
        .collect();
    assert!(wrong.is_empty(), "{report}wrong way: {wrong:?}");
    report
}

/// Sleep enters 30 s after the anchor, where the awake walk starts. No accepted head falls on 30 s and an input stamped
/// before the head it is enqueued at is refused, so the branch resumes the awake run's last head before 30 s, which
/// costs half a minute of the body where the admitted checkpoint would cost a whole one.
const ASLEEP: u64 = 30;
const WAKES: u64 = 150;
const ENDS: u64 = 300;

/// The branch's watch takes the awake run's moments up to the branch point, so it holds the branch's history from
/// admission, as the branch's certificate does. Its core is its own, so its solves stay out of the awake run's count.
fn the_sleeping_branch<'s>(
    start: &'s Start,
    saved: &Checkpoint,
    core: &'s ng_solver::Core,
    awake: &Watch,
) -> (Session<'s, Running>, Watch, u64) {
    let mut session =
        Session::resume(saved, &start.identity, &start.body, core, &start.links).expect("resumed");
    let head = session.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
    assert!(
        head < ASLEEP * SECOND,
        "the branch starts {head} ns after the anchor"
    );
    for (id, at, sleep) in [
        (&b"asleep"[..], ASLEEP, Sleep::Nrem),
        (b"awake again", WAKES, Sleep::Awake),
    ] {
        let event = BoundaryEvent::new(
            InputId::new(Digest::of_canonical(id)),
            SimTime::from_ns(anchor_moment().nanoseconds() + at * SECOND),
            BoundaryInput::Sleep(sleep),
        );
        let input =
            AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), event);
        session.enqueue(input).expect("enqueued");
    }
    let mut watch = Watch::new(start);
    watch.moments = (awake.moments.iter())
        .filter(|moment| moment.at < head)
        .cloned()
        .collect();
    watch.see(&session);
    let session = counted_until(
        start,
        session,
        WALK[1] * SECOND,
        &mut Minute::default(),
        &mut watch,
    );
    (session, watch, head)
}

/// What the breath pieces cut at a stretch's two ends can move a run's ventilation over its whole breaths there. A
/// piece counted at the ventilation of any breath that overlaps the stretch moves the mean by at most the piece's
/// share of the stretch times the farthest such a breath sits from the mean. The minute ends inside a breath, which is
/// taken to breathe within the range of the breaths before it.
fn ventilation_reach(watch: &Watch, [from, to]: [u64; 2], mean: f64) -> f64 {
    let at = |index: usize| watch.moments[index].at;
    let edges = watch.edges();
    let farthest = (edges.windows(2))
        .filter(|breath| at(breath[1]) > from * SECOND && at(breath[0]) < to * SECOND)
        .map(|breath| {
            let length = (at(breath[1]) - at(breath[0])) as f64 / SECOND as f64;
            (tidal(watch, breath) / length - mean).abs()
        })
        .fold(0.0, larger);
    let inside: Vec<u64> = (edges.into_iter())
        .map(at)
        .filter(|edge| (from * SECOND..=to * SECOND).contains(edge))
        .collect();
    let cut = (inside[0] - from * SECOND) + (to * SECOND - inside[inside.len() - 1]);
    cut as f64 / ((to - from) * SECOND) as f64 * farthest
}

/// Sleep's two signs against the awake run from the same head, judged as the awake walk judges its arterial link:
/// ventilation over each run's whole breaths with what the cut pieces can move it, arterial carbon dioxide over the
/// clock, and both again from five seconds earlier and later. The stretch starts ten seconds after sleep enters,
/// because the arteries lag the lung and the longer breath moves their swing out of step with the awake run's: the
/// sleeping run's arterial carbon dioxide still reads under the awake run's at single moments to 38 s, inside the
/// second sleeping breath, and stays over it from 39 s.
const SLEPT: [u64; 2] = [40, 60];

fn sleep_lowers_ventilation_and_raises_arterial_carbon_dioxide(
    asleep: &Watch,
    awake: &Watch,
    head: u64,
) -> String {
    let judged = |from: u64| {
        let stretch = [from, SLEPT[1]];
        let [ours, theirs] = [asleep, awake].map(|watch| walked(watch, stretch));
        let reach = ventilation_reach(asleep, stretch, ours.ventilation)
            + ventilation_reach(awake, stretch, theirs.ventilation);
        let arterial = compared(asleep, awake, stretch, |moment| moment.sensed.pressure);
        (ours, theirs, reach, arterial)
    };
    let (ours, theirs, reach, arterial) = judged(SLEPT[0]);
    let [earlier, later] = [SLEPT[0] - 5, SLEPT[0] + 5]
        .map(judged)
        .map(|(ours, theirs, _, arterial)| (ours.ventilation - theirs.ventilation, arterial.margin()));
    let lower = ours.ventilation - theirs.ventilation;
    let report = format!(
        "asleep from {ASLEEP} s, branched at {:.6} s; over whole breaths from {} s to {} s, {} breaths asleep and {} awake\n\
         asleep the drive scale {:.6} and the breath {:.4} s, awake {:.6} and {:.4} s\n\
         ventilation {:.2} a second asleep against {:.2} awake, by {lower:+.3e} where the cut pieces reach {reach:.3e}; from {} s by {:+.3e}, from {} s by {:+.3e}\n\
         arterial carbon dioxide over the clock, {:.4} s and {:.4} s, {:.4} asleep against {:.4} awake, by {:+.3e} where the cut breaths reach {:.3e}; from {} s by {:+.3e}, from {} s by {:+.3e}\n\
         alveolar carbon dioxide {:.4} asleep against {:.4} awake\n",
        head as f64 / SECOND as f64,
        SLEPT[0],
        SLEPT[1],
        ours.breaths,
        theirs.breaths,
        ours.scale,
        ours.length,
        theirs.scale,
        theirs.length,
        ours.ventilation,
        theirs.ventilation,
        SLEPT[0] - 5,
        earlier.0,
        SLEPT[0] + 5,
        later.0,
        arterial.spans[0],
        arterial.spans[1],
        arterial.means[0],
        arterial.means[1],
        arterial.margin(),
        arterial.reach,
        SLEPT[0] - 5,
        earlier.1,
        SLEPT[0] + 5,
        later.1,
        ours.alveolar[1],
        theirs.alveolar[1]
    );
    assert!(
        lower < -reach && earlier.0 < 0.0 && later.0 < 0.0,
        "{report}sleep does not lower ventilation"
    );
    assert!(
        arterial.margin() > arterial.reach && earlier.1 > 0.0 && later.1 > 0.0,
        "{report}sleep does not raise arterial carbon dioxide"
    );
    report
}

/// The branch's certificate covers its whole history, the awake stretch and the transition with the sleeping stretch,
/// since its windows have no start. Each worst change names its window, and the watch's figures from sleep's stamp on
/// set the sleeping stretch apart.
fn the_sleeping_branchs_breathing_books(
    start: &Start,
    branch: &Session<'_, Running>,
    watch: &Watch,
) -> String {
    let certificate = certified(start, branch);
    let figures = watch.figures(ASLEEP);
    let seconds = |at: SimTime| (at.nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64;
    let mut report = String::new();
    for (book, sits, _) in RULE {
        if let Some((_, figures)) = (figures.iter()).find(|(of, _)| *of == book && sits == Sits::Anywhere) {
            let (worst, window) = worst_change(start, &certificate, book, sits);
            let window = window.expect("a window");
            writeln!(
                report,
                "asleep {book:?}: worst {worst:.4e} from {:.3} s to {:.3} s; from {ASLEEP} s any ten seconds {:.4e}, inside a breath {:.4e}",
                seconds(window.start()),
                seconds(window.end()),
                figures.steady,
                figures.inside_a_breath
            )
            .expect("a string takes it");
        }
    }
    report
}

const WOKEN: [u64; 2] = [WAKES + 10, ENDS];

/// Ticket 12's seventh box: the lung gas's water share is held at its vapour limit, shown on the body at five
/// minutes. The reference run's last whole breath runs from 293.977 s to 298.739 s, ending 1.261 s before 300 s, and
/// over it the time mean of the alveolar gas's water share over the saturated vapour share is 1.000140, an excess of
/// 1.40e-4. The tolerance is twice that, rounded up to one figure (native-contract 85's rule).
const VAPOUR_LIMIT: f64 = 3e-4;

fn the_sleeping_branch_wakes_and_runs_on<'s>(
    start: &Start,
    asleep: Session<'s, Running>,
    watch: &mut Watch,
    awake: &Watch,
) -> (Session<'s, Running>, String) {
    let reference = counted_until(start, asleep, ENDS * SECOND, &mut Minute::default(), watch);
    let edges = watch.edges();
    let [from, to] = [edges[edges.len() - 2], edges[edges.len() - 1]];
    let share = watch.mean(from, to, |moment| moment.wet) / SATURATED_VAPOUR_SHARE;
    let mut report = format!(
        "the last whole breath from {:.3} s to {:.3} s: alveolar water {share:.6} of the saturated vapour share\n",
        watch.moments[from].at as f64 / SECOND as f64,
        watch.moments[to].at as f64 / SECOND as f64
    );
    assert!(
        (share - 1.0).abs() <= VAPOUR_LIMIT,
        "{report}the lung gas's water share is not held at its vapour limit within {VAPOUR_LIMIT:e}"
    );
    let [woken, slept] = [WOKEN, SLEPT].map(|stretch| walked(watch, stretch));
    let theirs = walked(awake, SLEPT);
    writeln!(
        report,
        "awake again from {WAKES} s to {ENDS} s; over whole breaths from {} s, {} breaths, the drive scale {:.6} and the breath {:.4} s, against {:.6} and {:.4} s awake and {:.6} and {:.4} s asleep",
        WOKEN[0],
        woken.breaths,
        woken.scale,
        woken.length,
        theirs.scale,
        theirs.length,
        slept.scale,
        slept.length
    )
    .expect("a string takes it");
    let period = (lead(parameter(start, "ns.inspiration-length"))
        + lead(parameter(start, "ns.expiration-length")))
        / lead(parameter(start, "ns.breath-rate"));
    let (woken_rate, awake_rate) = (rate_factor(start, woken.scale), rate_factor(start, theirs.scale));
    assert!(
        woken.scale > theirs.scale
            && (woken.length - period / woken_rate).abs() <= 1e-3
            && (theirs.length - period / awake_rate).abs() <= 1e-3,
        "{report}waking does not lift the drive back over the awake run's at R(C)"
    );
    (reference, report)
}

/// Stretches of the reference run in seconds after the anchor: one asleep in each clock minute that sleep touches and
/// one awake in each minute after waking. Each keeps 5 s from the ends of its minute and its sleep state, so the first
/// accepted heads at or past its two ends lie inside both.
const FOLLOWED: [[u64; 2]; 6] = [
    [35, 55],
    [65, 115],
    [125, 145],
    [155, 175],
    [185, 235],
    [245, 295],
];

/// Ticket 12's PR 12c, sleep's step on the body. The set point's target holds still over each stretch of `FOLLOWED`,
/// so the set point's rate keeps its sign and shrinks across it, and its mean lies between its form at the two ends.
fn sleeps_step_reaches_the_set_point(start: &Start, watch: &Watch) -> String {
    const MINUTE: u64 = 60 * SECOND;
    let thermostat = Thermostat::of(start);
    let head = |at: u64| {
        (watch.moments.iter())
            .find(|moment| moment.at >= at * SECOND)
            .expect("an accepted head")
    };
    let mut report = String::new();
    for [from, to] in FOLLOWED {
        let (first, last) = (head(from), head(to));
        let minute = first.at / MINUTE;
        let asleep = first.at >= ASLEEP * SECOND && last.at <= WAKES * SECOND;
        assert!(
            last.at <= (minute + 1) * MINUTE && (asleep || first.at >= WAKES * SECOND),
            "the heads at {} ns and {} ns are not in one clock minute and one sleep state",
            first.at,
            last.at
        );
        let target = thermostat
            .law
            .target(RUN_CLOCK[minute as usize], if asleep { 1.0 } else { 0.0 });
        let over = (last.at - first.at) as f64 / SECOND as f64;
        let moved = lead(last.set_point.minus(first.set_point)) / over;
        let [early, late] =
            [first, last].map(|moment| thermostat.law.speed * (target - lead(moment.set_point)));
        let (low, high) = if early < late {
            (early, late)
        } else {
            (late, early)
        };
        let slack = thermostat.law.speed * error_scale(target);
        let line = format!(
            "the set point {} at 06:{} from {:.3} s to {:.3} s: moves {moved:.9e} a second, its form {early:.9e} to {late:.9e}",
            if asleep { "asleep" } else { "awake" },
            55 + minute,
            first.at as f64 / SECOND as f64,
            last.at as f64 / SECOND as f64
        );
        assert!(low - slack <= moved && moved <= high + slack, "{line}");
        writeln!(report, "{line}").expect("a string takes it");
    }
    report
}

fn seconds(ns: u64) -> f64 {
    (ns - anchor_moment().nanoseconds()) as f64 / SECOND as f64
}

fn within(refused: &mut Vec<String>, name: String, measured: f64, (below, figure): Figure) {
    if !(below < 2.0 * measured && 2.0 * measured <= figure) {
        refused.push(format!(
            "{name}: twice {measured:.4e} is not over {below:e} and at most {figure:e}"
        ));
    }
}

/// The certificate keeps one window a combination, so the rates are read from the record's sealed edges, on the
/// windows the evaluator opens.
fn the_reference_run_passes_the_bodys_policy_and_rule_holds_each_figure_to_it(
    start: &Start,
    reference: &Session<'_, Running>,
    watch: &Watch,
) -> String {
    let certificate = certified(start, reference);
    let rhythm = certificate.rhythm().expect("windows between breath edges");
    let (length, settling) = (rhythm.windows().length_ns().get(), rhythm.windows().settling_ns());
    let view = reference.conservation();
    let span = view.span().expect("a span");
    let (clock, _) = (view.rhythms())
        .find(|&(_, phase)| phase == rhythm.windows().clock())
        .expect("the breath's rhythm");
    let members: Vec<Vec<QuantityId>> = (RULE.iter())
        .map(|&(book, sits, _)| {
            let held = |&quantity: &QuantityId| holds(&start.body, (book, sits), quantity);
            view.basis().ids().filter(held).collect()
        })
        .collect();
    let order = view.in_time_order().expect("the history in time order");
    let mut edges: Vec<(u64, Vec<Vec<f64>>)> = Vec::new();
    for segment in order.from(span.start()) {
        let (_, segment) = segment.expect("a link");
        if segment.ends_on_edge(clock) {
            let interval = segment.interval();
            let at =
                |quantity: &QuantityId| lead(segment.inventory(*quantity).on(interval).expect("its own")[1]);
            let values = members.iter().map(|row| row.iter().map(at).collect()).collect();
            edges.push((interval.end().nanoseconds(), values));
        }
    }
    let mut worst = vec![[(0.0, 0, 0); 2]; RULE.len()];
    let mut judged = 0;
    for (open, (opened, before)) in edges.iter().enumerate() {
        let Some((closed, after)) = edges[open + 1..]
            .iter()
            .find(|(closed, _)| closed - opened >= length)
        else {
            continue;
        };
        judged += 1;
        let stretch = usize::from(opened - span.start().nanoseconds() >= settling);
        let long = (closed - opened) as f64 / SECOND as f64;
        for (held, (before, after)) in worst.iter_mut().zip(before.iter().zip(after)) {
            for (before, after) in before.iter().zip(after) {
                let rate = (after - before).abs() / long;
                if held[stretch].1 == 0 || rate > held[stretch].0 {
                    held[stretch] = (rate, *opened, *closed);
                }
            }
        }
    }
    assert_eq!(judged, rhythm.judged(), "the windows the evaluator opens");
    let gaps = edges.windows(2).map(|pair| (pair[1].0 - pair[0].0, pair[1].0));
    let (gap, ending) = gaps.fold((0, 0), |most, gap| if gap.0 > most.0 { gap } else { most });
    let gap = gap as f64 / SECOND as f64;
    let widest = rhythm.widest();
    let mut report = format!(
        "reference run: {} breath edges from {:.3} s to {:.3} s, {judged} windows between edges, the widest gap {gap:.4} s to {:.3} s, the widest stretch {:.4} s to {:.3} s\n",
        edges.len(),
        seconds(edges[0].0),
        seconds(edges[edges.len() - 1].0),
        seconds(ending),
        widest.length_ns() as f64 / SECOND as f64,
        seconds(widest.end().nanoseconds())
    );
    let mut refused = Vec::new();
    within(&mut refused, "the widest stretch".into(), gap, WIDEST);
    let figures = watch.figures(20);
    for (&(book, sits, [drift, settled, early]), [before, after]) in RULE.iter().zip(&worst) {
        let (ten, window) = worst_change(start, &certificate, book, sits);
        let window = window.expect("a window");
        let breath = (figures.iter())
            .find(|(of, _)| *of == book && sits == Sits::Anywhere)
            .map(|(_, figures)| figures.inside_a_breath);
        let at = match sits {
            Sits::Anywhere => "",
        };
        let name = format!("{book:?}{at}");
        let inside = breath.map_or(String::new(), |breath| format!(", inside a breath {breath:.4e}"));
        writeln!(
            report,
            "{name}: ten seconds {ten:.4e} from {:.3} s{inside}; between edges {:.4e} a second from {:.3} s to {:.3} s, before the settling time {:.4e} from {:.3} s to {:.3} s",
            seconds(window.start().nanoseconds()),
            after.0,
            seconds(after.1),
            seconds(after.2),
            before.0,
            seconds(before.1),
            seconds(before.2)
        )
        .expect("a string takes it");
        if book == Book::Of(Species::Water) {
            if ten != 0.0 || breath.unwrap_or(0.0) != 0.0 || after.0 != 0.0 || before.0 != 0.0 {
                refused.push(format!(
                    "{name}'s static water pools moved: ten={ten:.4e}, breath={:?}, edge={:.4e}, settling={:.4e}",
                    breath, after.0, before.0
                ));
            }
        } else {
            within(
                &mut refused,
                format!("{name}'s drift"),
                breath.map_or(ten, |breath| larger(ten, breath)),
                drift,
            );
            within(&mut refused, format!("{name}'s edge rate"), after.0, settled);
            if QUARTER_EARLY.contains(&(book, sits)) {
                if 2.0 * before.0 > early.1 {
                    refused.push(format!(
                        "{name}'s settling rate: twice {:.4e} exceeds {:e}",
                        before.0, early.1
                    ));
                }
            } else {
                within(&mut refused, format!("{name}'s settling rate"), before.0, early);
            }
        }
    }
    assert!(refused.is_empty(), "{report}{}", refused.join("\n"));
    report
}

/// Measured and held by no assertion: one seed, and a run that sleeps on the way.
fn the_salts_into_the_body_over_the_first_minute_and_a_period_of_evaporations_forcing(
    start: &Start,
    minute: &Session<'_, Running>,
    reference: &Session<'_, Running>,
) -> String {
    let body = &start.body;
    let columns = every_column(body);
    let anchor = anchor_moment().nanoseconds();
    let period = lead(parameter(start, "mt.evaporation-period"));
    let mut report = format!(
        "evaporation's forcing: its period {period} s, the anchor {} periods from the clock's zero\n",
        anchor as f64 / SECOND as f64 / period
    );
    let routes: [fn(&str, &str) -> bool; 4] = [
        |owner, local| owner == "Boundary" && local.starts_with("gut "),
        |_, local| local == "urine",
        |owner, local| owner == "MT" && local.starts_with("sweat "),
        |owner, local| owner == "GI" && local.starts_with("feces "),
    ];
    for (run, label, to) in [
        (minute, "the first minute", 60),
        (reference, "the reference run", ENDS),
    ] {
        let extent = extents(run, &columns, anchor + to * SECOND);
        for species in [Species::Sodium, Species::Chloride] {
            let [gut, urine, sweat, feces] = routes.map(|picks| {
                let picked = |column: &&ColumnId| {
                    let origin = body.columns()[column.index()].origin();
                    picks(origin.owner, origin.local)
                };
                let moved = |&column: &ColumnId| {
                    count(body, column, |_, of, _| of == species) * extent[column.index()]
                };
                columns.iter().filter(picked).map(moved).sum::<f64>() / to as f64
            });
            writeln!(
                report,
                "{species:?} over {label} from 0 s to {to} s: gut {gut:+.6e}, urine {urine:+.6e}, sweat {sweat:+.6e}, feces {feces:+.6e}, gut less urine less sweat less feces {:+.4e} a second",
                gut + urine + sweat + feces
            )
            .expect("a string takes it");
        }
    }
    report
}

fn the_held_runs_breathing_books(held: &Start, minute: &Session<'_, Running>, watch: &Watch) -> String {
    let certificate = certified(held, minute);
    let figures = watch.figures(20);
    let mut report = String::new();
    for (book, sits, _) in RULE {
        if let Some((_, figures)) = (figures.iter()).find(|(of, _)| *of == book && sits == Sits::Anywhere) {
            let (worst, _) = worst_change(held, &certificate, book, sits);
            writeln!(report, "held {book:?}: {}", line(worst, figures)).expect("a string takes it");
        }
    }
    report
}

const QUARTER_ENDS: u64 = 60;
const LEAK_ENDS: u64 = 40;
const LOOSE: f64 = 1e30;
const NET_BAND: f64 = 0.05;

impl Leak {
    const ALL: [Leak; 4] = [Leak::Oxygen, Leak::Carbon, Leak::NitrogenGas, Leak::Vasopressin];
    fn book(self) -> Book {
        match self {
            Leak::Oxygen => Book::Element(Element::Oxygen),
            Leak::Carbon => Book::Element(Element::Carbon),
            Leak::NitrogenGas => Book::Of(Species::NitrogenGas),
            Leak::Vasopressin => Book::Of(Species::Vasopressin),
        }
    }
    fn settled(self, body: &CompiledBody, windows: SlidingWindows) -> Compensated {
        let (policy, quantity) = (
            body_certificate(body, windows).expect("the body's policy"),
            self.quantity(body),
        );
        let (_, rates) = policy.edges().expect("windows between breath edges");
        (rates.iter().find(|rate| rate.quantity() == quantity))
            .unwrap_or_else(|| panic!("the body rates {self:?}'s {quantity:?}"))
            .settled()
    }
    fn alone(self, body: &CompiledBody, windows: SlidingWindows) -> CertificatePolicy {
        let (quantity, rate) = (self.quantity(body), lead(self.settled(body, windows)));
        let rate = match self {
            Leak::Oxygen | Leak::Carbon => EdgeRate::element(quantity, finite(rate), None),
            Leak::NitrogenGas => EdgeRate::new::<NitrogenGas>(quantity, finite(rate), None),
            Leak::Vasopressin => EdgeRate::new::<Vasopressin>(quantity, finite(rate), None),
        }
        .expect("its own dimension");
        let loose = certificate_with(body, windows, &Loose).expect("a loose policy");
        loose
            .between_edges(edge_windows(body), vec![rate])
            .expect("its rates")
    }
    fn quantity(self, body: &CompiledBody) -> QuantityId {
        let mut held = (body.conserved_basis().ids()).filter(|quantity| quantity.book() == self.book());
        match (held.next(), held.next()) {
            (Some(quantity), None) => quantity,
            _ => panic!("{self:?}'s row is not one combination"),
        }
    }
}

struct Loose;
impl DriftTable for Loose {
    fn names(&self, _: Species) -> bool {
        true
    }
    fn drift<Q: Substance>(&self) -> Result<Measure<Q>, AdmissionError> {
        Measure::new(LOOSE)
    }
    fn element(&self, _: Element, _: &[SiteId]) -> Result<Option<Measure<Atoms>>, AdmissionError> {
        Measure::new(LOOSE).map(Some)
    }
}

fn at_the_edges(run: &Session<'_, Running>, clock: Slot, quantities: &[QuantityId]) -> Vec<(u64, Vec<f64>)> {
    let view = run.conservation();
    let span = view.span().expect("a span");
    let (rhythm, _) = (view.rhythms())
        .find(|&(_, phase)| phase == clock)
        .expect("the breath's rhythm");
    let order = view.in_time_order().expect("the history in time order");
    let mut edges = Vec::new();
    for segment in order.from(span.start()) {
        let (_, segment) = segment.expect("a link");
        if segment.ends_on_edge(rhythm) {
            let interval = segment.interval();
            let at =
                |quantity: &QuantityId| lead(segment.inventory(*quantity).on(interval).expect("its own")[1]);
            edges.push((interval.end().nanoseconds(), quantities.iter().map(at).collect()));
        }
    }
    edges
}

fn sliding(run: &Session<'_, Running>) -> SlidingWindows {
    let reached = run.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
    SlidingWindows::new(NonZeroU64::new(10 * SECOND).expect("a window"), reached).expect("windows")
}

/// The body's windows between breath edges, which no run's length moves.
fn edge_windows(body: &CompiledBody) -> EdgeWindows {
    let policy = body_certificate(body, SlidingWindows::new(NonZeroU64::MIN, 1).expect("windows"))
        .expect("the body's policy");
    let (windows, _) = policy.edges().expect("windows between breath edges");
    windows
}

fn settled_edge(windows: EdgeWindows, edges: &[(u64, Vec<f64>)]) -> usize {
    (edges.iter())
        .position(|(at, _)| at - anchor_moment().nanoseconds() >= windows.settling_ns())
        .expect("an edge after the settling time")
}

fn nets(
    windows: EdgeWindows,
    control: &[(u64, Vec<f64>)],
    leaking: &[(u64, Vec<f64>)],
) -> (Interval, [usize; 2], Vec<f64>) {
    let open = settled_edge(windows, leaking);
    let close = (open + 1..leaking.len())
        .find(|&close| leaking[close].0 - leaking[open].0 >= windows.length_ns().get())
        .expect("the window closes");
    for edge in [open, close] {
        let apart = leaking[edge].0.abs_diff(control[edge].0);
        assert!(
            apart < MILLISECOND,
            "edge {edge} of the two runs is {apart} ns apart"
        );
    }
    let window = Interval::new(
        SimTime::from_ns(leaking[open].0),
        SimTime::from_ns(leaking[close].0),
    )
    .expect("a window");
    let long = window.length_ns() as f64 / SECOND as f64;
    let changed = |run: &[(u64, Vec<f64>)], index: usize| run[close].1[index] - run[open].1[index];
    let nets = (0..leaking[open].1.len())
        .map(|index| (changed(leaking, index) - changed(control, index)) / long)
        .collect();
    (window, [open, close], nets)
}

#[test]
fn at_a_quarter_each_leak_is_refused_between_edges_against_its_drift() {
    let start = Start::leaking(QUARTER);
    assert_eq!(lead(parameter(&start, "ns.breath-rate")), QUARTER);
    let quantities = Leak::ALL.map(|leak| leak.quantity(&start.body));
    let windows = edge_windows(&start.body);
    let control = {
        let run = until(start.session(), LEAK_ENDS * SECOND);
        for leak in Leak::ALL {
            let alone = leak.alone(&start.body, sliding(&run));
            if let Err(failed) = certify(&run.conservation(), &alone) {
                panic!("the run with no leak is refused by {leak:?}'s own policy: {failed:?}");
            }
        }
        at_the_edges(&run, windows.clock(), &quantities)
    };
    let (from, to) = (
        &control[settled_edge(windows, &control)],
        &control[control.len() - 1],
    );
    let drifts =
        (0..quantities.len()).map(|row| (to.1[row] - from.1[row]) / ((to.0 - from.0) as f64 / SECOND as f64));
    let mut session = start.session();
    let opens = gate(windows.settling_ns(), Gate::Open);
    let input = AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), opens);
    session.enqueue(input).expect("enqueued");
    let leaking = until(session, LEAK_ENDS * SECOND);
    let edges = at_the_edges(&leaking, windows.clock(), &quantities);
    let (window, [open, close], nets) = nets(windows, &control, &edges);
    assert!(window.start().nanoseconds() - anchor_moment().nanoseconds() >= windows.settling_ns());
    let mut report = format!(
        "leaking body at {QUARTER} a second: with its gate shut it passes each leak's own policy over {LEAK_ENDS} s; its rows' mean change from {:.3} s to {:.3} s\n",
        seconds(from.0),
        seconds(to.0)
    );
    let mut off = Vec::new();
    for ((leak, drift), net) in Leak::ALL.into_iter().zip(drifts).zip(nets) {
        assert!(
            drift * leak.size() < 0.0,
            "{leak:?} leaks {:+e} a second and the run with no leak moves {drift:+.4e} a second",
            leak.size()
        );
        if (net - leak.size()).abs() > NET_BAND * leak.size().abs() {
            off.push(format!(
                "{leak:?} nets {net:+.4e} a second against its size {:+e}",
                leak.size()
            ));
        }
        let (rate, into) = leak.route();
        writeln!(
            report,
            "{:?} moves {drift:+.4e} a second; its leak, {rate:+e} a second of {into}, nets {net:+.4e} from {:.3} s to {:.3} s against its size {:+e}",
            leak.book(),
            seconds(window.start().nanoseconds()),
            seconds(window.end().nanoseconds()),
            leak.size()
        )
        .expect("a string takes it");
    }
    assert!(off.is_empty(), "{report}{}", off.join("\n"));
    let long = window.length_ns() as f64 / SECOND as f64;
    for (at, leak) in Leak::ALL.into_iter().enumerate() {
        let alone = leak.alone(&start.body, sliding(&leaking));
        let failure = certify(&leaking.conservation(), &alone).expect_err("the leak is refused");
        assert_eq!(
            (failure.check(), failure.quantity(), failure.window()),
            (CertificateCheck::EdgeDrift, Some(quantities[at]), Some(window)),
            "{leak:?}"
        );
        let moved = edges[close].1[at] - edges[open].1[at];
        let rate = lead(leak.settled(&start.body, sliding(&leaking)));
        let (change, allowance) = (
            lead(failure.residual()),
            lead(failure.allowance().expect("an allowance")),
        );
        assert!(
            (allowance - rate * long).abs() <= 1e-12 * allowance,
            "{leak:?}'s allowance {allowance:e} is not its rate {rate:e} over {long} s"
        );
        assert!(
            (change - moved.abs()).abs() <= 1e-9 * change && moved * leak.size() > 0.0 && change > allowance,
            "{leak:?} changed {change:e} against {allowance:e}, and {moved:+e} at its edges"
        );
        writeln!(
            report,
            "{:?} refused between edges from {:.3} s to {:.3} s: changed {moved:+.4e} against {allowance:.4e}",
            leak.book(),
            seconds(window.start().nanoseconds()),
            seconds(window.end().nanoseconds()),
        )
        .expect("a string takes it");
    }
    expect![[r#"
        leaking body at 0.25 a second: with its gate shut it passes each leak's own policy over 40 s; its rows' mean change from 20.001 s to 40.001 s
        Element(Oxygen) moves -1.5746e2 a second; its leak, +2.87e2 a second of oxygen gas into the arteries' blood, nets +5.9260e2 from 20.001 s to 32.001 s against its size +6e2
        Element(Carbon) moves -7.0275e0 a second; its leak, +5.39e1 a second of carbon dioxide into the arteries' blood, nets +4.9521e1 from 20.001 s to 32.001 s against its size +5e1
        Of(NitrogenGas) moves -2.0138e0 a second; its leak, +1.9e2 a second of nitrogen gas into the pulmonary bed's gas, nets +3.0329e1 from 20.001 s to 32.001 s against its size +3e1
        Of(Vasopressin) moves -1.8835e-3 a second; its leak, +2.45e-2 a second of vasopressin into the central veins' blood, nets +2.9613e-2 from 20.001 s to 32.001 s against its size +3e-2
        Element(Oxygen) refused between edges from 20.001 s to 32.001 s: changed +5.2545e3 against 4.8001e3
        Element(Carbon) refused between edges from 20.001 s to 32.001 s: changed +5.0968e2 against 3.6000e2
        Of(NitrogenGas) refused between edges from 20.001 s to 32.001 s: changed +3.3702e2 against 2.4000e2
        Of(Vasopressin) refused between edges from 20.001 s to 32.001 s: changed +3.3449e-1 against 1.2000e-1
    "#]]
    .assert_eq(&report);
}

/// Settling rates governed by the 0.25/s control run rather than the 300 s reference run.
const QUARTER_EARLY: [(Book, Sits); 2] = [
    (Book::Element(Element::Carbon), Sits::Anywhere),
    (Book::Of(Species::NitrogenGas), Sits::Anywhere),
];

#[test]
fn at_a_quarter_the_run_with_no_leak_passes_the_bodys_policy() {
    let start = Start::held_at(finite(QUARTER));
    assert_eq!(lead(parameter(&start, "ns.breath-rate")), QUARTER);
    let run = until(start.session(), QUARTER_ENDS * SECOND);
    let certificate = certified(&start, &run);
    let rhythm = certificate.rhythm().expect("windows between edges");
    let judged = rhythm.judged();
    let (length, settling) = (rhythm.windows().length_ns().get(), rhythm.windows().settling_ns());
    let view = run.conservation();
    let span = view.span().expect("a span");
    let (clock, _) = (view.rhythms())
        .find(|&(_, phase)| phase == rhythm.windows().clock())
        .expect("the breath's rhythm");
    let members: Vec<Vec<QuantityId>> = (QUARTER_EARLY.iter())
        .map(|&(book, sits)| {
            view.basis()
                .ids()
                .filter(|&quantity| holds(&start.body, (book, sits), quantity))
                .collect()
        })
        .collect();
    let order = view.in_time_order().expect("the history in time order");
    let mut edges: Vec<(u64, Vec<Vec<f64>>)> = Vec::new();
    for segment in order.from(span.start()) {
        let (_, segment) = segment.expect("a link");
        if segment.ends_on_edge(clock) {
            let interval = segment.interval();
            let at =
                |quantity: &QuantityId| lead(segment.inventory(*quantity).on(interval).expect("its own")[1]);
            let values = members.iter().map(|row| row.iter().map(at).collect()).collect();
            edges.push((interval.end().nanoseconds(), values));
        }
    }
    let mut worst = [0.0; QUARTER_EARLY.len()];
    for (open, (opened, before)) in edges.iter().enumerate() {
        if opened - span.start().nanoseconds() >= settling {
            continue;
        }
        let Some((closed, after)) = edges[open + 1..]
            .iter()
            .find(|(closed, _)| closed - opened >= length)
        else {
            continue;
        };
        let long = (closed - opened) as f64 / SECOND as f64;
        for (slot, (before, after)) in worst.iter_mut().zip(before.iter().zip(after)) {
            for (before, after) in before.iter().zip(after) {
                let rate = (after - before).abs() / long;
                if rate > *slot {
                    *slot = rate;
                }
            }
        }
    }
    for (&(book, sits), &measured) in QUARTER_EARLY.iter().zip(&worst) {
        let (_, _, [_, _, (below, figure)]) = RULE
            .iter()
            .find(|(b, s, _)| (*b, *s) == (book, sits))
            .expect("in RULE");
        assert!(
            *below < measured && measured <= *figure,
            "{book:?} {sits:?} settling rate at {QUARTER}/s is {measured:.4e}, not in ({below:e}, {figure:e}]"
        );
    }
    let report = format!(
        "held run at {QUARTER} a second: passes the body's policy over {QUARTER_ENDS} s, {judged} windows between edges\n"
    );
    expect![[r#"
        held run at 0.25 a second: passes the body's policy over 60 s, 11 windows between edges
    "#]]
    .assert_eq(&report);
}

fn to_the_breaths_end<'s>(start: &Start, mut session: Session<'s, Running>) -> Session<'s, Running> {
    let phase = (start.body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Memory(slot) if slot.law.owner == "NS" && slot.law.local == "breath phase"))
        .expect("the breath's phase")
        .id();
    loop {
        let (before, at) = (
            lead(session.record().accepted().value(phase)),
            session.record().accepted().time().nanoseconds(),
        );
        session = until(session, at + 1 - anchor_moment().nanoseconds());
        if lead(session.record().accepted().value(phase)) < before {
            return session;
        }
    }
}

fn each_gas_closes_on_the_airway_the_room_and_the_membrane_over_two_whole_breaths(
    start: &Start,
    minute: Session<'_, Running>,
) -> String {
    let body = &start.body;
    let columns = every_column(body);
    let (airway, lung) = (
        site::<TissueSite>("conducting airway"),
        site::<CapillaryBed>("pulmonary bed"),
    );
    let held = |session: &Session<'_, Running>, gas| -> f64 {
        let view = session.record().accepted();
        let in_gas = |kind| matches!(kind, RowKind::Amount { site, species, space: Space::Gas } if (site == airway || site == lung) && species == gas);
        (body.rows().iter())
            .filter(|row| in_gas(row.kind()))
            .map(|row| lead(view.value(row.id())))
            .sum()
    };
    let gases = [
        Species::Oxygen,
        Species::CarbonDioxide,
        Species::NitrogenGas,
        Species::Water,
    ];
    let edge = to_the_breaths_end(start, minute);
    let from = edge.record().accepted().time().nanoseconds();
    let before = gases.map(|gas| held(&edge, gas));
    let session = to_the_breaths_end(start, to_the_breaths_end(start, edge));
    let to = session.record().accepted().time().nanoseconds();
    let mut report = format!(
        "two breaths from {:.3} s to {:.3} s\n",
        (from - anchor_moment().nanoseconds()) as f64 / SECOND as f64,
        (to - anchor_moment().nanoseconds()) as f64 / SECOND as f64
    );
    let after = gases.map(|gas| held(&session, gas));
    let (early, late) = (extents(&session, &columns, from), extents(&session, &columns, to));
    for (at, gas) in gases.into_iter().enumerate() {
        let gas_at =
            |bed: SiteId| move |site, species, space| site == bed && species == gas && space == Space::Gas;
        let (mut inspired, mut expired, mut diffused, mut along) = (0.0, 0.0, 0.0, 0.0);
        for &column in &columns {
            let (into_airway, into_lung) = (
                count(body, column, gas_at(airway)),
                count(body, column, gas_at(lung)),
            );
            if into_airway == 0.0 && into_lung == 0.0 {
                continue;
            }
            let moved = late[column.index()] - early[column.index()];
            let placed = &body.columns()[column.index()];
            let receipt = placed.receipt().map(|receipt| receipt.boundary());
            assert_eq!(
                placed.origin().owner,
                "RS",
                "{:?} moves {gas:?} in the airway's gas",
                placed.origin()
            );
            match (receipt, into_airway, into_lung) {
                (Some(_), 1.0, 0.0) => inspired += moved,
                (Some(_), -1.0, 0.0) => expired += moved,
                (None, -1.0, 1.0) => along += moved,
                (None, 0.0, -1.0) => diffused += moved,
                (None, 0.0, 1.0) => diffused -= moved,
                other => panic!("{:?} moves {gas:?} as {other:?}", placed.origin()),
            }
        }
        let gained = after[at] - before[at];
        let gross = [inspired, expired, diffused, along]
            .map(f64::abs)
            .into_iter()
            .fold(0.0, |most, x| if x > most { x } else { most });
        assert!(gross > 0.0, "{gas:?} moved nowhere");
        assert!(
            (gained - (inspired - expired - diffused)).abs() <= 1e-9 * gross,
            "{gas:?}: in {inspired}, out {expired}, across {diffused}, along {along}, gained {gained}"
        );
        writeln!(
            report,
            "{gas:?}: in {inspired:.4}, out {expired:.4}, across {diffused:.4}, along {along:.4}, gained {gained:.4e}"
        )
        .expect("a string takes it");
    }
    report
}

fn the_first_second_of_the_body_on_ng_solver_stays_where_it_was(start: &Start) {
    let at = |key| Context::Site(site::<VesselSegment>(key));
    let (ventricle, tubule) = (
        site::<VesselSegment>("left ventricle"),
        site::<VesselSegment>("renal tubule"),
    );
    let (bed, arteries) = (
        site::<CapillaryBed>("glomerular bed"),
        site::<VesselSegment>("systemic arteries"),
    );
    let aortic = Slot {
        law: LawName {
            owner: "CV",
            local: "valves",
        },
        at: Context::Edge {
            from: ventricle,
            to: arteries,
        },
    };
    let kinds = [
        (
            "arterial pressure",
            field("CV", "blood pressure", at("systemic arteries")),
        ),
        (
            "right atrial pressure",
            field("CV", "blood pressure", at("right atrium")),
        ),
        (
            "portal vein pressure",
            field("CV", "blood pressure", at("portal vein")),
        ),
        (
            "leg vein pressure",
            field("CV", "blood pressure", at("leg veins")),
        ),
        ("heart rate", field("CV", "rate", Context::Body)),
        (
            "sympathetic traffic",
            field("NS", "sympathetic traffic", Context::Body),
        ),
        (
            "filtration",
            field(
                "RN",
                "filtration",
                Context::Edge {
                    from: bed,
                    to: tubule,
                },
            ),
        ),
        ("urine", field("Boundary", "urine", Context::Body)),
        ("wall power", field("CV", "wall power", Context::Body)),
        ("aortic flow", RowKind::Memory(aortic)),
    ];
    let mut session = start.session();
    let mut trace = String::new();
    for tenth in 1..=10 {
        session = until(session, tenth * 100 * MILLISECOND);
        let view = session.record().accepted();
        let held = (view.time().nanoseconds() - anchor_moment().nanoseconds()) as f64 / 1e6;
        write!(trace, "{held:>11.6} ms").expect("a string takes it");
        for (name, kind) in kinds {
            let row = start
                .body
                .rows()
                .iter()
                .find(|row| row.kind() == kind)
                .expect("a row");
            write!(trace, "  {name} {:.6}", lead(view.value(row.id()))).expect("a string takes it");
        }
        trace.push('\n');
    }
    let record = session.record();
    let ratio = Edge::at(start, &start.session()).resistance() / CORONARY_RESISTANCE;
    let pin = format!(
        "packet {}\nseal {}\nsteps {}\nviscosity over its reference at the start {ratio:.9}\n",
        hex(start.identity.packet().digest()),
        hex(record.seal().digest()),
        record.revision()
    );
    expect![[r#"
        packet ab05d6a60dc8885fe1fdbf2c6ffc84ab97fd932a73641c3916dd32630a4c9b26
        seal 47326010d5853434b4ab4a516bc1b0de84bec4a8a683aa2b65dfb61b2bbd924b
        steps 198
        viscosity over its reference at the start 1.001421913
    "#]]
    .assert_eq(&pin);
    expect![[r#"
         100.352663 ms  arterial pressure 134.707151  right atrial pressure 2.919160  portal vein pressure 6.264223  leg vein pressure 3.575965  heart rate 1.064016  sympathetic traffic 0.786631  filtration 92261.527435  urine 827.347360  wall power 24647.983311  aortic flow 0.000000
         201.218137 ms  arterial pressure 127.056679  right atrial pressure 3.366629  portal vein pressure 6.421100  leg vein pressure 3.751617  heart rate 1.081270  sympathetic traffic 0.085792  filtration 117507.161223  urine 827.347362  wall power 15620.097553  aortic flow 2196853.701427
         302.678436 ms  arterial pressure 118.719932  right atrial pressure 3.776161  portal vein pressure 6.203076  leg vein pressure 3.939852  heart rate 1.047361  sympathetic traffic 0.016346  filtration 130893.133111  urine 827.347358  wall power 38291.462331  aortic flow 0.000000
         402.663711 ms  arterial pressure 109.440349  right atrial pressure 3.276143  portal vein pressure 5.954791  leg vein pressure 4.281516  heart rate 1.004832  sympathetic traffic 0.012300  filtration 134378.231579  urine 827.347350  wall power 14072.465023  aortic flow 0.000000
         503.881050 ms  arterial pressure 100.954580  right atrial pressure 1.526194  portal vein pressure 5.698397  leg vein pressure 3.977161  heart rate 0.970428  sympathetic traffic 0.023135  filtration 130688.522028  urine 827.347340  wall power 12052.627174  aortic flow 0.000000
         608.059522 ms  arterial pressure 93.012283  right atrial pressure 0.917075  portal vein pressure 5.394950  leg vein pressure 3.272426  heart rate 0.947618  sympathetic traffic 0.075320  filtration 121681.002151  urine 827.347332  wall power 8655.961156  aortic flow 0.000000
         708.059522 ms  arterial pressure 86.020231  right atrial pressure 0.826121  portal vein pressure 5.147505  leg vein pressure 2.686669  heart rate 0.940736  sympathetic traffic 0.263977  filtration 110419.885626  urine 827.347329  wall power 6325.613912  aortic flow 0.000000
         808.059522 ms  arterial pressure 79.577693  right atrial pressure 0.978707  portal vein pressure 5.096302  leg vein pressure 2.422627  heart rate 0.952684  sympathetic traffic 0.644850  filtration 98243.363893  urine 827.347331  wall power 4948.886328  aortic flow 0.000000
         908.059522 ms  arterial pressure 73.654696  right atrial pressure 1.215373  portal vein pressure 5.324333  leg vein pressure 2.493497  heart rate 0.983039  sympathetic traffic 0.905739  filtration 86031.662703  urine 827.347336  wall power 3990.862393  aortic flow 0.000000
        1000.419746 ms  arterial pressure 68.620964  right atrial pressure 1.439971  portal vein pressure 5.655678  leg vein pressure 2.666479  heart rate 1.021921  sympathetic traffic 0.977843  filtration 75243.721130  urine 827.347342  wall power 3121.735206  aortic flow 0.000000
    "#]].assert_eq(&trace);
}

/// The coronary bed's inflow edge has no tone and no fall, so only viscosity and its bed's debt move its resistance
/// from the packet's.
const CORONARY_RESISTANCE: f64 = 1.4 / 0.1 / WATER_PER_VOLUME;
const CORONARY_DEBT: (f64, f64) = (0.5, 8e-3);

struct Edge {
    hematocrit: f64,
    viscosity: f64,
    drop: f64,
    flow: f64,
    debt: f64,
}
impl Edge {
    fn at(start: &Start, session: &Session<'_, Running>) -> Self {
        let (arteries, coronary, veins) = (
            site::<VesselSegment>("systemic arteries"),
            site::<CapillaryBed>("coronary bed"),
            site::<VesselSegment>("central veins"),
        );
        let view = session.record().accepted();
        let value = |kind: RowKind| {
            let row = start
                .body
                .rows()
                .iter()
                .find(|row| row.kind() == kind)
                .expect("a row");
            lead(view.value(row.id()))
        };
        let pressure = |at| value(field("CV", "blood pressure", Context::Site(at)));
        let lumen = |species| {
            value(RowKind::Amount {
                site: veins,
                species,
                space: Space::Lumen,
            })
        };
        let edge = Context::Edge {
            from: arteries,
            to: coronary,
        };
        Self {
            hematocrit: lumen(Species::Hemoglobin) / (lumen(Species::Water) / WATER_PER_VOLUME) / 5.0,
            viscosity: value(field("HC", "viscosity", Context::Body)),
            drop: pressure(arteries) - pressure(coronary),
            flow: value(field("CV", "circulation", edge)),
            debt: value(field("MT", "oxygen_debt_per_bed", Context::Site(coronary))),
        }
    }
    fn kept(&self) -> f64 {
        let ((share, half), owed) = (CORONARY_DEBT, self.debt);
        (half + (owed - share * owed)) / (owed + half)
    }
    fn resistance(&self) -> f64 {
        self.drop / self.flow / self.kept()
    }
}

/// Dividing out the drop and the share the bed's debt keeps leaves viscosity's part of the edge's flow. The body's gases
/// are read at the start of a beat before the bolus and after it, and between the two they change only by what the
/// room, the burns, the liver's reactions and the urine move, so the bolus carries none.
/// The blood is read at 600 s, since the water reaches the blood through the stomach and the small intestine.
fn a_water_bolus_dilutes_the_blood_and_leaves_its_gases_where_they_were(start: &Start) {
    let mut session = start.session();
    let before = Edge::at(start, &session);
    let water = WaterDelivery {
        boundary: "gut water",
        amount: Measure::new(400.0 * WATER_PER_VOLUME).expect("finite"),
        ends: SimTime::from_ns(anchor_moment().nanoseconds() + 2 * SECOND),
    };
    let at = SimTime::from_ns(anchor_moment().nanoseconds() + SECOND);
    let event = BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"water bolus")),
        at,
        BoundaryInput::Water(water),
    );
    let input = AuthorizedInput::from_command_receipt(Digest::of_canonical(b"a test's own command"), event);
    session.enqueue(input).expect("enqueued");
    let arterial = |session: &Session<'_, Running>| {
        [Species::Hemoglobin, Species::Oxygen]
            .map(|species| concentration(start, session, "systemic arteries", species))
    };
    let before_arterial = arterial(&session);
    let mut openings: Vec<(u64, u64, [f64; 2])> = Vec::new();
    let session = beats(start, session, 3 * SECOND, |session, opened| {
        if let Some(closed) = opened {
            let at = session.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
            let gases = [Species::Oxygen, Species::CarbonDioxide].map(|gas| body_gas(start, session, gas));
            openings.push((at, closed, gases));
        }
    });
    let starts = onsets(
        &openings
            .iter()
            .map(|(at, closed, _)| (*at, *closed))
            .collect::<Vec<_>>(),
    );
    let gases = |at: u64| {
        openings
            .iter()
            .find(|opening| opening.0 == at)
            .map(|opening| opening.2)
    };
    let (first, last) = (
        *(starts.iter().find(|at| **at < 2 * SECOND)).expect("a beat starts before the bolus ends"),
        *(starts.iter().find(|at| **at >= 2 * SECOND)).expect("a beat starts after the bolus"),
    );
    let (held, delivered) = (
        gases(first).expect("read at its start"),
        gases(last).expect("read at its start"),
    );
    let body = &start.body;
    let columns = every_column(body);
    let [from, to] = [first, last].map(|at| extents(&session, &columns, anchor_moment().nanoseconds() + at));
    let expected: Vec<(usize, ColumnId)> = (columns.iter())
        .filter(|column| {
            let placed = &body.columns()[column.index()];
            matches!(placed.origin().owner, "RS" | "MT")
                || placed.origin().local == "urine"
                || liver_reacts(body, **column)
        })
        .map(|column| (column.index(), *column))
        .collect();
    for (gas, (held, delivered)) in [Species::Oxygen, Species::CarbonDioxide]
        .iter()
        .zip(held.iter().zip(&delivered))
    {
        let moved: f64 = (expected.iter())
            .map(|(index, column)| {
                count(body, *column, |_, species, _| species == *gas) * (to[*index] - from[*index])
            })
            .sum();
        assert!(
            (delivered - held - moved).abs() <= 1e-9 * held,
            "the body's {gas:?} went from {held} to {delivered} over the bolus, where the room, the burns, the liver's reactions and the urine moved {moved}"
        );
    }
    let saved = session.checkpoint().expect("a checkpoint");
    let kept = ReplayStore::new(&start.links, &KeepsNothing);
    let session = Session::resume(&saved, &start.identity, &start.body, &start.core, &kept).expect("resumed");
    let session = until(session, 600 * SECOND);
    let after_arterial = arterial(&session);
    assert!(
        after_arterial[0] < before_arterial[0] && after_arterial[1] < before_arterial[1],
        "arterial hemoglobin and oxygen content went from {before_arterial:?} to {after_arterial:?}"
    );
    let after = Edge::at(start, &session);
    let (ratio, resisted) = (
        after.viscosity / before.viscosity,
        after.resistance() / before.resistance(),
    );
    let report = format!(
        "hematocrit {} to {}, viscosity {} to {}, resistance ratio {resisted}, drop {} to {}, flow {} to {}, debt {} to {}",
        before.hematocrit,
        after.hematocrit,
        before.viscosity,
        after.viscosity,
        before.drop,
        after.drop,
        before.flow,
        after.flow,
        before.debt,
        after.debt
    );
    assert!(after.hematocrit < before.hematocrit && ratio < 1.0, "{report}");
    assert!((resisted - ratio).abs() < 1e-9, "{report}");
    let through_viscosity = after.drop / before.drop / ratio / (after.kept() / before.kept());
    assert!(
        (after.flow / before.flow - through_viscosity).abs() < 1e-9,
        "{report}"
    );
}

const QUOTIENT: f64 = 0.75;

fn extents(session: &Session<'_, Running>, columns: &[ColumnId], at: u64) -> Vec<f64> {
    for segment in session.conservation().newest_first() {
        let segment = segment.expect("a segment");
        let interval = segment.interval();
        if interval.start().nanoseconds() < at && at <= interval.end().nanoseconds() {
            let piece = Interval::new(interval.start(), SimTime::from_ns(at)).expect("a piece");
            let mut extent = vec![0.0; columns.len()];
            for column in columns {
                let (forward, reverse) = segment.exchange(*column);
                let reached = |curve: Curve<'_>| lead(curve.on(piece).expect("inside its segment")[1]);
                extent[column.index()] = reached(forward) - reached(reverse);
            }
            return extent;
        }
    }
    panic!("no segment holds {at}")
}

fn held_at(start: &Start, session: &Session<'_, Running>, bed: SiteId, gas: Species) -> f64 {
    let view = session.record().accepted();
    (start.body.rows().iter())
        .filter(|row| matches!(row.kind(), RowKind::Amount { site, species, .. } if site == bed && species == gas))
        .map(|row| lead(view.value(row.id())))
        .sum()
}

fn bed_heat(start: &Start, session: &Session<'_, Running>) -> f64 {
    let view = session.record().accepted();
    (start.body.rows().iter())
        .filter(|row| match row.kind() {
            RowKind::Amount {
                site,
                species: Species::Energy,
                space: Space::Thermal,
            } => site.key().ends_with(" bed"),
            _ => false,
        })
        .map(|row| lead(view.value(row.id())))
        .sum()
}

fn the_whole_body_breathes_from_its_rest_and_its_beat_heat_report_counts_what_the_core_receives(
    start: &Start,
) {
    let links = MemoryStore::default();
    let mut watch = Watch::new(start);
    let mut session = start.session_in(&links);
    watch.see(&session);
    while session.record().accepted().time().nanoseconds() < anchor_moment().nanoseconds() + 11 * SECOND {
        let at = session.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
        session = until(session, at + 1);
        watch.see(&session);
        let after = session.record().accepted().time().nanoseconds() - anchor_moment().nanoseconds();
        if at < SECOND && after >= SECOND {
            assert!(
                watch.moments.iter().any(|moment| moment.phase > 0.0),
                "no breath has started by the first second"
            );
        }
    }
    each_breath_swings_the_alveolar_gases_and_venous_return(&watch);
    drop(session);
    drop(links);
    the_whole_beat_heat_report_counts_what_the_core_receives_from_the_beds(start);
}

/// Research 11's airway water, `V' (rho_sat - rho_insp)` with the expired gas at its vapour limit, at the packet's
/// values: `V'` the mixing exchange's alveolar ventilation, `M / 2` for two mixed exchanges in series, and each density
/// a share of the dry gas over water's vapour volume, `P_H2O / (P_B - P_H2O)` at the limit and `h P_r / (P_B - h P_r)`
/// from the room, `P_r` the vapour form at the room's air temperature. The lining feeds the alveolar gas that loss and
/// draws it toward the limit, `k (V σ - v_w W)`, with `V` the gas's dry volume and `W` its water.
const WATER_VOLUME: f64 = 24_000.0 / WATER_PER_VOLUME;
/// Twice the gap the first minute gives between the lining's extent and its form's integral over the accepted steps,
/// as a share of the integral, rounded up to one figure: 1.492e-4.
const LINING_SLACK: f64 = 3e-4;

fn room_water(start: &Start, room: &Weather) -> f64 {
    let value = |name| lead(parameter(start, name));
    let exponent = value("rs.vapour-a") - value("rs.vapour-b") / (room.air + value("rs.vapour-c"));
    let vapour = value("rs.vapour-reference") * exp(exponent) * room.humidity;
    vapour / (lead(parameter(start, "rs.room-pressure")) - vapour)
}

fn lining(body: &CompiledBody, columns: &[ColumnId]) -> usize {
    let lung = site::<CapillaryBed>("pulmonary bed");
    let water = |space| move |site, species, held| site == lung && species == Species::Water && held == space;
    (columns.iter())
        .position(|column| {
            count(body, *column, water(Space::Interstitium)) == -1.0
                && count(body, *column, water(Space::Gas)) == 1.0
        })
        .expect("the lining")
}

/// The draw reads the gas, so the lining's rate swings with each breath: the minute's extent is held against the
/// trapezoid integral of its form over every accepted step the watch holds from admission.
fn the_lining_moves_its_feed_and_its_draw_over_the_first_minute(
    start: &Start,
    minute: &Session<'_, Running>,
    watch: &Watch,
) -> String {
    let columns = every_column(&start.body);
    let last = watch.moments.len() - 1;
    let to = watch.moments[last].at;
    let moved = extents(minute, &columns, anchor_moment().nanoseconds() + to)[lining(&start.body, &columns)];
    let seconds = to as f64 / SECOND as f64;
    let resting = lead(parameter(start, "rs.alveolar-ventilation"));
    let gap = SATURATED_VAPOUR_SHARE - room_water(start, &RESTING);
    let speed = lead(parameter(start, "rs.lining-speed"));
    let form = |moment: &Moment| {
        let fed = resting * moment.ventilation_scale * gap;
        (fed + speed * moment.volume * (SATURATED_VAPOUR_SHARE - moment.wet)) / WATER_VOLUME
    };
    let integral = watch.mean(0, last, form) * seconds;
    let line = format!(
        "over {seconds:.3} s the lining moved {moved:.6} water, its form's integral over the accepted steps {integral:.6}, \
         apart by {:.3e} of it\n",
        (moved - integral).abs() / integral.abs()
    );
    assert!(
        (moved - integral).abs() <= LINING_SLACK * integral.abs(),
        "{line}"
    );
    line
}

/// Twice what the awake minute's whole breaths give, rounded up to one figure: the lung's interstitial water a
/// second, +2.5967e-4 under the lining's draw, and the pulmonary lymph's mean off its admitted rate, +2.8094e-4 on
/// the head that reads each lymph over its enclosure.
const LUNG_POOL_RATE: f64 = 6e-4;
const LUNG_LYMPH_SHARE: f64 = 6e-4;

/// Native-contract 100's suite test. Admission holds the breath at rest, so under tidal breathing from admission the
/// lung's interstitial water and its lymph keep their admitted rates over whole breaths: the pleural swing moves the
/// tissue's pressure and its enclosure's together. Judged against the run's own admitted state.
fn the_lungs_interstitial_water_and_lymph_keep_their_admitted_rates_over_the_awake_minutes_breaths(
    start: &Start,
    minute: &Session<'_, Running>,
    watch: &Watch,
) -> String {
    let body = &start.body;
    let columns = every_column(body);
    let (lung, veins) = (
        site::<CapillaryBed>("pulmonary bed"),
        site::<VesselSegment>("central veins"),
    );
    let pool =
        |site, species, space| site == lung && species == Species::Water && space == Space::Interstitium;
    let drain = Context::Edge {
        from: lung,
        to: veins,
    };
    let lymph = (columns.iter().copied())
        .find(|column| {
            let placed = &body.columns()[column.index()];
            placed.origin()
                == LawName {
                    owner: "FL",
                    local: "lymph",
                }
                && placed.context() == drain
                && count(body, *column, pool) == -1.0
        })
        .expect("the pulmonary lymph's water");
    let admitted = value(start, &start.session(), field("FL", "lymph", drain));
    let edges = watch.edges();
    let (first, last) = (edges[0], edges[edges.len() - 1]);
    let [from, to] = [first, last].map(|edge| watch.moments[edge].at);
    let [before, after] = [from, to].map(|at| extents(minute, &columns, anchor_moment().nanoseconds() + at));
    let seconds = (to - from) as f64 / SECOND as f64;
    let rate = (columns.iter())
        .map(|column| count(body, *column, pool) * (after[column.index()] - before[column.index()]))
        .sum::<f64>()
        / WATER_PER_VOLUME
        / seconds;
    let share = (after[lymph.index()] - before[lymph.index()]) / seconds / admitted - 1.0;
    let span = format!(
        "over the {} whole breaths from {:.3} s to {:.3} s",
        edges.len() - 1,
        from as f64 / SECOND as f64,
        to as f64 / SECOND as f64
    );
    let measured = format!(
        "{span} the lung's interstitial water changes {rate:+.6e} a second, against {LUNG_POOL_RATE}, and the \
         pulmonary lymph runs {share:+.6e} off its admitted {admitted:.8e}, against {LUNG_LYMPH_SHARE}"
    );
    assert!(rate.abs() <= LUNG_POOL_RATE, "{measured}");
    assert!(share.abs() <= LUNG_LYMPH_SHARE, "{measured}");
    format!(
        "{span}: the lung's interstitial water {rate:+.4e} a second, the pulmonary lymph {share:+.4e} off its \
         admitted {admitted:.6e}\n"
    )
}

fn lung_water_rate(
    start: &Start,
    run: &Session<'_, Running>,
    watch: &Watch,
    edges: [usize; 2],
) -> (f64, [f64; 2]) {
    let body = &start.body;
    let columns = every_column(body);
    let lung = site::<CapillaryBed>("pulmonary bed");
    let pool =
        |site, species, space| site == lung && species == Species::Water && space == Space::Interstitium;
    let [from, to] = edges.map(|edge| watch.moments[edge].at);
    let [before, after] = [from, to].map(|at| extents(run, &columns, anchor_moment().nanoseconds() + at));
    let moved = (columns.iter())
        .map(|column| count(body, *column, pool) * (after[column.index()] - before[column.index()]))
        .sum::<f64>();
    let seconds = [from, to].map(|at| at as f64 / SECOND as f64);
    (moved / WATER_PER_VOLUME / (seconds[1] - seconds[0]), seconds)
}

/// Sized on the reference run, asleep from `ASLEEP` to `WAKES`, whose late share reads 0.30. Windows of 11 whole
/// breaths scatter by a standard deviation of 1.4e-5 to 2.9e-5 a second, so half sits 4.5 to 9.0 of them under a
/// steady drift and 1.8 to 3.6 over the run, whose 12 latest windows read 0.26 to 0.47 whichever breath each starts
/// at.
const LUNG_POOL_LATE_SHARE: f64 = 0.5;

/// What makes the minute's bound on the lung's interstitial water honest.
fn the_lungs_interstitial_water_settles_after_admission_over_the_reference_run(
    start: &Start,
    (minute, watch): (&Session<'_, Running>, &Watch),
    (reference, followed): (&Session<'_, Running>, &Watch),
) -> String {
    let (early, late) = (watch.edges(), followed.edges());
    let breaths = early.len() - 1;
    let (first, [from, to]) = lung_water_rate(start, minute, watch, [early[0], early[breaths]]);
    let woke = late
        .iter()
        .position(|&edge| followed.moments[edge].at >= WAKES * SECOND)
        .expect("waking breath");
    let (woke_rate, [w_from, w_to]) =
        lung_water_rate(start, reference, followed, [late[woke], late[woke + breaths]]);
    let window = [late[late.len() - 1 - breaths], late[late.len() - 1]];
    let (last, [after, ends]) = lung_water_rate(start, reference, followed, window);
    let share = last.abs() / woke_rate.abs();
    let line = format!(
        "the lung's interstitial water over {breaths} whole breaths: {first:+.4e} a second from {from:.3} s to {to:.3} s, \
         {woke_rate:+.4e} after waking from {w_from:.3} s to {w_to:.3} s, \
         {last:+.4e} on the reference run from {after:.3} s to {ends:.3} s, {share:.4} of the waking peak against \
         {LUNG_POOL_LATE_SHARE}\n"
    );
    let settles = |minute: f64, late: f64| late.abs() / minute.abs() <= LUNG_POOL_LATE_SHARE;
    assert!(
        first.abs() <= 1e-4 && last.abs() <= 3e-4,
        "{line}the lung's interstitial water exceeds its settled bound (first <= 1e-4, last <= 3e-4 mL/s)"
    );
    assert!(
        settles(woke_rate, last),
        "{line}the lung's interstitial water does not settle after admission"
    );
    assert!(
        !settles(woke_rate, woke_rate),
        "{line}a pool that keeps the waking peak rate passes as settled"
    );
    line
}

fn the_whole_beat_heat_report_counts_what_the_core_receives_from_the_beds(start: &Start) {
    let mut openings = Vec::new();
    let links = MemoryStore::default();
    let session = beats(start, start.session_in(&links), 3 * SECOND, |session, opened| {
        if let Some(closed) = opened {
            openings.push((session.record().accepted().time().nanoseconds(), closed));
        }
    });
    let onsets = onsets(&openings);
    assert!(onsets.len() >= 2, "no complete beat in {openings:?}");
    let body = &start.body;
    let columns = every_column(body);
    let from = extents(&session, &columns, onsets[0]);
    let to = extents(&session, &columns, onsets[1]);
    let core = site::<TissueSite>("body");
    let mut received = 0.0;
    for &column in &columns {
        let from_beds = count(body, column, |site, species, space| {
            site.key().ends_with(" bed") && species == Species::Energy && space == Space::Thermal
        });
        if from_beds < 0.0 {
            let into_core = count(body, column, |site, species, space| {
                site == core && species == Species::Energy && space == Space::Thermal
            });
            received += into_core * (to[column.index()] - from[column.index()]);
        }
    }
    assert!(received > 0.0);
    let reported = burned(body, &columns, &from, &to).to_core;
    assert!(
        (reported - received).abs() <= 1e-9 * received,
        "the whole-beat check reports {reported} of bed heat at the core, which received {received}"
    );
}

fn only_the_core_store_takes_the_beds_heat_but_its_burns_and_the_work_it_pays(
    body: &CompiledBody,
    columns: &[ColumnId],
) {
    let core = site::<TissueSite>("body");
    let posts =
        |column: ColumnId| burns(body, column) || liver_reacts(body, column) || pays_work(body, column);
    for column in columns.iter().filter(|column| !posts(**column)) {
        let thermal = |at: &dyn Fn(SiteId) -> bool| {
            count(body, *column, |site, species, space| {
                species == Species::Energy && space == Space::Thermal && at(site)
            })
        };
        let from_beds = thermal(&|site| site.key().ends_with(" bed"));
        if from_beds != 0.0 {
            let terms = body.columns()[column.index()].terms().len();
            assert_eq!(
                (terms, thermal(&|site| site == core)),
                (2, -from_beds),
                "{:?} takes a bed's heat elsewhere",
                body.columns()[column.index()].origin()
            );
        }
    }
}

fn outside_the_gas(start: &Start, session: &Session<'_, Running>, gas: Species) -> f64 {
    let view = session.record().accepted();
    (start.body.rows().iter())
        .filter(|row| matches!(row.kind(), RowKind::Amount { species, space, .. } if species == gas && space != Space::Gas))
        .map(|row| lead(view.value(row.id())))
        .sum()
}

/// Over whole beats the flow is the water the left ventricle loses while its valve stands open, because the
/// trapezoid of the valve's flow at the ends of steps reads it 0.6% high. The lung's lymph takes water and no gas from
/// the pulmonary bed to the central veins, so the pulmonary artery carries that water too, and the lung's own bed
/// takes its oxygen from its plasma before the pulmonary vein, so the arteries carry the other beds' burn. The flow
/// times each gas's content difference then meets what the ledger says the beds' burns and the liver's reactions used
/// and made, to LEDGER, the body's settling over nine beats, and to what the blood and tissues gained over them: nine
/// beats are not whole breaths, and the breath swings the gas the blood holds. The lung's exchange meets the burns, the
/// liver's reactions and that gain.
fn the_flow_times_the_oxygen_content_difference_meets_the_oxygen_the_beds_burned_over_whole_beats(
    start: &Start,
) {
    let (muscle, lung_bed, payer) = (
        site::<CapillaryBed>("muscle bed"),
        site::<CapillaryBed>("pulmonary bed"),
        site::<CapillaryBed>("coronary bed"),
    );
    let paying_heat = RowKind::Amount {
        site: payer,
        species: Species::Energy,
        space: Space::Thermal,
    };
    let inflow = field(
        "CV",
        "circulation",
        Context::Edge {
            from: site::<VesselSegment>("systemic arteries"),
            to: muscle,
        },
    );
    let lymph = field(
        "FL",
        "lymph",
        Context::Edge {
            from: site::<CapillaryBed>("pulmonary bed"),
            to: site::<VesselSegment>("central veins"),
        },
    );
    let ventricle = RowKind::Amount {
        site: site::<VesselSegment>("left ventricle"),
        species: Species::Water,
        space: Space::Lumen,
    };
    struct Sample {
        at: u64,
        contents: [f64; 5],
        ejecting: bool,
        ventricle: f64,
        inflow: f64,
        stored: f64,
        heat: f64,
        paying: f64,
        stores: [f64; 2],
    }
    let mut samples: Vec<Sample> = Vec::new();
    let mut openings: Vec<(u64, u64)> = Vec::new();
    let session = until(start.session(), 50 * SECOND);
    let session = beats(start, session, 60 * SECOND, |session, opened| {
        let at = session.record().accepted().time().nanoseconds();
        if let Some(closed) = opened {
            openings.push((at, closed));
        }
        let read = |key, gas| concentration(start, session, key, gas);
        samples.push(Sample {
            at,
            contents: [
                read("systemic arteries", Species::Oxygen),
                read("pulmonary artery", Species::Oxygen),
                read("systemic arteries", Species::CarbonDioxide),
                read("pulmonary artery", Species::CarbonDioxide),
                value(start, session, lymph),
            ],
            ejecting: aortic_flow(start, session) > 0.0,
            ventricle: value(start, session, ventricle),
            inflow: value(start, session, inflow),
            stored: held_at(start, session, muscle, Species::Oxygen),
            heat: bed_heat(start, session),
            paying: value(start, session, paying_heat),
            stores: [Species::Oxygen, Species::CarbonDioxide].map(|gas| outside_the_gas(start, session, gas)),
        });
    });
    let onsets = onsets(&openings);
    let (first, last) = (onsets[0], onsets[onsets.len() - 1]);
    let held = (last - first) as f64 / 1e9;
    let (mut means, mut ejected) = ([0.0; 5], 0.0);
    for pair in samples.windows(2) {
        let (then, now) = (&pair[0], &pair[1]);
        if then.at >= first && now.at <= last {
            let length = (now.at - then.at) as f64 / 1e9;
            for (mean, (then, now)) in means.iter_mut().zip(then.contents.iter().zip(&now.contents)) {
                *mean += 0.5 * length * (then + now) / held;
            }
            if then.ejecting || now.ejecting {
                ejected += then.ventricle - now.ventricle;
            }
        }
    }
    let [
        arterial_oxygen,
        venous_oxygen,
        arterial_carbon_dioxide,
        venous_carbon_dioxide,
        lymph,
    ] = means;
    let (flow, returned) = (
        ejected / held / WATER_PER_VOLUME,
        (ejected / held + lymph) / WATER_PER_VOLUME,
    );
    let body = &start.body;
    let columns = every_column(body);
    let sample = |at: u64| samples.iter().find(|sample| sample.at == at).expect("a sample");
    let (beginning, end) = (
        extents(&session, &columns, first),
        extents(&session, &columns, last),
    );
    let beats = burned(body, &columns, &beginning, &end);
    let (oxygen, carbon_dioxide) = (
        (beats.oxygen + beats.liver_oxygen) / held,
        (beats.carbon_dioxide + beats.liver_carbon_dioxide) / held,
    );
    let systemic = (
        oxygen - beats.lung_bed_oxygen / held,
        carbon_dioxide - beats.lung_bed_carbon_dioxide / held,
    );
    let fick = [
        (
            "oxygen",
            flow * arterial_oxygen - returned * venous_oxygen,
            systemic.0,
        ),
        (
            "carbon dioxide",
            returned * venous_carbon_dioxide - flow * arterial_carbon_dioxide,
            systemic.1,
        ),
    ];
    let quotient = beats.carbon_dioxide / beats.oxygen;
    let stored = sample(last).heat - sample(first).heat;
    let at_onset = sample(first).inflow;
    let moved = (samples.iter())
        .filter(|sample| first < sample.at && sample.at <= onsets[1])
        .max_by(|a, b| {
            (a.inflow - at_onset)
                .abs()
                .total_cmp(&(b.inflow - at_onset).abs())
        })
        .expect("a step inside the first beat");
    let (mut used, mut net) = (0.0, 0.0);
    let after = extents(&session, &columns, moved.at);
    for column in &columns {
        let crossed = after[column.index()] - beginning[column.index()];
        let oxygen = count(body, *column, |site, species, _| {
            site == muscle && species == Species::Oxygen
        });
        if burns(body, *column) {
            used -= oxygen * crossed;
        } else {
            net += oxygen * crossed;
        }
    }
    let change = moved.stored - sample(first).stored;
    let gained = [0, 1].map(|gas| (sample(last).stores[gas] - sample(first).stores[gas]) / held);
    for ((gas, taken, rate), gained) in fick.into_iter().zip(gained) {
        assert!(
            (taken - rate).abs() <= LEDGER * rate + gained.abs(),
            "over {} beats flow {flow} and lymph {lymph} move {taken} of {gas} a second against {rate}, and the blood \
             and tissues gained {gained} a second",
            onsets.len() - 1
        );
    }
    assert!(
        (quotient - QUOTIENT).abs() <= 1e-12,
        "the burns made {quotient} carbon dioxide an oxygen"
    );
    let urine: f64 = (columns.iter())
        .filter(|column| body.columns()[column.index()].origin().local == "urine")
        .map(|column| {
            let leaving = count(body, *column, |_, species, _| species == Species::CarbonDioxide);
            leaving * (end[column.index()] - beginning[column.index()]) / held
        })
        .sum();
    for (gas, rate) in [
        (Species::Oxygen, oxygen + gained[0]),
        (Species::CarbonDioxide, carbon_dioxide - gained[1] + urine),
    ] {
        let lung: f64 = (columns.iter())
            .filter(|column| body.columns()[column.index()].origin().owner == Respiratory::CARD)
            .map(|column| {
                let at_lung = count(body, *column, |site, species, space| {
                    site == lung_bed && species == gas && space == Space::Plasma
                });
                ((end[column.index()] - beginning[column.index()]) * at_lung).abs() / held
            })
            .sum();
        assert!(
            (lung - rate).abs() <= LEDGER * rate,
            "the ledger's {gas:?} exchange at the lung over the beats is {lung} a second against {rate}"
        );
    }
    assert!(
        (moved.inflow - at_onset).abs() > 0.01 * at_onset.abs(),
        "the muscle bed's inflow held at {} over its window",
        moved.inflow
    );
    assert!(
        (net - (used + change)).abs() <= 1e-9 * (net.abs() + used.abs()),
        "the muscle bed took {net} of oxygen against {used} used and {change} stored"
    );
    only_the_core_store_takes_the_beds_heat_but_its_burns_and_the_work_it_pays(body, &columns);
    let posted = beats.energy + beats.liver_energy;
    assert!(
        (beats.to_core - (posted - beats.work - stored)).abs() <= 1e-9 * beats.energy,
        "the core store took {} of heat against {posted} of fuel energy less {} of work and {stored} the beds kept",
        beats.to_core,
        beats.work
    );
    the_coronary_beds_fuel_pays_the_stroke_work_over_whole_beats(body, &columns, [&beginning, &end], held);
    let kept = sample(last).paying - sample(first).paying;
    let (mut heat, rest) = (0.0, lead(body_start_guess(paying_heat).expect("a finite guess")));
    for pair in samples
        .windows(2)
        .filter(|pair| pair[0].at >= first && pair[1].at <= last)
    {
        heat += 0.5 * (pair[0].paying + pair[1].paying) * (pair[1].at - pair[0].at) as f64 / 1e9 / held;
    }
    assert!(
        (heat - rest).abs() <= AT_REST * rest,
        "the coronary bed holds {heat} of heat over whole beats against its rest of {rest}"
    );
    let paid = paid_by(body, &columns, payer, [&beginning, &end]);
    assert!(
        (paid.to_core - (paid.energy - paid.work - kept)).abs() <= 1e-6 * paid.energy,
        "the coronary bed's heat took {paid:?} and kept {kept}"
    );
}

#[derive(Debug)]
struct Paid {
    oxygen: f64,
    energy: f64,
    work: f64,
    to_core: f64,
}

fn paid_by(body: &CompiledBody, columns: &[ColumnId], bed: SiteId, [from, to]: [&[f64]; 2]) -> Paid {
    let mut paid = Paid {
        oxygen: 0.0,
        energy: 0.0,
        work: 0.0,
        to_core: 0.0,
    };
    let heat = |site, species, space| site == bed && species == Species::Energy && space == Space::Thermal;
    for column in columns {
        let moved = to[column.index()] - from[column.index()];
        if burns(body, *column) && at_bed(body, *column, bed) {
            paid.oxygen -= count(body, *column, |_, species, _| species == Species::Oxygen) * moved;
            paid.energy += count(body, *column, |_, species, _| species == Species::Energy) * moved;
        } else if pays_work(body, *column) {
            paid.work -= count(body, *column, heat) * moved;
        } else if !burns(body, *column) {
            paid.to_core -= count(body, *column, heat) * moved;
        }
    }
    paid
}

fn the_coronary_beds_fuel_pays_the_stroke_work_over_whole_beats(
    body: &CompiledBody,
    columns: &[ColumnId],
    window: [&[f64]; 2],
    held: f64,
) {
    let payer = site::<CapillaryBed>("coronary bed");
    let burned = paid_by(body, columns, payer, window).oxygen / held;
    assert!(
        (burned - PAYER_DEMAND).abs() <= PAYER_MEAN * PAYER_DEMAND,
        "the coronary bed burns {burned} oxygen a second over whole beats against {PAYER_DEMAND}"
    );
    for column in columns {
        let column = &body.columns()[column.index()];
        assert!(
            column
                .receipt()
                .is_none_or(|receipt| receipt.boundary() != "chemical energy"),
            "{:?} ends at chemical energy",
            column.origin()
        );
    }
    for (local, bed) in [("stroke work", "coronary bed"), ("wall work", "muscle bed")] {
        let from = site::<CapillaryBed>(bed);
        for column in columns
            .iter()
            .filter(|column| body.columns()[column.index()].origin().local == local)
        {
            let taken = count(body, *column, |site, species, space| {
                site == from && species == Species::Energy && space == Space::Thermal
            });
            assert_eq!(taken, -1.0, "a {local} column takes no heat from the {bed}");
        }
    }
}
const LEDGER: f64 = 1e-4;

const DEMANDS: [(&str, f64); 11] = [
    ("pulmonary bed", 1.0),
    ("gut bed", 20.0),
    ("muscle bed", 25.0),
    ("glomerular bed", 3.0),
    ("peritubular bed", 10.0),
    ("brain bed", 8.0),
    ("coronary bed", 8.0),
    ("liver bed", 15.0),
    ("fat bed", 2.0),
    ("skin bed", 2.0),
    ("bone bed", 2.0),
];
const AT_DEMAND: f64 = 2e-4;
/// The coronary bed's burn ripples with the heart's work within a beat, so it meets its stated demand only over whole
/// beats, to this share.
const PAYER_MEAN: f64 = 1e-3;
const PAYER_DEMAND: f64 = 8.0;
const AT_REST: f64 = 2e-4;
const AT_REST_LACTATE: f64 = 1e-9;

const SPECIATION_FORMS: f64 = 1e-9;
const SOLUBILITY: f64 = 0.001;
const HEME: f64 = 4.0;
const P50: f64 = 25.0;
const HILL: [f64; 3] = [2.5, 1.0, 10.0];
const STANDARD_ACIDITY: f64 = 7.5;
const BY_ACIDITY: [f64; 3] = [-1.0, 0.5, -0.25];
const STANDARD_CARBON_DIOXIDE: [f64; 2] = [30.0, 10.0];
const BY_CARBON_DIOXIDE: [f64; 2] = [0.1, 0.01];
const CARBON_DIOXIDE_SOLUBILITY: f64 = 0.02;
const PK: f64 = 6.0;
const STRONG_ION_OFFSET: f64 = 50.0;
const WEAK_ACIDS: [[f64; 3]; 2] = [[1.0, 10.0, 60.0], [1.0, 1.0, 6.0]];
const HEMOGLOBIN_CHARGE: [f64; 2] = [5.0, 30.0];
const CARBAMINO: [f64; 3] = [4.0, 10.0, 10.0];
const CHARGES: [(Species, f64); 9] = [
    (Species::Sodium, 1.0),
    (Species::Potassium, 1.0),
    (Species::Magnesium, 2.0),
    (Species::Calcium, 2.0),
    (Species::Chloride, -1.0),
    (Species::Lactate, -1.0),
    (Species::Ketones, -1.0),
    (Species::DietBase, -1.0),
    (Species::FixedAcid, -1.0),
];

fn ln(x: f64) -> f64 {
    let mut y = 0.0;
    for _ in 0..200 {
        y -= 1.0 - x / exp(y);
    }
    y
}

/// Each bed's four speciation rows at the admitted state against blood chemistry's forms at the packet's synthetic
/// values, read from the bed's plasma amounts and the other rows: bicarbonate from the charge balance, acidity from
/// `10^(pH - pK) = HCO3 / (C_T - HCO3 - carbamino)`, and the oxygen partial pressure and saturation from the curve.
fn each_beds_speciation_meets_its_forms_at_the_admitted_state(start: &Start) {
    let admitted = start.session();
    for (key, _) in DEMANDS {
        let bed = site::<CapillaryBed>(key);
        let row = |local| value(start, &admitted, field("BC", local, Context::Site(bed)));
        let held = |species| {
            let kind = RowKind::Amount {
                site: bed,
                species,
                space: Space::Plasma,
            };
            value(start, &admitted, kind)
        };
        let water = held(Species::Water) / WATER_PER_VOLUME;
        let per = |species| held(species) / water;
        let (pressure, saturation) = (row("oxygen partial pressure"), row("oxygen saturation"));
        let (bicarbonate, acidity) = (row("bicarbonate"), row("acidity"));
        let carrier = per(Species::Hemoglobin);
        let strong: f64 = CHARGES
            .iter()
            .map(|(species, charge)| charge * per(*species))
            .sum();
        let weak: f64 = (WEAK_ACIDS.iter())
            .map(|[held, slope, offset]| held * (slope * acidity - offset))
            .sum::<f64>()
            + carrier * (HEMOGLOBIN_CHARGE[0] * acidity - HEMOGLOBIN_CHARGE[1]);
        let dissolved = bicarbonate / exp((acidity - PK) * core::f64::consts::LN_10);
        let reach = CARBAMINO[1] + CARBAMINO[2] * saturation;
        let carbamino = CARBAMINO[0] * carrier * dissolved / (dissolved + reach);
        let left = per(Species::CarbonDioxide) - bicarbonate - carbamino;
        let d = acidity - STANDARD_ACIDITY;
        let u =
            (dissolved / CARBON_DIOXIDE_SOLUBILITY - STANDARD_CARBON_DIOXIDE[0]) / STANDARD_CARBON_DIOXIDE[1];
        let shifted = P50 * (1.0 + BY_ACIDITY[0] * d + BY_ACIDITY[1] * d * d + BY_ACIDITY[2] * d * d * d);
        let half = shifted * (1.0 + BY_CARBON_DIOXIDE[0] * u + BY_CARBON_DIOXIDE[1] * u * u);
        let hill = HILL[0] - HILL[1] * exp(-pressure / HILL[2]);
        let bound = (per(Species::Oxygen) - SOLUBILITY * pressure) / (HEME * carrier);
        let forms = [
            ("bicarbonate", bicarbonate, strong + STRONG_ION_OFFSET - weak),
            (
                "acidity",
                exp((acidity - PK) * core::f64::consts::LN_10),
                bicarbonate / left,
            ),
            (
                "oxygen partial pressure",
                pressure,
                half * exp(ln(bound / (1.0 - bound)) / hill),
            ),
            (
                "oxygen saturation",
                saturation,
                1.0 / (1.0 + exp(-hill * ln(pressure / half))),
            ),
        ];
        for (local, held, form) in forms {
            assert!(
                (held - form).abs() <= SPECIATION_FORMS * form.abs(),
                "the {key} admits its {local} at {held} against its form's {form}"
            );
        }
    }
}

fn each_bed_burns_its_demand_and_rests_where_the_packet_puts_it(start: &Start) {
    let body = &start.body;
    let columns = every_column(body);
    let stepped = until(start.session(), 1);
    let view = stepped.conservation();
    let head = view.head().expect("a step");
    let interval = head.interval();
    let seconds = interval.length_ns() as f64 / 1e9;
    let gained = |curve: Curve<'_>| {
        let ends = curve.on(interval).expect("the head's interval");
        lead(ends[1]) - lead(ends[0])
    };
    let admitted = start.session();
    let muscle = site::<CapillaryBed>("muscle bed");
    let drive = named(start, "NS", "shiver_drive");
    let drive = lead(admitted.record().accepted().value(drive));
    let shivering = lead(site_parameter(start, "mt.shiver-demand", muscle)) * drive;
    for (key, demand) in DEMANDS {
        let bed = site::<CapillaryBed>(key);
        let pump_row = body
            .rows()
            .iter()
            .find(|row| row.kind() == field("FL", "paid pump work", Context::Site(bed)))
            .expect("paid pump work")
            .id();
        let pump = lead(admitted.record().accepted().value(pump_row))
            * lead(parameter(start, "mt.oxygen-per-energy"));
        let burning = demand + pump + if bed == muscle { shivering } else { 0.0 };
        let used: f64 = (columns.iter())
            .filter(|column| burns(body, **column) && at_bed(body, **column, bed))
            .map(|column| {
                let (forward, reverse) = head.exchange(*column);
                let oxygen = count(body, *column, |_, species, _| species == Species::Oxygen);
                -oxygen * (gained(forward) - gained(reverse)) / seconds
            })
            .sum();
        assert!(
            key == "coronary bed" || (used - burning).abs() <= AT_DEMAND * burning,
            "the {key} burns {used} oxygen a second against its demand of {burning}"
        );
        let reacting: f64 = (columns.iter())
            .filter(|column| liver_reacts(body, **column) && at_bed(body, **column, bed))
            .map(|column| {
                let (forward, reverse) = head.exchange(*column);
                let heat = count(body, *column, |_, species, _| species == Species::Energy);
                heat * (gained(forward) - gained(reverse)) / seconds
            })
            .sum();
        for (species, space) in [
            (Species::Glucose, Space::Cells),
            (Species::FattyAcids, Space::Cells),
            (Species::Energy, Space::Thermal),
        ] {
            let kind = RowKind::Amount {
                site: bed,
                species,
                space,
            };
            let held = value(start, &admitted, kind);
            let rest = rest_at_demand(
                start,
                species,
                if species == Species::Energy {
                    burning - pump
                } else {
                    burning
                },
            );
            // The packet's rest takes a bed's burns alone. The liver's reactions post their heat in the liver bed
            // beside them, and it leaves by the same way to the core store, `J = E k_h`.
            let rest = if species == Species::Energy {
                rest + reacting / lead(parameter(start, "mt.bed-heat-speed"))
            } else {
                rest
            };
            let ripples = key == "coronary bed" && species == Species::Energy;
            assert!(
                ripples || (held - rest).abs() <= AT_REST * rest.abs(),
                "the {key} admits {held} of {species:?} in {space:?} against its rest of {rest}"
            );
        }
        let lactate = RowKind::Amount {
            site: bed,
            species: Species::Lactate,
            space: Space::Cells,
        };
        let debt = field("MT", "oxygen_debt_per_bed", Context::Site(bed));
        let silent = matches!(key, "peritubular bed" | "pulmonary bed");
        let (share, half) = (if silent { 0.0 } else { 0.5 }, demand * 1e-3);
        for (when, session) in [("admitted", &admitted), ("a step on", &stepped)] {
            let (held, owed) = (value(start, session, lactate), value(start, session, debt));
            assert!(
                held.abs() <= AT_REST_LACTATE && owed.abs() <= 3.0 * AT_REST_LACTATE,
                "the {key} {when} holds {held} lactate in its cells and owes {owed} oxygen"
            );
            let whole = owed + half;
            let kept = (half + (owed - share * owed)) / whole;
            assert!(
                (kept - 1.0).abs() <= 4.0 * f64::EPSILON,
                "the {key}'s inflow {when} keeps {kept} of its resistance at a debt of {owed}"
            );
        }
    }
}

/// A bed's rest at its oxygen demand `D` from the laws' forms, where the packet's rest takes the bed's design demand:
/// the held feeds `k (N_set - N)` meet the burns' glucose `g D / 6` and fatty acids `(1 - g) D / 23`, and the bed
/// heat's way to the core store, `J = E k_h`, meets their energy.
fn rest_at_demand(start: &Start, species: Species, demand: f64) -> f64 {
    let value = |name| lead(parameter(start, name));
    let share = value("mt.glucose-share");
    let (glucose, fat) = (share * demand / 6.0, (1.0 - share) * demand / 23.0);
    match species {
        Species::Glucose => value("mt.cell-glucose-set") - glucose / value("mt.feed-speed"),
        Species::FattyAcids => value("mt.cell-fatty-acid-set") - fat / value("mt.feed-speed"),
        _ => demand / value("mt.oxygen-per-energy") / value("mt.bed-heat-speed"),
    }
}

/// The muscle bed's oxygen rate at the accepted state, as `burn.rs` writes it.
fn muscle_oxygen_rate(start: &Start, session: &Session<'_, Running>, shivering: bool) -> f64 {
    let muscle = site::<CapillaryBed>("muscle bed");
    let at = |name| lead(site_parameter(start, name, muscle));
    let packet = |name| lead(parameter(start, name));
    let view = session.record().accepted();
    let row = |owner, local| lead(view.value(named(start, owner, local)));
    let cells = |species| {
        let kind = RowKind::Amount {
            site: muscle,
            species,
            space: Space::Cells,
        };
        value(start, session, kind)
    };
    let pressure = cells(Species::Oxygen)
        / (cells(Species::Water) * PARTIAL_VOLUME * packet("mt.tissue-oxygen-solubility"));
    let pump = start
        .body
        .rows()
        .iter()
        .find(|row| row.kind() == field("FL", "paid pump work", Context::Site(muscle)))
        .expect("paid pump work")
        .id();
    let breathing = at("mt.oxygen-demand")
        + packet("mt.oxygen-per-energy") * (row("RS", "work_of_breathing") + lead(view.value(pump)));
    let demand = if shivering {
        breathing + at("mt.shiver-demand") * row("NS", "shiver_drive")
    } else {
        breathing
    };
    let width = packet("mt.oxygen-rate-width-share") * demand;
    smooth_max(demand, 0.0, width) - smooth_max(demand - at("mt.oxygen-reach") * pressure, 0.0, width)
}

/// Ticket 12's first box for shivering: over a millisecond from 1 s, the oxygen the muscle bed's glucose and fatty
/// acid burns take is held between its oxygen rate's form at the window's two ends, an event at each end landing a
/// head there.
#[test]
fn the_muscle_beds_burns_take_the_oxygen_rate_of_a_demand_that_carries_the_shiver_drive() {
    let start = Start::admitted();
    let body = &start.body;
    let links = MemoryStore::default();
    let mut session = start.session_in(&links);
    let ends = [SECOND, SECOND + HEAT_WINDOW];
    for at in ends {
        let named = Digest::of_canonical(&at.to_be_bytes());
        let input = AuthorizedInput::from_command_receipt(named, weather(at, &RESTING));
        session.enqueue(input).expect("enqueued");
    }
    let mut forms = Vec::new();
    for at in ends {
        session = until(session, at);
        let landed = session.record().accepted().time().nanoseconds();
        assert_eq!(
            landed,
            anchor_moment().nanoseconds() + at,
            "the sample lands where its form is claimed"
        );
        forms.push([true, false].map(|shivering| muscle_oxygen_rate(&start, &session, shivering)));
    }
    let columns = every_column(body);
    let from = anchor_moment().nanoseconds() + SECOND;
    let (early, late) = (
        exchanged(&session, &columns, from),
        exchanged(&session, &columns, from + HEAT_WINDOW),
    );
    let muscle = site::<CapillaryBed>("muscle bed");
    let oxygen: f64 = (columns.iter())
        .filter(|column| {
            let origin = body.columns()[column.index()].origin();
            origin.owner == "MT"
                && ["glucose burn", "fatty acid burn"].contains(&origin.local)
                && at_bed(body, **column, muscle)
        })
        .map(|column| {
            let taken = -count(body, *column, |_, species, _| species == Species::Oxygen);
            taken * lead(late[column.index()].minus(early[column.index()]))
        })
        .sum::<f64>()
        / (HEAT_WINDOW as f64 / SECOND as f64);
    let bracket = |at: usize| {
        let (first, last) = (forms[0][at], forms[1][at]);
        let slack = 1e-5 * (first.abs() + last.abs());
        let (low, high) = if first < last {
            (first, last)
        } else {
            (last, first)
        };
        (low - slack, high + slack)
    };
    let ((low, high), (bare_low, bare_high)) = (bracket(0), bracket(1));
    assert!(
        low <= oxygen && oxygen <= high,
        "the muscle bed's burns take {oxygen:e} oxygen a second from 1 s, its form {:e} to {:e}",
        forms[0][0],
        forms[1][0]
    );
    assert!(
        high < bare_low || bare_high < low,
        "the bracket {low:e} to {high:e} does not part from the form without the shiver drive's term, \
         {bare_low:e} to {bare_high:e}"
    );
    expect![[r#"
        the muscle bed's burns from 1.000 s: 2.512593737e1 oxygen a second, its form 2.512592445e1 to 2.512594495e1, without shivering 2.501795925e1 to 2.501797972e1
    "#]].assert_eq(&format!(
        "the muscle bed's burns from 1.000 s: {oxygen:.9e} oxygen a second, its form {:.9e} to {:.9e}, without \
         shivering {:.9e} to {:.9e}\n",
        forms[0][0], forms[1][0], forms[0][1], forms[1][1]
    ));
}

struct Ticks(Cell<u64>);
impl WallClock for Ticks {
    fn elapsed_ns(&self) -> Option<u64> {
        self.0.set(self.0.get() + 90 * MILLISECOND);
        Some(self.0.get())
    }
    fn source(&self) -> ClockSource {
        ClockSource::Scripted
    }
}

/// Its own solve, so the run test's mutant rows never pay for the gates.
#[test]
fn the_whole_body_passes_every_replay_gate() {
    let case = BodyCase::new().expect("solved");
    let step = 10 * MILLISECOND;
    let (first, second) = (
        move || ng_solver::Core::new(step),
        move || ng_solver::Core::new(step / 2),
    );
    let finest = case.body().longest_step_ns() / 16;
    let scale = |value| Measure::<Dimensionless>::new(value).expect("finite");
    let reference = move || {
        ReferenceIntegrator::new(finest)
            .with_scales(ErrorScales::uniform(scale(1e9), scale(1.0)).expect("positive"))
            .with_floor(NonZeroU64::new(100_000).expect("a floor"))
    };
    let clock = Ticks(Cell::new(0));
    let plan = ReplayPlan {
        clock: &clock,
        simulated_per_wall: 1,
        chunks: vec![70 * MILLISECOND, 130 * MILLISECOND + 1],
        resume_every: 1000,
        chance: Some(ChancePlan {
            second_policy: &second,
            reference: &reference,
            event_tolerance_ns: 100_000,
        }),
    };
    let evidence = replay_gates(&case, &first, &plan).expect("every gate");
    let store = MemoryStore::default();
    let core = first();
    let withheld = case.admit_withheld(&core, &store).expect("admitted");
    assert_eq!(withheld.record().identity().digest(), evidence.run());
    assert_eq!(hex(withheld.record().identity().packet().digest()), PACKET);
    assert_eq!(hex(withheld.record().seal().digest()), ADMITTED_SEAL);
    let fence = anchor_moment().nanoseconds() + SECOND;
    let events = case.events().expect("the inputs");
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| event.at().nanoseconds() == fence));
    let stream = LawName {
        owner: Musculoskeletal::CARD,
        local: "stir",
    };
    let breathing = LawName {
        owner: Nervous::CARD,
        local: "breath dice",
    };
    for gate in [
        ReplayGate::Pace,
        ReplayGate::Resume,
        ReplayGate::LateAdmission,
        ReplayGate::Rewind,
        ReplayGate::ExtraEvaluation,
        ReplayGate::StepPolicy,
        ReplayGate::NonPerturbation,
    ] {
        let of = evidence.of(gate);
        assert_eq!((of.gate(), of.run()), (gate, evidence.run()));
        assert!(of.runs().len() >= 2, "{gate:?} compared {} runs", of.runs().len());
        let [breath, stir] = of.fired() else {
            panic!("{gate:?} fired {:?}", of.fired());
        };
        assert_eq!(
            [
                (breath.stream(), breath.ordinal()),
                (stir.stream(), stir.ordinal())
            ],
            [(breathing, 0), (stream, 0)],
            "{gate:?}"
        );
        assert!(
            breath.at().nanoseconds() < stir.at().nanoseconds() && stir.at().nanoseconds() < fence,
            "{gate:?} started the breath at {:?} and stirred at {:?}",
            breath.at(),
            stir.at()
        );
    }
    assert_eq!(evidence.of(ReplayGate::Pace).clock(), Some(ClockSource::Scripted));
    assert_eq!(evidence.of(ReplayGate::StepPolicy).tolerance_ns(), Some(100_000));
}

#[test]
fn the_whole_body_admits_runs_its_first_minute_and_holds_its_pins() {
    let start = Start::admitted();
    the_body_admits_at_06_55(&start);
    let before = start.core.solves.get();
    let (minute, counted, watch, _branch) = the_first_minute_moves_no_held_pool_and_saves_a_branch(&start);
    let (rows, jacobian_nonzeros) = structural_counts(&start.body);
    let counts = Counts {
        rows,
        jacobian_nonzeros,
        steps: minute.record().revision(),
        solves: start.core.solves.get() - before,
    };
    assert_eq!(over_ceilings(counts, CEILINGS), Vec::<&str>::new(), "{counts:?}");
    let mut report =
        the_lungs_interstitial_water_and_lymph_keep_their_admitted_rates_over_the_awake_minutes_breaths(
            &start, &minute, &watch,
        );
    each_bed_burns_its_demand_and_rests_where_the_packet_puts_it(&start);
    each_beds_speciation_meets_its_forms_at_the_admitted_state(&start);
    report += &each_breath_swings_the_alveolar_gases_and_venous_return(&watch);
    report += &the_pulmonary_plasma_stays_under_capacity_at_the_highest_alveolar_oxygen(&watch);
    report += &the_work_of_breathing_follows_the_pump_from_the_stated_mean(&watch);
    report += &the_alveolar_water_share_over_whole_breaths(&watch);
    report += &the_drive_scale_at_admission_and_over_the_first_beat(&start);
    the_first_second_of_the_body_on_ng_solver_stays_where_it_was(&start);
    report += &the_certificate_passes_on_ten_second_windows_over_the_first_minute_with_its_held_support(
        &start, &minute, &watch,
    );
    report += &the_lining_moves_its_feed_and_its_draw_over_the_first_minute(&start, &minute, &watch);
    report += &each_gas_closes_on_the_airway_the_room_and_the_membrane_over_two_whole_breaths(&start, minute);
    expect![[r#"
        over the 10 whole breaths from 5.000 s to 55.001 s: the lung's interstitial water +9.3965e-5 a second, the pulmonary lymph -1.2982e-4 off its admitted 2.899629e2
        before the first breath edge: alveolar oxygen 101.371, carbon dioxide 28.328, venous return 4298757.23
        breath from 5.000 s: alveolar oxygen 101.025 swinging 3.174, carbon dioxide 28.595 swinging 2.054, venous return's beat means 4132659.21 to 4681909.10 around 4336857.30, tidal volume 11512.6
        breath from 10.000 s: alveolar oxygen 100.840 swinging 3.165, carbon dioxide 28.701 swinging 2.010, venous return's beat means 4125896.14 to 4673321.17 around 4332980.21, tidal volume 11444.5
        breath from 15.000 s: alveolar oxygen 100.684 swinging 3.191, carbon dioxide 28.755 swinging 1.994, venous return's beat means 4116912.21 to 4671315.68 around 4332078.83, tidal volume 11426.7
        breath from 20.000 s: alveolar oxygen 100.565 swinging 3.226, carbon dioxide 28.775 swinging 2.011, venous return's beat means 4116115.18 to 4672203.00 around 4332010.81, tidal volume 11445.7
        breath from 25.001 s: alveolar oxygen 100.481 swinging 3.263, carbon dioxide 28.777 swinging 2.025, venous return's beat means 4115533.44 to 4673016.76 around 4331983.17, tidal volume 11479.1
        breath from 30.001 s: alveolar oxygen 100.427 swinging 3.294, carbon dioxide 28.769 swinging 2.035, venous return's beat means 4115087.09 to 4673928.62 around 4331999.05, tidal volume 11512.4
        breath from 35.001 s: alveolar oxygen 100.392 swinging 3.318, carbon dioxide 28.760 swinging 2.042, venous return's beat means 4114666.25 to 4674842.69 around 4332039.15, tidal volume 11539.1
        breath from 40.001 s: alveolar oxygen 100.370 swinging 3.335, carbon dioxide 28.752 swinging 2.047, venous return's beat means 4114415.54 to 4675343.32 around 4332039.46, tidal volume 11557.6
        breath from 45.001 s: alveolar oxygen 100.356 swinging 3.347, carbon dioxide 28.747 swinging 2.050, venous return's beat means 4114270.84 to 4675599.85 around 4332020.46, tidal volume 11568.9
        breath from 50.001 s: alveolar oxygen 100.345 swinging 3.356, carbon dioxide 28.743 swinging 2.052, venous return's beat means 4114195.43 to 4675666.07 around 4331972.35, tidal volume 11574.9
        highest alveolar oxygen 102.628 (4.105 times P50) at 2.025 s: plasma oxygen pressure 100.905 (4.036 times P50), bound 0.971062 of capacity
        work of breathing: stated 5786.9, over two whole breaths from 45.001 s 5828.5
        alveolar water over whole breaths from 20.000 s: 1.00009 of the saturated vapour share
        drive scale at admission 1.007423447465; over the first beat, to 0.998941452 s, 0.999994899728 by the trapezoid and 1.000010988964 from the set points
        Energy: worst 6.0042e5, from admission 6.0041e5, steady 5.1870e5, inside a breath 5.3712e5
        Element(Carbon): worst 7.6781e1, from admission 7.6753e1, steady 1.1686e1, inside a breath 2.1957e2
        Element(Oxygen): worst 3.4356e3, from admission 3.4356e3, steady 1.3721e3, inside a breath 6.0552e3
        Element(Hydrogen): worst 3.0372e3, from admission 3.0371e3, steady 2.7024e3, inside a breath 2.7278e3
        Of(NitrogenGas): worst 3.6279e3, from admission 3.6252e3, steady 8.9671e1, inside a breath 9.0588e3
        Of(Water): worst 0.0000e0, from admission 0.0000e0, steady 0.0000e0, inside a breath 0.0000e0
        Of(Vasopressin): worst 1.4962e-2, from admission 3.5140e-3, steady 1.0356e-2, inside a breath 8.6021e-2
        over 60.000 s the lining moved 13551.281007 water, its form's integral over the accepted steps 13549.563383, apart by 1.268e-4 of it
        two breaths from 60.001 s to 70.001 s
        Oxygen: in 4832.5016, out 3874.2826, across 959.4060, along 958.3001, gained -1.1870e0
        CarbonDioxide: in 9.2048, out 728.0385, across -718.6597, along -718.8351, gained -1.7408e-1
        NitrogenGas: in 18170.2061, out 18168.8952, across 0.0000, along 1.2006, gained 1.3109e0
        Water: in 0.0000, out 2295.9203, across -2295.9444, along -2295.9362, gained 2.4084e-2
    "#]]
    .assert_eq(&report);
    let mut minute = format!(
        "steps {}, solves {}: ordinary {}, landing {}\n",
        counts.steps,
        counts.solves,
        counted.attempts,
        counts.solves - counted.attempts
    );
    for (reason, refusals) in &counted.refused {
        writeln!(minute, "refused {refusals} {reason}").expect("a string takes it");
    }
    expect![[r#"
        steps 11683, solves 14409: ordinary 12370, landing 2039
        refused 74 Accuracy Algebraic(Slot { law: LawName { owner: "CV", local: "blood pressure" }, at: Site(SiteId { key: "left ventricle", class: VesselSegment }) })
        refused 2 Accuracy Amount { site: SiteId { key: "body", class: TissueSite }, space: Elastic, species: Energy }
        refused 240 Accuracy Memory(Slot { law: LawName { owner: "CV", local: "valves" }, at: Edge { from: SiteId { key: "left atrium", class: VesselSegment }, to: SiteId { key: "left ventricle", class: VesselSegment } } })
        refused 312 Accuracy Memory(Slot { law: LawName { owner: "CV", local: "valves" }, at: Edge { from: SiteId { key: "left ventricle", class: VesselSegment }, to: SiteId { key: "systemic arteries", class: VesselSegment } } })
        refused 59 IterationLimit
    "#]]
    .assert_eq(&minute);
}

#[test]
fn the_held_body_matches_admission_and_the_awake_loop_drives_ventilation() {
    let start = Start::admitted();
    let (minute, _, watch, _) = the_first_minute_moves_no_held_pool_and_saves_a_branch(&start);
    drop(minute);
    let mut report = String::new();
    {
        let held = Start::held();
        report += &the_held_body_admits_where_the_controlled_body_does(&start, &held);
        let (held_minute, held_watch) = the_held_minute(&held);
        report += &the_held_runs_drive_scale_is_its_rest_at_every_step(&held, &held_watch);
        report += &the_held_runs_breathing_books(&held, &held_minute, &held_watch);
        report += &every_link_moves_its_reader_the_way_the_loop_needs(&start, &watch, &held_watch);
    }
    expect![[r#"
        controlled admission: aortic valve shuts 0.285421448 s into the beat, leg veins 0.283480678 s
        held admission: aortic valve shuts 0.285421448 s into the beat, leg veins 0.283480678 s
        largest difference over every row but the drive scale 3.443e-9, 5.359e-2 of admission's tolerance, at Some(Amount { site: SiteId { key: "muscle bed", class: CapillaryBed }, space: Interstitium, species: Aldosterone }); over the 3 calibrated parameters 1.435e-10, 5.555e-13 of its value and 5.348e-3 of admission's tolerance, at Some(Parameter { key: ParameterKey { key: "rn.sodium-capacity" }, binding: Edge { from: SiteId { key: "renal tubule", class: VesselSegment }, to: SiteId { key: "peritubular bed", class: CapillaryBed } } })
        held run: the drive scale and latched drive peak hold their rest's bits at all 11679 accepted steps; R(1) 1, D(1) 1
        held Energy: worst 5.9413e5, from admission 5.9411e5, steady 5.0770e5, inside a breath 5.3008e5
        held Element(Carbon): worst 7.2421e1, from admission 7.2392e1, steady 1.1279e1, inside a breath 2.1612e2
        held Element(Oxygen): worst 3.4200e3, from admission 3.4200e3, steady 1.3453e3, inside a breath 5.9912e3
        held Element(Hydrogen): worst 3.0052e3, from admission 3.0051e3, steady 2.6447e3, inside a breath 2.6918e3
        held Of(NitrogenGas): worst 3.6254e3, from admission 3.6228e3, steady 7.2897e1, inside a breath 8.9761e3
        held Of(Water): worst 0.0000e0, from admission 0.0000e0, steady 0.0000e0, inside a breath 0.0000e0
        held Of(Vasopressin): worst 1.4897e-2, from admission 2.8027e-3, steady 1.0159e-2, inside a breath 8.6072e-2
        sign walk over whole breaths from 40 s to 60 s: 3 controlled breaths, 3 held
        under-ventilation to the central sensor: acidity +1.781e-5 from its set point against held -2.555e-6; from 35 s +2.594e-5 against +9.682e-6, from 45 s +1.254e-5 against -1.310e-5 (central arm sign is checked on the fixture)
        under-ventilation to the peripheral sensor: x_p +1.238e-3 from its set point
        the sensors to the drive scale: 1.001270, its central arm -1.054e-4 and peripheral arm +1.375e-3; from 35 s 1.000786, from 45 s 1.001597
        the drive scale to the breath: 5.0000 s a breath against period / R(C) 5.0000 s (R(C) 1.000000, D(C) 1.001270), period 5.0000 s, held 5.0000 s
        the breath to ventilation: 2313.40 a second against held 2293.42
        ventilation to alveolar carbon dioxide: 28.7474 against held 28.7864; alveolar oxygen 100.3568 against held 100.2469
        alveolar to arterial carbon dioxide: over whole breaths from 40 s to 60 s, 29.9022 against held 29.9126, by -1.041e-2; from 35 s by -7.939e-3, from 45 s by -1.335e-2; over the clock 19.9997 s and 19.9999 s, 29.9020 against held 29.9154, by -1.343e-2 where the cut breaths reach 3.521e-3; from 35 s by -1.085e-2, from 45 s by -1.639e-2; arterial oxygen pressure 90.6506 against held 90.6130, saturation 0.959676 against held 0.959610
    "#]]
    .assert_eq(&report);
    a_water_bolus_dilutes_the_blood_and_leaves_its_gases_where_they_were(&start);
    the_flow_times_the_oxygen_content_difference_meets_the_oxygen_the_beds_burned_over_whole_beats(&start);
}

#[test]
fn the_sleeping_branch_wakes_and_holds_the_reference_runs_pins() {
    let start = Start::admitted();
    let (minute, _, watch, branch) = the_first_minute_moves_no_held_pool_and_saves_a_branch(&start);
    let core = ng_solver::Core::new(LONGEST_STEP);
    let (asleep, mut asleep_watch, head) = the_sleeping_branch(&start, &branch, &core, &watch);
    let mut report = sleep_lowers_ventilation_and_raises_arterial_carbon_dioxide(&asleep_watch, &watch, head);
    report += &the_sleeping_branchs_breathing_books(&start, &asleep, &asleep_watch);
    let (reference, woken) = the_sleeping_branch_wakes_and_runs_on(&start, asleep, &mut asleep_watch, &watch);
    report += &woken;
    report += &the_lungs_interstitial_water_settles_after_admission_over_the_reference_run(
        &start,
        (&minute, &watch),
        (&reference, &asleep_watch),
    );
    report += &sleeps_step_reaches_the_set_point(&start, &asleep_watch);
    report += &the_reference_run_passes_the_bodys_policy_and_rule_holds_each_figure_to_it(
        &start,
        &reference,
        &asleep_watch,
    );
    report += &the_reference_run_loses_the_heat_it_makes_over_whole_breaths(&start, &reference);
    report += &the_salts_into_the_body_over_the_first_minute_and_a_period_of_evaporations_forcing(
        &start, &minute, &reference,
    );
    drop(reference);
    expect![[r#"
        asleep from 30 s, branched at 29.990221 s; over whole breaths from 40 s to 60 s, 3 breaths asleep and 3 awake
        asleep the drive scale 0.868820 and the breath 5.0000 s, awake 1.001270 and 5.0000 s
        ventilation 1998.15 a second asleep against 2313.40 awake, by -3.153e2 where the cut pieces reach 9.521e0; from 35 s by -3.220e2, from 45 s by -3.069e2
        arterial carbon dioxide over the clock, 19.9993 s and 19.9997 s, 30.2221 asleep against 29.9020 awake, by +3.201e-1 where the cut breaths reach 2.385e-2; from 35 s by +2.679e-1, from 45 s by +3.709e-1
        alveolar carbon dioxide 29.4628 asleep against 28.7474 awake
        asleep Energy: worst 6.0042e5 from 0.000 s to 10.000 s; from 30 s any ten seconds 3.7753e5, inside a breath 4.4175e5
        asleep Element(Carbon): worst 1.3131e2 from 31.274 s to 41.274 s; from 30 s any ten seconds 1.3193e2, inside a breath 1.7286e2
        asleep Element(Oxygen): worst 3.4356e3 from 0.000 s to 10.000 s; from 30 s any ten seconds 9.1759e2, inside a breath 5.1656e3
        asleep Element(Hydrogen): worst 3.0372e3 from 0.000 s to 10.000 s; from 30 s any ten seconds 1.9472e3, inside a breath 2.2376e3
        asleep Of(NitrogenGas): worst 3.6279e3 from 0.051 s to 10.051 s; from 30 s any ten seconds 2.2576e2, inside a breath 7.9108e3
        asleep Of(Water): worst 0.0000e0 from 0.000 s to 10.000 s; from 30 s any ten seconds 0.0000e0, inside a breath 0.0000e0
        asleep Of(Vasopressin): worst 3.2841e-2 from 49.814 s to 59.814 s; from 30 s any ten seconds 3.3723e-2, inside a breath 8.1040e-2
        the last whole breath from 290.003 s to 295.003 s: alveolar water 1.000089 of the saturated vapour share
        awake again from 150 s to 300 s; over whole breaths from 160 s, 27 breaths, the drive scale 1.025938 and the breath 5.0000 s, against 1.001270 and 5.0000 s awake and 0.868820 and 5.0000 s asleep
        the lung's interstitial water over 10 whole breaths: +9.3965e-5 a second from 5.000 s to 55.001 s, -4.5307e-4 after waking from 150.002 s to 200.002 s, -2.0294e-4 on the reference run from 245.003 s to 295.003 s, 0.4479 of the waking peak against 0.5
        the set point asleep at 06:55 from 35.000 s to 55.001 s: moves -4.992505243e-5 a second, its form -4.997500465e-5 to -4.987515213e-5
        the set point asleep at 06:56 from 65.001 s to 115.001 s: moves -4.951995164e-5 a second, its form -4.964386508e-5 to -4.939626296e-5
        the set point asleep at 06:57 from 125.001 s to 145.002 s: moves -4.911534114e-5 a second, its form -4.916448248e-5 to -4.906625082e-5
        the set point awake at 06:57 from 155.002 s to 175.002 s: moves 9.568315004e-7 a second, its form 9.577888522e-7 to 9.558751715e-7
        the set point awake at 06:58 from 185.002 s to 235.002 s: moves 1.135455080e-6 a second, its form 1.138296287e-6 to 1.132619014e-6
        the set point awake at 06:59 from 245.003 s to 295.003 s: moves 1.312542791e-6 a second, its form 1.315827149e-6 to 1.309264369e-6
        reference run: 59 breath edges from 5.000 s to 295.003 s, 57 windows between edges, the widest gap 5.0001 s to 285.003 s, the widest stretch 5.0004 s to 5.000 s
        Energy: ten seconds 7.2295e5 from 152.040 s, inside a breath 6.2661e5; between edges 7.2052e4 a second from 150.002 s to 160.002 s, before the settling time 4.4141e4 from 15.000 s to 25.001 s
        Element(Carbon): ten seconds 1.3131e2 from 31.274 s, inside a breath 2.6044e2; between edges 1.3127e1 a second from 30.001 s to 40.001 s, before the settling time 1.4282e0 from 10.000 s to 20.000 s
        Element(Oxygen): ten seconds 3.4356e3 from 0.000 s, inside a breath 6.6554e3; between edges 1.7794e2 a second from 155.002 s to 165.002 s, before the settling time 1.1471e2 from 15.000 s to 25.001 s
        Element(Hydrogen): ten seconds 3.8914e3 from 152.130 s, inside a breath 3.2153e3; between edges 3.8701e2 a second from 150.002 s to 160.002 s, before the settling time 2.2515e2 from 15.000 s to 25.001 s
        Of(NitrogenGas): ten seconds 3.6279e3 from 0.051 s, inside a breath 9.9141e3; between edges 9.8161e0 a second from 155.002 s to 165.002 s, before the settling time 1.7467e0 from 15.000 s to 25.001 s
        Of(Water): ten seconds 0.0000e0 from 0.000 s, inside a breath 0.0000e0; between edges 0.0000e0 a second from 20.000 s to 30.001 s, before the settling time 0.0000e0 from 5.000 s to 15.000 s
        Of(Sodium): ten seconds 1.9637e-3 from 290.000 s; between edges 1.9294e-4 a second from 285.003 s to 295.003 s, before the settling time 2.1892e-5 from 15.000 s to 25.001 s
        Of(Chloride): ten seconds 2.1661e-3 from 290.000 s; between edges 2.1333e-4 a second from 285.003 s to 295.003 s, before the settling time 2.1023e-5 from 15.000 s to 25.001 s
        Of(Potassium): ten seconds 2.7172e-4 from 168.978 s; between edges 2.7167e-5 a second from 170.002 s to 180.002 s, before the settling time 8.6809e-7 from 15.000 s to 25.001 s
        Of(Vasopressin): ten seconds 4.7928e-2 from 139.668 s, inside a breath 9.1577e-2; between edges 4.6923e-3 a second from 140.002 s to 150.002 s, before the settling time 1.1402e-3 from 10.000 s to 20.000 s
        Of(Renin): ten seconds 6.1422e-4 from 0.000 s; between edges 4.3309e-5 a second from 55.001 s to 65.001 s, before the settling time 5.2813e-5 from 5.000 s to 15.000 s
        Of(AngiotensinII): ten seconds 5.4909e-3 from 0.000 s; between edges 4.1555e-4 a second from 150.002 s to 160.002 s, before the settling time 2.0061e-4 from 10.000 s to 20.000 s
        Of(Aldosterone): ten seconds 1.7117e-4 from 148.204 s; between edges 1.4974e-5 a second from 150.002 s to 160.002 s, before the settling time 2.1540e-6 from 5.000 s to 15.000 s
        Of(NatriureticPeptide): ten seconds 1.2151e-1 from 0.000 s; between edges 9.1616e-3 a second from 165.002 s to 175.002 s, before the settling time 6.3034e-3 from 5.000 s to 15.000 s
        heat made less heat lost over whole breaths, as a share of heat made: worst -5.4902e-2 from 150.002 s to 160.002 s over 54 windows
        evaporation's forcing: its period 300 s, the anchor 83 periods from the clock's zero
        Sodium over the first minute from 0 s to 60 s: gut +1.000000e0, urine -9.383245e-1, sweat -1.165089e-2, feces -4.998838e-2, gut less urine less sweat less feces +3.6256e-5 a second
        Chloride over the first minute from 0 s to 60 s: gut +1.050000e0, urine -9.858260e-1, sweat -1.165089e-2, feces -5.248780e-2, gut less urine less sweat less feces +3.5292e-5 a second
        Sodium over the reference run from 0 s to 300 s: gut +1.000000e0, urine -9.383057e-1, sweat -1.158642e-2, feces -4.998838e-2, gut less urine less sweat less feces +1.1948e-4 a second
        Chloride over the reference run from 0 s to 300 s: gut +1.050000e0, urine -9.857906e-1, sweat -1.158642e-2, feces -5.248780e-2, gut less urine less sweat less feces +1.3514e-4 a second
    "#]]
    .assert_eq(&report);
}

/// A room the skin's losses read: absolute temperatures, a share, air speed as its ratio to 0.1 m/s, and clo.
struct Weather {
    air: f64,
    radiant: f64,
    humidity: f64,
    speed: f64,
    clothing: f64,
}
/// The body's own room, as `body_room` states it.
const RESTING: Weather = Weather {
    air: 298.15,
    radiant: 298.15,
    humidity: 0.5,
    speed: 1.0,
    clothing: 0.6,
};
const WINDY: Weather = Weather {
    air: 303.15,
    radiant: 301.15,
    humidity: 0.3,
    speed: 15.0,
    clothing: 1.0,
};
const HEAT_WINDOW: u64 = MILLISECOND;

/// A room from `at` on, its input named by its air and its instant, so one room stated at two instants is two inputs and
/// each cuts the step at its instant.
fn weather(at: u64, room: &Weather) -> BoundaryEvent {
    let mut named = room.air.to_bits().to_be_bytes().to_vec();
    named.extend(at.to_be_bytes());
    let id = InputId::new(Digest::of_canonical(&named));
    let input = BoundaryInput::Room(Room {
        air: finite(room.air),
        radiant: finite(room.radiant),
        humidity: finite(room.humidity),
        air_speed: finite(room.speed),
        pressure: finite(760.0),
        oxygen: finite(0.21),
        carbon_dioxide: finite(0.0004),
        clothing: finite(room.clothing),
    });
    BoundaryEvent::new(id, SimTime::from_ns(anchor_moment().nanoseconds() + at), input)
}

struct Held {
    stores: [f64; 3],
    sweat: f64,
}

struct HeatForms {
    sweat: f64,
    to_skin: f64,
    to_airway: f64,
    dry: f64,
    capacity: f64,
    secreting: f64,
    diffusing: f64,
    wetting: f64,
    evaporation: f64,
    unevaporated: f64,
    sodium: f64,
    chloride: f64,
}
impl HeatForms {
    fn at(start: &Start, held: &Held, factor: f64, room: &Weather) -> Self {
        let [core, skin, airway] = held.stores;
        let value = |name| lead(parameter(start, name));
        let site = |name, store| lead(site_parameter(start, name, site::<TissueSite>(store)));
        let zero = value("mt.thermal-zero");
        let own = |store| site("mt.tissue-capacity", store);
        let core = zero + core / value("mt.core-capacity");
        let (skin, airway) = (
            zero + skin / own("skin heat site"),
            zero + airway / own("conducting airway"),
        );
        let (still, width) = (value("mt.still-air-speed"), value("mt.air-speed-width"));
        let effective =
            0.5 * (room.speed + still + ((room.speed - still) * (room.speed - still) + width * width).sqrt());
        assert_eq!(value("mt.air-speed-exponent"), 0.5, "Stolwijk's square root");
        let convective = value("mt.convective-conductance") * (effective / still).sqrt();
        let radiant = value("mt.radiant-conductance");
        let bare = radiant * (skin - room.radiant) + convective * (skin - room.air);
        let clothed = |clothing: f64, conductance: f64| clothing / (clothing + conductance * room.clothing);
        let dry = bare * clothed(value("mt.clothing-conductance"), radiant + convective);
        let saturated = |temperature: f64| {
            value("mt.vapour-reference")
                * exp(value("mt.vapour-a") - value("mt.vapour-b") / (temperature + value("mt.vapour-c")))
        };
        let gradient = saturated(skin) - room.humidity * saturated(room.air);
        let open = value("mt.lewis-relation") * convective * gradient;
        let capacity = open * clothed(value("mt.clothing-vapour-conductance"), convective);
        let (wettedness, latent) = (value("mt.diffusion-wettedness"), value("mt.latent-heat"));
        let secreting = latent * held.sweat;
        let taken = smooth_min(secreting, capacity, value("mt.evaporation-width"));
        let (diffusing, wetting) = (factor * wettedness * capacity, (1.0 - wettedness) * taken);
        let gland = value("mt.sweat-gland-maximal-rate");
        let carried = |floor, slope| held.sweat * (value(floor) + value(slope) * held.sweat / gland);
        Self {
            sweat: held.sweat,
            to_skin: site("mt.heat-conductance", "skin heat site") * (core - skin),
            to_airway: site("mt.heat-conductance", "conducting airway") * (core - airway),
            dry,
            capacity,
            secreting,
            diffusing,
            wetting,
            evaporation: diffusing + wetting,
            unevaporated: (secreting - taken) / latent,
            sodium: carried("mt.sweat-sodium-floor", "mt.sweat-sodium-slope"),
            chloride: carried("mt.sweat-chloride-floor", "mt.sweat-chloride-slope"),
        }
    }
}

fn site_parameter(start: &Start, name: &'static str, at: SiteId) -> Compensated {
    (start.provenance.values().iter())
        .find_map(|record| match record.name {
            ValueName::Parameter { key, binding }
                if key == ParameterKey::new(name) && binding == Binding::Site(at) =>
            {
                Some(record.value)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no parameter {name} at {}", at.key()))
}

/// Each column's transfer to `at`, as `extents` gives it but compensated, so the difference of two of them over a
/// millisecond keeps the digits a rounded total of the whole run would lose: in the humid room the skin's evaporative
/// heat over the millisecond is under a ten-thousandth of its total.
fn exchanged(session: &Session<'_, Running>, columns: &[ColumnId], at: u64) -> Vec<Compensated> {
    for segment in session.conservation().newest_first() {
        let segment = segment.expect("a segment");
        let interval = segment.interval();
        if interval.start().nanoseconds() < at && at <= interval.end().nanoseconds() {
            let piece = Interval::new(interval.start(), SimTime::from_ns(at)).expect("a piece");
            let reached = |curve: Curve<'_>| curve.on(piece).expect("inside its segment")[1];
            return (columns.iter())
                .map(|column| {
                    let (forward, reverse) = segment.exchange(*column);
                    reached(forward).minus(reached(reverse))
                })
                .collect();
        }
    }
    panic!("no segment holds {at}")
}

fn heat_rates(start: &Start, session: &Session<'_, Running>, at: u64) -> [f64; 8] {
    let body = &start.body;
    let columns = every_column(body);
    let from = anchor_moment().nanoseconds() + at;
    let (early, late) = (
        exchanged(session, &columns, from),
        exchanged(session, &columns, from + HEAT_WINDOW),
    );
    let rate = |local: &str, reaches: Option<&str>| -> f64 {
        let column = (body.columns().iter().enumerate())
            .filter(|(_, column)| column.origin().owner == "MT" && column.origin().local == local)
            .find(|(_, column)| {
                reaches.is_none_or(|store| {
                    (column.terms().iter()).any(|(row, sign)| {
                        *sign > 0
                            && matches!(body.rows()[row.index()].kind(), RowKind::Amount { site, .. } if site.key() == store)
                    })
                })
            })
            .unwrap_or_else(|| panic!("no column {local}"))
            .0;
        lead(late[column].minus(early[column])) / (HEAT_WINDOW as f64 / SECOND as f64)
    };
    [
        rate("conduction", Some("skin heat site")),
        rate("conduction", Some("conducting airway")),
        rate("dry heat loss", None),
        rate("skin evaporative heat", None),
        rate("skin evaporation", None),
        rate("sweat water", None),
        rate("sweat sodium", None),
        rate("sweat chloride", None),
    ]
}

fn stores(start: &Start, session: &Session<'_, Running>) -> [f64; 3] {
    let view = session.record().accepted();
    ["body", "skin heat site", "conducting airway"].map(|store| {
        let row = (start.body.rows().iter())
            .find(|row| {
                matches!(row.kind(), RowKind::Amount { site, species: Species::Energy, space: Space::Thermal }
                    if site.key() == store)
            })
            .expect("a tissue heat store");
        lead(view.value(row.id()))
    })
}

/// The sweat rate's row at the accepted state, after it meets research 12's form, `m_max E_m exp(L2 e_s / b_sw)` from
/// the packet, the acetylcholine effect at the skin junction and the skin store's published temperature against the
/// skin reference, within `error_scale`'s stated tolerance, the packet's figures written in the test and not read from
/// the packet: the row and its form read the same accepted rows, so they part only by the row's own residual, which the
/// solve holds within those figures.
fn sweat_rate(start: &Start, session: &Session<'_, Running>) -> f64 {
    let value = |name| lead(parameter(start, name));
    let view = session.record().accepted();
    let at = |kind: RowKind| {
        let row = (start.body.rows().iter())
            .find(|row| row.kind() == kind)
            .unwrap_or_else(|| panic!("no row {kind:?}"));
        lead(view.value(row.id()))
    };
    let skin = at(field(
        "MT",
        "tissue_temperature",
        Context::Site(site::<TissueSite>("skin heat site")),
    ));
    let felt = at(field(
        Receptor::CARD,
        "effect acetylcholine",
        Context::Site(site::<Junction>("skin junction")),
    ));
    let widths = (skin - value("ns.skin-reference")) / value("mt.sweat-width");
    let form = value("mt.sweat-gland-maximal-rate") * felt * exp(value("mt.ln-two") * widths);
    let held = at(field("MT", "sweat rate", Context::Body));
    assert!(
        (held - form).abs() <= error_scale(form),
        "the sweat rate is {held:e} at {} s, its form {form:e}",
        seconds(view.time().nanoseconds())
    );
    held
}

fn held(start: &Start, session: &Session<'_, Running>) -> Held {
    Held {
        stores: stores(start, session),
        sweat: sweat_rate(start, session),
    }
}

/// A hot, humid room at the body's air speed and clothing, its humidity set from the held state so that the skin's
/// evaporative capacity is half the secreted sweat's heat. The capacity is linear in the humidity, so two forms give it.
fn humid_room(start: &Start, held: &Held) -> Weather {
    let room = |humidity| Weather {
        air: 309.15,
        radiant: 309.15,
        humidity,
        speed: RESTING.speed,
        clothing: RESTING.clothing,
    };
    let (dry, wet) = (
        HeatForms::at(start, held, 1.0, &room(0.0)),
        HeatForms::at(start, held, 1.0, &room(1.0)),
    );
    let humidity = (0.5 * dry.secreting - dry.capacity) / (wet.capacity - dry.capacity);
    assert!(
        0.0 < humidity && humidity < 1.0,
        "a humid room at humidity {humidity}"
    );
    room(humidity)
}

/// Ticket 12's first box over three rooms from one admission, each for a millisecond from 1 s on. Each room's input
/// cuts the step at its instant, so each form is claimed where its sample landed. The stores move inside the
/// millisecond, so each law's mean is held between its form's values at the two ends rather than to either.
fn tissue_heat_forms_in_three_rooms(start: &Start, factors: [f64; 4]) -> String {
    let latent = lead(parameter(start, "mt.latent-heat"));
    let links = MemoryStore::default();
    let mut session = start.session_in(&links);
    let humid = humid_room(start, &held(start, &session));
    let rooms = [&RESTING, &WINDY, &humid];
    for (index, room) in rooms.into_iter().chain([&humid]).enumerate() {
        let at = SECOND + index as u64 * HEAT_WINDOW;
        let named = Digest::of_canonical(&at.to_be_bytes());
        let input = AuthorizedInput::from_command_receipt(named, weather(at, room));
        session.enqueue(input).expect("enqueued");
    }
    let mut report = String::new();
    for (index, room) in rooms.into_iter().enumerate() {
        let from = SECOND + index as u64 * HEAT_WINDOW;
        let mut forms = Vec::new();
        for (at, factor) in [(from, factors[index]), (from + HEAT_WINDOW, factors[index + 1])] {
            session = until(session, at);
            let landed = session.record().accepted().time().nanoseconds();
            assert_eq!(
                landed,
                anchor_moment().nanoseconds() + at,
                "the sample lands where its form is claimed"
            );
            forms.push(HeatForms::at(start, &held(start, &session), factor, room));
        }
        let (early, late) = (&forms[0], &forms[1]);
        let ends = |at: fn(&HeatForms) -> f64| (at(early), at(late));
        let [
            to_skin,
            to_airway,
            dry,
            heat,
            water,
            unevaporated,
            sodium,
            chloride,
        ] = heat_rates(start, &session, from);
        assert!(
            (water * latent - heat).abs() <= 1e-12 * heat,
            "evaporation's water {water:e} a second against its heat {heat:e} over the latent heat {latent:e}"
        );
        let pairs = [
            ("conduction to the skin", to_skin, ends(|form| form.to_skin)),
            ("conduction to the airway", to_airway, ends(|form| form.to_airway)),
            ("dry heat loss", dry, ends(|form| form.dry)),
            ("skin evaporative heat", heat, ends(|form| form.evaporation)),
            ("unevaporated sweat", unevaporated, ends(|form| form.unevaporated)),
            ("sweat sodium", sodium, ends(|form| form.sodium)),
            ("sweat chloride", chloride, ends(|form| form.chloride)),
        ];
        let now = seconds(anchor_moment().nanoseconds() + from);
        for (name, moved, (first, last)) in pairs {
            let (low, high) = if first < last {
                (first, last)
            } else {
                (last, first)
            };
            let slack = 1e-5 * (first.abs() + last.abs());
            assert!(
                low - slack <= moved && moved <= high + slack,
                "{name} at {from} ns moves {moved:e} a second, its form {first:e} to {last:e}"
            );
            writeln!(report, "{name} at {now:.3} s: {moved:.6e} a second").expect("a string takes it");
        }
        writeln!(report, "sweat rate at {now:.3} s: {:.6e} a second", early.sweat)
            .expect("a string takes it");
        if index == 2 {
            for (at, form) in [(from, early), (from + HEAT_WINDOW, late)] {
                let at = seconds(anchor_moment().nanoseconds() + at);
                assert!(
                    0.0 < form.capacity && form.capacity < form.secreting,
                    "at {at} s the capacity {:e} is not between zero and the secreted sweat's heat {:e}",
                    form.capacity,
                    form.secreting
                );
                assert!(
                    form.wetting > form.diffusing,
                    "at {at} s the sweat term {:e} does not outweigh the diffusion term {:e}",
                    form.wetting,
                    form.diffusing
                );
                writeln!(
                    report,
                    "at {at:.3} s at humidity {:.6}: E_max {:.6e} beside E_rsw {:.6e}, the sweat term {:.6e} beside \
                     the diffusion term {:.6e} a second",
                    room.humidity, form.capacity, form.secreting, form.wetting, form.diffusing
                )
                .expect("a string takes it");
            }
        }
    }
    report
}

/// Ticket 12's first box with the forcing's amplitude at zero, so its factor is one.
#[test]
fn each_tissue_heat_law_matches_its_form_in_two_rooms_and_evaporation_posts_water_and_heat_in_one_proportion()
{
    let body = whole_body().expect("compiled");
    let packet = |body: &CompiledBody| body_packet_with_steady_evaporation(body).expect("a packet");
    let start = Start::admitted_with(body, packet, Vec::new());
    let report = tissue_heat_forms_in_three_rooms(&start, [1.0; 4]);
    expect![[r#"
        conduction to the skin at 1.000 s: 5.597087e5 a second
        conduction to the airway at 1.000 s: 8.913748e4 a second
        dry heat loss at 1.000 s: 9.889511e5 a second
        skin evaporative heat at 1.000 s: 2.379122e5 a second
        unevaporated sweat at 1.000 s: 1.774163e-4 a second
        sweat sodium at 1.000 s: 1.167839e-2 a second
        sweat chloride at 1.000 s: 1.167839e-2 a second
        sweat rate at 1.000 s: 6.204992e1 a second
        conduction to the skin at 1.001 s: 5.597087e5 a second
        conduction to the airway at 1.001 s: 8.913674e4 a second
        dry heat loss at 1.001 s: 4.442755e5 a second
        skin evaporative heat at 1.001 s: 4.384370e5 a second
        unevaporated sweat at 1.001 s: 9.145076e-5 a second
        sweat sodium at 1.001 s: 1.167839e-2 a second
        sweat chloride at 1.001 s: 1.167839e-2 a second
        sweat rate at 1.001 s: 6.204990e1 a second
        conduction to the skin at 1.002 s: 5.597080e5 a second
        conduction to the airway at 1.002 s: 8.913556e4 a second
        dry heat loss at 1.002 s: -3.722867e5 a second
        skin evaporative heat at 1.002 s: 1.227772e4 a second
        unevaporated sweat at 1.002 s: 3.107524e1 a second
        sweat sodium at 1.002 s: 1.167840e-2 a second
        sweat chloride at 1.002 s: 1.167840e-2 a second
        sweat rate at 1.002 s: 6.204991e1 a second
        at 1.002 s at humidity 0.844256: E_max 1.229541e4 beside E_rsw 2.459282e4, the sweat term 1.153861e4 beside the diffusion term 7.377246e2 a second
        at 1.003 s at humidity 0.844256: E_max 1.229776e4 beside E_rsw 2.459285e4, the sweat term 1.154081e4 beside the diffusion term 7.378656e2 a second
    "#]].assert_eq(&report);
}

const FACTOR_NOTE: &str = "the evaporation's forcing fixture: synthetic";

/// A forcing's knots are keyed by its owner and name under the run's seed alone, so under the whole body's seed this
/// fixture draws the knots the whole body's evaporation reads.
fn evaporations_forcing() -> Result<(CompiledBody, RowId), AdmissionError> {
    let origin = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?);
    let (a, b) = (
        map.site::<VesselSegment>("a", origin()?),
        map.site::<VesselSegment>("b", origin()?),
    );
    map.contain(root.id(), a.id());
    map.contain(root.id(), b.id());
    map.connect(Network::Vascular, a.id(), b.id());
    let body = assemble(Schema::new(map.finish()?)?, |mut body| {
        let wave = RateClass::new(RateBand::Wave, 3_600 * SECOND)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), wave)
        });
        cv.transfer_along(&route, still);
        body.add(cv.finish());
        let (mut mt, _) = body.metabolism(None)?.parts();
        let key = ParameterKey::new;
        let scale = mt.parameter::<Dimensionless>(key("fixture.scale"), Admissible::finite());
        let wandering = mt.forcing(
            "evaporation variability",
            key("mt.evaporation-period"),
            key("mt.evaporation-amplitude"),
        );
        let factor = mt.algebraic::<Dimensionless>("factor", Admissible::finite());
        let law = mt.kernel(|mut k| {
            let (own, scale, drawn) = (k.algebraic(&factor), k.parameter(&scale), k.forcing(&wandering));
            let target = k.scale(scale, drawn);
            let residual = k.subtract(own, target);
            k.finish(residual, mt.every_mode(), wave)
        });
        mt.residual(&factor, law);
        body.add(mt.finish());
        body.compile()
    })?;
    let row = (body.rows().iter())
        .find(|row| matches!(row.kind(), RowKind::Algebraic(_)))
        .map(Row::id)
        .expect("the factor's row");
    Ok((body, row))
}

/// Run on millisecond steps, so each sample lands on its instant.
fn evaporation_factors(start: &Start, at: [u64; 4]) -> [f64; 4] {
    let (body, row) = evaporations_forcing().expect("the fixture compiles");
    let mut packet = ParameterPacket::new();
    let set = |packet: &mut ParameterPacket<SyntheticFixture>, name: &'static str, value: Compensated| {
        let value = Measure::<Dimensionless>::new(lead(value)).expect("finite");
        packet
            .synthetic(ParameterKey::new(name), Binding::Body, value, FACTOR_NOTE)
            .expect("once");
    };
    set(
        &mut packet,
        "fixture.scale",
        Compensated::of(&finite::<Dimensionless>(1.0)),
    );
    set(
        &mut packet,
        "mt.evaporation-amplitude",
        parameter(start, "mt.evaporation-amplitude"),
    );
    let period = Measure::<Time>::new(lead(parameter(start, "mt.evaporation-period"))).expect("finite");
    packet
        .synthetic(
            ParameterKey::new("mt.evaporation-period"),
            Binding::Body,
            period,
            FACTOR_NOTE,
        )
        .expect("once");
    for row in body.rows() {
        match row.kind() {
            RowKind::Algebraic(_) => packet.start(row.kind(), finite::<Dimensionless>(1.0), FACTOR_NOTE),
            _ => packet.start(row.kind(), finite::<Water>(100.0), FACTOR_NOTE),
        }
        .expect("a start");
    }
    let (core, store) = (ReferenceIntegrator::new(MILLISECOND), MemoryStore::default());
    let origin = anchor_moment();
    let port = BoundaryPort::new(Vec::new()).expect("a port");
    let system = (body.initialization(
        body.bind(packet).expect("bound"),
        port,
        InitializationRequest::at(origin),
    ))
    .expect("the fixture's initialization");
    let (solved, resolution) = (system.workspace(), core.resolution());
    let history = MethodHistory::new(resolution.policy(), origin, Vec::new());
    let admitted = system.admit(solved, history).expect("the fixture admits");
    let identity = RunIdentity::new(
        body.model_hash(),
        admitted.packet_hash(),
        arena_seed(),
        resolution,
    );
    let mut session = Session::admit(&body, &core, admitted, identity, &store).expect("a session");
    let mut factors = [0.0; 4];
    for (at, factor) in at.into_iter().zip(&mut factors) {
        session = until(session, at);
        let view = session.record().accepted();
        assert_eq!(
            view.time().nanoseconds(),
            origin.nanoseconds() + at,
            "the fixture lands on {at} ns"
        );
        *factor = lead(view.value(row));
    }
    factors
}

/// Ticket 12's fourth ruling on the body's own packet, whose evaporation's forcing is on: after admission its factor
/// differs from one, and in the hot, humid room the secreted sweat the skin takes outweighs the diffusion term, so each
/// tissue heat law's form, with the factor on the diffusion term alone, holds evaporation where a factor on the sweat
/// term would show.
fn evaporation_bears_its_forcing_on_the_diffusion_term_alone_where_the_sweat_term_outweighs_it(
    start: &Start,
) {
    let ends = [0, 1, 2, 3].map(|index| SECOND + index * HEAT_WINDOW);
    let factors = evaporation_factors(start, ends);
    let mut report = String::new();
    for (at, factor) in ends.into_iter().zip(factors) {
        assert!(
            (factor - 1.0).abs() >= 1e-2,
            "the forcing's factor {factor} at {at} ns is within 1e-2 of one"
        );
        writeln!(
            report,
            "the forcing's factor at {:.3} s: {factor:.9}",
            at as f64 / SECOND as f64
        )
        .expect("a string takes it");
    }
    report.push_str(&tissue_heat_forms_in_three_rooms(start, factors));
    expect![[r#"
        the forcing's factor at 1.000 s: 1.187017372
        the forcing's factor at 1.001 s: 1.187018616
        the forcing's factor at 1.002 s: 1.187019859
        the forcing's factor at 1.003 s: 1.187021102
        conduction to the skin at 1.000 s: 5.597417e5 a second
        conduction to the airway at 1.000 s: 8.913748e4 a second
        dry heat loss at 1.000 s: 9.889219e5 a second
        skin evaporative heat at 1.000 s: 2.780767e5 a second
        unevaporated sweat at 1.000 s: 1.774197e-4 a second
        sweat sodium at 1.000 s: 1.167777e-2 a second
        sweat chloride at 1.000 s: 1.167777e-2 a second
        sweat rate at 1.000 s: 6.204676e1 a second
        conduction to the skin at 1.001 s: 5.597417e5 a second
        conduction to the airway at 1.001 s: 8.913674e4 a second
        dry heat loss at 1.001 s: 4.442467e5 a second
        skin evaporative heat at 1.001 s: 5.161000e5 a second
        unevaporated sweat at 1.001 s: 9.145237e-5 a second
        sweat sodium at 1.001 s: 1.167777e-2 a second
        sweat chloride at 1.001 s: 1.167777e-2 a second
        sweat rate at 1.001 s: 6.204674e1 a second
        conduction to the skin at 1.002 s: 5.597411e5 a second
        conduction to the airway at 1.002 s: 8.913556e4 a second
        dry heat loss at 1.002 s: -3.723159e5 a second
        skin evaporative heat at 1.002 s: 1.234583e4 a second
        unevaporated sweat at 1.002 s: 3.124638e1 a second
        sweat sodium at 1.002 s: 1.167778e-2 a second
        sweat chloride at 1.002 s: 1.167778e-2 a second
        sweat rate at 1.002 s: 6.204674e1 a second
        at 1.002 s at humidity 0.844256: E_max 1.222621e4 beside E_rsw 2.459156e4, the sweat term 1.147367e4 beside the diffusion term 8.707655e2 a second
        at 1.003 s at humidity 0.844256: E_max 1.222856e4 beside E_rsw 2.459159e4, the sweat term 1.147587e4 beside the diffusion term 8.709337e2 a second
    "#]].assert_eq(&report);
}

/// Record 0011's ninth and tenth consequences on the body: MT publishes each tissue heat store's temperature as the
/// thermal zero plus the store's heat over its own capacity, at the admitted start and a second on, within
/// `error_scale`'s stated tolerance. The skin's and the airway's capacities differ, so a temperature published on
/// another store's capacity shows here.
fn each_tissue_heat_store_publishes_the_thermal_zero_plus_its_heat_over_its_own_capacity(start: &Start) {
    let value = |name| lead(parameter(start, name));
    let own = |store| {
        lead(site_parameter(
            start,
            "mt.tissue-capacity",
            site::<TissueSite>(store),
        ))
    };
    let capacities = [
        value("mt.core-capacity"),
        own("skin heat site"),
        own("conducting airway"),
    ];
    assert_ne!(
        capacities[1], capacities[2],
        "the skin store and the airway store each have their own capacity"
    );
    let at = |store| Context::Site(site::<TissueSite>(store));
    let rows = [
        field("MT", "core_temperature", Context::Body),
        field("MT", "tissue_temperature", at("skin heat site")),
        field("MT", "tissue_temperature", at("conducting airway")),
    ]
    .map(|kind| {
        (start.body.rows().iter())
            .find(|row| row.kind() == kind)
            .unwrap_or_else(|| panic!("no published temperature {kind:?}"))
            .id()
    });
    let zero = value("mt.thermal-zero");
    let holds = |session: &Session<'_, Running>| {
        let view = session.record().accepted();
        let held = stores(start, session);
        let each = ["core", "skin", "airway"]
            .into_iter()
            .zip(rows)
            .zip(capacities)
            .zip(held);
        for (((store, row), capacity), heat) in each {
            let (published, form) = (lead(view.value(row)), zero + heat / capacity);
            assert!(
                (published - form).abs() <= 1e-9 + 1e-10 * form.abs(),
                "the {store} store publishes {published} at {} s, its heat over its capacity gives {form}",
                seconds(view.time().nanoseconds())
            );
        }
    };
    let links = MemoryStore::default();
    let session = start.session_in(&links);
    holds(&session);
    holds(&until(session, SECOND));
}

const TWINS: [(&str, &str); 5] = [
    ("rs.latent-heat", "mt.latent-heat"),
    ("rs.vapour-reference", "mt.vapour-reference"),
    ("rs.vapour-a", "mt.vapour-a"),
    ("rs.vapour-b", "mt.vapour-b"),
    ("rs.vapour-c", "mt.vapour-c"),
];

fn gas_held(start: &Start, session: &Session<'_, Running>, key: &str, species: Species) -> f64 {
    let row = (start.body.rows().iter())
        .find(|row| {
            matches!(row.kind(), RowKind::Amount { site, species: here, space: Space::Gas }
                if site.key() == key && here == species)
        })
        .unwrap_or_else(|| panic!("no {species:?} gas at the {key}"));
    lead(session.record().accepted().value(row.id()))
}

/// The lining's rate in a room at the state: research 11's feed `V'_A (σ - i)`, with `σ = P_H2O / (P_B - P_H2O)`,
/// and the draw toward the vapour limit `k (V σ - v_w W)`, with `V` and `W` the pulmonary bed's dry gas volume and
/// water, both over `v_w`.
fn lining_form(start: &Start, session: &Session<'_, Running>, room: &Weather) -> f64 {
    let value = |name| lead(parameter(start, name));
    let vapour = value("rs.water-vapour-pressure");
    let saturated = vapour / (value("rs.room-pressure") - vapour);
    let held = |species| gas_held(start, session, "pulmonary bed", species);
    let dry = value("rs.oxygen-volume") * held(Species::Oxygen)
        + value("rs.carbon-dioxide-volume") * held(Species::CarbonDioxide)
        + value("rs.nitrogen-volume") * held(Species::NitrogenGas);
    let per = value("rs.water-volume");
    let ventilation_scale = lead(
        session
            .record()
            .accepted()
            .value(named(start, "NS", "ventilation_scale")),
    );
    let fed = value("rs.alveolar-ventilation") * ventilation_scale * (saturated - room_water(start, room));
    (fed + value("rs.lining-speed") * (dry * saturated - per * held(Species::Water))) / per
}

fn airway_heat_form(start: &Start, session: &Session<'_, Running>, room: &Weather) -> f64 {
    let value = |name| lead(parameter(start, name));
    let view = session.record().accepted();
    let held = |species| gas_held(start, session, "conducting airway", species);
    let dry = value("rs.oxygen-volume") * held(Species::Oxygen)
        + value("rs.carbon-dioxide-volume") * held(Species::CarbonDioxide)
        + value("rs.nitrogen-volume") * held(Species::NitrogenGas);
    let per = value("rs.water-volume");
    let carried = per * held(Species::Water) / dry;
    let head = value("rs.dead-space-elastance") * (value("rs.dead-space-volume") - dry);
    let width = value("rs.head-width");
    let (inward, outward) = (smooth_max(head, 0.0, width), smooth_max(-head, 0.0, width));
    let conductance = value("rs.airway-conductance");
    let mixing = value("rs.airway-mixing") * lead(view.value(named(start, "NS", "mixing share")));
    let leaving = (conductance * outward + mixing) * carried / per;
    let entering = (conductance * inward + mixing) * room_water(start, room) / per;
    value("rs.latent-heat") * (leaving - entering)
}

fn airway_rates(start: &Start, session: &Session<'_, Running>, at: u64) -> [f64; 2] {
    let body = &start.body;
    let columns = every_column(body);
    let from = anchor_moment().nanoseconds() + at;
    let (early, late) = (
        extents(session, &columns, from),
        extents(session, &columns, from + HEAT_WINDOW),
    );
    let route = |local: &str| {
        (body.columns().iter())
            .position(|column| column.origin().owner == "RS" && column.origin().local == local)
            .unwrap_or_else(|| panic!("no column {local}"))
    };
    let rate = |column: usize| (late[column] - early[column]) / (HEAT_WINDOW as f64 / SECOND as f64);
    [rate(route("expired water")), rate(route("airway heat"))]
}

/// Ticket 12's first box for the airway. The heat is held against its own magnitude, since the net water may change
/// sign within a breath. The lining reads the alveolar gas, so its mean over one accepted step is held between its
/// form's values at the step's two ends, the instants its gas rows are read at; the airway's heat reads the dead
/// space's gas, so its mean is held between its form's values at the window's two ends.
fn the_airway_loses_the_latent_heat_of_its_net_water_and_the_lining_reads_the_room_in_two_rooms(
    start: &Start,
) {
    for (own, twin) in TWINS {
        let (mine, theirs) = (lead(parameter(start, own)), lead(parameter(start, twin)));
        assert_eq!(
            mine.to_bits(),
            theirs.to_bits(),
            "{own} is {mine:e}, its twin {twin} {theirs:e}"
        );
    }
    let latent = lead(parameter(start, "rs.latent-heat"));
    let mut report = String::new();
    let links = MemoryStore::default();
    let mut session = start.session_in(&links);
    let windy = AuthorizedInput::from_command_receipt(
        Digest::of_canonical(b"a windy room"),
        weather(SECOND + HEAT_WINDOW, &WINDY),
    );
    session.enqueue(windy).expect("enqueued");
    session = until(session, SECOND);
    let columns = every_column(&start.body);
    let column = lining(&start.body, &columns);
    let head = |session: &Session<'_, Running>| session.record().accepted().time().nanoseconds();
    for (from, room) in [(SECOND, &RESTING), (SECOND + HEAT_WINDOW, &WINDY)] {
        let first = airway_heat_form(start, &session, room);
        let (step, early) = (head(&session), lining_form(start, &session, room));
        session = until(session, step - anchor_moment().nanoseconds() + 1);
        let (stepped, late) = (head(&session), lining_form(start, &session, room));
        session = until(session, from + HEAT_WINDOW);
        let last = airway_heat_form(start, &session, room);
        let [water, heat] = airway_rates(start, &session, from);
        let at = seconds(anchor_moment().nanoseconds() + from);
        assert!(
            (water * latent - heat).abs() <= 1e-12 * heat.abs(),
            "at {at} s the expired water {water:e} a second against the airway's heat {heat:e} over the latent heat {latent:e}"
        );
        let moved = |at: u64| extents(&session, &columns, at)[column];
        let rate = (moved(stepped) - moved(step)) / ((stepped - step) as f64 / SECOND as f64);
        let step_line = format!(
            "the lining {rate:.6e} a second from {:.6} s to {:.6} s, its form {early:.6e} to {late:.6e}",
            seconds(step),
            seconds(stepped)
        );
        assert!(
            (early <= rate && rate <= late) || (late <= rate && rate <= early),
            "at {at} s {step_line}"
        );
        let (low, high) = if first < last {
            (first, last)
        } else {
            (last, first)
        };
        let slack = 1e-5 * (first.abs() + last.abs());
        assert!(
            low - slack <= heat && heat <= high + slack,
            "at {at} s the airway's heat is {heat:e} a second, its form {first:e} to {last:e}"
        );
        writeln!(
            report,
            "at {at:.3} s: {step_line}; the airway's heat {heat:.6e} a second"
        )
        .expect("a string takes it");
    }
    expect![[r#"
        at 1.000 s: the lining 6.328850e2 a second from 1.000420 s to 1.001000 s, its form 6.331829e2 to 6.327858e2; the airway's heat -5.655238e4 a second
        at 1.001 s: the lining 6.450017e2 a second from 1.001000 s to 1.002162 s, its form 6.457091e2 to 6.447661e2; the airway's heat -3.889409e4 a second
    "#]]
    .assert_eq(&report);
}

/// Each tissue heat store's tolerance over admission's cycle: admission's recheck on that store at main before ticket
/// 12, `1e-9` of its size plus `1e-10` of its amount, when the core store held 1.3144115e9 and the skin and airway
/// stores 2e7 each. The thermal zero raises the amounts and so the recheck's own tolerance, and this one stays.
const CYCLE_NETS: [(&str, f64); 3] = [
    ("body", 0.131441),
    ("skin heat site", 0.002),
    ("conducting airway", 0.002),
];

fn joules(value: f64) -> Compensated {
    Compensated::of(&Measure::<Energy>::new(value).expect("finite"))
}

/// Ticket 12's second box, part (a): over admission's own cycle each tissue heat store's transfers net to zero within
/// its tolerance. Radau's end stage reads `x_end - x_origin - h (3/4 f(interior) + 1/4 f(end))`, so on a copy of the
/// leg with both stages at one stage's state and each store's origin there too, a store's end residual is `-h f` at
/// that state. The weighted sum of those over every leg is the store's net. The stores close the cycle, so the net is
/// also minus the sum of the end stages' residuals on the solve itself, and the two agree.
fn over_admissions_cycle_each_tissue_heat_stores_transfers_net_within_its_tolerance(
    start: &Start,
) -> Result<(), InitializationFailure> {
    let body = &start.body;
    let lens = body_lens(body)?;
    let at = anchor_moment();
    let port = BoundaryPort::new(WholeBody::anchored(at))?;
    let parameters = body.bind(body_packet(body)?)?;
    let system = body.initialization(parameters, port, InitializationRequest::at(at).reading(&lens))?;
    let mut solved = start.workspace.clone();
    let rows = CYCLE_NETS.map(|(store, _)| {
        (body.rows().iter())
            .position(|row| {
                matches!(row.kind(), RowKind::Amount { site, species: Species::Energy, space: Space::Thermal }
                    if site.key() == store)
            })
            .expect("a tissue heat store")
    });
    let width = system.rows();
    let wrap = solved.endpoint(0).start;
    let mut origin = wrap;
    let (mut nets, mut defects) = ([Compensated::ZERO; 3], [Compensated::ZERO; 3]);
    let legs: Vec<LegHandle> = (1..=system.points())
        .flat_map(|point| solved.legs_of(point % system.points()))
        .collect();
    for leg in legs {
        let end = solved.leg_slots(leg).start;
        let interior = end + width;
        let residuals = system.stage_residuals(&solved, leg)?;
        for (defect, &row) in defects.iter_mut().zip(&rows) {
            *defect = defect.minus(joules(residuals[row]));
        }
        for (stage, weight) in [(interior, 0.75), (end, 0.25)] {
            let state = solved.unknowns_mut()[stage..stage + width].to_vec();
            let mut copy = solved.clone();
            let values = copy.unknowns_mut();
            values[end..interior].copy_from_slice(&state);
            values[interior..interior + width].copy_from_slice(&state);
            for &row in &rows {
                values[origin + row] = state[row];
            }
            let residuals = system.stage_residuals(&copy, leg)?;
            for (net, &row) in nets.iter_mut().zip(&rows) {
                *net = net.plus(joules(-weight * residuals[row]));
            }
        }
        origin = end;
    }
    assert_eq!(origin, wrap, "the legs close the cycle");
    let mut report = String::new();
    for ((&(store, tolerance), net), defect) in CYCLE_NETS.iter().zip(nets).zip(defects) {
        let (net, defect) = (lead(net), lead(defect));
        assert!(
            net.abs() <= tolerance && (net - defect).abs() <= 1e-6 * tolerance,
            "the {store} store nets {net:e} over the cycle, against {tolerance:e} and its residuals' {defect:e}"
        );
        writeln!(
            report,
            "{store}: nets {net:+.3e} over the cycle against {tolerance:e}"
        )
        .expect("a string takes it");
    }
    let core = ng_solver::Core::new(LONGEST_STEP);
    system.admit(
        solved,
        MethodHistory::new(core.resolution().policy(), at, Vec::new()),
    )?;
    expect![[r#"
        body: nets -3.654e-10 over the cycle against 1.31441e-1
        skin heat site: nets +3.438e-10 over the cycle against 2e-3
        conducting airway: nets +5.772e-11 over the cycle against 2e-3
    "#]]
    .assert_eq(&report);
    Ok(())
}

/// Ticket 12's second box, part (c): heat made less heat lost over whole breaths, as a share of heat made, in every
/// window between breath edges of the reference run that opens from the settling time, within twice the worst
/// rounded up to one figure (native-contract 85's rule). Heat made is what reaches the core store from the beds and
/// the circulation, and heat lost is what leaves a tissue heat store for the room.
const HEAT_SHARE: Figure = (1e-1, 2e-1);

fn the_reference_run_loses_the_heat_it_makes_over_whole_breaths(
    start: &Start,
    reference: &Session<'_, Running>,
) -> String {
    let body = &start.body;
    let thermal = |row: RowId, store: &str| {
        matches!(body.rows()[row.index()].kind(), RowKind::Amount { site, species: Species::Energy, space: Space::Thermal }
            if site.key() == store)
    };
    let tissue = |row: RowId| {
        ["body", "skin heat site", "conducting airway"]
            .iter()
            .any(|store| thermal(row, store))
    };
    let (mut made, mut lost) = (Vec::new(), Vec::new());
    for (at, column) in body.columns().iter().enumerate() {
        let terms = column.terms();
        if terms.iter().any(|&(row, sign)| sign > 0 && thermal(row, "body")) {
            made.push(at);
        } else if column.receipt().is_some() && terms.iter().any(|&(row, sign)| sign < 0 && tissue(row)) {
            lost.push(at);
        }
    }
    let columns = every_column(body);
    let view = reference.conservation();
    let span = view.span().expect("a span");
    let windows = edge_windows(body);
    let (clock, _) = (view.rhythms())
        .find(|&(_, phase)| phase == windows.clock())
        .expect("the breath's rhythm");
    let order = view.in_time_order().expect("the history in time order");
    let mut edges: Vec<(u64, f64, f64)> = Vec::new();
    for segment in order.from(span.start()) {
        let (_, segment) = segment.expect("a link");
        if segment.ends_on_edge(clock) {
            let interval = segment.interval();
            let moved = |at: &usize| {
                let (forward, reverse) = segment.exchange(columns[*at]);
                let reached = |curve: Curve<'_>| lead(curve.on(interval).expect("its own")[1]);
                reached(forward) - reached(reverse)
            };
            edges.push((
                interval.end().nanoseconds(),
                made.iter().map(moved).sum(),
                lost.iter().map(moved).sum(),
            ));
        }
    }
    let (length, settling) = (windows.length_ns().get(), windows.settling_ns());
    let mut shares = Vec::new();
    for (open, &(opened, made_then, lost_then)) in edges.iter().enumerate() {
        let Some(&(closed, made_now, lost_now)) = edges[open + 1..]
            .iter()
            .find(|(closed, ..)| closed - opened >= length)
        else {
            continue;
        };
        if opened - span.start().nanoseconds() >= settling {
            let made = made_now - made_then;
            shares.push(((made - (lost_now - lost_then)) / made, opened, closed));
        }
    }
    let (worst, opened, closed) = (shares.iter()).copied().fold((0.0, 0, 0), |most, share| {
        if share.0.abs() > f64::abs(most.0) {
            share
        } else {
            most
        }
    });
    let mut refused = Vec::new();
    within(
        &mut refused,
        "heat made less heat lost".into(),
        worst.abs(),
        HEAT_SHARE,
    );
    assert!(refused.is_empty(), "{refused:?}");
    format!(
        "heat made less heat lost over whole breaths, as a share of heat made: worst {worst:+.4e} from {:.3} s to {:.3} s over {} windows\n",
        seconds(opened),
        seconds(closed),
        shares.len()
    )
}

fn smooth_min(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b - ((a - b) * (a - b) + width * width).sqrt())
}

struct Command {
    name: &'static str,
    row: RowId,
    warm: bool,
    core_width: f64,
    skin_width: f64,
    threshold: f64,
}

struct Thermostat {
    core: RowId,
    skin: RowId,
    set_point: RowId,
    commands: [Command; 3],
    reference: f64,
    width: f64,
    law: SetPointLaw,
}

impl Thermostat {
    fn of(start: &Start) -> Self {
        let value = |name| lead(parameter(start, name));
        let row = |kind: RowKind| {
            (start.body.rows().iter())
                .find(|row| row.kind() == kind)
                .unwrap_or_else(|| panic!("no row {kind:?}"))
                .id()
        };
        let command = |name, warm, [core, skin, threshold]: [&'static str; 3]| Command {
            name,
            row: named(start, "NS", name),
            warm,
            core_width: value(core),
            skin_width: value(skin),
            threshold: value(threshold),
        };
        let skin = Context::Site(site::<TissueSite>("skin heat site"));
        Self {
            core: row(field("MT", "core_temperature", Context::Body)),
            skin: row(field("MT", "tissue_temperature", skin)),
            set_point: named(start, "NS", "thermostat set point"),
            commands: [
                command(
                    "sudomotor command",
                    true,
                    [
                        "ns.sudomotor-core-width",
                        "ns.sudomotor-skin-width",
                        "ns.sudomotor-threshold",
                    ],
                ),
                command(
                    "constrictor command",
                    false,
                    [
                        "ns.constrictor-core-width",
                        "ns.constrictor-skin-width",
                        "ns.constrictor-threshold",
                    ],
                ),
                command(
                    "shiver command",
                    false,
                    [
                        "ns.shiver-core-width",
                        "ns.shiver-skin-width",
                        "ns.shiver-threshold",
                    ],
                ),
            ],
            reference: value("ns.skin-reference"),
            width: value("ns.command-width"),
            law: SetPointLaw::of(&start.provenance),
        }
    }
    /// Research 12's warm or cold form at the accepted state: the core against the set point over `D_c` and the skin
    /// thermoreceptor's store against the skin reference over `D_s`, against `theta`, smoothed at zero.
    fn form(&self, command: &Command, view: &AcceptedStateView<'_>) -> f64 {
        let at = |row| lead(view.value(row));
        let load = (at(self.core) - at(self.set_point)) / command.core_width
            + (at(self.skin) - self.reference) / command.skin_width;
        let past = if command.warm {
            load - command.threshold
        } else {
            command.threshold - load
        };
        smooth_max(past, 0.0, self.width)
    }
}

/// Ticket 12's PR 12b, the thermostat on the body, at the admitted start and a second on: each command against
/// research 12's warm or cold form from the packet and the accepted state, within `error_scale`'s stated tolerance,
/// and the set point's change over a millisecond against its rate toward the set point's target at the clock's minute
/// awake, `k_set (T_target - T_set)`, at the window's two ends, which the speed times that tolerance at the set point's
/// target bounds.
fn the_thermostats_set_point_and_each_command_meet_their_forms_at_the_admitted_start_and_a_second_on(
    start: &Start,
) {
    let thermostat = Thermostat::of(start);
    let zero = lead(parameter(start, "mt.thermal-zero"));
    let target = thermostat.law.target(ANCHOR_CLOCK, 0.0);
    let mut report = String::new();
    writeln!(
        report,
        "the set point's target at 06:55: {:.6} degrees above the thermal zero",
        target - zero
    )
    .expect("a string takes it");
    let links = MemoryStore::default();
    let mut session = start.session_in(&links);
    for at in [0, SECOND] {
        if at > 0 {
            session = until(session, at);
        }
        let from = {
            let view = session.record().accepted();
            let now = seconds(view.time().nanoseconds());
            let temperatures =
                [thermostat.core, thermostat.skin, thermostat.set_point].map(|row| lead(view.value(row)));
            writeln!(
                report,
                "at {now:.3} s: core {:.6}, skin {:.6}, set point {:.6} degrees above the thermal zero",
                temperatures[0] - zero,
                temperatures[1] - zero,
                temperatures[2] - zero
            )
            .expect("a string takes it");
            for command in &thermostat.commands {
                let (held, form) = (lead(view.value(command.row)), thermostat.form(command, &view));
                assert!(
                    (held - form).abs() <= error_scale(form),
                    "the {} is {held:e} at {now} s, its form {form:e}",
                    command.name
                );
                writeln!(report, "{} at {now:.3} s: {held:.6e}", command.name).expect("a string takes it");
            }
            view.value(thermostat.set_point)
        };
        session = until(session, at + HEAT_WINDOW);
        let to = session.record().accepted().value(thermostat.set_point);
        let moved = lead(to.minus(from)) / (HEAT_WINDOW as f64 / SECOND as f64);
        let [first, last] = [from, to].map(|value| thermostat.law.speed * (target - lead(value)));
        let (low, high) = if first < last {
            (first, last)
        } else {
            (last, first)
        };
        let slack = thermostat.law.speed * error_scale(target);
        assert!(
            low - slack <= moved && moved <= high + slack,
            "the set point moves {moved:e} a second from {at} ns, its form {first:e} to {last:e}"
        );
    }
    expect![[r#"
        the set point's target at 06:55: 36.633801 degrees above the thermal zero
        at 0.000 s: core 36.989511, skin 32.991595, set point 36.633801 degrees above the thermal zero
        sudomotor command at 0.000 s: 3.340145e-3
        constrictor command at 0.000 s: 4.113719e-3
        shiver command at 0.000 s: 2.260664e-3
        at 1.000 s: core 36.989511, skin 32.991357, set point 36.633801 degrees above the thermal zero
        sudomotor command at 1.000 s: 3.340039e-3
        constrictor command at 1.000 s: 4.114119e-3
        shiver command at 1.000 s: 2.260786e-3
    "#]]
    .assert_eq(&report);
}

fn the_shiver_drive_meets_its_form_at_the_admitted_start(start: &Start) {
    let (cap, width) = (
        lead(parameter(start, "ns.shiver-cap")),
        lead(parameter(start, "ns.shiver-cap-width")),
    );
    let links = MemoryStore::default();
    let session = start.session_in(&links);
    let view = session.record().accepted();
    let (command, drive) = (
        lead(view.value(named(start, "NS", "shiver command"))),
        lead(view.value(named(start, "NS", "shiver_drive"))),
    );
    let capped = |command: f64| cap - smooth_max(cap - command, 0.0, width);
    let at_zero = capped(0.0);
    let form = (capped(command) - at_zero) / (cap - at_zero);
    assert!(
        drive >= 0.0 && (drive - form).abs() <= error_scale(form),
        "the shiver drive admits at {drive:e} on a shiver command of {command:e}, its form {form:e}"
    );
    expect![[r#"
        shiver drive at admission 2.249433e-3 on a shiver command of 2.260664e-3
    "#]]
    .assert_eq(&format!(
        "shiver drive at admission {drive:.6e} on a shiver command of {command:.6e}\n"
    ));
}

fn junction_parameter(start: &Start, name: &'static str, junction: SiteId) -> f64 {
    let bound = |binding: Binding| {
        (start.provenance.values().iter()).find_map(|record| match record.name {
            ValueName::Parameter { key, binding: at } if key == ParameterKey::new(name) && at == binding => {
                Some(record.value)
            }
            _ => None,
        })
    };
    let value = bound(Binding::Site(junction)).or_else(|| bound(Binding::Class(Class::Junction)));
    lead(value.unwrap_or_else(|| panic!("no {name} at {}", junction.key())))
}

struct Release {
    name: String,
    column: usize,
    vesicle: RowId,
    speed: f64,
    traffics: Vec<(f64, RowId)>,
}

impl Release {
    fn at(
        start: &Start,
        junction: &'static str,
        species: Species,
        traffics: &[(Option<&'static str>, RowId)],
    ) -> Self {
        let body = &start.body;
        let at = site::<Junction>(junction);
        let vesicle = (body.rows().iter())
            .find(|row| {
                row.kind()
                    == RowKind::Amount {
                        site: at,
                        species,
                        space: Space::Vesicle,
                    }
            })
            .expect("a vesicle")
            .id();
        let column = (body.columns().iter().enumerate())
            .find(|(_, column)| column.origin().owner == "NS" && column.terms().contains(&(vesicle, -1)))
            .expect("a release")
            .0;
        let key = match species {
            Species::Acetylcholine => "ns.release-ach",
            _ => "ns.release-ne",
        };
        Self {
            name: format!("{species:?} at the {junction}"),
            column,
            vesicle,
            speed: junction_parameter(start, key, at),
            traffics: (traffics.iter())
                .map(|&(share, row)| {
                    (
                        share.map_or(1.0, |share| junction_parameter(start, share, at)),
                        row,
                    )
                })
                .collect(),
        }
    }
    fn form(&self, view: &AcceptedStateView<'_>) -> f64 {
        let at = |row| lead(view.value(row));
        let traffic: f64 = self.traffics.iter().map(|&(share, row)| share * at(row)).sum();
        self.speed * at(self.vesicle) * traffic
    }
}

/// Ticket 12's PR 12b, the skin junction. Each rate is a mean over a millisecond from 1 s, held between its form at the
/// window's two ends.
fn the_skin_junction_releases_by_its_shares_and_the_sinoatrial_junction_as_on_the_base(start: &Start) {
    let traffic = |name| named(start, "NS", name);
    let (vagal, pump, sympathetic) = (
        traffic("vagal traffic"),
        traffic("pump drive"),
        traffic("sympathetic traffic"),
    );
    let (sudomotor, constrictor) = (traffic("sudomotor command"), traffic("constrictor command"));
    let (ach, ne) = (Species::Acetylcholine, Species::Norepinephrine);
    let (vagal_share, motor_share) = (Some("ns.vagal-share"), Some("ns.motor-share"));
    let releases = [
        Release::at(
            start,
            "skin junction",
            ach,
            &[
                (vagal_share, vagal),
                (motor_share, pump),
                (Some("ns.sudomotor-share"), sudomotor),
            ],
        ),
        Release::at(
            start,
            "skin junction",
            ne,
            &[
                (Some("ns.sympathetic-share"), sympathetic),
                (Some("ns.constrictor-share"), constrictor),
            ],
        ),
        Release::at(
            start,
            "sinoatrial junction",
            ach,
            &[(vagal_share, vagal), (motor_share, pump)],
        ),
        Release::at(start, "sinoatrial junction", ne, &[(None, sympathetic)]),
    ];
    let columns = every_column(&start.body);
    let links = MemoryStore::default();
    let mut session = until(start.session_in(&links), SECOND);
    let early = releases
        .each_ref()
        .map(|release| release.form(&session.record().accepted()));
    session = until(session, SECOND + HEAT_WINDOW);
    let late = releases
        .each_ref()
        .map(|release| release.form(&session.record().accepted()));
    let from = anchor_moment().nanoseconds() + SECOND;
    let (before, after) = (
        extents(&session, &columns, from),
        extents(&session, &columns, from + HEAT_WINDOW),
    );
    let mut report = String::new();
    for ((release, first), last) in releases.iter().zip(early).zip(late) {
        let moved = (after[release.column] - before[release.column]) / (HEAT_WINDOW as f64 / SECOND as f64);
        let (low, high) = if first < last {
            (first, last)
        } else {
            (last, first)
        };
        let slack = 1e-5 * (first.abs() + last.abs());
        assert!(
            low - slack <= moved && moved <= high + slack,
            "{} is released at {moved:e} a second from 1 s, its form {first:e} to {last:e}",
            release.name
        );
        writeln!(
            report,
            "{} released at 1.000 s: {moved:.6e} a second",
            release.name
        )
        .expect("a string takes it");
    }
    let skin = site::<Junction>("skin junction");
    for space in [Space::Vesicle, Space::Cleft, Space::Bound] {
        let kind = RowKind::Amount {
            site: skin,
            species: ach,
            space,
        };
        writeln!(
            report,
            "skin junction acetylcholine {space:?} at 1.001 s: {:.6e}",
            value(start, &session, kind)
        )
        .expect("a string takes it");
    }
    let effect = field(Receptor::CARD, "effect acetylcholine", Context::Site(skin));
    writeln!(
        report,
        "skin junction acetylcholine effect at 1.001 s: {:.6e}",
        value(start, &session, effect)
    )
    .expect("a string takes it");
    expect![[r#"
        Acetylcholine at the skin junction released at 1.000 s: 1.349196e-2 a second
        Norepinephrine at the skin junction released at 1.000 s: 4.901825e-1 a second
        Acetylcholine at the sinoatrial junction released at 1.000 s: 1.255240e-1 a second
        Norepinephrine at the sinoatrial junction released at 1.000 s: 4.881821e-1 a second
        skin junction acetylcholine Vesicle at 1.001 s: 1.009866e2
        skin junction acetylcholine Cleft at 1.001 s: 6.746221e-3
        skin junction acetylcholine Bound at 1.001 s: 6.701036e-3
        skin junction acetylcholine effect at 1.001 s: 1.331286e-2
    "#]]
    .assert_eq(&report);
}

/// The schema's partial volume, which `volume_flow` converts the bed inflow by (`body_schema`).
const PARTIAL_VOLUME: f64 = 1.0 / WATER_PER_VOLUME;

fn bound_at(start: &Start, name: &'static str, bindings: &[Binding]) -> f64 {
    let at = |binding: &Binding| {
        (start.provenance.values().iter()).find_map(|record| match record.name {
            ValueName::Parameter { key, binding: there }
                if key == ParameterKey::new(name) && there == *binding =>
            {
                Some(record.value)
            }
            _ => None,
        })
    };
    lead(
        bindings
            .iter()
            .find_map(at)
            .unwrap_or_else(|| panic!("no {name} at its bindings")),
    )
}

struct Carriage {
    blood: f64,
    inflow: RowId,
    core: RowId,
    skin: RowId,
}

impl Carriage {
    fn of(start: &Start) -> Self {
        let row = |kind: RowKind| {
            (start.body.rows().iter())
                .find(|row| row.kind() == kind)
                .unwrap_or_else(|| panic!("no row {kind:?}"))
                .id()
        };
        let feeder = Context::Edge {
            from: site::<VesselSegment>("systemic arteries"),
            to: site::<CapillaryBed>("skin bed"),
        };
        let skin = Context::Site(site::<TissueSite>("skin heat site"));
        Self {
            blood: lead(parameter(start, "cv.blood-heat")),
            inflow: row(field("CV", "circulation", feeder)),
            core: row(field("MT", "core_temperature", Context::Body)),
            skin: row(field("MT", "tissue_temperature", skin)),
        }
    }
    fn form(&self, view: &AcceptedStateView<'_>) -> f64 {
        let at = |row| lead(view.value(row));
        self.blood * PARTIAL_VOLUME * at(self.inflow) * (at(self.core) - at(self.skin))
    }
}

/// Ticket 12's PR 12b, blood's carriage at the skin bed (record 0011, consequences 5 to 8): the carriage column's signed
/// extent over a millisecond from admission and from 1 s, each held between its form at the window's two ends from the
/// packet and the accepted state. The ledger counts from admission, so the first window's extent is the one at its end.
fn blood_carries_heat_from_the_core_store_to_the_skin_store_at_the_skin_beds_inflow(start: &Start) {
    let carriage = Carriage::of(start);
    let columns = every_column(&start.body);
    let column = (start.body.columns().iter().enumerate())
        .find(|(_, column)| column.origin().owner == "CV" && column.origin().local == "heat carried by blood")
        .expect("the carriage")
        .0;
    let anchor = anchor_moment().nanoseconds();
    let mut report = String::new();
    let links = MemoryStore::default();
    let mut session = start.session_in(&links);
    for from in [0, SECOND] {
        if from > 0 {
            session = until(session, from);
        }
        let first = carriage.form(&session.record().accepted());
        session = until(session, from + HEAT_WINDOW);
        let last = carriage.form(&session.record().accepted());
        let before = if from == 0 {
            0.0
        } else {
            extents(&session, &columns, anchor + from)[column]
        };
        let after = extents(&session, &columns, anchor + from + HEAT_WINDOW)[column];
        let moved = (after - before) / (HEAT_WINDOW as f64 / SECOND as f64);
        let (low, high) = if first < last {
            (first, last)
        } else {
            (last, first)
        };
        let slack = 1e-5 * (first.abs() + last.abs());
        assert!(
            low - slack <= moved && moved <= high + slack,
            "blood carries {moved:e} a second from {from} ns, its form {first:e} to {last:e}"
        );
        writeln!(
            report,
            "heat carried by blood from {:.3} s: {moved:.6e} a second",
            seconds(anchor + from)
        )
        .expect("a string takes it");
    }
    expect![[r#"
        heat carried by blood from 0.000 s: 4.419675e5 a second
        heat carried by blood from 1.000 s: 4.430572e5 a second
    "#]]
    .assert_eq(&report);
}

/// Ticket 12's PR 12b, the skin arteriole's resistance at the admitted state (record 0011, consequence 26). The skin
/// bed's feeder's resistance, its pressure head over its flow, meets its whole form within a millionth: the base's
/// `R_base (1 + S_c E_a)`, viscosity over its reference and the share the bed's oxygen debt keeps, over
/// `(1 + S_d E_d) exp(L2 e_s / b_v)`, with `E_a` and `E_d` the norepinephrine and acetylcholine effects at the skin
/// junction and `e_s` the skin store's temperature against the skin reference. Of every row only that feeder's flow
/// reads the skin arteriole exponent, and the skin bed's drain, whose far end no junction supplies and owes no debt,
/// answers its head over the base's form alone. No posture is stated, so the body lies flat and neither head has a fall.
fn the_skin_arteriole_opens_with_the_dilator_and_the_skins_warmth_and_no_other_edge_reads_either(
    start: &Start,
) {
    let body = &start.body;
    let links = MemoryStore::default();
    let session = start.session_in(&links);
    let (arteries, skin_bed, veins) = (
        site::<VesselSegment>("systemic arteries"),
        site::<CapillaryBed>("skin bed"),
        site::<VesselSegment>("central veins"),
    );
    let at = |kind| value(start, &session, kind);
    let number = |name| lead(parameter(start, name));
    let pressure = |site| at(field("CV", "blood pressure", Context::Site(site)));
    let circulation = |from, to| field("CV", "circulation", Context::Edge { from, to });
    let held = |from, to| (pressure(from) - pressure(to)) / at(circulation(from, to));
    let effect = |local| {
        at(field(
            Receptor::CARD,
            local,
            Context::Site(site::<Junction>("skin junction")),
        ))
    };
    let edge = |from, to| [Binding::Edge { from, to }, Binding::Network(Network::Vascular)];
    let bed = [Binding::Site(skin_bed), Binding::Network(Network::Vascular)];
    for (from, to) in [(arteries, skin_bed), (skin_bed, veins)] {
        let share = bound_at(start, "cv.feedback-share", &edge(from, to));
        assert_eq!(
            share,
            0.0,
            "the feedback share from the {} to the {}",
            from.key(),
            to.key()
        );
    }
    let viscous = at(field("HC", "viscosity", Context::Body)) / number("cv.reference-viscosity");
    let (owed, share, half) = (
        at(field("MT", "oxygen_debt_per_bed", Context::Site(skin_bed))),
        bound_at(start, "cv.debt-share", &bed),
        bound_at(start, "cv.debt-half", &bed),
    );
    let kept = (half + (owed - share * owed)) / (owed + half);
    let feeder = edge(arteries, skin_bed);
    let base = bound_at(start, "cv.resistance", &feeder)
        * (1.0 + bound_at(start, "cv.tone-gain", &feeder) * effect("effect norepinephrine"))
        * viscous
        * kept;
    let skin = at(field(
        "MT",
        "tissue_temperature",
        Context::Site(site::<TissueSite>("skin heat site")),
    ));
    let warmth = skin - number("ns.skin-reference");
    let opening = (1.0 + bound_at(start, "cv.skin-dilator-gain", &bed) * effect("effect acetylcholine"))
        * exp(number("cv.ln-two") * warmth / bound_at(start, "cv.skin-width", &bed));
    let (resistance, form) = (held(arteries, skin_bed), base / opening);
    assert!(
        (resistance - form).abs() <= 1e-6 * form,
        "the skin arteriole's resistance is {resistance:e}, its form {form:e}"
    );
    let exponent = (body.rows().iter())
        .find(|row| row.kind() == field("CV", "skin arteriole exponent", Context::Site(skin_bed)))
        .expect("the skin arteriole exponent");
    let (offsets, unknowns) = (body.sparsity().row_offsets(), body.sparsity().unknowns());
    let readers: Vec<RowKind> = (body.rows().iter())
        .filter(|row| row.id() != exponent.id())
        .filter(|row| {
            let at = row.id().index();
            unknowns[offsets[at]..offsets[at + 1]].contains(&exponent.unknown())
        })
        .map(|row| row.kind())
        .collect();
    assert_eq!(
        readers,
        [circulation(arteries, skin_bed)],
        "the rows that read the skin arteriole exponent"
    );
    let (drained, drain_form) = (
        held(skin_bed, veins),
        bound_at(start, "cv.resistance", &edge(skin_bed, veins)) * viscous,
    );
    assert!(
        (drained - drain_form).abs() <= 1e-6 * drain_form,
        "the skin bed's drain has a resistance of {drained:e}, the base's form {drain_form:e}"
    );
    let report = format!(
        "skin arteriole at admission: resistance {resistance:.6e}, the base's {base:.6e}, exponent {:.6e}\n\
         skin bed's drain at admission: resistance {drained:.6e}\n",
        at(exponent.kind())
    );
    expect![[r#"
        skin arteriole at admission: resistance 9.526154e-4, the base's 8.957249e-4, exponent 6.157792e-2
        skin bed's drain at admission: resistance 9.020519e-5
    "#]]
    .assert_eq(&report);
}

#[test]
fn the_admitted_body_holds_its_breath_heat_and_thermostat_forms() -> Result<(), InitializationFailure> {
    let start = Start::admitted();
    the_airway_loses_the_latent_heat_of_its_net_water_and_the_lining_reads_the_room_in_two_rooms(&start);
    each_tissue_heat_store_publishes_the_thermal_zero_plus_its_heat_over_its_own_capacity(&start);
    the_shiver_drive_meets_its_form_at_the_admitted_start(&start);
    the_skin_arteriole_opens_with_the_dilator_and_the_skins_warmth_and_no_other_edge_reads_either(&start);
    over_admissions_cycle_each_tissue_heat_stores_transfers_net_within_its_tolerance(&start)?;
    the_thermostats_set_point_and_each_command_meet_their_forms_at_the_admitted_start_and_a_second_on(&start);
    the_skin_junction_releases_by_its_shares_and_the_sinoatrial_junction_as_on_the_base(&start);
    blood_carries_heat_from_the_core_store_to_the_skin_store_at_the_skin_beds_inflow(&start);
    evaporation_bears_its_forcing_on_the_diffusion_term_alone_where_the_sweat_term_outweighs_it(&start);
    the_whole_body_breathes_from_its_rest_and_its_beat_heat_report_counts_what_the_core_receives(&start);
    Ok(())
}

/// The warm room of ticket 12's third box: the body's own room with its air and radiant temperatures 5 K warmer, so
/// the change is temperature's. By a projection made before the run, it cuts the skin's dry heat loss by about 62% at
/// admission (1.237e5 J a second a kelvin, the form test's 9.934e5 over the skin's 8.03 K above the room), which would
/// warm the skin about 3.6e-3 K a second at first, about fourteen times as fast as the skin cools over the body's first
/// minute.
const WARM_ROOM: Weather = Weather {
    air: 303.15,
    radiant: 303.15,
    ..RESTING
};
const WARM_STEP: u64 = SECOND;
/// The shortest pass that scores four paired breaths and holds both crossings of `RISE`: 300 s passes in this room had
/// the sweat rate's at the second breath after the step and the flow's at the third.
const WARM_ENDS: u64 = 30 * SECOND;
/// The relative rise of the warm pass over the base pass at which the order is read, stated before any warm run: a
/// hundredth, many times the sweat rate's own drift over a breath at rest (0.42% over the first minute).
const RISE: f64 = 1e-2;

struct SkinBed {
    phase: RowId,
    flow: RowId,
    pressures: [RowId; 2],
    sweat: RowId,
    temperatures: [RowId; 2],
    commands: [RowId; 3],
    effects: [RowId; 2],
    viscosity: RowId,
    debt: RowId,
    resistance: f64,
    tone: f64,
    reference_viscosity: f64,
    share: f64,
    half: f64,
    dilator: f64,
    ln_two: f64,
    width: f64,
    reference: f64,
    zero: f64,
}

#[derive(Clone, Copy)]
struct SkinMoment {
    at: u64,
    phase: f64,
    flow: f64,
    head: f64,
    sweat: f64,
    skin: f64,
    core: f64,
    commands: [f64; 3],
    effects: [f64; 2],
    viscosity: f64,
    debt: f64,
}

impl SkinBed {
    fn of(start: &Start) -> Self {
        let row = |kind: RowKind| {
            (start.body.rows().iter())
                .find(|row| row.kind() == kind)
                .unwrap_or_else(|| panic!("no row {kind:?}"))
                .id()
        };
        let (arteries, bed) = (
            site::<VesselSegment>("systemic arteries"),
            site::<CapillaryBed>("skin bed"),
        );
        let feeder = [
            Binding::Edge {
                from: arteries,
                to: bed,
            },
            Binding::Network(Network::Vascular),
        ];
        let at_bed = [Binding::Site(bed), Binding::Network(Network::Vascular)];
        let number = |name| lead(parameter(start, name));
        let pressure = |site| row(field("CV", "blood pressure", Context::Site(site)));
        let skin = Context::Site(site::<TissueSite>("skin heat site"));
        let effect = |local| {
            row(field(
                Receptor::CARD,
                local,
                Context::Site(site::<Junction>("skin junction")),
            ))
        };
        Self {
            phase: named(start, "NS", "breath phase"),
            flow: row(field(
                "CV",
                "circulation",
                Context::Edge {
                    from: arteries,
                    to: bed,
                },
            )),
            pressures: [pressure(arteries), pressure(bed)],
            sweat: row(field("MT", "sweat rate", Context::Body)),
            temperatures: [
                row(field("MT", "tissue_temperature", skin)),
                row(field("MT", "core_temperature", Context::Body)),
            ],
            commands: ["sudomotor command", "constrictor command", "shiver command"]
                .map(|name| named(start, "NS", name)),
            effects: ["effect acetylcholine", "effect norepinephrine"].map(effect),
            viscosity: row(field("HC", "viscosity", Context::Body)),
            debt: row(field("MT", "oxygen_debt_per_bed", Context::Site(bed))),
            resistance: bound_at(start, "cv.resistance", &feeder),
            tone: bound_at(start, "cv.tone-gain", &feeder),
            reference_viscosity: number("cv.reference-viscosity"),
            share: bound_at(start, "cv.debt-share", &at_bed),
            half: bound_at(start, "cv.debt-half", &at_bed),
            dilator: bound_at(start, "cv.skin-dilator-gain", &at_bed),
            ln_two: number("cv.ln-two"),
            width: bound_at(start, "cv.skin-width", &at_bed),
            reference: number("ns.skin-reference"),
            zero: number("mt.thermal-zero"),
        }
    }
    fn see(&self, session: &Session<'_, Running>) -> SkinMoment {
        let view = session.record().accepted();
        let at = |row: RowId| lead(view.value(row));
        let [arterial, bed] = self.pressures.map(at);
        let [skin, core] = self.temperatures.map(at);
        SkinMoment {
            at: view.time().nanoseconds() - anchor_moment().nanoseconds(),
            phase: at(self.phase),
            flow: at(self.flow),
            head: arterial - bed,
            sweat: at(self.sweat),
            skin,
            core,
            commands: self.commands.map(at),
            effects: self.effects.map(at),
            viscosity: at(self.viscosity),
            debt: at(self.debt),
        }
    }
    fn terms(&self, moment: &SkinMoment) -> [f64; 6] {
        let owed = moment.debt;
        [
            self.resistance,
            1.0 + self.tone * moment.effects[1],
            moment.viscosity / self.reference_viscosity,
            (self.half + (owed - self.share * owed)) / (owed + self.half),
            1.0 + self.dilator * moment.effects[0],
            exp(self.ln_two * (moment.skin - self.reference) / self.width),
        ]
    }
    fn form(&self, moment: &SkinMoment) -> f64 {
        let [base, constrictor, viscous, kept, dilator, warmth] = self.terms(moment);
        base * constrictor * viscous * kept / (dilator * warmth)
    }
}

fn skin_pass(bed: &SkinBed, mut session: Session<'_, Running>, end: u64) -> Vec<SkinMoment> {
    let anchor = anchor_moment().nanoseconds();
    let mut moments = vec![bed.see(&session)];
    while session.record().accepted().time().nanoseconds() < anchor + end {
        let now = session.record().accepted().time().nanoseconds();
        session = until(session, now + 1 - anchor);
        moments.push(bed.see(&session));
    }
    moments
}

struct Breath {
    edges: [usize; 2],
    window: [u64; 2],
    skin: f64,
    core: f64,
    flow: f64,
    head: f64,
    resistance: f64,
    sweat: f64,
    commands: [f64; 3],
    effects: [f64; 2],
    terms: [f64; 6],
}

fn whole_breaths(bed: &SkinBed, moments: &[SkinMoment], from: u64, end: u64) -> Vec<Breath> {
    let edges: Vec<usize> = (1..moments.len())
        .filter(|&at| moments[at].phase < moments[at - 1].phase)
        .filter(|&at| from <= moments[at].at && moments[at].at <= end)
        .collect();
    (edges.windows(2))
        .map(|pair| {
            let span = &moments[pair[0]..=pair[1]];
            let mean = |of: &dyn Fn(&SkinMoment) -> f64| {
                let area: f64 = (span.windows(2))
                    .map(|two| 0.5 * (of(&two[0]) + of(&two[1])) * (two[1].at - two[0].at) as f64)
                    .sum();
                area / (span[span.len() - 1].at - span[0].at) as f64
            };
            Breath {
                edges: [pair[0], pair[1]],
                window: [span[0].at, span[span.len() - 1].at],
                skin: mean(&|moment| moment.skin),
                core: mean(&|moment| moment.core),
                flow: mean(&|moment| moment.flow),
                head: mean(&|moment| moment.head),
                resistance: mean(&|moment| moment.head / moment.flow),
                sweat: mean(&|moment| moment.sweat),
                commands: [0, 1, 2].map(|at| mean(&|moment| moment.commands[at])),
                effects: [0, 1].map(|at| mean(&|moment| moment.effects[at])),
                terms: [0, 1, 2, 3, 4, 5].map(|at| mean(&|moment| bed.terms(moment)[at])),
            }
        })
        .collect()
}

type Quantity = (&'static str, fn(&Breath) -> f64, f64);

fn breath_spread(breaths: &[Breath], of: fn(&Breath) -> f64) -> f64 {
    (breaths.windows(2))
        .map(|pair| (of(&pair[1]) - of(&pair[0])).abs())
        .fold(0.0, larger)
}

struct Pair {
    windows: [[u64; 2]; 2],
    flows: [f64; 2],
}

struct WarmRoom {
    report: String,
    pairs: Vec<Pair>,
    margins: [(&'static str, f64, usize); 4],
    forms: [(u64, f64, f64); 2],
}

fn ratio_line(name: &str, base: &[f64], warm: &[f64]) -> String {
    let ratios: Vec<String> = (base.iter().zip(warm))
        .map(|(base, warm)| format!("{:.6}", warm / base))
        .collect();
    format!("{name} {}", ratios.join(", "))
}

fn warm_room(bed: &SkinBed, base: &[SkinMoment], warm: &[SkinMoment], room: &Weather, end: u64) -> WarmRoom {
    let (before, after) = (
        whole_breaths(bed, base, WARM_STEP, end),
        whole_breaths(bed, warm, WARM_STEP, end),
    );
    let pairs: Vec<(&Breath, &Breath)> = before.iter().zip(&after).collect();
    assert!(!pairs.is_empty(), "no whole breath after the step");
    let s = |ns: u64| ns as f64 / SECOND as f64;
    let mut report = String::new();
    writeln!(
        report,
        "the warm pass: air and radiant {:.2} K from {:.3} s, the rest as the body's room; {} paired breaths by {:.3} s",
        room.air,
        s(WARM_STEP),
        pairs.len(),
        s(end)
    )
    .expect("a string takes it");
    for (index, (base, warm)) in pairs.iter().enumerate() {
        writeln!(
            report,
            "breath {}: base {:.3} s to {:.3} s, warm {:.3} s to {:.3} s; skin {:+.6e} K, flow x{:.6}, sweat rate x{:.6}",
            index + 1,
            s(base.window[0]),
            s(base.window[1]),
            s(warm.window[0]),
            s(warm.window[1]),
            warm.skin - base.skin,
            warm.flow / base.flow,
            warm.sweat / base.sweat
        )
        .expect("a string takes it");
    }
    let quantities: [Quantity; 4] = [
        ("the skin's temperature", |breath| breath.skin, 1.0),
        ("the feeder's resistance", |breath| breath.resistance, -1.0),
        ("the skin bed's flow", |breath| breath.flow, 1.0),
        ("the sweat rate", |breath| breath.sweat, 1.0),
    ];
    let margins = quantities.map(|(name, of, sign)| {
        let spread = breath_spread(&before, of);
        let (least, at) = (pairs.iter().enumerate())
            .map(|(index, (base, warm))| (sign * (of(warm) - of(base)) / spread, index + 1))
            .fold(
                (f64::INFINITY, 0),
                |least, next| if next.0 < least.0 { next } else { least },
            );
        writeln!(
            report,
            "{name}: the base pass's spread {spread:.6e}, the least margin over it {least:.3} at breath {at}"
        )
        .expect("a string takes it");
        (name, least, at)
    });
    let edge = |at: usize| (warm[at].at, warm[at].head / warm[at].flow, bed.form(&warm[at]));
    let forms = [edge(after[0].edges[0]), edge(after[after.len() - 1].edges[1])];
    for (at, resistance, form) in forms {
        writeln!(
            report,
            "the warm pass's feeder at {:.3} s: resistance {resistance:.6e}, its form {form:.6e}",
            s(at)
        )
        .expect("a string takes it");
    }
    let first =
        |of: fn(&Breath) -> f64| (pairs.iter()).position(|(base, warm)| of(warm) / of(base) > 1.0 + RISE);
    let (flow, sweat) = (first(|breath| breath.flow), first(|breath| breath.sweat));
    let mut stated: Vec<usize> = [Some(0), flow, sweat, Some(pairs.len() - 1)]
        .into_iter()
        .flatten()
        .collect();
    stated.sort_unstable();
    stated.dedup();
    for at in stated {
        let (base, warm) = pairs[at];
        writeln!(report, "at breath {}, warm over base:", at + 1).expect("a string takes it");
        let terms =
            "the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth)";
        writeln!(report, "  {}", ratio_line(terms, &base.terms, &warm.terms)).expect("a string takes it");
        let rest = [base.head, base.flow, base.sweat];
        let line = ratio_line(
            "head, flow and sweat rate",
            &rest,
            &[warm.head, warm.flow, warm.sweat],
        );
        writeln!(report, "  {line}").expect("a string takes it");
        for (pass, breath) in [("base", base), ("warm", warm)] {
            writeln!(
                report,
                "  {pass}: skin {:.6}, core {:.6} degrees above the thermal zero; sudomotor {:.6e}, constrictor \
                 {:.6e}, shiver {:.6e}; acetylcholine effect {:.6e}, norepinephrine effect {:.6e}",
                breath.skin - bed.zero,
                breath.core - bed.zero,
                breath.commands[0],
                breath.commands[1],
                breath.commands[2],
                breath.effects[0],
                breath.effects[1]
            )
            .expect("a string takes it");
        }
    }
    let crossing = |at: Option<usize>| {
        at.map_or("never by the pass's end".to_string(), |at| {
            format!("at breath {}", at + 1)
        })
    };
    writeln!(
        report,
        "the order: the flow first passes a rise of {RISE:e} {}, the sweat rate {}",
        crossing(flow),
        crossing(sweat)
    )
    .expect("a string takes it");
    let pairs = (pairs.iter())
        .map(|(base, warm)| Pair {
            windows: [base.window, warm.window],
            flows: [base.flow, warm.flow],
        })
        .collect();
    WarmRoom {
        report,
        pairs,
        margins,
        forms,
    }
}

/// Ticket 12's third box on the whole body: the skin's vessels in a warm room, against the sweat (record 0011's "the
/// skin's vessels changing before sweat starts in a warm room"). Whole breaths from the step on are paired by their
/// ordinal, each pair's two windows agreeing at both edges within a millisecond. The bed's flow is held by direction
/// alone: it pulses with each beat, so its mean over a breath carries the beat's phase at the window's edges, which
/// pairing cancels only while the two windows coincide, and over 300 s the base pass's breath means moved 3.4% between
/// neighbours, a spread the first breath's rise stays under. Evaporation's forcing is keyed by simulated time, so both
/// passes see one factor at one instant, and pairing fixes its realization without taking it out of the difference:
/// evaporation carries the factor times the wettedness times the evaporative capacity, and the capacity differs between
/// the rooms. The warm pass is not certified here: the body's policy is sized on the reference run.
#[test]
fn in_a_warm_room_the_skin_warms_its_feeder_opens_and_its_bed_takes_more_blood_and_sweats_more_than_in_the_bodys_room()
 {
    let start = Start::admitted();
    let bed = SkinBed::of(&start);
    let base = {
        let links = MemoryStore::default();
        skin_pass(&bed, start.session_in(&links), WARM_ENDS)
    };
    let warm = {
        let links = MemoryStore::default();
        let mut session = start.session_in(&links);
        let named = Digest::of_canonical(&WARM_STEP.to_be_bytes());
        let input = AuthorizedInput::from_command_receipt(named, weather(WARM_STEP, &WARM_ROOM));
        session.enqueue(input).expect("enqueued");
        skin_pass(&bed, session, WARM_ENDS)
    };
    let shown = warm_room(&bed, &base, &warm, &WARM_ROOM, WARM_ENDS);
    for (index, pair) in shown.pairs.iter().enumerate() {
        let [[base_from, base_to], [warm_from, warm_to]] = pair.windows;
        assert!(
            base_from.abs_diff(warm_from) <= MILLISECOND && base_to.abs_diff(warm_to) <= MILLISECOND,
            "paired breath {}: the base pass's window {base_from} ns to {base_to} ns, the warm pass's {warm_from} ns to \
             {warm_to} ns",
            index + 1
        );
    }
    for ((name, least, at), box_part) in shown.margins.into_iter().zip(["i", "ii", "iii", "iv"]) {
        if box_part == "iii" {
            for (index, pair) in shown.pairs.iter().enumerate() {
                let [base, warm] = pair.flows;
                assert!(
                    warm > base,
                    "(iii) warm against base: {name} at paired breath {} is {warm:e} against {base:e}\n{}",
                    index + 1,
                    shown.report
                );
            }
        } else {
            assert!(
                least > 1.0,
                "({box_part}) warm against base: {name} moves by {least:.3} of the base pass's spread at paired \
                 breath {at}\n{}",
                shown.report
            );
        }
    }
    for (at, resistance, form) in shown.forms {
        assert!(
            (resistance - form).abs() <= 1e-6 * form,
            "(ii) the warm pass's feeder at {at} ns has a resistance of {resistance:e}, its form {form:e}"
        );
    }
    expect![[r#"
        the warm pass: air and radiant 303.15 K from 1.000 s, the rest as the body's room; 4 paired breaths by 30.000 s
        breath 1: base 5.000 s to 10.000 s, warm 5.000 s to 10.000 s; skin +2.501331e-2 K, flow x1.004188, sweat rate x1.007104
        breath 2: base 10.000 s to 15.000 s, warm 10.000 s to 15.000 s; skin +4.404240e-2 K, flow x1.007449, sweat rate x1.012979
        breath 3: base 15.000 s to 20.000 s, warm 15.000 s to 20.001 s; skin +6.288431e-2 K, flow x1.010690, sweat rate x1.018844
        breath 4: base 20.000 s to 25.001 s, warm 20.001 s to 25.001 s; skin +8.154053e-2 K, flow x1.013920, sweat rate x1.024697
        the skin's temperature: the base pass's spread 1.287628e-3, the least margin over it 19.426 at breath 1
        the feeder's resistance: the base pass's spread 7.369667e-7, the least margin over it 5.961 at breath 1
        the skin bed's flow: the base pass's spread 2.441124e1, the least margin over it 15.882 at breath 1
        the sweat rate: the base pass's spread 2.434419e-2, the least margin over it 18.099 at breath 1
        the warm pass's feeder at 5.000 s: resistance 9.437887e-4, its form 9.437887e-4
        the warm pass's feeder at 25.001 s: resistance 9.360320e-4, its form 9.360320e-4
        at breath 1, warm over base:
          the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) 1.000000, 1.000005, 1.000000, 1.000000, 1.000294, 1.004344
          head, flow and sweat rate 0.999589, 1.004188, 1.007104
          base: skin 32.990059, core 36.989501 degrees above the thermal zero; sudomotor 3.339416e-3, constrictor 4.116372e-3, shiver 2.261469e-3; acetylcholine effect 1.331037e-2, norepinephrine effect 4.241522e-1
          warm: skin 33.015073, core 36.989505 degrees above the thermal zero; sudomotor 3.350582e-3, constrictor 4.074686e-3, shiver 2.248769e-3; acetylcholine effect 1.334694e-2, norepinephrine effect 4.241552e-1
        at breath 2, warm over base:
          the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) 1.000000, 0.999998, 1.000000, 1.000000, 1.000564, 1.007662
          head, flow and sweat rate 0.999259, 1.007449, 1.012979
          base: skin 32.988816, core 36.989500 degrees above the thermal zero; sudomotor 3.338862e-3, constrictor 4.118470e-3, shiver 2.262105e-3; acetylcholine effect 1.330820e-2, norepinephrine effect 4.244729e-1
          warm: skin 33.032858, core 36.989513 degrees above the thermal zero; sudomotor 3.358590e-3, constrictor 4.045505e-3, shiver 2.239812e-3; acetylcholine effect 1.337842e-2, norepinephrine effect 4.244717e-1
        at breath 3, warm over base:
          the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) 1.000000, 0.999996, 1.000000, 1.000000, 1.000834, 1.010957
          head, flow and sweat rate 0.998935, 1.010690, 1.018844
          base: skin 32.987551, core 36.989499 degrees above the thermal zero; sudomotor 3.338297e-3, constrictor 4.120608e-3, shiver 2.262753e-3; acetylcholine effect 1.330599e-2, norepinephrine effect 4.244164e-1
          warm: skin 33.050435, core 36.989526 degrees above the thermal zero; sudomotor 3.366561e-3, constrictor 4.017042e-3, shiver 2.231020e-3; acetylcholine effect 1.340979e-2, norepinephrine effect 4.244139e-1
        at breath 4, warm over base:
          the form's terms (base resistance, constrictor, viscosity, debt's share, dilator, warmth) 1.000000, 0.999985, 1.000001, 1.000000, 1.001103, 1.014231
          head, flow and sweat rate 0.998616, 1.013920, 1.024697
          base: skin 32.986263, core 36.989498 degrees above the thermal zero; sudomotor 3.337720e-3, constrictor 4.122789e-3, shiver 2.263414e-3; acetylcholine effect 1.330373e-2, norepinephrine effect 4.244111e-1
          warm: skin 33.067804, core 36.989543 degrees above the thermal zero; sudomotor 3.374496e-3, constrictor 3.989275e-3, shiver 2.222391e-3; acetylcholine effect 1.344102e-2, norepinephrine effect 4.244020e-1
        the order: the flow first passes a rise of 1e-2 at breath 3, the sweat rate at breath 2
    "#]].assert_eq(&shown.report);
}

fn airway_boundary_column(body: &CompiledBody, species: Species, sign: f64) -> ColumnId {
    (every_column(body).into_iter())
        .find(|&column| {
            body.columns()[column.index()].terms().len() == 1
                && count(body, column, |site, sp, space| {
                    site.key() == "conducting airway" && sp == species && space == Space::Gas
                }) == sign
        })
        .unwrap_or_else(|| panic!("no boundary column {species:?} {sign}"))
}

fn airway_net_exchange(session: &Session<'_, Running>, columns: &[ColumnId; 5]) -> [f64; 3] {
    let Some(head) = session.conservation().head() else {
        return [0.0; 3];
    };
    let net = |column: ColumnId| {
        let (forward, reverse) = head.exchange(column);
        let reached = |curve: Curve<'_>| lead(curve.on(head.interval()).expect("inside")[1]);
        reached(forward) - reached(reverse)
    };
    let [o_in, o_out, c_in, c_out, w_out] = columns.map(net);
    [c_out - c_in, o_in - o_out, w_out]
}

fn airway_exchange_columns(body: &CompiledBody) -> [ColumnId; 5] {
    [
        airway_boundary_column(body, Species::Oxygen, 1.0),
        airway_boundary_column(body, Species::Oxygen, -1.0),
        airway_boundary_column(body, Species::CarbonDioxide, 1.0),
        airway_boundary_column(body, Species::CarbonDioxide, -1.0),
        airway_boundary_column(body, Species::Water, -1.0),
    ]
}

/// Comparing the held-gain tidal body to the rest-only body keeps both at zero chemoreflex gain so the check isolates
/// tidal breathing against rest. Over five whole held breaths (30 s to 55 s) versus rest (5 s to 60 s) at a 10 ms step,
/// carbon dioxide and oxygen agree within 2% and water within 0.5%; the ~0.034% alveolar CO2 drift across those five
/// held breaths sits far below the 2% box tolerance.
#[test]
fn the_tidal_breath_exchanges_with_the_rest_only_body_within_its_bounds() {
    let held = Start::held();
    let held_columns = airway_exchange_columns(&held.body);
    let held_phase = named(&held, "NS", "breath phase");
    let held_scale = Chemoreflex::of(&held).scale;
    let held_rest_scale = parameter(&held, "ns.drive-scale-rest").bits();
    let mut held_session = held.session();
    let mut prev_phase = lead(held_session.record().accepted().value(held_phase));
    let mut edges: Vec<(f64, [f64; 3])> = Vec::new();
    let end_held = anchor_moment().nanoseconds() + 56 * SECOND;
    while held_session.record().accepted().time().nanoseconds() < end_held {
        let before = held_session.record().accepted().time().nanoseconds();
        held_session = until(held_session, before + 1 - anchor_moment().nanoseconds());
        let view = held_session.record().accepted();
        assert_eq!(
            view.value(held_scale).bits(),
            held_rest_scale,
            "held drive scale left rest"
        );
        let phase = lead(view.value(held_phase));
        if phase < prev_phase {
            let at = (view.time().nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64;
            edges.push((at, airway_net_exchange(&held_session, &held_columns)));
        }
        prev_phase = phase;
    }
    let window: Vec<(f64, [f64; 3])> = edges
        .into_iter()
        .filter(|(at, _)| *at >= 30.0 && *at <= 55.01)
        .collect();
    assert_eq!(
        window.len(),
        6,
        "expected 5 whole held breaths (6 edges) in 30..=55.01 s"
    );
    let (h_from, h_to) = (window[0], window[window.len() - 1]);
    let held_span = h_to.0 - h_from.0;
    let held_rates = [0, 1, 2].map(|i| (h_to.1[i] - h_from.1[i]) / held_span);
    drop(held_session);

    let rest = Start::breath_at_rest();
    let rest_columns = airway_exchange_columns(&rest.body);
    let rest_phase = named(&rest, "NS", "breath phase");
    let rest_scale = Chemoreflex::of(&rest).scale;
    let rest_unit = parameter(&rest, "ns.drive-scale-rest").bits();
    let mut rest_session = rest.session();
    let mut mark_5 = None;
    let mut mark_60 = None;
    let end_rest = anchor_moment().nanoseconds() + 60 * SECOND;
    while rest_session.record().accepted().time().nanoseconds() < end_rest {
        let before = rest_session.record().accepted().time().nanoseconds();
        rest_session = until(rest_session, before + 1 - anchor_moment().nanoseconds());
        let view = rest_session.record().accepted();
        assert_eq!(
            view.value(rest_scale).bits(),
            rest_unit,
            "rest drive scale left unity"
        );
        assert_eq!(lead(view.value(rest_phase)), 0.0, "rest breath phase left zero");
        let at = (view.time().nanoseconds() - anchor_moment().nanoseconds()) as f64 / SECOND as f64;
        if mark_5.is_none() && at >= 5.0 {
            mark_5 = Some((at, airway_net_exchange(&rest_session, &rest_columns)));
        }
        if mark_60.is_none() && at >= 60.0 {
            mark_60 = Some((at, airway_net_exchange(&rest_session, &rest_columns)));
        }
    }
    let (r_from, r_to) = (mark_5.expect("5 s mark"), mark_60.expect("60 s mark"));
    let rest_span = r_to.0 - r_from.0;
    let rest_rates = [0, 1, 2].map(|i| (r_to.1[i] - r_from.1[i]) / rest_span);

    let limits = [("CO2", 0.02), ("O2", 0.02), ("H2O", 0.005)];
    for (i, (label, limit)) in limits.into_iter().enumerate() {
        let rel = (held_rates[i] - rest_rates[i]) / rest_rates[i];
        assert!(
            rel.abs() <= limit,
            "{label}: tidal rate {:.6} vs rest {:.6} ({:+.3}% exceeds {:.1}%)",
            held_rates[i],
            rest_rates[i],
            100.0 * rel,
            100.0 * limit
        );
    }
}
