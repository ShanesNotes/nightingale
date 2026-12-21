use super::super::schema::{FAT_FEED, GLUCOSE_FEED};
use super::FIXED;
use ng_contract::catalog::{MyocardialWorkAndBedFlow, PlasmaGases, Reads, ShiverDrive, WorkOfBreathing};
use ng_contract::*;
use ng_metabolism::{GasRoutes, bed_heat, burn, carbon_dioxide_diffusion, oxygen_diffusion, tissue_heat};

pub(super) fn metabolism(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let mut supplies = GLUCOSE_FEED.to_vec();
    supplies.extend(FAT_FEED);
    let declaration = HeldDeclaration::<Metabolism>::new(supplies, Vec::new(), FIXED)
        .pool::<FattyAcids, CapillaryBed>(Space::Interstitium)
        .pool::<Triglyceride, Beds<Fat>>(Space::Cells)
        .pool::<Glycerol, Beds<Fat>>(Space::Cells);
    let mut held = body.hold(declaration)?;
    let (laws, ports) = held.stand_ins();
    feeds(laws, ports)?;
    let (mut laws, ports) = body.metabolism(Some(held))?.parts();
    let oxygen = GasRoutes::<Oxygen>::request(&mut laws, &ports);
    let carbon_dioxide = GasRoutes::<CarbonDioxide>::request(&mut laws, &ports);
    let gases: PlasmaGases<Reads<'_, Metabolism>> = laws.receive();
    let oxygen_pressure = &gases.oxygen_partial_pressure;
    let carbon_dioxide_pressure = &gases.carbon_dioxide_partial_pressure;
    let cells = oxygen_diffusion(&mut laws, &oxygen, oxygen_pressure)?;
    carbon_dioxide_diffusion(&mut laws, &carbon_dioxide, carbon_dioxide_pressure)?;
    let work: MyocardialWorkAndBedFlow<Reads<'_, Metabolism>> = laws.receive();
    let breathing: WorkOfBreathing<Reads<'_, Metabolism>> = laws.receive();
    let shiver: ShiverDrive<Reads<'_, Metabolism>> = laws.receive();
    burn(
        &mut laws,
        &cells,
        Some(work),
        Some(breathing),
        Some(shiver),
        Some(ports.pump_work()),
    )?;
    bed_heat(&mut laws, &ports)?;
    tissue_heat(&mut laws, &ports)?;
    body.add(laws.finish());
    Ok(())
}

/// The held feeds of glucose and fatty acids into each bed's cells, `k (N_set - N)`, until the cells take fuel across
/// their membranes (ticket 16).
fn feeds<'b>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    ports: &HeldPorts<'b, Metabolism>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, 1_000_000_000)?;
    let key = ParameterKey::new;
    let speed = laws.parameter::<Rate<Dimensionless>>(key("mt.feed-speed"), Admissible::nonnegative());
    let glucose = laws.parameter::<Glucose>(key("mt.cell-glucose-set"), Admissible::nonnegative());
    let fat = laws.parameter::<FattyAcids>(key("mt.cell-fatty-acid-set"), Admissible::nonnegative());
    for (glucose_feed, fat_feed) in GLUCOSE_FEED.into_iter().zip(FAT_FEED) {
        restore(laws, ports, glucose_feed, (&glucose, &speed), class)?;
        restore(laws, ports, fat_feed, (&fat, &speed), class)?;
    }
    Ok(())
}

fn restore<'b, Q: Substance>(
    laws: &mut FragmentBuilder<'b, Metabolism>,
    ports: &HeldPorts<'b, Metabolism>,
    name: &'static str,
    (set, speed): (
        &Parameter<'b, Metabolism, Q>,
        &Parameter<'b, Metabolism, Rate<Dimensionless>>,
    ),
    class: RateClass,
) -> Result<(), AdmissionError> {
    let route = ports.route::<Q>(name)?.route;
    let held = route.amount::<Q>();
    let rate = laws.kernel(|mut k| {
        let (set, held, speed) = (k.parameter(set), k.read(&held), k.parameter(speed));
        let value = k.relax(set, held, speed);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer(Transfer::new(&route, rate));
    Ok(())
}
