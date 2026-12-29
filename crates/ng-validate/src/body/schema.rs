use super::anatomy::{at, body_anatomy};
use ng_contract::*;

macro_rules! placements {
    ($schema:ident; $([$($species:ident),+] in $places:tt;)+) => {
        $($(placements!(@one $schema, $species, $places);)+)+
    };
    (@one $schema:ident, $species:ident, [$($set:ty: $space:ident),+]) => {
        $($schema.carry::<$species, $set>(Space::$space);)+
    };
}

macro_rules! processes {
    ($schema:ident; $($site:ident in $space:ident: [$($process:ty),+ $(,)?];)+) => {
        $($($schema.process::<$process>($site, Space::$space)?;)+)+
    };
}

/// Each fuel's energy content, plainly synthetic. The four the liver's reactions add are set so that each of its
/// reactions warms its bed.
pub(super) const GLUCOSE_ENERGY: f64 = 100_000.0;
pub(super) const FAT_ENERGY: f64 = 300_000.0;
pub(super) const LACTATE_ENERGY: f64 = 45_000.0;
const GLYCOGEN_ENERGY: f64 = 101_000.0;
const GLYCEROL_ENERGY: f64 = 62_000.0;
const AMINO_ACID_ENERGY: f64 = 60_000.0;
const UREA_ENERGY: f64 = 20_000.0;

fn site<C: SiteClass>(key: &'static str) -> Result<SiteId, AdmissionError> {
    Ok(AnatomyBuilder::new().site::<C>(key, at(0.0)?).id())
}

/// Which species live where in the whole body, with no boundary and no process: water's watery spaces
/// come with the schema, and a species lives in cells only at the beds whose cells some rung 0 law
/// moves it in.
pub fn body_schema() -> Result<Schema, AdmissionError> {
    let mut schema = Schema::new(body_anatomy()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    placements! {schema;
        [Sodium, Potassium, Glucose, Magnesium, Phosphate] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells, Urinary: Lumen,
            Alimentary: Lumen
        ];
        [Lactate, Ketones] in [Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells];
        [DietBase] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells, Alimentary: Lumen
        ];
        [Oxygen] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells, Airway: Gas
        ];
        [CarbonDioxide] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells, Urinary: Lumen,
            Airway: Gas
        ];
        [Water, NitrogenGas] in [Airway: Gas];
        [Chloride] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Urinary: Lumen, Alimentary: Lumen
        ];
        [Calcium] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Urinary: Lumen, Alimentary: Lumen,
            Beds<Bone>: Cells
        ];
        [AminoAcids] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Urinary: Lumen, Alimentary: Lumen,
            Beds<Muscle>: Cells, Beds<Liver>: Cells, Beds<Tubule>: Cells
        ];
        [FattyAcids] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, CapillaryBed: Cells
        ];
        [Glycerol] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Beds<Fat>: Cells, Beds<Liver>: Cells
        ];
        [Urea, FixedAcid] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Urinary: Lumen, Beds<Liver>: Cells
        ];
        [Creatinine] in [
            Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium, Urinary: Lumen, Beds<Muscle>: Cells
        ];
        [Ammonium] in [Urinary: Lumen, Beds<Tubule>: Cells];
        [CellAnion] in [CapillaryBed: Cells];
        [Glycogen, BodyProtein] in [Beds<Liver>: Cells, Beds<Muscle>: Cells];
        [Triglyceride] in [
            Blood: Plasma, Blood: Lumen, Alimentary: Lumen, CapillaryBed: Interstitium, Beds<Fat>: Cells
        ];
        [Iron] in [
            Blood: Plasma, Blood: Lumen, Alimentary: Lumen, Beds<Liver>: Interstitium,
            Beds<Gut>: Interstitium, Beds<Liver>: Cells, Beds<Gut>: Cells
        ];
        [Hemoglobin, Renin, Vasopressin] in [Blood: Plasma, Blood: Lumen];
        [
            Albumin, Insulin, Glucagon, AngiotensinII, Aldosterone, NatriureticPeptide, ParathyroidHormone,
            Cortisol
        ] in [Blood: Plasma, Blood: Lumen, CapillaryBed: Interstitium];
        [Norepinephrine] in [Junction: Vesicle, Junction: Cleft, Junction: Bound];
        [Energy] in [CapillaryBed: Thermal];
    }
    schema.energy_content::<Glucose>(Measure::new(GLUCOSE_ENERGY)?)?;
    schema.energy_content::<FattyAcids>(Measure::new(FAT_ENERGY)?)?;
    schema.energy_content::<Lactate>(Measure::new(LACTATE_ENERGY)?)?;
    schema.energy_content::<Glycogen>(Measure::new(GLYCOGEN_ENERGY)?)?;
    schema.energy_content::<Glycerol>(Measure::new(GLYCEROL_ENERGY)?)?;
    schema.energy_content::<AminoAcids>(Measure::new(AMINO_ACID_ENERGY)?)?;
    schema.energy_content::<Urea>(Measure::new(UREA_ENERGY)?)?;

    for space in [Space::Vesicle, Space::Cleft, Space::Bound] {
        schema.pool::<Acetylcholine>(site::<Junction>("sinoatrial junction")?, space)?;
        schema.pool::<Acetylcholine>(site::<Junction>("respiratory pump junction")?, space)?;
        schema.pool::<Acetylcholine>(site::<Junction>("skin junction")?, space)?;
    }
    schema.pool::<Vasopressin>(site::<CapillaryBed>("peritubular bed")?, Space::Bound)?;
    schema.pool::<AngiotensinII>(site::<CapillaryBed>("glomerular bed")?, Space::Bound)?;
    schema.pool::<AngiotensinII>(site::<CapillaryBed>("peritubular bed")?, Space::Bound)?;
    schema.pool::<AngiotensinII>(site::<VesselSegment>("systemic arteries")?, Space::Bound)?;
    schema.pool::<Aldosterone>(site::<CapillaryBed>("peritubular bed")?, Space::Bound)?;
    schema.pool::<NatriureticPeptide>(site::<CapillaryBed>("peritubular bed")?, Space::Bound)?;
    let body = site::<TissueSite>("body")?;
    schema.pool::<Energy>(body, Space::Elastic)?;
    for heat in [
        body,
        site::<TissueSite>("skin heat site")?,
        site::<TissueSite>("conducting airway")?,
    ] {
        schema.pool::<Energy>(heat, Space::Thermal)?;
    }
    schema.pay_work(Work::Stroke, site::<CapillaryBed>("coronary bed")?)?;
    schema.pay_work(Work::Walls, site::<CapillaryBed>("muscle bed")?)?;
    boundaries(&mut schema)?;
    Ok(schema)
}

