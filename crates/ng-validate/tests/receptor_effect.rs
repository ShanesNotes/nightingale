//! Admission and the receptor's effect. The first fixture is a body of the receptor card alone: the sinoatrial
//! junction binds norepinephrine and acetylcholine and the peritubular bed binds vasopressin, as in the slice, and no
//! law reads an effect, so a start is refused there only for what the receptor's own rows hold. The others are one
//! junction with one row set from a parameter. Every value is synthetic.

use core::num::{NonZeroU32, NonZeroU64};
use ng_contract::*;
use ng_validate::*;

const SECOND: u64 = 1_000_000_000;
const NOTE: &str = "receptor effect fixture: synthetic";
const JUNCTION: &str = "sinoatrial junction";
const BED: &str = "peritubular bed";
const SITES: f64 = 1.0;
const ABSOLUTE: f64 = 1e-9;
const RELATIVE: f64 = 1e-10;
/// What the packet's scales allow a row at a value of one: no row states a natural size, so each is one.
const TOLERANCE: f64 = ABSOLUTE + RELATIVE;

struct Ligand {
    species: Species,
    effect: &'static str,
    site: &'static str,
}

const LIGANDS: [Ligand; 3] = [
    Ligand {
        species: Species::Norepinephrine,
        effect: "effect norepinephrine",
        site: JUNCTION,
    },
    Ligand {
        species: Species::Acetylcholine,
        effect: "effect acetylcholine",
        site: JUNCTION,
    },
    Ligand {
        species: Species::Vasopressin,
        effect: "effect vasopressin",
        site: BED,
    },
];
const NOREPINEPHRINE: usize = 0;
const ACETYLCHOLINE: usize = 1;
const VASOPRESSIN: usize = 2;

fn origin() -> Result<Position, AdmissionError> {
    Ok(Position::new(
        Measure::new(0.0)?,
        Measure::new(0.0)?,
        Measure::new(0.0)?,
    ))
}

fn compiled() -> Result<CompiledBody, AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?).id();
    let junction = map.site::<Junction>(JUNCTION, origin()?).id();
    let bed = map.site::<CapillaryBed>(BED, origin()?).id();
    let vessel = map.site::<VesselSegment>("vessel", origin()?).id();
    for site in [junction, bed, vessel] {
        map.contain(root, site);
    }
    map.connect(Network::Vascular, vessel, bed);
    map.connect(Network::Vascular, bed, vessel);
    let mut schema = Schema::new(map.finish()?)?;
    for space in [Space::Cells, Space::Interstitium, Space::Lumen] {
        schema.leave_out(space, "the receptor card alone");
    }
    schema.partial_volume(Measure::new(1.0)?)?;
    for space in [Space::Cleft, Space::Bound] {
        schema.pool::<Norepinephrine>(junction, space)?;
        schema.pool::<Acetylcholine>(junction, space)?;
    }
    for space in [Space::Plasma, Space::Bound] {
        schema.pool::<Vasopressin>(bed, space)?;
    }
    assemble(schema, |mut body| {
        let water = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE)
            .pool::<Water, CapillaryBed>(Space::Plasma);
        let (laws, _) = body.hold(water)?.parts();
        body.add(laws.finish());
        let receptor = ng_receptor::declare(body.receptor()?)?;
        body.add(receptor);
        body.compile()
    })
}

#[derive(Clone, Copy)]
struct Case {
    cycle: bool,
    bound: [f64; 3],
    efficacy: [f64; 3],
    off: [f64; 3],
}

const WITHIN: Case = Case {
    cycle: false,
    bound: [SITES / 2.0; 3],
    efficacy: [1.0; 3],
    off: [1.0; 3],
};

