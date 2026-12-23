//! The endocrine card's ten boundary laws of the volume hormones and the two reads they need, arrows 79 and 89, each
//! read against its form. Every value is synthetic. The fixture is eight blood sites on one still circulation: the two
//! atria inside a chest whose pressure the fixture states, the systemic arteries, the central veins, and the brain,
//! pulmonary, glomerular and peritubular beds. Arrow 98's rate is the renal card's own law, so the fixture holds what
//! that law reads and no more of a kidney: a tubule and a duct that hold sodium, and the junction that supplies the
//! glomerular bed, with no edge that filters or reclaims. Angiotensin II binds and acts by the receptor card's own
//! laws, at the arteries, where the fixture's adrenal is, and at the glomerular bed. Each of the ten laws moves a pool
//! no other law moves, so a pool's rate is one law's, but for angiotensin II at the arteries: its clearance and its
//! binding there share the free pool.

use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const HOUR: u64 = 3_600 * SECOND;
const NOTE: &str = "volume hormones fixture: synthetic";

const RIGHT: &str = "right atrium";
const LEFT: &str = "left atrium";
const ARTERIES: &str = "systemic arteries";
const VEINS: &str = "central veins";
const BRAIN: &str = "brain bed";
const LUNG: &str = "pulmonary bed";
const GLOMERULUS: &str = "glomerular bed";
const PERITUBULAR: &str = "peritubular bed";
const TUBULE: &str = "renal tubule";
const DUCT: &str = "collecting duct";
const NERVE: &str = "renal junction";

/// Each blood site's water, the pressure the fixture states there, and a scale on every other amount it holds, so
/// no two sites hold a species alike and a law that reads another site reads another value.
const SITES: [(&str, f64, f64, f64); 8] = [
    (RIGHT, 30.0, 14.0, 0.25),
    (LEFT, 50.0, 20.0, 0.5),
    (ARTERIES, 16.0, 5.0, 2.0),
    (VEINS, 24.0, 3.0, 4.0),
    (BRAIN, 80.0, 7.0, 1.0),
    (LUNG, 40.0, 11.0, 8.0),
    (GLOMERULUS, 64.0, 13.0, 16.0),
    (PERITUBULAR, 48.0, 6.0, 32.0),
];
const PARTIAL_VOLUME: f64 = 0.5;
/// Each lumen's water, the pressure the fixture states there, and its sodium.
const LUMENS: [(&str, f64, f64, f64); 2] = [(TUBULE, 10.0, 1.25, 12.0), (DUCT, 8.0, 2.25, 6.0)];

/// Every species the species table marks osmotic that blood holds. Of its seventeen, ammonium and the cell anion are
/// in no blood pool. A site holds the first at its scale, the second at twice it, and so on.
const OSMOTIC: [Species; 15] = [
    Species::Sodium,
    Species::Potassium,
    Species::Chloride,
    Species::CarbonDioxide,
    Species::Glucose,
    Species::AminoAcids,
    Species::Lactate,
    Species::Ketones,
    Species::Urea,
    Species::Creatinine,
    Species::FixedAcid,
    Species::DietBase,
    Species::Calcium,
    Species::Magnesium,
    Species::Phosphate,
];
const HORMONES: [(Species, f64); 5] = [
    (Species::Renin, 3.0),
    (Species::AngiotensinII, 5.0),
    (Species::Aldosterone, 7.0),
    (Species::NatriureticPeptide, 11.0),
    (Species::Vasopressin, 13.0),
];
/// What each receptor's sites hold bound, and the junction's cleft holds, where a test states no other amount.
const BOUND: f64 = 9.0;

const ATRIAL_WEIGHTS: [f64; 2] = [2.0 / 3.0, 1.0 / 3.0];
const CHEST_PRESSURE: f64 = -4.0;
const MEMORY: f64 = 18.0;
const WALL_STRESS_MEMORY: &str = "atrial wall stress memory";
/// Initial value for the renal card's peritubular pressure memory.
const PRESSURE_MEMORY: f64 = 4.5;

/// Angiotensin II's receptor: its sites at the adrenal and at the glomerular bed, and its rates and efficacy.
const ADRENAL_SITES: f64 = 22.0;
const GLOMERULAR_SITES: f64 = 26.0;
const RECEPTOR_ON: f64 = 0.02;
const RECEPTOR_OFF: f64 = 0.11;
const EFFICACY: f64 = 4.0;
const NERVE_EFFECT: f64 = 0.45;

const RENIN_RATE: f64 = 0.75;
const RENIN_NERVE_GAIN: f64 = 0.7;
const RENIN_ANGIOTENSIN_GAIN: f64 = 0.55;
const RENIN_MACULA_GAIN: f64 = 1.4;
const RENIN_SODIUM: f64 = 1.2;
const RENIN_WIDTH: f64 = 0.65;
const MIDDLE: f64 = 0.5;
const PRESSURE_SPEED: f64 = 0.06;

const RENIN_CLEARANCE: f64 = 0.4;
const ANGIOTENSIN_PER_RENIN: f64 = 0.03;
const ANGIOTENSIN_CLEARANCE: f64 = 1.5;
const ALDOSTERONE_RATE: f64 = 0.6;
const ALDOSTERONE_GAIN: f64 = 1.75;
const POTASSIUM_THRESHOLD: f64 = 0.3;
const POTASSIUM_SCALE: f64 = 0.2;
const POTASSIUM_WIDTH: f64 = 0.05;
const ALDOSTERONE_CLEARANCE: f64 = 0.011;
const MEMORY_SPEED: f64 = 0.08;
const PEPTIDE_RATE: f64 = 0.9;
const STRESS_THRESHOLD: f64 = 16.0;
const STRESS_SCALE: f64 = 8.0;
const STRESS_WIDTH: f64 = 2.5;
const PEPTIDE_CLEARANCE: f64 = 0.007;
const VASOPRESSIN_RATE: f64 = 0.35;
const DAY_COSINE: f64 = 0.375;
const DAY_SINE: f64 = -0.15;
const VASOPRESSIN_CLEARANCE: f64 = 0.013;
const DRIVE_THRESHOLD: f64 = 2.0;
const DRIVE_SCALE: f64 = 0.625;
const DRIVE_WIDTH: f64 = 0.25;
const VOLUME_SLOPE: f64 = 0.125;
const VOLUME_REFERENCE: f64 = 10.0;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn site_id(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(match key {
        BRAIN | LUNG | GLOMERULUS | PERITUBULAR => {
            AnatomyBuilder::new().site::<CapillaryBed>(key, at()?).id()
        }
        NERVE => AnatomyBuilder::new().site::<Junction>(key, at()?).id(),
        _ => AnatomyBuilder::new().site::<VesselSegment>(key, at()?).id(),
    })
}

macro_rules! in_blood {
    ($schema:ident; $($species:ty),+) => {$(
        $schema.carry::<$species, Blood>(Space::Plasma);
        $schema.carry::<$species, Blood>(Space::Lumen);
    )+};
}

