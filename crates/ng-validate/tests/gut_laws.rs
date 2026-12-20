use core::cell::RefCell;
use core::f64::consts::LN_2;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "gut laws fixture: synthetic";
const STOMACH: &str = "stomach";
const INTESTINE: &str = "small intestine";
const GUT: &str = "gut bed";
const GUT_WATER: &str = "gut water";

const MEAL: [Species; 12] = [
    Species::Water,
    Species::Sodium,
    Species::Potassium,
    Species::Chloride,
    Species::Glucose,
    Species::Triglyceride,
    Species::AminoAcids,
    Species::DietBase,
    Species::Calcium,
    Species::Phosphate,
    Species::Magnesium,
    Species::Iron,
];
const WATER: usize = 0;
const SODIUM: usize = 1;
const POTASSIUM: usize = 2;
const CHLORIDE: usize = 3;
const GLUCOSE: usize = 4;
const FAT: usize = 5;
const AMINO: usize = 6;
const EMPTIED: [usize; 4] = [WATER, GLUCOSE, FAT, AMINO];
const SALTS: [Species; 3] = [Species::Sodium, Species::Potassium, Species::Chloride];

const REFLECTION: [(&str, Species, f64); 9] = [
    ("gi.reflection-sodium", Species::Sodium, 0.55),
    ("gi.reflection-potassium", Species::Potassium, 0.65),
    ("gi.reflection-chloride", Species::Chloride, 0.45),
    ("gi.reflection-glucose", Species::Glucose, 0.85),
    ("gi.reflection-amino-acids", Species::AminoAcids, 0.8),
    ("gi.reflection-diet-base", Species::DietBase, 0.35),
    ("gi.reflection-calcium", Species::Calcium, 0.7),
    ("gi.reflection-phosphate", Species::Phosphate, 0.6),
    ("gi.reflection-magnesium", Species::Magnesium, 0.72),
];
const REFERENCE_WATER: f64 = 64.0;
const FILTRATION: f64 = 2.5;
const DRAG_SODIUM: f64 = 0.375;
const DRAG_POTASSIUM: f64 = 0.3;
const SODIUM_CARRIER: [f64; 2] = [1.25, 0.07];
const GLUCOSE_CARRIER: [f64; 2] = [0.9, 0.011];
const AMINO_CARRIER: [f64; 2] = [0.4, 0.023];
const PER_GLUCOSE: f64 = 2.0;
const CHLORIDE_CLEARANCE: f64 = 0.75;
const CHLORIDE_HALF: f64 = 0.0005;
const SODIUM_GATE_HALF: f64 = 0.0008;
const DRAG_WIDTH: f64 = 0.004;
const CHYLE: f64 = 0.0013;
const A: f64 = 10.0;
const B: f64 = 9.0;
const HALF: f64 = 0.5;
const EMPTYING_VOLUME: f64 = 25.0;
const DENSITY: f64 = 1.75;
const ENERGY: [f64; 3] = [1.5, 6.5, 2.25];
const UNABSORBED: [f64; 3] = [0.04, 0.06, 0.15];

const STOMACH_AMOUNTS: [f64; 12] = [300.0, 40.0, 6.0, 35.0, 20.0, 9.0, 12.0, 3.0, 2.0, 1.5, 0.8, 0.05];
const INTESTINE_AMOUNTS: [f64; 12] = [192.0, 30.0, 4.0, 26.0, 6.0, 5.0, 3.0, 0.8, 0.5, 0.6, 0.2, 0.03];
const PLASMA_AMOUNTS: [f64; 10] = [100.0, 14.0, 0.45, 10.5, 0.55, 0.35, 2.5, 0.24, 0.12, 0.09];
const INTERSTITIAL_WATER: f64 = 50.0;
const BED_FAT: f64 = 2.0;

type Gi = Gastrointestinal;
type Lag = Quotient<Dimensionless, Rate<Dimensionless>>;
type Rates<'r> = &'r mut dyn FnMut(&[f64]) -> Vec<f64>;

macro_rules! carry_lumen {
    ($sc:expr, $($t:ty),+) => { $( $sc.carry::<$t, Alimentary>(Space::Lumen); )+ };
}
macro_rules! plasma_pools {
    ($sc:expr, $g:expr, $($t:ty),+) => { $( $sc.pool::<$t>($g, Space::Plasma)?; )+ };
}

