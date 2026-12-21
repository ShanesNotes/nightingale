use super::FIXED;
use ng_blood_chemistry::speciate;
use ng_contract::*;

pub(super) fn blood_chemistry(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let declaration = HeldDeclaration::<BloodChemistry>::new(Vec::new(), Vec::new(), FIXED)
        .pool::<CellAnion, CapillaryBed>(Space::Cells)
        .pool::<DietBase, CapillaryBed>(Space::Cells)
        .pool::<Ammonium, Beds<Tubule>>(Space::Cells)
        .pool::<AminoAcids, Beds<Tubule>>(Space::Cells)
        .pool::<DietBase, CapillaryBed>(Space::Interstitium)
        .pool::<FixedAcid, CapillaryBed>(Space::Interstitium);
    let held = body.hold(declaration)?;
    let (mut laws, ports) = body.blood_chemistry(Some(held))?.parts();
    speciate(&mut laws, &ports)?;
    body.add(laws.finish());
    Ok(())
}