/// Norepinephrine at the renal junction, bound at no rate and with the effect the fixture states, and the receptor
/// card's own binding and effect of the volume hormones.
fn receptors(body: &mut Assembly<'_>, class: RateClass) -> Result<(), AdmissionError> {
    let (mut rc, ports) = body.receptor()?.parts();
    let binding = ports.binding::<Junction, Norepinephrine>(&mut rc);
    let none = rc.site_kernel(|mut k| {
        let zero = k.zero::<Rate<Norepinephrine>>();
        k.finish(zero, rc.every_mode(), class)
    });
    rc.transfer_at(&binding, none);
    let output = ports.effect::<Junction, Norepinephrine>(&mut rc);
    let stated = rc.site_parameter::<Junction, Dimensionless>(
        ParameterKey::new("rc.nerve-effect"),
        Admissible::finite(),
    );
    let effect = rc.site_kernel(|mut k| {
        let value = k.site_parameter(&stated);
        k.finish(value, rc.every_mode(), class)
    });
    rc.define_at(&output, effect);
    ng_receptor::volume_hormone_receptors(&mut rc, &ports)?;
    body.add(rc.finish());
    Ok(())
}

fn bench() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?).id();
    let right = map.site::<VesselSegment>(RIGHT, at()?).id();
    let left = map.site::<VesselSegment>(LEFT, at()?).id();
    let arteries = map.site::<VesselSegment>(ARTERIES, at()?).id();
    let veins = map.site::<VesselSegment>(VEINS, at()?).id();
    let brain = map.site::<CapillaryBed>(BRAIN, at()?).id();
    let lung = map.site::<CapillaryBed>(LUNG, at()?).id();
    let glomerular = map.site::<CapillaryBed>(GLOMERULUS, at()?);
    let peritubular = map.site::<CapillaryBed>(PERITUBULAR, at()?);
    let tubule = map.site::<VesselSegment>(TUBULE, at()?).id();
    let duct = map.site::<VesselSegment>(DUCT, at()?).id();
    let nerve = map.site::<Junction>(NERVE, at()?);
    let chest = map.site::<EnclosedSpace>("chest", at()?);
    let (glomerulus, around) = (glomerular.id(), peritubular.id());
    for site in [
        right,
        left,
        arteries,
        veins,
        brain,
        lung,
        glomerulus,
        around,
        tubule,
        duct,
        nerve.id(),
        chest.id(),
    ] {
        map.contain(root, site);
    }
    for (from, to) in [
        (arteries, brain),
        (brain, veins),
        (arteries, glomerulus),
        (glomerulus, around),
        (around, veins),
        (veins, right),
        (right, lung),
        (lung, left),
        (left, arteries),
    ] {
        map.connect(Network::Vascular, from, to);
    }
    map.enclose(
        &chest,
        &[right, left],
        Compliance::Held {
            card: Respiratory::CARD,
        },
    );
    map.landmark(Landmark::Adrenal, arteries, arteries);
    map.landmark(Landmark::VolumeReceptor, veins, veins);
    map.landmark(Landmark::Osmoreceptor, brain, brain);
    map.connect(Network::Urinary, tubule, duct);
    map.serves(&glomerular, Tissue::Glomerulus);
    map.serves(&peritubular, Tissue::Tubule);
    map.supply(&nerve, &[glomerulus]);
    map.landmark(Landmark::MaculaDensa, tubule, tubule);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(PARTIAL_VOLUME)?)?;
    for space in [Space::Interstitium, Space::Cells, Space::Fluid] {
        schema.leave_out(space, "blood alone");
    }
    in_blood!(schema;
        Sodium, Potassium, Chloride, CarbonDioxide, Glucose, AminoAcids, Lactate, Ketones, Urea, Creatinine,
        FixedAcid, DietBase, Calcium, Magnesium, Phosphate, Renin, AngiotensinII, Aldosterone,
        NatriureticPeptide, Vasopressin
    );
    schema.carry::<Sodium, Urinary>(Space::Lumen);
    schema.carry::<Norepinephrine, Junction>(Space::Cleft);
    schema.carry::<Norepinephrine, Junction>(Space::Bound);
    schema.pool::<AngiotensinII>(arteries, Space::Bound)?;
    schema.pool::<AngiotensinII>(glomerulus, Space::Bound)?;
    schema.process::<Secretion<Renin>>(glomerulus, Space::Plasma)?;
    schema.process::<AngiotensinIIMade>(lung, Space::Plasma)?;
    schema.process::<Secretion<Aldosterone>>(veins, Space::Lumen)?;
    schema.process::<Secretion<NatriureticPeptide>>(veins, Space::Lumen)?;
    schema.process::<Secretion<Vasopressin>>(veins, Space::Lumen)?;
    schema.process::<Clearance<Renin>>(arteries, Space::Lumen)?;
    schema.process::<Clearance<AngiotensinII>>(arteries, Space::Lumen)?;
    schema.process::<Clearance<Aldosterone>>(arteries, Space::Lumen)?;
    schema.process::<Clearance<NatriureticPeptide>>(arteries, Space::Lumen)?;
    schema.process::<Clearance<Vasopressin>>(arteries, Space::Lumen)?;
    assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Hours, HOUR)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let (row, pressure) = ports.blood_pressure(&mut cv);
        let stated =
            cv.site_parameter::<Blood, Pressure>(ParameterKey::new("cv.pressure"), Admissible::finite());
        let value = cv.site_kernel(|mut k| {
            let value = k.site_parameter(&stated);
            k.finish(value, cv.every_mode(), class)
        });
        cv.define_at(&row, value);
        let route = ports.circulation(&mut cv);
        let still = cv.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, cv.every_mode(), class)
        });
        cv.transfer_along(&route, still);
        ng_cardiovascular::atrial_wall_stress(&mut cv, &ports, &pressure)?;
        body.add(cv.finish());

        let (mut rs, ports) = body.respiratory(None)?.parts();
        let stated = rs.parameter::<Pressure>(ParameterKey::new("rs.chest-pressure"), Admissible::finite());
        let outside = rs.site_kernel(|mut k| {
            let value = k.parameter(&stated);
            k.finish(value, rs.every_mode(), class)
        });
        rs.define_at(&ports.enclosure_pressure, outside);
        body.add(rs.finish());

        let (mut rn, ports) = body.renal()?.parts();
        let (row, lumen) = rn.site_field::<Urinary, Pressure>("lumen pressure", Admissible::finite());
        let stated = rn.site_parameter::<Urinary, Pressure>(
            ParameterKey::new("rn.lumen-pressure"),
            Admissible::finite(),
        );
        let value = rn.site_kernel(|mut k| {
            let value = k.site_parameter(&stated);
            k.finish(value, rn.every_mode(), class)
        });
        rn.define_at(&row, value);
        let tubular = ports.tubular(&mut rn);
        let still = rn.edge_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, rn.every_mode(), class)
        });
        rn.transfer_along(&tubular, still);
        ng_renal::volume_answer(&mut rn, &ports, &lumen)?;
        body.add(rn.finish());

        receptors(&mut body, class)?;

        let (mut ns, ports) = body.nervous()?.parts();
        ng_nervous::vasopressin_drive(&mut ns, &ports)?;
        body.add(ns.finish());

        let (mut en, ports) = body.endocrine(None)?.parts();
        ng_endocrine::declare(&mut en, &ports)?;
        body.add(en.finish());
        body.compile()
    })
}

