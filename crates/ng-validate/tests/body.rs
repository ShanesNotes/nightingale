extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use expect_test::expect;
use ng_contract::*;
use ng_validate::*;

const BEDS: &[&str] = &[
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
const BLOOD_VESSELS: &[&str] = &[
    "right atrium",
    "right ventricle",
    "left atrium",
    "left ventricle",
    "pulmonary artery",
    "pulmonary vein",
    "systemic arteries",
    "central veins",
    "portal vein",
    "leg veins",
];
const URINARY_LUMENS: &[&str] = &["renal tubule", "collecting duct", "bladder"];
const GUT_LUMENS: &[&str] = &["stomach", "small intestine"];
const AIRWAY_SITES: &[&str] = &["conducting airway", "pulmonary bed"];
const ENCLOSURES: &[&str] = &["pleural space", "abdominal space"];
const JUNCTIONS: &[&str] = &[
    "sinoatrial junction",
    "myocardial junction",
    "arteriolar junction",
    "venous junction",
    "renal junction",
    "respiratory pump junction",
    "skin junction",
];

type Place = (&'static [&'static str], Space);

const PLASMA: Place = (BEDS, Space::Plasma);
const BLOOD_LUMEN: Place = (BLOOD_VESSELS, Space::Lumen);
const INTERSTITIUM: Place = (BEDS, Space::Interstitium);
const CELLS: Place = (BEDS, Space::Cells);
const URINE: Place = (URINARY_LUMENS, Space::Lumen);
const GUT: Place = (GUT_LUMENS, Space::Lumen);
const GAS: Place = (AIRWAY_SITES, Space::Gas);

const BLOOD: &[Place] = &[PLASMA, BLOOD_LUMEN];
const OUTSIDE_CELLS: &[Place] = &[PLASMA, BLOOD_LUMEN, INTERSTITIUM];
const EVERY_WATERY_SPACE: &[Place] = &[PLASMA, BLOOD_LUMEN, INTERSTITIUM, CELLS];

const fn cells(beds: &'static [&'static str]) -> Place {
    (beds, Space::Cells)
}

struct Row {
    source: &'static str,
    species: &'static [Species],
    places: Vec<Place>,
}

fn row(source: &'static str, species: &'static [Species], groups: &[&[Place]]) -> Row {
    Row {
        source,
        species,
        places: groups.concat(),
    }
}

fn body_01() -> Vec<Row> {
    use Species::*;
    let enclosure_fluid: Place = (ENCLOSURES, Space::Fluid);
    vec![
        row(
            "01:RD-06 and 01:NT-01 every watery space, 01:SP-04 vapor, plan row 14 enclosure fluid",
            &[Water],
            &[EVERY_WATERY_SPACE, &[URINE, GUT, enclosure_fluid, GAS]],
        ),
        row(
            "01:NA-01..NA-08 sodium, cells at 01:NA-04",
            &[Sodium],
            &[EVERY_WATERY_SPACE, &[URINE, GUT]],
        ),
        row(
            "01:KA-01..KA-08 potassium, cells at 01:KA-04..KA-05",
            &[Potassium],
            &[EVERY_WATERY_SPACE, &[URINE, GUT]],
        ),
        row(
            "01:CL-01..CL-07 chloride, no cells at 01:NT-02",
            &[Chloride],
            &[OUTSIDE_CELLS, &[URINE, GUT]],
        ),
        row("01:SP-01 oxygen", &[Oxygen], &[EVERY_WATERY_SPACE, &[GAS]]),
        row(
            "01:SP-02 carbon dioxide",
            &[CarbonDioxide],
            &[EVERY_WATERY_SPACE, &[URINE, GAS]],
        ),
        row("01:SP-03 nitrogen gas", &[NitrogenGas], &[&[GAS]]),
        row(
            "01:SP-05 glucose",
            &[Glucose],
            &[EVERY_WATERY_SPACE, &[URINE, GUT]],
        ),
        row(
            "01:SP-06 glycogen",
            &[Glycogen],
            &[&[cells(&["liver bed", "muscle bed"])]],
        ),
        row(
            "01:SP-07 triglyceride",
            &[Triglyceride],
            &[BLOOD, &[GUT, INTERSTITIUM, cells(&["fat bed"])]],
        ),
        row(
            "01:SP-08 fatty acids, in every bed's cells: the brain burns at the body's share until ticket 16",
            &[FattyAcids],
            &[EVERY_WATERY_SPACE],
        ),
        row(
            "01:SP-09 glycerol, plan row 7: fat and liver cells",
            &[Glycerol],
            &[OUTSIDE_CELLS, &[cells(&["fat bed", "liver bed"])]],
        ),
        row(
            "01:SP-10 amino acids, plan row 7: muscle, liver and peritubular cells",
            &[AminoAcids],
            &[
                OUTSIDE_CELLS,
                &[URINE, GUT, cells(&["muscle bed", "liver bed", "peritubular bed"])],
            ],
        ),
        row(
            "01:SP-11 body protein",
            &[BodyProtein],
            &[&[cells(&["muscle bed", "liver bed"])]],
        ),
        row(
            "01:SP-12..SP-13 lactate and ketones",
            &[Lactate, Ketones],
            &[EVERY_WATERY_SPACE],
        ),
        row(
            "01:SP-14 urea, plan row 6: liver cells",
            &[Urea],
            &[OUTSIDE_CELLS, &[URINE, cells(&["liver bed"])]],
        ),
        row(
            "01:SP-15 ammonium",
            &[Ammonium],
            &[&[URINE, cells(&["peritubular bed"])]],
        ),
        row(
            "01:SP-16 creatinine, plan row 6: muscle cells",
            &[Creatinine],
            &[OUTSIDE_CELLS, &[URINE, cells(&["muscle bed"])]],
        ),
        row(
            "01:SP-17 fixed acid",
            &[FixedAcid],
            &[OUTSIDE_CELLS, &[URINE, cells(&["liver bed"])]],
        ),
        row("01:SP-18 diet base", &[DietBase], &[EVERY_WATERY_SPACE, &[GUT]]),
        row("01:SP-19 cell anion", &[CellAnion], &[&[CELLS]]),
        row(
            "01:SP-20 calcium, plan row 5: bone cells",
            &[Calcium],
            &[OUTSIDE_CELLS, &[URINE, GUT, cells(&["bone bed"])]],
        ),
        row(
            "01:SP-21..SP-22 magnesium and phosphate",
            &[Magnesium, Phosphate],
            &[EVERY_WATERY_SPACE, &[URINE, GUT]],
        ),
        row("01:SP-23 hemoglobin", &[Hemoglobin], &[BLOOD]),
        row(
            "01:SP-24 iron",
            &[Iron],
            &[
                BLOOD,
                &[
                    GUT,
                    (&["liver bed", "gut bed"], Space::Interstitium),
                    cells(&["liver bed", "gut bed"]),
                ],
            ],
        ),
        row(
            "01:SP-25..SP-28 hormones, plan row 13: no bound pool",
            &[
                Insulin,
                Glucagon,
                AngiotensinII,
                Aldosterone,
                NatriureticPeptide,
                ParathyroidHormone,
                Cortisol,
            ],
            &[OUTSIDE_CELLS],
        ),
        row("01:SP-26 renin in blood only", &[Renin], &[BLOOD]),
        row("01:SP-29 albumin as the slice", &[Albumin], &[OUTSIDE_CELLS]),
        row(
            "01:HO-07 vasopressin as the slice",
            &[Vasopressin],
            &[BLOOD, &[(&["peritubular bed"], Space::Bound)]],
        ),
        row(
            "the slice's transmitters at every junction",
            &[Norepinephrine],
            &[&[
                (JUNCTIONS, Space::Vesicle),
                (JUNCTIONS, Space::Cleft),
                (JUNCTIONS, Space::Bound),
            ]],
        ),
        row(
            "the slice's acetylcholine at the pacemaker",
            &[Acetylcholine],
            &[&[
                (&["sinoatrial junction"], Space::Vesicle),
                (&["sinoatrial junction"], Space::Cleft),
                (&["sinoatrial junction"], Space::Bound),
            ]],
        ),
        row(
            "ticket 11's pump drive, released as acetylcholine at the respiratory pump's junction",
            &[Acetylcholine],
            &[&[
                (&["respiratory pump junction"], Space::Vesicle),
                (&["respiratory pump junction"], Space::Cleft),
                (&["respiratory pump junction"], Space::Bound),
            ]],
        ),
        row(
            "ticket 12's sudomotor command, released as acetylcholine at the skin junction",
            &[Acetylcholine],
            &[&[
                (&["skin junction"], Space::Vesicle),
                (&["skin junction"], Space::Cleft),
                (&["skin junction"], Space::Bound),
            ]],
        ),
        row(
            "the slice's body stores, 01:SC-04 skin heat store, 06:31 the airway's heat store, 01:HE-03 each bed's heat",
            &[Energy],
            &[&[
                (&["body"], Space::Elastic),
                (&["body", "skin heat site", "conducting airway"], Space::Thermal),
                (BEDS, Space::Thermal),
            ]],
        ),
    ]
}

