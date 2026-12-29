use ng_contract::catalog::{Reads, WallStress};
use ng_contract::*;

/// The peptide's secretion, `R = G smooth_max(m - s0, 0, w) / ds` (research 14, the row 'Natriuretic peptide
/// secretion', whose `G` is `G / ds` here). `m` is this card's memory of arrow 79's atrial wall stress `s_a`, which
/// follows it at `dm/dt = k_m deviation(s_a, m)`, so the law reads a mean of the pulse and never one instant of it.
/// A set point meets a pressure only as a deviation, so `m - s0` is zero less the deviation of `s0` from `m`.
pub(crate) fn secretion<'b>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    (filter, class): (RateClass, RateClass),
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new;
    let pair = ports.boundary::<Secretion<NatriureticPeptide>>()?.route;
    let line: WallStress<Reads<'_, Endocrine>> = en.receive();
    let memory = en.set_point::<Pressure>("atrial wall stress memory", Admissible::finite());
    let speed = en.parameter::<Rate<Dimensionless>>(key("en.wall-stress-speed"), Admissible::positive());
    let following = en.kernel(|mut k| {
        let (stress, held) = (k.read(&line.atrial_wall_stress), k.state(&memory));
        let off = k.deviation(stress, held);
        let speed = k.parameter(&speed);
        let product = k.multiply(off, speed);
        let rate = k.as_dimension(product);
        k.finish(rate, en.every_mode(), filter)
    });
    en.memory_rate(&memory, following);

    let most = en
        .parameter::<Rate<NatriureticPeptide>>(key("en.natriuretic-peptide-rate"), Admissible::nonnegative());
    let threshold = en.parameter::<Pressure>(key("en.natriuretic-peptide-threshold"), Admissible::finite());
    let [scale, width] = ["en.natriuretic-peptide-scale", "en.natriuretic-peptide-width"]
        .map(|name| en.parameter::<Deviation<Pressure>>(key(name), Admissible::positive()));
    let rate = en.kernel(|mut k| {
        let (threshold, held) = (k.parameter(&threshold), k.state(&memory));
        let below = k.deviation(threshold, held);
        let zero = k.zero();
        let above = k.subtract(zero, below);
        let width = k.parameter(&width);
        let above = k.smooth_max(above, zero, width);
        let scale = k.parameter(&scale);
        let ratio = k.divide(above, scale);
        let by_stress = k.as_dimension(ratio);
        let most = k.parameter(&most);
        let rate = k.scale(most, by_stress);
        k.finish(rate, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}
