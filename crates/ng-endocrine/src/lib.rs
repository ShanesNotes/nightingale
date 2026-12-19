//! The endocrine system's laws: the secretion of every hormone and its conversions.

use ng_contract::*;

mod aldosterone;
mod clearance;
mod natriuretic_peptide;
mod renin;
mod vasopressin;

const MINUTES_NS: u64 = 60_000_000_000;
const FILTER_NS: u64 = 1_000_000_000;

/// The volume hormones' ten boundary laws: renin's secretion and clearance, angiotensin II made from renin and
/// cleared, and the secretion and clearance of aldosterone, the natriuretic peptide and vasopressin. Reads renin's
/// rate (arrow 98), atrial wall stress (arrow 79) and the vasopressin drive (arrow 89).
pub fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Endocrine>,
    ports: &EndocrinePorts<'b>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Minutes, MINUTES_NS)?;
    let filter = RateClass::new(RateBand::Reflex, FILTER_NS)?;
    renin::secretion(laws, ports, class)?;
    clearance::by_volume::<Clearance<Renin>>(laws, ports, "en.renin-clearance", class)?;
    renin::angiotensin_ii_made(laws, ports, class)?;
    clearance::by_volume::<Clearance<AngiotensinII>>(laws, ports, "en.angiotensin-ii-clearance", class)?;
    aldosterone::secretion(laws, ports, class)?;
    clearance::first_order::<Clearance<Aldosterone>>(laws, ports, "en.aldosterone-clearance", class)?;
    natriuretic_peptide::secretion(laws, ports, (filter, class))?;
    clearance::first_order::<Clearance<NatriureticPeptide>>(
        laws,
        ports,
        "en.natriuretic-peptide-clearance",
        class,
    )?;
    vasopressin::secretion(laws, ports, class)?;
    clearance::first_order::<Clearance<Vasopressin>>(laws, ports, "en.avp-clearance", class)?;
    Ok(())
}
