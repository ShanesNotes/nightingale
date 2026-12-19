//! The endocrine system's laws: the secretion of every hormone and its conversions.

use ng_contract::*;

pub fn declare<'b>(
    _laws: &mut FragmentBuilder<'b, Endocrine>,
    _ports: &EndocrinePorts<'b>,
) -> Result<(), AdmissionError> {
    Ok(())
}
