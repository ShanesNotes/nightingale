use crate::shared::across_the_wall;
use ng_contract::*;

/// Angiotensin II, aldosterone and the natriuretic peptide each cross every capillary wall by the wall's own law on its
/// one conductance (body 01's row FL-02): research 14 gives the three no crossing of their own.
pub(crate) fn declare<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
    water: &SiteRoute<'b, Fluids, CapillaryBed, Water>,
    wall: &SiteParameter<'b, Fluids, CapillaryBed, Rate<Water>>,
    class: RateClass,
) {
    across_the_wall::<AngiotensinII>(fl, ports, water, wall, class);
    across_the_wall::<Aldosterone>(fl, ports, water, wall, class);
    across_the_wall::<NatriureticPeptide>(fl, ports, water, wall, class);
}
