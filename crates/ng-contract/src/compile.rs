use crate::body::{
    Binding, Block, Bound, Code, Column, ColumnId, CompiledBody, Context, ForcingLayout, GuardLayout,
    HazardLayout, Instance, Layout, ModeLayout, ParameterId, ParameterSlot, Program, ProgramId, Receipt, Row,
    RowId, RowKind, Setter, Slot, Sparsity, StreamLayout, Target, UnknownId,
};
use crate::catalog::{self, Projection, SpeciationReader};
use crate::chance::key_word;
use crate::conservation::{Balanced, admission_totals, conserved_basis, weight};
use crate::elimination::{Elimination, ZeroMask};
use crate::graph::Digraph;
use crate::identity::{Canonical, Seal};
use crate::law::{
    End, ExplicitLaw, Family, FragmentData, GuardDeclaration, Input, KernelData, MissingPool,
    ModeDeclaration, Obligation, Op, Over, ParameterContext, ParameterDeclaration, ReactionDeclaration,
    Selector, SetDeclaration, SlotDeclaration, SlotKind, Source, StoreHeat, StoreTemperature, Unwritable,
    Validity, Where,
};
use crate::scheme::greatest_common_divisor;
use crate::scope::{
    BINARY64_EXACT, CORE_TEMPERATURE, ENCLOSURE_PRESSURE, HeldCard, HeldSpecies, PAID_PUMP_WORK, PoolRef,
    RouteBoundary, TISSUE_TEMPERATURE,
};
use crate::{
    AdmissibleSet, AdmissionError, Anatomy, Book, Boundary, BoundaryDirection, Class, CompileDefect,
    Compliance, HeatRoute, Lasting, LawName, Makeup, ModeValue, Network, Owner, ParameterKey, Passage,
    Predicate, RateClass, Schema, SiteId, Sites, Space, Species, Wall, Work,
};
use core::num::NonZeroU32;

pub(crate) fn compile(
    schema: Schema,
    issued: Vec<&'static str>,
    mut held: Vec<HeldCard>,
    mut fragments: Vec<FragmentData>,
    readers: &[SpeciationReader],
) -> Result<CompiledBody, AdmissionError> {
    fragments.sort_by_key(|fragment| fragment.owner);
    lift_flows(&mut fragments, &schema);
    held.sort_by_key(|card| card.card);
    check_fragments(&issued, &fragments, &schema, &held)?;
    check_boundaries(&schema)?;
    check_places(&schema)?;
    check_payers(&schema, &fragments)?;
    check_reactions(&fragments, &schema)?;
    let declarations = declarations(&fragments)?;
    let unissued = FragmentData::empty(Boundary::CARD);
    let owed = obligations(&fragments, &schema, &held, &unissued)?;
    check_guards(&fragments)?;
    let unread = check_chance(&fragments, &schema.anatomy)?;
    check_volume(&schema, &owed, &fragments)?;

    let reaches = Reaches::of(&schema, &fragments)?;
    check_crossings(&fragments, &reaches)?;
    let rows = Rows::lay_out(&schema, &fragments, &reaches, &held);
    let chance = ChanceNames::of(&fragments);
    let fields = explicit_laws(&owed)?;
    let places = Places {
        rows: &rows,
        reaches: &reaches,
        chance: &chance,
        anatomy: &schema.anatomy,
        schema: &schema,
        fragments: &fragments,
        held: &held,
        readers,
        fields: &fields,
    };
    for field in &fields {
        check_rights(field.name, field.kernel, &places)?;
    }
    let placement = place(&owed, &places, &unread)?;
    check_holds(&rows, &schema, &held)?;
    check_orphans(&rows, &placement.columns, &schema, &held)?;
    let modes = modes(&fragments, &places);
    let setters = Setters::place(&places)?;
    let guards = guards(&fragments, &places, &modes, &setters)?;
    let hazards = hazards(&fragments, &rows, &chance, &modes, &setters)?;
    check_samples(&placement, &guards, &modes, &rows, &schema.anatomy, &setters)?;
    let forced = forcing_parameters(&fragments);
    let (parameters, instances, guards, setters) =
        bind(placement.instances, guards, setters, &forced, &declarations);
    let rhythms = rhythms(&fragments, &rows.rows, &guards)?;
    let closed = closed_rows(&fragments, &rows);
    let (reads, rates) = reads(
        &rows.rows,
        &placement.columns,
        &placement.programs,
        &instances,
        &setters,
        &closed,
    )?;
    let instances = marked(instances, &placement.programs, &modes, &hazards)?;
    let (streams, forcings) = chance.laid_out(&fragments, &parameters);
    match_each_mode(&rows.rows, &placement.programs, &instances, &modes, &closed)?;
    let stores = closing_stores(&rows.rows, &reads, &closed).map_err(|row| {
        let RowKind::Algebraic(slot) = rows.rows[row].kind else {
            unreachable!("a closed row is algebraic")
        };
        CompileDefect::StructuralSingularity { law: slot.law }
    })?;
    let solved_by = solved_by(&rows.rows, &reads, &closed)?;
    let blocks = blocks(&solved_by, &reads, &rates);
    let species: Vec<Species> = rows.amounts.iter().map(|pool| pool.species).collect();
    let read_by = |column: usize| {
        let target = Target::Column(ColumnId::at(column));
        (instances.iter())
            .filter(|instance| instance.target == target)
            .any(|instance| instance.inputs.iter().any(|input| input.unknown().is_some()))
    };
    let column_reads: Vec<bool> = (0..placement.columns.len()).map(read_by).collect();
    let mut pools = Vec::new();
    for (row, pool) in rows.amounts.iter().enumerate() {
        if let Some(card) = holder(&schema, &held, *pool)? {
            pools.push((RowId::at(row), card));
        }
    }
    let basis = conserved_basis(
        &species,
        &placement.columns,
        &column_reads,
        &schema.energy,
        held,
        pools,
    )?;
    let totals = admission_totals(&basis, &placement.columns, &column_reads, species.len())
        .ok_or(CompileDefect::ConservationOverflow { law: None })?;
    let judged = judged_rows(reads.len(), &stores);
    let pivots = pivots(solved_by.clone(), &stores);
    let sparsity = sparsity(reads);
    let layout = Layout {
        schema,
        latched: rows.latched,
        setters,
        rows: rows.rows,
        columns: placement.columns,
        programs: placement.programs,
        instances,
        parameters,
        sparsity,
        judged,
        blocks,
        modes,
        guards,
        streams,
        forcings,
        hazards,
        rhythms,
        basis,
    };
    let masks = transport_masks(&layout, &pivots);
    let elimination = Elimination::plan_with_masks(
        &layout.sparsity.offsets,
        &layout.sparsity.unknowns,
        &pivots,
        &masks,
    );
    Ok(CompiledBody::seal(layout, elimination, totals))
}

fn transport_masks(layout: &Layout, solved_by: &[RowId]) -> Vec<ZeroMask> {
    const MAX_VALVES: usize = 4;
    let size = layout.rows.len();
    let offsets = &layout.sparsity.offsets;
    let unknowns = &layout.sparsity.unknowns;
    let nnz = unknowns.len();
    if nnz == 0 {
        return Vec::new();
    }
    let entry_of = |row: usize, unknown: usize| -> Option<usize> {
        let range = offsets[row]..offsets[row + 1];
        unknowns[range.clone()]
            .binary_search_by_key(&unknown, |u| u.index())
            .ok()
            .map(|at| range.start + at)
    };
    let mut writers = vec![0_u32; nnz];
    for inst in &layout.instances {
        match inst.target {
            Target::Column(col) => {
                for &(row, _) in &layout.columns[col.index()].terms {
                    for input in &inst.inputs {
                        if let Some(unknown) = input.unknown()
                            && let Some(entry) = entry_of(row.index(), unknown.index())
                        {
                            writers[entry] += 1;
                        }
                    }
                }
            }
            Target::Row(row) => {
                for input in &inst.inputs {
                    if let Some(unknown) = input.unknown()
                        && let Some(entry) = entry_of(row.index(), unknown.index())
                    {
                        writers[entry] += 1;
                    }
                }
            }
        }
    }
    for (row, info) in layout.rows.iter().enumerate() {
        if !matches!(info.kind, RowKind::Algebraic(_))
            && let Some(entry) = entry_of(row, info.unknown.index())
        {
            writers[entry] += 1;
        }
    }
    for (unknown, &row) in solved_by.iter().enumerate() {
        if let Some(entry) = entry_of(row.index(), unknown) {
            writers[entry] += 1;
        }
    }
    struct UpwindEdge {
        flow: usize,
        col: usize,
        upwind: [usize; 2],
        downwind: [usize; 2],
    }
    let mut upwinds = Vec::new();
    for inst in &layout.instances {
        if !matches!(inst.context, Context::Edge { .. }) || inst.mode.is_some() || inst.rectified {
            continue;
        }
        let Target::Column(col) = inst.target else {
            continue;
        };
        let ops = &layout.programs[inst.program.index()].code.ops;
        if ops.len() != 6 || !matches!(ops[5], Op::Upwind([0, 1, 2, 3, 4])) || inst.inputs.len() != 5 {
            continue;
        }
        let [
            Bound::Unknown(flow),
            Bound::Unknown(from_amt),
            Bound::Unknown(from_water),
            Bound::Unknown(to_amt),
            Bound::Unknown(to_water),
        ] = inst.inputs[..]
        else {
            continue;
        };
        upwinds.push(UpwindEdge {
            flow: flow.index(),
            col: col.index(),
            upwind: [from_amt.index(), from_water.index()],
            downwind: [to_amt.index(), to_water.index()],
        });
    }
    if upwinds.is_empty() {
        return Vec::new();
    }
    let mut downwind_count = vec![0_u32; nnz];
    for edge in &upwinds {
        for &(row, _) in &layout.columns[edge.col].terms {
            for unknown in edge.downwind {
                if let Some(entry) = entry_of(row.index(), unknown) {
                    downwind_count[entry] += 1;
                }
            }
        }
    }
    let edge_downwind: Vec<u32> = (0..nnz)
        .filter(|&e| downwind_count[e] > 0 && downwind_count[e] == writers[e])
        .map(|e| e as u32)
        .collect();
    if edge_downwind.is_empty() {
        return Vec::new();
    }
    let mut edge_flows: Vec<usize> = upwinds.iter().map(|edge| edge.flow).collect();
    edge_flows.sort_unstable();
    edge_flows.dedup();
    struct ShutValve {
        probe: u32,
        counts: Vec<(u32, u32)>,
    }
    let mut shut_candidates: Vec<(usize, usize, usize, usize)> = Vec::new();
    for inst in &layout.instances {
        let Some((var, shut_val)) = inst.mode else {
            continue;
        };
        let Target::Row(q_row) = inst.target else {
            continue;
        };
        let flow = layout.rows[q_row.index()].unknown.index();
        if edge_flows.binary_search(&flow).is_err() {
            continue;
        }
        if inst.inputs.iter().any(|input| input.unknown().is_some()) {
            continue;
        }
        let ops = &layout.programs[inst.program.index()].code.ops;
        if ops
            .iter()
            .all(|op| matches!(op, Op::Zero(_) | Op::AsDimension(_)))
        {
            shut_candidates.push((q_row.index(), flow, var, shut_val));
        }
    }
    shut_candidates.sort_unstable();
    shut_candidates.dedup_by_key(|item| item.0);
    let mut valves = Vec::new();
    for (q_row, flow, var, shut_val) in shut_candidates {
        let mut raw = Vec::new();
        for inst in &layout.instances {
            if inst.target == Target::Row(RowId::at(q_row)) && inst.mode != Some((var, shut_val)) {
                for input in &inst.inputs {
                    if let Some(unknown) = input.unknown()
                        && let Some(entry) = entry_of(q_row, unknown.index())
                    {
                        raw.push(entry as u32);
                    }
                }
            }
        }
        for edge in &upwinds {
            if edge.flow != flow {
                continue;
            }
            for &(row, _) in &layout.columns[edge.col].terms {
                for unknown in edge.upwind {
                    if let Some(entry) = entry_of(row.index(), unknown) {
                        raw.push(entry as u32);
                    }
                }
            }
        }
        raw.sort_unstable();
        let mut counts: Vec<(u32, u32)> = Vec::new();
        for entry in raw {
            if let Some(last) = counts.last_mut()
                && last.0 == entry
            {
                last.1 += 1;
            } else {
                counts.push((entry, 1));
            }
        }
        let q_range = offsets[q_row] as u32..offsets[q_row + 1] as u32;
        let newly_zero = |&(entry, count): &(u32, u32)| {
            let e = entry as usize;
            downwind_count[e] < writers[e] && downwind_count[e] + count == writers[e]
        };
        let probe = counts
            .iter()
            .find(|item| q_range.contains(&item.0) && newly_zero(item))
            .or_else(|| counts.iter().find(|item| newly_zero(item)))
            .map(|&(entry, _)| entry);
        if let Some(probe) = probe {
            valves.push(ShutValve { probe, counts });
        }
    }
    let mut node_of_row = vec![0_u32; size];
    for (unknown, row) in solved_by.iter().enumerate() {
        node_of_row[row.index()] = unknown as u32;
    }
    let scc_score = |zeros: &[u32]| -> (usize, usize) {
        let mut is_zero = vec![false; nnz];
        for &entry in zeros {
            is_zero[entry as usize] = true;
        }
        let mut edges = Vec::with_capacity(nnz);
        for row in 0..size {
            let node = node_of_row[row] as usize;
            for entry in offsets[row]..offsets[row + 1] {
                if !is_zero[entry] {
                    let other = unknowns[entry].index();
                    if other != node {
                        edges.push((node, other));
                    }
                }
            }
        }
        let comp = Digraph::new(size, &edges).strongly_connected_components();
        let num_comp = comp.iter().copied().max().map_or(0, |last| last + 1);
        let mut sizes = vec![0_usize; num_comp];
        for c in comp {
            sizes[c] += 1;
        }
        let multi: usize = sizes.iter().copied().filter(|&s| s > 1).sum();
        let largest = sizes.into_iter().max().unwrap_or(0);
        (multi, largest)
    };
    let build_mask = |subset: &[usize]| -> ZeroMask {
        let mut added = downwind_count.clone();
        let mut probes = Vec::with_capacity(subset.len());
        for &idx in subset {
            probes.push(valves[idx].probe);
            for &(entry, count) in &valves[idx].counts {
                added[entry as usize] += count;
            }
        }
        let zeros: Vec<u32> = (0..nnz)
            .filter(|&e| added[e] > 0 && added[e] == writers[e])
            .map(|e| e as u32)
            .collect();
        ZeroMask { probes, zeros }
    };
    let base_score = scc_score(&edge_downwind);
    let mut ranked: Vec<((usize, usize), usize)> = valves
        .iter()
        .enumerate()
        .filter_map(|(idx, _)| {
            let mask = build_mask(&[idx]);
            let score = scc_score(&mask.zeros);
            (score < base_score).then_some((score, idx))
        })
        .collect();
    ranked.sort_unstable();
    ranked.truncate(MAX_VALVES);
    let selected: Vec<usize> = ranked.into_iter().map(|(_, idx)| idx).collect();
    let mut masks = Vec::new();
    if selected.len() >= 3 {
        masks.push(build_mask(&selected));
    }
    if selected.len() >= 2 {
        for i in 0..selected.len() {
            for j in i + 1..selected.len() {
                masks.push(build_mask(&[selected[i], selected[j]]));
            }
        }
    }
    for &idx in &selected {
        masks.push(build_mask(&[idx]));
    }
    masks.push(ZeroMask {
        probes: Vec::new(),
        zeros: edge_downwind,
    });
    masks
}

