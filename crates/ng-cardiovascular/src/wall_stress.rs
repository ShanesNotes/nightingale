use ng_contract::catalog::{Defines, WallStress};
use ng_contract::*;

/// Arrow 79's atrial wall stress: each blood site's pressure less the pressure outside it, scaled by that site's
/// weight and summed over the blood sites, so the atria are the sites whose weight is above zero. No source on hand
/// takes that pressure to a stress or filters it (research 14, the rows 'Natriuretic peptide secretion' and 'The
/// peptide against wall stress'), so the pressure across the wall is the read.
pub(crate) fn atrial_wall_stress<'b>(
    cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ports: &CardiovascularPorts<'b>,
    pressure: &ReadPort<'b, Cardiovascular, PerSite<Blood, Pressure>>,
    wave: RateClass,
) {
    let weight = cv.site_parameter::<Blood, Dimensionless>(
        ParameterKey::new("cv.atrial-weight"),
        Admissible::nonnegative(),
    );
    let outside = ports.extravascular_pressure();
    let across = cv.algebraic::<Pressure>("pressure across the atrial walls", Admissible::finite());
    let row = cv.kernel(|mut k| {
        let value = k.algebraic(&across);
        k.finish(value, cv.every_mode(), wave)
    });
    let each = cv.site_kernel::<Blood, _, _>(|mut k| {
        let (inside, outside) = (k.at_site(pressure), k.at_site(&outside));
        let across = k.subtract(inside, outside);
        let weight = k.site_parameter(&weight);
        let value = k.scale(across, weight);
        k.finish(value, cv.every_mode(), wave)
    });
    cv.sum_at(&across, row, each);
    let line: WallStress<Defines<'_, Cardiovascular>> = cv.emit();
    let stress = cv.kernel(|mut k| {
        let value = k.algebraic(&across);
        k.finish(value, cv.every_mode(), wave)
    });
    cv.define(&line.atrial_wall_stress, stress);
}
