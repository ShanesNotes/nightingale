use ng_contract::*;

/// Aldosterone's secretion, `R = R0 (1 + S_A E_AT1) smooth_max(c_K - K0, 0, w) / dK` (research 14, the row
/// 'Aldosterone secretion'), written `R0 f + R0 f S_A E_AT1` with `f` the potassium term. `c_K` is the blood's
/// potassium over its volume at the adrenal, and `E_AT1` is angiotensin II's effect there.
pub(crate) fn secretion<'b>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new;
    let pair = ports.boundary::<Secretion<Aldosterone>>()?.route;
    let most = en.parameter::<Rate<Aldosterone>>(key("en.aldosterone-rate"), Admissible::nonnegative());
    let gain =
        en.parameter::<Dimensionless>(key("en.aldosterone-angiotensin-gain"), Admissible::nonnegative());
    let threshold = en.parameter::<Concentration<Potassium>>(
        key("en.aldosterone-potassium-threshold"),
        Admissible::nonnegative(),
    );
    let [scale, width] = ["en.aldosterone-potassium-scale", "en.aldosterone-potassium-width"]
        .map(|name| en.parameter::<Concentration<Potassium>>(key(name), Admissible::positive()));
    let (potassium, water) = (ports.amount::<Potassium>(), ports.amount::<Water>());
    let effect = ports.effect::<AngiotensinII>();
    let rate = en.kernel(|mut k| {
        let adrenal = Landmark::Adrenal;
        let (held, water) = (k.at_landmark(adrenal, &potassium), k.at_landmark(adrenal, &water));
        let volume = k.volume(water);
        let ratio = k.divide(held, volume);
        let seen: Expr<'_, '_, _, Concentration<Potassium>> = k.as_dimension(ratio);
        let threshold = k.parameter(&threshold);
        let above = k.subtract(seen, threshold);
        let (zero, width) = (k.zero(), k.parameter(&width));
        let above = k.smooth_max(above, zero, width);
        let scale = k.parameter(&scale);
        let ratio = k.divide(above, scale);
        let by_potassium = k.as_dimension(ratio);
        let most = k.parameter(&most);
        let plain = k.scale(most, by_potassium);
        let (gain, effect) = (k.parameter(&gain), k.at_landmark(adrenal, &effect));
        let raised = k.scale(plain, gain);
        let raised = k.scale(raised, effect);
        let rate = k.add(plain, raised);
        k.finish(rate, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}