fn check_fragments(
    issued: &[&'static str],
    fragments: &[FragmentData],
    schema: &Schema,
    held: &[HeldCard],
) -> Result<(), CompileDefect> {
    let added = |owner: &&'static str| fragments.iter().any(|fragment| fragment.owner == *owner);
    if let Some(&owner) = issued.iter().filter(|owner| !added(owner)).min() {
        return Err(CompileDefect::MissingFragment { owner });
    }
    fragments
        .iter()
        .try_for_each(|fragment| check_names(fragment, schema, held))
}

fn route_owner(schema: &Schema, held: &[HeldCard], route: &'static str) -> &'static str {
    let process = (schema.boundaries.iter())
        .find(|boundary| boundary.name == route)
        .and_then(|boundary| boundary.owner);
    (held.iter())
        .find(|card| card.supplies.contains(&route))
        .map(|card| card.card)
        .or(process)
        .unwrap_or(Boundary::CARD)
}

/// Whether a route's columns come from one flow row: a valve's always, and any fluid route's in a body that carries
/// more than water, where several columns share the rate. A route of water alone is its one column.
fn flows(family: Family, schema: &Schema) -> bool {
    let beside_water = |pool: &PoolRef| {
        let fluid = matches!(pool.space, Space::Plasma | Space::Lumen | Space::Interstitium);
        fluid && pool.species != Species::Water
    };
    let carries = !schema.carried.is_empty() || schema.placed.iter().any(beside_water);
    family == Family::Valves || (family.fluid() && carries)
}

fn lifted(family: Family, schema: &Schema) -> bool {
    flows(family, schema) || family == Family::Heat(HeatRoute::PaidPumps)
}

fn lift_flows(fragments: &mut [FragmentData], schema: &Schema) {
    for fragment in fragments {
        for law in &mut fragment.laws {
            if let Obligation::Family(family) = law.serves
                && lifted(family, schema)
            {
                law.serves = Obligation::Defined(family.name());
                law.kernel = law.kernel.clone().defining(family.name());
            }
        }
        for family in fragment.families.clone() {
            if flows(family, schema) && family != Family::Valves {
                fragment.owe_flow(family);
            } else if family == Family::Heat(HeatRoute::PaidPumps) {
                fragment
                    .owe_defined_route(family, crate::quantity::dimension::<crate::Rate<crate::Energy>>());
            }
        }
    }
}

fn check_names(fragment: &FragmentData, schema: &Schema, held: &[HeldCard]) -> Result<(), CompileDefect> {
    let named = |local| LawName {
        owner: fragment.owner,
        local,
    };
    let mut names: Vec<&'static str> = (fragment.slots.iter().map(|slot| slot.name))
        .chain(fragment.modes.iter().map(|mode| mode.name))
        .chain(fragment.streams.iter().copied())
        .chain(fragment.forcings.iter().map(|forcing| forcing.name))
        .chain(
            (fragment.families.iter())
                .filter(|family| !lifted(**family, schema))
                .map(|family| family.name()),
        )
        .chain(
            (schema.boundaries.iter())
                .filter(|boundary| route_owner(schema, held, boundary.name) == fragment.owner)
                .map(|boundary| boundary.name),
        )
        .chain(fragment.reactions.iter().map(|reaction| reaction.name))
        .chain(fragment.terms.iter().copied())
        .collect();
    names.sort_unstable();
    if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(CompileDefect::NamedTwice { law: named(pair[0]) });
    }
    let mut bad: Vec<&'static str> = (fragment.modes.iter())
        .filter(|mode| {
            let mut values = mode.values.clone();
            values.sort_unstable();
            values.is_empty() || values.windows(2).any(|pair| pair[0] == pair[1])
        })
        .map(|mode| mode.name)
        .collect();
    bad.sort_unstable();
    match bad.first() {
        Some(&name) => Err(CompileDefect::BadModeVariable {
            variable: named(name),
        }),
        None => Ok(()),
    }
}

fn check_boundaries(schema: &Schema) -> Result<(), CompileDefect> {
    let pools: Vec<PoolRef> = schema
        .pools()
        .map(|(site, space, species)| PoolRef { site, space, species })
        .collect();
    match schema
        .boundaries
        .iter()
        .find(|boundary| !pools.contains(&boundary.pool))
    {
        Some(boundary) => Err(CompileDefect::BoundaryEndpoint {
            law: LawName {
                owner: boundary.owner.unwrap_or(Boundary::CARD),
                local: boundary.name,
            },
        }),
        None => Ok(()),
    }
}

fn check_payers(schema: &Schema, fragments: &[FragmentData]) -> Result<(), CompileDefect> {
    let pools: Vec<(SiteId, Space, Species)> = schema.pools().collect();
    let held = |site, space| pools.contains(&(site, space, Species::Energy));
    if let Some(&(_, site)) = (schema.payers.iter()).find(|&&(_, bed)| !held(bed, Space::Thermal)) {
        return Err(CompileDefect::PayerHoldsNoHeat { site });
    }
    let root = (schema.anatomy.root()).filter(|root| root.class() == Class::TissueSite);
    let stored = root.is_some_and(|root| held(root, Space::Elastic));
    let requested = |work| {
        let family = match work {
            Work::Stroke => Family::StrokeWork,
            Work::Walls => Family::WallWork,
            Work::Pumps => Family::Heat(HeatRoute::PaidPumps),
        };
        (fragments.iter()).any(|fragment| fragment.families.contains(&family))
    };
    if let Some(&(work, _)) = (schema.payers.iter()).find(|&&(work, _)| !stored && requested(work)) {
        return Err(CompileDefect::PaidWorkHasNoStore { work });
    }
    let has_paid_pumps = requested(Work::Pumps);
    let has_receipt_pumps =
        (fragments.iter()).any(|fragment| fragment.families.contains(&Family::Heat(HeatRoute::Pumps)));
    if has_paid_pumps && has_receipt_pumps {
        return Err(CompileDefect::PumpWorkTwice);
    }
    if has_paid_pumps && !schema.pumps_paid {
        return Err(CompileDefect::UnpaidWork { work: Work::Pumps });
    }
    if schema.pumps_paid {
        let beds = schema.anatomy.in_set(Sites::Class(Class::CapillaryBed));
        if let Some(&site) = beds.iter().find(|&&bed| !held(bed, Space::Thermal)) {
            return Err(CompileDefect::PayerHoldsNoHeat { site });
        }
        let core_thermal = root.is_some_and(|root| held(root, Space::Thermal));
        if has_paid_pumps && !core_thermal {
            return Err(CompileDefect::PaidWorkHasNoStore { work: Work::Pumps });
        }
    }
    Ok(())
}

fn check_places(schema: &Schema) -> Result<(), CompileDefect> {
    match (schema.pools()).find(|&(_, space, species)| !species.may_hold(space)) {
        Some((site, space, species)) => Err(CompileDefect::OutOfPlace { site, space, species }),
        None => Ok(()),
    }
}

fn check_crossings(fragments: &[FragmentData], reaches: &Reaches) -> Result<(), CompileDefect> {
    let mut crossings = Vec::new();
    for fragment in fragments {
        for &family in &fragment.families {
            let Some((walls, species)) = family.transport() else {
                continue;
            };
            let law = LawName {
                owner: fragment.owner,
                local: family.name(),
            };
            for reach in reaches.of_family(family) {
                if let Context::Site(site) = reach.context {
                    crossings.extend(walls.iter().map(|&wall| (wall, species, site, law)));
                }
            }
        }
    }
    crossings.sort_unstable();
    let doubled = (crossings.windows(2))
        .filter(|pair| pair[0].0 == pair[1].0 && pair[0].1 == pair[1].1 && pair[0].2 == pair[1].2)
        .map(|pair| ([pair[0].3, pair[1].3], pair[0].2))
        .min();
    match doubled {
        Some((laws, site)) => Err(CompileDefect::CrossedTwice { laws, site }),
        None => Ok(()),
    }
}

fn left_over(reaction: &ReactionDeclaration, book: Balanced, contents: &[(Species, i64)]) -> Option<i64> {
    let exact = i128::from(BINARY64_EXACT);
    let mut sum = 0;
    for term in &reaction.terms {
        let held = i128::from(term.change) * i128::from(weight(book, term.species, contents));
        if held.abs() > exact {
            return None;
        }
        sum += held;
    }
    i64::try_from(sum)
        .ok()
        .filter(|sum| sum.unsigned_abs() <= BINARY64_EXACT.unsigned_abs())
}

fn check_reactions(fragments: &[FragmentData], schema: &Schema) -> Result<(), CompileDefect> {
    for fragment in fragments {
        let mut reactions: Vec<&ReactionDeclaration> = fragment.reactions.iter().collect();
        reactions.sort_by_key(|reaction| reaction.name);
        for reaction in reactions {
            let law = LawName {
                owner: fragment.owner,
                local: reaction.name,
            };
            let mut species: Vec<Species> = reaction.terms.iter().map(|term| term.species).collect();
            species.sort_unstable();
            if let Some(pair) = species.windows(2).find(|pair| pair[0] == pair[1]) {
                let species = pair[0];
                return Err(CompileDefect::SpeciesTwice { law, species });
            }
            let mut spaces: Vec<Space> = reaction.terms.iter().map(|term| term.space).collect();
            spaces.sort_unstable();
            spaces.dedup();
            if let [first, second, ..] = spaces[..] {
                return Err(CompileDefect::ReactionInTwoSpaces {
                    law,
                    spaces: [first, second],
                });
            }
            let fuel = |species: Species| matches!(species.makeup(), Makeup::Atoms { fuel: true, .. });
            let stated = |species: Species| schema.energy.iter().any(|content| content.0 == species);
            if let Some(&species) = species.iter().find(|&&species| fuel(species) && !stated(species)) {
                return Err(CompileDefect::UnstatedEnergy { law, species });
            }
            let mut left = Vec::new();
            for book in Balanced::all() {
                let over = left_over(reaction, book, &schema.energy)
                    .ok_or(CompileDefect::ConservationOverflow { law: Some(law) })?;
                left.push((book.book(), over));
            }
            let taken = |book: Book| book == Book::Energy && reaction.energy.is_some();
            if let Some(&(book, _)) = left.iter().find(|&&(book, over)| over != 0 && !taken(book)) {
                return Err(CompileDefect::UnbalancedReaction { law, book });
            }
        }
    }
    let pools: Vec<(SiteId, Space, Species)> = schema.pools().collect();
    let mut placed = Vec::new();
    for fragment in fragments {
        for reaction in &fragment.reactions {
            let law = LawName {
                owner: fragment.owner,
                local: reaction.name,
            };
            let count = |change: i64| u128::from(change.unsigned_abs());
            let divisor = (reaction.terms.iter()).fold(0, |divisor, term| {
                greatest_common_divisor(divisor, count(term.change))
            });
            let mut terms: Vec<(Species, bool, u128)> = (reaction.terms.iter())
                .map(|term| (term.species, term.change > 0, count(term.change) / divisor))
                .collect();
            terms.sort_unstable();
            if terms.first().is_some_and(|&(_, made, _)| made) {
                for (_, made, _) in &mut terms {
                    *made = !*made;
                }
            }
            let stands = |site: &SiteId| {
                (reaction.terms.iter())
                    .all(|term| pools.binary_search(&(*site, term.space, term.species)).is_ok())
            };
            for site in schema.anatomy.in_set(reaction.set).into_iter().filter(stands) {
                placed.push(((site, terms.clone()), law));
            }
        }
    }
    placed.sort_unstable();
    placed.dedup_by(|later, earlier| later.0 == earlier.0 && later.1.owner == earlier.1.owner);
    let doubled = (placed.windows(2))
        .filter(|pair| pair[0].0 == pair[1].0)
        .map(|pair| ([pair[0].1, pair[1].1], pair[0].0.0))
        .min();
    match doubled {
        Some((laws, site)) => Err(CompileDefect::ReactionOwnedTwice { laws, site }),
        None => Ok(()),
    }
}

fn declarations(fragments: &[FragmentData]) -> Result<Vec<&ParameterDeclaration>, CompileDefect> {
    let mut all: Vec<&ParameterDeclaration> = fragments
        .iter()
        .flat_map(|fragment| &fragment.parameters)
        .collect();
    all.sort_by_key(|declared| declared.key);
    let differ = |a: &ParameterDeclaration, b: &ParameterDeclaration| {
        a.context != b.context || a.dimension != b.dimension || a.set != b.set
    };
    if let Some(pair) = all
        .windows(2)
        .find(|pair| pair[0].key == pair[1].key && differ(pair[0], pair[1]))
    {
        return Err(CompileDefect::ParameterConflict { key: pair[0].key });
    }
    all.dedup_by_key(|declared| declared.key);
    Ok(all)
}

struct Owed<'f> {
    name: LawName,
    fragment: &'f FragmentData,
    serves: Serves<'f>,
    obligation: Obligation,
    laws: Vec<(Predicate, &'f KernelData)>,
}
#[derive(Clone, Copy)]
enum Serves<'f> {
    Slot(Over),
    Family(Family),
    Boundary(&'f RouteBoundary),
    Sum(Sites),
    Only(Sites),
    Reaction(&'f ReactionDeclaration),
    Explicit(Sites),
}

fn obligations<'f>(
    fragments: &'f [FragmentData],
    schema: &'f Schema,
    held: &[HeldCard],
    unissued: &'f FragmentData,
) -> Result<Vec<Owed<'f>>, CompileDefect> {
    let owes_pressure = |card: &&'static str| {
        (fragments.iter()).any(|fragment| {
            fragment.owner == *card
                && (fragment.slots.iter())
                    .any(|slot| slot.name == ENCLOSURE_PRESSURE && slot.over == Over::HeldEnclosures)
        })
    };
    let unheld = (schema.anatomy.held_enclosures())
        .map(|(_, card)| card)
        .filter(|card| !owes_pressure(card))
        .min();
    if let Some(owner) = unheld {
        let local = ENCLOSURE_PRESSURE;
        return Err(CompileDefect::OmittedLaw {
            law: LawName { owner, local },
        });
    }
    let requested = |family| (fragments.iter()).any(|fragment| fragment.families.contains(&family));
    let sinusoids = LawName {
        owner: crate::Hepatic::CARD,
        local: Family::Sinusoids.name(),
    };
    let unowed =
        !requested(Family::Sinusoids) && !reaches_of(sinusoids, Family::Sinusoids, schema)?.is_empty();
    if requested(Family::Circulation) && unowed {
        return Err(CompileDefect::OmittedLaw { law: sinusoids });
    }
    let mut owed = Vec::new();
    for water in &schema.boundaries {
        let owner = route_owner(schema, held, water.name);
        let fragment = match (fragments.iter()).find(|fragment| fragment.owner == owner) {
            Some(fragment) => fragment,
            None if owner == Boundary::CARD => unissued,
            None => {
                let local = water.name;
                return Err(CompileDefect::OmittedLaw {
                    law: LawName { owner, local },
                });
            }
        };
        owed.push(Owed::gather(
            fragment,
            water.name,
            Serves::Boundary(water),
            Obligation::Boundary(water.name),
        ));
    }
    for fragment in fragments {
        for slot in &fragment.slots {
            let (serves, obligation) = match (slot.kind, slot.over) {
                (SlotKind::Latched, _) => continue,
                (SlotKind::Explicit, Over::Every(set)) => {
                    (Serves::Explicit(set), Obligation::Explicit(slot.name))
                }
                (SlotKind::Defined, over) => (Serves::Slot(over), Obligation::Defined(slot.name)),
                (_, over) => (Serves::Slot(over), Obligation::Slot(slot.name)),
            };
            owed.push(Owed::gather(fragment, slot.name, serves, obligation));
        }
        for &family in fragment
            .families
            .iter()
            .filter(|family| !lifted(**family, schema))
        {
            owed.push(Owed::gather(
                fragment,
                family.name(),
                Serves::Family(family),
                Obligation::Family(family),
            ));
        }
        for reaction in &fragment.reactions {
            owed.push(Owed::gather(
                fragment,
                reaction.name,
                Serves::Reaction(reaction),
                Obligation::Reaction(reaction.name),
            ));
        }
        for law in &fragment.laws {
            let serves = match law.serves {
                Obligation::Sum(_, set) => Serves::Sum(set),
                Obligation::Only(_, set) => Serves::Only(set),
                _ => continue,
            };
            if !(owed.iter())
                .any(|known| known.name.owner == fragment.owner && known.obligation == law.serves)
            {
                owed.push(Owed::gather(fragment, law.serves.local(), serves, law.serves));
            }
        }
    }
    let unclaimed = (fragments.iter())
        .flat_map(|fragment| fragment.laws.iter().map(|law| (fragment.owner, law.serves)))
        .filter(|&(owner, serves)| {
            !(owed.iter()).any(|owed| owed.name.owner == owner && owed.obligation == serves)
        })
        .map(|(owner, serves)| LawName {
            owner,
            local: serves.local(),
        })
        .min();
    if let Some(law) = unclaimed {
        return Err(CompileDefect::UnclaimedLaw { law });
    }
    owed.sort_by_key(|owed| owed.name);
    for owed in &owed {
        owed.check_coverage()?;
    }
    Ok(owed)
}

impl<'f> Owed<'f> {
    fn gather(
        fragment: &'f FragmentData,
        local: &'static str,
        serves: Serves<'f>,
        obligation: Obligation,
    ) -> Self {
        let mut laws: Vec<(Predicate, &KernelData)> = (fragment.laws.iter())
            .filter(|law| law.serves == obligation)
            .map(|law| (predicate(fragment, law.kernel.modes), &law.kernel))
            .collect();
        laws.sort_by_key(|law| law.0);
        Self {
            name: LawName {
                owner: fragment.owner,
                local,
            },
            fragment,
            serves,
            obligation,
            laws,
        }
    }

    fn check_coverage(&self) -> Result<(), CompileDefect> {
        let law = self.name;
        let Some(&(_, first)) = self.laws.first() else {
            return Err(CompileDefect::OmittedLaw { law });
        };
        for (at, &(one, a)) in self.laws.iter().enumerate() {
            if let Some(&(other, _)) = self.laws[at + 1..]
                .iter()
                .find(|(_, b)| overlap(a.modes, b.modes))
            {
                return Err(CompileDefect::SecondOwner {
                    law,
                    first: one,
                    second: other,
                });
            }
        }
        if let Selector::Only { variable, .. } = first.modes {
            let mode = &self.fragment.modes[variable];
            let covered = |value| {
                self.laws
                    .iter()
                    .any(|law| law.1.modes == Selector::Only { variable, value })
            };
            let uncovered = (0..mode.values.len()).filter(|&value| !covered(value));
            if let Some(value) = uncovered.min_by_key(|&value| mode.values[value]) {
                return Err(CompileDefect::UncoveredMode {
                    law,
                    mode: ModeValue {
                        variable: mode.name,
                        value: mode.values[value],
                    },
                });
            }
        }
        Ok(())
    }
}

fn overlap(a: Selector, b: Selector) -> bool {
    match (a, b) {
        (
            Selector::Only { variable, value },
            Selector::Only {
                variable: other,
                value: then,
            },
        ) => variable != other || value == then,
        _ => true,
    }
}

fn predicate(fragment: &FragmentData, selector: Selector) -> Predicate {
    match selector {
        Selector::Every => Predicate::EveryMode,
        Selector::Only { variable, value } => {
            let mode = &fragment.modes[variable];
            Predicate::Only(ModeValue {
                variable: mode.name,
                value: mode.values[value],
            })
        }
    }
}

fn check_guards(fragments: &[FragmentData]) -> Result<(), CompileDefect> {
    let holds = |guard: &GuardDeclaration| match guard.zero.modes {
        Selector::Every => true,
        Selector::Only { variable, value } => variable == guard.variable && value == guard.leaves,
    };
    for fragment in fragments {
        if let Some(guard) = fragment.guards.iter().find(|guard| guard.zero.placing.is_some()) {
            return Err(CompileDefect::TermOffSite {
                law: LawName {
                    owner: fragment.owner,
                    local: fragment.modes[guard.variable].name,
                },
            });
        }
        let mut outside: Vec<ModeValue> = (fragment.guards.iter())
            .filter(|guard| !holds(guard))
            .map(|guard| {
                let mode = &fragment.modes[guard.variable];
                ModeValue {
                    variable: mode.name,
                    value: mode.values[guard.leaves],
                }
            })
            .collect();
        outside.sort_unstable();
        if let Some(first) = outside.first() {
            return Err(CompileDefect::GuardOutsideMode {
                variable: LawName {
                    owner: fragment.owner,
                    local: first.variable,
                },
                leaves: first.value,
            });
        }
    }
    Ok(())
}

/// The forcings no law's own program reads, in a fragment where a law adds a term whose set has a site in the map:
/// a variant may read one, and `place` answers once the variants are written.
fn check_chance(fragments: &[FragmentData], anatomy: &Anatomy) -> Result<Vec<LawName>, CompileDefect> {
    let mut unread = Vec::new();
    for fragment in fragments {
        let named = |local| LawName {
            owner: fragment.owner,
            local,
        };
        let mut streams = fragment.streams.clone();
        streams.sort_unstable();
        for &stream in &streams {
            let guards = (fragment.hazards.iter()).filter(|hazard| hazard.stream == stream);
            match guards.count() {
                0 => {
                    return Err(CompileDefect::UndrawnStream {
                        stream: named(stream),
                    });
                }
                1 => {}
                _ => {
                    return Err(CompileDefect::SecondGuardOnStream {
                        stream: named(stream),
                    });
                }
            }
        }
        let mut integrals: Vec<&'static str> =
            (fragment.hazards.iter()).map(|hazard| hazard.integral).collect();
        integrals.sort_unstable();
        if let Some(pair) = integrals.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(CompileDefect::SecondGuardOnIntegral {
                integral: named(pair[0]),
            });
        }
        for &integral in &integrals {
            let slot = fragment.slots.iter().find(|slot| slot.name == integral);
            if slot.map(|slot| slot.set) != Some(AdmissibleSet::Nonnegative) {
                return Err(CompileDefect::HazardSet {
                    integral: named(integral),
                });
            }
        }
        let mut forcings: Vec<&'static str> =
            (fragment.forcings.iter()).map(|forcing| forcing.name).collect();
        forcings.sort_unstable();
        for &forcing in &forcings {
            let read = Op::Input(Input::Forcing(forcing));
            let read_at_firing = fragment
                .firing_sets()
                .any(|(_, _, (_, value))| value.code.contains(&read));
            if !read_at_firing && !(fragment.laws.iter()).any(|law| law.kernel.code.contains(&read)) {
                if (fragment.laws.iter())
                    .any(|law| law.kernel.has_placed_term(|set| !anatomy.in_set(set).is_empty()))
                {
                    unread.push(named(forcing));
                    continue;
                }
                return Err(CompileDefect::UnreadForcing {
                    forcing: named(forcing),
                });
            }
        }
    }
    Ok(unread)
}

fn check_volume(schema: &Schema, owed: &[Owed], fragments: &[FragmentData]) -> Result<(), CompileDefect> {
    if schema.partial_volume.is_some() {
        return Ok(());
    }
    let reads_volume = |kernel: &KernelData| kernel.code.iter().any(|op| matches!(op, Op::Volume(_)));
    let laws = (owed.iter())
        .filter(|law| law.laws.iter().any(|(_, kernel)| reads_volume(kernel)))
        .map(|law| law.name);
    let guards = fragments.iter().flat_map(|fragment| {
        (fragment.guards.iter())
            .filter(|guard| reads_volume(&guard.zero))
            .map(|guard| LawName {
                owner: fragment.owner,
                local: fragment.modes[guard.variable].name,
            })
    });
    match laws.chain(guards).min() {
        Some(law) => Err(CompileDefect::MissingPartialVolume { law }),
        None => Ok(()),
    }
}

fn places_of(
    anatomy: &Anatomy,
    reaches: &Reaches,
    schema: &Schema,
    owner: &'static str,
    over: Over,
) -> Vec<Context> {
    match over {
        Over::Body => vec![Context::Body],
        Over::Every(set) => anatomy.in_set(set).into_iter().map(Context::Site).collect(),
        Over::HeldEnclosures => (anatomy.held_enclosures())
            .filter(|&(_, card)| card == owner)
            .map(|(site, _)| Context::Site(site))
            .collect(),
        Over::Route(family) => reaches
            .of_family(family)
            .iter()
            .map(|reach| reach.context)
            .collect(),
        Over::WherePool(set, space, species) => (anatomy.in_set(set).into_iter())
            .filter(|&site| schema.pools().any(|pool| pool == (site, space, species)))
            .map(Context::Site)
            .collect(),
        Over::OtherTissueHeatStores => (anatomy.in_set(Sites::Class(Class::TissueSite)).into_iter())
            .filter(|&site| anatomy.root() != Some(site) && holds_heat(schema, site))
            .map(Context::Site)
            .collect(),
    }
}