type Pool = (&'static str, Space, Species);

fn sorted(mut pools: Vec<Pool>) -> Vec<Pool> {
    pools.sort_unstable();
    pools.dedup();
    pools
}

fn schema_pools() -> Result<Vec<Pool>, AdmissionError> {
    let schema = body_schema()?;
    let pools = schema
        .pools()
        .map(|(site, space, species)| (site.key(), space, species));
    Ok(sorted(pools.collect()))
}

#[test]
fn the_whole_body_places_each_species_where_body_01_says() -> Result<(), AdmissionError> {
    let mut expected = Vec::new();
    let mut sources = BTreeMap::new();
    for Row {
        source,
        species,
        places,
    } in body_01()
    {
        for &(sites, space) in &places {
            for &site in sites {
                for &species in species {
                    expected.push((site, space, species));
                    sources.entry((site, space, species)).or_insert(source);
                }
            }
        }
    }
    let expected = sorted(expected);
    let actual = schema_pools()?;
    let missing: Vec<(Pool, &str)> = (expected.iter())
        .filter(|pool| actual.binary_search(pool).is_err())
        .map(|&pool| (pool, sources[&pool]))
        .collect();
    let extra: Vec<Pool> = (actual.iter())
        .filter(|pool| expected.binary_search(pool).is_err())
        .copied()
        .collect();
    assert_eq!((missing, extra), (Vec::new(), Vec::new()), "(missing, extra)");
    Ok(())
}

#[test]
fn iron_lives_in_cells_at_the_liver_and_gut_beds_only() -> Result<(), AdmissionError> {
    let beds: Vec<&str> = (schema_pools()?.into_iter())
        .filter(|&(_, space, species)| species == Species::Iron && space == Space::Cells)
        .map(|(site, _, _)| site)
        .collect();
    assert_eq!(beds, ["gut bed", "liver bed"]);
    Ok(())
}

fn tubule_cells(anatomy: Anatomy) -> Result<Vec<(&'static str, Space)>, AdmissionError> {
    let mut schema = Schema::new(anatomy)?;
    schema.carry::<Ammonium, Beds<Tubule>>(Space::Cells);
    let pools = schema.pools().filter(|pool| pool.2 == Species::Ammonium);
    Ok(pools.map(|(site, space, _)| (site.key(), space)).collect())
}

#[test]
fn only_the_whole_body_states_which_tissue_a_bed_serves() -> Result<(), AdmissionError> {
    assert_eq!(tubule_cells(arena_anatomy()?)?, []);
    assert_eq!(
        tubule_cells(body_anatomy()?)?,
        [("peritubular bed", Space::Cells)]
    );
    Ok(())
}

#[test]
fn the_whole_body_holds_its_sites_and_pools() -> Result<(), AdmissionError> {
    let origin = Position::new(Measure::new(0.0)?, Measure::new(0.0)?, Measure::new(0.0)?);
    let body = AnatomyBuilder::new().site::<TissueSite>("body", origin).id();
    let region = AnatomyBuilder::new().region("body", body);
    let anatomy = body_anatomy()?;
    let sites = anatomy.members(region).map_or(0, <[SiteId]>::len);
    let pools = schema_pools()?;
    let mut by_space = BTreeMap::new();
    for &(_, space, _) in &pools {
        *by_space.entry(space).or_insert(0) += 1;
    }
    let pooled: BTreeMap<&str, ()> = pools.iter().map(|pool| (pool.0, ())).collect();
    let pin = format!(
        "sites {sites}, sites with a pool {}, pools {}, by space {by_space:?}",
        pooled.len(),
        pools.len()
    );
    expect!["sites 43, sites with a pool 38, pools 1264, by space {Plasma: 352, Interstitium: 310, Cells: 160, Lumen: 386, Fluid: 2, Vesicle: 10, Cleft: 10, Bound: 11, Elastic: 1, Thermal: 14, Gas: 8}"]
    .assert_eq(&pin);
    Ok(())
}

#[test]
fn the_packet_states_the_breaths_alveolar_ventilation_at_half_the_mixing_exchange()
-> Result<(), AdmissionError> {
    let breath = body_breath()?;
    let value = |measure: &Measure<Rate<Volume>>| f64::from_bits(Compensated::of(measure).bits()[0]);
    let (mixing, ventilation) = (value(&breath.mixing), value(&breath.alveolar_ventilation));
    assert_eq!(
        ventilation,
        mixing / 2.0,
        "the lining's ventilation {ventilation} against the mixing exchange {mixing}"
    );
    Ok(())
}

#[test]
fn the_whole_body_compiles_on_its_holds() {
    if let Err(refused) = whole_body() {
        panic!("{refused:?}");
    }
}

const COLLAPSING: [&str; 5] = [
    "central veins",
    "leg veins",
    "liver bed",
    "portal vein",
    "pulmonary vein",
];

#[test]
fn the_whole_body_marks_the_slices_four_veins_and_no_other_vessel() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let marked: BTreeSet<&str> = (body.parameters().iter())
        .filter(|slot| slot.key() == ParameterKey::new("cv.collapse-share"))
        .filter_map(|slot| match slot.binding() {
            Binding::Site(site) => Some(site.key()),
            _ => None,
        })
        .collect();
    let table = BTreeSet::from(COLLAPSING);
    let unmarked: Vec<_> = table.difference(&marked).collect();
    let beyond: Vec<_> = marked.difference(&table).collect();
    assert!(
        unmarked.is_empty() && beyond.is_empty(),
        "unmarked: {unmarked:?}, marked beyond the table: {beyond:?}"
    );
    Ok(())
}

/// The whole body keeps a contractile store, which the slice does not. A site's collapse reaches that store through
/// its stroke-work term, the store's one read of the collapse share. The liver bed's active elastance is zero, so no
/// value shows its term there.
#[test]
fn the_contractile_store_reads_a_collapse_share_at_the_four_veins_and_the_liver_bed()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let law = LawName {
        owner: "CV",
        local: "contractile store",
    };
    let at = Context::Body;
    let store = (body.rows().iter())
        .find(|row| row.kind() == RowKind::Algebraic(Slot { law, at }))
        .expect("the contractile store's row")
        .id();
    let share = ParameterKey::new("cv.collapse-share");
    let reads: BTreeSet<&str> = (body.instances().iter())
        .filter(|instance| instance.target() == Target::Row(store))
        .filter(|instance| {
            let mut read = instance.parameters().iter();
            read.any(|id| body.parameters()[id.index()].key() == share)
        })
        .filter_map(|instance| match instance.context() {
            Context::Site(site) => Some(site.key()),
            _ => None,
        })
        .collect();
    assert_eq!(reads, BTreeSet::from(COLLAPSING));
    Ok(())
}

