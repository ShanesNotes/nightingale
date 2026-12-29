//! The kidney's answer to pressure, the volume hormones and the clock, the three hormones' crossing of the capillary
//! wall, and their binding and effect, each read against its form. Every value is synthetic. The fixture is one still
//! kidney: a renal artery and vein, a glomerular bed that filters into a tubule, the peritubular bed that tubule's
//! reclaim runs into, a collecting duct whose reclaim runs into a medullary bed, and the junction that supplies the
//! glomerular bed. The fixture states the blood's pressure, each lumen's pressure, the flow down the tubule and
//! norepinephrine's effect. The circulation and the water across each capillary wall stand still, so a pool the
//! fixture reads has one law's rate.

use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const HOUR: u64 = 3_600 * SECOND;
const NOTE: &str = "kidney fixture: synthetic";

const ARTERY: &str = "renal artery";
const VEIN: &str = "renal vein";
const GLOMERULAR: &str = "glomerular bed";
const PERITUBULAR: &str = "peritubular bed";
const MEDULLARY: &str = "medullary bed";
const TUBULE: &str = "renal tubule";
const DUCT: &str = "collecting duct";
const NERVE: &str = "renal junction";

/// Each blood site's water, the pressure the fixture states there, and a scale on every solute it holds, so no two
/// sites hold a solute alike and a law that reads another site reads another value.
const BLOOD: [(&str, f64, f64, f64); 5] = [
    (ARTERY, 20.0, 12.0, 0.5),
    (VEIN, 30.0, 4.0, 0.25),
    (GLOMERULAR, 16.0, 10.0, 1.0),
    (PERITUBULAR, 24.0, 6.0, 2.0),
    (MEDULLARY, 40.0, 5.0, 4.0),
];
const PARTIAL_VOLUME: f64 = 0.5;
/// What the blood holds of each solute at a site, before the site's scale.
const SOLUTES: [(Species, f64); 7] = [
    (Species::Sodium, 6.0),
    (Species::Potassium, 1.5),
    (Species::Chloride, 5.0),
    (Species::Albumin, 3.0),
    (Species::AngiotensinII, 0.75),
    (Species::Aldosterone, 1.25),
    (Species::NatriureticPeptide, 1.75),
];
/// Each bed's tissue water and the conductance of its wall.
const BEDS: [(&str, f64, f64); 3] = [
    (GLOMERULAR, 36.0, 0.52),
    (PERITUBULAR, 48.0, 0.75),
    (MEDULLARY, 60.0, 1.3),
];
/// What a bed's tissue holds of each hormone, before the bed's scale: less angiotensin II and peptide for each water
/// than its plasma, and more aldosterone.
const TISSUE: [(Species, f64); 3] = [
    (Species::AngiotensinII, 0.3),
    (Species::Aldosterone, 4.5),
    (Species::NatriureticPeptide, 1.1),
];
/// Each lumen's water, the pressure the fixture states there, and its sodium, potassium and chloride.
const LUMENS: [(&str, f64, f64, [f64; 3]); 2] = [
    (TUBULE, 10.0, 2.125, [12.0, 2.0, 10.0]),
    (DUCT, 8.0, 1.125, [6.0, 3.0, 5.0]),
];
/// What the junction's cleft and its receptors hold, which no law of the fixture moves or reads.
const AT_THE_NERVE: f64 = 1.0;

/// One reclaim edge: the lumen it leaves, the bed it runs into, the transporter's capacity and its two
/// half-saturations there, and its potassium secretion scale coefficient. Only the duct secretes.
struct Edge {
    lumen: &'static str,
    bed: &'static str,
    capacity: f64,
    half: f64,
    chloride_half: f64,
    secretion: f64,
}
const EDGES: [Edge; 2] = [
    Edge {
        lumen: TUBULE,
        bed: PERITUBULAR,
        capacity: 3.2,
        half: 8.0,
        chloride_half: 2.6,
        secretion: 0.0,
    },
    Edge {
        lumen: DUCT,
        bed: MEDULLARY,
        capacity: 1.5,
        half: 3.5,
        chloride_half: 1.25,
        secretion: 0.9,
    },
];