pub(super) const BEDS: [&str; 11] = [
    "pulmonary bed",
    "gut bed",
    "muscle bed",
    "glomerular bed",
    "peritubular bed",
    "brain bed",
    "coronary bed",
    "liver bed",
    "fat bed",
    "skin bed",
    "bone bed",
];
pub(super) const GLUCOSE_FEED: [&str; 11] = [
    "pulmonary bed glucose feed",
    "gut bed glucose feed",
    "muscle bed glucose feed",
    "glomerular bed glucose feed",
    "peritubular bed glucose feed",
    "brain bed glucose feed",
    "coronary bed glucose feed",
    "liver bed glucose feed",
    "fat bed glucose feed",
    "skin bed glucose feed",
    "bone bed glucose feed",
];
pub(super) const FAT_FEED: [&str; 11] = [
    "pulmonary bed fatty acid feed",
    "gut bed fatty acid feed",
    "muscle bed fatty acid feed",
    "glomerular bed fatty acid feed",
    "peritubular bed fatty acid feed",
    "brain bed fatty acid feed",
    "coronary bed fatty acid feed",
    "liver bed fatty acid feed",
    "fat bed fatty acid feed",
    "skin bed fatty acid feed",
    "bone bed fatty acid feed",
];
pub(super) const CELL_WATER_OUT: [&str; 11] = [
    "pulmonary bed cell water out",
    "gut bed cell water out",
    "muscle bed cell water out",
    "glomerular bed cell water out",
    "peritubular bed cell water out",
    "brain bed cell water out",
    "coronary bed cell water out",
    "liver bed cell water out",
    "fat bed cell water out",
    "skin bed cell water out",
    "bone bed cell water out",
];

pub(super) const OXYGEN_LEAK: &str = "oxygen leak";
pub(super) const CARBON_LEAK: &str = "carbon dioxide leak";
pub(super) const NITROGEN_LEAK: &str = "nitrogen gas leak";
pub(super) const VASOPRESSIN_LEAK: &str = "vasopressin leak";

pub(super) fn leaks(schema: &mut Schema) -> Result<(), AdmissionError> {
    let into = BoundaryDirection::IntoBody;
    let arteries = site::<VesselSegment>("systemic arteries")?;
    schema.boundary::<Oxygen>(OXYGEN_LEAK, into, arteries, Space::Lumen)?;
    schema.boundary::<CarbonDioxide>(CARBON_LEAK, into, arteries, Space::Lumen)?;
    let lung = site::<CapillaryBed>("pulmonary bed")?;
    schema.boundary::<NitrogenGas>(NITROGEN_LEAK, into, lung, Space::Gas)?;
    let veins = site::<VesselSegment>("central veins")?;
    schema.boundary::<Vasopressin>(VASOPRESSIN_LEAK, into, veins, Space::Lumen)
}

pub(super) const WATER_LOSS: &str = "water loss";