fn hex(digest: Digest) -> String {
    digest
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn pool_of(body: &CompiledBody, row: RowId) -> (SiteId, Space, Species) {
    match body
        .rows()
        .iter()
        .find(|known| known.id() == row)
        .map(|known| known.kind())
    {
        Some(RowKind::Amount { site, space, species }) => (site, space, species),
        other => panic!("a column's term on {other:?}"),
    }
}

#[test]
fn each_hold_names_the_ticket_that_releases_it_and_its_body_01_line() {
    let rows: String = (HOLD_TABLE.iter())
        .map(|hold| format!("{} {:?} {:?} {}\n", hold.card, hold.held, hold.release, hold.line))
        .collect();
    expect![[r#"
        GI Route("feces glucose") Ticket(16, "GI") 01:FU-26
        GI Route("feces triglyceride") Ticket(16, "GI") 01:FU-26
        GI Route("feces amino acids") Ticket(16, "GI") 01:FU-26, 01:NI-10
        GI Route("feces calcium") Ticket(19, "GI") 01:MI-12, 01:NT-04
        GI Route("feces phosphate") Ticket(19, "GI") 01:MI-13, 01:NT-04
        GI Route("feces magnesium") Ticket(19, "GI") 01:MI-14, 01:NT-04
        GI Route("feces iron") Ticket(21, "GI") 01:BP-11
        EN Route("insulin secretion") Ticket(15, "EN") 01:EN-01, 01:HO-01
        EN Route("insulin clearance") Ticket(15, "EN") 01:HO-01
        EN Route("glucagon secretion") Ticket(15, "EN") 01:EN-01, 01:HO-01
        EN Route("glucagon clearance") Ticket(15, "EN") 01:HO-01
        EN Route("renin secretion") Ticket(17, "EN") 01:EN-03, 01:HO-02
        EN Route("renin clearance") Ticket(17, "EN") 01:HO-02
        EN Route("angiotensin II made") Ticket(17, "EN") 01:HO-03
        EN Route("angiotensin II clearance") Ticket(17, "EN") 01:HO-03
        EN Route("aldosterone secretion") Ticket(17, "EN") 01:EN-03, 01:HO-04
        EN Route("aldosterone clearance") Ticket(17, "EN") 01:HO-04
        EN Route("natriuretic peptide secretion") Ticket(17, "EN") 01:EN-04, 01:HO-04
        EN Route("natriuretic peptide clearance") Ticket(17, "EN") 01:HO-04
        EN Route("parathyroid hormone secretion") Ticket(19, "EN") 01:EN-05, 01:HO-05
        EN Route("parathyroid hormone clearance") Ticket(19, "EN") 01:HO-05
        EN Route("cortisol secretion") Ticket(20, "EN") 01:EN-06, 01:HO-06
        EN Route("cortisol clearance") Ticket(20, "EN") 01:HO-06
        EN Route("vasopressin secretion") Ticket(17, "EN") 01:EN-02, 01:HO-07, 01:RL-17
        EN Route("vasopressin clearance") Ticket(17, "EN") 01:HO-07, 01:RL-17
        EN Pool(Insulin, Interstitium, Class(CapillaryBed)) Ticket(15, "FL") 01:FL-02, 01:SP-25
        EN Pool(Glucagon, Interstitium, Class(CapillaryBed)) Ticket(15, "FL") 01:FL-02, 01:SP-25
        EN Pool(AngiotensinII, Interstitium, Class(CapillaryBed)) Ticket(17, "FL") 01:FL-02, 01:SP-26
        EN Pool(Aldosterone, Interstitium, Class(CapillaryBed)) Ticket(17, "FL") 01:FL-02, 01:SP-26
        EN Pool(NatriureticPeptide, Interstitium, Class(CapillaryBed)) Ticket(17, "FL") 01:FL-02, 01:SP-26
        EN Pool(ParathyroidHormone, Interstitium, Class(CapillaryBed)) Ticket(19, "FL") 01:FL-02, 01:SP-27
        EN Pool(Cortisol, Interstitium, Class(CapillaryBed)) Ticket(20, "FL") 01:FL-02, 01:SP-28
        MS Pool(Magnesium, Cells, Tissue(Bone)) Ticket(19, "MS") 01:RD-07, 01:MI-06
        MS Pool(Phosphate, Cells, Tissue(Bone)) Ticket(19, "MS") 01:RD-07, 01:MI-06
        MS Pool(Magnesium, Cells, Besides(Bone)) Ticket(19, "FL") 01:RD-07, 01:MI-07
        MS Pool(Phosphate, Cells, Besides(Bone)) Ticket(19, "FL") 01:RD-07, 01:MI-07
        MS Pool(Calcium, Cells, Tissue(Bone)) Ticket(19, "MS") 01:MI-06, 01:SP-20
        MS Pool(Creatinine, Cells, Tissue(Muscle)) Ticket(16, "MS") 01:FU-25, 01:NI-06
        MS Pool(BodyProtein, Cells, Tissue(Muscle)) Ticket(16, "MS") 01:FU-22, 01:RL-16
        MS Pool(BodyProtein, Cells, Tissue(Liver)) Ticket(16, "MS") 01:FU-22, 01:RL-16
        MS Pool(Glycogen, Cells, Tissue(Muscle)) Ticket(16, "MS") 01:FU-06, 01:RL-16
        MS Pool(AminoAcids, Cells, Tissue(Muscle)) Ticket(16, "MS") 01:FU-22
        MS Pool(Creatinine, Interstitium, Class(CapillaryBed)) Ticket(16, "FL") 01:FL-02, 01:SP-16
        MS Pool(Calcium, Interstitium, Class(CapillaryBed)) Ticket(19, "FL") 01:MI-05, 01:NT-04
        MS Pool(Magnesium, Interstitium, Class(CapillaryBed)) Ticket(19, "FL") 01:MI-05, 01:NT-04
        MS Pool(Phosphate, Interstitium, Class(CapillaryBed)) Ticket(19, "FL") 01:MI-05, 01:NT-04
        BC Pool(Sodium, Cells, Class(CapillaryBed)) Ticket(17, "FL") 01:NA-04
        BC Pool(Potassium, Cells, Tissue(Muscle)) Ticket(15, "FL") 01:KA-04, 01:RL-15
        BC Pool(Potassium, Cells, Tissue(Fat)) Ticket(15, "FL") 01:KA-04, 01:RL-15
        BC Pool(Potassium, Cells, Tissue(Lung)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Gut)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Glomerulus)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Tubule)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Brain)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Heart)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Liver)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Skin)) Ticket(17, "FL") 01:KA-05
        BC Pool(Potassium, Cells, Tissue(Bone)) Ticket(17, "FL") 01:KA-05
        BC Pool(CellAnion, Cells, Class(CapillaryBed)) Kept 01:NT-02, 01:SP-19
        BC Pool(DietBase, Cells, Class(CapillaryBed)) Ticket(18, "MT") 01:FA-05, 01:RL-18
        BC Pool(Ammonium, Cells, Tissue(Tubule)) Ticket(18, "RN") 01:FU-24, 01:NI-05, 01:SP-15
        BC Pool(AminoAcids, Cells, Tissue(Tubule)) Ticket(18, "RN") 01:FU-24
        BC Pool(DietBase, Interstitium, Class(CapillaryBed)) Ticket(18, "FL") 01:SP-18, 01:RL-18
        BC Pool(FixedAcid, Interstitium, Class(CapillaryBed)) Ticket(18, "FL") 01:FA-02, 01:RL-18
        MT Route("pulmonary bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("pulmonary bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("pulmonary bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("gut bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("gut bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("gut bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("muscle bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("muscle bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("muscle bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("glomerular bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("glomerular bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("glomerular bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("peritubular bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("peritubular bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("peritubular bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("brain bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("brain bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("brain bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("coronary bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("coronary bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("coronary bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("liver bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("liver bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("liver bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("fat bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("fat bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("fat bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("skin bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("skin bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("skin bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Route("bone bed glucose feed") Ticket(16, "MT") 01:FU-05
        MT Route("bone bed fatty acid feed") Ticket(16, "MT") 01:FU-15
        MT Route("bone bed cell water out") Ticket(17, "FL") 01:WA-08, 01:RL-17
        MT Pool(FattyAcids, Interstitium, Class(CapillaryBed)) Ticket(9, "FL") 01:FL-02, 01:SP-08
        MT Pool(Triglyceride, Cells, Tissue(Fat)) Ticket(16, "MT") 01:FU-14, 01:RL-16
        MT Pool(Glycerol, Cells, Tissue(Fat)) Ticket(16, "MT") 01:FU-14
        HP Route("insulin first pass") Ticket(15, "HP") 01:HP-06, 01:HO-01
        HP Route("albumin synthesis") Ticket(21, "HP") 01:BP-12, 01:HP-05, 01:RL-21
        HP Route("albumin loss") Ticket(21, "HP") 01:BP-14, 01:HP-05, 01:RL-21
        HP Route("fixed acid made") Ticket(18, "HP") 01:FA-01, 01:HP-04
        HP Pool(Ketones, Cells, Tissue(Liver)) Ticket(16, "HP") 01:RD-07, 01:FU-16..FU-17, 01:RL-16
        HP Pool(Ketones, Cells, Besides(Liver)) Ticket(16, "MT") 01:RD-07, 01:FU-18, 01:RL-16
        HP Pool(Ketones, Interstitium, Class(CapillaryBed)) Ticket(16, "FL") 01:FL-02, 01:SP-13
        HC Route("hemoglobin production") Ticket(21, "HC") 01:BP-01, 01:RL-21
        HC Route("hemoglobin destruction") Ticket(21, "HC") 01:BP-03, 01:RL-21
        HC Pool(Iron, Cells, Tissue(Liver)) Ticket(21, "HC") 01:BP-07..BP-08, 01:RL-21
        HC Pool(Iron, Cells, Tissue(Gut)) Ticket(21, "HC") 01:BP-09, 01:RL-21
        HC Pool(Iron, Interstitium, Tissue(Liver)) Ticket(21, "FL") 01:BP-06
        HC Pool(Iron, Interstitium, Tissue(Gut)) Ticket(21, "FL") 01:BP-06
    "#]]
    .assert_eq(&rows);
}

#[test]
fn the_hold_table_is_the_compiled_bodys_coverage_manifest_row_for_row() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let (mut manifest, mut whole_spaces) = (Vec::new(), Vec::new());
    for card in body.conserved_basis().coverage().declarations() {
        let name = card.card();
        manifest.extend(card.routes().iter().map(|&route| (name, Held::Route(route))));
        manifest.extend((card.species().iter()).map(|hold| {
            let held = Held::Pool(hold.species(), hold.space(), hold.sites());
            (name, held)
        }));
        whole_spaces.extend(card.spaces().iter().map(|&space| (name, space)));
    }
    manifest.sort_unstable();
    let mut table: Vec<(&str, Held)> = HOLD_TABLE.iter().map(|hold| (hold.card, hold.held)).collect();
    table.sort_unstable();
    table.dedup();
    assert_eq!(table.len(), HOLD_TABLE.len(), "a row twice in the table");
    let only_compiled: Vec<_> = (manifest.iter())
        .filter(|row| table.binary_search(row).is_err())
        .collect();
    let only_tabled: Vec<_> = (table.iter())
        .filter(|row| manifest.binary_search(row).is_err())
        .collect();
    assert_eq!(
        (only_compiled, only_tabled, whole_spaces),
        (Vec::new(), Vec::new(), Vec::new()),
        "(held by the body only, in the table only, spaces held whole)"
    );

    let (mut by_card, mut by_ticket) = (BTreeMap::new(), BTreeMap::new());
    for hold in HOLD_TABLE {
        *by_card.entry(hold.card).or_insert(0) += 1;
        let ticket = match hold.release {
            Release::Ticket(ticket, _) => format!("{ticket:02}"),
            Release::Kept => "kept".to_string(),
        };
        *by_ticket.entry(ticket).or_insert(0) += 1;
    }
    let routes = (HOLD_TABLE.iter())
        .filter(|hold| matches!(hold.held, Held::Route(_)))
        .count();
    let pin = format!(
        "holds {}: routes {routes}, pools {}\nby card {by_card:?}\nby ticket {by_ticket:?}\n",
        HOLD_TABLE.len(),
        HOLD_TABLE.len() - routes
    );
    expect![[r#"
        holds 113: routes 64, pools 49
        by card {"BC": 18, "EN": 25, "GI": 7, "HC": 6, "HP": 7, "MS": 14, "MT": 36}
        by ticket {"09": 1, "15": 9, "16": 36, "17": 34, "18": 6, "19": 14, "20": 3, "21": 9, "kept": 1}
    "#]]
    .assert_eq(&pin);
    Ok(())
}

const PROCESSES: &[(&str, &str, Space, &str)] = &[
    ("insulin secretion", "portal vein", Space::Lumen, "01:HO-01"),
    ("glucagon secretion", "portal vein", Space::Lumen, "01:HO-01"),
    ("insulin clearance", "central veins", Space::Lumen, "01:HO-01"),
    ("glucagon clearance", "central veins", Space::Lumen, "01:HO-01"),
    (
        "insulin first pass",
        "liver bed",
        Space::Plasma,
        "01:HO-01, plan row 20",
    ),
    ("renin secretion", "glomerular bed", Space::Plasma, "01:HO-02"),
    ("renin clearance", "central veins", Space::Lumen, "01:HO-02"),
    ("angiotensin II made", "pulmonary bed", Space::Plasma, "01:HO-03"),
    (
        "angiotensin II clearance",
        "central veins",
        Space::Lumen,
        "01:HO-03",
    ),
    ("aldosterone secretion", "central veins", Space::Lumen, "01:HO-04"),
    ("aldosterone clearance", "central veins", Space::Lumen, "01:HO-04"),
    (
        "natriuretic peptide secretion",
        "central veins",
        Space::Lumen,
        "01:HO-04",
    ),
    (
        "natriuretic peptide clearance",
        "central veins",
        Space::Lumen,
        "01:HO-04",
    ),
    (
        "parathyroid hormone secretion",
        "central veins",
        Space::Lumen,
        "01:HO-05",
    ),
    (
        "parathyroid hormone clearance",
        "central veins",
        Space::Lumen,
        "01:HO-05",
    ),
    ("cortisol secretion", "central veins", Space::Lumen, "01:HO-06"),
    ("cortisol clearance", "central veins", Space::Lumen, "01:HO-06"),
    ("vasopressin secretion", "central veins", Space::Lumen, "01:HO-07"),
    ("vasopressin clearance", "central veins", Space::Lumen, "01:HO-07"),
    ("albumin synthesis", "liver bed", Space::Plasma, "01:BP-12"),
    ("albumin loss", "liver bed", Space::Plasma, "01:BP-14"),
    ("fixed acid made", "liver bed", Space::Cells, "01:FA-01"),
    ("hemoglobin production", "central veins", Space::Lumen, "01:BP-01"),
    (
        "hemoglobin destruction",
        "gut bed",
        Space::Plasma,
        "01:BP-03, 01:NT-06",
    ),
    ("feces water", "small intestine", Space::Lumen, "01:WA-14"),
    ("feces sodium", "small intestine", Space::Lumen, "01:NA-08"),
    ("feces potassium", "small intestine", Space::Lumen, "01:KA-08"),
    ("feces chloride", "small intestine", Space::Lumen, "01:CL-07"),
    ("feces glucose", "small intestine", Space::Lumen, "01:FU-26"),
    ("feces triglyceride", "small intestine", Space::Lumen, "01:FU-26"),
    ("feces amino acids", "small intestine", Space::Lumen, "01:FU-26"),
    ("feces calcium", "small intestine", Space::Lumen, "01:MI-12"),
    ("feces phosphate", "small intestine", Space::Lumen, "01:MI-13"),
    ("feces magnesium", "small intestine", Space::Lumen, "01:MI-14"),
    ("feces iron", "small intestine", Space::Lumen, "01:BP-11"),
    (
        "skin evaporation",
        "skin bed",
        Space::Interstitium,
        "01:WA-11, plan row 20",
    ),
    (
        "sweat water",
        "skin bed",
        Space::Interstitium,
        "01:WA-12, plan row 20",
    ),
    (
        "sweat sodium",
        "skin bed",
        Space::Interstitium,
        "01:NA-07, plan row 20",
    ),
    (
        "sweat chloride",
        "skin bed",
        Space::Interstitium,
        "01:CL-06, plan row 20",
    ),
    (
        "dry heat loss",
        "skin heat site",
        Space::Thermal,
        "01:HE-08, 01:SC-04",
    ),
    (
        "skin evaporative heat",
        "skin heat site",
        Space::Thermal,
        "01:HE-09",
    ),
    ("inspired oxygen", "conducting airway", Space::Gas, "01:OX-01"),
    (
        "inspired carbon dioxide",
        "conducting airway",
        Space::Gas,
        "01:CD-05",
    ),
    (
        "inspired nitrogen gas",
        "conducting airway",
        Space::Gas,
        "01:SP-03, plan row 20",
    ),
    ("expired oxygen", "conducting airway", Space::Gas, "01:OX-06"),
    (
        "expired carbon dioxide",
        "conducting airway",
        Space::Gas,
        "01:CD-06",
    ),
    (
        "expired nitrogen gas",
        "conducting airway",
        Space::Gas,
        "01:SP-03, plan row 20",
    ),
    (
        "expired water",
        "conducting airway",
        Space::Gas,
        "01:WA-13, 06's airway exit",
    ),
    (
        "airway heat",
        "conducting airway",
        Space::Thermal,
        "01:HE-09..HE-10, 06's airway heat store",
    ),
];

#[test]
fn each_of_the_49_processes_moves_the_pool_body_01_puts_it_at() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let named = |name: &str| PROCESSES.iter().any(|process| process.0 == name);
    let mut moved = Vec::new();
    for column in body.columns() {
        let Some(receipt) = column.receipt().filter(|receipt| named(receipt.boundary())) else {
            continue;
        };
        for &(row, _) in column.terms() {
            let (site, space, _) = pool_of(&body, row);
            moved.push((receipt.boundary(), site.key(), space));
        }
    }
    moved.sort_unstable();
    let mut placed: Vec<_> = (PROCESSES.iter())
        .map(|&(name, site, space, _)| (name, site, space))
        .collect();
    placed.sort_unstable();
    assert_eq!(moved, placed);
    assert_eq!(placed.len(), 49);
    Ok(())
}

fn fl_owns(wall: &str, species: Species, bed: &str) -> bool {
    use Species::*;
    let gas = matches!(species, Oxygen | CarbonDioxide);
    let fuel = matches!(
        species,
        Glucose | FattyAcids | Glycerol | AminoAcids | Lactate | Ketones
    );
    let iron = species == Iron && matches!(bed, "liver bed" | "gut bed");
    let mineral = matches!(species, Calcium | Phosphate | Magnesium) && bed == "bone bed";
    match wall {
        "capillary wall" => !gas,
        "cell membrane" => !(gas || fuel || iron || mineral),
        _ => true,
    }
}

type Crossed = (BTreeSet<&'static str>, BTreeSet<&'static str>);

#[test]
fn fl_crosses_each_wall_with_only_the_species_body_01_gives_it() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let mut crossings: BTreeMap<(&str, Species), Crossed> = BTreeMap::new();
    for column in (body.columns().iter()).filter(|column| column.origin().owner == Fluids::CARD) {
        let mut ends: Vec<_> = (column.terms().iter())
            .map(|&(row, _)| pool_of(&body, row))
            .collect();
        ends.sort_unstable_by_key(|end| end.1);
        let wall = match ends.iter().map(|end| end.1).collect::<Vec<_>>()[..] {
            [Space::Plasma, Space::Interstitium] => "capillary wall",
            [Space::Interstitium, Space::Cells] => "cell membrane",
            [Space::Interstitium, Space::Lumen] => "lymph",
            ref other => panic!("{:?} moves {other:?}", column.origin()),
        };
        let (bed, _, species) = ends[0];
        let (laws, beds) = crossings.entry((wall, species)).or_default();
        laws.insert(column.origin().local);
        beds.insert(bed.key());
    }
    let refused: Vec<_> = (crossings.iter())
        .flat_map(|(&(wall, species), (_, beds))| beds.iter().map(move |&bed| (wall, species, bed)))
        .filter(|&(wall, species, bed)| !fl_owns(wall, species, bed))
        .collect();
    assert_eq!(refused, [], "crossings 01:RD-07 gives another card");
    let pin: Vec<String> = (crossings.iter())
        .map(|((wall, species), (laws, beds))| {
            format!("{wall}: {species:?} by {laws:?} at {} beds", beds.len())
        })
        .collect();
    expect![[r#"
        capillary wall: Water by {"starling"} at 11 beds
        capillary wall: Sodium by {"exchange sodium", "starling"} at 11 beds
        capillary wall: Potassium by {"exchange potassium", "starling"} at 11 beds
        capillary wall: Chloride by {"exchange chloride", "starling"} at 11 beds
        capillary wall: Albumin by {"exchange albumin", "starling"} at 11 beds
        capillary wall: Glucose by {"exchange glucose", "starling"} at 11 beds
        capillary wall: Glycerol by {"exchange glycerol", "starling"} at 11 beds
        capillary wall: AminoAcids by {"exchange amino acids", "starling"} at 11 beds
        capillary wall: Lactate by {"exchange lactate", "starling"} at 11 beds
        capillary wall: Urea by {"exchange urea", "starling"} at 11 beds
        cell membrane: Urea by {"cell membrane urea"} at 1 beds
        lymph: Water by {"lymph"} at 11 beds
        lymph: Sodium by {"lymph"} at 11 beds
        lymph: Potassium by {"lymph"} at 11 beds
        lymph: Chloride by {"lymph"} at 11 beds
        lymph: Albumin by {"lymph"} at 11 beds
        lymph: Glucose by {"lymph"} at 11 beds
        lymph: Triglyceride by {"lymph"} at 11 beds
        lymph: Glycerol by {"lymph"} at 11 beds
        lymph: AminoAcids by {"lymph"} at 11 beds
        lymph: Lactate by {"lymph"} at 11 beds
        lymph: Urea by {"lymph"} at 11 beds
    "#]]
    .assert_eq(&(pin.join("\n") + "\n"));
    Ok(())
}

const WALL_SOLUTES: [(Species, &str); 5] = [
    (Species::Glucose, "glucose"),
    (Species::Lactate, "lactate"),
    (Species::Glycerol, "glycerol"),
    (Species::Urea, "urea"),
    (Species::AminoAcids, "amino acids"),
];

type Moved = Vec<(&'static str, Space, Species, i64)>;

#[test]
fn five_solutes_cross_every_wall_and_urea_alone_passes_the_filter_and_crosses_the_livers_cells_by_fl()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let law = |owner: &str, local: &str| -> Vec<Moved> {
        let mut columns: Vec<Moved> = (body.columns().iter())
            .filter(|column| column.origin().owner == owner && column.origin().local == local)
            .map(|column| {
                let mut moved: Moved = (column.terms().iter())
                    .map(|&(row, count)| {
                        let (site, space, species) = pool_of(&body, row);
                        (site.key(), space, species, count)
                    })
                    .collect();
                moved.sort_unstable();
                moved
            })
            .collect();
        columns.sort_unstable();
        columns
    };
    let carrying = |columns: &[Moved], species: Species| {
        (columns.iter())
            .filter(|moved| moved.iter().any(|end| end.2 == species))
            .count()
    };
    let (starling, lymph) = (law(Fluids::CARD, "starling"), law(Fluids::CARD, "lymph"));
    let filter = law(Renal::CARD, "filtration");
    for (species, name) in WALL_SOLUTES {
        let urea = species == Species::Urea;
        let mut walls: Vec<Moved> = (BEDS.iter())
            .map(|&bed| {
                vec![
                    (bed, Space::Plasma, species, -1),
                    (bed, Space::Interstitium, species, 1),
                ]
            })
            .collect();
        walls.sort_unstable();
        assert_eq!(
            law(Fluids::CARD, &format!("exchange {name}")),
            walls,
            "{name} across the capillary walls"
        );
        assert_eq!(
            (carrying(&starling, species), carrying(&lymph, species)),
            (BEDS.len(), BEDS.len()),
            "{name} as cargo of the walls' water and of the lymph"
        );
        let membrane: Moved = vec![
            ("liver bed", Space::Interstitium, species, -1),
            ("liver bed", Space::Cells, species, 1),
        ];
        let by = |card: &str| law(card, &format!("cell membrane {name}"));
        let (crosses, stands_back) = if urea {
            (Fluids::CARD, Hepatic::CARD)
        } else {
            (Hepatic::CARD, Fluids::CARD)
        };
        assert_eq!(
            (by(crosses), by(stands_back)),
            (vec![membrane], Vec::new()),
            "{name} across the liver's cell membrane by {crosses}"
        );
        assert_eq!(
            carrying(&filter, species),
            usize::from(urea),
            "{name} through the filter"
        );
    }
    let reclaim = law(Renal::CARD, "reclaim urea");
    let mut lumens: Vec<&str> = (reclaim.iter().flatten())
        .filter(|end| end.1 == Space::Lumen)
        .map(|end| end.0)
        .collect();
    lumens.sort_unstable();
    assert_eq!(
        lumens,
        ["collecting duct", "renal tubule"],
        "the urea reclaim's edges"
    );
    assert!(
        (reclaim.iter().flatten()).all(|end| end.2 == Species::Urea),
        "the urea reclaim moves {reclaim:?}"
    );
    Ok(())
}

#[test]
fn the_coronary_bed_pays_the_stroke_work_and_the_muscle_bed_the_walls_so_none_ends_at_chemical_energy()
-> Result<(), AdmissionError> {
    let mut heart = Schema::new(body_anatomy()?)?;
    heart.carry::<Ammonium, Beds<Heart>>(Space::Cells);
    let beds: Vec<_> = (heart.pools())
        .filter(|pool| pool.2 == Species::Ammonium && pool.1 == Space::Cells)
        .map(|(site, _, _)| site.key())
        .collect();
    assert_eq!(
        beds,
        ["coronary bed"],
        "the heart's beds, where the stroke work's oxygen is read"
    );
    let body = whole_body()?;
    let mut paid = BTreeMap::new();
    for column in body.columns() {
        let origin = column.origin();
        assert!(
            column
                .receipt()
                .is_none_or(|receipt| receipt.boundary() != "chemical energy"),
            "{origin:?} ends at chemical energy"
        );
        let payer = match origin.local {
            "stroke work" => "coronary bed",
            "wall work" => "muscle bed",
            _ => continue,
        };
        let terms: BTreeSet<_> = (column.terms().iter())
            .map(|&(row, count)| {
                let (site, space, species) = pool_of(&body, row);
                (site.key(), space, species, count)
            })
            .collect();
        let expected = BTreeSet::from([
            (payer, Space::Thermal, Species::Energy, -1),
            ("body", Space::Elastic, Species::Energy, 1),
        ]);
        assert_eq!(terms, expected, "{origin:?} at {:?}", column.context());
        *paid.entry(origin.local).or_insert(0) += 1;
    }
    assert_eq!(paid, BTreeMap::from([("stroke work", 21), ("wall work", 1)]));
    Ok(())
}

/// Record 0011's consequence 43 on the body: both skin heat exits leave one store, and the thermostat's three commands
/// read that store's temperature through the skin thermoreceptor. Compile lands the thermoreceptor's read only on a
/// heat store a skin bed sits in, so that store is the one the skin bed sits in.
#[test]
fn both_skin_heat_exits_and_the_skin_thermoreceptor_are_the_store_the_skin_bed_sits_in()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let leaves = |local: &str| -> Vec<(&'static str, i64)> {
        (body.columns().iter())
            .filter(|column| column.origin().owner == "MT" && column.origin().local == local)
            .flat_map(|column| column.terms().iter())
            .map(|&(row, sign)| match pool_of(&body, row) {
                (site, Space::Thermal, Species::Energy) => (site.key(), sign),
                other => panic!("{local} moves {other:?}"),
            })
            .collect()
    };
    let (offsets, unknowns) = (body.sparsity().row_offsets(), body.sparsity().unknowns());
    let senses = |local: &'static str| -> Vec<&'static str> {
        let row = (body.rows().iter())
            .find(|row| matches!(row.kind(), RowKind::Algebraic(slot) if slot.law == LawName { owner: "NS", local }))
            .unwrap_or_else(|| panic!("no row {local}"));
        let at = row.id().index();
        let reads = &unknowns[offsets[at]..offsets[at + 1]];
        (body.rows().iter())
            .filter(|read| reads.contains(&read.unknown()))
            .filter_map(|read| match read.kind() {
                RowKind::Algebraic(slot)
                    if slot.law.owner == "MT" && slot.law.local == "tissue_temperature" =>
                {
                    match slot.at {
                        Context::Site(store) => Some(store.key()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    };
    let store = "skin heat site";
    assert_eq!(leaves("dry heat loss"), [(store, -1)]);
    assert_eq!(leaves("skin evaporative heat"), [(store, -1)]);
    for command in ["sudomotor command", "constrictor command", "shiver command"] {
        assert_eq!(senses(command), [store], "the {command} senses the skin's store");
    }
    Ok(())
}

#[test]
fn the_whole_body_holds_its_rows_columns_and_digests() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let mut kinds = BTreeMap::new();
    for row in body.rows() {
        let kind = match row.kind() {
            RowKind::Amount { .. } => "amount",
            RowKind::Memory(_) => "memory",
            RowKind::Algebraic(_) => "algebraic",
        };
        *kinds.entry(kind).or_insert(0) += 1;
    }
    let basis = body.conserved_basis();
    let stated = body.bind(body_packet(&body)?)?.packet_hash().digest();
    let pin = format!(
        "rows {} {kinds:?}, columns {}, jacobian nonzeros {}, blocks {}, largest block {}, parameter slots {}, conserved combinations {}, held pools {}, held route columns {}\nmodel hash {}\nconserved basis {}\nstated packet {}\n",
        body.rows().len(),
        body.columns().len(),
        body.sparsity().unknowns().len(),
        body.blocks().len(),
        (body.blocks().iter())
            .map(|block| block.rows().len())
            .max()
            .unwrap_or(0),
        body.parameters().len(),
        basis.combinations().len(),
        basis.coverage().pools().len(),
        basis.coverage().held_routes().len(),
        hex(body.model_hash().digest()),
        hex(basis.digest()),
        hex(stated),
    );
    expect![[r#"
        rows 1493 {"algebraic": 207, "amount": 1264, "memory": 22}, columns 1668, jacobian nonzeros 11365, blocks 356, largest block 822, parameter slots 874, conserved combinations 320, held pools 258, held route columns 64
        model hash 2940206cab1e7d271c6c11ee5407a568fbb000e49f22860124a9786163ce6321
        conserved basis baa7671b56902608eff98c80a796515eb49e898b65ac3fd15a2ffd9eb2fa62a5
        stated packet 3d3de0ed3813ddc55408da608eeb5d9c822e556684686ffec7b9d863e41eb7f7
    "#]].assert_eq(&pin);
    Ok(())
}

#[test]
fn admission_refuses_the_body_before_any_solve_unless_its_port_states_sleep_the_room_and_the_clock()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let lens = body_lens(&body)?;
    let refused = |events: Vec<BoundaryEvent>| -> Result<Option<AdmissionError>, AdmissionError> {
        let (parameters, port) = (body.bind(body_packet(&body)?)?, BoundaryPort::new(events)?);
        let request = InitializationRequest::at(anchor_moment()).reading(&lens);
        Ok(body.initialization(parameters, port, request).err())
    };
    let unstated = |input| Some(AdmissionError::InputUnstated { input });
    let (awake, room, clock) = (
        || body_awake(anchor_moment()),
        || body_room(anchor_moment()),
        || body_clock(anchor_moment()),
    );
    assert_eq!(refused(vec![room(), clock()])?, unstated(Lasting::Sleep));
    assert_eq!(
        refused(vec![awake(), clock()])?,
        unstated(Lasting::AirTemperature)
    );
    assert_eq!(refused(vec![awake(), room()])?, unstated(Lasting::ClockCosine));
    assert_eq!(refused(vec![awake(), room(), clock()])?, None);
    Ok(())
}

#[test]
fn the_clock_stated_one_and_two_days_past_midnight_after_noon_off_the_whole_second_carries_its_time_of_day() {
    const SECOND: u64 = 1_000_000_000;
    const DAY: u64 = 24 * 3_600 * SECOND;
    let since_midnight_ns = ((18 * 60 + 55) * 60 + 7) * SECOND + 1;
    let read = |event| BoundaryPort::new(vec![event]).map(|port| port.digest());
    for (days, past) in [(1, "a day"), (2, "two days")] {
        let at = SimTime::from_ns(days * DAY + since_midnight_ns);
        let stated = body_clock(at);
        let carried = BoundaryEvent::new(stated.id(), at, BoundaryInput::Clock(Clock { since_midnight_ns }));
        assert_eq!(
            read(stated),
            read(carried),
            "{past} past 18:55:07 and 1 ns, the clock states 18:55:07 and 1 ns"
        );
    }
}

#[test]
fn the_body_anchors_sleep_the_room_the_clock_and_the_standing_intake_from_that_time()
-> Result<(), AdmissionError> {
    let at = anchor_moment();
    let anchored = WholeBody::anchored(at);
    let held = BoundaryPort::new(anchored.clone())?.digest();
    let stated = |exponent| {
        vec![
            body_awake(at),
            body_room(at),
            body_clock(at),
            body_standing_intake(at, exponent),
        ]
    };
    let lengths: Vec<u32> = (0..32)
        .filter(|&exponent| BoundaryPort::new(stated(exponent)).is_ok_and(|port| port.digest() == held))
        .collect();
    assert_eq!(
        (anchored.len(), lengths.len()),
        (4, 1),
        "four events at the anchor, one the standing intake from it"
    );
    Ok(())
}

#[test]
fn emptying_reads_the_stomach_alone_and_carries_all_twelve_species() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let lumen = |row: RowId| match body.rows()[row.index()].kind() {
        RowKind::Amount {
            site,
            space: Space::Lumen,
            species,
        } => Some((site.key(), species)),
        _ => None,
    };
    let emptied: Vec<Species> = (body.columns().iter())
        .filter_map(|column| match column.terms() {
            &[(from, -1), (to, 1)] | &[(to, 1), (from, -1)] => match (lumen(from), lumen(to)) {
                (Some(("stomach", species)), Some(("small intestine", into))) if species == into => {
                    Some(species)
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    let species: BTreeSet<Species> = emptied.iter().copied().collect();
    assert_eq!(
        (emptied.len(), species.len()),
        (12, 12),
        "the stomach empties {emptied:?}"
    );
    let intestine: Vec<UnknownId> = (body.rows().iter())
        .filter(|row| matches!(row.kind(), RowKind::Amount { site, .. } if site.key() == "small intestine"))
        .map(|row| row.unknown())
        .collect();
    let (offsets, unknowns) = (body.sparsity().row_offsets(), body.sparsity().unknowns());
    let mut read = 0;
    for row in body.rows() {
        let Some(("stomach", of)) = lumen(row.id()) else {
            continue;
        };
        if species.contains(&of) {
            let at = row.id().index();
            let reads = &unknowns[offsets[at]..offsets[at + 1]];
            assert!(
                !reads.iter().any(|unknown| intestine.contains(unknown)),
                "the stomach's {of:?} reads the small intestine"
            );
            read += 1;
        }
    }
    assert_eq!(read, 12, "a stomach row for each species it empties");
    Ok(())
}

type Ends = BTreeSet<(&'static str, Space, i64)>;

#[test]
fn each_deferred_absorption_is_one_gi_column_from_the_small_intestine_to_the_gut_beds_plasma() {
    let body = whole_body().expect("compiled");
    let mut absorbed: BTreeMap<Species, Vec<Ends>> = BTreeMap::new();
    for column in body.columns() {
        let origin = column.origin();
        if origin.owner != Gastrointestinal::CARD || !origin.local.starts_with("absorb ") {
            continue;
        }
        let mut species = BTreeSet::new();
        let mut ends = BTreeSet::new();
        for &(row, sign) in column.terms() {
            if let RowKind::Amount {
                site,
                space,
                species: moved,
            } = body.rows()[row.index()].kind()
            {
                species.insert(moved);
                ends.insert((site.key(), space, sign));
            }
        }
        assert_eq!(species.len(), 1, "{origin:?} moves one species, not {species:?}");
        let moved = *species.first().expect("one species");
        absorbed.entry(moved).or_default().push(ends);
    }
    let own: BTreeSet<Species> = [
        Species::Water,
        Species::Sodium,
        Species::Potassium,
        Species::Chloride,
        Species::Glucose,
        Species::AminoAcids,
    ]
    .into();
    let deferred: BTreeSet<Species> = DEFERRED_ABSORPTION.iter().map(|&(species, _)| species).collect();
    assert_eq!(
        deferred.len(),
        DEFERRED_ABSORPTION.len(),
        "a species is mapped twice"
    );
    let found: BTreeSet<Species> = absorbed.keys().copied().collect();
    assert_eq!(
        found,
        own.union(&deferred).copied().collect(),
        "every absorption column is ticket 13's own or a mapped stand-in"
    );
    let expected: BTreeSet<(&str, Space, i64)> = [
        ("small intestine", Space::Lumen, -1),
        ("gut bed", Space::Plasma, 1),
    ]
    .into();
    for (species, release) in DEFERRED_ABSORPTION {
        let columns = &absorbed[&species];
        assert_eq!(columns.len(), 1, "{species:?} has one absorption column");
        assert_eq!(
            columns[0], expected,
            "{species:?} leaves the lumen for the gut bed's plasma"
        );
        assert!(
            matches!(release, Release::Ticket(18 | 19 | 21, card) if card == Gastrointestinal::CARD),
            "{species:?} is released by ticket 18, 19 or 21 on the GI card, not {release:?}"
        );
    }
    let pin: Vec<String> = DEFERRED_ABSORPTION
        .iter()
        .map(|(s, r)| format!("{s:?} {r:?}"))
        .collect();
    assert_eq!(
        pin.join(", "),
        "DietBase Ticket(18, \"GI\"), Calcium Ticket(19, \"GI\"), Phosphate Ticket(19, \"GI\"), \
         Magnesium Ticket(19, \"GI\"), Iron Ticket(21, \"GI\")"
    );
}

#[test]
fn the_meals_twelve_species_enter_the_stomachs_lumen() -> Result<(), AdmissionError> {
    use Species::*;
    let meal = [
        (Water, "gut water"),
        (Sodium, "gut sodium"),
        (Potassium, "gut potassium"),
        (Chloride, "gut chloride"),
        (Glucose, "gut glucose"),
        (Triglyceride, "gut triglyceride"),
        (AminoAcids, "gut amino acids"),
        (DietBase, "gut diet base"),
        (Calcium, "gut calcium"),
        (Phosphate, "gut phosphate"),
        (Magnesium, "gut magnesium"),
        (Iron, "gut iron"),
    ];
    let body = whole_body()?;
    let mut delivered = Vec::new();
    for column in body.columns() {
        let receipt = column.receipt().map(|receipt| receipt.boundary());
        let Some(name) = receipt.filter(|name| meal.iter().any(|&(_, eaten)| eaten == *name)) else {
            continue;
        };
        let terms: Vec<_> = (column.terms().iter())
            .map(|&(row, count)| {
                let (site, space, species) = pool_of(&body, row);
                (site.key(), space, species, count)
            })
            .collect();
        delivered.push((name, column.origin().owner, terms));
    }
    delivered.sort_unstable();
    let mut expected: Vec<_> = (meal.into_iter())
        .map(|(species, name)| (name, Boundary::CARD, vec![("stomach", Space::Lumen, species, 1)]))
        .collect();
    expected.sort_unstable();
    assert_eq!(delivered, expected, "(receipt, owner, terms) of each delivery");
    Ok(())
}

#[test]
fn the_bodys_own_drift_bounds_are_its_stated_ones() -> Result<(), AdmissionError> {
    #[derive(Clone, Copy)]
    struct Stated {
        species: [(Species, f64); 7],
        elements: [(Element, f64); 3],
        payer_hydrogen: f64,
        liver_hydrogen: f64,
    }
    impl DriftTable for Stated {
        fn names(&self, species: Species) -> bool {
            self.species.iter().any(|(named, _)| *named == species)
        }
        fn drift<Q: Substance>(&self) -> Result<Measure<Q>, AdmissionError> {
            let named = self.species.iter().find(|(named, _)| *named == Q::SPECIES);
            Measure::new(named.map_or(f64::NAN, |(_, drift)| *drift))
        }
        fn element(&self, element: Element, at: &[SiteId]) -> Result<Option<Measure<Atoms>>, AdmissionError> {
            if element == Element::Hydrogen
                && at
                    .iter()
                    .all(|site| matches!(site.key(), "coronary bed" | "muscle bed"))
            {
                return Measure::new(self.payer_hydrogen).map(Some);
            }
            if element == Element::Hydrogen && at.iter().any(|site| site.key() == "liver bed") {
                return Measure::new(self.liver_hydrogen).map(Some);
            }
            let named = self.elements.iter().find(|(named, _)| *named == element);
            named.map(|(_, drift)| Measure::new(*drift)).transpose()
        }
    }
    let body = whole_body()?;
    let window = core::num::NonZeroU64::new(10_000_000_000).ok_or(AdmissionError::NonFinite)?;
    let windows = SlidingWindows::new(window, 60_000_000_000)?;
    let digest = |table: &Stated| -> Result<Digest, AdmissionError> {
        Ok(certificate_with(&body, windows, table)?.digest())
    };
    let stated = Stated {
        species: [
            (Species::Energy, 2e6),
            (Species::Water, 8e-2),
            (Species::Sodium, 1e-2),
            (Species::Chloride, 1e-2),
            (Species::Potassium, 3e-4),
            (Species::Vasopressin, 6e-2),
            (Species::NitrogenGas, 2e4),
        ],
        elements: [
            (Element::Carbon, 6e2),
            (Element::Hydrogen, 2e-4),
            (Element::Oxygen, 2e4),
        ],
        payer_hydrogen: 2.0,
        liver_hydrogen: 7e-2,
    };
    // The body's policy also states windows between breath edges, which `body_run`'s RULE holds, so its drift bounds
    // are compared one combination at a time.
    let (body_policy, stated_policy) = (
        body_certificate(&body, windows)?,
        certificate_with(&body, windows, &stated)?,
    );
    for quantity in body.conserved_basis().ids() {
        let [ours, theirs] =
            [&body_policy, &stated_policy].map(|policy| policy.drift(quantity).map(|drift| drift.bits()));
        assert_eq!(ours, theirs, "{quantity:?}");
    }
    let policy = stated_policy.digest();
    for by in [0.5, 2.0] {
        for index in 0..stated.species.len() {
            let mut moved = stated;
            moved.species[index].1 *= by;
            let named = moved.species[index].0;
            assert_ne!(policy, digest(&moved)?, "{named:?} times {by}");
        }
        for index in 0..stated.elements.len() {
            let mut moved = stated;
            moved.elements[index].1 *= by;
            let named = moved.elements[index].0;
            assert_ne!(policy, digest(&moved)?, "{named:?} times {by}");
        }
        let moved = Stated {
            payer_hydrogen: stated.payer_hydrogen * by,
            ..stated
        };
        assert_ne!(policy, digest(&moved)?, "the payer's hydrogen times {by}");
        let moved = Stated {
            liver_hydrogen: stated.liver_hydrogen * by,
            ..stated
        };
        assert_ne!(policy, digest(&moved)?, "the liver's hydrogen times {by}");
    }
    Ok(())
}

#[test]
fn each_beds_glycolysis_and_lactate_burn_carry_their_atoms_and_energy_into_its_cells_and_heat()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let mut seen = [0; 2];
    for column in body.columns() {
        let (which, expected): (usize, &[(Species, Space, i64)]) = match column.origin().local {
            "glycolysis" => (
                0,
                &[
                    (Species::Glucose, Space::Cells, -1),
                    (Species::Lactate, Space::Cells, 2),
                    (Species::Energy, Space::Thermal, 10_000),
                ],
            ),
            "lactate burn" => (
                1,
                &[
                    (Species::Lactate, Space::Cells, -1),
                    (Species::Oxygen, Space::Cells, -3),
                    (Species::CarbonDioxide, Space::Cells, 3),
                    (Species::Water, Space::Cells, 3),
                    (Species::Energy, Space::Thermal, 45_000),
                ],
            ),
            _ => continue,
        };
        let Context::Site(bed) = column.context() else {
            panic!("a reaction off a bed: {:?}", column.context());
        };
        let mut terms: Vec<(RowKind, i64)> = (column.terms().iter())
            .map(|(row, count)| (body.rows()[row.index()].kind(), *count))
            .collect();
        let mut wanted: Vec<(RowKind, i64)> = (expected.iter())
            .map(|&(species, space, count)| {
                (
                    RowKind::Amount {
                        site: bed,
                        species,
                        space,
                    },
                    count,
                )
            })
            .collect();
        terms.sort_by_key(|term| format!("{term:?}"));
        wanted.sort_by_key(|term| format!("{term:?}"));
        assert_eq!(terms, wanted, "{:?} at {bed:?}", column.origin());
        seen[which] += 1;
    }
    assert_eq!(seen, [11, 11]);
    Ok(())
}

#[test]
fn each_beds_burns_carry_their_fuels_atoms_and_energy_into_its_cells_and_heat() -> Result<(), AdmissionError>
{
    let body = whole_body()?;
    let mut seen = [0; 2];
    for column in body.columns() {
        let (which, fuel, expected) = match column.origin().local {
            "glucose burn" => (0, Species::Glucose, [-1, -6, 6, 6, 100_000]),
            "fatty acid burn" => (1, Species::FattyAcids, [-1, -23, 16, 16, 300_000]),
            _ => continue,
        };
        let Context::Site(bed) = column.context() else {
            panic!("a burn off a bed: {:?}", column.context());
        };
        let at = |species, space| RowKind::Amount {
            site: bed,
            species,
            space,
        };
        let rows = [
            at(fuel, Space::Cells),
            at(Species::Oxygen, Space::Cells),
            at(Species::CarbonDioxide, Space::Cells),
            at(Species::Water, Space::Cells),
            at(Species::Energy, Space::Thermal),
        ];
        let terms: Vec<(RowKind, i64)> = (column.terms().iter())
            .map(|(row, count)| (body.rows()[row.index()].kind(), *count))
            .collect();
        let wanted: Vec<(RowKind, i64)> = rows.into_iter().zip(expected).collect();
        assert_eq!(
            terms.len(),
            wanted.len(),
            "{:?} at {bed:?}: {terms:?}",
            column.origin()
        );
        for term in &wanted {
            assert!(
                terms.contains(term),
                "{:?} at {bed:?} lacks {term:?}: {terms:?}",
                column.origin()
            );
        }
        seen[which] += 1;
    }
    assert_eq!(seen, [11, 11]);
    Ok(())
}

const BURNS: [&str; 4] = ["fatty acid burn", "glucose burn", "glycolysis", "lactate burn"];
type Reaction = (&'static str, &'static [(Species, i64)], i64);

const LIVER_REACTIONS: [Reaction; 5] = [
    (
        "glycogen made",
        &[
            (Species::Glucose, -20),
            (Species::Oxygen, -6),
            (Species::Glycogen, 19),
            (Species::CarbonDioxide, 6),
            (Species::Water, 25),
        ],
        81_000,
    ),
    (
        "glycogen broken down",
        &[
            (Species::Glycogen, -1),
            (Species::Water, -1),
            (Species::Glucose, 1),
        ],
        1_000,
    ),
    (
        "glucose from lactate",
        &[
            (Species::Lactate, -3),
            (Species::Oxygen, -3),
            (Species::Glucose, 1),
            (Species::CarbonDioxide, 3),
            (Species::Water, 3),
        ],
        35_000,
    ),
    (
        "glucose from glycerol",
        &[
            (Species::Glycerol, -2),
            (Species::Oxygen, -1),
            (Species::Glucose, 1),
            (Species::Water, 2),
        ],
        24_000,
    ),
    (
        "amino acids into urea and glucose",
        &[
            (Species::AminoAcids, -8),
            (Species::Oxygen, -6),
            (Species::Urea, 4),
            (Species::Glucose, 3),
            (Species::CarbonDioxide, 2),
            (Species::Water, 2),
        ],
        100_000,
    ),
];

#[test]
fn the_liver_bed_takes_heat_from_the_four_burns_and_the_livers_five_reactions_each_once()
-> Result<(), AdmissionError> {
    let body = whole_body()?;
    let mut posting: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for column in body.columns() {
        let Context::Site(bed) = column.context() else {
            continue;
        };
        let at = |species, space| RowKind::Amount {
            site: bed,
            species,
            space,
        };
        let terms: Vec<(RowKind, i64)> = (column.terms().iter())
            .map(|(row, count)| (body.rows()[row.index()].kind(), *count))
            .collect();
        let heat = at(Species::Energy, Space::Thermal);
        if !BEDS.contains(&bed.key()) || !terms.iter().any(|&(row, count)| row == heat && count > 0) {
            continue;
        }
        let origin = column.origin();
        posting
            .entry(bed.key())
            .or_default()
            .push((origin.owner, origin.local));
        if origin.owner != Hepatic::CARD {
            continue;
        }
        let (_, cells, energy) = (LIVER_REACTIONS.iter())
            .find(|(name, ..)| *name == origin.local)
            .unwrap_or_else(|| panic!("{origin:?} is none of the liver's five reactions"));
        let wanted: Vec<(RowKind, i64)> = (cells.iter())
            .map(|&(species, count)| (at(species, Space::Cells), count))
            .chain([(heat, *energy)])
            .collect();
        assert_eq!(terms.len(), wanted.len(), "{origin:?}: {terms:?}");
        for term in &wanted {
            assert!(terms.contains(term), "{origin:?} lacks {term:?}: {terms:?}");
        }
    }
    for bed in BEDS {
        let mut stated: Vec<(&str, &str)> = BURNS.map(|burn| (Metabolism::CARD, burn)).to_vec();
        if *bed == "liver bed" {
            stated.extend(LIVER_REACTIONS.map(|(name, ..)| (Hepatic::CARD, name)));
        }
        let mut laws = posting.remove(bed).unwrap_or_default();
        laws.sort_unstable();
        stated.sort_unstable();
        assert_eq!(laws, stated, "the laws that post heat in the {bed}");
    }
    Ok(())
}