fn holds_heat(schema: &Schema, site: SiteId) -> bool {
    site.class() == Class::TissueSite
        && schema
            .pools()
            .any(|pool| pool == (site, Space::Thermal, Species::Energy))
}
fn core_store(schema: &Schema) -> Option<SiteId> {
    (schema.anatomy.root()).filter(|&root| holds_heat(schema, root))
}
fn store_above(schema: &Schema, bed: SiteId) -> Option<SiteId> {
    let anatomy = &schema.anatomy;
    core::iter::successors(anatomy.parent(bed), |&site| anatomy.parent(site))
        .find(|&site| holds_heat(schema, site))
}
fn carried_into(schema: &Schema, bed: SiteId) -> Option<SiteId> {
    let store = store_above(schema, bed)?;
    (bed.class() == Class::CapillaryBed && Some(store) != schema.anatomy.root()).then_some(store)
}
fn temperature_at(schema: &Schema, store: SiteId) -> (LawName, Context) {
    let owner = crate::Metabolism::CARD;
    match schema.anatomy.root() == Some(store) {
        true => (
            LawName {
                owner,
                local: CORE_TEMPERATURE,
            },
            Context::Body,
        ),
        false => (
            LawName {
                owner,
                local: TISSUE_TEMPERATURE,
            },
            Context::Site(store),
        ),
    }
}
fn store_temperature(field: LawName) -> bool {
    field.owner == crate::Metabolism::CARD && [CORE_TEMPERATURE, TISSUE_TEMPERATURE].contains(&field.local)
}
fn paid_pump_work_field(field: LawName) -> bool {
    field.owner == crate::Fluids::CARD && field.local == PAID_PUMP_WORK
}

struct Rows {
    rows: Vec<Row>,
    amounts: Vec<PoolRef>,
    slots: Vec<(Slot, usize)>,
    defined: Vec<LawName>,
    latched: Vec<RowId>,
}
impl Rows {
    fn lay_out(schema: &Schema, fragments: &[FragmentData], reaches: &Reaches, held: &[HeldCard]) -> Self {
        let left_out = |space| schema.left_out.iter().any(|&(out, _)| out == space);
        let amounts: Vec<PoolRef> = (schema.pools())
            .filter(|&(_, space, _)| !left_out(space))
            .map(|(site, space, species)| PoolRef { site, space, species })
            .collect();
        let mut slots: Vec<(SlotKind, Slot, AdmissibleSet, &String)> = (fragments.iter())
            .flat_map(|fragment| {
                let rows = fragment
                    .slots
                    .iter()
                    .filter(|slot| slot.kind != SlotKind::Explicit);
                rows.flat_map(|slot| {
                    let SlotDeclaration {
                        name,
                        kind,
                        dimension,
                        set,
                        over,
                    } = slot;
                    let law = LawName {
                        owner: fragment.owner,
                        local: name,
                    };
                    let places = places_of(&schema.anatomy, reaches, schema, fragment.owner, *over);
                    places
                        .into_iter()
                        .map(move |at| (*kind, Slot { law, at }, *set, dimension))
                })
            })
            .collect();
        let rate = crate::quantity::dimension::<crate::Rate<crate::Water>>();
        for boundary in schema.boundaries.iter().filter(|boundary| boundary.drains) {
            let law = LawName {
                owner: route_owner(schema, held, boundary.name),
                local: boundary.name,
            };
            slots.push((SlotKind::Defined, Slot::from(law), AdmissibleSet::Finite, &rate));
        }
        slots.sort_unstable_by_key(|slot| (slot.0, slot.1));
        let amount_rows = amounts.iter().map(|pool| {
            let kind = RowKind::Amount {
                site: pool.site,
                space: pool.space,
                species: pool.species,
            };
            (kind, AdmissibleSet::Nonnegative, pool.species.dimension())
        });
        let slot_rows = slots.iter().map(|&(kind, slot, set, dimension)| {
            let kind = match kind {
                SlotKind::Memory | SlotKind::Latched => RowKind::Memory(slot),
                SlotKind::Algebraic | SlotKind::Defined | SlotKind::Explicit => RowKind::Algebraic(slot),
            };
            (kind, set, dimension.clone())
        });
        let rows = (amount_rows.chain(slot_rows).enumerate())
            .map(|(at, (kind, admissible, dimension))| Row {
                unknown: UnknownId::at(at),
                kind,
                admissible,
                dimension,
            })
            .collect();
        let mut index: Vec<(Slot, usize)> = (slots.iter().enumerate())
            .map(|(at, slot)| (slot.1, amounts.len() + at))
            .collect();
        index.sort_unstable();
        let defined = (slots.iter())
            .filter(|slot| slot.0 == SlotKind::Defined)
            .map(|slot| slot.1.law)
            .collect();
        let latched = slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.0 == SlotKind::Latched)
            .map(|(i, _)| RowId::at(amounts.len() + i))
            .collect();
        Self {
            latched,
            rows,
            amounts,
            slots: index,
            defined,
        }
    }
    fn amount(&self, pool: PoolRef) -> Option<usize> {
        self.amounts.binary_search(&pool).ok()
    }
    fn slot(&self, law: LawName, at: Context) -> Option<usize> {
        let find = |at| {
            let found = self
                .slots
                .binary_search_by_key(&Slot { law, at }, |entry| entry.0);
            found.ok().map(|at| self.slots[at].1)
        };
        find(Context::Body).or_else(|| find(at))
    }
    fn defined(&self, law: LawName, at: Context) -> Option<usize> {
        self.defined.binary_search(&law).ok()?;
        self.slot(law, at)
    }
    fn exactly(&self, law: LawName, at: Context) -> Option<usize> {
        self.defined.binary_search(&law).ok()?;
        self.here(law, at)
    }
    fn inflow_row(&self, flow: Slot, kind: RowKind) -> Option<usize> {
        let row = self.here(flow.law, flow.at)?;
        let rate = crate::quantity::dimension::<crate::Rate<crate::Water>>();
        let found = &self.rows[row];
        (found.kind == kind && found.dimension == rate).then_some(row)
    }
    fn here(&self, law: LawName, at: Context) -> Option<usize> {
        let found = self
            .slots
            .binary_search_by_key(&Slot { law, at }, |entry| entry.0);
        found.ok().map(|at| self.slots[at].1)
    }
    fn declared(&self, law: LawName, at: Context) -> usize {
        self.slot(law, at)
            .expect("a slot a law serves or reads is laid out at every place it stands over")
    }
}

#[derive(Clone, Copy)]
enum Terminal {
    Pool(PoolRef),
    Exterior(&'static str),
}
struct Reach {
    context: Context,
    ends: [Terminal; 2],
}
impl Reach {
    fn pool(&self, end: End, species: Species) -> Option<PoolRef> {
        match self.ends[end as usize] {
            Terminal::Pool(pool) => Some(PoolRef { species, ..pool }),
            Terminal::Exterior(_) => None,
        }
    }
}
struct Reaches {
    routes: Vec<(Family, Vec<Reach>)>,
    pools: Vec<PoolRef>,
}
fn water(site: SiteId, space: Space) -> PoolRef {
    PoolRef {
        site,
        space,
        species: Species::Water,
    }
}
fn flowing(site: SiteId) -> PoolRef {
    let space = if site.class() == Class::CapillaryBed {
        Space::Plasma
    } else {
        Space::Lumen
    };
    water(site, space)
}
impl Reaches {
    fn of(schema: &Schema, fragments: &[FragmentData]) -> Result<Self, CompileDefect> {
        let mut pools: Vec<PoolRef> = (schema.pools())
            .map(|(site, space, species)| PoolRef { site, space, species })
            .collect();
        pools.sort_unstable();
        let mut requested: Vec<(LawName, Family)> = (fragments.iter())
            .flat_map(|fragment| {
                fragment.families.iter().map(|&family| {
                    let law = LawName {
                        owner: fragment.owner,
                        local: family.name(),
                    };
                    (law, family)
                })
            })
            .collect();
        requested.sort_unstable();
        let has = |end: Terminal| match end {
            Terminal::Pool(pool) => pools.binary_search(&pool).is_ok(),
            Terminal::Exterior(_) => true,
        };
        let mut routes = Vec::new();
        for (law, family) in requested {
            let mut reaches = reaches_of(law, family, schema)?;
            let refuse_missing = |reaches: &[Reach]| -> Result<(), CompileDefect> {
                for reach in reaches {
                    for end in reach.ends {
                        if let Terminal::Pool(pool) = end
                            && pools.binary_search(&pool).is_err()
                        {
                            return Err(CompileDefect::RouteEndpoint {
                                law,
                                site: Some(pool.site),
                                space: pool.space,
                                species: pool.species,
                            });
                        }
                    }
                }
                Ok(())
            };
            match family.missing_pool(law.owner) {
                MissingPool::DropEither => {
                    reaches.retain(|reach| {
                        reach.ends.iter().all(|end| match end {
                            Terminal::Pool(pool) => pools.binary_search(pool).is_ok(),
                            Terminal::Exterior(_) => true,
                        })
                    });
                }
                MissingPool::DropIfNone => {
                    let holds_any = |end: &Terminal| match end {
                        Terminal::Pool(pool) => {
                            (pools.iter()).any(|held| (held.site, held.species) == (pool.site, pool.species))
                        }
                        Terminal::Exterior(_) => false,
                    };
                    reaches.retain(|reach| reach.ends.iter().any(holds_any));
                    for reach in &reaches {
                        for end in reach.ends {
                            if let Terminal::Pool(pool) = end
                                && !has(end)
                            {
                                return Err(left_out(law, pool));
                            }
                        }
                    }
                }
                MissingPool::SelectBy(selector) => {
                    reaches.retain(|reach| has(reach.ends[selector as usize]));
                    refuse_missing(&reaches)?;
                }
                MissingPool::Refuse => {
                    refuse_missing(&reaches)?;
                }
            }
            routes.push((family, reaches));
        }
        Ok(Self { routes, pools })
    }
    fn of_family(&self, family: Family) -> &[Reach] {
        (self.routes.iter())
            .find(|route| route.0 == family)
            .map_or(&[], |route| route.1.as_slice())
    }
    fn reach(&self, family: Family, context: Context) -> Option<&Reach> {
        (self.of_family(family).iter()).find(|reach| reach.context == context)
    }
    fn held(&self, pool: Option<PoolRef>) -> bool {
        pool.is_some_and(|pool| self.pools.binary_search(&pool).is_ok())
    }
    fn carried(&self, reach: &Reach) -> Vec<Species> {
        let both = |&species: &Species| {
            self.held(reach.pool(End::From, species)) && self.held(reach.pool(End::To, species))
        };
        Species::WATER_BORNE.into_iter().filter(both).collect()
    }
    fn stranded(&self, reach: &Reach) -> Vec<Species> {
        let two_ends = reach.ends.iter().all(|end| matches!(end, Terminal::Pool(_)));
        let apart = |species: &Species| {
            let held = |end| self.held(reach.pool(end, *species));
            two_ends && held(End::From) != held(End::To)
        };
        Species::WATER_BORNE.into_iter().filter(apart).collect()
    }
}
fn sinusoidal(anatomy: &Anatomy, (from, to): (SiteId, SiteId)) -> bool {
    let liver = |site| anatomy.tissue(site) == Some(crate::Tissue::Liver);
    liver(from) || liver(to)
}

fn reaches_of(law: LawName, family: Family, schema: &Schema) -> Result<Vec<Reach>, CompileDefect> {
    let anatomy = &schema.anatomy;
    let edge = |(from, to): (SiteId, SiteId), ends: [PoolRef; 2]| Reach {
        context: Context::Edge { from, to },
        ends: ends.map(Terminal::Pool),
    };
    let at = |site: SiteId, ends: [PoolRef; 2]| Reach {
        context: Context::Site(site),
        ends: ends.map(Terminal::Pool),
    };
    let blood = |pair: (SiteId, SiteId)| edge(pair, [flowing(pair.0), flowing(pair.1)]);
    let species_at = |site, space, species| PoolRef { site, space, species };
    let junctions = || anatomy.in_set(Sites::Class(Class::Junction)).into_iter();
    let beds = || anatomy.in_set(Sites::Class(Class::CapillaryBed)).into_iter();
    let store = |space: Space| {
        let root = anatomy.root().filter(|root| root.class() == Class::TissueSite)?;
        Some(species_at(root, space, Species::Energy))
    };
    let require_store = |space: Space| {
        store(space).ok_or(CompileDefect::RouteEndpoint {
            law,
            site: None,
            space,
            species: Species::Energy,
        })
    };
    let heat = |site| species_at(site, Space::Thermal, Species::Energy);
    let paid = |work| match schema.payers.iter().find(|payer| payer.0 == work) {
        Some(&(_, bed)) => Terminal::Pool(heat(bed)),
        None => Terminal::Exterior("chemical energy"),
    };
    Ok(match family {
        Family::Circulation => (anatomy.vascular())
            .filter(|&pair| !anatomy.is_valve(pair) && !sinusoidal(anatomy, pair))
            .map(blood)
            .collect(),
        Family::Valves => (anatomy.vascular())
            .filter(|&pair| anatomy.is_valve(pair))
            .map(blood)
            .collect(),
        Family::Sinusoids => (anatomy.vascular())
            .filter(|&pair| !anatomy.is_valve(pair) && sinusoidal(anatomy, pair))
            .map(blood)
            .collect(),
        Family::Starling => (anatomy.in_set(Sites::Class(Class::CapillaryBed)).into_iter())
            .map(|bed| at(bed, [water(bed, Space::Plasma), water(bed, Space::Interstitium)]))
            .collect(),
        Family::Lymph => (anatomy.edges(Network::Lymph))
            .map(|pair| edge(pair, [water(pair.0, Space::Interstitium), flowing(pair.1)]))
            .collect(),
        Family::Filtration => (anatomy.edges(Network::Urinary))
            .filter(|pair| pair.0.class() == Class::CapillaryBed)
            .map(blood)
            .collect(),
        Family::Tubular => (anatomy.edges(Network::Urinary))
            .filter(|pair| pair.0.class() != Class::CapillaryBed)
            .map(blood)
            .collect(),
        Family::Reclaim(species) => (anatomy.edges(Network::Reclaim))
            .map(|pair| {
                let (from, to) = (flowing(pair.0), flowing(pair.1));
                edge(pair, [PoolRef { species, ..from }, PoolRef { species, ..to }])
            })
            .collect(),
        Family::Release(species) => junctions()
            .map(|site| {
                at(
                    site,
                    [
                        species_at(site, Space::Vesicle, species),
                        species_at(site, Space::Cleft, species),
                    ],
                )
            })
            .collect(),
        Family::Reuptake(species) => junctions()
            .map(|site| {
                at(
                    site,
                    [
                        species_at(site, Space::Cleft, species),
                        species_at(site, Space::Vesicle, species),
                    ],
                )
            })
            .collect(),
        Family::Binding(set, species) => (anatomy.in_set(set).into_iter())
            .filter_map(|site| {
                let free = match site.class() {
                    Class::Junction => Space::Cleft,
                    Class::CapillaryBed => Space::Plasma,
                    Class::VesselSegment => Space::Lumen,
                    Class::EnclosedSpace | Class::TissueSite | Class::NerveSegment => return None,
                };
                Some(at(
                    site,
                    [
                        species_at(site, free, species),
                        species_at(site, Space::Bound, species),
                    ],
                ))
            })
            .collect(),
        Family::Exchange(species) => (anatomy.in_set(Sites::Class(Class::CapillaryBed)).into_iter())
            .map(|bed| {
                at(
                    bed,
                    [
                        species_at(bed, Space::Plasma, species),
                        species_at(bed, Space::Interstitium, species),
                    ],
                )
            })
            .collect(),
        Family::StrokeWork => {
            let sites = anatomy.in_set(Sites::Blood);
            if sites.is_empty() {
                Vec::new()
            } else {
                let elastic = require_store(Space::Elastic)?;
                sites
                    .into_iter()
                    .map(|site| Reach {
                        context: Context::Site(site),
                        ends: [paid(Work::Stroke), Terminal::Pool(elastic)],
                    })
                    .collect()
            }
        }
        Family::GravityWork => {
            let edges: Vec<_> = anatomy.vascular().collect();
            if edges.is_empty() {
                Vec::new()
            } else {
                let elastic = require_store(Space::Elastic)?;
                edges
                    .into_iter()
                    .map(|(from, to)| Reach {
                        context: Context::Edge { from, to },
                        ends: [Terminal::Exterior("gravity"), Terminal::Pool(elastic)],
                    })
                    .collect()
            }
        }
        Family::WallWork => {
            let elastic = require_store(Space::Elastic)?;
            vec![Reach {
                context: Context::Body,
                ends: [paid(Work::Walls), Terminal::Pool(elastic)],
            }]
        }
        Family::Dissipation => {
            let elastic = require_store(Space::Elastic)?;
            let thermal = require_store(Space::Thermal)?;
            vec![Reach {
                context: Context::Body,
                ends: [Terminal::Pool(elastic), Terminal::Pool(thermal)],
            }]
        }
        Family::Across(wall, set, species) => {
            let [from, to] = match wall {
                Wall::Cell => [Space::Interstitium, Space::Cells],
                Wall::Alveolar => [Space::Gas, Space::Plasma],
                Wall::Lining => [Space::Interstitium, Space::Gas],
                Wall::Endothelium => [Space::Plasma, Space::Cells],
            };
            (anatomy.in_set(set).into_iter())
                .filter(|site| site.class() == Class::CapillaryBed)
                .map(|bed| {
                    at(
                        bed,
                        [species_at(bed, from, species), species_at(bed, to, species)],
                    )
                })
                .collect()
        }
        Family::Along(passage, species) => {
            let into_bed = |pair: &(SiteId, SiteId)| pair.1.class() == Class::CapillaryBed;
            let pools = |pair, from: (SiteId, Space), to: (SiteId, Space)| {
                edge(
                    pair,
                    [
                        species_at(from.0, from.1, species),
                        species_at(to.0, to.1, species),
                    ],
                )
            };
            match passage {
                Passage::Airway => (anatomy.edges(Network::Airway))
                    .map(|(up, down)| pools((up, down), (up, Space::Gas), (down, Space::Gas)))
                    .collect(),
                Passage::Transit => (anatomy.edges(Network::Gut))
                    .filter(|pair| !into_bed(pair))
                    .map(|(up, down)| pools((up, down), (up, Space::Lumen), (down, Space::Lumen)))
                    .collect(),
                Passage::Absorption => (anatomy.edges(Network::Gut))
                    .filter(into_bed)
                    .map(|(lumen, bed)| pools((lumen, bed), (lumen, Space::Lumen), (bed, Space::Plasma)))
                    .collect(),
                Passage::Chyle => (anatomy.edges(Network::Gut))
                    .filter(into_bed)
                    .map(|(lumen, bed)| {
                        pools((lumen, bed), (lumen, Space::Lumen), (bed, Space::Interstitium))
                    })
                    .collect(),
                Passage::Shedding => (anatomy.edges(Network::Gut))
                    .filter(into_bed)
                    .map(|(lumen, bed)| pools((lumen, bed), (bed, Space::Cells), (lumen, Space::Lumen)))
                    .collect(),
                Passage::Secretion => (anatomy.edges(Network::Reclaim))
                    .map(|(lumen, bed)| pools((lumen, bed), (bed, Space::Cells), (lumen, Space::Lumen)))
                    .collect(),
            }
        }
        Family::Heat(HeatRoute::FromBeds) => {
            let list: Vec<_> = beds().collect();
            if list.is_empty() {
                Vec::new()
            } else {
                let core = require_store(Space::Thermal)?;
                list.into_iter().map(|bed| at(bed, [heat(bed), core])).collect()
            }
        }
        Family::Heat(HeatRoute::CarriedByBlood) => {
            let mut reaches = Vec::new();
            for bed in beds() {
                if let Some(held) = carried_into(schema, bed) {
                    let (core, held) = (require_store(Space::Thermal)?, heat(held));
                    if let Some(reach) = (held != core).then(|| at(bed, [core, held])) {
                        reaches.push(reach);
                    }
                }
            }
            reaches
        }
        Family::Heat(HeatRoute::Conduction) => {
            let tissues = anatomy.in_set(Sites::Class(Class::TissueSite));
            match store(Space::Thermal) {
                Some(core) => tissues
                    .into_iter()
                    .filter(|&site| site != core.site)
                    .map(|site| at(site, [core, heat(site)]))
                    .collect(),
                None => {
                    if tissues.into_iter().any(|site| holds_heat(schema, site)) {
                        require_store(Space::Thermal)?;
                    }
                    Vec::new()
                }
            }
        }
        Family::Heat(HeatRoute::Pumps) => beds()
            .map(|bed| Reach {
                context: Context::Site(bed),
                ends: [Terminal::Exterior("chemical energy"), Terminal::Pool(heat(bed))],
            })
            .collect(),
        Family::Heat(HeatRoute::PaidPumps) => {
            let list: Vec<_> = beds().collect();
            if list.is_empty() {
                Vec::new()
            } else {
                let core = require_store(Space::Thermal)?;
                list.into_iter().map(|bed| at(bed, [heat(bed), core])).collect()
            }
        }
    })
}

struct Placement {
    columns: Vec<Column>,
    programs: Vec<Program>,
    instances: Vec<Placed>,
}
struct Placed {
    program: ProgramId,
    context: Context,
    target: Target,
    addresses: Vec<Address>,
}
#[derive(Clone, Copy)]
enum Address {
    Parameter(ParameterKey, Binding),
    Unknown(UnknownId),
    Boundary(&'static str),
    Draw(usize),
    Forcing(usize),
    Gauge,
    Height(u64),
    Lasting(Lasting),
}

struct Places<'a> {
    rows: &'a Rows,
    reaches: &'a Reaches,
    chance: &'a ChanceNames,
    anatomy: &'a Anatomy,
    schema: &'a Schema,
    fragments: &'a [FragmentData],
    held: &'a [HeldCard],
    readers: &'a [SpeciationReader],
    fields: &'a [ExplicitLaw<'a>],
}