/// What the fixture states at one instant. Whatever a test does not name stands at the fixture's own value.
#[derive(Clone)]
struct Point {
    /// The blood's pressure in the right and the left atrium.
    atria: [f64; 2],
    chest: f64,
    /// What the adrenal's receptors hold of angiotensin II.
    bound: f64,
    /// What the endocrine card's memory of atrial wall stress holds.
    memory: f64,
    hour: u64,
    keys: Vec<(&'static str, f64)>,
    holds: Vec<(&'static str, Species, f64)>,
}
impl Point {
    fn base() -> Self {
        Self {
            atria: [site_of(RIGHT).2, site_of(LEFT).2],
            chest: CHEST_PRESSURE,
            bound: BOUND,
            memory: MEMORY,
            hour: 0,
            keys: Vec::new(),
            holds: Vec::new(),
        }
    }
    fn holding(mut self, site: &'static str, species: Species, amount: f64) -> Self {
        self.holds.push((site, species, amount));
        self
    }
    fn with(mut self, key: &'static str, value: f64) -> Self {
        self.keys.push((key, value));
        self
    }
    fn amount(&self, site: &str, species: Species) -> f64 {
        (self.holds.iter())
            .find(|&&(at, held, _)| at == site && held == species)
            .map_or_else(|| held(site, species), |&(_, _, amount)| amount)
    }
    fn volume(&self, site: &str) -> f64 {
        PARTIAL_VOLUME * self.amount(site, Species::Water)
    }
    /// Angiotensin II's effect at the adrenal. Research 02: `E = eps theta / (1 + (eps - 1) theta)` with
    /// `theta = B / R`, written in amounts.
    fn effect(&self) -> f64 {
        EFFICACY * self.bound / ((ADRENAL_SITES - self.bound) + EFFICACY * self.bound)
    }
    fn key(&self, key: &str, stated: f64) -> f64 {
        (self.keys.iter())
            .find(|&&(named, _)| named == key)
            .map_or(stated, |&(_, value)| value)
    }
}

fn site_of(site: &str) -> (&'static str, f64, f64, f64) {
    (SITES.into_iter())
        .find(|&(key, ..)| key == site)
        .unwrap_or_else(|| panic!("{site} is no blood site of the fixture"))
}

fn held(site: &str, species: Species) -> f64 {
    if let Some((_, water, _, sodium)) = LUMENS.into_iter().find(|&(key, ..)| key == site) {
        return match species {
            Species::Water => water,
            Species::Sodium => sodium,
            _ => panic!("the {site} holds no {species:?}"),
        };
    }
    let (_, water, _, scale) = site_of(site);
    if species == Species::Water {
        return water;
    }
    if let Some(at) = OSMOTIC.iter().position(|&osmotic| osmotic == species) {
        return (at + 1) as f64 * scale;
    }
    let hormone = HORMONES.into_iter().find(|&(hormone, _)| hormone == species);
    hormone
        .unwrap_or_else(|| panic!("the blood holds no {species:?}"))
        .1
        * scale
}

fn set<U: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    stated: &mut Vec<f64>,
    key: &'static str,
    binding: Binding,
    value: f64,
) -> Result<(), AdmissionError> {
    stated.push(value);
    packet.synthetic(ParameterKey::new(key), binding, Measure::<U>::new(value)?, NOTE)
}

fn packet(body: &CompiledBody, point: &Point) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    let mut stated = Vec::new();
    let (p, s, whole) = (&mut packet, &mut stated, Binding::Body);
    for (site, pressure) in [(RIGHT, point.atria[0]), (LEFT, point.atria[1])] {
        set::<Pressure>(p, s, "cv.pressure", Binding::Site(site_id(site)?), pressure)?;
    }
    for (site, _, pressure, _) in &SITES[2..] {
        set::<Pressure>(p, s, "cv.pressure", Binding::Site(site_id(site)?), *pressure)?;
    }
    for (site, weight) in [RIGHT, LEFT].into_iter().zip(ATRIAL_WEIGHTS) {
        set::<Dimensionless>(p, s, "cv.atrial-weight", Binding::Site(site_id(site)?), weight)?;
    }
    let elsewhere = Binding::Network(Network::Vascular);
    set::<Dimensionless>(p, s, "cv.atrial-weight", elsewhere, 0.0)?;
    set::<Pressure>(p, s, "rs.chest-pressure", whole, point.chest)?;

    set::<Dimensionless>(
        p,
        s,
        "rc.nerve-effect",
        Binding::Site(site_id(NERVE)?),
        NERVE_EFFECT,
    )?;
    for (site, total) in [(ARTERIES, ADRENAL_SITES), (GLOMERULUS, GLOMERULAR_SITES)] {
        let here = Binding::Site(site_id(site)?);
        set::<AngiotensinII>(p, s, "rc.angiotensin-ii-sites", here, total)?;
    }
    let blood = Binding::Network(Network::Vascular);
    let (key, value) = ("rc.angiotensin-ii-on", RECEPTOR_ON);
    set::<Affinity<Concentration<AngiotensinII>>>(p, s, key, blood, value)?;
    set::<Rate<Dimensionless>>(p, s, "rc.angiotensin-ii-off", blood, RECEPTOR_OFF)?;
    set::<Dimensionless>(p, s, "rc.angiotensin-ii-efficacy", blood, EFFICACY)?;

