use super::FIXED;
use ng_contract::*;

constant_routes! {Hepatic;
    InsulinFirstPass => "hp.insulin-first-pass",
    AlbuminSynthesis => "hp.albumin-synthesis",
    AlbuminLoss => "hp.albumin-loss",
    FixedAcidMade => "hp.fixed-acid-made",
}

pub(super) fn hepatic(body: &mut Assembly<'_>) -> Result<(), AdmissionError> {
    let declaration = HeldDeclaration::<Hepatic>::new(CONSTANT.to_vec(), Vec::new(), FIXED)
        .pool::<Ketones, Beds<Liver>>(Space::Cells)
        .pool::<Ketones, Besides<Liver>>(Space::Cells)
        .pool::<Ketones, CapillaryBed>(Space::Interstitium);
    let mut held = body.hold(declaration)?;
    let (laws, ports) = held.stand_ins();
    constants(laws, ports)?;
    let (mut laws, ports) = body.hepatic(Some(held))?.parts();
    ng_hepatic::declare(&mut laws, &ports)?;
    body.add(laws.finish());
    Ok(())
}