pub(super) fn water_loss(schema: &mut Schema) -> Result<(), AdmissionError> {
    let veins = site::<VesselSegment>("central veins")?;
    schema.boundary::<Water>(WATER_LOSS, BoundaryDirection::OutOfBody, veins, Space::Lumen)
}

fn boundaries(schema: &mut Schema) -> Result<(), AdmissionError> {
    let portal = site::<VesselSegment>("portal vein")?;
    let stomach = site::<VesselSegment>("stomach")?;
    let into = BoundaryDirection::IntoBody;
    schema.boundary::<Water>("gut water", into, stomach, Space::Lumen)?;
    schema.boundary::<Sodium>("gut sodium", into, stomach, Space::Lumen)?;
    schema.boundary::<Potassium>("gut potassium", into, stomach, Space::Lumen)?;
    schema.boundary::<Chloride>("gut chloride", into, stomach, Space::Lumen)?;
    schema.boundary::<Glucose>("gut glucose", into, stomach, Space::Lumen)?;
    schema.boundary::<Triglyceride>("gut triglyceride", into, stomach, Space::Lumen)?;
    schema.boundary::<AminoAcids>("gut amino acids", into, stomach, Space::Lumen)?;
    schema.boundary::<DietBase>("gut diet base", into, stomach, Space::Lumen)?;
    schema.boundary::<Calcium>("gut calcium", into, stomach, Space::Lumen)?;
    schema.boundary::<Phosphate>("gut phosphate", into, stomach, Space::Lumen)?;
    schema.boundary::<Magnesium>("gut magnesium", into, stomach, Space::Lumen)?;
    schema.boundary::<Iron>("gut iron", into, stomach, Space::Lumen)?;
    let out = BoundaryDirection::OutOfBody;
    schema.drain("urine", site::<VesselSegment>("bladder")?, Space::Lumen)?;
    for (((bed, glucose), fat), water) in BEDS
        .into_iter()
        .zip(GLUCOSE_FEED)
        .zip(FAT_FEED)
        .zip(CELL_WATER_OUT)
    {
        let bed = site::<CapillaryBed>(bed)?;
        schema.boundary::<Glucose>(glucose, into, bed, Space::Cells)?;
        schema.boundary::<FattyAcids>(fat, into, bed, Space::Cells)?;
        schema.boundary::<Water>(water, out, bed, Space::Cells)?;
    }
    let lung = site::<CapillaryBed>("pulmonary bed")?;

    let veins = site::<VesselSegment>("central veins")?;
    let glomerular = site::<CapillaryBed>("glomerular bed")?;
    let liver = site::<CapillaryBed>("liver bed")?;
    let gut = site::<CapillaryBed>("gut bed")?;
    let intestine = site::<VesselSegment>("small intestine")?;
    let skin = site::<CapillaryBed>("skin bed")?;
    let skin_heat = site::<TissueSite>("skin heat site")?;
    let airway = site::<TissueSite>("conducting airway")?;
    processes! {schema;
        portal in Lumen: [Secretion<Insulin>, Secretion<Glucagon>];
        glomerular in Plasma: [Secretion<Renin>];
        lung in Plasma: [AngiotensinIIMade];
        veins in Lumen: [
            Clearance<Insulin>, Clearance<Glucagon>, Clearance<Renin>, Clearance<AngiotensinII>,
            Secretion<Aldosterone>, Clearance<Aldosterone>, Secretion<NatriureticPeptide>,
            Clearance<NatriureticPeptide>, Secretion<ParathyroidHormone>, Clearance<ParathyroidHormone>,
            Secretion<Cortisol>, Clearance<Cortisol>, Secretion<Vasopressin>, Clearance<Vasopressin>,
            HemoglobinProduction
        ];
        liver in Plasma: [InsulinFirstPass, AlbuminSynthesis, AlbuminLoss];
        liver in Cells: [FixedAcidMade];
        gut in Plasma: [HemoglobinDestruction];
        intestine in Lumen: [
            Feces<Water>, Feces<Sodium>, Feces<Potassium>, Feces<Chloride>, Feces<Glucose>, Feces<Triglyceride>,
            Feces<AminoAcids>, Feces<Calcium>, Feces<Phosphate>, Feces<Magnesium>, Feces<Iron>
        ];
        skin in Interstitium: [SkinEvaporation, Sweat<Water>, Sweat<Sodium>, Sweat<Chloride>];
        skin_heat in Thermal: [DryHeatLoss, SkinEvaporativeHeat];
        airway in Gas: [
            Inspired<Oxygen>, Inspired<CarbonDioxide>, Inspired<NitrogenGas>, Expired<Oxygen>,
            Expired<CarbonDioxide>, Expired<NitrogenGas>, Expired<Water>
        ];
        airway in Thermal: [AirwayHeat];
    }
    Ok(())
}