    for (site, _, pressure, _) in LUMENS {
        set::<Pressure>(p, s, "rn.lumen-pressure", Binding::Site(site_id(site)?), pressure)?;
    }
    let (key, value) = ("rn.renin-rate", RENIN_RATE);
    set::<Rate<Renin>>(p, s, key, whole, point.key(key, value))?;
    for (key, value) in [
        ("rn.renin-sympathetic-gain", RENIN_NERVE_GAIN),
        ("rn.renin-angiotensin-gain", RENIN_ANGIOTENSIN_GAIN),
        ("rn.renin-macula-gain", RENIN_MACULA_GAIN),
        ("rn.feedback-middle", MIDDLE),
    ] {
        set::<Dimensionless>(p, s, key, whole, point.key(key, value))?;
    }
    for (key, value) in [("rn.renin-sodium", RENIN_SODIUM), ("rn.renin-width", RENIN_WIDTH)] {
        set::<Concentration<Sodium>>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("rn.peritubular-pressure-speed", PRESSURE_SPEED);
    set::<Rate<Dimensionless>>(p, s, key, whole, point.key(key, value))?;

    for (key, value) in [
        ("ns.avp-threshold", DRIVE_THRESHOLD),
        ("ns.avp-scale", DRIVE_SCALE),
        ("ns.avp-width", DRIVE_WIDTH),
    ] {
        set::<Concentration<Osmoles>>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("ns.avp-volume-slope", VOLUME_SLOPE);
    set::<Quotient<Concentration<Osmoles>, Volume>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("ns.avp-volume-reference", VOLUME_REFERENCE);
    set::<Volume>(p, s, key, whole, point.key(key, value))?;

    let (key, value) = ("en.renin-clearance", RENIN_CLEARANCE);
    set::<Quotient<Rate<Renin>, Concentration<Renin>>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("en.angiotensin-ii-per-renin", ANGIOTENSIN_PER_RENIN);
    set::<Quotient<Rate<AngiotensinII>, Renin>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("en.angiotensin-ii-clearance", ANGIOTENSIN_CLEARANCE);
    set::<Quotient<Rate<AngiotensinII>, Concentration<AngiotensinII>>>(
        p,
        s,
        key,
        whole,
        point.key(key, value),
    )?;
    let (key, value) = ("en.aldosterone-rate", ALDOSTERONE_RATE);
    set::<Rate<Aldosterone>>(p, s, key, whole, point.key(key, value))?;
    for (key, value) in [
        ("en.aldosterone-potassium-threshold", POTASSIUM_THRESHOLD),
        ("en.aldosterone-potassium-scale", POTASSIUM_SCALE),
        ("en.aldosterone-potassium-width", POTASSIUM_WIDTH),
    ] {
        set::<Concentration<Potassium>>(p, s, key, whole, point.key(key, value))?;
    }
    for (key, value) in [
        ("en.aldosterone-angiotensin-gain", ALDOSTERONE_GAIN),
        ("en.avp-day-cosine", DAY_COSINE),
        ("en.avp-day-sine", DAY_SINE),
    ] {
        set::<Dimensionless>(p, s, key, whole, point.key(key, value))?;
    }
    for (key, value) in [
        ("en.aldosterone-clearance", ALDOSTERONE_CLEARANCE),
        ("en.natriuretic-peptide-clearance", PEPTIDE_CLEARANCE),
        ("en.avp-clearance", VASOPRESSIN_CLEARANCE),
        ("en.wall-stress-speed", MEMORY_SPEED),
    ] {
        set::<Rate<Dimensionless>>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("en.natriuretic-peptide-rate", PEPTIDE_RATE);
    set::<Rate<NatriureticPeptide>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("en.natriuretic-peptide-threshold", STRESS_THRESHOLD);
    set::<Pressure>(p, s, key, whole, point.key(key, value))?;
    for (key, value) in [
        ("en.natriuretic-peptide-scale", STRESS_SCALE),
        ("en.natriuretic-peptide-width", STRESS_WIDTH),
    ] {
        set::<Deviation<Pressure>>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("en.avp-rate", VASOPRESSIN_RATE);
    set::<Rate<Vasopressin>>(p, s, key, whole, point.key(key, value))?;
    // No two of the fixture's own values are alike, so a law that reads another's key or site gives another rate.
    let base = Point::base();
    if point.keys.is_empty() && (point.atria, point.chest) == (base.atria, base.chest) {
        for (at, value) in stated.iter().enumerate() {
            assert!(
                !stated[at + 1..].contains(value),
                "the packet states {value} twice"
            );
        }
    }

    let start = |kind: RowKind| match kind {
        RowKind::Amount {
            site,
            space: Space::Bound,
            species: Species::AngiotensinII,
        } if site.key() == ARTERIES => point.bound,
        RowKind::Amount {
            space: Space::Bound | Space::Cleft,
            ..
        } => BOUND,
        RowKind::Amount { site, species, .. } => point.amount(site.key(), species),
        RowKind::Memory(slot) if slot.law.local == WALL_STRESS_MEMORY => point.memory,
        RowKind::Memory(_) => PRESSURE_MEMORY,
        RowKind::Algebraic(_) => 0.0,
    };
    packet.start_rest(body, start, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

/// A fixture's fields each stand one pass behind what they read: a site's pressure, then the sum over the atria,
/// then arrow 79's row.
const PASSES: usize = 4;

type Settled = Result<(Vec<f64>, Vec<f64>), String>;

/// With the tangent at zero an amount or memory row's residual is minus its rate, so a law is read with no step
/// taken. Every algebraic row of the fixture is its row less a value that does not read that row, so taking a
/// row's residual from it puts the row on its value, and the rates are then read at fields that hold their laws'
/// values and not the admission solve's stopping point.
struct Probe {
    inner: ReferenceIntegrator,
    algebraic: Vec<bool>,
    out: RefCell<Option<Settled>>,
}
impl CoupledSolver for Probe {
    fn resolution(&self) -> DeclaredResolution {
        self.inner.resolution()
    }
    fn next_step(&self, accepted: AcceptedStateView<'_>) -> u64 {
        self.inner.next_step(accepted)
    }
    fn solve(&self, problem: &CoupledProblem<'_>, ticket: &StepTicket) -> Result<StepProposal, TrialFailure> {
        if self.out.borrow().is_none() {
            let start = ticket.at(0)?;
            let rates = |unknowns: &[f64]| -> Result<Vec<f64>, String> {
                let mut workspace = problem.workspace();
                workspace.unknowns_mut().copy_from_slice(unknowns);
                let stage = (problem.evaluate(&workspace.point(start)))
                    .map_err(|failure| format!("the stage does not evaluate: {failure:?}"))?;
                Ok(stage.residuals().iter().map(|residual| -residual).collect())
            };
            let settle = || -> Settled {
                let mut held = problem.workspace().unknowns_mut().to_vec();
                for _ in 0..PASSES {
                    let off = rates(&held)?;
                    for ((held, off), algebraic) in held.iter_mut().zip(off).zip(&self.algebraic) {
                        if *algebraic {
                            *held += off;
                        }
                    }
                }
                let rates = rates(&held)?;
                Ok((held, rates))
            };
            *self.out.borrow_mut() = Some(settle());
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

/// Every row of the fixture at one point: what it holds, and an amount or memory row's rate.
struct Read {
    rows: Vec<RowKind>,
    held: Vec<f64>,
    rates: Vec<f64>,
}
impl Read {
    fn row(&self, what: &str, wanted: impl Fn(RowKind) -> bool) -> usize {
        let found = self.rows.iter().position(|&kind| wanted(kind));
        found.unwrap_or_else(|| panic!("the fixture has no row of {what}"))
    }
    /// The rate of what the blood holds of a species at a site.
    fn rate(&self, at: &str, of: Species) -> f64 {
        self.rates[self.row(at, |kind| {
            matches!(kind, RowKind::Amount { site, space, species }
                if site.key() == at && species == of && space != Space::Bound)
        })]
    }
    /// The rate of what a site's receptors hold bound of a species, where the fixture gives them a pool.
    fn taken(&self, at: &str, of: Species) -> Option<f64> {
        let found = self.rows.iter().position(|&kind| {
            matches!(kind, RowKind::Amount { site, space: Space::Bound, species }
                if site.key() == at && species == of)
        });
        found.map(|row| self.rates[row])
    }
    fn memory_rate(&self) -> f64 {
        self.rates[self.row(
            "the wall stress memory",
            |kind| matches!(kind, RowKind::Memory(slot) if slot.law.local == WALL_STRESS_MEMORY),
        )]
    }
    fn field(&self, local: &str) -> f64 {
        self.held[self.row(local, |kind| {
            matches!(kind, RowKind::Algebraic(slot) if slot.law.local == local && slot.at == Context::Body)
        })]
    }
    fn stress(&self) -> f64 {
        self.field("atrial_wall_stress")
    }
    fn drive(&self) -> f64 {
        self.field("vasopressin_drive")
    }
}

fn clock(hour: u64) -> Result<BoundaryPort, AdmissionError> {
    BoundaryPort::new(vec![BoundaryEvent::new(
        InputId::new(Digest::of_canonical(b"the fixture's clock")),
        SimTime::from_ns(0),
        BoundaryInput::Clock(Clock {
            since_midnight_ns: hour * HOUR,
        }),
    )])
}

fn read(body: &CompiledBody, point: &Point) -> Result<Read, InitializationFailure> {
    let rows: Vec<RowKind> = body.rows().iter().map(|row| row.kind()).collect();
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        algebraic: (rows.iter())
            .map(|kind| matches!(kind, RowKind::Algebraic(_)))
            .collect(),
        out: RefCell::new(None),
    };
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    let session = admit_solved(
        body,
        packet(body, point)?,
        clock(point.hour)?,
        &probe,
        &lens,
        &store,
    )?
    .session;
    drop(session.step());
    let settled = (probe.out.into_inner()).expect("the probe reads the body at its first ticket");
    let (held, rates) = settled.unwrap_or_else(|refused| panic!("{refused}"));
    for ((kind, held), off) in rows.iter().zip(&held).zip(&rates) {
        if matches!(kind, RowKind::Algebraic(_)) {
            assert!(
                off.abs() <= f64::EPSILON * held.abs(),
                "{kind:?} holds {held}, {off} off its value"
            );
        }
    }
    Ok(Read { rows, held, rates })
}

fn smooth_max(a: f64, b: f64, width: f64) -> f64 {
    0.5 * (a + b + ((a - b) * (a - b) + width * width).sqrt())
}

/// `smooth_max(x - t, 0, w) / d`, the term each secretion shares: near zero under `t` and linear above it. Beside it,
/// the size of its terms, for a tolerance.
fn above(x: f64, t: f64, w: f64, d: f64) -> [f64; 2] {
    [smooth_max(x - t, 0.0, w) / d, (x.abs() + t.abs() + w) / d]
}

/// Two ways of writing one form round apart. Each operation rounds its result within half a unit in its last place,
/// so over `operations` of them, on terms no larger than `size`, the two are under `operations` units in the last
/// place of `size` apart.
fn near(what: &str, got: f64, [want, size]: [f64; 2], operations: u32) {
    let room = f64::from(operations) * f64::EPSILON * size;
    assert!(
        (got - want).abs() <= room,
        "{what}: {got} against {want}, over {room} apart"
    );
}

fn rising(what: &str, rates: &[f64]) {
    assert!(
        rates.windows(2).all(|pair| pair[0] < pair[1]),
        "{what} does not rise: {rates:?}"
    );
}

/// The pressure across each atrial wall in the atria's weights, and the size of its terms.
fn stress(point: &Point) -> [f64; 2] {
    let across = point.atria.map(|inside| inside - point.chest);
    let terms = point.atria.map(|inside| inside.abs() + point.chest.abs());
    [
        ATRIAL_WEIGHTS[0] * across[0] + ATRIAL_WEIGHTS[1] * across[1],
        ATRIAL_WEIGHTS[0] * terms[0] + ATRIAL_WEIGHTS[1] * terms[1],
    ]
}

/// Research 14: `d = smooth_max(P_osm - θ, 0, w) / dP`, with `θ = θ0 + k_V (V_cv - V_ref)`.
fn drive(point: &Point) -> [f64; 2] {
    let osmoles: f64 = (OSMOTIC.iter())
        .map(|&species| point.amount(BRAIN, species))
        .sum();
    let osmolality = osmoles / point.volume(BRAIN);
    let central = point.volume(VEINS);
    let threshold = DRIVE_THRESHOLD + VOLUME_SLOPE * (central - VOLUME_REFERENCE);
    let [value, size] = above(osmolality, threshold, DRIVE_WIDTH, DRIVE_SCALE);
    let shifted = VOLUME_SLOPE * (central + VOLUME_REFERENCE) / DRIVE_SCALE;
    [value, size + shifted]
}

/// Research 14: `R = R0 (1 + S_A E_AT1) smooth_max(c_K - K0, 0, w) / dK`.
fn aldosterone(point: &Point) -> [f64; 2] {
    let potassium = point.amount(ARTERIES, Species::Potassium) / point.volume(ARTERIES);
    let gain = ALDOSTERONE_RATE * (1.0 + ALDOSTERONE_GAIN * point.effect());
    above(potassium, POTASSIUM_THRESHOLD, POTASSIUM_WIDTH, POTASSIUM_SCALE).map(|term| gain * term)
}

/// Research 14: `R = G smooth_max(s - s0, 0, w)`, with the fixture's rate over its scale as `G`.
fn peptide(stress: f64) -> [f64; 2] {
    above(stress, STRESS_THRESHOLD, STRESS_WIDTH, STRESS_SCALE).map(|term| PEPTIDE_RATE * term)
}

/// The cosine and sine of the clock's phase at the four hours where both are whole.
fn phase(hour: u64) -> [f64; 2] {
    match hour {
        0 => [1.0, 0.0],
        6 => [0.0, 1.0],
        12 => [-1.0, 0.0],
        18 => [0.0, -1.0],
        _ => panic!("the fixture reads the clock at a quarter of a day, not at {hour}"),
    }
}

/// Research 14: `R = R1 d (1 + a_n cos(ω t - φ_n))`, the cosine split into the two amplitudes the law takes.
fn vasopressin(point: &Point) -> [f64; 2] {
    let [cosine, sine] = phase(point.hour);
    let (a_c, a_s) = (
        point.key("en.avp-day-cosine", DAY_COSINE),
        point.key("en.avp-day-sine", DAY_SINE),
    );
    let [drive, size] = drive(point);
    [
        VASOPRESSIN_RATE * drive * (1.0 + a_c * cosine + a_s * sine),
        VASOPRESSIN_RATE * size * (1.0 + a_c.abs() + a_s.abs()),
    ]
}

/// The pressure's difference and its weight at each atrium, their sum, and one more for each of the two rows the
/// sum passes through.
const STRESS_OPERATIONS: u32 = 7;
/// A concentration or a memory less its threshold, the smooth maximum's eight, and its scale.
const ABOVE_OPERATIONS: u32 = 10;
/// The fourteen sums of the osmoles, the two volumes, the osmolality, the three of the threshold, the term above
/// it and the drive's own row.
const DRIVE_OPERATIONS: u32 = 14 + 2 + 1 + 3 + ABOVE_OPERATIONS + 1;

/// The rate is the renal card's own law, whose form that card's fixture reads. Here the law's `R0` moves it.
#[test]
fn renin_enters_at_the_rate_arrow_98_states() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for scale in [RENIN_RATE, 2.5] {
        let read = read(&body, &Point::base().with("rn.renin-rate", scale))?;
        let stated = read.field("renin_secretion");
        let entering = read.rate(GLOMERULUS, Species::Renin);
        near("renin's secretion", entering, [stated, stated], 1);
        rates.push(stated);
    }
    assert!(0.0 < rates[0], "arrow 98 states no renin: {rates:?}");
    rising("arrow 98's rate as the renal law's `R0` rises", &rates);
    Ok(())
}

/// Research 14: `k c`, a volume clearance times the concentration, and the volume is the water's amount times the
/// schema's partial volume. Where the site's receptors bind the hormone, what they take up leaves the free pool and
/// stays at the site, so the clearance is the fall of the free and the bound pool together: two more sums, on the
/// clearance and on what the receptors take up.
fn leaves_by_volume(hormone: Species, clearance: f64, binds: bool) -> Result<(), InitializationFailure> {
    let body = bench()?;
    for (amount, water) in [(held(ARTERIES, hormone), 16.0), (0.5, 100.0), (40.0, 2.0)] {
        let point = Point::base()
            .holding(ARTERIES, hormone, amount)
            .holding(ARTERIES, Species::Water, water);
        let want = clearance * (amount / (PARTIAL_VOLUME * water));
        let read = read(&body, &point)?;
        let free = read.rate(ARTERIES, hormone);
        let taken = read.taken(ARTERIES, hormone);
        assert_eq!(
            taken.is_some_and(|taken| taken.abs() > 0.0),
            binds,
            "what the arteries' receptors take up of {hormone:?} is {taken:?}"
        );
        let (leaving, size, operations) = match taken {
            Some(taken) => (-(free + taken), want + taken.abs(), 5),
            None => (-free, want, 3),
        };
        near(
            &format!("{hormone:?}'s clearance"),
            leaving,
            [want, size],
            operations,
        );
    }
    Ok(())
}

#[test]
fn renin_leaves_at_its_volume_clearance_times_its_concentration() -> Result<(), InitializationFailure> {
    leaves_by_volume(Species::Renin, RENIN_CLEARANCE, false)
}

#[test]
fn angiotensin_ii_leaves_at_its_volume_clearance_times_its_concentration() -> Result<(), InitializationFailure>
{
    leaves_by_volume(Species::AngiotensinII, ANGIOTENSIN_CLEARANCE, true)
}

/// Research 14: `k_A c_R V`, with `c_R` renin's concentration in the pulmonary bed's plasma and `V` that plasma's
/// volume, so the plasma's water moves nothing.
#[test]
fn angiotensin_ii_is_made_at_its_rate_for_each_renin_times_the_renin_its_plasma_holds()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut made = Vec::new();
    for (renin, water) in [(1.5, 300.0), (held(LUNG, Species::Renin), 40.0), (96.0, 7.0)] {
        let point = Point::base()
            .holding(LUNG, Species::Renin, renin)
            .holding(LUNG, Species::Water, water);
        let volume = PARTIAL_VOLUME * water;
        let want = ANGIOTENSIN_PER_RENIN * (renin / volume) * volume;
        made.push(read(&body, &point)?.rate(LUNG, Species::AngiotensinII));
        near("angiotensin II made", made[made.len() - 1], [want, want], 4);
    }
    rising("angiotensin II made as the plasma's renin rises", &made);
    Ok(())
}

/// Two for the concentration, the term above the threshold, one for the rate and four for the gain's factor, which
/// the law writes as two terms, four for the effect of the adrenal's occupancy, and one for the row the effect is
/// read through.
const ALDOSTERONE_OPERATIONS: u32 = 2 + ABOVE_OPERATIONS + 1 + 4 + 4 + 1;

#[test]
fn aldosterone_enters_at_research_14s_form() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let base = Point::base();
    let points = [
        base.clone(),
        base.clone().holding(ARTERIES, Species::Potassium, 0.8),
        Point {
            bound: 0.0,
            ..base.clone()
        }
        .holding(ARTERIES, Species::Potassium, 12.0),
        Point { bound: 18.0, ..base }.holding(ARTERIES, Species::Water, 40.0),
    ];
    for point in points {
        let entering = read(&body, &point)?.rate(VEINS, Species::Aldosterone);
        near(
            "aldosterone's secretion",
            entering,
            aldosterone(&point),
            ALDOSTERONE_OPERATIONS,
        );
    }
    Ok(())
}

#[test]
fn aldosterone_rises_as_the_adrenals_potassium_rises_alone() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for potassium in [1.0, 2.0, 4.0, 8.0] {
        let point = Point::base().holding(ARTERIES, Species::Potassium, potassium);
        rates.push(read(&body, &point)?.rate(VEINS, Species::Aldosterone));
    }
    rising("aldosterone's secretion", &rates);
    Ok(())
}

#[test]
fn aldosterone_rises_as_angiotensin_iis_effect_rises_alone() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let (mut effects, mut rates) = (Vec::new(), Vec::new());
    for bound in [0.0, BOUND, 18.0] {
        let point = Point {
            bound,
            ..Point::base()
        };
        effects.push(point.effect());
        rates.push(read(&body, &point)?.rate(VEINS, Species::Aldosterone));
    }
    rising("angiotensin II's effect at the adrenal", &effects);
    rising("aldosterone's secretion", &rates);
    Ok(())
}

/// Research 14: first order in the amount, so the pool's water moves nothing.
fn leaves_first_order(hormone: Species, speed: f64) -> Result<(), InitializationFailure> {
    let body = bench()?;
    for (amount, water) in [(held(ARTERIES, hormone), 16.0), (0.5, 16.0), (0.5, 100.0)] {
        let point = Point::base()
            .holding(ARTERIES, hormone, amount)
            .holding(ARTERIES, Species::Water, water);
        let want = speed * amount;
        let leaving = -read(&body, &point)?.rate(ARTERIES, hormone);
        near(&format!("{hormone:?}'s clearance"), leaving, [want, want], 1);
    }
    Ok(())
}

#[test]
fn aldosterone_leaves_first_order_in_the_amount_its_pool_holds() -> Result<(), InitializationFailure> {
    leaves_first_order(Species::Aldosterone, ALDOSTERONE_CLEARANCE)
}

#[test]
fn the_natriuretic_peptide_leaves_first_order_in_the_amount_its_pool_holds()
-> Result<(), InitializationFailure> {
    leaves_first_order(Species::NatriureticPeptide, PEPTIDE_CLEARANCE)
}

#[test]
fn vasopressin_leaves_first_order_in_the_amount_its_pool_holds() -> Result<(), InitializationFailure> {
    leaves_first_order(Species::Vasopressin, VASOPRESSIN_CLEARANCE)
}

#[test]
fn arrow_79_is_the_pressure_across_each_atrial_wall_in_the_atrias_weights()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let base = Point::base();
    let points = [
        base.clone(),
        Point {
            atria: [30.0, 2.0],
            chest: 6.0,
            ..base.clone()
        },
        Point {
            atria: [-1.0, 44.0],
            chest: 0.0,
            ..base
        },
    ];
    for point in points {
        near(
            "atrial wall stress",
            read(&body, &point)?.stress(),
            stress(&point),
            STRESS_OPERATIONS,
        );
    }
    Ok(())
}

#[test]
fn the_wall_stress_memory_follows_arrow_79s_stress() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let base = Point::base();
    let points = [
        base.clone(),
        Point {
            memory: 26.0,
            ..base.clone()
        },
        Point {
            atria: [30.0, 2.0],
            chest: 6.0,
            memory: 5.0,
            ..base.clone()
        },
    ];
    for point in points {
        let [felt, size] = stress(&point);
        let want = [
            MEMORY_SPEED * (felt - point.memory),
            MEMORY_SPEED * (size + point.memory.abs()),
        ];
        near(
            "the memory's rate",
            read(&body, &point)?.memory_rate(),
            want,
            STRESS_OPERATIONS + 2,
        );
    }
    let mut rates = Vec::new();
    for right in [2.0, 14.0, 32.0] {
        let point = Point {
            atria: [right, base.atria[1]],
            ..base.clone()
        };
        rates.push(read(&body, &point)?.memory_rate());
    }
    rising("the memory's rate as the right atrium's pressure rises", &rates);
    assert!(
        rates[0] < 0.0 && rates[2] > 0.0,
        "the memory does not close on the stress: {rates:?}"
    );
    Ok(())
}

#[test]
fn the_natriuretic_peptide_enters_at_research_14s_form_read_through_its_memory()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let base = Point::base();
    let mut rates = Vec::new();
    for memory in [4.0, 16.0, MEMORY, 40.0] {
        let point = Point {
            memory,
            ..base.clone()
        };
        rates.push(read(&body, &point)?.rate(VEINS, Species::NatriureticPeptide));
        near(
            "the peptide's secretion",
            rates[rates.len() - 1],
            peptide(memory),
            ABOVE_OPERATIONS + 1,
        );
    }
    rising(
        "the peptide's secretion as its memory of wall stress rises",
        &rates,
    );
    let at_another_instant = Point {
        atria: [30.0, 2.0],
        chest: 6.0,
        ..base
    };
    let entering = read(&body, &at_another_instant)?.rate(VEINS, Species::NatriureticPeptide);
    assert_eq!(
        entering.to_bits(),
        rates[2].to_bits(),
        "the instant's stress moves the secretion"
    );
    Ok(())
}