/// One hormone's receptor: its keys for its sites, its on and off rates and its efficacy, and the three values that
/// are one for every site.
struct Ligand {
    species: Species,
    keys: [&'static str; 4],
    on: f64,
    off: f64,
    efficacy: f64,
}
const AT1: Ligand = Ligand {
    species: Species::AngiotensinII,
    keys: [
        "rc.angiotensin-ii-sites",
        "rc.angiotensin-ii-on",
        "rc.angiotensin-ii-off",
        "rc.angiotensin-ii-efficacy",
    ],
    on: 0.02,
    off: 0.11,
    efficacy: 2.5,
};
const MR: Ligand = Ligand {
    species: Species::Aldosterone,
    keys: [
        "rc.aldosterone-sites",
        "rc.aldosterone-on",
        "rc.aldosterone-off",
        "rc.aldosterone-efficacy",
    ],
    on: 0.03,
    off: 0.07,
    efficacy: 3.0,
};
const NPR: Ligand = Ligand {
    species: Species::NatriureticPeptide,
    keys: [
        "rc.natriuretic-peptide-sites",
        "rc.natriuretic-peptide-on",
        "rc.natriuretic-peptide-off",
        "rc.natriuretic-peptide-efficacy",
    ],
    on: 0.045,
    off: 0.13,
    efficacy: 1.75,
};
/// Where each hormone has a bound pool: the bed, the receptor's sites there, and what they hold bound.
const RECEPTORS: [(&str, Species, f64, f64); 7] = [
    (GLOMERULAR, Species::AngiotensinII, 20.0, 4.0),
    (PERITUBULAR, Species::AngiotensinII, 24.0, 9.0),
    (MEDULLARY, Species::AngiotensinII, 32.0, 14.0),
    (PERITUBULAR, Species::Aldosterone, 16.0, 6.0),
    (MEDULLARY, Species::Aldosterone, 28.0, 10.0),
    (PERITUBULAR, Species::NatriureticPeptide, 13.0, 3.0),
    (MEDULLARY, Species::NatriureticPeptide, 18.0, 7.5),
];

const NERVE_EFFECT: f64 = 0.32;
const MEMORY: f64 = 5.5;
const DELIVERED: f64 = 0.6;

const FILTRATION: f64 = 0.25;
const ONCOTIC_SLOPE: f64 = 4.5;
const DAY_COSINE: f64 = 0.375;
const DAY_SINE: f64 = -0.125;
const MIDDLE: f64 = 0.5;
const RENIN_RATE: f64 = 0.8;
const RENIN_MACULA_GAIN: f64 = 1.4;
const RENIN_SODIUM: f64 = 2.25;
const RENIN_WIDTH: f64 = 0.625;
const RENIN_NERVE_GAIN: f64 = 0.7;
const RENIN_ANGIOTENSIN_GAIN: f64 = 0.35;
const MEMORY_SPEED: f64 = 0.06;
const PRESSURE_CENTER: f64 = 7.0;
const PRESSURE_WIDTH: f64 = 1.6;
const PRESSURE_GAIN: f64 = 0.45;
const ANGIOTENSIN_GAIN: f64 = 0.42;
const ALDOSTERONE_GAIN: f64 = 0.65;
const PEPTIDE_GAIN: f64 = 0.3;
const POWER: f64 = 2.0;
const POTASSIUM_REFERENCE: f64 = 0.2;
const SECRETION_GAIN: f64 = 0.85;
const FLOW_GAIN: f64 = 0.55;
const FLOW: f64 = 0.4;
const FLOW_LEAST: f64 = 0.1;
const FLOW_WIDTH: f64 = 0.05;

fn at() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn site(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(match key {
        GLOMERULAR | PERITUBULAR | MEDULLARY => AnatomyBuilder::new().site::<CapillaryBed>(key, at()?).id(),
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

fn bench() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", at()?).id();
    let artery = map.site::<VesselSegment>(ARTERY, at()?).id();
    let vein = map.site::<VesselSegment>(VEIN, at()?).id();
    let glomerular = map.site::<CapillaryBed>(GLOMERULAR, at()?);
    let peritubular = map.site::<CapillaryBed>(PERITUBULAR, at()?);
    let medullary = map.site::<CapillaryBed>(MEDULLARY, at()?).id();
    let tubule = map.site::<VesselSegment>(TUBULE, at()?).id();
    let duct = map.site::<VesselSegment>(DUCT, at()?).id();
    let nerve = map.site::<Junction>(NERVE, at()?);
    let (filter, around) = (glomerular.id(), peritubular.id());
    for site in [artery, vein, filter, around, medullary, tubule, duct, nerve.id()] {
        map.contain(root, site);
    }
    for (from, to) in [
        (artery, filter),
        (filter, around),
        (around, vein),
        (artery, medullary),
        (medullary, vein),
        (vein, artery),
    ] {
        map.connect(Network::Vascular, from, to);
    }
    map.connect(Network::Urinary, filter, tubule);
    map.connect(Network::Urinary, tubule, duct);
    map.connect(Network::Reclaim, tubule, around);
    map.connect(Network::Reclaim, duct, medullary);
    map.serves(&glomerular, Tissue::Glomerulus);
    map.serves(&peritubular, Tissue::Tubule);
    map.supply(&nerve, &[filter]);
    map.landmark(Landmark::MaculaDensa, tubule, tubule);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(PARTIAL_VOLUME)?)?;
    schema.leave_out(Space::Cells, "a kidney with no cells");
    in_blood!(schema;
        Sodium, Potassium, Chloride, Albumin, AngiotensinII, Aldosterone, NatriureticPeptide
    );
    schema.carry::<Sodium, Urinary>(Space::Lumen);
    schema.carry::<Potassium, Urinary>(Space::Lumen);
    schema.carry::<Chloride, Urinary>(Space::Lumen);
    schema.carry::<AngiotensinII, CapillaryBed>(Space::Interstitium);
    schema.carry::<Aldosterone, CapillaryBed>(Space::Interstitium);
    schema.carry::<NatriureticPeptide, CapillaryBed>(Space::Interstitium);
    schema.carry::<Norepinephrine, Junction>(Space::Cleft);
    schema.carry::<Norepinephrine, Junction>(Space::Bound);
    for bed in [filter, around, medullary] {
        schema.pool::<AngiotensinII>(bed, Space::Bound)?;
    }
    for bed in [around, medullary] {
        schema.pool::<Aldosterone>(bed, Space::Bound)?;
        schema.pool::<NatriureticPeptide>(bed, Space::Bound)?;
    }
    assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Hours, HOUR)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let (row, _) = ports.blood_pressure(&mut cv);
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
        body.add(cv.finish());

        let (mut fl, ports) = body.fluids()?.parts();
        let water = ports.starling(&mut fl);
        water.keeps_back::<Sodium>(&mut fl);
        water.keeps_back::<Potassium>(&mut fl);
        water.keeps_back::<Chloride>(&mut fl);
        water.keeps_back::<Albumin>(&mut fl);
        let still = fl.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Water>>();
            k.finish(zero, fl.every_mode(), class)
        });
        fl.transfer_at(&water, still);
        ng_fluids::volume_hormone_exchange(&mut fl, &ports, &water)?;
        body.add(fl.finish());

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
        let stated = rn.edge_parameter::<TubuleEdge, Rate<Water>>(
            ParameterKey::new("rn.tubular-flow"),
            Admissible::finite(),
        );
        let down = rn.edge_kernel(|mut k| {
            let flow = k.edge_parameter(&stated);
            k.finish(flow, rn.every_mode(), class)
        });
        rn.transfer_along(&tubular, down);
        ng_renal::volume_answer(&mut rn, &ports, &lumen)?;
        body.add(rn.finish());
        body.compile()
    })
}

fn blood(site: &str) -> Option<(f64, f64, f64)> {
    let found = BLOOD.into_iter().find(|&(key, ..)| key == site);
    found.map(|(_, water, pressure, scale)| (water, pressure, scale))
}

fn bed(site: &str) -> (f64, f64) {
    let found = BEDS.into_iter().find(|&(key, ..)| key == site);
    let (_, water, wall) = found.unwrap_or_else(|| panic!("the {site} is no bed of the fixture"));
    (water, wall)
}

fn lumen(site: &str) -> (f64, f64, [f64; 3]) {
    let found = LUMENS.into_iter().find(|&(key, ..)| key == site);
    let (_, water, pressure, ions) = found.unwrap_or_else(|| panic!("the {site} is no lumen of the fixture"));
    (water, pressure, ions)
}

/// The receptor's sites for a hormone at a bed, and what the fixture binds to them.
fn receptor(site: &str, hormone: Species) -> (f64, f64) {
    let found = (RECEPTORS.into_iter()).find(|&(key, species, ..)| key == site && species == hormone);
    let (.., total, bound) = found.unwrap_or_else(|| panic!("the {site} binds no {hormone:?}"));
    (total, bound)
}

fn held(site: &str, space: Space, species: Species) -> f64 {
    let scaled = |table: &[(Species, f64)], scale: f64| {
        let found = table.iter().find(|&&(held, _)| held == species);
        found
            .unwrap_or_else(|| panic!("the {site} holds no {species:?} in its {space:?}"))
            .1
            * scale
    };
    match (space, blood(site)) {
        (Space::Plasma | Space::Lumen, Some((water, ..))) if species == Species::Water => water,
        (Space::Plasma | Space::Lumen, Some((.., scale))) => scaled(&SOLUTES, scale),
        (Space::Interstitium, Some(_)) if species == Species::Water => bed(site).0,
        (Space::Interstitium, Some((.., scale))) => scaled(&TISSUE, scale),
        (Space::Bound, Some(_)) => receptor(site, species).1,
        (Space::Bound | Space::Cleft, None) => AT_THE_NERVE,
        (Space::Lumen, None) => {
            let (water, _, [sodium, potassium, chloride]) = lumen(site);
            match species {
                Species::Water => water,
                Species::Sodium => sodium,
                Species::Potassium => potassium,
                Species::Chloride => chloride,
                _ => panic!("the {site} holds no {species:?}"),
            }
        }
        _ => panic!("the {site} has no {space:?} in the fixture"),
    }
}

