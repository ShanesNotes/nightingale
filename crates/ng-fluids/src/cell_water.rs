use ng_contract::*;

macro_rules! sum_osmoles {
    ($k:expr, $route:expr, $side:ident, $($species:ty),+ $(,)?) => {{
        let mut total = $k.zero::<Osmoles>();
        $(
            let held = $k.at_site(&$route.$side::<$species>());
            let osmoles = $k.as_dimension::<_, Osmoles>(held);
            total = $k.add(total, osmoles);
        )+
        total
    }};
}

macro_rules! bed_cell_term {
    ($fl:expr, $route:expr, $bed:ty, $species:ty, $name:literal) => {
        $fl.site_term::<Beds<$bed>, Osmoles, _>($name, |mut k| {
            let held = k.at_site_in(&$route.to_amount::<$species>());
            let osmoles = k.as_dimension::<_, Osmoles>(held);
            k.finish_term(osmoles)
        })
    };
}

/// Water crosses every bed's cell membrane down its osmotic gradient, `J_w = L_c (Osm_cells - Osm_int)`, excluding
/// urea (reflection coefficient zero) while counting every other osmotic species present in the space.
pub(crate) fn declare<'b>(
    fl: &mut FragmentBuilder<'b, Fluids>,
    ports: &FluidsPorts<'b>,
    class: RateClass,
) -> SiteRoute<'b, Fluids, CapillaryBed, Water> {
    let water = ports.cell_membrane::<CapillaryBed, Water>(fl);
    let conductance = fl.site_parameter::<CapillaryBed, Quotient<Rate<Water>, Concentration<Osmoles>>>(
        ParameterKey::new("fl.cell-water-conductance"),
        Admissible::nonnegative(),
    );

    let ca_bone = bed_cell_term!(fl, water, Bone, Calcium, "bone cell calcium");
    let aa_muscle = bed_cell_term!(fl, water, Muscle, AminoAcids, "muscle cell amino acids");
    let cr_muscle = bed_cell_term!(fl, water, Muscle, Creatinine, "muscle cell creatinine");
    let aa_liver = bed_cell_term!(fl, water, Liver, AminoAcids, "liver cell amino acids");
    let fa_liver = bed_cell_term!(fl, water, Liver, FixedAcid, "liver cell fixed acid");
    let aa_tubule = bed_cell_term!(fl, water, Tubule, AminoAcids, "tubule cell amino acids");
    let nh4_tubule = bed_cell_term!(fl, water, Tubule, Ammonium, "tubule cell ammonium");

    let rate = fl.site_kernel(|mut k| {
        let int_osmoles = sum_osmoles!(
            k,
            water,
            from_amount,
            Sodium,
            Potassium,
            Chloride,
            CarbonDioxide,
            Glucose,
            Magnesium,
            Phosphate,
            Lactate,
            Ketones,
            DietBase,
            Calcium,
            AminoAcids,
            FixedAcid,
            Creatinine,
        );
        let mut cell_osmoles = sum_osmoles!(
            k,
            water,
            to_amount,
            Sodium,
            Potassium,
            CarbonDioxide,
            Glucose,
            Magnesium,
            Phosphate,
            Lactate,
            Ketones,
            DietBase,
            CellAnion,
        );
        cell_osmoles = k.add_from(cell_osmoles, &ca_bone);
        cell_osmoles = k.add_from(cell_osmoles, &aa_muscle);
        cell_osmoles = k.add_from(cell_osmoles, &cr_muscle);
        cell_osmoles = k.add_from(cell_osmoles, &aa_liver);
        cell_osmoles = k.add_from(cell_osmoles, &fa_liver);
        cell_osmoles = k.add_from(cell_osmoles, &aa_tubule);
        cell_osmoles = k.add_from(cell_osmoles, &nh4_tubule);

        let w_int = k.at_site(&water.from_amount::<Water>());
        let v_int = k.volume(w_int);
        let osm_int = k.divide(int_osmoles, v_int);
        let osm_int = k.as_dimension::<_, Concentration<Osmoles>>(osm_int);

        let w_cell = k.at_site(&water.to_amount::<Water>());
        let v_cell = k.volume(w_cell);
        let osm_cell = k.divide(cell_osmoles, v_cell);
        let osm_cell = k.as_dimension::<_, Concentration<Osmoles>>(osm_cell);

        let diff = k.subtract(osm_cell, osm_int);
        let l_c = k.site_parameter(&conductance);
        let product = k.multiply(l_c, diff);
        let flux = k.as_dimension::<_, Rate<Water>>(product);
        k.finish(flux, fl.every_mode(), class)
    });
    fl.transfer_at(&water, rate);
    water
}
