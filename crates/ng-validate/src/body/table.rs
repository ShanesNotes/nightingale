use ng_contract::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Held {
    /// A boundary route its stand-in serves.
    Route(&'static str),
    Pool(Species, Space, Sites),
}

/// What ends a hold: the ticket whose law replaces it and that law's card, which may differ from the holder's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Release {
    Ticket(u8, &'static str),
    /// Rung 0 keeps it.
    Kept,
}

#[derive(Clone, Copy, Debug)]
pub struct Hold {
    pub card: &'static str,
    pub held: Held,
    pub fixes: &'static str,
    pub release: Release,
    pub line: &'static str,
}

const GI: &str = Gastrointestinal::CARD;
const EN: &str = Endocrine::CARD;
const HP: &str = Hepatic::CARD;
const HC: &str = Hematology::CARD;
const MT: &str = Metabolism::CARD;
const MS: &str = Musculoskeletal::CARD;
const BC: &str = BloodChemistry::CARD;
const FL: &str = Fluids::CARD;
const RN: &str = Renal::CARD;

const CONSTANT: &str = "a constant rate from its packet parameter";
const MEAL: &str = "the slice's absorption: a basal rate and the meal, straight into the portal vein";
const KEPT_BACK: &str = "an interstitial amount the capillary wall keeps back";
const UNCROSSED: &str = "a cell amount no membrane law moves";
const FEED: &str = "a restoring feed into the bed's cells toward a stated set amount";
const DRAIN: &str = "a restoring drain of the bed's cell water toward a stated set amount";

const fn route(
    card: &'static str,
    name: &'static str,
    fixes: &'static str,
    release: Release,
    line: &'static str,
) -> Hold {
    let held = Held::Route(name);
    Hold {
        card,
        held,
        fixes,
        release,
        line,
    }
}

const fn pool<Q: Substance, C: SiteSet>(
    card: &'static str,
    space: Space,
    fixes: &'static str,
    release: Release,
    line: &'static str,
) -> Hold {
    let held = Held::Pool(Q::SPECIES, space, C::SET);
    Hold {
        card,
        held,
        fixes,
        release,
        line,
    }
}

use Release::{Kept, Ticket};
use Space::{Cells, Interstitium};

/// Every hold of the whole body, by card. Its rows equal the compiled body's coverage manifest.
pub const HOLD_TABLE: &[Hold] = &[
    route(GI, "gut water", MEAL, Ticket(13, GI), "01:WA-04, 01:RL-13"),
    route(GI, "gut sodium", MEAL, Ticket(13, GI), "01:NA-02, 01:RL-13"),
    route(GI, "gut potassium", MEAL, Ticket(13, GI), "01:KA-02, 01:RL-13"),
    route(GI, "gut chloride", MEAL, Ticket(13, GI), "01:CL-02, 01:RL-13"),
    route(GI, "gut glucose", MEAL, Ticket(13, GI), "01:FU-02, 01:RL-13"),
    route(GI, "gut triglyceride", MEAL, Ticket(13, GI), "01:FU-13, 01:RL-13"),
    route(GI, "gut amino acids", MEAL, Ticket(13, GI), "01:FU-21, 01:RL-13"),
    route(GI, "gut diet base", MEAL, Ticket(18, GI), "01:FA-04, 01:GI-05"),
    route(GI, "gut calcium", MEAL, Ticket(19, GI), "01:MI-04, 01:GI-06"),
    route(GI, "gut phosphate", MEAL, Ticket(19, GI), "01:MI-04, 01:GI-06"),
    route(GI, "gut magnesium", MEAL, Ticket(19, GI), "01:MI-04, 01:GI-06"),
    route(GI, "gut iron", MEAL, Ticket(21, GI), "01:BP-05, 01:GI-07"),
    route(GI, "feces water", CONSTANT, Ticket(13, GI), "01:WA-14"),
    route(GI, "feces sodium", CONSTANT, Ticket(13, GI), "01:NA-08"),
    route(GI, "feces potassium", CONSTANT, Ticket(13, GI), "01:KA-08"),
    route(GI, "feces chloride", CONSTANT, Ticket(13, GI), "01:CL-07"),
    route(GI, "feces glucose", CONSTANT, Ticket(13, GI), "01:FU-26"),
    route(GI, "feces triglyceride", CONSTANT, Ticket(13, GI), "01:FU-26"),
    route(
        GI,
        "feces amino acids",
        CONSTANT,
        Ticket(13, GI),
        "01:FU-26, 01:NI-10",
    ),
    route(
        GI,
        "feces calcium",
        CONSTANT,
        Ticket(19, GI),
        "01:MI-12, 01:NT-04",
    ),
    route(
        GI,
        "feces phosphate",
        CONSTANT,
        Ticket(19, GI),
        "01:MI-13, 01:NT-04",
    ),
    route(
        GI,
        "feces magnesium",
        CONSTANT,
        Ticket(19, GI),
        "01:MI-14, 01:NT-04",
    ),
    route(GI, "feces iron", CONSTANT, Ticket(21, GI), "01:BP-11"),
    pool::<Triglyceride, Beds<Gut>>(GI, Interstitium, KEPT_BACK, Ticket(13, GI), "01:FU-13, 01:SP-07"),
    pool::<AminoAcids, CapillaryBed>(GI, Interstitium, KEPT_BACK, Ticket(13, FL), "01:FL-02, 01:SP-10"),
    route(
        EN,
        "insulin secretion",
        CONSTANT,
        Ticket(15, EN),
        "01:EN-01, 01:HO-01",
    ),
    route(EN, "insulin clearance", CONSTANT, Ticket(15, EN), "01:HO-01"),
    route(
        EN,
        "glucagon secretion",
        CONSTANT,
        Ticket(15, EN),
        "01:EN-01, 01:HO-01",
    ),
    route(EN, "glucagon clearance", CONSTANT, Ticket(15, EN), "01:HO-01"),
    route(
        EN,
        "renin secretion",
        CONSTANT,
        Ticket(17, EN),
        "01:EN-03, 01:HO-02",
    ),
    route(EN, "renin clearance", CONSTANT, Ticket(17, EN), "01:HO-02"),
    route(EN, "angiotensin II made", CONSTANT, Ticket(17, EN), "01:HO-03"),
    route(
        EN,
        "angiotensin II clearance",
        CONSTANT,
        Ticket(17, EN),
        "01:HO-03",
    ),
    route(
        EN,
        "aldosterone secretion",
        CONSTANT,
        Ticket(17, EN),
        "01:EN-03, 01:HO-04",
    ),
    route(EN, "aldosterone clearance", CONSTANT, Ticket(17, EN), "01:HO-04"),
    route(
        EN,
        "natriuretic peptide secretion",
        CONSTANT,
        Ticket(17, EN),
        "01:EN-04, 01:HO-04",
    ),
    route(
        EN,
        "natriuretic peptide clearance",
        CONSTANT,
        Ticket(17, EN),
        "01:HO-04",
    ),
    route(
        EN,
        "parathyroid hormone secretion",
        CONSTANT,
        Ticket(19, EN),
        "01:EN-05, 01:HO-05",
    ),
    route(
        EN,
        "parathyroid hormone clearance",
        CONSTANT,
        Ticket(19, EN),
        "01:HO-05",
    ),
    route(
        EN,
        "cortisol secretion",
        CONSTANT,
        Ticket(20, EN),
        "01:EN-06, 01:HO-06",
    ),
    route(EN, "cortisol clearance", CONSTANT, Ticket(20, EN), "01:HO-06"),
    route(
        EN,
        "vasopressin secretion",
        "the slice's logistic on the central veins' sodium",
        Ticket(17, EN),
        "01:EN-02, 01:HO-07, 01:RL-17",
    ),
    route(
        EN,
        "vasopressin clearance",
        "the slice's first-order clearance",
        Ticket(17, EN),
        "01:HO-07, 01:RL-17",
    ),
    pool::<Insulin, CapillaryBed>(EN, Interstitium, KEPT_BACK, Ticket(15, FL), "01:FL-02, 01:SP-25"),
    pool::<Glucagon, CapillaryBed>(EN, Interstitium, KEPT_BACK, Ticket(15, FL), "01:FL-02, 01:SP-25"),
    pool::<AngiotensinII, CapillaryBed>(EN, Interstitium, KEPT_BACK, Ticket(17, FL), "01:FL-02, 01:SP-26"),
    pool::<Aldosterone, CapillaryBed>(EN, Interstitium, KEPT_BACK, Ticket(17, FL), "01:FL-02, 01:SP-26"),
    pool::<NatriureticPeptide, CapillaryBed>(
        EN,
        Interstitium,
        KEPT_BACK,
        Ticket(17, FL),
        "01:FL-02, 01:SP-26",
    ),
    pool::<ParathyroidHormone, CapillaryBed>(
        EN,
        Interstitium,
        KEPT_BACK,
        Ticket(19, FL),
        "01:FL-02, 01:SP-27",
    ),
    pool::<Cortisol, CapillaryBed>(EN, Interstitium, KEPT_BACK, Ticket(20, FL), "01:FL-02, 01:SP-28"),
    pool::<Magnesium, Beds<Bone>>(MS, Cells, UNCROSSED, Ticket(19, MS), "01:RD-07, 01:MI-06"),
    pool::<Phosphate, Beds<Bone>>(MS, Cells, UNCROSSED, Ticket(19, MS), "01:RD-07, 01:MI-06"),
    pool::<Magnesium, Besides<Bone>>(MS, Cells, UNCROSSED, Ticket(19, FL), "01:RD-07, 01:MI-07"),
    pool::<Phosphate, Besides<Bone>>(MS, Cells, UNCROSSED, Ticket(19, FL), "01:RD-07, 01:MI-07"),
    pool::<Calcium, Beds<Bone>>(MS, Cells, UNCROSSED, Ticket(19, MS), "01:MI-06, 01:SP-20"),
    pool::<Creatinine, Beds<Muscle>>(MS, Cells, UNCROSSED, Ticket(16, MS), "01:FU-25, 01:NI-06"),
    pool::<BodyProtein, Beds<Muscle>>(MS, Cells, UNCROSSED, Ticket(16, MS), "01:FU-22, 01:RL-16"),
    pool::<BodyProtein, Beds<Liver>>(MS, Cells, UNCROSSED, Ticket(16, MS), "01:FU-22, 01:RL-16"),
    pool::<Glycogen, Beds<Muscle>>(MS, Cells, UNCROSSED, Ticket(16, MS), "01:FU-06, 01:RL-16"),
    pool::<AminoAcids, Beds<Muscle>>(MS, Cells, UNCROSSED, Ticket(16, MS), "01:FU-22"),
    pool::<Creatinine, CapillaryBed>(MS, Interstitium, KEPT_BACK, Ticket(16, FL), "01:FL-02, 01:SP-16"),
    pool::<Calcium, CapillaryBed>(MS, Interstitium, KEPT_BACK, Ticket(19, FL), "01:MI-05, 01:NT-04"),
    pool::<Magnesium, CapillaryBed>(MS, Interstitium, KEPT_BACK, Ticket(19, FL), "01:MI-05, 01:NT-04"),
    pool::<Phosphate, CapillaryBed>(MS, Interstitium, KEPT_BACK, Ticket(19, FL), "01:MI-05, 01:NT-04"),
    pool::<Sodium, CapillaryBed>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:NA-04"),
    pool::<Potassium, Beds<Muscle>>(BC, Cells, UNCROSSED, Ticket(15, FL), "01:KA-04, 01:RL-15"),
    pool::<Potassium, Beds<Fat>>(BC, Cells, UNCROSSED, Ticket(15, FL), "01:KA-04, 01:RL-15"),
    pool::<Potassium, Beds<Lung>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Gut>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Glomerulus>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Tubule>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Brain>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Heart>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Liver>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Skin>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<Potassium, Beds<Bone>>(BC, Cells, UNCROSSED, Ticket(17, FL), "01:KA-05"),
    pool::<CellAnion, CapillaryBed>(
        BC,
        Cells,
        "a cell amount no law ever moves",
        Kept,
        "01:NT-02, 01:SP-19",
    ),
    pool::<DietBase, CapillaryBed>(BC, Cells, UNCROSSED, Ticket(18, MT), "01:FA-05, 01:RL-18"),
    pool::<Ammonium, Beds<Tubule>>(
        BC,
        Cells,
        UNCROSSED,
        Ticket(18, RN),
        "01:FU-24, 01:NI-05, 01:SP-15",
    ),
    pool::<AminoAcids, Beds<Tubule>>(BC, Cells, UNCROSSED, Ticket(18, RN), "01:FU-24"),
    pool::<DietBase, CapillaryBed>(BC, Interstitium, KEPT_BACK, Ticket(18, FL), "01:SP-18, 01:RL-18"),
    pool::<FixedAcid, CapillaryBed>(BC, Interstitium, KEPT_BACK, Ticket(18, FL), "01:FA-02, 01:RL-18"),
    route(MT, "pulmonary bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(
        MT,
        "pulmonary bed fatty acid feed",
        FEED,
        Ticket(16, MT),
        "01:FU-15",
    ),
    route(
        MT,
        "pulmonary bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "gut bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "gut bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "gut bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "muscle bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "muscle bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "muscle bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(
        MT,
        "glomerular bed glucose feed",
        FEED,
        Ticket(16, MT),
        "01:FU-05",
    ),
    route(
        MT,
        "glomerular bed fatty acid feed",
        FEED,
        Ticket(16, MT),
        "01:FU-15",
    ),
    route(
        MT,
        "glomerular bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(
        MT,
        "peritubular bed glucose feed",
        FEED,
        Ticket(16, MT),
        "01:FU-05",
    ),
    route(
        MT,
        "peritubular bed fatty acid feed",
        FEED,
        Ticket(16, MT),
        "01:FU-15",
    ),
    route(
        MT,
        "peritubular bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "brain bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "brain bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "brain bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "coronary bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(
        MT,
        "coronary bed fatty acid feed",
        FEED,
        Ticket(16, MT),
        "01:FU-15",
    ),
    route(
        MT,
        "coronary bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "liver bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "liver bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "liver bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "fat bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "fat bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "fat bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "skin bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "skin bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "skin bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    route(MT, "bone bed glucose feed", FEED, Ticket(16, MT), "01:FU-05"),
    route(MT, "bone bed fatty acid feed", FEED, Ticket(16, MT), "01:FU-15"),
    route(
        MT,
        "bone bed cell water out",
        DRAIN,
        Ticket(17, FL),
        "01:WA-08, 01:RL-17",
    ),
    pool::<Glucose, CapillaryBed>(MT, Interstitium, KEPT_BACK, Ticket(9, FL), "01:FL-02, 01:SP-05"),
    pool::<FattyAcids, CapillaryBed>(MT, Interstitium, KEPT_BACK, Ticket(9, FL), "01:FL-02, 01:SP-08"),
    pool::<Lactate, CapillaryBed>(MT, Interstitium, KEPT_BACK, Ticket(9, FL), "01:FL-02, 01:SP-12"),
    pool::<Triglyceride, Beds<Fat>>(MT, Cells, UNCROSSED, Ticket(16, MT), "01:FU-14, 01:RL-16"),
    pool::<Glycerol, Beds<Fat>>(MT, Cells, UNCROSSED, Ticket(16, MT), "01:FU-14"),
    route(
        HP,
        "insulin first pass",
        CONSTANT,
        Ticket(15, HP),
        "01:HP-06, 01:HO-01",
    ),
    route(
        HP,
        "albumin synthesis",
        CONSTANT,
        Ticket(21, HP),
        "01:BP-12, 01:HP-05, 01:RL-21",
    ),
    route(
        HP,
        "albumin loss",
        CONSTANT,
        Ticket(21, HP),
        "01:BP-14, 01:HP-05, 01:RL-21",
    ),
    route(
        HP,
        "fixed acid made",
        CONSTANT,
        Ticket(18, HP),
        "01:FA-01, 01:HP-04",
    ),
    pool::<Glycerol, Beds<Liver>>(HP, Cells, UNCROSSED, Ticket(14, HP), "01:FU-19"),
    pool::<AminoAcids, Beds<Liver>>(HP, Cells, UNCROSSED, Ticket(14, HP), "01:FU-23"),
    pool::<Urea, Beds<Liver>>(HP, Cells, UNCROSSED, Ticket(14, HP), "01:NI-04, 01:RL-14"),
    pool::<Glycogen, Beds<Liver>>(HP, Cells, UNCROSSED, Ticket(14, HP), "01:FU-03, 01:RL-14"),
    pool::<Ketones, Beds<Liver>>(
        HP,
        Cells,
        UNCROSSED,
        Ticket(16, HP),
        "01:RD-07, 01:FU-16..FU-17, 01:RL-16",
    ),
    pool::<Ketones, Besides<Liver>>(
        HP,
        Cells,
        UNCROSSED,
        Ticket(16, MT),
        "01:RD-07, 01:FU-18, 01:RL-16",
    ),
    pool::<Glycerol, CapillaryBed>(HP, Interstitium, KEPT_BACK, Ticket(14, FL), "01:FL-02, 01:SP-09"),
    pool::<Ketones, CapillaryBed>(HP, Interstitium, KEPT_BACK, Ticket(16, FL), "01:FL-02, 01:SP-13"),
    pool::<Urea, CapillaryBed>(HP, Interstitium, KEPT_BACK, Ticket(14, FL), "01:FL-02, 01:SP-14"),
    route(
        HC,
        "hemoglobin production",
        CONSTANT,
        Ticket(21, HC),
        "01:BP-01, 01:RL-21",
    ),
    route(
        HC,
        "hemoglobin destruction",
        CONSTANT,
        Ticket(21, HC),
        "01:BP-03, 01:RL-21",
    ),
    pool::<Iron, Beds<Liver>>(HC, Cells, UNCROSSED, Ticket(21, HC), "01:BP-07..BP-08, 01:RL-21"),
    pool::<Iron, Beds<Gut>>(HC, Cells, UNCROSSED, Ticket(21, HC), "01:BP-09, 01:RL-21"),
    pool::<Iron, Beds<Liver>>(HC, Interstitium, KEPT_BACK, Ticket(21, FL), "01:BP-06"),
    pool::<Iron, Beds<Gut>>(HC, Interstitium, KEPT_BACK, Ticket(21, FL), "01:BP-06"),
];