/// What the fixture states at one instant. Whatever a test does not name stands at the fixture's own value.
#[derive(Clone)]
struct Point {
    hour: u64,
    /// Norepinephrine's effect at the junction that supplies the glomerular bed.
    nerve: f64,
    /// What the card's memory of the pressure at the tubule's bed holds.
    memory: f64,
    /// The flow down the tubule into the duct.
    delivered: f64,
    keys: Vec<(&'static str, f64)>,
    pressures: Vec<(&'static str, f64)>,
    holds: Vec<(&'static str, Space, Species, f64)>,
}
impl Point {
    fn base() -> Self {
        Self {
            hour: 0,
            nerve: NERVE_EFFECT,
            memory: MEMORY,
            delivered: DELIVERED,
            keys: Vec::new(),
            pressures: Vec::new(),
            holds: Vec::new(),
        }
    }
    fn holding(mut self, site: &'static str, space: Space, species: Species, amount: f64) -> Self {
        self.holds.push((site, space, species, amount));
        self
    }
    /// The blood's pressure at a site.
    fn pressed(mut self, site: &'static str, pressure: f64) -> Self {
        self.pressures.push((site, pressure));
        self
    }
    fn with(mut self, key: &'static str, value: f64) -> Self {
        self.keys.push((key, value));
        self
    }
    fn amount(&self, site: &str, space: Space, species: Species) -> f64 {
        (self.holds.iter())
            .find(|&&(at, within, of, _)| at == site && within == space && of == species)
            .map_or_else(|| held(site, space, species), |&(.., amount)| amount)
    }
    fn concentration(&self, site: &str, space: Space, species: Species) -> f64 {
        self.amount(site, space, species) / (PARTIAL_VOLUME * self.amount(site, space, Species::Water))
    }
    fn pressure(&self, site: &str) -> f64 {
        let stated = self.pressures.iter().find(|&&(at, _)| at == site);
        stated.map_or_else(
            || {
                blood(site)
                    .unwrap_or_else(|| panic!("the {site} holds no blood"))
                    .1
            },
            |&(_, pressure)| pressure,
        )
    }
    fn key(&self, key: &str, stated: f64) -> f64 {
        (self.keys.iter())
            .find(|&&(named, _)| named == key)
            .map_or(stated, |&(_, value)| value)
    }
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

/// One hormone's receptor keys: its sites at each bed that binds it, and its rates and efficacy across the blood.
macro_rules! receptor_keys {
    ($packet:ident, $stated:ident; $($species:ty, $ligand:expr);+) => {$(
        let [sites, on, off, efficacy] = $ligand.keys;
        for (bed, hormone, total, _) in RECEPTORS {
            if hormone == $ligand.species {
                set::<$species>($packet, $stated, sites, Binding::Site(site(bed)?), total)?;
            }
        }
        let blood = Binding::Network(Network::Vascular);
        set::<Affinity<Concentration<$species>>>($packet, $stated, on, blood, $ligand.on)?;
        set::<Rate<Dimensionless>>($packet, $stated, off, blood, $ligand.off)?;
        set::<Dimensionless>($packet, $stated, efficacy, blood, $ligand.efficacy)?;
    )+};
}

fn packet(body: &CompiledBody, point: &Point) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    let mut stated = Vec::new();
    let (p, s, whole) = (&mut packet, &mut stated, Binding::Body);
    for (at, ..) in BLOOD {
        set::<Pressure>(p, s, "cv.pressure", Binding::Site(site(at)?), point.pressure(at))?;
    }
    for (at, _, pressure, _) in LUMENS {
        set::<Pressure>(p, s, "rn.lumen-pressure", Binding::Site(site(at)?), pressure)?;
    }
    let down = Binding::Edge {
        from: site(TUBULE)?,
        to: site(DUCT)?,
    };
    set::<Rate<Water>>(p, s, "rn.tubular-flow", down, point.delivered)?;
    set::<Dimensionless>(p, s, "rc.nerve-effect", Binding::Site(site(NERVE)?), point.nerve)?;
    for (at, _, wall) in BEDS {
        set::<Rate<Water>>(p, s, "fl.ion-exchange", Binding::Site(site(at)?), wall)?;
    }
    receptor_keys!(p, s; AngiotensinII, AT1; Aldosterone, MR; NatriureticPeptide, NPR);

    let filter = Binding::Edge {
        from: site(GLOMERULAR)?,
        to: site(TUBULE)?,
    };
    set::<Conductance<Water>>(p, s, "rn.filtration", filter, FILTRATION)?;
    set::<Quotient<Pressure, Concentration<Albumin>>>(p, s, "rn.oncotic-slope", whole, ONCOTIC_SLOPE)?;
    for edge in &EDGES {
        let along = Binding::Edge {
            from: site(edge.lumen)?,
            to: site(edge.bed)?,
        };
        set::<Rate<Sodium>>(p, s, "rn.sodium-capacity", along, edge.capacity)?;
        set::<Sodium>(p, s, "rn.sodium-half", along, edge.half)?;
        set::<Chloride>(p, s, "rn.chloride-half", along, edge.chloride_half)?;
        let secretion = if edge.lumen == DUCT {
            point.key("rn.potassium-secretion", edge.secretion)
        } else {
            edge.secretion
        };
        set::<Rate<Potassium>>(p, s, "rn.potassium-secretion", along, secretion)?;
    }
    for (key, value) in [
        ("rn.filtration-day-cosine", DAY_COSINE),
        ("rn.filtration-day-sine", DAY_SINE),
        ("rn.feedback-middle", MIDDLE),
        ("rn.renin-macula-gain", RENIN_MACULA_GAIN),
        ("rn.renin-sympathetic-gain", RENIN_NERVE_GAIN),
        ("rn.renin-angiotensin-gain", RENIN_ANGIOTENSIN_GAIN),
        ("rn.reclaim-pressure-gain", PRESSURE_GAIN),
        ("rn.reclaim-angiotensin-gain", ANGIOTENSIN_GAIN),
        ("rn.reclaim-aldosterone-gain", ALDOSTERONE_GAIN),
        ("rn.reclaim-natriuretic-peptide-gain", PEPTIDE_GAIN),
        ("rn.potassium-secretion-power", POWER),
        ("rn.potassium-secretion-aldosterone-gain", SECRETION_GAIN),
        ("rn.potassium-secretion-flow-gain", FLOW_GAIN),
        ("rn.potassium-secretion-flow-least", FLOW_LEAST),
        ("rn.potassium-secretion-flow-width", FLOW_WIDTH),
    ] {
        set::<Dimensionless>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("rn.renin-rate", RENIN_RATE);
    set::<Rate<Renin>>(p, s, key, whole, point.key(key, value))?;
    for (key, value) in [("rn.renin-sodium", RENIN_SODIUM), ("rn.renin-width", RENIN_WIDTH)] {
        set::<Concentration<Sodium>>(p, s, key, whole, point.key(key, value))?;
    }
    let (key, value) = ("rn.peritubular-pressure-speed", MEMORY_SPEED);
    set::<Rate<Dimensionless>>(p, s, key, whole, point.key(key, value))?;
    set::<Pressure>(p, s, "rn.reclaim-pressure", whole, PRESSURE_CENTER)?;
    let (key, value) = ("rn.reclaim-pressure-width", PRESSURE_WIDTH);
    set::<Deviation<Pressure>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("rn.potassium-secretion-reference", POTASSIUM_REFERENCE);
    set::<Concentration<Potassium>>(p, s, key, whole, point.key(key, value))?;
    let (key, value) = ("rn.potassium-secretion-flow", FLOW);
    set::<Rate<Water>>(p, s, key, whole, point.key(key, value))?;
    // No two of the fixture's own values are alike, so a law that reads another's key or site gives another rate.
    let base = Point::base();
    let own = (base.nerve, base.delivered);
    if point.keys.is_empty() && point.pressures.is_empty() && (point.nerve, point.delivered) == own {
        for (at, value) in stated.iter().enumerate() {
            assert!(
                !stated[at + 1..].contains(value),
                "the packet states {value} twice"
            );
        }
    }

    let start = |kind: RowKind| match kind {
        RowKind::Amount { site, space, species } => point.amount(site.key(), space, species),
        RowKind::Memory(_) => point.memory,
        RowKind::Algebraic(_) => 0.0,
    };
    packet.start_rest(body, start, NOTE)?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);
    Ok(packet)
}

/// A fixture's fields each stand one pass behind what they read: a pressure or an effect, then a flow or what the
/// juxtaglomerular cells feel, then arrow 98's row.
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
    /// The rate of what one space of a site holds of a species.
    fn rate(&self, at: &str, within: Space, of: Species) -> f64 {
        self.rates[self.row(at, |kind| {
            matches!(kind, RowKind::Amount { site, space, species }
                if site.key() == at && space == within && species == of)
        })]
    }
    fn memory_rate(&self) -> f64 {
        self.rates[self.row("the pressure memory", |kind| matches!(kind, RowKind::Memory(_)))]
    }
    /// A hormone's effect at a bed, the receptor card's row there.
    fn effect(&self, at: &str, of: &Ligand) -> f64 {
        let local = match of.species {
            Species::AngiotensinII => "effect angiotensin II",
            Species::Aldosterone => "effect aldosterone",
            _ => "effect natriuretic peptide",
        };
        self.held[self.row(local, |kind| {
            matches!(kind, RowKind::Algebraic(Slot { law, at: Context::Site(site) })
                if law.local == local && site.key() == at)
        })]
    }
    /// Arrow 98's row, the rate of renin the kidney secretes.
    fn renin(&self) -> f64 {
        self.held[self.row("arrow 98", |kind| {
            matches!(kind, RowKind::Algebraic(slot)
                if slot.law.local == "renin_secretion" && slot.at == Context::Body)
        })]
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

/// `1 / (1 + exp(-x))`, on the contract's own exponential.
fn logistic(x: f64) -> f64 {
    1.0 / (1.0 + exp(-x))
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

fn falling(what: &str, rates: &[f64]) {
    assert!(
        rates.windows(2).all(|pair| pair[0] > pair[1]),
        "{what} does not fall: {rates:?}"
    );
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

/// Three points no law of the fixture reads alike. The second and third are off the fixture's own in every input a
/// law reads, the second with the duct's plasma so poor in potassium that the duct reclaims it, and the third with
/// so little delivered that the flow factor stands on its floor.
fn points() -> [Point; 3] {
    let base = Point::base();
    let second = Point {
        hour: 6,
        nerve: 0.75,
        memory: 8.5,
        delivered: 0.3,
        ..base.clone()
    }
    .pressed(GLOMERULAR, 14.0)
    .pressed(PERITUBULAR, 9.0)
    .holding(TUBULE, Space::Lumen, Species::Sodium, 4.0)
    .holding(TUBULE, Space::Lumen, Species::Chloride, 1.5)
    .holding(DUCT, Space::Lumen, Species::Potassium, 4.5)
    .holding(GLOMERULAR, Space::Bound, Species::AngiotensinII, 15.0)
    .holding(PERITUBULAR, Space::Bound, Species::AngiotensinII, 2.0)
    .holding(PERITUBULAR, Space::Bound, Species::Aldosterone, 12.0)
    .holding(MEDULLARY, Space::Bound, Species::NatriureticPeptide, 1.0)
    .holding(MEDULLARY, Space::Plasma, Species::Potassium, 1.0)
    .holding(PERITUBULAR, Space::Interstitium, Species::AngiotensinII, 5.0)
    .holding(MEDULLARY, Space::Interstitium, Species::Water, 25.0);
    let third = Point {
        hour: 18,
        nerve: 0.0,
        memory: 2.0,
        delivered: 0.05,
        ..base.clone()
    }
    .with("rn.potassium-secretion-power", 3.0)
    .with("rn.potassium-secretion-flow-gain", 1.5)
    .holding(GLOMERULAR, Space::Plasma, Species::Water, 50.0)
    .holding(GLOMERULAR, Space::Plasma, Species::Albumin, 10.0)
    .holding(DUCT, Space::Lumen, Species::Sodium, 20.0)
    .holding(DUCT, Space::Lumen, Species::Chloride, 0.25)
    .holding(MEDULLARY, Space::Bound, Species::Aldosterone, 22.0)
    .holding(MEDULLARY, Space::Bound, Species::AngiotensinII, 1.0)
    .holding(PERITUBULAR, Space::Bound, Species::NatriureticPeptide, 11.0)
    .holding(PERITUBULAR, Space::Plasma, Species::Aldosterone, 0.125)
    .holding(GLOMERULAR, Space::Interstitium, Species::NatriureticPeptide, 40.0);
    [base, second, third]
}

/// Research 02: `E = eps theta / (1 + (eps - 1) theta)` with `theta = B / R`, written in amounts.
fn effect(point: &Point, at: &str, of: &Ligand) -> f64 {
    let (total, _) = receptor(at, of.species);
    let bound = point.amount(at, Space::Bound, of.species);
    of.efficacy * bound / ((total - bound) + of.efficacy * bound)
}

/// The weighted occupancy, what is left empty, their sum and the quotient. An effect is under one.
const EFFECT_OPERATIONS: u32 = 4;
/// A difference over a width, its logistic, which is the contract's exponential within a unit in its last place and
/// a sum and a quotient, and the middle taken from it. The difference over the width stays under four in the
/// fixture, where the logistic's slope carries its rounding into the result as less than its own.
const SHIFT_OPERATIONS: u32 = 2 + 4 + 1;
/// An amount over its water's volume.
const CONCENTRATION_OPERATIONS: u32 = 2;

/// Research 02's mass action, `k_on c (R - B) - k_off B`, with `c` the plasma's concentration of the hormone. Beside
/// it, the size of its terms.
fn binding(point: &Point, at: &str, of: &Ligand) -> [f64; 2] {
    let free = point.concentration(at, Space::Plasma, of.species);
    let (total, _) = receptor(at, of.species);
    let bound = point.amount(at, Space::Bound, of.species);
    [
        of.on * free * (total - bound) - of.off * bound,
        of.on * free * (total + bound) + of.off * bound,
    ]
}

/// The concentration, the empty sites, the two products of the meeting, the unbinding and the difference.
const BINDING_OPERATIONS: u32 = CONCENTRATION_OPERATIONS + 5;

/// The fluids card's crossing, `g (H_p / W_p - H_i / W_i)`: each side's hormone for each water it holds.
fn crossing(point: &Point, at: &str, hormone: Species) -> [f64; 2] {
    let per_water = |space| point.amount(at, space, hormone) / point.amount(at, space, Species::Water);
    let (inside, outside) = (per_water(Space::Plasma), per_water(Space::Interstitium));
    let wall = bed(at).1;
    [wall * (inside - outside), wall * (inside + outside)]
}

/// The two quotients, their difference and the conductance.
const CROSSING_OPERATIONS: u32 = 4;

/// The slice's filtration, `K_f (P_g - P_t - s c_alb)`, scaled by research 14's `1 + a_g cos(ω t - φ_g)`, the cosine
/// split into the two amplitudes the law takes.
fn filtration(point: &Point) -> [f64; 2] {
    let albumin = point.concentration(GLOMERULAR, Space::Plasma, Species::Albumin);
    let (inside, outside) = (point.pressure(GLOMERULAR), lumen(TUBULE).1);
    let [cosine, sine] = phase(point.hour);
    let (a_c, a_s) = (
        point.key("rn.filtration-day-cosine", DAY_COSINE),
        point.key("rn.filtration-day-sine", DAY_SINE),
    );
    let plain = FILTRATION * (inside - outside - ONCOTIC_SLOPE * albumin);
    let size = FILTRATION * (inside.abs() + outside.abs() + ONCOTIC_SLOPE * albumin);
    [
        plain * (1.0 + a_c * cosine + a_s * sine),
        size * (1.0 + a_c.abs() + a_s.abs()),
    ]
}

/// The head, the albumin's concentration and its pull, the net pressure and the coefficient, three for each of the
/// clock's two terms, and one for the row the flow is read through.
const FILTRATION_OPERATIONS: u32 = 1 + CONCENTRATION_OPERATIONS + 3 + 6 + 1;

/// Research 14: `R = R0 f_md (1 + S_b E_b1) (1 - S_A E_AT1)`, with `f_md = 1 + S_md (logistic((x0 - x) / m) - 0.5)`.
fn renin(point: &Point) -> [f64; 2] {
    let seen = point.concentration(TUBULE, Space::Lumen, Species::Sodium);
    let by_macula = 1.0 + RENIN_MACULA_GAIN * (logistic((RENIN_SODIUM - seen) / RENIN_WIDTH) - MIDDLE);
    let by_nerve = 1.0 + RENIN_NERVE_GAIN * point.nerve;
    let by_angiotensin = 1.0 - RENIN_ANGIOTENSIN_GAIN * effect(point, GLOMERULAR, &AT1);
    let size = RENIN_RATE
        * (1.0 + RENIN_MACULA_GAIN * (1.0 + MIDDLE))
        * (1.0 + RENIN_NERVE_GAIN * point.nerve.abs())
        * (1.0 + RENIN_ANGIOTENSIN_GAIN);
    [RENIN_RATE * by_macula * by_nerve * by_angiotensin, size]
}

/// The macula densa's concentration and its factor, the nerve's factor, angiotensin II's effect and its factor, the
/// three products, and one for each of the two rows the rate passes through.
const RENIN_OPERATIONS: u32 =
    CONCENTRATION_OPERATIONS + SHIFT_OPERATIONS + 2 + 2 + EFFECT_OPERATIONS + 2 + 3 + 2;

/// The slice's saturable crossing of a species beside sodium, `J A_q / (K + A)` with its chloride factor.
fn crossed(point: &Point, edge: &Edge, species: Species) -> f64 {
    let in_lumen = |species| point.amount(edge.lumen, Space::Lumen, species);
    let gate = in_lumen(Species::Chloride) / (in_lumen(Species::Chloride) + edge.chloride_half);
    edge.capacity * in_lumen(species) / (in_lumen(Species::Sodium) + edge.half) * gate
}

/// The two sums, the two quotients and the two products.
const CROSSED_OPERATIONS: u32 = 6;

/// Research 14: the slice's crossing with its capacity scaled, `J = J0 f_P (1 + S_II E_AT1) (1 + S_al E_MR)
/// (1 - S_np E_NP)`, with `f_P = 1 + S_P (logistic((P0 - P) / m) - 0.5)` and `P` the card's memory of the pressure.
fn sodium(point: &Point, edge: &Edge) -> [f64; 2] {
    let plain = crossed(point, edge, Species::Sodium);
    let by_pressure =
        1.0 + PRESSURE_GAIN * (logistic((PRESSURE_CENTER - point.memory) / PRESSURE_WIDTH) - MIDDLE);
    let by_angiotensin = 1.0 + ANGIOTENSIN_GAIN * effect(point, edge.bed, &AT1);
    let by_aldosterone = 1.0 + ALDOSTERONE_GAIN * effect(point, edge.bed, &MR);
    let by_peptide = 1.0 - PEPTIDE_GAIN * effect(point, edge.bed, &NPR);
    let size = plain
        * (1.0 + PRESSURE_GAIN * (1.0 + MIDDLE))
        * (1.0 + ANGIOTENSIN_GAIN)
        * (1.0 + ALDOSTERONE_GAIN)
        * (1.0 + PEPTIDE_GAIN);
    [
        plain * by_pressure * by_angiotensin * by_aldosterone * by_peptide,
        size,
    ]
}

/// The crossing, the pressure's factor, each hormone's effect and its factor, and the four products.
const SODIUM_OPERATIONS: u32 = CROSSED_OPERATIONS + SHIFT_OPERATIONS + 2 + 3 * (EFFECT_OPERATIONS + 2) + 4;

/// The flow into an edge's lumen: filtration into the tubule, and into the duct the flow the fixture states.
fn delivered(point: &Point, edge: &Edge) -> f64 {
    if edge.lumen == TUBULE {
        filtration(point)[0]
    } else {
        point.delivered
    }
}

/// Research 14: `J_K = J1 exp(n ln(c_K / c_ref)) (1 + S_al E_MR) f_q`, with `f_q = smooth_max(1 + S_q (q / q_ref - 1),
/// f_min, w)`, scaled by the donor plasma-chloride safeguard `A_Cl / (K_Cl + A_Cl)` and taken from potassium's
/// crossing. The fixture's powers are whole, so the test multiplies. Beside the net rate, the size of its terms.
fn potassium(point: &Point, edge: &Edge) -> [f64; 2] {
    let back = crossed(point, edge, Species::Potassium);
    let over = point.concentration(edge.bed, Space::Plasma, Species::Potassium) / POTASSIUM_REFERENCE;
    let power = point.key("rn.potassium-secretion-power", POWER);
    let by_potassium = if power.to_bits() == 2.0_f64.to_bits() {
        over * over
    } else if power.to_bits() == 3.0_f64.to_bits() {
        over * over * over
    } else {
        panic!("the fixture raises potassium to 2 or 3, not to {power}")
    };
    let by_aldosterone = 1.0 + SECRETION_GAIN * effect(point, edge.bed, &MR);
    let gain = point.key("rn.potassium-secretion-flow-gain", FLOW_GAIN);
    let flow = delivered(point, edge) / FLOW;
    let by_flow = smooth_max(1.0 + gain * (flow - 1.0), FLOW_LEAST, FLOW_WIDTH);
    let flow_size = 1.0 + gain * (flow.abs() + 1.0) + FLOW_LEAST + FLOW_WIDTH;
    let plasma_cl = point.amount(edge.bed, Space::Plasma, Species::Chloride);
    let cl_gate = plasma_cl / (edge.chloride_half + plasma_cl);
    let secreted = edge.secretion * by_potassium * by_aldosterone * by_flow * cl_gate;
    let size = back + edge.secretion * by_potassium * (1.0 + SECRETION_GAIN) * flow_size;
    [back - secreted, size]
}

/// The plasma's concentration over its reference is three operations, and the power carries each of them once for
/// each time it multiplies, at most three. The law's own power is a logarithm, a product and an exponential: the
/// fixture keeps `n ln(c_K / c_ref)` under three, so the logarithm's and the product's rounding reach the result as
/// under two units in its last place each, and the exponential adds one.
const POWER_OPERATIONS: u32 = 3 * (CONCENTRATION_OPERATIONS + 1) + 6;
/// The crossing, the power, aldosterone's effect and its factor, the flow factor's four and its smooth maximum's
/// eight, the plasma-chloride gate's three, the three products of the secreted rate with one for the flow read through
/// its row, and the difference.
const POTASSIUM_OPERATIONS: u32 =
    CROSSED_OPERATIONS + POWER_OPERATIONS + EFFECT_OPERATIONS + 2 + 4 + 8 + 3 + 3 + 1 + 1;

fn hormone_crosses(hormone: Species) -> Result<(), InitializationFailure> {
    let body = bench()?;
    for point in points() {
        let read = read(&body, &point)?;
        for (at, ..) in BEDS {
            near(
                &format!("{hormone:?} into the {at}'s tissue"),
                read.rate(at, Space::Interstitium, hormone),
                crossing(&point, at, hormone),
                CROSSING_OPERATIONS,
            );
        }
    }
    let mut rates = Vec::new();
    for outside in [0.25, 2.0, 16.0] {
        let point = Point::base().holding(PERITUBULAR, Space::Interstitium, hormone, outside);
        rates.push(read(&body, &point)?.rate(PERITUBULAR, Space::Interstitium, hormone));
    }
    falling(
        &format!("{hormone:?} into a tissue that holds more of it"),
        &rates,
    );
    assert!(
        rates[0] > 0.0 && rates[2] < 0.0,
        "{hormone:?} does not cross down its concentration: {rates:?}"
    );
    Ok(())
}

#[test]
fn angiotensin_ii_crosses_each_capillary_wall_down_its_concentration() -> Result<(), InitializationFailure> {
    hormone_crosses(Species::AngiotensinII)
}

#[test]
fn aldosterone_crosses_each_capillary_wall_down_its_concentration() -> Result<(), InitializationFailure> {
    hormone_crosses(Species::Aldosterone)
}

#[test]
fn the_natriuretic_peptide_crosses_each_capillary_wall_down_its_concentration()
-> Result<(), InitializationFailure> {
    hormone_crosses(Species::NatriureticPeptide)
}

/// Each bed that binds the hormone, at each of the fixture's points.
fn at_each_receptor(
    of: &Ligand,
    check: impl Fn(&Point, &Read, &'static str),
) -> Result<(), InitializationFailure> {
    let body = bench()?;
    for point in points() {
        let read = read(&body, &point)?;
        for (at, hormone, ..) in RECEPTORS {
            if hormone == of.species {
                check(&point, &read, at);
            }
        }
    }
    Ok(())
}

fn hormone_binds(of: &Ligand) -> Result<(), InitializationFailure> {
    at_each_receptor(of, |point, read, at| {
        near(
            &format!("{:?} binding at the {at}", of.species),
            read.rate(at, Space::Bound, of.species),
            binding(point, at, of),
            BINDING_OPERATIONS,
        );
    })?;
    let body = bench()?;
    let mut rates = Vec::new();
    for free in [0.5, 4.0, 32.0] {
        let point = Point::base().holding(MEDULLARY, Space::Plasma, of.species, free);
        rates.push(read(&body, &point)?.rate(MEDULLARY, Space::Bound, of.species));
    }
    rising(
        &format!("{:?} binding as its plasma holds more", of.species),
        &rates,
    );
    Ok(())
}

fn hormone_acts(of: &Ligand) -> Result<(), InitializationFailure> {
    at_each_receptor(of, |point, read, at| {
        let want = effect(point, at, of);
        near(
            &format!("{:?}'s effect at the {at}", of.species),
            read.effect(at, of),
            [want, 1.0],
            EFFECT_OPERATIONS,
        );
        assert!(
            0.0 < want && want < 1.0,
            "the fixture's occupancy gives the effect {want}"
        );
    })
}

#[test]
fn angiotensin_ii_binds_by_mass_action_on_its_plasma_concentration() -> Result<(), InitializationFailure> {
    hormone_binds(&AT1)
}

#[test]
fn aldosterone_binds_by_mass_action_on_its_plasma_concentration() -> Result<(), InitializationFailure> {
    hormone_binds(&MR)
}

#[test]
fn the_natriuretic_peptide_binds_by_mass_action_on_its_plasma_concentration()
-> Result<(), InitializationFailure> {
    hormone_binds(&NPR)
}

#[test]
fn angiotensin_iis_effect_is_research_02s_form_of_its_occupancy() -> Result<(), InitializationFailure> {
    hormone_acts(&AT1)
}

#[test]
fn aldosterones_effect_is_research_02s_form_of_its_occupancy() -> Result<(), InitializationFailure> {
    hormone_acts(&MR)
}

#[test]
fn the_natriuretic_peptides_effect_is_research_02s_form_of_its_occupancy() -> Result<(), InitializationFailure>
{
    hormone_acts(&NPR)
}

/// What leaves the glomerular bed's plasma by the filter. The circulation stands still.
fn filtered(body: &CompiledBody, point: &Point) -> Result<f64, InitializationFailure> {
    Ok(-read(body, point)?.rate(GLOMERULAR, Space::Plasma, Species::Water))
}

#[test]
fn filtration_is_the_slices_form_scaled_by_the_clock_at_four_times_of_day()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    for hour in [0, 6, 12, 18] {
        for point in points() {
            let point = Point { hour, ..point };
            near(
                "filtration",
                filtered(&body, &point)?,
                filtration(&point),
                FILTRATION_OPERATIONS,
            );
        }
    }
    Ok(())
}

#[test]
fn between_two_times_of_day_filtration_differs_only_by_the_clocks_factor_on_its_coefficient()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let flat = Point::base()
        .with("rn.filtration-day-cosine", 0.0)
        .with("rn.filtration-day-sine", 0.0);
    let plain = filtered(&body, &flat)?;
    let at_six = filtered(
        &body,
        &Point {
            hour: 6,
            ..flat.clone()
        },
    )?;
    assert_eq!(
        plain.to_bits(),
        at_six.to_bits(),
        "with no amplitude the clock moves the rate"
    );
    assert!(plain > 0.0, "the fixture's glomerular bed filters nothing");
    for (hour, factor) in [
        (0, 1.0 + DAY_COSINE),
        (6, 1.0 + DAY_SINE),
        (12, 1.0 - DAY_COSINE),
        (18, 1.0 - DAY_SINE),
    ] {
        let clocked = filtered(
            &body,
            &Point {
                hour,
                ..Point::base()
            },
        )?;
        near(
            "filtration over its plain rate",
            clocked / plain,
            [factor, factor],
            8,
        );
    }
    Ok(())
}

#[test]
fn the_pressure_memory_follows_the_bloods_pressure_at_the_tubules_bed() -> Result<(), InitializationFailure> {
    let body = bench()?;
    for (pressure, memory) in [(6.0, MEMORY), (15.0, 2.0), (3.0, 11.0)] {
        let point = Point {
            memory,
            ..Point::base()
        }
        .pressed(PERITUBULAR, pressure);
        let want = [
            MEMORY_SPEED * (pressure - memory),
            MEMORY_SPEED * (pressure + memory),
        ];
        near("the memory's rate", read(&body, &point)?.memory_rate(), want, 2);
    }
    let mut rates = Vec::new();
    for pressure in [2.0, 6.0, 13.0] {
        let point = Point::base().pressed(PERITUBULAR, pressure);
        rates.push(read(&body, &point)?.memory_rate());
    }
    rising("the memory's rate as the bed's pressure rises", &rates);
    assert!(
        rates[0] < 0.0 && rates[2] > 0.0,
        "the memory does not close on the pressure: {rates:?}"
    );
    Ok(())
}

#[test]
fn the_pressure_memory_reads_the_tubules_bed_and_no_other_site() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let own = read(&body, &Point::base())?.memory_rate();
    let elsewhere = Point::base()
        .pressed(ARTERY, 31.0)
        .pressed(VEIN, 1.0)
        .pressed(GLOMERULAR, 22.0)
        .pressed(MEDULLARY, 17.0);
    assert_eq!(
        own.to_bits(),
        read(&body, &elsewhere)?.memory_rate().to_bits(),
        "another site's pressure moves the memory"
    );
    Ok(())
}

/// What an edge's bed gains of a species from the lumen. Nothing else moves the bed's plasma.
fn reclaimed(read: &Read, edge: &Edge, species: Species) -> f64 {
    read.rate(edge.bed, Space::Plasma, species)
}

#[test]
fn sodium_is_reclaimed_at_research_14s_form_on_each_edge() -> Result<(), InitializationFailure> {
    let body = bench()?;
    for point in points() {
        let read = read(&body, &point)?;
        for edge in &EDGES {
            near(
                &format!("sodium's reclaim from the {}", edge.lumen),
                reclaimed(&read, edge, Species::Sodium),
                sodium(&point, edge),
                SODIUM_OPERATIONS,
            );
        }
    }
    Ok(())
}

/// On each edge, the reclaim of a species as its bed binds each amount of one hormone in turn, all else as the
/// fixture has it.
fn as_the_bed_binds(
    species: Species,
    hormone: Species,
    amounts: [f64; 3],
) -> Result<[Vec<f64>; 2], InitializationFailure> {
    let body = bench()?;
    let mut rates = [Vec::new(), Vec::new()];
    for (edge, rates) in EDGES.iter().zip(&mut rates) {
        for bound in amounts {
            let point = Point::base().holding(edge.bed, Space::Bound, hormone, bound);
            rates.push(reclaimed(&read(&body, &point)?, edge, species));
        }
    }
    Ok(rates)
}

#[test]
fn sodiums_reclaim_rises_as_angiotensin_iis_effect_rises_alone() -> Result<(), InitializationFailure> {
    for rates in as_the_bed_binds(Species::Sodium, Species::AngiotensinII, [2.0, 9.0, 16.0])? {
        rising("sodium's reclaim", &rates);
    }
    Ok(())
}

#[test]
fn sodiums_reclaim_rises_as_aldosterones_effect_rises_alone() -> Result<(), InitializationFailure> {
    for rates in as_the_bed_binds(Species::Sodium, Species::Aldosterone, [1.0, 6.0, 12.0])? {
        rising("sodium's reclaim", &rates);
    }
    Ok(())
}

#[test]
fn sodiums_reclaim_falls_as_the_natriuretic_peptides_effect_rises_alone() -> Result<(), InitializationFailure>
{
    for rates in as_the_bed_binds(Species::Sodium, Species::NatriureticPeptide, [1.0, 3.0, 9.0])? {
        falling("sodium's reclaim", &rates);
    }
    Ok(())
}

#[test]
fn sodiums_reclaim_falls_as_the_pressure_memory_rises_alone() -> Result<(), InitializationFailure> {
    let body = bench()?;
    for edge in &EDGES {
        let mut rates = Vec::new();
        for memory in [2.0, MEMORY, 8.5, 12.0] {
            let point = Point {
                memory,
                ..Point::base()
            };
            rates.push(reclaimed(&read(&body, &point)?, edge, Species::Sodium));
        }
        falling("sodium's reclaim", &rates);
    }
    Ok(())
}

#[test]
fn sodiums_reclaim_reads_the_memory_and_not_the_instants_pressure() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let another_instant = Point::base().pressed(PERITUBULAR, 19.0).pressed(MEDULLARY, 0.5);
    let (own, other) = (read(&body, &Point::base())?, read(&body, &another_instant)?);
    for edge in &EDGES {
        assert_eq!(
            reclaimed(&own, edge, Species::Sodium).to_bits(),
            reclaimed(&other, edge, Species::Sodium).to_bits(),
            "the instant's pressure moves the reclaim from the {}",
            edge.lumen
        );
    }
    Ok(())
}

#[test]
fn potassiums_reclaim_is_its_crossing_less_research_14s_secretion_on_each_edge()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let mut ducts = Vec::new();
    for point in points() {
        let read = read(&body, &point)?;
        for edge in &EDGES {
            near(
                &format!("potassium's reclaim from the {}", edge.lumen),
                reclaimed(&read, edge, Species::Potassium),
                potassium(&point, edge),
                POTASSIUM_OPERATIONS,
            );
        }
        ducts.push(reclaimed(&read, &EDGES[1], Species::Potassium));
    }
    assert!(
        ducts[0] < 0.0 && ducts[1] > 0.0,
        "the duct neither secretes at the first point nor reclaims at the second: {ducts:?}"
    );
    Ok(())
}

/// The duct's potassium, bed's gain from the lumen, as one input takes each value in turn. Less of it is more
/// secreted: nothing here moves the crossing.
fn duct_potassium(points: impl IntoIterator<Item = Point>) -> Result<Vec<f64>, InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for point in points {
        rates.push(reclaimed(&read(&body, &point)?, &EDGES[1], Species::Potassium));
    }
    Ok(rates)
}

#[test]
fn potassiums_secretion_rises_as_aldosterones_effect_rises_alone() -> Result<(), InitializationFailure> {
    let bound = [1.0, 10.0, 20.0];
    let rates = duct_potassium(
        bound.map(|bound| Point::base().holding(MEDULLARY, Space::Bound, Species::Aldosterone, bound)),
    )?;
    falling("what the duct's bed gains of potassium", &rates);
    Ok(())
}

#[test]
fn potassiums_secretion_rises_as_the_plasmas_potassium_rises_alone() -> Result<(), InitializationFailure> {
    let held = [1.0, 3.0, 6.0, 9.0];
    let rates = duct_potassium(
        held.map(|held| Point::base().holding(MEDULLARY, Space::Plasma, Species::Potassium, held)),
    )?;
    falling("what the duct's bed gains of potassium", &rates);
    Ok(())
}

#[test]
fn potassiums_secretion_rises_as_more_is_delivered_alone() -> Result<(), InitializationFailure> {
    let rates = duct_potassium([0.2, DELIVERED, 1.2].map(|delivered| Point {
        delivered,
        ..Point::base()
    }))?;
    falling("what the duct's bed gains of potassium", &rates);
    Ok(())
}

/// Sodium's rate and potassium's net rate each carry one positive charge and chloride's one negative, so the edge
/// moves no charge when the three sum to nothing. The test's sum and the law's each round once.
#[test]
fn on_each_edge_chloride_is_reclaimed_at_sodiums_rate_plus_potassiums_net_rate()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    for point in points() {
        let read = read(&body, &point)?;
        for edge in &EDGES {
            let [sodium, potassium, chloride] = [Species::Sodium, Species::Potassium, Species::Chloride]
                .map(|species| reclaimed(&read, edge, species));
            near(
                &format!("the charge the edge from the {} moves", edge.lumen),
                sodium + potassium - chloride,
                [0.0, sodium.abs() + potassium.abs() + chloride.abs()],
                2,
            );
            assert!(chloride.abs() > 0.0, "the edge moves no chloride");
        }
    }
    Ok(())
}