struct ChanceNames {
    streams: Vec<LawName>,
    forcings: Vec<LawName>,
}
impl ChanceNames {
    fn of(fragments: &[FragmentData]) -> Self {
        let named = |owner, local| LawName { owner, local };
        let mut streams: Vec<LawName> = (fragments.iter())
            .flat_map(|fragment| fragment.streams.iter().map(|name| named(fragment.owner, *name)))
            .collect();
        let mut forcings: Vec<LawName> = (fragments.iter())
            .flat_map(|fragment| {
                fragment
                    .forcings
                    .iter()
                    .map(|forcing| named(fragment.owner, forcing.name))
            })
            .collect();
        streams.sort_unstable();
        forcings.sort_unstable();
        Self { streams, forcings }
    }
    fn stream(&self, name: LawName) -> usize {
        self.streams.partition_point(|known| *known < name)
    }
    fn forcing(&self, name: LawName) -> usize {
        self.forcings.partition_point(|known| *known < name)
    }
    fn laid_out(
        &self,
        fragments: &[FragmentData],
        parameters: &[ParameterSlot],
    ) -> (Vec<StreamLayout>, Vec<ForcingLayout>) {
        let streams = (self.streams.iter())
            .map(|&name| StreamLayout {
                name,
                key: key_word(name),
            })
            .collect();
        let forcings = (fragments.iter())
            .flat_map(|fragment| {
                fragment
                    .forcings
                    .iter()
                    .map(move |forcing| (fragment.owner, forcing))
            })
            .map(|(owner, forcing)| {
                let name = LawName {
                    owner,
                    local: forcing.name,
                };
                let slot = |key| {
                    let at = parameters.iter().position(|slot| slot.key == key);
                    ParameterId::at(at.expect("bind lays out both of a forcing's parameters"))
                };
                ForcingLayout {
                    name,
                    key: key_word(name),
                    period: slot(forcing.period),
                    amplitude: slot(forcing.amplitude),
                }
            });
        let mut forcings: Vec<ForcingLayout> = forcings.collect();
        forcings.sort_unstable_by_key(|forcing| forcing.name);
        (streams, forcings)
    }
}

/// No kernel reads these, so no address lays them out.
fn forcing_parameters(fragments: &[FragmentData]) -> Vec<(ParameterKey, Binding)> {
    (fragments.iter())
        .flat_map(|fragment| &fragment.forcings)
        .flat_map(|forcing| [forcing.period, forcing.amplitude])
        .map(|key| (key, Binding::Body))
        .collect()
}

fn hazards(
    fragments: &[FragmentData],
    rows: &Rows,
    chance: &ChanceNames,
    modes: &[ModeLayout],
    setters: &Setters,
) -> Result<Vec<HazardLayout>, CompileDefect> {
    let mut hazards: Vec<HazardLayout> = Vec::new();
    for fragment in fragments {
        for hazard in &fragment.hazards {
            let named = |local| LawName {
                owner: fragment.owner,
                local,
            };
            let declared = &fragment.modes[hazard.variable];
            let variable = Slot::from(named(declared.name));
            let law = named(declared.name);
            let at = (modes.binary_search_by_key(&variable, |mode| mode.variable))
                .map_err(|_| CompileDefect::ModeOfAnotherPlace { law })?;
            let value = |index: usize| {
                let wanted = declared.values[index];
                let sorted = &modes[at].values;
                sorted.partition_point(|known| *known < wanted)
            };
            hazards.push(HazardLayout {
                sets: setters.indices(variable, declared.values[hazard.leaves], &hazard.sets),
                integral: RowId::at(rows.declared(named(hazard.integral), Context::Body)),
                stream: chance.stream(named(hazard.stream)),
                variable: at,
                leaves: value(hazard.leaves),
                enters: value(hazard.enters),
            });
        }
    }
    hazards.sort_unstable_by_key(|hazard| hazard.stream);
    Ok(hazards)
}

fn marked(
    mut instances: Vec<Instance>,
    programs: &[Program],
    modes: &[ModeLayout],
    hazards: &[HazardLayout],
) -> Result<Vec<Instance>, CompileDefect> {
    for instance in &mut instances {
        let program = &programs[instance.program.index()];
        if let Predicate::Only(mode) = program.code.predicate {
            let law = LawName {
                owner: program.law.owner,
                local: mode.variable,
            };
            let found = |at| {
                modes
                    .binary_search_by_key(&Slot { law, at }, |known| known.variable)
                    .ok()
            };
            let at = found(Context::Body).or_else(|| found(instance.context));
            let at = at.ok_or(CompileDefect::ModeOfAnotherPlace { law })?;
            let value = modes[at].values.partition_point(|known| *known < mode.value);
            instance.mode = Some((at, value));
        }
        instance.rectified = matches!(instance.target, Target::Row(row)
            if hazards.iter().any(|hazard| hazard.integral == row));
    }
    Ok(instances)
}

fn place(owed: &[Owed], places: &Places, unread: &[LawName]) -> Result<Placement, CompileDefect> {
    let Places {
        rows,
        reaches,
        anatomy,
        schema,
        fields,
        ..
    } = *places;
    let mut placement = Placement {
        columns: Vec::new(),
        programs: Vec::new(),
        instances: Vec::new(),
    };
    let mut variants: Vec<Program> = Vec::new();
    for law in owed {
        let targets = match law.serves {
            Serves::Explicit(_) => continue,
            Serves::Slot(over) => places_of(anatomy, reaches, schema, law.name.owner, over)
                .into_iter()
                .map(|at| {
                    let row = RowId::at(rows.declared(law.name, at));
                    (at, Target::Row(row))
                })
                .collect(),
            Serves::Sum(set) => {
                let row = RowId::at(rows.declared(law.name, Context::Body));
                let sites = anatomy.in_set(set).into_iter();
                sites
                    .map(|site| (Context::Site(site), Target::Row(row)))
                    .collect()
            }
            Serves::Only(set) => {
                let row = RowId::at(rows.declared(law.name, Context::Body));
                let [site] = anatomy.in_set(set)[..] else {
                    return Err(CompileDefect::NotOneSite { law: law.name, set });
                };
                vec![(Context::Site(site), Target::Row(row))]
            }
            Serves::Boundary(water) if water.drains => {
                let row = RowId::at(rows.declared(law.name, Context::Body));
                vec![(Context::Body, Target::Row(row))]
            }
            Serves::Boundary(water) => {
                let target = Target::Column(ColumnId::at(placement.columns.len()));
                placement.columns.push(exterior(law.name, water, rows)?);
                vec![(Context::Body, target)]
            }
            Serves::Family(family) => {
                let mut targets = Vec::new();
                for reach in reaches.of_family(family) {
                    targets.push((
                        reach.context,
                        Target::Column(ColumnId::at(placement.columns.len())),
                    ));
                    placement.columns.push(column(law.name, reach, rows)?);
                }
                targets
            }
            Serves::Reaction(reaction) => {
                let mut targets = Vec::new();
                for (site, column) in reaction_columns(law.name, reaction, places)? {
                    let target = Target::Column(ColumnId::at(placement.columns.len()));
                    targets.push((Context::Site(site), target));
                    placement.columns.push(column);
                }
                targets
            }
        };
        let route = match law.serves {
            Serves::Family(family) | Serves::Slot(Over::Route(family)) => Some(family),
            _ => None,
        };
        for &(_, kernel) in &law.laws {
            check_rights(law.name, kernel, places)?;
            let off_site = |&(context, _): &(Context, Target)| !matches!(context, Context::Site(_));
            if kernel.placing.is_some() && targets.iter().any(off_site) {
                return Err(CompileDefect::TermOffSite { law: law.name });
            }
            if let Serves::Boundary(water) = law.serves {
                let written = (kernel.code.iter())
                    .filter_map(|op| match op {
                        Op::Input(input) => Some(input),
                        _ => None,
                    })
                    .chain(kernel.unreached.iter().map(|read| &read.input));
                let carried = written.into_iter().find_map(|input| match input {
                    Input::Read(Source::Drive(route), _) if *route != water.name => Some(*route),
                    _ => None,
                });
                if let Some(route) = carried {
                    let law = law.name;
                    return Err(CompileDefect::DriveOfAnotherRoute { law, route });
                }
            }
            let defined;
            let mut kernel = kernel;
            if let Serves::Boundary(water) = law.serves
                && water.drains
            {
                defined = kernel.clone().defining(water.name);
                kernel = &defined;
            }
            let write = |kernel: &KernelData| written(law.name, kernel, fields);
            let own = kernel;
            let written = write(own)?;
            let kernel = written.as_ref().unwrap_or(own);
            let reads: Vec<bool> = (kernel.code.iter())
                .filter_map(op_input)
                .filter_map(read)
                .collect();
            if unscaled(&reads) {
                return Err(CompileDefect::UnscaledInput { law: law.name });
            }
            let contexts: Vec<Context> = targets.iter().map(|&(context, _)| context).collect();
            check_ends(law.name, kernel, &contexts, anatomy)?;
            let declared = ProgramId::at(placement.programs.len());
            let base = code(law.fragment, kernel);
            for &(context, target) in &targets {
                let unwritten = own.at(|set| inside(anatomy, set, context));
                let variant = match &unwritten {
                    Some(unwritten) => Some(write(unwritten)?.unwrap_or_else(|| unwritten.clone())),
                    None => None,
                };
                let reads = unwritten.as_ref().unwrap_or(own);
                check_landing(law.name, reads, fields, context, anatomy)?;
                let (program, kernel) = match &variant {
                    None => (declared, kernel),
                    Some(variant) => {
                        let inputs = variant.code.iter().filter_map(op_input);
                        let reads: Vec<bool> = inputs.filter_map(read).collect();
                        if unscaled(&reads) {
                            return Err(CompileDefect::UnscaledInput { law: law.name });
                        }
                        let volume = variant.code.iter().any(|op| matches!(op, Op::Volume(_)));
                        if volume && schema.partial_volume.is_none() {
                            return Err(CompileDefect::MissingPartialVolume { law: law.name });
                        }
                        let written = code(law.fragment, variant);
                        let known = (variants.iter().enumerate())
                            .find(|(_, known)| known.law == law.name && known.code == written);
                        let program = match known {
                            _ if written == base => declared,
                            Some((index, _)) => ProgramId::at(VARIANT + index),
                            None => {
                                variants.push(Program {
                                    id: ProgramId::at(VARIANT + variants.len()),
                                    law: law.name,
                                    code: written,
                                });
                                ProgramId::at(VARIANT + variants.len() - 1)
                            }
                        };
                        (program, variant)
                    }
                };
                check_granted(law.name, reads, Some(context), places)?;
                placement.instances.push(Placed {
                    program,
                    context,
                    target,
                    addresses: addresses(law.name, route, kernel, context, places, |_| Ok(()))?,
                });
                check_wired(law.name, reads, context, places)?;
            }
            placement.programs.push(Program {
                id: declared,
                law: law.name,
                code: base,
            });
        }
    }
    for &forcing in unread {
        let read = Op::Input(Input::Forcing(forcing.local));
        let ran = |program: &Program| program.law.owner == forcing.owner && program.code.ops.contains(&read);
        if !variants.iter().any(ran) {
            return Err(CompileDefect::UnreadForcing { forcing });
        }
    }
    fluid_columns(&mut placement, places)?;
    paid_pump_columns(&mut placement, places)?;
    let first = placement.programs.len();
    for placed in &mut placement.instances {
        if let Some(index) = placed.program.index().checked_sub(VARIANT) {
            placed.program = ProgramId::at(first + index);
        }
    }
    for (index, mut program) in variants.into_iter().enumerate() {
        program.id = ProgramId::at(first + index);
        placement.programs.push(program);
    }
    for placed in &placement.instances {
        let expected = placement.programs[placed.program.index()]
            .code
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Input(_)))
            .count();
        assert_eq!(
            placed.addresses.len(),
            expected,
            "placed instance addresses match its program's inputs"
        );
    }
    Ok(placement)
}

fn op_input(op: &Op) -> Option<&Input> {
    match op {
        Op::Input(input) => Some(input),
        _ => None,
    }
}

fn read(input: &Input) -> Option<bool> {
    match input {
        Input::Read(Source::Lasting(_), _) => Some(false),
        Input::Parameter(_)
        | Input::SiteParameter(_)
        | Input::EdgeParameter(_)
        | Input::EndParameter(..)
        | Input::Memory(_) => Some(true),
        _ => None,
    }
}

fn unscaled(reads: &[bool]) -> bool {
    reads.contains(&false) && !reads.contains(&true)
}

const VARIANT: usize = usize::MAX / 2;

fn explicit_laws<'f>(owed: &[Owed<'f>]) -> Result<Vec<ExplicitLaw<'f>>, CompileDefect> {
    let explicit: Vec<(&Owed<'f>, Sites)> = (owed.iter())
        .filter_map(|owed| match owed.serves {
            Serves::Explicit(set) => Some((owed, set)),
            _ => None,
        })
        .collect();
    let mut fields = Vec::new();
    for &(owed, set) in &explicit {
        let law = owed.name;
        let &(_, kernel) = owed
            .laws
            .first()
            .expect("check_coverage refuses a field with no law");
        let local = |input: &Input| match input {
            Input::Memory(_) | Input::Algebraic(_) | Input::Draw(_) | Input::Forcing(_) => true,
            Input::SiteParameter(_) => true,
            Input::Read(
                Source::Drive(_)
                | Source::RoutePool(..)
                | Source::Reacting(..)
                | Source::Flow(_)
                | Source::TissueHeat(_)
                | Source::TissueTemperature(_),
                _,
            ) => true,
            Input::BedInflow => true,
            Input::Read(Source::Field(name), _) => explicit.iter().any(|(field, _)| field.name == *name),
            _ => false,
        };
        let mut inputs = (kernel.code.iter())
            .filter_map(|op| match op {
                Op::Input(input) => Some(input),
                _ => None,
            })
            .chain(kernel.unreached.iter().map(|read| &read.input));
        if kernel.placing.is_some() || inputs.any(local) {
            return Err(CompileDefect::NoSuchRead { law });
        }
        let mut validity: Vec<Validity> = (owed.fragment.field_validity.iter())
            .filter(|&&(name, _)| name == law.local)
            .map(|&(_, range)| range)
            .collect();
        validity.sort_unstable();
        fields.push(ExplicitLaw {
            name: law,
            set,
            kernel,
            validity,
        });
    }
    Ok(fields)
}

fn written(
    law: LawName,
    kernel: &KernelData,
    fields: &[ExplicitLaw],
) -> Result<Option<KernelData>, CompileDefect> {
    kernel.written_in(fields).map_err(|refused| match refused {
        Unwritable::NoSuchRead => CompileDefect::NoSuchRead { law },
        Unwritable::Dimension(field) => CompileDefect::FieldDimension { law, field },
    })
}

fn check_samples(
    placement: &Placement,
    guards: &[(GuardLayout, Vec<Address>)],
    modes: &[ModeLayout],
    rows: &Rows,
    anatomy: &Anatomy,
    setters: &Setters,
) -> Result<(), CompileDefect> {
    let stater = crate::BloodChemistry::CARD;
    let stated_at = |address: &Address, site: SiteId| match address {
        Address::Unknown(row) => matches!(
            rows.rows[row.index()].kind,
            RowKind::Algebraic(Slot { law, at: Context::Site(at) }) if law.owner == stater && at == site
        ),
        _ => false,
    };
    let laws = (placement.instances.iter())
        .map(|placed| (placement.programs[placed.program.index()].law, &placed.addresses))
        .chain((guards.iter()).map(|(guard, addresses)| (modes[guard.variable].variable.law, addresses)));
    let laws = laws.chain(setters.0.iter().map(|set| (set.variable.law, &set.addresses)));
    let readers: Vec<(LawName, &Vec<Address>)> = laws.filter(|(law, _)| law.owner != stater).collect();
    let read_at = |site: SiteId| {
        (readers.iter()).any(|(_, addresses)| addresses.iter().any(|address| stated_at(address, site)))
    };
    match anatomy.sampled().iter().find(|&&site| !read_at(site)) {
        Some(&site) => Err(CompileDefect::UnreadSample { site }),
        None => Ok(()),
    }
}

fn check_wired(
    law: LawName,
    kernel: &KernelData,
    context: Context,
    places: &Places,
) -> Result<(), CompileDefect> {
    let stater = crate::BloodChemistry::CARD;
    if law.owner == stater {
        return Ok(());
    }
    for input in kernel_inputs(kernel) {
        let &Input::Read(Source::Field(field), place) = input else {
            continue;
        };
        if field.owner != stater {
            continue;
        }
        let landed = place_of(place, context, places.anatomy);
        let wires = |row: &SpeciationReader| {
            row.reader == law.owner
                && row.wired.iter().any(|read| read.quantity == field.local)
                && landed.is_some_and(|site| places.anatomy.in_set(row.sites).contains(&site))
        };
        if !places.readers.iter().any(wires) {
            return Err(CompileDefect::UnwiredRead { law, field });
        }
    }
    Ok(())
}

/// Checked on the unplaced kernel, so a term or law that no site realizes still has its grants checked.
fn check_rights(law: LawName, kernel: &KernelData, places: &Places) -> Result<(), CompileDefect> {
    let every = kernel.at(|_| true);
    check_granted(law, every.as_ref().unwrap_or(kernel), None, places)
}

