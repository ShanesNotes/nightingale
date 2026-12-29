use ng_contract::catalog::{HypothalamicDrive, Reads};
use ng_contract::*;

/// Vasopressin's secretion, `R = R1 d (1 + a_n cos(ω t - φ_n))` (research 14, the row 'Vasopressin secretion and
/// clearance'), written `R1 d + R1 d a_c C + R1 d a_s S`. `d` is arrow 89's vasopressin drive, `C` and `S` are the
/// cosine and sine of the clock's phase, and `a_c = a_n cos(φ_n)` and `a_s = a_n sin(φ_n)` (research 14, 'The clock's
/// cosine'). The clock scales the gain `R1` and stands for no rate.
pub(crate) fn secretion<'b>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let key = ParameterKey::new;
    let pair = ports.boundary::<Secretion<Vasopressin>>()?.route;
    let line: HypothalamicDrive<Reads<'_, Endocrine>> = en.receive();
    let most = en.parameter::<Rate<Vasopressin>>(key("en.avp-rate"), Admissible::nonnegative());
    let [day_cosine, day_sine] = ["en.avp-day-cosine", "en.avp-day-sine"]
        .map(|name| en.parameter::<Dimensionless>(key(name), Admissible::finite()));
    let rate = en.kernel(|mut k| {
        let (most, drive) = (k.parameter(&most), k.read(&line.vasopressin_drive));
        let plain = k.scale(most, drive);
        let (cosine, sine) = k.clock();
        let mut rate = plain;
        for (amplitude, by) in [(&day_cosine, cosine), (&day_sine, sine)] {
            let amplitude = k.parameter(amplitude);
            let term = k.scale(plain, amplitude);
            let term = k.scale(term, by);
            rate = k.add(rate, term);
        }
        k.finish(rate, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}
