use ng_contract::catalog::{Reads, ReninSecretion};
use ng_contract::*;

/// Renin enters at arrow 98's rate, which the kidney states (research 14, the row 'Renin secretion').
pub(crate) fn secretion<'b>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let pair = ports.boundary::<Secretion<Renin>>()?.route;
    let line: ReninSecretion<Reads<'_, Endocrine>> = en.receive();
    let rate = en.kernel(|mut k| {
        let stated = k.read(&line.renin_secretion);
        k.finish(stated, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}

/// Angiotensin II is made at `k_A c_R V`, and `c_R V` is the renin held by the plasma it enters (research 14, the row
/// 'Renin clearance and angiotensin II').
pub(crate) fn angiotensin_ii_made<'b>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let pair = ports.boundary::<AngiotensinIIMade>()?.route;
    let per_renin = en.parameter::<Quotient<Rate<AngiotensinII>, Renin>>(
        ParameterKey::new("en.angiotensin-ii-per-renin"),
        Admissible::nonnegative(),
    );
    let rate = en.kernel(|mut k| {
        let (per_renin, renin) = (k.parameter(&per_renin), k.read(&pair.amount::<Renin>()));
        let product = k.multiply(per_renin, renin);
        let made = k.as_dimension(product);
        k.finish(made, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}
