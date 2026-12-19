use ng_contract::*;

/// The filter's route with what it keeps back, and the flow every filtration law starts from.
struct Filter<'b> {
    filtration: EdgeRoute<'b, Renal, Water, FilterEdge>,
    blood: ReadPort<'b, Renal, PerSite<Blood, Pressure>>,
    coefficient: EdgeParameter<'b, Renal, Conductance<Water>, FilterEdge>,
    slope: Parameter<'b, Renal, Quotient<Pressure, Concentration<Albumin>>>,
}

fn filter<'b>(rn: &mut FragmentBuilder<'b, Renal>, ports: &RenalPorts<'b>) -> Filter<'b> {
    let blood = ports.blood_pressure();

    let filtration = ports.filtration(rn);
    filtration.keeps_back::<Albumin>(rn);
    filtration.keeps_back::<Vasopressin>(rn);
    filtration.keeps_back::<Oxygen>(rn);
    filtration.keeps_back::<CarbonDioxide>(rn);
    filtration.keeps_back::<Glucose>(rn);
    filtration.keeps_back::<Triglyceride>(rn);
    filtration.keeps_back::<FattyAcids>(rn);
    filtration.keeps_back::<Glycerol>(rn);
    filtration.keeps_back::<AminoAcids>(rn);
    filtration.keeps_back::<Lactate>(rn);
    filtration.keeps_back::<Ketones>(rn);
    filtration.keeps_back::<Ammonium>(rn);
    filtration.keeps_back::<Creatinine>(rn);
    filtration.keeps_back::<FixedAcid>(rn);
    filtration.keeps_back::<DietBase>(rn);
    filtration.keeps_back::<Calcium>(rn);
    filtration.keeps_back::<Magnesium>(rn);
    filtration.keeps_back::<Phosphate>(rn);
    filtration.keeps_back::<Hemoglobin>(rn);
    filtration.keeps_back::<Iron>(rn);
    filtration.keeps_back::<Insulin>(rn);
    filtration.keeps_back::<Glucagon>(rn);
    filtration.keeps_back::<Renin>(rn);
    filtration.keeps_back::<AngiotensinII>(rn);
    filtration.keeps_back::<Aldosterone>(rn);
    filtration.keeps_back::<NatriureticPeptide>(rn);
    filtration.keeps_back::<ParathyroidHormone>(rn);
    filtration.keeps_back::<Cortisol>(rn);
    let coefficient = rn.edge_parameter::<FilterEdge, Conductance<Water>>(
        ParameterKey::new("rn.filtration"),
        Admissible::positive(),
    );
    let slope = rn.parameter::<Quotient<Pressure, Concentration<Albumin>>>(
        ParameterKey::new("rn.oncotic-slope"),
        Admissible::positive(),
    );
    Filter {
        filtration,
        blood,
        coefficient,
        slope,
    }
}

impl<'b> Filter<'b> {
    fn flow<'k>(
        &self,
        k: &mut Kernel<'b, 'k, Renal, FilterEdge>,
        lumen: &ReadPort<'b, Renal, PerSite<Urinary, Pressure>>,
    ) -> Expr<'b, 'k, Renal, Rate<Water>> {
        let (inside, outside) = (k.upstream(&self.blood), k.downstream(lumen));
        let head = k.subtract(inside, outside);
        let (albumin, water) = (
            k.at_edge(&self.filtration.from_amount()),
            k.at_edge(&self.filtration.from_amount()),
        );
        let volume = k.volume(water);
        let ratio = k.divide(albumin, volume);
        let concentration = k.as_dimension(ratio);
        let per = k.parameter(&self.slope);
        let product = k.multiply(per, concentration);
        let pull: Expr<'_, '_, _, Pressure> = k.as_dimension(product);
        let net = k.subtract(head, pull);
        let conductance = k.edge_parameter(&self.coefficient);
        k.conductance_flow(conductance, net)
    }
}

pub(crate) fn declare<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    lumen: &ReadPort<'b, Renal, PerSite<Urinary, Pressure>>,
    class: RateClass,
) {
    let filter = filter(rn, ports);
    let gfr = rn.edge_kernel(|mut k| {
        let flow = filter.flow(&mut k, lumen);
        k.finish(flow, rn.every_mode(), class)
    });
    rn.transfer_along(&filter.filtration, gfr);
}

/// The same filtration with its coefficient scaled by the clock, `1 + a_g cos(ω t - φ_g)` (research 14, the row 'The
/// clock's gain on filtration'), written `plain + plain a_c C + plain a_s S`. `C` and `S` are the cosine and sine of
/// the clock's phase, and `a_c = a_g cos(φ_g)` and `a_s = a_g sin(φ_g)` (research 14, 'The clock's cosine'). The clock
/// scales the coefficient and stands for no flow.
pub(crate) fn declare_on_the_clock<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    lumen: &ReadPort<'b, Renal, PerSite<Urinary, Pressure>>,
    class: RateClass,
) {
    let filter = filter(rn, ports);
    let [day_cosine, day_sine] = ["rn.filtration-day-cosine", "rn.filtration-day-sine"]
        .map(|name| rn.parameter::<Dimensionless>(ParameterKey::new(name), Admissible::finite()));
    let gfr = rn.edge_kernel(|mut k| {
        let plain = filter.flow(&mut k, lumen);
        let (cosine, sine) = k.clock();
        let mut flow = plain;
        for (amplitude, by) in [(&day_cosine, cosine), (&day_sine, sine)] {
            let amplitude = k.parameter(amplitude);
            let term = k.scale(plain, amplitude);
            let term = k.scale(term, by);
            flow = k.add(flow, term);
        }
        k.finish(flow, rn.every_mode(), class)
    });
    rn.transfer_along(&filter.filtration, gfr);
}