/// Discarded reads are checked too, and before placement, so a reader or place defect refuses first. With no
/// context only the reader's right is checked. An explicit field's own reads are checked under its own law where it
/// lands, because inlining it into the reader loses who reads.
fn check_granted(
    law: LawName,
    kernel: &KernelData,
    context: Option<Context>,
    places: &Places,
) -> Result<(), CompileDefect> {
    let coded = (kernel.code.iter().enumerate()).filter_map(|(at, op)| match op {
        Op::Input(input) => Some((input, kernel.accepts_no_nerve.contains(&at))),
        _ => None,
    });
    let discarded = (kernel.unreached.iter()).map(|read| (&read.input, read.accepts_no_nerve));
    for (input, lenient) in coded.chain(discarded) {
        let &Input::Read(source, place) = input else {
            continue;
        };
        match source {
            Source::Field(field) if store_temperature(field) && !catalog::reads_plainly(law.owner, field) => {
                return Err(CompileDefect::UnwiredRead { law, field });
            }
            Source::Field(field) if paid_pump_work_field(field) => {
                pump_work_granted(law, field, place, context)?;
            }
            Source::TissueHeat(store) if law.owner != crate::Metabolism::CARD => {
                let local = match store {
                    StoreHeat::Core => "core_heat",
                    StoreHeat::OwnSite => "tissue_heat",
                };
                let field = LawName {
                    owner: crate::Metabolism::CARD,
                    local,
                };
                return Err(CompileDefect::UnwiredRead { law, field });
            }
            Source::TissueTemperature(read) => granted(law, read, place, context, places)?,
            Source::Field(name) => {
                if name.owner == crate::Receptor::CARD {
                    effect_granted(law, name, place, lenient, context, places)?;
                }
                for field in places.fields.iter().filter(|field| field.name == name) {
                    let landed = context.and_then(|context| place_of(place, context, places.anatomy));
                    check_granted(field.name, field.kernel, landed.map(Context::Site), places)?;
                    if let Some(site) = landed {
                        check_wired(field.name, field.kernel, Context::Site(site), places)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn pump_work_granted(
    law: LawName,
    field: LawName,
    place: Where,
    context: Option<Context>,
) -> Result<(), CompileDefect> {
    let unwired = CompileDefect::UnwiredRead { law, field };
    if law.owner != crate::Metabolism::CARD || place != Where::Here {
        return Err(unwired);
    }
    match context {
        None => Ok(()),
        Some(Context::Site(site)) if site.class() == Class::CapillaryBed => Ok(()),
        Some(_) => Err(unwired),
    }
}

fn effect_granted(
    law: LawName,
    field: LawName,
    place: Where,
    lenient: bool,
    context: Option<Context>,
    places: &Places,
) -> Result<(), CompileDefect> {
    let Some(row) = catalog::effect_read(law.owner) else {
        return Ok(());
    };
    let unwired = CompileDefect::UnwiredRead { law, field };
    if field.local != row.quantity || place != Where::Junction || lenient {
        return Err(unwired);
    }
    let site = match context {
        None => return Ok(()),
        Some(Context::Site(site)) => site,
        Some(_) => return Err(unwired),
    };
    match places.anatomy.in_set(row.sites).contains(&site) {
        true => Ok(()),
        false => Err(unwired),
    }
}

fn granted(
    law: LawName,
    read: StoreTemperature,
    place: Where,
    context: Option<Context>,
    places: &Places,
) -> Result<(), CompileDefect> {
    let schema = places.schema;
    let owner = crate::Metabolism::CARD;
    let projection = match read {
        StoreTemperature::OwnBed | StoreTemperature::OwnExit(_) => None,
        StoreTemperature::CarriageEnd(_) => Some(Projection::CarriageEnds),
        StoreTemperature::SkinThermoreceptor => Some(Projection::SkinThermoreceptor),
    };
    let Some(projection) = projection else {
        let field = LawName {
            owner,
            local: TISSUE_TEMPERATURE,
        };
        return match law.owner == owner {
            true => Ok(()),
            false => Err(CompileDefect::UnwiredRead { law, field }),
        };
    };
    let (arrow, wired) = catalog::projected(projection);
    let field = LawName {
        owner: arrow.from,
        local: wired.name,
    };
    let unwired = CompileDefect::UnwiredRead { law, field };
    if law.owner != arrow.to {
        return Err(unwired);
    }
    let Some(context) = context else {
        return Ok(());
    };
    match (projection, context) {
        (Projection::CarriageEnds, Context::Site(bed)) if carried_into(schema, bed).is_some() => Ok(()),
        (Projection::CarriageEnds, _) => Err(unwired),
        (Projection::SkinThermoreceptor, Context::Body) => {
            let landed = place_of(place, context, places.anatomy).ok_or(CompileDefect::NoSuchRead { law })?;
            match serves_skin(schema, landed) {
                true => Ok(()),
                false => Err(unwired),
            }
        }
        (Projection::SkinThermoreceptor, _) => Err(unwired),
    }
}

fn check_ends(
    law: LawName,
    kernel: &KernelData,
    contexts: &[Context],
    anatomy: &Anatomy,
) -> Result<(), CompileDefect> {
    let inputs = (kernel.code.iter())
        .filter_map(|op| match op {
            Op::Input(input) => Some(input),
            _ => None,
        })
        .chain(kernel.unreached.iter().map(|read| &read.input));
    for input in inputs {
        let &Input::Read(_, Where::DownIn(set)) = input else {
            continue;
        };
        let lands = |context: &Context| matches!(context, Context::Edge { to, .. } if anatomy.in_set(set).contains(to));
        if !contexts.iter().any(lands) {
            return Err(CompileDefect::EndOffSet { law });
        }
    }
    Ok(())
}

fn kernel_inputs(kernel: &KernelData) -> impl Iterator<Item = &Input> {
    (kernel.code.iter())
        .filter_map(|op| match op {
            Op::Input(input) => Some(input),
            _ => None,
        })
        .chain(kernel.unreached.iter().map(|read| &read.input))
}

fn check_landing(
    law: LawName,
    kernel: &KernelData,
    fields: &[ExplicitLaw],
    context: Context,
    anatomy: &Anatomy,
) -> Result<(), CompileDefect> {
    let inputs = kernel_inputs(kernel);
    for input in inputs {
        let Input::Read(Source::Field(name), place) = input else {
            continue;
        };
        let Some(field) = fields.iter().find(|field| field.name == *name) else {
            continue;
        };
        let landed = place_of(*place, context, anatomy);
        if !landed.is_some_and(|site| anatomy.in_set(field.set).contains(&site)) {
            let field = field.name;
            return Err(CompileDefect::UnemittedField { law, field });
        }
    }
    Ok(())
}

fn inside(anatomy: &Anatomy, set: Sites, context: Context) -> bool {
    matches!(context, Context::Site(site) if anatomy.in_set(set).contains(&site))
}

/// Every column of every fluid route, written here and not by a law: water reads the flow row, and each species a
/// reach carries reads the flow and both ends' amounts through one `Op::Upwind` program, less its reflection. A drain
/// does the same at its one pool. So a law states one flow, a species added to the schema needs no line in any
/// system crate, and each column is an ordinary instance the Jacobian and the witness already read.
fn fluid_columns(placement: &mut Placement, places: &Places) -> Result<(), CompileDefect> {
    let Places {
        rows,
        reaches,
        schema,
        fragments,
        held,
        ..
    } = *places;
    for fragment in fragments {
        for &family in fragment.families.iter().filter(|family| flows(**family, schema)) {
            let law = LawName {
                owner: fragment.owner,
                local: family.name(),
            };
            let class = (fragment.laws.iter())
                .find(|known| known.serves.local() == family.name())
                .map_or(RateClass::UNMOVED, |known| known.kernel.rate);
            for reach in reaches.of_family(family) {
                let kept = |species: &Species| fragment.kept_back.contains(&(family, *species));
                if let Some(&species) = reaches.stranded(reach).iter().find(|species| !kept(species)) {
                    return Err(CompileDefect::CargoStranded { law, species });
                }
                let flow = Address::Unknown(UnknownId::at(rows.declared(law, reach.context)));
                for species in reaches
                    .carried(reach)
                    .into_iter()
                    .filter(|species| !kept(species))
                {
                    let ends = reach.ends.map(|end| match end {
                        Terminal::Pool(pool) => Terminal::Pool(PoolRef { species, ..pool }),
                        other => other,
                    });
                    let one = Reach {
                        context: reach.context,
                        ends,
                    };
                    let target = Target::Column(ColumnId::at(placement.columns.len()));
                    placement.columns.push(column(law, &one, rows)?);
                    let amount = |end, species| -> Result<Address, CompileDefect> {
                        let pool = reach
                            .pool(end, species)
                            .ok_or(CompileDefect::NoSuchRead { law })?;
                        let row = rows.amount(pool).ok_or(left_out(law, pool))?;
                        Ok(Address::Unknown(UnknownId::at(row)))
                    };
                    let reflection = match (species != Species::Water, reach.context) {
                        (true, Context::Site(site)) => (fragment.reflections.iter())
                            .find(|known| known.0 == family && known.1 == species)
                            .map(|known| (known.2, site)),
                        _ => None,
                    };
                    let mut addresses = vec![flow];
                    if species != Species::Water {
                        addresses.extend([
                            amount(End::From, species)?,
                            amount(End::From, Species::Water)?,
                            amount(End::To, species)?,
                            amount(End::To, Species::Water)?,
                        ]);
                    }
                    if let Some((key, site)) = reflection {
                        addresses.push(Address::Parameter(key, Binding::Site(site)));
                    }
                    let end = |end, held| Source::Amount(family, end, held);
                    let ends = [
                        end(End::From, species),
                        end(End::From, Species::Water),
                        end(End::To, species),
                        end(End::To, Species::Water),
                    ];
                    let ops = carried_ops(
                        Source::Flow(family),
                        ends,
                        species,
                        reflection.map(|(key, _)| key),
                    );
                    let program = fluid_program(placement, law, ops, class, species.dimension());
                    placement.instances.push(Placed {
                        program,
                        context: reach.context,
                        target,
                        addresses,
                    });
                }
            }
        }
    }
    for boundary in schema.boundaries.iter().filter(|boundary| boundary.drains) {
        let law = LawName {
            owner: route_owner(schema, held, boundary.name),
            local: boundary.name,
        };
        let flow = Address::Unknown(UnknownId::at(rows.declared(law, Context::Body)));
        let spaces = (reaches.pools.iter())
            .filter(|pool| pool.site == boundary.pool.site && pool.space == boundary.pool.space);
        for pool in spaces {
            let target = Target::Column(ColumnId::at(placement.columns.len()));
            let row = rows.amount(*pool).ok_or(left_out(law, *pool))?;
            let water = rows.amount(boundary.pool).ok_or(left_out(law, boundary.pool))?;
            placement.columns.push(Column {
                terms: vec![(RowId::at(row), -1)],
                origin: law,
                context: Context::Body,
                receipt: Some(Receipt {
                    boundary: boundary.name,
                    coefficient: 1,
                }),
                reference_count: NonZeroU32::MIN,
            });
            let (amount, solvent) = (
                Address::Unknown(UnknownId::at(row)),
                Address::Unknown(UnknownId::at(water)),
            );
            let addresses = if pool.species == Species::Water {
                vec![flow]
            } else {
                vec![flow, amount, solvent, amount, solvent]
            };
            let held = Source::RoutePool(boundary.name, pool.species);
            let solvent_read = Source::RoutePool(boundary.name, Species::Water);
            let ops = carried_ops(
                Source::Field(law),
                [held, solvent_read, held, solvent_read],
                pool.species,
                None,
            );
            let program = fluid_program(placement, law, ops, RateClass::UNMOVED, pool.species.dimension());
            placement.instances.push(Placed {
                program,
                context: Context::Body,
                target,
                addresses,
            });
        }
    }
    Ok(())
}

fn paid_pump_columns(placement: &mut Placement, places: &Places) -> Result<(), CompileDefect> {
    let Places {
        rows,
        reaches,
        fragments,
        ..
    } = *places;
    let family = Family::Heat(HeatRoute::PaidPumps);
    for fragment in fragments {
        if !fragment.families.contains(&family) {
            continue;
        }
        let law = LawName {
            owner: fragment.owner,
            local: family.name(),
        };
        let class = (fragment.laws.iter())
            .find(|known| known.serves.local() == family.name())
            .map_or(RateClass::UNMOVED, |known| known.kernel.rate);
        let ops = vec![Op::Input(Input::Read(Source::Flow(family), Where::Here))];
        let program = fluid_program(
            placement,
            law,
            ops,
            class,
            crate::quantity::dimension::<crate::Rate<crate::Energy>>(),
        );
        for reach in reaches.of_family(family) {
            let target = Target::Column(ColumnId::at(placement.columns.len()));
            placement.columns.push(column(law, reach, rows)?);
            let row = Address::Unknown(UnknownId::at(rows.declared(law, reach.context)));
            placement.instances.push(Placed {
                program,
                context: reach.context,
                target,
                addresses: vec![row],
            });
        }
    }
    Ok(())
}

fn carried_ops(
    flow: Source,
    ends: [Source; 4],
    species: Species,
    reflection: Option<ParameterKey>,
) -> Vec<Op> {
    let read = |source| Op::Input(Input::Read(source, Where::Here));
    if species == Species::Water {
        return vec![read(flow)];
    }
    let mut ops = vec![read(flow)];
    ops.extend(ends.map(read));
    ops.push(Op::Upwind([0, 1, 2, 3, 4]));
    if let Some(key) = reflection {
        ops.push(Op::Input(Input::SiteParameter(key)));
        ops.push(Op::Scale([5, 6]));
        ops.push(Op::Subtract([5, 7]));
    }
    ops
}

fn fluid_program(
    placement: &mut Placement,
    law: LawName,
    ops: Vec<Op>,
    rate: RateClass,
    dimension: String,
) -> ProgramId {
    let known = (placement.programs.iter()).find(|program| program.law == law && program.code.ops == ops);
    if let Some(program) = known {
        return program.id;
    }
    let id = ProgramId::at(placement.programs.len());
    placement.programs.push(Program {
        id,
        law,
        code: Code {
            ops,
            dimension,
            predicate: Predicate::EveryMode,
            rate,
            validity: Vec::new(),
            defines: false,
            origins: Vec::new(),
            judged: Vec::new(),
        },
    });
    id
}

fn column(law: LawName, reach: &Reach, rows: &Rows) -> Result<Column, CompileDefect> {
    let mut terms = Vec::new();
    let mut receipt = None;
    match reach.ends {
        [Terminal::Pool(from), Terminal::Pool(to)] if from != to => {
            for (pool, coefficient) in [(from, -1), (to, 1)] {
                let row = rows.amount(pool).ok_or(left_out(law, pool))?;
                terms.push((RowId::at(row), coefficient));
            }
            terms.sort_unstable();
        }
        [Terminal::Exterior(boundary), Terminal::Pool(to)] => {
            let row = rows.amount(to).ok_or(left_out(law, to))?;
            terms.push((RowId::at(row), 1));
            receipt = Some(Receipt {
                boundary,
                coefficient: -1,
            });
        }
        _ => {}
    }
    Ok(Column {
        terms,
        origin: law,
        context: reach.context,
        receipt,
        reference_count: NonZeroU32::MIN,
    })
}

fn reaction_columns(
    law: LawName,
    reaction: &ReactionDeclaration,
    places: &Places,
) -> Result<Vec<(SiteId, Column)>, CompileDefect> {
    let Places {
        rows,
        reaches,
        anatomy,
        schema,
        ..
    } = *places;
    let overflow = CompileDefect::ConservationOverflow { law: Some(law) };
    let left = left_over(reaction, Balanced::Energy, &schema.energy).ok_or(overflow)?;
    let mut columns = Vec::new();
    for site in anatomy.in_set(reaction.set) {
        let pools: Vec<(PoolRef, i64)> = (reaction.terms.iter())
            .map(|term| {
                let (space, species) = (term.space, term.species);
                (PoolRef { site, space, species }, term.change)
            })
            .collect();
        if !pools.iter().all(|&(pool, _)| reaches.held(Some(pool))) {
            continue;
        }
        let mut terms = Vec::with_capacity(pools.len() + 1);
        for (pool, count) in pools {
            terms.push((RowId::at(rows.amount(pool).ok_or(left_out(law, pool))?), count));
        }
        if let Some(space) = reaction.energy {
            let species = Species::Energy;
            let store = PoolRef { site, space, species };
            if !reaches.held(Some(store)) {
                return Err(CompileDefect::ReactionEndpoint { law, site, space });
            }
            if left != 0 {
                terms.push((RowId::at(rows.amount(store).ok_or(left_out(law, store))?), -left));
            }
        }
        terms.sort_unstable();
        let column = Column {
            terms,
            origin: law,
            context: Context::Site(site),
            receipt: None,
            reference_count: reaction.reference_count,
        };
        columns.push((site, column));
    }
    if columns.is_empty() {
        return Err(CompileDefect::ReactionNowhere { law });
    }
    Ok(columns)
}

fn exterior(law: LawName, water: &RouteBoundary, rows: &Rows) -> Result<Column, CompileDefect> {
    let row = rows.amount(water.pool).ok_or(left_out(law, water.pool))?;
    let coefficient = match water.direction {
        BoundaryDirection::IntoBody => 1,
        BoundaryDirection::OutOfBody => -1,
    };
    Ok(Column {
        terms: vec![(RowId::at(row), coefficient)],
        origin: law,
        context: Context::Body,
        receipt: Some(Receipt {
            boundary: water.name,
            coefficient: -coefficient,
        }),
        reference_count: NonZeroU32::MIN,
    })
}

fn left_out(law: LawName, pool: PoolRef) -> CompileDefect {
    CompileDefect::LeftOutTouched {
        law,
        site: pool.site,
        space: pool.space,
    }
}

fn code(fragment: &FragmentData, kernel: &KernelData) -> Code {
    let KernelData {
        id,
        code,
        accepts_no_nerve: _,
        fields: _,
        unreached: _,
        dimension,
        modes,
        rate,
        defines,
        placing: _,
        origins,
        judged,
    } = kernel;
    let mut validity: Vec<_> = (fragment.validity.iter())
        .filter(|(kernel, _)| kernel == id)
        .map(|&(_, range)| range)
        .collect();
    validity.sort_unstable();
    Code {
        ops: code.clone(),
        dimension: dimension.clone(),
        predicate: predicate(fragment, *modes),
        rate: *rate,
        validity,
        defines: *defines,
        origins: origins.clone(),
        judged: judged.clone(),
    }
}

fn place_of(place: Where, context: Context, anatomy: &Anatomy) -> Option<SiteId> {
    let ends = match context {
        Context::Edge { from, to } => Some((from, to)),
        _ => None,
    };
    let here = match context {
        Context::Site(site) => Some(site),
        _ => None,
    };
    match place {
        Where::Here => here,
        Where::Up => ends.map(|end| end.0),
        Where::Down | Where::DownIn(_) => ends.map(|end| end.1),
        Where::Junction => anatomy.junction(here.or(ends.map(|end| end.1))?),
        Where::Drain => anatomy.drain(here?),
        Where::Mark(landmark) | Where::MarkOn(_, landmark) => anatomy.landmark(landmark).map(|mark| mark.0),
        Where::Sensor(landmark) => anatomy.landmark(landmark).map(|mark| mark.1),
    }
}

fn store_read(
    schema: &Schema,
    read: StoreTemperature,
    context: Context,
    landed: Option<SiteId>,
) -> Option<SiteId> {
    let bed = match context {
        Context::Site(site) if site.class() == Class::CapillaryBed => Some(site),
        _ => None,
    };
    match read {
        StoreTemperature::OwnBed => store_above(schema, bed?),
        StoreTemperature::OwnExit(route) => {
            let exit = schema.boundaries.iter().find(|boundary| boundary.name == route)?;
            let PoolRef { site, space, species } = exit.pool;
            (space == Space::Thermal && species == Species::Energy && holds_heat(schema, site))
                .then_some(site)
        }
        StoreTemperature::CarriageEnd(end) => {
            let store = carried_into(schema, bed?)?;
            match end {
                End::From => core_store(schema),
                End::To => core_store(schema).and(Some(store)),
            }
        }
        StoreTemperature::SkinThermoreceptor => landed.filter(|&site| serves_skin(schema, site)),
    }
}
fn serves_skin(schema: &Schema, store: SiteId) -> bool {
    let anatomy = &schema.anatomy;
    let skin = |bed: &&SiteId| anatomy.tissue(**bed) == Some(crate::Tissue::Skin);
    let beds = anatomy.in_set(Sites::Class(Class::CapillaryBed));
    holds_heat(schema, store)
        && beds
            .iter()
            .filter(skin)
            .any(|&bed| store_above(schema, bed) == Some(store))
}

fn addresses(
    law: LawName,
    route: Option<Family>,
    kernel: &KernelData,
    context: Context,
    places: &Places,
    check: impl Fn(Address) -> Result<(), CompileDefect>,
) -> Result<Vec<Address>, CompileDefect> {
    let Places {
        rows,
        reaches,
        chance,
        anatomy,
        schema,
        fragments,
        held,
        readers: _,
        fields: _,
    } = *places;
    let inputs = kernel
        .code
        .iter()
        .enumerate()
        .filter_map(|(op, code)| match code {
            Op::Input(input) => Some((op, *input)),
            _ => None,
        });
    let site = |end, from, to| if end == End::From { from } else { to };
    let unknown = |row: usize| Address::Unknown(UnknownId::at(row));
    let read = |source: Source,
                place: Where,
                accepts_no_nerve: bool,
                expects: Option<&str>,
                reader: LawName|
     -> Result<Address, CompileDefect> {
        let checked = |field: LawName, row: usize| match expects {
            Some(expected) if rows.rows[row].dimension != expected => {
                Err(CompileDefect::FieldDimension { law, field })
            }
            _ => Ok(unknown(row)),
        };
        let landed = place_of(place, context, anatomy);
        if let Where::MarkOn(set, _) = place
            && !landed.is_some_and(|site| anatomy.in_set(set).contains(&site))
        {
            return Err(CompileDefect::NoSuchRead { law });
        }
        if let Where::DownIn(set) = place
            && landed.is_none_or(|site| !anatomy.in_set(set).contains(&site))
        {
            return Ok(Address::Gauge);
        }
        let at = landed.map_or(context, Context::Site);
        Ok(match source {
            Source::Field(field) if place == Where::Junction => {
                let (Context::Site(site) | Context::Edge { to: site, .. }) = context else {
                    return Err(CompileDefect::NoSuchRead { law });
                };
                match landed {
                    Some(junction) => {
                        let granted = field.owner == crate::Receptor::CARD
                            && catalog::effect_read(reader.owner).is_some();
                        let row = match granted {
                            true => rows.exactly(field, at),
                            false => rows.defined(field, at),
                        };
                        checked(field, row.ok_or(CompileDefect::NoReceptor { law, junction })?)?
                    }
                    None if !anatomy.unsupplied(site) => return Err(CompileDefect::NoSupply { law, site }),
                    None if !accepts_no_nerve => {
                        return Err(CompileDefect::UnsuppliedRead { law, site });
                    }
                    None => Address::Gauge,
                }
            }
            Source::Field(field) => {
                let row = match field.local {
                    CORE_TEMPERATURE if store_temperature(field) => rows.exactly(field, Context::Body),
                    TISSUE_TEMPERATURE if store_temperature(field) => rows.exactly(field, at),
                    PAID_PUMP_WORK if paid_pump_work_field(field) => rows.exactly(field, at),
                    _ => rows.defined(field, at),
                };
                checked(
                    field,
                    row.ok_or(CompileDefect::UnemittedField { law: reader, field })?,
                )?
            }
            Source::TissueHeat(store) => {
                let site = match (store, context) {
                    (StoreHeat::Core, _) => core_store(schema),
                    (StoreHeat::OwnSite, Context::Site(site)) => {
                        Some(site).filter(|&site| holds_heat(schema, site))
                    }
                    (StoreHeat::OwnSite, _) => None,
                };
                let site = site.ok_or(CompileDefect::NoSuchRead { law })?;
                let pool = PoolRef {
                    site,
                    space: Space::Thermal,
                    species: Species::Energy,
                };
                unknown(rows.amount(pool).ok_or(left_out(law, pool))?)
            }
            Source::TissueTemperature(read) => {
                let store =
                    store_read(schema, read, context, landed).ok_or(CompileDefect::NoSuchRead { law })?;
                let (field, at) = temperature_at(schema, store);
                let row = rows.exactly(field, at);
                checked(
                    field,
                    row.ok_or(CompileDefect::UnemittedField { law: reader, field })?,
                )?
            }
            Source::Flow(family) => {
                let flow = LawName {
                    owner: law.owner,
                    local: family.name(),
                };
                unknown(
                    rows.slot(flow, context)
                        .ok_or(CompileDefect::NoSuchRead { law })?,
                )
            }
            Source::Amount(..) if place == Where::Junction => return Err(CompileDefect::NoSuchRead { law }),
            Source::Amount(family, end, species) => {
                let reach = reaches.reach(family, context);
                let reach = reach.ok_or(CompileDefect::NoSuchRead { law })?;
                let pool = reach
                    .pool(end, species)
                    .ok_or(CompileDefect::NoSuchRead { law })?;
                unknown(rows.amount(pool).ok_or(left_out(law, pool))?)
            }
            Source::Pool(species) => {
                let site = landed.ok_or(CompileDefect::NoSuchRead { law })?;
                let pool = PoolRef {
                    species,
                    ..flowing(site)
                };
                unknown(rows.amount(pool).ok_or(left_out(law, pool))?)
            }
            Source::RoutePool(route, species) => {
                let boundary = (schema.boundaries.iter()).find(|known| known.name == route);
                let base = match boundary {
                    Some(boundary) => Some(boundary.pool),
                    None => (reaches.of_family(Family::Dissipation).first())
                        .and_then(|reach| reach.pool(End::From, species)),
                };
                let pool = base.ok_or(CompileDefect::NoSuchRead { law })?;
                let pool = PoolRef { species, ..pool };
                unknown(rows.amount(pool).ok_or(left_out(law, pool))?)
            }
            Source::Reacting(reaction, species) => {
                let site = landed.ok_or(CompileDefect::NoSuchRead { law })?;
                let term = (fragments.iter())
                    .filter(|fragment| fragment.owner == law.owner)
                    .flat_map(|fragment| &fragment.reactions)
                    .filter(|declared| declared.name == reaction)
                    .flat_map(|declared| &declared.terms)
                    .find(|term| term.species == species)
                    .ok_or(CompileDefect::NoSuchRead { law })?;
                let pool = PoolRef {
                    site,
                    space: term.space,
                    species,
                };
                if !reaches.held(Some(pool)) {
                    return Err(CompileDefect::NoSuchRead { law });
                }
                unknown(rows.amount(pool).ok_or(left_out(law, pool))?)
            }
            Source::Drive(route) => {
                if route_owner(schema, held, route) != law.owner {
                    return Err(CompileDefect::DriveOfAnotherRoute { law, route });
                }
                Address::Boundary(route)
            }
            Source::Extravascular => {
                let site = landed.ok_or(CompileDefect::NoSuchRead { law })?;
                match anatomy.encloser(site) {
                    None => Address::Gauge,
                    Some((space, Compliance::Held { card })) => {
                        let pressure = LawName {
                            owner: card,
                            local: ENCLOSURE_PRESSURE,
                        };
                        unknown(rows.declared(pressure, Context::Site(space)))
                    }
                    Some((space, _)) => return Err(CompileDefect::NoEnclosurePressure { law, space }),
                }
            }
            Source::Lasting(input) => Address::Lasting(input),
        })
    };
    let resolve = |input: Input,
                   accepts: bool,
                   expects: Option<&str>,
                   reader: LawName|
     -> Result<Address, CompileDefect> {
        let address = match (input, context) {
            (Input::Memory(local) | Input::Algebraic(local), _) => {
                let slot = LawName {
                    owner: law.owner,
                    local,
                };
                unknown(
                    rows.slot(slot, context)
                        .ok_or(CompileDefect::NoSuchRead { law })?,
                )
            }
            (Input::Read(source, place), _) => read(source, place, accepts, expects, reader)?,
            (Input::Height(place), _) => {
                let site = place_of(place, context, anatomy).ok_or(CompileDefect::NoSuchRead { law })?;
                Address::Height(anatomy.axial(site).to_bits())
            }
            (Input::EdgeFlow, Context::Edge { from, to }) if route.is_some_and(Family::vascular) => {
                let (family, owner) = if anatomy.is_valve((from, to)) {
                    (Family::Valves, law.owner)
                } else if sinusoidal(anatomy, (from, to)) {
                    (Family::Sinusoids, crate::Hepatic::CARD)
                } else {
                    (Family::Circulation, law.owner)
                };
                let flow = LawName {
                    owner,
                    local: family.name(),
                };
                unknown(
                    rows.slot(flow, context)
                        .ok_or(CompileDefect::NoSuchRead { law })?,
                )
            }
            (Input::BedInflow, Context::Site(bed)) if law.owner == crate::Cardiovascular::CARD => {
                let into: Vec<(SiteId, SiteId)> = (anatomy.vascular()).filter(|edge| edge.1 == bed).collect();
                let [(from, to)] = into[..] else {
                    return Err(CompileDefect::NoSuchRead { law });
                };
                if !anatomy.is_valve((from, to)) && sinusoidal(anatomy, (from, to)) {
                    return Err(CompileDefect::NoSuchRead { law });
                }
                let family = match anatomy.is_valve((from, to)) {
                    true => Family::Valves,
                    false => Family::Circulation,
                };
                let flow = Slot {
                    law: LawName {
                        owner: law.owner,
                        local: family.name(),
                    },
                    at: Context::Edge { from, to },
                };
                let kind = match family {
                    Family::Valves => RowKind::Memory(flow),
                    _ => RowKind::Algebraic(flow),
                };
                unknown((rows.inflow_row(flow, kind)).ok_or(CompileDefect::NoSuchRead { law })?)
            }
            (Input::Inflow, Context::Edge { from, .. }) => {
                let into: Vec<(SiteId, SiteId)> = (anatomy.edges(Network::Urinary))
                    .filter(|edge| edge.1 == from)
                    .collect();
                let [edge] = into[..] else {
                    return Err(CompileDefect::NoSuchRead { law });
                };
                let family = if edge.0.class() == Class::CapillaryBed {
                    Family::Filtration
                } else {
                    Family::Tubular
                };
                let flow = LawName {
                    owner: law.owner,
                    local: family.name(),
                };
                let at = Context::Edge {
                    from: edge.0,
                    to: edge.1,
                };
                unknown(rows.slot(flow, at).ok_or(CompileDefect::NoSuchRead { law })?)
            }
            (Input::Draw(local), _) => Address::Draw(chance.stream(LawName {
                owner: law.owner,
                local,
            })),
            (Input::Forcing(local), _) => Address::Forcing(chance.forcing(LawName {
                owner: law.owner,
                local,
            })),
            (Input::Parameter(key), _) => Address::Parameter(key, Binding::Body),
            (Input::SiteParameter(key), Context::Site(at)) => Address::Parameter(key, Binding::Site(at)),
            (Input::EdgeParameter(key), Context::Edge { from, to }) => {
                Address::Parameter(key, Binding::Edge { from, to })
            }
            (Input::EndParameter(key, end), Context::Edge { from, to }) => {
                Address::Parameter(key, Binding::Site(site(end, from, to)))
            }
            (
                Input::SiteParameter(_)
                | Input::EdgeParameter(_)
                | Input::EndParameter(..)
                | Input::Inflow
                | Input::EdgeFlow
                | Input::BedInflow,
                _,
            ) => return Err(CompileDefect::NoSuchRead { law }),
        };
        check(address)?;
        Ok(address)
    };
    for read in &kernel.unreached {
        resolve(
            read.input,
            read.accepts_no_nerve,
            read.expects.as_deref(),
            read.origin.unwrap_or(law),
        )?;
    }
    let expects =
        |op: usize| (kernel.fields.iter().find(|read| read.at == op)).map(|read| read.expects.as_str());
    let reader =
        |op: usize| (kernel.origins.iter().find(|&&(at, _)| at == op)).map_or(law, |&(_, origin)| origin);
    inputs
        .map(|(op, input)| {
            resolve(
                input,
                kernel.accepts_no_nerve.contains(&op),
                expects(op),
                reader(op),
            )
        })
        .collect()
}

fn holder(schema: &Schema, held: &[HeldCard], pool: PoolRef) -> Result<Option<&'static str>, CompileDefect> {
    let enclosure = match schema.anatomy.compliance(pool.site) {
        Some(Compliance::Held { card }) if held.iter().any(|known| known.card == card) => Some(card),
        _ => None,
    };
    let named = |card: &&HeldCard| card.pools.iter().any(|hold| names(hold, schema, &pool));
    let declared = (held.iter())
        .filter(|card| card.holds.contains(&pool.space) || named(card))
        .map(|card| card.card);
    let mut cards = enclosure.into_iter().chain(declared);
    let first = cards.next();
    match (first, cards.find(|&card| Some(card) != first)) {
        (Some(first), Some(second)) => Err(CompileDefect::PoolHeldTwice {
            cards: [first, second],
            site: pool.site,
            space: pool.space,
            species: pool.species,
        }),
        _ => Ok(first),
    }
}

fn names(hold: &HeldSpecies, schema: &Schema, pool: &PoolRef) -> bool {
    hold.space == pool.space
        && hold.species == pool.species
        && schema.anatomy.in_set(hold.sites).contains(&pool.site)
}

fn check_holds(rows: &Rows, schema: &Schema, held: &[HeldCard]) -> Result<(), CompileDefect> {
    let claims = (held.iter()).flat_map(|card| card.holds.iter().map(|&space| (card.card, space)));
    for (card, space) in claims {
        if !rows.amounts.iter().any(|pool| pool.space == space) {
            return Err(CompileDefect::HeldNothing {
                card,
                space,
                species: None,
            });
        }
    }
    let species = (held.iter()).flat_map(|card| card.pools.iter().map(|hold| (card.card, hold)));
    for (card, hold) in species {
        if !rows.amounts.iter().any(|pool| names(hold, schema, pool)) {
            return Err(CompileDefect::HeldNothing {
                card,
                space: hold.space,
                species: Some(hold.species),
            });
        }
    }
    let stood_in = |card: &&'static str| held.iter().any(|known| known.card == *card);
    for (site, card) in (schema.anatomy.held_enclosures()).filter(|(_, card)| stood_in(card)) {
        if !rows.amounts.iter().any(|pool| pool.site == site) {
            return Err(CompileDefect::HeldNothing {
                card,
                space: Space::Fluid,
                species: None,
            });
        }
    }
    Ok(())
}

fn check_orphans(
    rows: &Rows,
    columns: &[Column],
    schema: &Schema,
    held: &[HeldCard],
) -> Result<(), CompileDefect> {
    let mut moved = vec![false; rows.amounts.len()];
    for &(row, _) in columns.iter().flat_map(|column| &column.terms) {
        moved[row.index()] = true;
    }
    for (pool, moved) in rows.amounts.iter().zip(moved) {
        let (site, space) = (pool.site, pool.space);
        match (holder(schema, held, *pool)?, moved) {
            (Some(card), true) => return Err(CompileDefect::HeldPoolMoved { card, site, space }),
            (None, false) => return Err(CompileDefect::OrphanPool { site, space }),
            _ => {}
        }
    }
    Ok(())
}

struct PlacedSet {
    row: RowId,
    variable: Slot,
    leaves: &'static str,
    law: LawName,
    code: Code,
    addresses: Vec<Address>,
}

struct Setters(Vec<PlacedSet>);
impl Setters {
    fn place(places: &Places) -> Result<Self, CompileDefect> {
        let mut placed = Vec::new();
        let (rows, held) = (places.rows, places.held);
        let held_slot = |field: LawName| {
            let held = places
                .fragments
                .iter()
                .any(|f| f.owner == field.owner && f.holds_slot(field.local));
            held.then_some(field.owner)
        };
        for fragment in places.fragments {
            let owner = fragment.owner;
            let named = |local| LawName { owner, local };
            for (variable, from, &(local, ref kernel)) in fragment.firing_sets() {
                let mode = &fragment.modes[variable];
                let leaves = mode.values[from];
                let mode_law = named(mode.name);
                let law = named(local);
                let slot = law.into();
                let row = RowId::at(places.rows.declared(law, Context::Body));
                if !places.rows.latched.contains(&row) {
                    return Err(CompileDefect::UnclaimedLaw { law });
                }
                if fragment.holds_slot(local) {
                    return Err(CompileDefect::HeldLatchTarget { slot });
                }
                let source = Selector::Only {
                    variable,
                    value: from,
                };
                if kernel.modes != Selector::Every && kernel.modes != source {
                    return Err(CompileDefect::GuardOutsideMode {
                        variable: mode_law,
                        leaves,
                    });
                }
                if kernel.placing.is_some() {
                    return Err(CompileDefect::TermOffSite { law });
                }
                let contexts = places_of(places.anatomy, places.reaches, places.schema, owner, mode.over);
                check_rights(law, kernel, places)?;
                check_ends(law, kernel, &contexts, places.anatomy)?;
                let expanded = written(law, kernel, places.fields)?;
                let value = expanded.as_ref().unwrap_or(kernel);
                let reads: Vec<_> = value.code.iter().filter_map(op_input).filter_map(read).collect();
                if unscaled(&reads) {
                    return Err(CompileDefect::UnscaledInput { law });
                }
                let volume = value.code.iter().any(|op| matches!(op, Op::Volume(_)));
                if volume && places.schema.partial_volume.is_none() {
                    return Err(CompileDefect::MissingPartialVolume { law });
                }
                for input in kernel_inputs(kernel) {
                    if let Input::Read(Source::Field(field), _) = input
                        && let Some(card) = held_slot(*field)
                    {
                        return Err(CompileDefect::HeldLatchRead { law, card });
                    }
                }
                let check = |address| {
                    let card = match address {
                        Address::Unknown(id) if id.index() == row.index() => {
                            return Err(CompileDefect::SelfReadingLatch { slot });
                        }
                        Address::Unknown(id) => match rows.rows[id.index()].kind {
                            RowKind::Amount { .. } => holder(places.schema, held, rows.amounts[id.index()])?,
                            RowKind::Algebraic(slot) | RowKind::Memory(slot) => held_slot(slot.law),
                        },
                        Address::Boundary(name) => {
                            held.iter().find(|h| h.supplies.contains(&name)).map(|h| h.card)
                        }
                        _ => None,
                    };
                    match card {
                        Some(card) => Err(CompileDefect::HeldLatchRead { law, card }),
                        None => Ok(()),
                    }
                };
                let route = match mode.over {
                    Over::Route(family) => Some(family),
                    _ => None,
                };
                for at in contexts {
                    check_landing(law, kernel, places.fields, at, places.anatomy)?;
                    check_granted(law, kernel, Some(at), places)?;
                    check_wired(law, kernel, at, places)?;
                    let variable = Slot { law: mode_law, at };
                    placed.push(PlacedSet {
                        row,
                        variable,
                        leaves,
                        law,
                        code: code(fragment, value),
                        addresses: addresses(law, route, value, at, places, check)?,
                    });
                }
            }
        }
        placed.sort_by_key(|s| (s.row, s.variable, s.leaves));
        for pair in placed.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if a.row == b.row && (a.variable != b.variable || a.leaves == b.leaves) {
                return Err(CompileDefect::ConcurrentLatch { slot: a.law.into() });
            }
        }
        Ok(Self(placed))
    }

    fn indices(&self, variable: Slot, leaves: &str, sets: &[SetDeclaration]) -> Vec<usize> {
        let mut indices = Vec::new();
        for (i, set) in self.0.iter().enumerate() {
            let on_guard = set.variable == variable && set.leaves == leaves;
            if on_guard && sets.iter().any(|(local, _)| *local == set.law.local) {
                indices.push(i);
            }
        }
        indices
    }
}

fn guards(
    fragments: &[FragmentData],
    places: &Places,
    modes: &[ModeLayout],
    setters: &Setters,
) -> Result<Vec<(GuardLayout, Vec<Address>)>, CompileDefect> {
    let Places {
        rows,
        reaches,
        anatomy,
        schema,
        fields,
        ..
    } = *places;
    let mut guards = Vec::new();
    for fragment in fragments {
        for guard in &fragment.guards {
            let GuardDeclaration {
                zero,
                crossing,
                variable,
                leaves,
                enters,
                resets,
                sets,
            } = guard;
            let mode = &fragment.modes[*variable];
            let law = LawName {
                owner: fragment.owner,
                local: mode.name,
            };
            let route = match mode.over {
                Over::Route(family) => Some(family),
                _ => None,
            };
            let sorted = |index: usize| {
                let mut values = mode.values.clone();
                values.sort_unstable();
                values.partition_point(|known| *known < mode.values[index])
            };
            let positive = |local: &&str| {
                let slot = fragment.slots.iter().find(|slot| slot.name == *local);
                slot.is_some_and(|slot| slot.set == AdmissibleSet::Positive)
            };
            if resets.as_ref().is_some_and(positive) {
                return Err(CompileDefect::ResetOutsideSet { law });
            }
            let written = written(law, zero, fields)?;
            let program = written.as_ref().unwrap_or(zero);
            let contexts = places_of(anatomy, reaches, schema, fragment.owner, mode.over);
            check_rights(law, zero, places)?;
            check_ends(law, zero, &contexts, anatomy)?;
            for at in contexts {
                check_landing(law, zero, fields, at, anatomy)?;
                let reset = resets.map(|local| {
                    let owner = fragment.owner;
                    let row = rows.slot(LawName { owner, local }, at).map(RowId::at);
                    row.ok_or(CompileDefect::NoSuchRead { law })
                });
                let reset = reset.transpose()?;
                let variable = Slot { law, at };
                let layout = GuardLayout {
                    sets: setters.indices(variable, mode.values[*leaves], sets),
                    variable: modes.partition_point(|mode| mode.variable < variable),
                    leaves: sorted(*leaves),
                    enters: sorted(*enters),
                    crossing: *crossing,
                    code: code(fragment, program),
                    inputs: Vec::new(),
                    resets: reset,
                };
                check_granted(law, zero, Some(at), places)?;
                guards.push((layout, addresses(law, route, program, at, places, |_| Ok(()))?));
                check_wired(law, zero, at, places)?;
            }
        }
    }
    Ok(guards)
}

fn rhythms(
    fragments: &[FragmentData],
    rows: &[Row],
    guards: &[GuardLayout],
) -> Result<Vec<RowId>, CompileDefect> {
    let mut rhythms = Vec::new();
    for fragment in fragments {
        for (declared, &local) in fragment.rhythms.iter().enumerate() {
            let phase = LawName {
                owner: fragment.owner,
                local,
            };
            if fragment.rhythms[..declared].contains(&local) {
                return Err(CompileDefect::RhythmTwice { phase });
            }
            if fragment.hazards.iter().any(|hazard| hazard.integral == local) {
                return Err(CompileDefect::HazardRhythm { phase });
            }
            let at: Vec<RowId> = (rows.iter().enumerate())
                .filter(|(_, row)| matches!(row.kind, RowKind::Memory(slot) if slot.law == phase))
                .map(|(row, _)| RowId::at(row))
                .collect();
            let reset = |row: &RowId| guards.iter().any(|guard| guard.resets == Some(*row));
            if at.is_empty() || !at.iter().all(reset) {
                return Err(CompileDefect::UnresetRhythm { phase });
            }
            rhythms.extend(at);
        }
    }
    rhythms.sort_unstable();
    Ok(rhythms)
}

type BoundLaws = (Vec<ParameterSlot>, Vec<Instance>, Vec<GuardLayout>, Vec<Setter>);
fn bind(
    placed: Vec<Placed>,
    guards: Vec<(GuardLayout, Vec<Address>)>,
    setters: Setters,
    forced: &[(ParameterKey, Binding)],
    declarations: &[&ParameterDeclaration],
) -> BoundLaws {
    let mut wanted: Vec<(ParameterKey, Binding)> = (placed.iter().map(|placed| &placed.addresses))
        .chain(guards.iter().map(|guard| &guard.1))
        .chain(setters.0.iter().map(|set| &set.addresses))
        .flatten()
        .filter_map(|address| match *address {
            Address::Parameter(key, binding) => Some((key, binding)),
            Address::Unknown(_)
            | Address::Boundary(_)
            | Address::Draw(_)
            | Address::Forcing(_)
            | Address::Gauge
            | Address::Height(_)
            | Address::Lasting(_) => None,
        })
        .chain(forced.iter().copied())
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let parameters = (wanted.iter())
        .map(|&(key, binding)| {
            let ParameterDeclaration {
                key: _,
                context,
                dimension,
                set,
            } = declarations[declarations.partition_point(|declared| declared.key < key)];
            ParameterSlot {
                key,
                binding,
                default: match context {
                    ParameterContext::Body => None,
                    ParameterContext::Site(Sites::Class(class)) => Some(Binding::Class(*class)),
                    ParameterContext::Site(Sites::Urinary) => Some(Binding::Network(Network::Urinary)),
                    ParameterContext::Site(Sites::Alimentary) => Some(Binding::Network(Network::Gut)),
                    ParameterContext::Site(Sites::Airway) => Some(Binding::Network(Network::Airway)),
                    ParameterContext::Site(Sites::Tissue(_) | Sites::Besides(_)) => {
                        Some(Binding::Class(Class::CapillaryBed))
                    }
                    ParameterContext::Site(Sites::Speciated) => Some(Binding::Network(Network::Vascular)),
                    ParameterContext::Site(Sites::Blood | Sites::Veins) => {
                        Some(Binding::Network(Network::Vascular))
                    }
                    ParameterContext::Site(Sites::CollapsibleBeds) => {
                        Some(Binding::Network(Network::Vascular))
                    }
                    ParameterContext::Site(Sites::Contracting) => {
                        Some(Binding::Network(Network::Vascular))
                    }
                    ParameterContext::Edge(network) => Some(Binding::Network(*network)),
                },
                admissible: *set,
                dimension: dimension.clone(),
            }
        })
        .collect();
    let resolve = |address: &Address| match *address {
        Address::Parameter(key, binding) => Bound::Parameter(ParameterId::at(
            wanted.partition_point(|entry| *entry < (key, binding)),
        )),
        Address::Unknown(unknown) => Bound::Unknown(unknown),
        Address::Boundary(boundary) => Bound::Boundary(boundary),
        Address::Draw(stream) => Bound::Draw(stream),
        Address::Forcing(forcing) => Bound::Forcing(forcing),
        Address::Gauge => Bound::Gauge,
        Address::Height(axial) => Bound::Height(axial),
        Address::Lasting(input) => Bound::Lasting(input),
    };
    let instances = (placed.into_iter())
        .map(|placed| {
            let inputs: Vec<Bound> = placed.addresses.iter().map(resolve).collect();
            let mut parameters = Vec::new();
            for input in &inputs {
                if let Bound::Parameter(parameter) = *input
                    && !parameters.contains(&parameter)
                {
                    parameters.push(parameter);
                }
            }
            Instance {
                program: placed.program,
                context: placed.context,
                target: placed.target,
                parameters,
                inputs,
                mode: None,
                rectified: false,
            }
        })
        .collect();
    let mut guards: Vec<GuardLayout> = (guards.into_iter())
        .map(|(mut layout, addresses)| {
            layout.inputs = addresses.iter().map(resolve).collect();
            layout
        })
        .collect();
    guards.sort_by_cached_key(guard_digest);
    let setters = setters
        .0
        .into_iter()
        .map(|set| Setter {
            row: set.row,
            code: set.code,
            inputs: set.addresses.iter().map(resolve).collect(),
        })
        .collect();
    (parameters, instances, guards, setters)
}

fn guard_digest(guard: &GuardLayout) -> crate::Digest {
    let mut out = Canonical::new("guard");
    guard.seal(&mut out);
    out.digest()
}

fn closed_rows(fragments: &[FragmentData], rows: &Rows) -> Vec<usize> {
    let names = fragments.iter().flat_map(|fragment| {
        let owner = fragment.owner;
        fragment.closed.iter().map(move |&local| LawName { owner, local })
    });
    names.map(|law| rows.declared(law, Context::Body)).collect()
}

type RowReads = (Vec<Vec<UnknownId>>, Vec<Vec<RateClass>>);

fn reads(
    rows: &[Row],
    columns: &[Column],
    programs: &[Program],
    instances: &[Instance],
    setters: &[Setter],
    closed: &[usize],
) -> Result<RowReads, CompileDefect> {
    let mut reads: Vec<Vec<UnknownId>> = vec![Vec::new(); rows.len()];
    let mut rates: Vec<Vec<RateClass>> = vec![Vec::new(); rows.len()];
    for setter in setters {
        rates[setter.row.index()].push(setter.code.rate);
    }
    for instance in instances {
        let unknowns: Vec<UnknownId> = (instance.inputs.iter()).filter_map(Bound::unknown).collect();
        let defined: Vec<RowId> = match instance.target {
            Target::Row(row) => vec![row],
            Target::Column(column) => columns[column.index()].terms.iter().map(|term| term.0).collect(),
        };
        for row in defined {
            if !setters.is_empty() && matches!(rows[row.index()].kind, RowKind::Algebraic(_)) {
                let writer =
                    |id: &UnknownId| setters.binary_search_by_key(&id.index(), |s| s.row.index()).ok();
                if let Some(index) = unknowns.iter().find_map(writer) {
                    let law = programs[instance.program.index()].law;
                    let slot = setters[index].slot(rows);
                    return Err(CompileDefect::AlgebraicReadsLatch { law, slot });
                }
            }
            reads[row.index()].extend(&unknowns);
            rates[row.index()].push(programs[instance.program.index()].code.rate);
        }
    }
    for (at, row) in rows.iter().enumerate() {
        // A closed row's unknown reaches it through a tangent. Its slot stays zero, and it is what the matching reads.
        if !matches!(row.kind, RowKind::Algebraic(_)) || closed.contains(&at) {
            reads[at].push(UnknownId::at(at));
        }
        reads[at].sort_unstable();
        reads[at].dedup();
    }
    Ok((reads, rates))
}

fn sparsity(reads: Vec<Vec<UnknownId>>) -> Sparsity {
    let mut offsets = vec![0];
    offsets.extend(reads.iter().scan(0, |total, row| {
        *total += row.len();
        Some(*total)
    }));
    Sparsity {
        offsets,
        unknowns: reads.concat(),
    }
}

fn algebraic_laws(rows: &[Row]) -> Vec<LawName> {
    (rows.iter())
        .filter_map(|row| match row.kind {
            RowKind::Algebraic(slot) => Some(slot.law),
            _ => None,
        })
        .collect()
}

fn matching(adjacency: &[Vec<usize>], rows: &[usize]) -> Result<Vec<Option<usize>>, usize> {
    let mut matched = vec![None; adjacency.len()];
    for &row in rows {
        if !augment(adjacency, row, &mut vec![false; adjacency.len()], &mut matched) {
            return Err(row);
        }
    }
    Ok(matched)
}

fn solved_by(rows: &[Row], reads: &[Vec<UnknownId>], closed: &[usize]) -> Result<Vec<RowId>, CompileDefect> {
    let algebraic = algebraic_laws(rows);
    let first = rows.len() - algebraic.len();
    let adjacency: Vec<Vec<usize>> = (first..rows.len())
        .map(|row| {
            if closed.contains(&row) {
                return vec![row - first];
            }
            (reads[row].iter())
                .filter_map(|unknown| unknown.index().checked_sub(first))
                .collect()
        })
        .collect();
    let every: Vec<usize> = (0..algebraic.len()).collect();
    let matched = matching(&adjacency, &every)
        .map_err(|row| CompileDefect::StructuralSingularity { law: algebraic[row] })?;
    let mut solved_by: Vec<RowId> = (0..rows.len()).map(RowId::at).collect();
    for (unknown, row) in matched.iter().enumerate() {
        if let Some(row) = row {
            solved_by[first + unknown] = RowId::at(first + row);
        }
    }
    Ok(solved_by)
}

fn closing_stores(
    rows: &[Row],
    reads: &[Vec<UnknownId>],
    closed: &[usize],
) -> Result<Vec<(usize, usize)>, usize> {
    let mut closed = closed.to_vec();
    closed.sort_unstable();
    closed.dedup();
    let carriers: Vec<Vec<usize>> = (closed.iter())
        .map(|&row| {
            let unknown = UnknownId::at(row);
            (reads[row].iter())
                .filter(|amount| {
                    let store = &rows[amount.index()];
                    !matches!(store.kind, RowKind::Algebraic(_))
                        && moves(rows, reads, amount.index(), unknown)
                })
                .map(|amount| amount.index())
                .collect()
        })
        .collect();
    let mut held = vec![None; reads.len()];
    for (at, &row) in closed.iter().enumerate() {
        if !augment(&carriers, at, &mut vec![false; reads.len()], &mut held) {
            return Err(row);
        }
    }
    Ok((held.iter().enumerate())
        .filter_map(|(store, at)| at.map(|at| (closed[at], store)))
        .collect())
}

fn moves(rows: &[Row], reads: &[Vec<UnknownId>], store: usize, unknown: UnknownId) -> bool {
    let mut seen = vec![false; reads.len()];
    let mut waiting = vec![store];
    while let Some(row) = waiting.pop() {
        for &read in &reads[row] {
            if read == unknown {
                return true;
            }
            let at = read.index();
            if matches!(rows[at].kind, RowKind::Algebraic(_)) && !seen[at] {
                seen[at] = true;
                waiting.push(at);
            }
        }
    }
    false
}

fn judged_rows(rows: usize, stores: &[(usize, usize)]) -> Vec<u32> {
    let mut judged: Vec<u32> = (0..rows as u32).collect();
    for &(row, store) in stores {
        judged[row] = store as u32;
    }
    judged
}

fn pivots(mut pivots: Vec<RowId>, stores: &[(usize, usize)]) -> Vec<RowId> {
    for &(row, store) in stores {
        let unknown = (pivots.iter()).position(|pivot| pivot.index() == row);
        let unknown = unknown.expect("a closed row is matched to its unknown");
        pivots[unknown] = RowId::at(store);
        pivots[store] = RowId::at(row);
    }
    pivots
}

struct AlgebraicLaw {
    row: usize,
    reads: Vec<usize>,
    holds: Option<(LawName, &'static str)>,
}

fn laws_on_algebraic_rows(
    first: usize,
    programs: &[Program],
    instances: &[Instance],
    closed: &[usize],
) -> Vec<AlgebraicLaw> {
    (instances.iter())
        .filter_map(|instance| match instance.target {
            Target::Row(row) if row.index() >= first => {
                let program = &programs[instance.program.index()];
                let mut reads: Vec<usize> = (instance.inputs.iter())
                    .filter_map(Bound::unknown)
                    .filter_map(|unknown| unknown.index().checked_sub(first))
                    .collect();
                if closed.contains(&row.index()) {
                    reads.push(row.index() - first);
                }
                reads.sort_unstable();
                reads.dedup();
                let holds = match program.code.predicate {
                    Predicate::EveryMode => None,
                    Predicate::Only(mode) => {
                        let variable = LawName {
                            owner: program.law.owner,
                            local: mode.variable,
                        };
                        Some((variable, mode.value))
                    }
                };
                Some(AlgebraicLaw {
                    row: row.index() - first,
                    reads,
                    holds,
                })
            }
            Target::Row(_) | Target::Column(_) => None,
        })
        .collect()
}

fn values_with_distinct_reads(
    laws: &[&AlgebraicLaw],
    variable: LawName,
    values: &[&'static str],
) -> Vec<&'static str> {
    let reads_under = |value: &'static str| -> Vec<(usize, &[usize])> {
        (laws.iter())
            .filter(|law| law.holds == Some((variable, value)))
            .map(|law| (law.row, law.reads.as_slice()))
            .collect()
    };
    let mut distinct: Vec<&'static str> = Vec::new();
    for &value in values {
        if !distinct
            .iter()
            .any(|&kept| reads_under(kept) == reads_under(value))
        {
            distinct.push(value);
        }
    }
    distinct
}

/// A law that does not hold cannot stand in for one that does, so the algebraic rows are matched in each
/// combination of the mode values their laws hold in. Rows that share no unknown and no mode variable have
/// independent matchings, and only values that change a row's reads change a matching, so the work
/// follows the body's coupling and not the product of its mode variables.
fn match_each_mode(
    rows: &[Row],
    programs: &[Program],
    instances: &[Instance],
    modes: &[ModeLayout],
    closed: &[usize],
) -> Result<(), CompileDefect> {
    let algebraic = algebraic_laws(rows);
    let count = algebraic.len();
    let laws = laws_on_algebraic_rows(rows.len() - count, programs, instances, closed);
    let mut variables: Vec<LawName> = (laws.iter())
        .filter_map(|law| law.holds.map(|holds| holds.0))
        .collect();
    variables.sort_unstable();
    variables.dedup();
    let mut edges = Vec::new();
    for law in &laws {
        let unknowns = law.reads.iter().map(|&unknown| count + unknown);
        let variable = law
            .holds
            .map(|holds| 2 * count + variables.partition_point(|name| *name < holds.0));
        for node in unknowns.chain(variable) {
            edges.push((law.row, node));
            edges.push((node, law.row));
        }
    }
    let part = Digraph::new(2 * count + variables.len(), &edges).strongly_connected_components();
    let mut parts: Vec<Vec<usize>> = vec![Vec::new(); part.len()];
    for row in 0..count {
        parts[part[row]].push(row);
    }
    parts.retain(|members| !members.is_empty());
    parts.sort_unstable();
    for members in &parts {
        let laws: Vec<&AlgebraicLaw> = (laws.iter())
            .filter(|law| members.binary_search(&law.row).is_ok())
            .collect();
        let cases: Vec<(LawName, Vec<&'static str>)> = (variables.iter())
            .filter(|&&name| {
                laws.iter()
                    .any(|law| law.holds.is_some_and(|holds| holds.0 == name))
            })
            .map(|&name| {
                let values = &modes[modes.partition_point(|mode| mode.variable.law < name)].values;
                (name, values_with_distinct_reads(&laws, name, values))
            })
            .collect();
        let mut chosen = vec![0; cases.len()];
        loop {
            let holds = |law: &&&AlgebraicLaw| match law.holds {
                None => true,
                Some((variable, value)) => {
                    let at = cases.partition_point(|case| case.0 < variable);
                    cases[at].1[chosen[at]] == value
                }
            };
            let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); count];
            for law in laws.iter().filter(holds) {
                adjacency[law.row].extend(&law.reads);
            }
            matching(&adjacency, members)
                .map_err(|row| CompileDefect::StructuralSingularity { law: algebraic[row] })?;
            let Some(at) = (0..chosen.len())
                .rev()
                .find(|&at| chosen[at] + 1 < cases[at].1.len())
            else {
                break;
            };
            chosen[at] += 1;
            chosen[at + 1..].fill(0);
        }
    }
    Ok(())
}

fn augment(adjacency: &[Vec<usize>], row: usize, seen: &mut [bool], matched: &mut [Option<usize>]) -> bool {
    for &unknown in &adjacency[row] {
        if seen[unknown] {
            continue;
        }
        seen[unknown] = true;
        let free = match matched[unknown] {
            None => true,
            Some(other) => augment(adjacency, other, seen, matched),
        };
        if free {
            matched[unknown] = Some(row);
            return true;
        }
    }
    false
}

fn blocks(solved_by: &[RowId], reads: &[Vec<UnknownId>], rates: &[Vec<RateClass>]) -> Vec<Block> {
    let edges: Vec<(usize, usize)> = (reads.iter().enumerate())
        .flat_map(|(row, read)| {
            read.iter()
                .map(move |unknown| (row, solved_by[unknown.index()].index()))
        })
        .collect();
    let part = Digraph::new(reads.len(), &edges).strongly_connected_components();
    let mut solves = vec![0; reads.len()];
    for (unknown, row) in solved_by.iter().enumerate() {
        solves[row.index()] = unknown;
    }
    let count = part.iter().max().map_or(0, |last| last + 1);
    (0..count)
        .map(|at| {
            let rows: Vec<usize> = (0..reads.len()).filter(|&row| part[row] == at).collect();
            let mut unknowns: Vec<UnknownId> = rows.iter().map(|&row| UnknownId::at(solves[row])).collect();
            unknowns.sort_unstable();
            let rate = (rows.iter().flat_map(|&row| &rates[row]))
                .copied()
                .min_by_key(|rate| (rate.maximum_ns(), rate.band()))
                .unwrap_or(RateClass::UNMOVED);
            Block {
                rows: rows.into_iter().map(RowId::at).collect(),
                unknowns,
                rate,
            }
        })
        .collect()
}

fn modes(fragments: &[FragmentData], places: &Places) -> Vec<ModeLayout> {
    let Places {
        reaches,
        anatomy,
        schema,
        ..
    } = *places;
    let mut modes: Vec<ModeLayout> = (fragments.iter())
        .flat_map(|fragment| {
            fragment
                .modes
                .iter()
                .flat_map(move |ModeDeclaration { name, values, over }| {
                    let mut values = values.clone();
                    values.sort_unstable();
                    let law = LawName {
                        owner: fragment.owner,
                        local: name,
                    };
                    let at = places_of(anatomy, reaches, schema, fragment.owner, *over);
                    at.into_iter().map(move |at| ModeLayout {
                        variable: Slot { law, at },
                        values: values.clone(),
                    })
                })
        })
        .collect();
    modes.sort_by_key(|mode| mode.variable);
    modes
}

#[cfg(test)]
mod tests {
    use super::{Rows, Terminal, reaches_of};
    use crate::body::{Row, RowKind, Slot, UnknownId};
    use crate::law::Family;
    use crate::*;

    fn at() -> Result<Position, AdmissionError> {
        Ok(Position::new(
            Measure::new(0.0)?,
            Measure::new(0.0)?,
            Measure::new(0.0)?,
        ))
    }

    fn whole_body() -> Result<Schema, AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let body = map.site::<TissueSite>("body", at()?);
        let airway = map.site::<TissueSite>("airway", at()?);
        let skin = map.site::<TissueSite>("skin", at()?);
        let vessel = map.site::<VesselSegment>("vessel", at()?);
        let stomach = map.site::<VesselSegment>("stomach", at()?);
        let intestine = map.site::<VesselSegment>("intestine", at()?);
        let lung = map.site::<CapillaryBed>("lung", at()?);
        let gut = map.site::<CapillaryBed>("gut", at()?);
        let skin_bed = map.site::<CapillaryBed>("skin bed", at()?);
        let held = [
            airway.id(),
            skin.id(),
            vessel.id(),
            stomach.id(),
            intestine.id(),
            lung.id(),
            gut.id(),
        ];
        for site in held {
            map.contain(body.id(), site);
        }
        map.contain(skin.id(), skin_bed.id());
        for bed in [lung.id(), gut.id(), skin_bed.id()] {
            map.connect(Network::Vascular, vessel.id(), bed);
            map.connect(Network::Vascular, bed, vessel.id());
        }
        map.serves(&lung, Tissue::Lung);
        map.serves(&gut, Tissue::Gut);
        map.connect(Network::Airway, airway.id(), lung.id());
        map.connect(Network::Gut, stomach.id(), intestine.id());
        map.connect(Network::Gut, intestine.id(), gut.id());
        Schema::new(map.finish()?)
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Stands {
        Site(&'static str),
        Edge(&'static str, &'static str),
    }

    type Reached = (Stands, (&'static str, Space), (&'static str, Space));

    fn reached(family: Family, species: Species) -> Result<Vec<Reached>, AdmissionError> {
        let schema = whole_body()?;
        let law = LawName {
            owner: "TEST",
            local: family.name(),
        };
        let reaches = reaches_of(law, family, &schema)?.into_iter().map(|reach| {
            let end = |at: usize| match reach.ends[at] {
                Terminal::Pool(pool) if pool.species == species => (pool.site.key(), pool.space),
                Terminal::Pool(pool) => panic!("a pool of {species:?}, not of {:?}", pool.species),
                Terminal::Exterior(receipt) => panic!("a pool, not the receipt {receipt}"),
            };
            let stands = match reach.context {
                Context::Site(site) => Stands::Site(site.key()),
                Context::Edge { from, to } => Stands::Edge(from.key(), to.key()),
                Context::Body => panic!("a site or an edge"),
            };
            (stands, end(0), end(1))
        });
        Ok(reaches.collect())
    }

    #[test]
    fn each_wall_crosses_from_its_first_space_to_its_second_at_the_beds_of_its_set()
    -> Result<(), AdmissionError> {
        let (oxygen, water, fat) = (Species::Oxygen, Species::Water, Species::FattyAcids);
        let lung = Sites::Tissue(Tissue::Lung);
        assert_eq!(
            reached(Family::Across(Wall::Alveolar, lung, oxygen), oxygen)?,
            [(
                Stands::Site("lung"),
                ("lung", Space::Gas),
                ("lung", Space::Plasma)
            )]
        );
        assert_eq!(
            reached(Family::Across(Wall::Lining, Sites::Airway, water), water)?,
            [(
                Stands::Site("lung"),
                ("lung", Space::Interstitium),
                ("lung", Space::Gas)
            )]
        );
        assert_eq!(
            reached(
                Family::Across(Wall::Endothelium, Sites::Besides(Tissue::Lung), fat),
                fat
            )?,
            [
                (Stands::Site("gut"), ("gut", Space::Plasma), ("gut", Space::Cells)),
                (
                    Stands::Site("skin bed"),
                    ("skin bed", Space::Plasma),
                    ("skin bed", Space::Cells)
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn each_passage_runs_along_its_networks_edges_between_its_two_spaces() -> Result<(), AdmissionError> {
        let along = |passage, species| reached(Family::Along(passage, species), species);
        let absorbing = Stands::Edge("intestine", "gut");
        assert_eq!(
            along(Passage::Airway, Species::Oxygen)?,
            [(
                Stands::Edge("airway", "lung"),
                ("airway", Space::Gas),
                ("lung", Space::Gas)
            )]
        );
        assert_eq!(
            along(Passage::Transit, Species::Glucose)?,
            [(
                Stands::Edge("stomach", "intestine"),
                ("stomach", Space::Lumen),
                ("intestine", Space::Lumen)
            )]
        );
        assert_eq!(
            along(Passage::Absorption, Species::Glucose)?,
            [(absorbing, ("intestine", Space::Lumen), ("gut", Space::Plasma))]
        );
        assert_eq!(
            along(Passage::Chyle, Species::Triglyceride)?,
            [(
                absorbing,
                ("intestine", Space::Lumen),
                ("gut", Space::Interstitium)
            )]
        );
        assert_eq!(
            along(Passage::Shedding, Species::Iron)?,
            [(absorbing, ("gut", Space::Cells), ("intestine", Space::Lumen))]
        );
        Ok(())
    }

    #[test]
    fn heat_leaves_each_bed_for_the_core_store_and_conducts_from_it_to_each_other_tissue_site()
    -> Result<(), AdmissionError> {
        let energy = Species::Energy;
        let core = ("body", Space::Thermal);
        assert_eq!(
            reached(Family::Heat(HeatRoute::FromBeds), energy)?,
            [
                (Stands::Site("gut"), ("gut", Space::Thermal), core),
                (Stands::Site("lung"), ("lung", Space::Thermal), core),
                (Stands::Site("skin bed"), ("skin bed", Space::Thermal), core),
            ]
        );
        assert_eq!(
            reached(Family::Heat(HeatRoute::Conduction), energy)?,
            [
                (Stands::Site("airway"), core, ("airway", Space::Thermal)),
                (Stands::Site("skin"), core, ("skin", Space::Thermal)),
            ]
        );
        Ok(())
    }

    #[test]
    fn a_bound_inflow_takes_its_familys_row_kind_and_a_water_rate() -> Result<(), AdmissionError> {
        let mut map = AnatomyBuilder::new();
        let vessel = map.site::<VesselSegment>("vessel", at()?);
        let bed = map.site::<CapillaryBed>("bed", at()?);
        let at = Context::Edge {
            from: vessel.id(),
            to: bed.id(),
        };
        let flow = |family: Family| Slot {
            law: LawName {
                owner: Cardiovascular::CARD,
                local: family.name(),
            },
            at,
        };
        let (circulation, valves) = (flow(Family::Circulation), flow(Family::Valves));
        let row = |index: usize, kind, dimension: String| Row {
            unknown: UnknownId::at(index),
            kind,
            admissible: AdmissibleSet::Finite,
            dimension,
        };
        let water = crate::quantity::dimension::<Rate<Water>>();
        let energy = crate::quantity::dimension::<Rate<Energy>>();
        let mut slots = vec![(circulation, 0), (valves, 1)];
        slots.sort_unstable();
        let rows = Rows {
            rows: vec![
                row(0, RowKind::Algebraic(circulation), water),
                row(1, RowKind::Memory(valves), energy),
            ],
            amounts: Vec::new(),
            latched: Vec::new(),
            slots,
            defined: Vec::new(),
        };
        assert_eq!(
            rows.inflow_row(circulation, RowKind::Algebraic(circulation)),
            Some(0)
        );
        assert_eq!(rows.inflow_row(circulation, RowKind::Memory(circulation)), None);
        assert_eq!(rows.inflow_row(valves, RowKind::Memory(valves)), None);
        assert_eq!(
            rows.inflow_row(flow(Family::Sinusoids), RowKind::Algebraic(circulation)),
            None
        );
        Ok(())
    }

    #[test]
    fn fluid_families_forbid_absent_pools() {
        for family in [
            Family::Circulation,
            Family::Valves,
            Family::Sinusoids,
            Family::Starling,
            Family::Lymph,
            Family::Filtration,
            Family::Tubular,
            Family::Heat(HeatRoute::PaidPumps),
        ] {
            assert_eq!(
                family.missing_pool(Cardiovascular::CARD),
                MissingPool::Refuse,
                "{family:?}"
            );
        }
    }

    #[test]
    fn only_metabolism_at_a_capillary_bed_may_read_paid_pump_work() -> Result<(), AdmissionError> {
        use crate::law::ReadPort;
        use crate::scope::PAID_PUMP_WORK;

        #[derive(Clone, Copy, PartialEq)]
        enum Case {
            Granted,
            Unemitted,
            CvKept,
            CvDiscarded,
            CvUnreadExplicit,
            CvGuard,
            CvLatch,
            FlOwnBed,
            MtAtBody,
            MtAtTissue,
            MtAtJunction,
        }

        let field = LawName {
            owner: crate::Fluids::CARD,
            local: PAID_PUMP_WORK,
        };
        let build = |case: Case| -> Result<CompiledBody, AdmissionError> {
            let mut map = AnatomyBuilder::new();
            let root = map.site::<TissueSite>("body", at()?);
            let skin = map.site::<TissueSite>("skin heat site", at()?);
            let vessel = map.site::<VesselSegment>("vessel", at()?);
            let junction = map.site::<Junction>("bed junction", at()?);
            let bed = map.site::<CapillaryBed>("bed", at()?);
            for child in [skin.id(), vessel.id(), junction.id()] {
                map.contain(root.id(), child);
            }
            map.contain(skin.id(), bed.id());
            map.connect(Network::Vascular, vessel.id(), bed.id());
            map.connect(Network::Vascular, bed.id(), vessel.id());
            map.supply(&junction, &[bed.id()]);
            map.unsupplied(&[vessel.id(), junction.id()]);
            let mut schema = Schema::new(map.finish()?)?;
            for space in [Space::Plasma, Space::Interstitium, Space::Cells, Space::Lumen] {
                schema.leave_out(space, "a bench of paid pump reads");
            }
            schema.carry::<Energy, CapillaryBed>(Space::Thermal);
            schema.pool::<Energy>(root.id(), Space::Thermal)?;
            schema.pool::<Energy>(skin.id(), Space::Thermal)?;
            if case != Case::Unemitted {
                schema.pay_pumps()?;
            }
            let class = RateClass::new(RateBand::Wave, 1_000_000_000)?;
            assemble(schema, |mut body| {
                if case != Case::Unemitted {
                    let (mut fl, ports) = body.fluids()?.parts();
                    let pumps = ports.paid_pump_work(&mut fl);
                    let still = fl.site_kernel(|mut k| {
                        let zero = k.zero::<Rate<Energy>>();
                        k.finish(zero, fl.every_mode(), class)
                    });
                    pumps.post(&mut fl, still);
                    if case == Case::FlOwnBed {
                        let forged = ReadPort::<Fluids, PerSite<CapillaryBed, Rate<Energy>>>::field(field);
                        let (out, _) = fl
                            .site_field::<CapillaryBed, Rate<Energy>>("fl forged pump", Admissible::finite());
                        let value = fl.site_kernel(|mut k| {
                            let read = k.at_site(&forged);
                            k.finish(read, fl.every_mode(), class)
                        });
                        fl.define_at(&out, value);
                    }
                    body.add(fl.finish());
                }
                let (mut mt, ports) = body.metabolism(None)?.parts();
                let conduction = ports.conduction(&mut mt);
                let still = mt.site_kernel(|mut k| {
                    let zero = k.zero::<Rate<Energy>>();
                    k.finish(zero, mt.every_mode(), class)
                });
                mt.transfer_at(&conduction, still);
                let pumps = ports.pump_work();
                if matches!(case, Case::Granted | Case::Unemitted) {
                    let (out, _) =
                        mt.site_field::<CapillaryBed, Rate<Energy>>("mt pump read", Admissible::finite());
                    let value = mt.site_kernel(|mut k| {
                        let read = pumps.at_bed(&mut k);
                        k.finish(read, mt.every_mode(), class)
                    });
                    mt.define_at(&out, value);
                }
                match case {
                    Case::MtAtBody => {
                        let forged = ReadPort::<Metabolism, Rate<Energy>>::field(field);
                        let row = mt.algebraic::<Rate<Energy>>("mt body pump", Admissible::finite());
                        let residual = mt.kernel(|mut k| {
                            let (own, read) = (k.algebraic(&row), k.read(&forged));
                            let diff = k.subtract(own, read);
                            k.finish(diff, mt.every_mode(), class)
                        });
                        mt.residual(&row, residual);
                    }
                    Case::MtAtTissue => {
                        let forged = ReadPort::<Metabolism, PerSite<TissueSite, Rate<Energy>>>::field(field);
                        let (out, _) =
                            mt.site_field::<TissueSite, Rate<Energy>>("mt tissue pump", Admissible::finite());
                        let value = mt.site_kernel(|mut k| {
                            let read = k.at_site(&forged);
                            k.finish(read, mt.every_mode(), class)
                        });
                        mt.define_at(&out, value);
                    }
                    Case::MtAtJunction => {
                        let forged = ReadPort::<Metabolism, PerSite<Junction, Rate<Energy>>>::field(field);
                        let (out, _) = mt.site_field::<CapillaryBed, Rate<Energy>>(
                            "mt junction pump",
                            Admissible::finite(),
                        );
                        let value = mt.site_kernel(|mut k| {
                            let read = k.at_junction(&forged);
                            k.finish(read, mt.every_mode(), class)
                        });
                        mt.define_at(&out, value);
                    }
                    _ => {}
                }
                body.add(mt.finish());
                if matches!(
                    case,
                    Case::CvKept | Case::CvDiscarded | Case::CvUnreadExplicit | Case::CvGuard | Case::CvLatch
                ) {
                    let (mut cv, _) = body.cardiovascular()?.parts();
                    let forged =
                        ReadPort::<Cardiovascular, PerSite<CapillaryBed, Rate<Energy>>>::field(field);
                    match case {
                        Case::CvKept => {
                            let (out, _) = cv.site_field::<CapillaryBed, Rate<Energy>>(
                                "cv kept pump",
                                Admissible::finite(),
                            );
                            let value = cv.site_kernel(|mut k| {
                                let read = k.at_site(&forged);
                                k.finish(read, cv.every_mode(), class)
                            });
                            cv.define_at(&out, value);
                        }
                        Case::CvDiscarded => {
                            let (out, _) = cv.site_field::<CapillaryBed, Rate<Energy>>(
                                "cv discarded pump",
                                Admissible::finite(),
                            );
                            let value = cv.site_kernel(|mut k| {
                                let _ = k.at_site(&forged);
                                let zero = k.zero::<Rate<Energy>>();
                                k.finish(zero, cv.every_mode(), class)
                            });
                            cv.define_at(&out, value);
                        }
                        Case::CvUnreadExplicit => {
                            let (explicit, _) =
                                cv.explicit_field::<CapillaryBed, Rate<Energy>>("cv explicit pump");
                            cv.express_at(&explicit, |mut k| {
                                let read = k.at_site(&forged);
                                k.finish_term(read)
                            });
                        }
                        Case::CvGuard | Case::CvLatch => {
                            let forged = ReadPort::<Cardiovascular, Rate<Energy>>::field(field);
                            let [on, off] = cv.modes("cv switch", ["on", "off"]);
                            let gap = cv.kernel(|mut k| {
                                let _ = k.read(&forged);
                                let zero = k.zero::<Dimensionless>();
                                k.finish(zero, on.only(), class)
                            });
                            let transition = on.to(&off)?;
                            let guard = if matches!(case, Case::CvLatch) {
                                let latch = cv.latched("cv latch", Admissible::finite());
                                let zero = cv.kernel(|mut k| {
                                    let zero = k.zero::<Dimensionless>();
                                    k.finish(zero, on.only(), class)
                                });
                                Guard::new(zero, Crossing::Rising, transition).latching(&latch, gap)
                            } else {
                                Guard::new(gap, Crossing::Rising, transition)
                            };
                            cv.event(guard);
                        }
                        _ => {}
                    }
                    body.add(cv.finish());
                }
                body.compile()
            })
        };

        let compiled = build(Case::Granted)?;
        let mt_read = LawName {
            owner: Metabolism::CARD,
            local: "mt pump read",
        };
        let bound_pump_rows: Vec<RowKind> = compiled
            .instances()
            .iter()
            .filter(|inst| compiled.programs()[inst.program().index()].law == mt_read)
            .flat_map(|inst| inst.inputs.iter().filter_map(crate::body::Bound::unknown))
            .map(|u| compiled.rows()[u.index()].kind())
            .filter(|kind| matches!(kind, RowKind::Algebraic(slot) if slot.law == field))
            .collect();
        assert_eq!(bound_pump_rows.len(), 1);
        assert!(matches!(
            bound_pump_rows[0],
            RowKind::Algebraic(Slot {
                at: Context::Site(site),
                ..
            }) if site.key() == "bed"
        ));

        assert_eq!(
            build(Case::Unemitted).err(),
            Some(AdmissionError::Compile(CompileDefect::UnemittedField {
                law: mt_read,
                field,
            }))
        );
        let unwired = [
            (Case::CvKept, "CV", "cv kept pump"),
            (Case::CvDiscarded, "CV", "cv discarded pump"),
            (Case::CvUnreadExplicit, "CV", "cv explicit pump"),
            (Case::CvGuard, "CV", "cv switch"),
            (Case::CvLatch, "CV", "cv latch"),
            (Case::FlOwnBed, "FL", "fl forged pump"),
            (Case::MtAtBody, "MT", "mt body pump"),
            (Case::MtAtTissue, "MT", "mt tissue pump"),
            (Case::MtAtJunction, "MT", "mt junction pump"),
        ];
        for (case, owner, local) in unwired {
            assert_eq!(
                build(case).err(),
                Some(AdmissionError::Compile(CompileDefect::UnwiredRead {
                    law: LawName { owner, local },
                    field,
                })),
                "{owner}.{local}"
            );
        }
        Ok(())
    }
}