#[test]
fn renin_is_secreted_at_research_14s_form() -> Result<(), InitializationFailure> {
    let body = bench()?;
    for point in points() {
        near(
            "renin's secretion",
            read(&body, &point)?.renin(),
            renin(&point),
            RENIN_OPERATIONS,
        );
    }
    Ok(())
}

fn renin_at(points: impl IntoIterator<Item = Point>) -> Result<Vec<f64>, InitializationFailure> {
    let body = bench()?;
    let mut rates = Vec::new();
    for point in points {
        rates.push(read(&body, &point)?.renin());
    }
    Ok(rates)
}

#[test]
fn renin_rises_as_the_macula_densa_sees_less_sodium_alone() -> Result<(), InitializationFailure> {
    let held = [20.0, 12.0, 6.0, 2.0];
    let rates =
        renin_at(held.map(|held| Point::base().holding(TUBULE, Space::Lumen, Species::Sodium, held)))?;
    rising("renin's secretion", &rates);
    Ok(())
}

#[test]
fn renin_rises_as_norepinephrines_effect_at_the_junction_rises_alone() -> Result<(), InitializationFailure> {
    let rates = renin_at([0.0, NERVE_EFFECT, 0.8].map(|nerve| Point {
        nerve,
        ..Point::base()
    }))?;
    rising("renin's secretion", &rates);
    Ok(())
}

