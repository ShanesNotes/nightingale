use crate::shared::across_the_wall;
use ng_contract::*;

/// What the whole body adds to the slice's exchange. Glucose, lactate, glycerol, urea and the amino acids each cross
/// every capillary wall by the wall's own law on its one conductance (body 01's row FL-02). Urea also crosses between
/// the liver bed's interstitium and its cells at `J = P (c_i - c_cell)`, positive into the cells (research 13, row
/// "Fuels and products across the cell membrane"). A pool that holds none has a concentration of zero, so neither law
/// draws from it.
pub(crate) fn declare<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
    water: &SiteRoute<'b, Fluids, CapillaryBed, Water>,
    wall: &SiteParameter<'b, Fluids, CapillaryBed, Rate<Water>>,
    class: RateClass,
) {
    across_the_wall::<Glucose>(fl, ports, water, wall, class);
    across_the_wall::<Lactate>(fl, ports, water, wall, class);
    across_the_wall::<Glycerol>(fl, ports, water, wall, class);
    across_the_wall::<Urea>(fl, ports, water, wall, class);
    across_the_wall::<AminoAcids>(fl, ports, water, wall, class);
    crate::exchange_hormones::declare(fl, ports, water, wall, class);

    let urea = ports.cell_membrane::<Beds<Liver>, Urea>(fl);
    let open = fl.site_parameter::<Beds<Liver>, Rate<Water>>(
        ParameterKey::new("fl.urea-crossing"),
        Admissible::positive(),
    );
    let rate = fl.site_kernel(|mut k| {
        let (held, solvent) = (
            k.at_site(&urea.from_amount::<Urea>()),
            k.at_site(&urea.from_amount::<Water>()),
        );
        let outside = k.divide(held, solvent);
        let (held, solvent) = (
            k.at_site(&urea.to_amount::<Urea>()),
            k.at_site(&urea.to_amount::<Water>()),
        );
        let inside = k.divide(held, solvent);
        let difference = k.subtract(outside, inside);
        let open = k.site_parameter(&open);
        let product = k.multiply(open, difference);
        let rate = k.as_dimension(product);
        k.finish(rate, fl.every_mode(), class)
    });
    fl.transfer_at(&urea, rate);
}
