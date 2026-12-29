use super::FIXED;
use ng_contract::*;

constant_routes! {Endocrine;
    Secretion<Insulin> => "en.insulin-secretion",
    Clearance<Insulin> => "en.insulin-clearance",
    Secretion<Glucagon> => "en.glucagon-secretion",
    Clearance<Glucagon> => "en.glucagon-clearance",
    Secretion<ParathyroidHormone> => "en.parathyroid-hormone-secretion",
    Clearance<ParathyroidHormone> => "en.parathyroid-hormone-clearance",
    Secretion<Cortisol> => "en.cortisol-secretion",
    Clearance<Cortisol> => "en.cortisol-clearance",
}

pub(in crate::body) fn endocrine<'b>(
    body: &mut Assembly<'b>,
) -> Result<HeldScope<'b, Endocrine>, AdmissionError> {
    let declaration = HeldDeclaration::<Endocrine>::new(CONSTANT.to_vec(), Vec::new(), FIXED)
        .pool::<Insulin, CapillaryBed>(Space::Interstitium)
        .pool::<Glucagon, CapillaryBed>(Space::Interstitium)
        .pool::<ParathyroidHormone, CapillaryBed>(Space::Interstitium)
        .pool::<Cortisol, CapillaryBed>(Space::Interstitium);
    let mut held = body.hold(declaration)?;
    let (laws, ports) = held.stand_ins();
    constants(laws, ports)?;
    Ok(held)
}
