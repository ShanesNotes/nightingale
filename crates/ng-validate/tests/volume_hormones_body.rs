extern crate alloc;

use core::cell::RefCell;
use core::num::NonZeroU64;
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const PASSES: usize = 4;
const NOTE: &str = "synthetic fixture for volume-hormone body wiring checks";

const VOLUME_HORMONES: [Species; 3] = [
    Species::AngiotensinII,
    Species::Aldosterone,
    Species::NatriureticPeptide,
];

fn amount_row(body: &CompiledBody, site_key: &str, space: Space, species: Species) -> Option<RowId> {
    body.rows().iter().find_map(|row| match row.kind() {
        RowKind::Amount {
            site,
            space: sp,
            species: q,
        } if site.key() == site_key && sp == space && q == species => Some(row.id()),
        _ => None,
    })
}

fn moves_species_at(
    body: &CompiledBody,
    col: &Column,
    site_key: &str,
    space: Space,
    species: Species,
) -> bool {
    let Some(target) = amount_row(body, site_key, space, species) else {
        return false;
    };
    col.terms().iter().any(|&(row, sign)| row == target && sign != 0)
}

#[test]
fn whole_body_places_volume_hormones_receptors_arrows_and_renal_answer() -> Result<(), AdmissionError> {
    let body = whole_body()?;
    let columns = body.columns();

    for (site_key, species) in [
        ("glomerular bed", Species::AngiotensinII),
        ("peritubular bed", Species::AngiotensinII),
        ("systemic arteries", Species::AngiotensinII),
        ("peritubular bed", Species::Aldosterone),
        ("peritubular bed", Species::NatriureticPeptide),
    ] {
        assert!(
            amount_row(&body, site_key, Space::Bound, species).is_some(),
            "missing Bound pool {species:?} at {site_key}"
        );
        let bound_col = columns.iter().any(|col| {
            col.origin().owner == Receptor::CARD
                && moves_species_at(&body, col, site_key, Space::Bound, species)
        });
        assert!(
            bound_col,
            "missing Receptor column moving {species:?} Bound at {site_key}"
        );
    }

    for (owner, local_part) in [
        (Cardiovascular::CARD, "atrial_wall_stress"),
        (Nervous::CARD, "vasopressin_drive"),
        (Renal::CARD, "renin_secretion"),
        (Endocrine::CARD, "atrial wall stress memory"),
        (Endocrine::CARD, "renin secretion"),
        (Endocrine::CARD, "angiotensin II"),
    ] {
        let found = body.rows().iter().any(|row| match row.kind() {
            RowKind::Memory(slot) | RowKind::Algebraic(slot) => {
                slot.law.owner == owner && slot.law.local.contains(local_part)
            }
            _ => false,
        }) || columns
            .iter()
            .any(|col| col.origin().owner == owner && col.origin().local.contains(local_part));
        assert!(found, "missing wired law {owner}:{local_part}");
    }

    let filter_cols: Vec<&Column> = columns
        .iter()
        .filter(|col| col.origin() == FluidRoute::Filtration.law())
        .collect();
    assert!(!filter_cols.is_empty(), "expected at least one filtration column");
    let sign_at = |col: &Column, site_key: &str, space: Space, species: Species| -> Option<i64> {
        let target = amount_row(&body, site_key, space, species)?;
        col.terms()
            .iter()
            .find_map(|&(row, sign)| (row == target).then_some(sign))
    };
    let water_ok = filter_cols.iter().any(|col| {
        sign_at(col, "glomerular bed", Space::Plasma, Species::Water).is_some_and(|s| s < 0)
            && sign_at(col, "renal tubule", Space::Lumen, Species::Water).is_some_and(|s| s > 0)
    });
    assert!(
        water_ok,
        "expected water filtration column from glomerular bed plasma to renal tubule lumen"
    );
    let sodium_ok = filter_cols.iter().any(|col| {
        sign_at(col, "glomerular bed", Space::Plasma, Species::Sodium).is_some_and(|s| s < 0)
            && sign_at(col, "renal tubule", Space::Lumen, Species::Sodium).is_some_and(|s| s > 0)
    });
    assert!(sodium_ok, "expected sodium filtration positive-control column");
    let rows = body.rows();
    for retained in [
        Species::AngiotensinII,
        Species::Aldosterone,
        Species::NatriureticPeptide,
        Species::Renin,
        Species::Vasopressin,
        Species::Albumin,
    ] {
        for col in &filter_cols {
            let leaks = col.terms().iter().any(|&(row, sign)| {
                sign != 0
                    && matches!(rows[row.index()].kind(), RowKind::Amount { species, .. } if species == retained)
            });
            assert!(!leaks, "filtration column {col:?} must retain {retained:?}");
        }
    }

    for lumen_key in ["renal tubule", "collecting duct"] {
        for species in [Species::Sodium, Species::Potassium, Species::Chloride] {
            let reclaim_col = columns.iter().any(|col| {
                col.origin().owner == Renal::CARD
                    && moves_species_at(&body, col, lumen_key, Space::Lumen, species)
                    && moves_species_at(&body, col, "peritubular bed", Space::Plasma, species)
            });
            assert!(
                reclaim_col,
                "missing renal reclaim {species:?} on {lumen_key} -> peritubular bed"
            );
        }
    }

    for hormone in VOLUME_HORMONES {
        let starling_carries = columns.iter().any(|col| {
            col.origin() == FluidRoute::Starling.law()
                && moves_species_at(&body, col, "peritubular bed", Space::Plasma, hormone)
                && moves_species_at(&body, col, "peritubular bed", Space::Interstitium, hormone)
        });
        assert!(
            starling_carries,
            "Starling route must carry {hormone:?} across peritubular bed"
        );

        let lymph_carries = columns.iter().any(|col| {
            col.origin() == FluidRoute::Lymph.law()
                && moves_species_at(&body, col, "peritubular bed", Space::Interstitium, hormone)
                && moves_species_at(&body, col, "central veins", Space::Lumen, hormone)
        });
        assert!(
            lymph_carries,
            "Lymph route must carry {hormone:?} from peritubular bed to central veins"
        );

        let wall_exchange = columns.iter().any(|col| {
            col.origin().owner == Fluids::CARD
                && col.origin() != FluidRoute::Starling.law()
                && col.origin() != FluidRoute::Lymph.law()
                && moves_species_at(&body, col, "peritubular bed", Space::Plasma, hormone)
                && moves_species_at(&body, col, "peritubular bed", Space::Interstitium, hormone)
        });
        assert!(
            wall_exchange,
            "independent capillary-wall exchange must carry {hormone:?} across peritubular bed"
        );
    }

    Ok(())
}

