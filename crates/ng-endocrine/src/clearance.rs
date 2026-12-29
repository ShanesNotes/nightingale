use ng_contract::*;

/// A hormone leaves at `k N`, first order in the amount `N` its pool holds (research 14: aldosterone, the natriuretic
/// peptide and vasopressin each leave by first-order clearance).
pub(crate) fn first_order<'b, P: BoundaryProcess<Card = Endocrine>>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    speed: &'static str,
    class: RateClass,
) -> Result<(), AdmissionError> {
    let pair = ports.boundary::<P>()?.route;
    let speed = en.parameter::<Rate<Dimensionless>>(ParameterKey::new(speed), Admissible::positive());
    let rate = en.kernel(|mut k| {
        let held = k.read(&pair.amount::<P::Quantity>());
        let (zero, pace) = (k.zero(), k.parameter(&speed));
        let leaving = k.relax(held, zero, pace);
        k.finish(leaving, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}

/// A hormone leaves at `k c`, the volume cleared of it each second times its concentration `c` in the pool it leaves
/// (research 14, the row 'Renin clearance and angiotensin II').
pub(crate) fn by_volume<'b, P: BoundaryProcess<Card = Endocrine>>(
    en: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
    clearance: &'static str,
    class: RateClass,
) -> Result<(), AdmissionError>
where
    Product<Quotient<Rate<P::Quantity>, Concentration<P::Quantity>>, Concentration<P::Quantity>>:
        SameDimension<Rate<P::Quantity>>,
{
    let pair = ports.boundary::<P>()?.route;
    let clearance = en.parameter::<Quotient<Rate<P::Quantity>, Concentration<P::Quantity>>>(
        ParameterKey::new(clearance),
        Admissible::positive(),
    );
    let rate = en.kernel(|mut k| {
        let (held, water) = (
            k.read(&pair.amount::<P::Quantity>()),
            k.read(&pair.amount::<Water>()),
        );
        let volume = k.volume(water);
        let ratio = k.divide(held, volume);
        let concentration: Expr<'_, '_, _, Concentration<P::Quantity>> = k.as_dimension(ratio);
        let clearance = k.parameter(&clearance);
        let product = k.multiply(clearance, concentration);
        let leaving = k.as_dimension(product);
        k.finish(leaving, en.every_mode(), class)
    });
    en.transfer(Transfer::new(&pair, rate));
    Ok(())
}