fn receptor<Q: Dimension, M: Dimension>(
    packet: &mut ParameterPacket<SyntheticFixture>,
    [sites, on, off, efficacy]: [&'static str; 4],
    binding: Binding,
    unit: Case,
    ligand: usize,
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new;
    packet.synthetic(key(sites), binding, Measure::<Q>::new(SITES)?, NOTE)?;
    packet.synthetic(key(on), binding, Measure::<Affinity<M>>::new(1.0)?, NOTE)?;
    let leaving = Measure::<Rate<Dimensionless>>::new(unit.off[ligand])?;
    packet.synthetic(key(off), binding, leaving, NOTE)?;
    let eps = Measure::<Dimensionless>::new(unit.efficacy[ligand])?;
    packet.synthetic(key(efficacy), binding, eps, NOTE)
}

fn packet(body: &CompiledBody, unit: Case) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = if unit.cycle {
        ParameterPacket::periodic(Cycle::new(
            NonZeroU64::new(SECOND).expect("not zero"),
            NonZeroU32::new(2).expect("not zero"),
        )?)
    } else {
        ParameterPacket::new()
    };
    packet.within(ErrorScales::uniform(
        Measure::new(ABSOLUTE)?,
        Measure::new(RELATIVE)?,
    )?);
    let junctions = Binding::Class(Class::Junction);
    let beds = Binding::Network(Network::Vascular);
    receptor::<Norepinephrine, Norepinephrine>(
        &mut packet,
        ["rc.ne-sites", "rc.ne-on", "rc.ne-off", "rc.ne-efficacy"],
        junctions,
        unit,
        NOREPINEPHRINE,
    )?;
    receptor::<Acetylcholine, Acetylcholine>(
        &mut packet,
        ["rc.ach-sites", "rc.ach-on", "rc.ach-off", "rc.ach-efficacy"],
        junctions,
        unit,
        ACETYLCHOLINE,
    )?;
    receptor::<Vasopressin, Concentration<Vasopressin>>(
        &mut packet,
        ["rc.avp-sites", "rc.avp-on", "rc.avp-off", "rc.avp-efficacy"],
        beds,
        unit,
        VASOPRESSIN,
    )?;
    let guess = |row: RowKind| match row {
        RowKind::Amount {
            species,
            space: Space::Bound,
            ..
        } => {
            let ligand = LIGANDS.iter().position(|ligand| ligand.species == species);
            unit.bound[ligand.expect("a ligand")]
        }
        RowKind::Amount { .. } => 1.0,
        RowKind::Memory(_) | RowKind::Algebraic(_) => 0.5,
    };
    packet.start_rest(body, guess, NOTE)?;
    Ok(packet)
}

fn row(body: &CompiledBody, wanted: impl Fn(RowKind) -> bool) -> usize {
    (body.rows().iter())
        .position(|row| wanted(row.kind()))
        .expect("a row")
}

fn bound(body: &CompiledBody, ligand: usize) -> usize {
    let held = LIGANDS[ligand].species;
    row(
        body,
        |kind| matches!(kind, RowKind::Amount { species, space: Space::Bound, .. } if species == held),
    )
}

fn effect(body: &CompiledBody, ligand: usize) -> usize {
    row(body, |kind| {
        matches!(kind, RowKind::Algebraic(slot)
            if slot.law.owner == Receptor::CARD && slot.law.local == LIGANDS[ligand].effect)
    })
}

fn admit(
    body: &CompiledBody,
    packet: ParameterPacket<SyntheticFixture>,
    set: impl FnOnce(&mut [f64]),
) -> Result<(Vec<f64>, Option<InitializationFailure>), InitializationFailure> {
    let lens = body.lens(Vec::new(), NonZeroU64::new(SECOND).expect("not zero"))?;
    let port = BoundaryPort::new(Vec::new())?;
    let (system, mut workspace) = solve_fixture(body, packet, port, &lens, SimTime::from_ns(0))?;
    let stages = workspace.fitted_slots().start;
    set(&mut workspace.unknowns_mut()[..stages]);
    let values = workspace.unknowns_mut()[..stages].to_vec();
    let history = MethodHistory::new(
        Digest::of_canonical(b"synthetic"),
        SimTime::from_ns(0),
        Vec::new(),
    );
    Ok((values, system.admit(workspace, history).err()))
}

fn refused_at(body: &CompiledBody, row: usize) -> Option<InitializationFailure> {
    Some(InitializationFailure::Inconsistent {
        row: AdmissionRow::Body(body.rows()[row].id()),
    })
}

