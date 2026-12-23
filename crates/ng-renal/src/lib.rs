//! The kidney as segments of the urinary network: filtration out of a bed, flow down the tract, each species reclaimed
//! by its own law, and tubuloglomerular feedback. The map says which segment does what.

use ng_contract::*;

mod feedback;
mod filtration;
mod lumen_pressure;
mod reclaim_chloride;
mod reclaim_potassium;
mod reclaim_sodium;
mod reclaim_urea;
mod reclaim_water;
mod renin;
mod shared;
mod tubular_flow;
mod volume_answer;

use feedback::feedback;
use lumen_pressure::lumen_pressure;
use shared::Saturable;

const TUBULE_NS: u64 = 1_000_000_000;

pub fn declare<'b>(scope: RenalScope<'b>) -> Result<Fragment<'b, Renal>, AdmissionError> {
    declare_with(scope, false)
}

/// The same laws, and the reclaim of urea, which the whole body's tract holds and the slice's does not.
pub fn declare_in_the_whole_body<'b>(scope: RenalScope<'b>) -> Result<Fragment<'b, Renal>, AdmissionError> {
    declare_with(scope, true)
}

/// The slice's laws together with urea reclaim, for fixtures that test urea handling without the volume hormones.
pub fn declare_with_urea<'b>(scope: RenalScope<'b>) -> Result<Fragment<'b, Renal>, AdmissionError> {
    let (mut rn, ports) = scope.parts();
    let class = RateClass::new(RateBand::Reflex, TUBULE_NS)?;
    let lumen = lumen_pressure(&mut rn, &ports, class);
    filtration::declare(&mut rn, &ports, &lumen, class);
    tubular_flow::declare(&mut rn, &ports, &lumen, class);
    let water_share = reclaim_water::declare(&mut rn, &ports, class);
    reclaim_urea::declare(&mut rn, &ports, &water_share, class);
    let sodium = ports.reclaim::<Sodium>(&mut rn);
    let potassium = ports.reclaim::<Potassium>(&mut rn);
    let transport = Saturable::declare(&mut rn);
    reclaim_sodium::declare(&mut rn, &sodium, &transport, class);
    reclaim_potassium::declare(&mut rn, &sodium, &potassium, &transport, class);
    reclaim_chloride::declare(&mut rn, &ports, &sodium, &potassium, &transport, class);
    feedback(&mut rn, &ports, class)?;
    Ok(rn.finish())
}

fn declare_with<'b>(scope: RenalScope<'b>, whole_body: bool) -> Result<Fragment<'b, Renal>, AdmissionError> {
    let (mut rn, ports) = scope.parts();
    let class = RateClass::new(RateBand::Reflex, TUBULE_NS)?;
    let lumen = lumen_pressure(&mut rn, &ports, class);
    if !whole_body {
        filtration::declare(&mut rn, &ports, &lumen, class);
    }
    tubular_flow::declare(&mut rn, &ports, &lumen, class);
    let water_share = reclaim_water::declare(&mut rn, &ports, class);
    if whole_body {
        reclaim_urea::declare(&mut rn, &ports, &water_share, class);
    }

    if whole_body {
        volume_answer::declare(&mut rn, &ports, &lumen, class);
    } else {
        let sodium = ports.reclaim::<Sodium>(&mut rn);
        let potassium = ports.reclaim::<Potassium>(&mut rn);
        let transport = Saturable::declare(&mut rn);
        reclaim_sodium::declare(&mut rn, &sodium, &transport, class);
        reclaim_potassium::declare(&mut rn, &sodium, &potassium, &transport, class);
        reclaim_chloride::declare(&mut rn, &ports, &sodium, &potassium, &transport, class);
    }

    feedback(&mut rn, &ports, class)?;
    Ok(rn.finish())
}

/// The kidney's answer to pressure, the volume hormones and the clock alone: filtration on the clock, arrow 98's renin
/// secretion, and the reclaim of sodium, potassium and chloride with potassium's secretion. For a body whose blood
/// holds the hormones, from the read of each lumen's pressure.
pub fn volume_answer<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    lumen: &ReadPort<'b, Renal, PerSite<Urinary, Pressure>>,
) -> Result<(), AdmissionError> {
    let class = RateClass::new(RateBand::Reflex, TUBULE_NS)?;
    volume_answer::declare(rn, ports, lumen, class);
    Ok(())
}