type Settled = Result<Vec<f64>, String>;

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
                let stage = problem
                    .evaluate(&workspace.point(start))
                    .map_err(|failure| format!("stage evaluation failed: {failure:?}"))?;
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
                rates(&held)
            };
            *self.out.borrow_mut() = Some(settle());
        }
        Err(ticket.refuse(NumericalRefusal::IterationLimit))
    }
}

macro_rules! carry_hormone {
    ($schema:expr, $species:ty) => {
        $schema.carry::<$species, Blood>(Space::Plasma);
        $schema.carry::<$species, Blood>(Space::Lumen);
        $schema.carry::<$species, CapillaryBed>(Space::Interstitium);
    };
}

#[test]
fn starling_and_lymph_carry_volume_hormones_with_water_even_with_equal_concentrations()
-> Result<(), AdmissionError> {
    let origin = || Measure::new(0.0).expect("finite");
    let pos = || Position::new(origin(), origin(), origin());
    let mut map = AnatomyBuilder::new();
    let root = map.site::<EnclosedSpace>("body", pos());
    let bed = map.site::<CapillaryBed>("capillary bed", pos());
    let bed_id = bed.id();
    let vein = map.site::<VesselSegment>("vein", pos()).id();
    map.contain(root.id(), bed_id);
    map.contain(root.id(), vein);
    map.enclose(&root, &[bed_id, vein], Compliance::Rigid);
    map.connect(Network::Vascular, bed_id, vein);
    map.connect(Network::Vascular, vein, bed_id);
    map.connect(Network::Lymph, bed_id, vein);
    let mut schema = Schema::new(map.finish()?)?;
    schema.partial_volume(Measure::new(1.0)?)?;
    schema.leave_out(Space::Cells, "water-carriage check has no cells");
    schema.leave_out(Space::Fluid, "water-carriage check uses a rigid enclosure");
    schema.carry::<Water, Blood>(Space::Plasma);
    schema.carry::<Water, Blood>(Space::Lumen);
    schema.carry::<Water, CapillaryBed>(Space::Interstitium);
    carry_hormone!(schema, AngiotensinII);
    carry_hormone!(schema, Aldosterone);
    carry_hormone!(schema, NatriureticPeptide);
    schema.carry::<Vasopressin, Blood>(Space::Plasma);
    schema.carry::<Vasopressin, Blood>(Space::Lumen);

    let body = assemble(schema, |mut body| {
        let class = RateClass::new(RateBand::Reflex, SECOND)?;
        let (mut cv, ports) = body.cardiovascular()?.parts();
        let (row, _) = ports.blood_pressure(&mut cv);
        let stated =
            cv.site_parameter::<Blood, Pressure>(ParameterKey::new("test.pressure"), Admissible::finite());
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
        water.keeps_back::<Vasopressin>(&mut fl);
        let starling_param =
            fl.parameter::<Rate<Water>>(ParameterKey::new("test.starling-water"), Admissible::positive());
        let starling_rate = fl.site_kernel(|mut k| {
            let r = k.parameter(&starling_param);
            k.finish(r, fl.every_mode(), class)
        });
        fl.transfer_at(&water, starling_rate);
        ng_fluids::volume_hormone_exchange(&mut fl, &ports, &water)?;

        let lymph = ports.lymph(&mut fl);
        lymph.keeps_back::<Vasopressin>(&mut fl);
        let lymph_param =
            fl.parameter::<Rate<Water>>(ParameterKey::new("test.lymph-water"), Admissible::positive());
        let lymph_rate = fl.edge_kernel(|mut k| {
            let r = k.parameter(&lymph_param);
            k.finish(r, fl.every_mode(), class)
        });
        fl.transfer_along(&lymph, lymph_rate);
        body.add(fl.finish());
        body.compile()
    })?;

    let starling_water = 2.0_f64;
    let lymph_water = 0.5_f64;
    let plasma_water = 100.0_f64;
    let tissue_water = 200.0_f64;
    let vein_water = 100.0_f64;
    let conc = 0.02_f64;

    let mut packet = ParameterPacket::new();
    for id in [bed_id, vein] {
        packet.synthetic::<Pressure>(
            ParameterKey::new("test.pressure"),
            Binding::Site(id),
            Measure::new(10.0).expect("finite"),
            NOTE,
        )?;
    }
    packet.synthetic::<Rate<Water>>(
        ParameterKey::new("test.starling-water"),
        Binding::Body,
        Measure::new(starling_water).expect("finite"),
        NOTE,
    )?;
    packet.synthetic::<Rate<Water>>(
        ParameterKey::new("test.lymph-water"),
        Binding::Body,
        Measure::new(lymph_water).expect("finite"),
        NOTE,
    )?;
    packet.synthetic::<Rate<Water>>(
        ParameterKey::new("fl.ion-exchange"),
        Binding::Site(bed_id),
        Measure::new(10.0).expect("finite"),
        NOTE,
    )?;
    packet.start_rest(
        &body,
        |kind| match kind {
            RowKind::Amount { site, space, species } => match (site.key(), space, species) {
                ("capillary bed", Space::Plasma, Species::Water) => plasma_water,
                ("capillary bed", Space::Interstitium, Species::Water) => tissue_water,
                ("vein", Space::Lumen, Species::Water) => vein_water,
                ("capillary bed", Space::Plasma, _) => plasma_water * conc,
                ("capillary bed", Space::Interstitium, _) => tissue_water * conc,
                ("vein", Space::Lumen, _) => vein_water * conc,
                _ => 1.0,
            },
            _ => 0.0,
        },
        NOTE,
    )?;
    packet.within(ErrorScales::uniform(Measure::new(1e-9)?, Measure::new(1e-10)?)?);

    let boundary = BoundaryPort::new(Vec::new())?;
    let rows: Vec<RowKind> = body.rows().iter().map(|row| row.kind()).collect();
    let probe = Probe {
        inner: ReferenceIntegrator::new(SECOND),
        algebraic: rows
            .iter()
            .map(|kind| matches!(kind, RowKind::Algebraic(_)))
            .collect(),
        out: RefCell::new(None),
    };
    let store = MemoryStore::default();
    let lens = body.lens(Vec::new(), NonZeroU64::new(SECOND).expect("nonzero"))?;
    admit_solved(&body, packet, boundary, &probe, &lens, &store)
        .expect("admit_solved succeeds")
        .session
        .step();
    let rates = probe
        .out
        .into_inner()
        .expect("probe evaluated rates")
        .expect("rate evaluation succeeded");

    let rate_of = |site_key: &str, space: Space, species: Species| -> f64 {
        let id = amount_row(&body, site_key, space, species)
            .unwrap_or_else(|| panic!("missing row ({site_key}, {space:?}, {species:?})"));
        let idx = body
            .rows()
            .iter()
            .position(|row| row.id() == id)
            .expect("row index");
        rates[idx]
    };

    let eps = 1e-12;
    for hormone in VOLUME_HORMONES {
        let p_rate = rate_of("capillary bed", Space::Plasma, hormone);
        let i_rate = rate_of("capillary bed", Space::Interstitium, hormone);
        let v_rate = rate_of("vein", Space::Lumen, hormone);
        assert!(
            (p_rate + starling_water * conc).abs() < eps,
            "{hormone:?} plasma rate {p_rate} != {}",
            -(starling_water * conc)
        );
        assert!(
            (i_rate - (starling_water - lymph_water) * conc).abs() < eps,
            "{hormone:?} interstitium rate {i_rate} != {}",
            (starling_water - lymph_water) * conc
        );
        assert!(
            (v_rate - lymph_water * conc).abs() < eps,
            "{hormone:?} vein rate {v_rate} != {}",
            lymph_water * conc
        );
    }

    for (site_key, space) in [("capillary bed", Space::Plasma), ("vein", Space::Lumen)] {
        let vp_rate = rate_of(site_key, space, Species::Vasopressin);
        assert!(
            vp_rate.abs() < eps,
            "kept-back Vasopressin must stay at 0 at ({site_key}, {space:?}), got {vp_rate}"
        );
    }

    Ok(())
}
