use super::{FIXED, enclosure_law, hours};
use ng_contract::*;

constant_routes! {Gastrointestinal;
    Feces<Glucose> => "gi.feces-glucose",
    Feces<Triglyceride> => "gi.feces-triglyceride",
    Feces<AminoAcids> => "gi.feces-amino-acids",
    Feces<Calcium> => "gi.feces-calcium",
    Feces<Phosphate> => "gi.feces-phosphate",
    Feces<Magnesium> => "gi.feces-magnesium",
    Feces<Iron> => "gi.feces-iron",
}

/// A first-order stand-in absorption for a species whose own ticket absorbs it, as `DEFERRED_ABSORPTION` names.
fn deferred<'b, Q: Absorbed>(
    laws: &mut FragmentBuilder<'b, Gastrointestinal>,
    ports: &GastrointestinalPorts<'b>,
    pace: &Parameter<'b, Gastrointestinal, Rate<Dimensionless>>,
) -> Result<(), AdmissionError> {
    let route = ports.absorption::<Q>(laws);
    let class = hours()?;
    let from = route.from_amount::<Q>();
    let rate = laws.edge_kernel(|mut k| {
        let (held, none, pace) = (k.at_edge(&from), k.zero(), k.parameter(pace));
        let value = k.relax(held, none, pace);
        k.finish(value, laws.every_mode(), class)
    });
    laws.transfer_along(&route, rate);
    Ok(())
}

pub(super) fn gastrointestinal(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let declaration = HeldDeclaration::<Gastrointestinal>::new(CONSTANT.to_vec(), Vec::new(), FIXED);
    let mut held = body.hold(declaration)?;
    let (laws, ports) = held.stand_ins();
    enclosure_law(laws, ports, ParameterKey::new("gi.abdominal-pressure"))?;
    constants(laws, ports)?;
    let stomach = ports.route::<Water>("gut water")?.route;
    let (mut laws, ports) = body.gastrointestinal(Some(held))?.parts();
    ng_gastrointestinal::declare(&mut laws, &ports, &stomach)?;
    let pace = laws.parameter::<Rate<Dimensionless>>(
        ParameterKey::new("gi.deferred-absorption"),
        Admissible::nonnegative(),
    );
    deferred::<DietBase>(&mut laws, &ports, &pace)?;
    deferred::<Calcium>(&mut laws, &ports, &pace)?;
    deferred::<Phosphate>(&mut laws, &ports, &pace)?;
    deferred::<Magnesium>(&mut laws, &ports, &pace)?;
    deferred::<Iron>(&mut laws, &ports, &pace)?;
    body.add(laws.finish());
    Ok(())
}