#[test]
fn each_ligand_within_its_sites_is_admitted_at_its_laws_effect() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let (values, refused) = admit(&body, packet(&body, WITHIN)?, |_| {})?;
    assert_eq!(refused, None);
    for (at, ligand) in LIGANDS.iter().enumerate() {
        let value = values[effect(&body, at)];
        assert!(
            (value - 0.5).abs() <= ABSOLUTE,
            "half the sites bound at the {}: {} {value}",
            ligand.site,
            ligand.effect
        );
    }
    Ok(())
}

/// Twice the sites bound is a start every other row holds: the amount is not below zero, and the law's value is two.
fn refuses_twice_its_sites(ligand: usize) -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let mut unit = WITHIN;
    unit.bound[ligand] = 2.0 * SITES;
    let (values, refused) = admit(&body, packet(&body, unit)?, |_| {})?;
    let at = effect(&body, ligand);
    assert_eq!(
        refused,
        refused_at(&body, at),
        "{} bound at the {} with {SITES} receptor site: {} {}",
        values[bound(&body, ligand)],
        LIGANDS[ligand].site,
        LIGANDS[ligand].effect,
        values[at]
    );
    Ok(())
}

#[test]
fn the_sinoatrial_junction_refuses_norepinephrine_bound_above_its_sites() -> Result<(), InitializationFailure>
{
    refuses_twice_its_sites(NOREPINEPHRINE)
}

#[test]
fn the_sinoatrial_junction_refuses_acetylcholine_bound_above_its_sites() -> Result<(), InitializationFailure>
{
    refuses_twice_its_sites(ACETYLCHOLINE)
}

#[test]
fn the_peritubular_bed_refuses_vasopressin_bound_above_its_sites() -> Result<(), InitializationFailure> {
    refuses_twice_its_sites(VASOPRESSIN)
}

/// Acetylcholine's sites stay all but full through a cycle whose unbinding is slow. One stage's bound amount is then
/// moved past the sites by a quarter of its own tolerance and its effect to the law's value there, which a low
/// efficacy carries well past the effect's tolerance. Every other row still holds, so only the effect's interval
/// refuses, and it does at each stage in turn.
#[test]
fn a_cycle_refuses_an_effect_past_one_at_any_one_stage() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let size = body.rows().len();
    let (held, at) = (bound(&body, ACETYLCHOLINE), effect(&body, ACETYLCHOLINE));
    let mut unit = WITHIN;
    unit.cycle = true;
    unit.bound[ACETYLCHOLINE] = SITES;
    unit.off[ACETYLCHOLINE] = 1e-11;
    unit.efficacy[ACETYLCHOLINE] = 1.0 / 64.0;
    let (values, refused) = admit(&body, packet(&body, unit)?, |_| {})?;
    assert_eq!(refused, None);
    let stages = values.len() / size;
    assert!(stages > 1, "the cycle holds {stages} stage");
    let amount = SITES * (1.0 + TOLERANCE / 4.0);
    let weighted = unit.efficacy[ACETYLCHOLINE] * amount;
    let past = weighted / (SITES - amount + weighted);
    for stage in 0..stages {
        let (_, refused) = admit(&body, packet(&body, unit)?, |values| {
            values[stage * size + held] = amount;
            values[stage * size + at] = past;
        })?;
        assert_eq!(
            refused,
            refused_at(&body, at),
            "stage {stage} of {stages}: {amount} bound with {SITES} receptor site, effect {past}"
        );
    }
    Ok(())
}

/// The receptor's own law is never below zero: no bound amount is below zero and the law's divisor is refused at
/// zero. So its row's own defect refuses a value set below zero as the effect's lower line does, at one tolerance,
/// and this start cannot tell the two apart.
#[test]
fn the_receptors_law_holds_an_effect_set_below_zero_to_one_tolerance() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let at = effect(&body, ACETYLCHOLINE);
    let mut unit = WITHIN;
    unit.bound[ACETYLCHOLINE] = 0.0;
    let (_, inside) = admit(&body, packet(&body, unit)?, |values| {
        values[at] = -0.99 * ABSOLUTE
    })?;
    assert_eq!(inside, None);
    let (_, outside) = admit(&body, packet(&body, unit)?, |values| {
        values[at] = -1.01 * ABSOLUTE
    })?;
    assert_eq!(outside, refused_at(&body, at));
    Ok(())
}