fn compiled() -> Result<CompiledBody, AdmissionError> {
    let at = || -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    };
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?).id();
    let stomach = map.site::<VesselSegment>(STOMACH, at()?).id();
    let intestine = map.site::<VesselSegment>(INTESTINE, at()?).id();
    let bed = map.site::<CapillaryBed>(GUT, at()?);
    let (gut, vessel) = (bed.id(), map.site::<VesselSegment>("vessel", at()?).id());
    map.serves(&bed, Tissue::Gut);
    for site in [stomach, intestine, gut, vessel] {
        map.contain(root, site);
    }
    for (net, f, t) in [
        (Network::Gut, stomach, intestine),
        (Network::Gut, intestine, gut),
        (Network::Vascular, vessel, gut),
        (Network::Vascular, gut, vessel),
    ] {
        map.connect(net, f, t);
    }
    let mut sc = Schema::new(map.finish()?)?;
    sc.leave_out(Space::Cells, "one gut bed's plasma and interstitium");
    sc.partial_volume(Measure::new(1.0)?)?;
    carry_lumen!(
        sc,
        Sodium,
        Potassium,
        Chloride,
        Glucose,
        Triglyceride,
        AminoAcids,
        DietBase,
        Calcium,
        Phosphate,
        Magnesium,
        Iron
    );
    plasma_pools!(
        sc,
        gut,
        Sodium,
        Potassium,
        Chloride,
        Glucose,
        AminoAcids,
        DietBase,
        Calcium,
        Phosphate,
        Magnesium,
        Triglyceride
    );
    sc.pool::<Triglyceride>(gut, Space::Interstitium)?;
    sc.boundary::<Water>(GUT_WATER, BoundaryDirection::IntoBody, stomach, Space::Lumen)?;
    sc.process::<Feces<Water>>(intestine, Space::Lumen)?;
    sc.process::<Feces<Sodium>>(intestine, Space::Lumen)?;
    sc.process::<Feces<Potassium>>(intestine, Space::Lumen)?;
    sc.process::<Feces<Chloride>>(intestine, Space::Lumen)?;
    assemble(sc, |mut body| {
        let held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, Blood>(Space::Lumen);
        let held_bc = body.hold(held)?.parts().0.finish();
        body.add(held_bc);

        let (mut laws, ports) = body.boundary()?.parts();
        let BoundaryRoute { route, drive } = ports.route::<Water>(GUT_WATER)?;
        let cls = RateClass::new(RateBand::Minutes, 60 * SECOND)?;
        let rate = laws.kernel(|mut k| {
            let meal = k.read(&drive);
            k.finish(meal, laws.every_mode(), cls)
        });
        laws.transfer(Transfer::new(&route, rate));
        body.add(laws.finish());

        let held = HeldDeclaration::<Gi>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, CapillaryBed>(Space::Interstitium)
            .pool::<Triglyceride, CapillaryBed>(Space::Plasma)
            .pool::<DietBase, CapillaryBed>(Space::Plasma)
            .pool::<Calcium, CapillaryBed>(Space::Plasma)
            .pool::<Phosphate, CapillaryBed>(Space::Plasma)
            .pool::<Magnesium, CapillaryBed>(Space::Plasma);
        let mut held = body.hold(held)?;
        let st_r = held.stand_ins().1.route::<Water>(GUT_WATER)?.route;
        let (mut laws, ports) = body.gastrointestinal(Some(held))?.parts();
        ng_gastrointestinal::declare(&mut laws, &ports, &st_r)?;
        body.add(laws.finish());
        body.compile()
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pool {
    Stomach,
    Intestine,
    Plasma,
    Interstitium,
}

fn pool_of(site: SiteId, space: Space) -> Option<Pool> {
    match (site.key(), space) {
        (STOMACH, Space::Lumen) => Some(Pool::Stomach),
        (INTESTINE, Space::Lumen) => Some(Pool::Intestine),
        (GUT, Space::Plasma) => Some(Pool::Plasma),
        (GUT, Space::Interstitium) => Some(Pool::Interstitium),
        _ => None,
    }
}

fn slot(sp: Species) -> usize {
    MEAL.iter().position(|&k| k == sp).unwrap()
}
fn osmotic(sp: Species) -> usize {
    REFLECTION.iter().position(|&(_, k, _)| k == sp).unwrap()
}

#[derive(Clone, Copy)]
struct Point {
    stomach: [f64; 12],
    intestine: [f64; 12],
    plasma: [f64; 10],
}
impl Point {
    fn base() -> Self {
        Self {
            stomach: STOMACH_AMOUNTS,
            intestine: INTESTINE_AMOUNTS,
            plasma: PLASMA_AMOUNTS,
        }
    }
    fn paired() -> Self {
        let mut p = Self::base();
        for (i, v) in [
            (WATER, 192.0),
            (SODIUM, 96.0),
            (POTASSIUM, 32.0),
            (CHLORIDE, 128.0),
        ] {
            p.intestine[i] = v;
        }
        p
    }
    fn dilute() -> Self {
        let mut p = Self::base();
        for a in &mut p.intestine[SODIUM..] {
            *a *= 0.4;
        }
        p
    }
    fn amount(&self, pool: Pool, sp: Species) -> f64 {
        match (pool, sp) {
            (Pool::Stomach, _) => self.stomach[slot(sp)],
            (Pool::Intestine, _) => self.intestine[slot(sp)],
            (Pool::Plasma, Species::Water) => self.plasma[0],
            (Pool::Plasma, Species::Triglyceride) => BED_FAT,
            (Pool::Plasma, _) => self.plasma[1 + osmotic(sp)],
            (Pool::Interstitium, Species::Water) => INTERSTITIAL_WATER,
            (Pool::Interstitium, _) => BED_FAT,
        }
    }
}

struct Layout(Vec<Option<(Pool, Species)>>);
impl Layout {
    fn of(body: &CompiledBody) -> Self {
        Self(
            body.rows()
                .iter()
                .map(|r| match r.kind() {
                    RowKind::Amount { site, species, space } => pool_of(site, space).map(|p| (p, species)),
                    _ => None,
                })
                .collect(),
        )
    }
    fn unknowns(&self, pt: &Point) -> Vec<f64> {
        self.0
            .iter()
            .map(|at| at.map_or(0.0, |(p, sp)| pt.amount(p, sp)))
            .collect()
    }
    fn rate(&self, rs: &[f64], pool: Pool, sp: Species) -> f64 {
        rs[self.0.iter().position(|&at| at == Some((pool, sp))).unwrap()]
    }
    fn leaving(&self, rs: &[f64], sp: Species) -> f64 {
        -self
            .0
            .iter()
            .zip(rs)
            .filter(|(at, _)| at.is_some_and(|(_, k)| k == sp))
            .map(|(_, r)| r)
            .sum::<f64>()
    }
    fn gross(&self, rs: &[f64], sp: Species) -> f64 {
        self.0
            .iter()
            .zip(rs)
            .filter(|(at, _)| at.is_some_and(|(_, k)| k == sp))
            .map(|(_, r)| r.abs())
            .sum()
    }
}

fn set<U: Dimension>(
    p: &mut ParameterPacket<SyntheticFixture>,
    s: &mut Vec<f64>,
    k: &'static str,
    v: f64,
) -> Result<(), AdmissionError> {
    s.push(v);
    p.synthetic(ParameterKey::new(k), Binding::Body, Measure::<U>::new(v)?, NOTE)
}

fn packet(
    body: &CompiledBody,
    ov: &[(&str, f64)],
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let (mut p, mut s) = (ParameterPacket::new(), Vec::new());
    let val = |k: &str, d: f64| ov.iter().find(|&&(n, _)| n == k).map_or(d, |&(_, v)| v);
    for (k, _, sig) in REFLECTION {
        set::<Dimensionless>(&mut p, &mut s, k, sig)?;
    }
    set::<Water>(&mut p, &mut s, "gi.reference-water", REFERENCE_WATER)?;
    set::<Quotient<Rate<Water>, Concentration<Osmoles>>>(&mut p, &mut s, "gi.filtration", FILTRATION)?;
    for (k, sh) in [
        ("gi.drag-sodium", DRAG_SODIUM),
        ("gi.drag-potassium", DRAG_POTASSIUM),
    ] {
        set::<Dimensionless>(&mut p, &mut s, k, val(k, sh))?;
    }
    set::<Rate<Sodium>>(
        &mut p,
        &mut s,
        "gi.sodium-carrier-most",
        val("gi.sodium-carrier-most", SODIUM_CARRIER[0]),
    )?;
    set::<Quotient<Sodium, Water>>(&mut p, &mut s, "gi.sodium-carrier-half", SODIUM_CARRIER[1])?;
    set::<Quotient<Sodium, Glucose>>(&mut p, &mut s, "gi.sodium-per-glucose", PER_GLUCOSE)?;
    set::<Rate<Water>>(&mut p, &mut s, "gi.chloride-clearance", CHLORIDE_CLEARANCE)?;
    set::<Quotient<Chloride, Water>>(
        &mut p,
        &mut s,
        "gi.chloride-half",
        val("gi.chloride-half", CHLORIDE_HALF),
    )?;
    set::<Rate<Water>>(&mut p, &mut s, "gi.drag-width", val("gi.drag-width", DRAG_WIDTH))?;
    set::<Rate<Glucose>>(&mut p, &mut s, "gi.glucose-carrier-most", GLUCOSE_CARRIER[0])?;
    set::<Quotient<Glucose, Water>>(&mut p, &mut s, "gi.glucose-carrier-half", GLUCOSE_CARRIER[1])?;
    set::<Quotient<Sodium, Water>>(
        &mut p,
        &mut s,
        "gi.glucose-carrier-sodium-half",
        val("gi.glucose-carrier-sodium-half", SODIUM_GATE_HALF),
    )?;
    set::<Rate<AminoAcids>>(&mut p, &mut s, "gi.amino-acid-carrier-most", AMINO_CARRIER[0])?;
    set::<Quotient<AminoAcids, Water>>(&mut p, &mut s, "gi.amino-acid-carrier-half", AMINO_CARRIER[1])?;
    set::<Rate<Dimensionless>>(&mut p, &mut s, "gi.chyle-rate", CHYLE)?;
    set::<Quotient<Lag, Volume>>(&mut p, &mut s, "gi.emptying-a", A)?;
    set::<Quotient<Lag, Volume>>(&mut p, &mut s, "gi.emptying-b", B)?;
    set::<Dimensionless>(&mut p, &mut s, "gi.emptying-half", HALF)?;
    set::<Volume>(&mut p, &mut s, "gi.emptying-volume", EMPTYING_VOLUME)?;
    set::<Quotient<Energy, Volume>>(&mut p, &mut s, "gi.emptying-density", DENSITY)?;
    set::<Quotient<Energy, Glucose>>(&mut p, &mut s, "gi.energy-glucose", ENERGY[0])?;
    set::<Quotient<Energy, Triglyceride>>(&mut p, &mut s, "gi.energy-triglyceride", ENERGY[1])?;
    set::<Quotient<Energy, AminoAcids>>(&mut p, &mut s, "gi.energy-amino-acids", ENERGY[2])?;
    for (k, sh) in [
        ("gi.unabsorbed-water", UNABSORBED[0]),
        ("gi.unabsorbed-sodium", UNABSORBED[1]),
        ("gi.unabsorbed-potassium", UNABSORBED[2]),
    ] {
        set::<Dimensionless>(&mut p, &mut s, k, val(k, sh))?;
    }
    for (at, v) in s.iter().enumerate() {
        assert!(!s[at + 1..].contains(v), "the packet states {v} twice");
    }
    let st = Point::base();
    p.start_rest(
        body,
        |kind| match kind {
            RowKind::Amount { site, species, space } => {
                pool_of(site, space).map_or(0.0, |pl| st.amount(pl, species))
            }
            _ => 0.0,
        },
        NOTE,
    )?;
    p.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(p)
}

struct Probe<F, T> {
    inner: ReferenceIntegrator,
    read: RefCell<Option<F>>,
    out: RefCell<Option<T>>,
}
impl<F: FnOnce(Rates<'_>) -> T, T> CoupledSolver for Probe<F, T> {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if let Some(f) = self.read.borrow_mut().take() {
            let start = ticket.at(0)?;
            let mut rates = |amounts: &[f64]| {
                let mut ws = problem.workspace();
                ws.unknowns_mut().copy_from_slice(amounts);
                problem
                    .evaluate(&ws.point(start))
                    .unwrap()
                    .residuals()
                    .iter()
                    .map(|r| -r)
                    .collect()
            };
            *self.out.borrow_mut() = Some(f(&mut rates));
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

fn read<T>(ov: &[(&str, f64)], f: impl FnOnce(&Layout, Rates<'_>) -> T) -> Result<T, InitializationFailure> {
    let body = compiled()?;
    let layout = Layout::of(&body);
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        read: RefCell::new(Some(move |rs: Rates<'_>| f(&layout, rs))),
        out: RefCell::new(None),
    };
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let s = admit_solved(
        &body,
        packet(&body, ov)?,
        BoundaryPort::new(Vec::new())?,
        &probe,
        &lens,
        &store,
    )?;
    drop(s.session.step());
    Ok(probe.out.into_inner().unwrap())
}

fn close(what: &str, got: f64, want: f64) {
    assert!(
        (got - want).abs() <= 1e-12 * want.abs(),
        "{what}: {got} against {want}"
    );
}

fn emptied(st: &[f64; 12], at: usize) -> f64 {
    let held = EMPTYING_VOLUME + st[WATER];
    let e = ENERGY[0] * st[GLUCOSE] + ENERGY[1] * st[FAT] + ENERGY[2] * st[AMINO];
    HALF * st[at] / ((A - B * exp(-(e / (DENSITY * held)))) * held)
}

fn divisor(pt: &Point) -> f64 {
    pt.intestine[WATER] + REFERENCE_WATER
}
fn wetted(pt: &Point) -> f64 {
    pt.intestine[WATER] / divisor(pt)
}
fn osmoles(lumen: &[f64; 12]) -> f64 {
    REFLECTION.iter().map(|&(_, sp, s)| s * lumen[slot(sp)]).sum()
}
fn water(pt: &Point) -> f64 {
    let pl = REFLECTION
        .iter()
        .enumerate()
        .map(|(i, &(_, _, s))| s * pt.plasma[1 + i])
        .sum::<f64>()
        / pt.plasma[0];
    FILTRATION * (wetted(pt) * pl - osmoles(&pt.intestine) / divisor(pt))
}
fn gated(amt: f64, w: f64, h: f64) -> f64 {
    amt / (h * w + amt)
}
fn plasma(pt: &Point, sp: Species) -> f64 {
    pt.plasma[1 + osmotic(sp)]
}
fn drag(pt: &Point, sh: f64, at: usize) -> f64 {
    let fl = water(pt);
    let abs = 0.5 * (fl + (fl * fl + DRAG_WIDTH * DRAG_WIDTH).sqrt());
    let up = plasma(pt, MEAL[at]) / pt.plasma[0];
    sh * (abs * pt.intestine[at] / divisor(pt) + (fl - abs) * up)
}
fn carrier(pt: &Point, [most, h]: [f64; 2], at: usize) -> f64 {
    let a = pt.intestine[at];
    wetted(pt) * most * a / (h * divisor(pt) + a)
}
fn glucose(pt: &Point) -> f64 {
    carrier(pt, GLUCOSE_CARRIER, GLUCOSE) * gated(pt.intestine[SODIUM], divisor(pt), SODIUM_GATE_HALF)
}
fn sodium(pt: &Point, sh: f64) -> f64 {
    drag(pt, sh, SODIUM) + PER_GLUCOSE * glucose(pt) + carrier(pt, SODIUM_CARRIER, SODIUM)
}
fn potassium(pt: &Point) -> f64 {
    drag(pt, DRAG_POTASSIUM, POTASSIUM)
}
fn unpaired(pt: &Point) -> f64 {
    let l = &pt.intestine;
    CHLORIDE_CLEARANCE * (l[CHLORIDE] - l[SODIUM] - l[POTASSIUM]) / divisor(pt)
}
fn lumen_chloride(pt: &Point) -> f64 {
    gated(pt.intestine[CHLORIDE], divisor(pt), CHLORIDE_HALF)
}
fn chloride_gates(pt: &Point) -> f64 {
    lumen_chloride(pt) * gated(plasma(pt, Species::Chloride), pt.plasma[0], CHLORIDE_HALF)
}

fn rk4(sl: &mut impl FnMut([f64; 4]) -> [f64; 4], y: [f64; 4], h: f64) -> [f64; 4] {
    let al = |k: [f64; 4], by: f64| -> [f64; 4] { core::array::from_fn(|i| y[i] + by * k[i]) };
    let k1 = sl(y);
    let k2 = sl(al(k1, h / 2.0));
    let k3 = sl(al(k2, h / 2.0));
    let k4 = sl(al(k3, h));
    core::array::from_fn(|i| y[i] + h / 6.0 * (k1[i] + 2.0 * k2[i] + 2.0 * k3[i] + k4[i]))
}

fn half_time(layout: &Layout, rates: Rates<'_>, start: [f64; 4]) -> f64 {
    let mut sl = |y: [f64; 4]| {
        let mut pt = Point::base();
        pt.stomach = [0.0; 12];
        for (&at, v) in EMPTIED.iter().zip(y) {
            pt.stomach[at] = v;
        }
        let rd = rates(&layout.unknowns(&pt));
        EMPTIED.map(|at| layout.rate(&rd, Pool::Stomach, MEAL[at]))
    };
    let (half, mut y) = (start[0] / 2.0, start);
    for sec in 0..1_000_000_u32 {
        let nx = rk4(&mut sl, y, 1.0);
        if nx[0] <= half {
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..64 {
                let mid = 0.5 * (lo + hi);
                if rk4(&mut sl, y, mid)[0] <= half {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return f64::from(sec) + 0.5 * (lo + hi);
        }
        y = nx;
    }
    panic!("never empties");
}

fn lumen_holding(held: &[usize]) -> Point {
    let mut pt = Point {
        stomach: [0.0; 12],
        intestine: [0.0; 12],
        ..Point::base()
    };
    for &at in held {
        pt.intestine[at] = INTESTINE_AMOUNTS[at];
    }
    pt
}

#[test]
fn emptying_moves_each_species_at_its_share_of_the_stomach() -> Result<(), InitializationFailure> {
    let mut lean = Point::base();
    for at in [GLUCOSE, FAT, AMINO] {
        lean.stomach[at] = 0.0;
    }
    let fed = Point::base();
    read(&[], |layout, rates| {
        let rd = rates(&layout.unknowns(&lean));
        for (at, &sp) in MEAL.iter().enumerate() {
            let id = HALF * lean.stomach[at] / ((A - B) * (EMPTYING_VOLUME + lean.stomach[WATER]));
            close("zero density", -layout.rate(&rd, Pool::Stomach, sp), id);
        }
        let rd = rates(&layout.unknowns(&fed));
        for (at, &sp) in MEAL.iter().enumerate() {
            close(
                "fed",
                -layout.rate(&rd, Pool::Stomach, sp),
                emptied(&fed.stomach, at),
            );
        }
    })
}

#[test]
fn emptying_half_times_potassium_drag_and_chyle_fat_routing() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let ending = |pl| {
        let row = body
            .rows()
            .iter()
            .find(|r| {
                matches!(
                    r.kind(),
                    RowKind::Amount { site, species: Species::Triglyceride, space }
                        if pool_of(site, space) == Some(pl)
                )
            })
            .unwrap()
            .id();
        body.columns()
            .iter()
            .filter(|c| c.terms().iter().any(|&(at, _)| at == row))
            .count()
    };
    assert_eq!((ending(Pool::Plasma), ending(Pool::Interstitium)), (0, 1));

    read(&[], |layout, rates| {
        for v in [200.0, 400.0] {
            let r = half_time(layout, rates, [v, 0.0, 0.0, 0.0]) / (v * (A - B));
            let c = 1.0 + 2.0 * EMPTYING_VOLUME * LN_2 / v;
            assert!((r - c).abs() <= 1e-9 * c);
        }
        for (v, d, r) in [(200.0, 0.3, 1.0669), (600.0, 1.2, 1.0311), (864.0, 0.6, 1.0163)] {
            let each = d * DENSITY * v / ENERGY.iter().sum::<f64>();
            let got = half_time(layout, rates, [v, each, each, each]) / (v * (A - B * exp(-d)));
            assert!((got - r).abs() <= 1e-4 * r);
        }
        for (what, pt) in [("concentrated", Point::base()), ("dilute", Point::dilute())] {
            let got = layout.rate(&rates(&layout.unknowns(&pt)), Pool::Plasma, Species::Potassium);
            close(what, got, potassium(&pt) * chloride_gates(&pt));
        }
        let base = Point::base();
        let rd = rates(&layout.unknowns(&base));
        close(
            "chyle",
            layout.rate(&rd, Pool::Interstitium, Species::Triglyceride),
            CHYLE * base.intestine[FAT],
        );
        assert_eq!(layout.rate(&rd, Pool::Plasma, Species::Triglyceride), 0.0);
    })
}

#[test]
fn water_is_absorbed_at_its_osmotic_row_at_three_points() -> Result<(), InitializationFailure> {
    let (mut wet, mut dry) = (Point::base(), Point::base());
    wet.intestine[WATER] = REFERENCE_WATER;
    dry.intestine[WATER] = 0.0;
    read(&[], |layout, rates| {
        for (what, pt) in [("ref", wet), ("dilute", Point::dilute())] {
            close(
                what,
                layout.rate(&rates(&layout.unknowns(&pt)), Pool::Plasma, Species::Water),
                water(&pt),
            );
        }
        let got = layout.rate(&rates(&layout.unknowns(&dry)), Pool::Plasma, Species::Water);
        close(
            "dry",
            got,
            -FILTRATION * osmoles(&dry.intestine) / REFERENCE_WATER,
        );
    })
}

#[test]
fn sodium_is_absorbed_by_drag_coupling_and_its_carrier() -> Result<(), InitializationFailure> {
    let (fed, mut fasting) = (Point::base(), Point::base());
    fasting.intestine[GLUCOSE] = 0.0;
    read(&[], |layout, rates| {
        for (what, pt) in [("fed", fed), ("no glucose", fasting)] {
            let got = layout.rate(&rates(&layout.unknowns(&pt)), Pool::Plasma, Species::Sodium);
            close(what, got, sodium(&pt, DRAG_SODIUM) * chloride_gates(&pt));
        }
    })?;
    read(&[("gi.drag-sodium", 0.0)], |layout, rates| {
        let got = layout.rate(&rates(&layout.unknowns(&fed)), Pool::Plasma, Species::Sodium);
        close("no drag", got, sodium(&fed, 0.0) * chloride_gates(&fed));
    })
}

#[test]
fn chloride_follows_its_cations_and_clears_the_unpaired_rest() -> Result<(), InitializationFailure> {
    let (paired, short, mut over) = (Point::paired(), Point::base(), Point::base());
    over.intestine[CHLORIDE] = 50.0;
    read(&[], |layout, rates| {
        assert_eq!(unpaired(&paired), 0.0);
        for (what, pt) in [("paired", paired), ("short", short), ("over", over)] {
            let rd = rates(&layout.unknowns(&pt));
            let cats = layout.rate(&rd, Pool::Plasma, Species::Sodium)
                + layout.rate(&rd, Pool::Plasma, Species::Potassium);
            let (cl, g) = (
                layout.rate(&rd, Pool::Plasma, Species::Chloride),
                chloride_gates(&pt),
            );
            assert!((cl - cats - unpaired(&pt) * g).abs() <= 1e-12 * cl.abs());
            close(
                what,
                cl,
                (sodium(&pt, DRAG_SODIUM) + potassium(&pt) + unpaired(&pt)) * g,
            );
        }
    })
}

#[test]
fn glucose_and_amino_acids_are_absorbed_each_by_its_own_carrier() -> Result<(), InitializationFailure> {
    let mut even = Point::base();
    even.intestine[GLUCOSE] = 5.0;
    even.intestine[AMINO] = 5.0;
    read(&[], |layout, rates| {
        for (what, pt) in [("fed", Point::base()), ("even", even)] {
            let rd = rates(&layout.unknowns(&pt));
            close(
                what,
                layout.rate(&rd, Pool::Plasma, Species::Glucose),
                glucose(&pt),
            );
            close(
                what,
                layout.rate(&rd, Pool::Plasma, Species::AminoAcids),
                carrier(&pt, AMINO_CARRIER, AMINO),
            );
        }
    })
}

#[test]
fn the_fecal_exits_take_their_shares_of_what_empties_and_chloride_leaves_with_its_cations()
-> Result<(), InitializationFailure> {
    let mut pt = Point::base();
    for at in [SODIUM, POTASSIUM, GLUCOSE] {
        pt.intestine[at] = 0.0;
    }
    read(&[], |layout, rates| {
        let rd = rates(&layout.unknowns(&pt));
        let [w, na, k] = [WATER, SODIUM, POTASSIUM].map(|at| layout.leaving(&rd, MEAL[at]));
        let g = lumen_chloride(&pt);
        close("water", w, UNABSORBED[0] * emptied(&pt.stomach, WATER));
        close("sodium", na, UNABSORBED[1] * emptied(&pt.stomach, SODIUM) * g);
        close(
            "potassium",
            k,
            UNABSORBED[2] * emptied(&pt.stomach, POTASSIUM) * g,
        );
        close("chloride", layout.leaving(&rd, Species::Chloride), na + k);
    })
}

#[test]
fn chloride_never_leaves_a_lumen_that_holds_none() -> Result<(), InitializationFailure> {
    read(&[], |layout, rates| {
        for held in [
            &[WATER, SODIUM][..],
            &[WATER, POTASSIUM],
            &[WATER, SODIUM, POTASSIUM, GLUCOSE],
        ] {
            let rd = rates(&layout.unknowns(&lumen_holding(held)));
            assert!(layout.rate(&rd, Pool::Intestine, Species::Chloride) >= 0.0);
        }
    })
}

#[test]
fn chloride_never_leaves_a_plasma_that_holds_none() -> Result<(), InitializationFailure> {
    let mut pt = lumen_holding(&[WATER, POTASSIUM]);
    pt.intestine[CHLORIDE] = 0.5;
    pt.plasma[1 + osmotic(Species::Chloride)] = 0.0;
    read(&[], |layout, rates| {
        assert!(layout.rate(&rates(&layout.unknowns(&pt)), Pool::Plasma, Species::Chloride) >= 0.0);
    })
}

#[test]
fn glucose_waits_for_the_lumens_sodium() -> Result<(), InitializationFailure> {
    let pt = lumen_holding(&[WATER, GLUCOSE]);
    read(&[], |layout, rates| {
        let rd = rates(&layout.unknowns(&pt));
        assert_eq!(layout.rate(&rd, Pool::Plasma, Species::Glucose), 0.0);
        assert!(layout.rate(&rd, Pool::Intestine, Species::Sodium) >= 0.0);
    })
}

#[test]
fn the_feces_take_no_chloride_the_stomach_does_not_empty_into_a_lumen_holding_none()
-> Result<(), InitializationFailure> {
    let mut pt = lumen_holding(&[WATER]);
    for at in [WATER, SODIUM, POTASSIUM] {
        pt.stomach[at] = STOMACH_AMOUNTS[at];
    }
    read(&[], |layout, rates| {
        let rd = rates(&layout.unknowns(&pt));
        assert!(
            layout.leaving(&rd, Species::Chloride) <= -layout.rate(&rd, Pool::Stomach, Species::Chloride)
        );
    })
}

#[test]
fn the_feces_carry_no_charge_and_no_salt_out_of_a_lumen_holding_no_chloride()
-> Result<(), InitializationFailure> {
    let mut bare = lumen_holding(&[WATER, SODIUM, POTASSIUM]);
    for at in [WATER, SODIUM, POTASSIUM] {
        bare.stomach[at] = STOMACH_AMOUNTS[at];
    }
    let mut low = Point::base();
    low.intestine[CHLORIDE] = 0.05;
    read(&[], |layout, rates| {
        for pt in [Point::base(), bare, low] {
            let rd = rates(&layout.unknowns(&pt));
            let left = SALTS.map(|sp| layout.leaving(&rd, sp));
            let bnd = 1e-12 * SALTS.map(|sp| layout.gross(&rd, sp)).iter().sum::<f64>();
            assert!((left[0] + left[1] - left[2]).abs() <= bnd);
            if pt.intestine[CHLORIDE] == 0.0 {
                assert!(left.iter().all(|l| l.abs() <= bnd));
            }
        }
    })
}

#[test]
fn absorption_carries_no_charge_but_the_gated_linear_term_and_no_salt_out_of_a_lumen_holding_no_chloride()
-> Result<(), InitializationFailure> {
    let (mut low, bare, mut pl_low, paired) = (
        Point::base(),
        lumen_holding(&[WATER, SODIUM, POTASSIUM, GLUCOSE]),
        Point::base(),
        Point::paired(),
    );
    low.intestine[CHLORIDE] = 0.05;
    pl_low.plasma[1 + osmotic(Species::Chloride)] = 0.05;
    read(&[], |layout, rates| {
        assert_eq!(unpaired(&paired), 0.0);
        for pt in [Point::base(), low, bare, pl_low, paired] {
            let rd = rates(&layout.unknowns(&pt));
            let [na, k, cl] = SALTS.map(|sp| layout.rate(&rd, Pool::Plasma, sp));
            let bnd = 1e-12 * (na.abs() + k.abs() + cl.abs());
            assert!((na + k - cl + chloride_gates(&pt) * unpaired(&pt)).abs() <= bnd);
            if pt.intestine[CHLORIDE] == 0.0 {
                assert!(na.abs() <= bnd && k.abs() <= bnd);
            }
        }
    })
}

fn each_refused(keys: &[&'static str], v: f64) -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let core = ReferenceIntegrator::new(SECOND);
    for &key in keys {
        let store = MemoryStore::default();
        let res = admit_solved(
            &body,
            packet(&body, &[(key, v)])?,
            BoundaryPort::new(Vec::new())?,
            &core,
            &lens,
            &store,
        );
        assert!(matches!(
            res,
            Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet { key: k, .. }))
                if k == ParameterKey::new(key)
        ));
    }
    Ok(())
}

#[test]
fn a_fecal_or_drag_share_above_one_is_refused() -> Result<(), InitializationFailure> {
    each_refused(
        &[
            "gi.unabsorbed-water",
            "gi.unabsorbed-sodium",
            "gi.unabsorbed-potassium",
            "gi.drag-sodium",
            "gi.drag-potassium",
        ],
        1.0625,
    )
}

#[test]
fn a_zero_half_or_width_is_refused() -> Result<(), InitializationFailure> {
    each_refused(
        &[
            "gi.chloride-half",
            "gi.drag-width",
            "gi.glucose-carrier-sodium-half",
        ],
        0.0,
    )
}

#[test]
fn drag_carries_no_salt_out_of_a_plasma_that_holds_none() -> Result<(), InitializationFailure> {
    let mut pt = Point::base();
    pt.intestine[GLUCOSE] = 0.0;
    for at in [SODIUM, POTASSIUM] {
        pt.plasma[1 + osmotic(MEAL[at])] = 0.0;
    }
    read(&[("gi.sodium-carrier-most", 0.0)], |layout, rates| {
        let rd = rates(&layout.unknowns(&pt));
        assert!(layout.rate(&rd, Pool::Plasma, Species::Water) < 0.0);
        for sp in [Species::Sodium, Species::Potassium] {
            assert!(layout.rate(&rd, Pool::Plasma, sp) >= 0.0);
        }
    })
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_length_that_ends_past_the_clock() {
    let _ = body_standing_intake(anchor_moment(), 35);
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_length_no_u64_holds() {
    let _ = body_standing_intake(anchor_moment(), 64);
}

#[test]
#[should_panic(expected = "past the last instant")]
fn the_standing_intake_refuses_a_start_whose_length_ends_past_the_last_instant() {
    let _ = body_standing_intake(SimTime::from_ns(u64::MAX - 500_000_000), 0);
}
