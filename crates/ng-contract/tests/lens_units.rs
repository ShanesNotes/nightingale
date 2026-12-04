use core::num::NonZeroU64;
use ng_contract::*;

fn reading<U: Dimension>(
    laws: &mut FragmentBuilder<'_, Boundary>,
    local: &'static str,
    class: RateClass,
) -> ChannelSpec {
    let slot = laws.algebraic::<U>(local, Admissible::finite());
    let residual = laws.kernel(|mut k| {
        let value = k.algebraic(&slot);
        k.finish(value, laws.every_mode(), class)
    });
    laws.residual(&slot, residual);
    let row = RowKind::Algebraic(
        LawName {
            owner: Boundary::CARD,
            local,
        }
        .into(),
    );
    ChannelSpec::new("synthetic monitor", row)
}

#[deny(unreachable_patterns)]
fn known_symbol(unit: CanonicalUnit) -> Option<&'static str> {
    use CanonicalUnit::*;
    match unit {
        One | MillimetreOfMercury | Millilitre | Kelvin | Metre | MolePerSecond | Mole | PerSecond => {
            Some(unit.symbol())
        }
        _ => None,
    }
}

#[test]
fn channels_of_one_method_take_their_units_from_the_compiled_rows() -> Result<(), AdmissionError> {
    let zero = || Measure::new(0.0);
    let mut anatomy = AnatomyBuilder::new();
    anatomy.site::<TissueSite>("body", Position::new(zero()?, zero()?, zero()?));
    let mut channels = Vec::new();
    let body = assemble(Schema::new(anatomy.finish()?)?, |mut assembly| {
        let (mut laws, _) = assembly.boundary()?.parts();
        let class = RateClass::new(RateBand::Hours, 1)?;
        channels.extend([
            reading::<Dimensionless>(&mut laws, "fraction", class),
            reading::<Pressure>(&mut laws, "pressure", class),
            reading::<Volume>(&mut laws, "volume", class),
            reading::<Temperature>(&mut laws, "temperature", class),
            reading::<Length>(&mut laws, "height", class),
            reading::<Rate<Water>>(&mut laws, "water flow", class),
            reading::<Water>(&mut laws, "water amount", class),
            reading::<Rate<Dimensionless>>(&mut laws, "frequency", class),
            reading::<Rate<Sodium>>(&mut laws, "sodium flow", class),
        ]);
        assembly.add(laws.finish());
        assembly.compile()
    })?;
    let lens = body.lens(channels, NonZeroU64::MIN)?;
    let units: Vec<_> = lens.channels().iter().map(Channel::unit).collect();
    assert_eq!(
        units,
        [
            Some(Measure::<Dimensionless>::UNIT),
            Some(Measure::<Pressure>::UNIT),
            Some(Measure::<Volume>::UNIT),
            Some(Measure::<Temperature>::UNIT),
            Some(Measure::<Length>::UNIT),
            Some(Measure::<Rate<Water>>::UNIT),
            Some(Measure::<Water>::UNIT),
            Some(Measure::<Rate<Dimensionless>>::UNIT),
            None,
        ]
    );
    let symbols: Vec<_> = units
        .into_iter()
        .map(|unit| unit.and_then(known_symbol))
        .collect();
    assert_eq!(
        symbols,
        [
            Some("1"),
            Some("mmHg"),
            Some("mL"),
            Some("K"),
            Some("m"),
            Some("mol/s"),
            Some("mol"),
            Some("1/s"),
            None
        ]
    );
    Ok(())
}