#[test]
fn a_bound_amount_past_the_laws_pole_is_refused_as_undefined() -> Result<(), InitializationFailure> {
    let body = compiled()?;
    let mut unit = WITHIN;
    unit.bound[ACETYLCHOLINE] = 2.0 * SITES;
    unit.efficacy[ACETYLCHOLINE] = 0.25;
    let (_, refused) = admit(&body, packet(&body, unit)?, |_| {})?;
    let law = LawName {
        owner: Receptor::CARD,
        local: "effect acetylcholine",
    };
    assert_eq!(refused, Some(InitializationFailure::Undefined { law }));
    Ok(())
}

const RECEPTOR_KEY: &str = "rc.held";
const CHEMISTRY_KEY: &str = "bc.held";

fn one_junction() -> Result<(Schema, SiteId), AdmissionError> {
    let mut map = AnatomyBuilder::new();
    let root = map.site::<TissueSite>("body", origin()?).id();
    let junction = map.site::<Junction>(JUNCTION, origin()?).id();
    map.contain(root, junction);
    Ok((Schema::new(map.finish()?)?, junction))
}

fn slow() -> Result<RateClass, AdmissionError> {
    RateClass::new(RateBand::Wave, 3_600 * SECOND)
}

/// The law is a parameter that holds any finite value, so the row's own defect is zero wherever the parameter is set.
fn set_from_parameter<'b, O: Owner, U: Dimension>(
    laws: &mut FragmentBuilder<'b, O>,
    output: &Output<'b, O, PerSite<Junction, U>>,
    key: &'static str,
) -> Result<(), AdmissionError> {
    let class = slow()?;
    let held = laws.site_parameter::<Junction, U>(ParameterKey::new(key), Admissible::finite());
    let value = laws.site_kernel(|mut k| {
        let value = k.site_parameter(&held);
        k.finish(value, laws.every_mode(), class)
    });
    laws.define_at(output, value);
    Ok(())
}

fn receptor_field<U: Dimension>(local: &'static str) -> Result<CompiledBody, AdmissionError> {
    let (schema, _) = one_junction()?;
    assemble(schema, |mut body| {
        let (mut receptor, _) = body.receptor()?.parts();
        let (output, _) = receptor.site_field::<Junction, U>(local, Admissible::finite());
        set_from_parameter(&mut receptor, &output, RECEPTOR_KEY)?;
        body.add(receptor.finish());
        body.compile()
    })
}

fn blood_chemistry_field(local: &'static str) -> Result<CompiledBody, AdmissionError> {
    let (schema, _) = one_junction()?;
    assemble(schema, |mut body| {
        let held = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), NOTE);
        let (mut chemistry, _) = body.hold(held)?.parts();
        let (output, _) = chemistry.site_field::<Junction, Dimensionless>(local, Admissible::finite());
        set_from_parameter(&mut chemistry, &output, CHEMISTRY_KEY)?;
        body.add(chemistry.finish());
        body.compile()
    })
}

/// Acetylcholine's effect at the junction, declared through the contract's own port, which takes any law for it.
fn declared_effect() -> Result<CompiledBody, AdmissionError> {
    let (mut schema, junction) = one_junction()?;
    for space in [Space::Plasma, Space::Cells, Space::Interstitium, Space::Lumen] {
        schema.leave_out(space, "the receptor card alone");
    }
    for space in [Space::Cleft, Space::Bound] {
        schema.pool::<Acetylcholine>(junction, space)?;
    }
    assemble(schema, |mut body| {
        let class = slow()?;
        let (mut receptor, ports) = body.receptor()?.parts();
        let route = ports.binding::<Junction, Acetylcholine>(&mut receptor);
        let still = receptor.site_kernel(|mut k| {
            let zero = k.zero::<Rate<Acetylcholine>>();
            k.finish(zero, receptor.every_mode(), class)
        });
        receptor.transfer_at(&route, still);
        let output = ports.effect::<Junction, Acetylcholine>(&mut receptor);
        set_from_parameter(&mut receptor, &output, RECEPTOR_KEY)?;
        body.add(receptor.finish());
        body.compile()
    })
}