/// A pulse of the right atrium's pressure in eight equal parts. Its mean is 11, so arrow 79's stress has the mean the
/// fixture's memory starts at, and it crosses the peptide's threshold.
const PULSE: [f64; 8] = [2.0, 2.0, 2.0, 5.0, 14.0, 32.0, 23.0, 8.0];

/// The peptide's mean rate over a pulse, read two ways.
struct OverAPulse {
    /// With the memory at each part's own stress, which is the law read at the instant.
    at_the_instant: f64,
    /// With the memory at the pulse's mean, where its rates over the pulse sum to nothing.
    through_the_memory: f64,
    /// The least and the most the stress reaches over the pulse.
    least: f64,
    most: f64,
}

/// The eight sums of a mean.
const MEAN_OPERATIONS: u32 = 8;

fn over_a_pulse(lifted: f64) -> Result<OverAPulse, InitializationFailure> {
    let body = bench()?;
    let parts = PULSE.len() as f64;
    let base = Point {
        memory: MEMORY + ATRIAL_WEIGHTS[0] * lifted,
        ..Point::base()
    };
    let mut over = OverAPulse {
        at_the_instant: 0.0,
        through_the_memory: 0.0,
        least: f64::INFINITY,
        most: f64::NEG_INFINITY,
    };
    let (mut drift, mut size) = (0.0, 0.0);
    for right in PULSE {
        let point = Point {
            atria: [right + lifted, base.atria[1]],
            ..base.clone()
        };
        let [stated, terms] = stress(&point);
        if stated < over.least {
            over.least = stated;
        }
        if stated > over.most {
            over.most = stated;
        }
        let read_through = read(&body, &point)?;
        let felt = read_through.stress();
        near("atrial wall stress", felt, [stated, terms], STRESS_OPERATIONS);
        over.through_the_memory += read_through.rate(VEINS, Species::NatriureticPeptide) / parts;
        drift += read_through.memory_rate();
        size += MEMORY_SPEED * (terms + base.memory.abs());
        let instant = Point {
            memory: felt,
            ..point
        };
        let read_at = read(&body, &instant)?;
        near(
            "the peptide's secretion",
            read_at.rate(VEINS, Species::NatriureticPeptide),
            peptide(felt),
            ABOVE_OPERATIONS + 1,
        );
        over.at_the_instant += read_at.rate(VEINS, Species::NatriureticPeptide) / parts;
    }
    near(
        "the memory's rates over the pulse",
        drift,
        [0.0, size],
        STRESS_OPERATIONS + 2 + MEAN_OPERATIONS,
    );
    near(
        "the peptide's secretion through the memory",
        over.through_the_memory,
        peptide(base.memory),
        ABOVE_OPERATIONS + 1 + MEAN_OPERATIONS,
    );
    Ok(over)
}

