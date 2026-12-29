use ng_contract::catalog::{Defines, HypothalamicDrive};
use ng_contract::*;

fn osmoles_of<'b, 'k, Q: Substance + SameDimension<Osmoles>>(
    k: &mut Kernel<'b, 'k, Nervous>,
    ports: &NervousPorts<'b>,
) -> Expr<'b, 'k, Nervous, Osmoles> {
    let held = k.at_landmark(Landmark::Osmoreceptor, &ports.amount::<Q>());
    k.as_dimension(held)
}

macro_rules! plasma_osmoles {
    ($k:ident, $ports:ident; $first:ty, $($rest:ty),+) => {{
        let mut sum = osmoles_of::<$first>(&mut $k, $ports);
        $(
            let term = osmoles_of::<$rest>(&mut $k, $ports);
            sum = $k.add(sum, term);
        )+
        sum
    }};
}

/// Arrow 89's vasopressin drive, `d = smooth_max(P_osm - θ, 0, w) / dP` with `θ = θ0 + k_V (V_cv - V_ref)` (research
/// 14, the row 'Vasopressin secretion and clearance'). `P_osm` is the osmolality of the plasma at the osmoreceptor,
/// the osmoles of every osmotic species the blood carries over that plasma's volume, and `V_cv` the volume of the
/// blood's water at the volume receptor.
pub(crate) fn declare<'b>(
    ns: &mut FragmentBuilder<'b, Nervous>,
    ports: &NervousPorts<'b>,
    reflex: RateClass,
) {
    let key = ParameterKey::new;
    let [threshold, scale, width] = ["ns.avp-threshold", "ns.avp-scale", "ns.avp-width"]
        .map(|name| ns.parameter::<Concentration<Osmoles>>(key(name), Admissible::positive()));
    let slope = ns.parameter::<Quotient<Concentration<Osmoles>, Volume>>(
        key("ns.avp-volume-slope"),
        Admissible::nonnegative(),
    );
    let reference = ns.parameter::<Volume>(key("ns.avp-volume-reference"), Admissible::positive());
    let line: HypothalamicDrive<Defines<'_, Nervous>> = ns.emit();
    let drive = ns.kernel(|mut k| {
        let osmoles = plasma_osmoles!(k, ports;
            Sodium, Potassium, Chloride, CarbonDioxide, Glucose, AminoAcids, Lactate, Ketones, Urea, Creatinine,
            FixedAcid, DietBase, Calcium, Magnesium, Phosphate
        );
        let water = k.at_landmark(Landmark::Osmoreceptor, &ports.amount::<Water>());
        let volume = k.volume(water);
        let ratio = k.divide(osmoles, volume);
        let osmolality: Expr<'_, '_, _, Concentration<Osmoles>> = k.as_dimension(ratio);
        let central = k.at_landmark(Landmark::VolumeReceptor, &ports.amount::<Water>());
        let (central, reference) = (k.volume(central), k.parameter(&reference));
        let (off, slope) = (k.subtract(central, reference), k.parameter(&slope));
        let product = k.multiply(slope, off);
        let shift = k.as_dimension(product);
        let base = k.parameter(&threshold);
        let threshold = k.add(base, shift);
        let above = k.subtract(osmolality, threshold);
        let (zero, width) = (k.zero(), k.parameter(&width));
        let above = k.smooth_max(above, zero, width);
        let scale = k.parameter(&scale);
        let ratio = k.divide(above, scale);
        let drive = k.as_dimension(ratio);
        k.finish(drive, ns.every_mode(), reflex)
    });
    ns.define(&line.vasopressin_drive, drive);
}