fn held_packet<U: Dimension>(
    body: &CompiledBody,
    key: &'static str,
    held: f64,
) -> Result<ParameterPacket<SyntheticFixture>, AdmissionError> {
    let mut packet = ParameterPacket::new();
    packet.within(ErrorScales::uniform(
        Measure::new(ABSOLUTE)?,
        Measure::new(RELATIVE)?,
    )?);
    let held = Measure::<U>::new(held)?;
    packet.synthetic(
        ParameterKey::new(key),
        Binding::Class(Class::Junction),
        held,
        NOTE,
    )?;
    packet.start_rest(body, |_| 1.0, NOTE)?;
    Ok(packet)
}

fn admits_five_at_its_one_row<U: Dimension>(
    body: &CompiledBody,
    key: &'static str,
) -> Result<(), InitializationFailure> {
    let admitted = admit(body, held_packet::<U>(body, key, 5.0)?, |_| {})?;
    assert_eq!(admitted, (vec![5.0], None));
    Ok(())
}

#[test]
fn a_pressure_field_under_an_effects_name_is_admitted_past_one() -> Result<(), InitializationFailure> {
    let body = receptor_field::<Pressure>("effect norepinephrine")?;
    admits_five_at_its_one_row::<Pressure>(&body, RECEPTOR_KEY)
}

#[test]
fn a_receptor_field_under_another_name_is_admitted_past_one() -> Result<(), InitializationFailure> {
    let body = receptor_field::<Dimensionless>("held share")?;
    admits_five_at_its_one_row::<Dimensionless>(&body, RECEPTOR_KEY)
}

#[test]
fn another_cards_field_under_an_effects_name_is_admitted_past_one() -> Result<(), InitializationFailure> {
    let body = blood_chemistry_field("effect norepinephrine")?;
    admits_five_at_its_one_row::<Dimensionless>(&body, CHEMISTRY_KEY)
}

/// The declared effect's law holds any value, so only the effect's lower line refuses one below zero.
#[test]
fn a_declared_effect_below_zero_is_refused_past_its_tolerance() -> Result<(), InitializationFailure> {
    let body = declared_effect()?;
    let at = effect(&body, ACETYLCHOLINE);
    let stated = |share: f64| {
        let packet = held_packet::<Dimensionless>(&body, RECEPTOR_KEY, share)?;
        admit(&body, packet, |_| {})
    };
    let (values, refused) = stated(-0.99 * ABSOLUTE)?;
    assert!(
        values[at] < 0.0 && refused.is_none(),
        "effect {}: {refused:?}",
        values[at]
    );
    let (values, refused) = stated(-1.01 * ABSOLUTE)?;
    assert_eq!(refused, refused_at(&body, at), "effect {}", values[at]);
    Ok(())
}

/// The tolerance's absolute term is read at the row's own natural size, so a row ten units in size is allowed ten
/// times the absolute scale past one. The start it admits is past what a row of one is allowed.
#[test]
fn an_effect_row_of_another_size_is_held_past_one_at_its_own_tolerance() -> Result<(), InitializationFailure>
{
    const SIZE: f64 = 10.0;
    let body = declared_effect()?;
    let at = effect(&body, ACETYLCHOLINE);
    let allowed = SIZE * ABSOLUTE + RELATIVE;
    let stated = |past: f64| {
        let mut packet = held_packet::<Dimensionless>(&body, RECEPTOR_KEY, 1.0 + past)?;
        packet.row_scale(body.rows()[at].kind(), Measure::<Dimensionless>::new(SIZE)?)?;
        admit(&body, packet, |_| {})
    };
    let (values, refused) = stated(0.99 * allowed)?;
    assert!(
        values[at] > 1.0 + TOLERANCE && refused.is_none(),
        "effect {}: {refused:?}",
        values[at]
    );
    let (values, refused) = stated(1.01 * allowed)?;
    assert_eq!(refused, refused_at(&body, at), "effect {}", values[at]);
    Ok(())
}