/// The form bends upward at its threshold, so over a pulse that crosses it the law read at the instant secretes more
/// than the law read through its memory. Above the threshold the form's second derivative at `u` over it is under
/// `G w² / (2 u³)`, so far above it the two differ by under half of that times the pulse's range squared.
#[test]
fn over_a_pulse_across_its_threshold_the_peptide_read_at_the_instant_exceeds_the_peptide_read_through_its_memory()
-> Result<(), InitializationFailure> {
    let across = over_a_pulse(0.0)?;
    assert!(
        across.least < STRESS_THRESHOLD && STRESS_THRESHOLD < across.most,
        "the pulse does not cross the threshold"
    );
    assert!(
        across.at_the_instant > across.through_the_memory,
        "at the instant {}, through the memory {}",
        across.at_the_instant,
        across.through_the_memory
    );
    let far = over_a_pulse(300.0)?;
    let (over, range) = (far.least - STRESS_THRESHOLD, far.most - far.least);
    let bend = PEPTIDE_RATE / STRESS_SCALE * STRESS_WIDTH * STRESS_WIDTH * range * range
        / (4.0 * over * over * over);
    let room = f64::from(2 * (ABOVE_OPERATIONS + 1 + MEAN_OPERATIONS)) * f64::EPSILON * peptide(far.most)[1];
    let apart = far.at_the_instant - far.through_the_memory;
    assert!(
        over > 0.0 && -room <= apart && apart <= bend + room,
        "far above the threshold the two are {apart} apart, over {bend}"
    );
    Ok(())
}

