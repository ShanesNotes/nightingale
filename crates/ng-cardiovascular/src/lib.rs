//! The heart and vessels: one pressure law at every blood site, one flow law on every plain edge, one inertial law on
//! every valve, the rhythm, and the heart's work into the elastic store.
//!
//! # Type rules
//!
//! A neighbouring system reads what a port grants, never this crate's own forms.
//! ```compile_fail,E0603
//! use ng_cardiovascular::walls::elastance;
//! ```
//! ```
//! use ng_cardiovascular::declare;
//! ```

use ng_contract::*;

mod afferents;
mod blood_pressure;
mod capillary_fields;
mod carriage;
mod circulation;
mod rhythm;
mod shared;
mod valves;
mod wall_stress;
mod walls;

use afferents::afferents;
use capillary_fields::capillary_fields;
use circulation::plain_edges;
pub use circulation::resistance_share_at_debt;
use valves::valves;

const WAVE_NS: u64 = 10_000_000;

/// Emits baroreceptor afferents (line 77) and capillary and venous pressure (line 80). Reads tubuloglomerular feedback
/// (line 97) and the effect of each transmitter at its junction. Each law is declared once, and the map says where.
pub fn declare<'b>(scope: CardiovascularScope<'b>) -> Result<Fragment<'b, Cardiovascular>, AdmissionError> {
    declare_with(scope, false)
}

/// As `declare`, and each plain edge's resistance also scales by viscosity (line 114) over a reference and by the oxygen
/// debt of the bed it feeds (line 90), and the heart's work goes to metabolism (line 78). The skin arteriole's
/// resistance also scales by the dilator and the skin's warmth, and blood carries heat from the core store into the
/// skin store at the skin bed's inflow. Only the whole body's root calls it, so the slice keeps its model.
pub fn declare_in_the_whole_body<'b>(
    scope: CardiovascularScope<'b>,
) -> Result<Fragment<'b, Cardiovascular>, AdmissionError> {
    declare_with(scope, true)
}

fn declare_with<'b>(
    scope: CardiovascularScope<'b>,
    whole_body: bool,
) -> Result<Fragment<'b, Cardiovascular>, AdmissionError> {
    let (mut cv, ports) = scope.parts();
    let wave = RateClass::new(RateBand::Wave, WAVE_NS)?;
    let heart = rhythm::declare(&mut cv, &ports, wave)?;
    let (pressure_row, pressure) = ports.blood_pressure(&mut cv);
    let walls = walls::Walls::declare(&mut cv, &ports, &heart);
    let head = cv.parameter::<Quotient<Pressure, Length>>(
        ParameterKey::new("cv.head-per-length"),
        Admissible::positive(),
    );
    blood_pressure::declare(&mut cv, pressure_row, &walls, wave);

    let circulation = ports.circulation(&mut cv);
    plain_edges(&mut cv, &ports, &circulation, &pressure, &head, wave, whole_body)?;
    valves(&mut cv, &ports, &pressure, &head, wave)?;
    afferents(&mut cv, &pressure, &head, wave)?;
    capillary_fields(&mut cv, &pressure, wave);
    walls.energy(&mut cv, &ports, &heart, &head, wave, whole_body)?;
    if whole_body {
        let carried = ports.heat_carried(&mut cv);
        carriage::carriage(&mut cv, carried, wave);
        wall_stress::atrial_wall_stress(&mut cv, &ports, &pressure, wave);
    }
    Ok(cv.finish())
}

/// Arrow 79's atrial wall stress alone, from the read of the blood's pressure, for a body whose endocrine card reads
/// it.
pub fn atrial_wall_stress<'b>(
    cv: &mut FragmentBuilder<'b, Cardiovascular>,
    ports: &CardiovascularPorts<'b>,
    pressure: &ReadPort<'b, Cardiovascular, PerSite<Blood, Pressure>>,
) -> Result<(), AdmissionError> {
    let wave = RateClass::new(RateBand::Wave, WAVE_NS)?;
    wall_stress::atrial_wall_stress(cv, ports, pressure, wave);
    Ok(())
}