#[test]
fn renin_falls_as_angiotensin_iis_effect_at_the_glomerular_bed_rises_alone()
-> Result<(), InitializationFailure> {
    let bound = [1.0, 4.0, 12.0];
    let rates = renin_at(
        bound.map(|bound| Point::base().holding(GLOMERULAR, Space::Bound, Species::AngiotensinII, bound)),
    )?;
    falling("renin's secretion", &rates);
    Ok(())
}

#[test]
fn renin_reads_no_pressure() -> Result<(), InitializationFailure> {
    let another = Point {
        memory: 12.0,
        ..Point::base()
    }
    .pressed(ARTERY, 31.0)
    .pressed(VEIN, 1.0)
    .pressed(GLOMERULAR, 22.0)
    .pressed(PERITUBULAR, 19.0)
    .pressed(MEDULLARY, 17.0);
    let rates = renin_at([Point::base(), another])?;
    assert_eq!(
        rates[0].to_bits(),
        rates[1].to_bits(),
        "a pressure moves renin's secretion"
    );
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
fn a_zero_width_speed_reference_or_power_is_refused() -> Result<(), InitializationFailure> {
    let positive = [
        "rn.renin-sodium",
        "rn.renin-width",
        "rn.peritubular-pressure-speed",
        "rn.reclaim-pressure-width",
        "rn.potassium-secretion-power",
        "rn.potassium-secretion-reference",
        "rn.potassium-secretion-flow",
        "rn.potassium-secretion-flow-width",
    ];
    each_refused(&positive, 0.0)
}

#[test]
fn a_negative_rate_gain_or_floor_is_refused() -> Result<(), InitializationFailure> {
    let at_or_above_zero = [
        "rn.renin-rate",
        "rn.renin-macula-gain",
        "rn.renin-sympathetic-gain",
        "rn.renin-angiotensin-gain",
        "rn.reclaim-pressure-gain",
        "rn.reclaim-angiotensin-gain",
        "rn.reclaim-aldosterone-gain",
        "rn.reclaim-natriuretic-peptide-gain",
        "rn.potassium-secretion-aldosterone-gain",
        "rn.potassium-secretion-flow-gain",
        "rn.potassium-secretion-flow-least",
        "rn.feedback-middle",
    ];
    each_refused(&at_or_above_zero, -0.0625)
}

#[test]
fn a_gain_that_could_turn_a_rate_negative_is_refused_over_one() -> Result<(), InitializationFailure> {
    let at_most_one = [
        "rn.renin-angiotensin-gain",
        "rn.reclaim-natriuretic-peptide-gain",
        "rn.feedback-middle",
    ];
    each_refused(&at_most_one, 1.0625)
}

#[test]
fn off_axis_filtration_clock_stays_positive_for_safe_amplitudes_and_reverses_outside_unit_disk()
-> Result<(), InitializationFailure> {
    let body = bench()?;
    let at_time = |cosine: f64, sine: f64, hour: u64| -> Result<f64, InitializationFailure> {
        let point = Point {
            hour,
            ..Point::base()
                .with("rn.filtration-day-cosine", cosine)
                .with("rn.filtration-day-sine", sine)
        };
        filtered(&body, &point)
    };
    assert!(at_time(0.0, 0.0, 15)? > 0.0);
    assert!(at_time(0.375, -0.125, 15)? > 0.0);
    assert_eq!(at_time(1.0, 0.0, 12)?, 0.0);
    assert!(at_time(0.75, 0.75, 15)? < 0.0);
    Ok(())
}

#[test]
fn sodium_pressure_factor_stays_positive_under_safe_packet_gains() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let edge = &EDGES[0];
    for memory in [0.0, 6.0, 15.0, 100.0] {
        let point = Point {
            memory,
            ..Point::base()
                .with("rn.reclaim-pressure-gain", 0.25)
                .with("rn.reclaim-natriuretic-peptide-gain", 0.5)
                .with("rn.feedback-middle", 0.5)
        };
        let rate = -read(&body, &point)?.rate(edge.lumen, Space::Lumen, Species::Sodium);
        assert!(
            rate > 0.0,
            "expected positive reclaim at memory {memory}, got {rate}"
        );
    }
    Ok(())
}