#[test]
fn arrow_89s_drive_is_research_14s_form() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let base = Point::base();
    let points = [
        base.clone(),
        base.clone().holding(BRAIN, Species::Sodium, 0.125),
        base.clone().holding(BRAIN, Species::Water, 200.0),
        base.clone().holding(VEINS, Species::Water, 6.0),
        base.clone()
            .holding(BRAIN, Species::Phosphate, 90.0)
            .holding(VEINS, Species::Water, 60.0),
    ];
    for point in points {
        near(
            "the vasopressin drive",
            read(&body, &point)?.drive(),
            drive(&point),
            DRIVE_OPERATIONS,
        );
    }
    for (idx, &species) in OSMOTIC.iter().enumerate() {
        let point = base.clone().holding(BRAIN, species, 47.0 + idx as f64 * 3.0);
        near(
            "the vasopressin drive (single osmole)",
            read(&body, &point)?.drive(),
            drive(&point),
            DRIVE_OPERATIONS,
        );
    }
    Ok(())
}

/// The drive, the rate, and three for each of the clock's two terms.
const VASOPRESSIN_OPERATIONS: u32 = DRIVE_OPERATIONS + 1 + 6;

#[test]
fn vasopressin_enters_at_research_14s_form_at_four_times_of_day() -> Result<(), InitializationFailure> {
    let body = bench()?;
    for hour in [0, 6, 12, 18] {
        let points = [
            Point {
                hour,
                ..Point::base()
            },
            Point {
                hour,
                ..Point::base()
            }
            .holding(BRAIN, Species::Sodium, 30.0)
            .holding(VEINS, Species::Water, 40.0),
        ];
        for point in points {
            let entering = read(&body, &point)?.rate(VEINS, Species::Vasopressin);
            near(
                "vasopressin's secretion",
                entering,
                vasopressin(&point),
                VASOPRESSIN_OPERATIONS,
            );
        }
    }
    Ok(())
}

