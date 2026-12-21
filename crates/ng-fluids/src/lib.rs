//! Fluid between the spaces: Starling exchange at every capillary bed and lymph back to the veins. No law here names a
//! space's pool, and what crosses with the water follows from what both ends hold.

use ng_contract::*;

mod cell_water;
mod exchange_albumin;
mod exchange_chloride;
mod exchange_hormones;
mod exchange_potassium;
mod exchange_sodium;
mod interstitial_pressure;
mod lymph;
mod pump;
mod shared;
mod starling;
mod whole_body;

use interstitial_pressure::interstitial_pressure;

const EXCHANGE_NS: u64 = 1_000_000_000;

pub fn declare<'b>(scope: FluidsScope<'b>) -> Result<Fragment<'b, Fluids>, AdmissionError> {
    declare_with(scope, false, false)
}

/// The same laws, and the crossings of the solutes that the whole body's schema holds and the slice's does not.
pub fn declare_in_the_whole_body<'b>(scope: FluidsScope<'b>) -> Result<Fragment<'b, Fluids>, AdmissionError> {
    declare_with(scope, true, false)
}

/// Whole-body fluid laws together with osmotic cell-water transfer, regularized sodium-potassium exchange, and
/// bed-paid pump work.
pub fn declare_in_the_whole_body_with_cells<'b>(
    scope: FluidsScope<'b>,
) -> Result<Fragment<'b, Fluids>, AdmissionError> {
    declare_with(scope, true, true)
}

fn declare_with<'b>(
    scope: FluidsScope<'b>,
    whole_body: bool,
    with_cells: bool,
) -> Result<Fragment<'b, Fluids>, AdmissionError> {
    let (mut fl, ports) = scope.parts();
    let class = RateClass::new(RateBand::Reflex, EXCHANGE_NS)?;
    let route = ports.starling(&mut fl);
    let interstitial = interstitial_pressure(&mut fl, &ports, &route, class);
    starling::declare(&mut fl, &route, &interstitial, class);

    let wall = fl.site_parameter::<CapillaryBed, Rate<Water>>(
        ParameterKey::new("fl.ion-exchange"),
        Admissible::positive(),
    );
    exchange_sodium::declare(&mut fl, &ports, &route, &wall, class);
    exchange_potassium::declare(&mut fl, &ports, &route, &wall, class);
    exchange_chloride::declare(&mut fl, &ports, &route, &wall, class);
    exchange_albumin::declare(&mut fl, &ports, &route, class);
    if whole_body {
        whole_body::declare(&mut fl, &ports, &route, &wall, class);
    }
    lymph::declare(&mut fl, &ports, &interstitial, class);
    if with_cells {
        declare_cell_water(&mut fl, &ports)?;
    }
    Ok(fl.finish())
}

/// The crossings of angiotensin II, aldosterone and the natriuretic peptide alone, on the conductance the ions share
/// and beside the water route the caller's Starling law serves, for a body whose interstitium holds the three.
pub fn volume_hormone_exchange<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
    water: &SiteRoute<'b, Fluids, CapillaryBed, Water>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, EXCHANGE_NS)?;
    let wall = fl.site_parameter::<CapillaryBed, Rate<Water>>(
        ParameterKey::new("fl.ion-exchange"),
        Admissible::positive(),
    );
    exchange_hormones::declare(fl, ports, water, &wall, class);
    Ok(())
}

/// Osmotic cell-water transfer, regularized electroneutral sodium-potassium pump-leak exchange, and bed-paid pump work.
pub fn declare_cell_water<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, EXCHANGE_NS)?;
    let water = cell_water::declare(fl, ports, class);
    pump::declare(fl, ports, water, class);
    Ok(())
}