#[test]
fn empty_plasma_chloride_stops_potassium_and_chloride_secretion() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let point = Point::base()
        .holding(MEDULLARY, Space::Plasma, Species::Chloride, 0.0)
        .holding(DUCT, Space::Lumen, Species::Chloride, 0.0);
    let r = read(&body, &point)?;
    let k_rate = r.rate(MEDULLARY, Space::Plasma, Species::Potassium);
    let cl_rate = r.rate(MEDULLARY, Space::Plasma, Species::Chloride);
    assert_eq!(k_rate, 0.0, "empty donor plasma Cl must stop K secretion");
    assert_eq!(cl_rate, 0.0, "empty donor plasma Cl must stop Cl withdrawal");
    Ok(())
}

#[test]
fn nearly_empty_plasma_chloride_scales_secretion_proportionally() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let edge = &EDGES[1];
    let tiny_cl = 1e-6;
    let base_point = Point::base().holding(DUCT, Space::Lumen, Species::Chloride, 0.0);
    let tiny_point = base_point
        .clone()
        .holding(MEDULLARY, Space::Plasma, Species::Chloride, tiny_cl);
    let base_r = read(&body, &base_point)?;
    let tiny_r = read(&body, &tiny_point)?;
    let base_cl_loss = -base_r.rate(MEDULLARY, Space::Plasma, Species::Chloride);
    let tiny_cl_loss = -tiny_r.rate(MEDULLARY, Space::Plasma, Species::Chloride);
    let want = potassium(&tiny_point, edge);
    let k_reclaimed = reclaimed(&tiny_r, edge, Species::Potassium);
    near(
        "nearly empty donor K secretion",
        k_reclaimed,
        want,
        POTASSIUM_OPERATIONS,
    );
    assert!(
        tiny_cl_loss > 0.0
            && tiny_cl_loss < base_cl_loss
            && tiny_cl_loss <= (tiny_cl / edge.chloride_half) * (base_cl_loss * 2.0),
        "tiny plasma Cl loss {tiny_cl_loss:e} must scale down sharply from base {base_cl_loss:e}"
    );
    Ok(())
}