#[test]
fn between_two_times_of_day_vasopressin_differs_only_by_the_clocks_factor_on_its_gain()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let entering = |point: &Point| -> Result<f64, InitializationFailure> {
        Ok(read(&body, point)?.rate(VEINS, Species::Vasopressin))
    };
    let flat = Point::base()
        .with("en.avp-day-cosine", 0.0)
        .with("en.avp-day-sine", 0.0);
    let plain = entering(&flat)?;
    let at_six = entering(&Point {
        hour: 6,
        ..flat.clone()
    })?;
    assert_eq!(
        plain.to_bits(),
        at_six.to_bits(),
        "with no amplitude the clock moves the rate"
    );
    assert!(plain > 0.0, "the fixture's drive secretes nothing");
    for (hour, factor) in [
        (0, 1.0 + DAY_COSINE),
        (6, 1.0 + DAY_SINE),
        (12, 1.0 - DAY_COSINE),
        (18, 1.0 - DAY_SINE),
    ] {
        let clocked = entering(&Point {
            hour,
            ..Point::base()
        })?;
        near(
            "vasopressin's secretion over its plain rate",
            clocked / plain,
            [factor, factor],
            8,
        );
    }
    Ok(())
}

#[test]
fn vasopressin_rises_as_the_plasmas_osmoles_rise_alone() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for sodium in [0.125, 1.0, 8.0, 30.0] {
        let point = Point::base().holding(BRAIN, Species::Sodium, sodium);
        rates.push(read(&body, &point)?.rate(VEINS, Species::Vasopressin));
    }
    rising("vasopressin's secretion", &rates);
    Ok(())
}

#[test]
fn vasopressin_rises_as_the_central_veins_empty_alone() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for water in [60.0, 24.0, 12.0, 6.0] {
        let point = Point::base().holding(VEINS, Species::Water, water);
        rates.push(read(&body, &point)?.rate(VEINS, Species::Vasopressin));
    }
    rising("vasopressin's secretion", &rates);
    Ok(())
}

fn each_refused(keys: &[&'static str], value: f64) -> Result<(), InitializationFailure> {
    let body = bench()?;
    for &key in keys {
        let refused = read(&body, &Point::base().with(key, value));
        assert!(
            matches!(
                refused,
                Err(InitializationFailure::Admission(AdmissionError::ParameterOutsideSet { key: named, .. }))
                    if named == ParameterKey::new(key)
            ),
            "{key} at {value} is not refused"
        );
    }
    Ok(())
}

#[test]
fn a_zero_scale_width_clearance_or_speed_is_refused() -> Result<(), InitializationFailure> {
    let positive = [
        "en.renin-clearance",
        "en.angiotensin-ii-clearance",
        "en.aldosterone-clearance",
        "en.natriuretic-peptide-clearance",
        "en.avp-clearance",
        "en.wall-stress-speed",
        "en.aldosterone-potassium-scale",
        "en.aldosterone-potassium-width",
        "en.natriuretic-peptide-scale",
        "en.natriuretic-peptide-width",
        "ns.avp-threshold",
        "ns.avp-scale",
        "ns.avp-width",
        "ns.avp-volume-reference",
    ];
    each_refused(&positive, 0.0)
}

#[test]
fn a_negative_rate_gain_or_threshold_is_refused() -> Result<(), InitializationFailure> {
    let at_or_above_zero = [
        "en.angiotensin-ii-per-renin",
        "en.aldosterone-rate",
        "en.aldosterone-angiotensin-gain",
        "en.aldosterone-potassium-threshold",
        "en.natriuretic-peptide-rate",
        "en.avp-rate",
        "ns.avp-volume-slope",
    ];
    each_refused(&at_or_above_zero, -0.0625)
}

#[test]
fn off_axis_avp_clock_stays_positive_for_safe_amplitudes_and_reverses_outside_unit_disk()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let entering = |cosine: f64, sine: f64, hour: u64| -> Result<f64, InitializationFailure> {
        let point = Point {
            hour,
            ..Point::base()
                .with("en.avp-day-cosine", cosine)
                .with("en.avp-day-sine", sine)
        };
        Ok(read(&body, &point)?.rate(VEINS, Species::Vasopressin))
    };
    assert!(entering(0.0, 0.0, 15)? > 0.0);
    assert!(entering(0.375, -0.125, 15)? > 0.0);
    assert_eq!(entering(1.0, 0.0, 12)?, 0.0);
    assert!(entering(0.75, 0.75, 15)? < 0.0);
    Ok(())
}
