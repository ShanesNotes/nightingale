use ng_contract::*;

const WAVE_NS: u64 = 10_000_000;

fn sinusoids<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    ports: &HepaticPorts<'b>,
) -> Result<(), AdmissionError> {
    let route = ports.sinusoids(laws);
    let pressure = ports.blood_pressure();
    let resistance = laws.edge_parameter::<_, Resistance>(
        ParameterKey::new("hp.sinusoid-resistance"),
        Admissible::positive(),
    );
    let class = RateClass::new(RateBand::Wave, WAVE_NS)?;
    let flow = laws.edge_kernel(|mut k| {
        let (up, down) = (k.upstream(&pressure), k.downstream(&pressure));
        let across = k.subtract(up, down);
        let over = k.edge_parameter(&resistance);
        let quotient = k.divide(across, over);
        let flow = k.as_dimension(quotient);
        k.finish(flow, laws.every_mode(), class)
    });
    laws.transfer_along(&route, flow);
    Ok(())
}

pub fn declare<'b>(
    laws: &mut FragmentBuilder<'b, Hepatic>,
    ports: &HepaticPorts<'b>,
) -> Result<(), AdmissionError> {
    sinusoids(laws, ports)
}