#[test]
fn zero_plasma_potassium_refuses_secretion_even_when_capacity_is_zero() -> Result<(), InitializationFailure> {
    let body = bench()?;
    let rows: Vec<RowKind> = body.rows().iter().map(|row| row.kind()).collect();
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::MIN.saturating_add(SECOND - 1))?;
    for capacity in [0.0, 1.0] {
        let point = Point::base()
            .holding(MEDULLARY, Space::Plasma, Species::Potassium, 0.0)
            .with("rn.potassium-secretion", capacity);
        let probe = Probe {
            inner: ReferenceIntegrator::new(SECOND),
            algebraic: (rows.iter())
                .map(|kind| matches!(kind, RowKind::Algebraic(_)))
                .collect(),
            out: RefCell::new(None),
        };
        let admitted = admit_solved(
            &body,
            packet(&body, &point)?,
            clock(point.hour)?,
            &probe,
            &lens,
            &store,
        );
        match admitted {
            Err(InitializationFailure::Undefined { law }) => {
                assert_eq!(
                    (law.owner, law.local),
                    (Renal::CARD, "reclaim chloride"),
                    "expected RN:reclaim chloride refusal at potassium-secretion={capacity}, got {law:?}"
                );
            }
            Err(other) => {
                panic!("expected Undefined refusal at potassium-secretion={capacity}, got {other:?}")
            }
            Ok(_) => panic!("expected Undefined refusal at potassium-secretion={capacity}, got Ok"),
        }
    }
    let zero_cap = read(&body, &Point::base().with("rn.potassium-secretion", 0.0))?;
    let high_cap = read(&body, &Point::base().with("rn.potassium-secretion", 1.0))?;
    assert!(
        reclaimed(&high_cap, &EDGES[1], Species::Potassium)
            < reclaimed(&zero_cap, &EDGES[1], Species::Potassium),
        "positive-potassium control must show duct secretion override changes net reclaim"
    );
    Ok(())
}
