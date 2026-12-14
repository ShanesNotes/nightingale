use super::{FIXED, enclosure_law};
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

pub(super) fn gastrointestinal(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let declaration = HeldDeclaration::<Gastrointestinal>::new(CONSTANT.to_vec(), Vec::new(), FIXED);
    let mut held = body.hold(declaration)?;
    let (laws, ports) = held.stand_ins();
    enclosure_law(laws, ports, ParameterKey::new("gi.abdominal-pressure"))?;
    constants(laws, ports)?;
    let (laws, _) = body.gastrointestinal(Some(held))?.parts();
    body.add(laws.finish());
    Ok(())
}
