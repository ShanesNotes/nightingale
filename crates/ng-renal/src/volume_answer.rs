use crate::shared::Saturable;
use crate::{filtration, renin};
use ng_contract::*;

type Effect<'b> = ReadPort<'b, Renal, PerSite<Blood, Dimensionless>>;
type Gain<'b> = Parameter<'b, Renal, Dimensionless>;
type Reclaim<'b, Q> = EdgeRoute<'b, Renal, Q, ReclaimEdge>;

/// What the kidney of a body with the volume hormones does where the slice's kidney does not: filtration follows the
/// clock, renin answers the macula densa, the nerve and angiotensin II, sodium's reclaim answers pressure and the
/// hormones, and potassium is secreted against it. They take the place of the slice's filtration and of its reclaim
/// of sodium, potassium and chloride, on the same transporter.
pub(crate) fn declare<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    lumen: &ReadPort<'b, Renal, PerSite<Urinary, Pressure>>,
    class: RateClass,
) {
    filtration::declare_on_the_clock(rn, ports, lumen, class);
    // Research 14 centers each logistic on its value at zero, one half. A kernel holds no number, so the packet does.
    let middle = rn.parameter::<Dimensionless>(
        ParameterKey::new("rn.feedback-middle"),
        Admissible::unit_interval(),
    );
    renin::declare(rn, ports, &middle, class);

    let transport = Saturable::declare(rn);
    let sodium = ports.reclaim::<Sodium>(rn);
    let potassium = ports.reclaim::<Potassium>(rn);
    let chloride = ports.reclaim::<Chloride>(rn);
    let answer = SodiumAnswer::declare(rn, ports, middle, class);
    let secretion = PotassiumSecretion::declare(rn, ports);

    let back = rn.edge_kernel(|mut k| {
        let rate = answer.rate(&mut k, &transport, &sodium);
        k.finish(rate, rn.every_mode(), class)
    });
    rn.transfer_along(&sodium, back);
    let back = rn.edge_kernel(|mut k| {
        let rate = secretion.net(&mut k, &transport, &sodium, &potassium);
        k.finish(rate, rn.every_mode(), class)
    });
    rn.transfer_along(&potassium, back);
    // Chloride follows sodium's rate and potassium's net rate one for one, so the edge moves no charge whichever way
    // potassium runs.
    let back = rn.edge_kernel(|mut k| {
        let na = answer.rate(&mut k, &transport, &sodium);
        let beside = secretion.net(&mut k, &transport, &sodium, &potassium);
        let (na, beside): (Expr<'_, '_, _, Rate<Chloride>>, Expr<'_, '_, _, Rate<Chloride>>) =
            (k.as_dimension(na), k.as_dimension(beside));
        let rate = k.add(na, beside);
        k.finish(rate, rn.every_mode(), class)
    });
    rn.transfer_along(&chloride, back);
}

/// Sodium's reclaim, the slice's saturable crossing with its capacity scaled:
/// `J = J0 f_P (1 + S_II E_AT1) (1 + S_al E_MR) (1 - S_np E_NP)`, with `f_P = 1 + S_P (logistic((P0 - P) / m) - h)`
/// (research 14, the row 'Sodium reclaim against pressure and the hormones', whose `h` is 0.5). Each effect is read at
/// the bed the edge runs into. `P` is this card's memory of the blood's pressure at the tubule's bed, which follows
/// it at `dP/dt = k_P deviation(P_pt, P)`: the form's source has no beat and its pressures are means, so the law
/// reads a mean of the pulse and never one instant of it. Each `y (1 + S E)` is written `y + y S E`.
struct SodiumAnswer<'b> {
    memory: StateSlot<'b, Renal, Reference<Pressure>>,
    middle: Gain<'b>,
    center: Parameter<'b, Renal, Pressure>,
    width: Parameter<'b, Renal, Deviation<Pressure>>,
    pressure: Gain<'b>,
    angiotensin: (Gain<'b>, Effect<'b>),
    aldosterone: (Gain<'b>, Effect<'b>),
    peptide: (Gain<'b>, Effect<'b>),
}
impl<'b> SodiumAnswer<'b> {
    fn declare(
        rn: &mut FragmentBuilder<'b, Renal>,
        ports: &RenalPorts<'b>,
        middle: Gain<'b>,
        class: RateClass,
    ) -> Self {
        let key = ParameterKey::new;
        let blood = ports.blood_pressure();
        let seen = rn.algebraic::<Pressure>("peritubular pressure", Admissible::finite());
        let row = rn.kernel(|mut k| {
            let value = k.algebraic(&seen);
            k.finish(value, rn.every_mode(), class)
        });
        let each = rn.site_kernel::<Beds<Tubule>, _, _>(|mut k| {
            let value = k.at_site_in(&blood);
            k.finish(value, rn.every_mode(), class)
        });
        rn.only_at(&seen, row, each);
        let memory = rn.set_point::<Pressure>("peritubular pressure memory", Admissible::finite());
        let speed =
            rn.parameter::<Rate<Dimensionless>>(key("rn.peritubular-pressure-speed"), Admissible::positive());
        let following = rn.kernel(|mut k| {
            let (seen, held) = (k.algebraic(&seen), k.state(&memory));
            let off = k.deviation(seen, held);
            let speed = k.parameter(&speed);
            let product = k.multiply(off, speed);
            let rate = k.as_dimension(product);
            k.finish(rate, rn.every_mode(), class)
        });
        rn.memory_rate(&memory, following);

        let center = rn.parameter(key("rn.reclaim-pressure"), Admissible::finite());
        let width = rn.parameter(key("rn.reclaim-pressure-width"), Admissible::positive());
        let mut gain = |name, set| rn.parameter::<Dimensionless>(key(name), set);
        Self {
            memory,
            middle,
            center,
            width,
            pressure: gain("rn.reclaim-pressure-gain", Admissible::nonnegative()),
            angiotensin: (
                gain("rn.reclaim-angiotensin-gain", Admissible::nonnegative()),
                ports.effect::<AngiotensinII>(),
            ),
            aldosterone: (
                gain("rn.reclaim-aldosterone-gain", Admissible::nonnegative()),
                ports.effect::<Aldosterone>(),
            ),
            peptide: (
                gain("rn.reclaim-natriuretic-peptide-gain", Admissible::unit_interval()),
                ports.effect::<NatriureticPeptide>(),
            ),
        }
    }
    fn rate<'k>(
        &self,
        k: &mut Kernel<'b, 'k, Renal, ReclaimEdge>,
        transport: &Saturable<'b>,
        sodium: &Reclaim<'b, Sodium>,
    ) -> Expr<'b, 'k, Renal, Rate<Sodium>> {
        let plain = transport.crossing(k, sodium, sodium);
        let (center, held) = (k.parameter(&self.center), k.state(&self.memory));
        let below = k.deviation(center, held);
        let width = k.parameter(&self.width);
        let ratio = k.divide(below, width);
        let drive = k.as_dimension(ratio);
        let opened = k.logistic(drive);
        let half = k.parameter(&self.middle);
        let shift = k.subtract(opened, half);
        let gain = k.parameter(&self.pressure);
        let moved = k.scale(gain, shift);
        let term = k.scale(plain, moved);
        let by_pressure = k.add(plain, term);
        let (gain, at1) = (
            k.parameter(&self.angiotensin.0),
            k.downstream(&self.angiotensin.1),
        );
        let by = k.scale(gain, at1);
        let term = k.scale(by_pressure, by);
        let by_angiotensin = k.add(by_pressure, term);
        let (gain, mr) = (
            k.parameter(&self.aldosterone.0),
            k.downstream(&self.aldosterone.1),
        );
        let by = k.scale(gain, mr);
        let term = k.scale(by_angiotensin, by);
        let by_aldosterone = k.add(by_angiotensin, term);
        let (gain, npr) = (k.parameter(&self.peptide.0), k.downstream(&self.peptide.1));
        let by = k.scale(gain, npr);
        let term = k.scale(by_aldosterone, by);
        k.subtract(by_aldosterone, term)
    }
}

/// Potassium's secretion, `J_K = J1 exp(n ln(c_K / c_ref)) (1 + S_al E_MR) f_q` with
/// `f_q = smooth_max(1 + S_q (q / q_ref - 1), f_min, w)` (research 14, the row 'Potassium secretion' and 'Delivery
/// enters potassium secretion'). `c_K` is the potassium concentration of the plasma the edge runs into. `q` is the
/// flow into the edge's lumen, which is the flow past the macula densa only on the edge after it, so `J1` is each
/// edge's own. The flow factor is written `(q_ref + S_q (q - q_ref)) / q_ref`. As a model safeguard reusing
/// `rn.chloride-half`, `J_K` is also multiplied by `A_Cl / (K_Cl + A_Cl)` on the receiving bed's plasma chloride so
/// secretion stops when donor plasma chloride is empty. The secreted potassium leaves the plasma for the lumen on
/// potassium's reclaim edge, as that reclaim less `J_K`: the contract's secretion passage draws on the bed's cells,
/// which hold no chloride to pair with it.
struct PotassiumSecretion<'b> {
    most: EdgeParameter<'b, Renal, Rate<Potassium>, ReclaimEdge>,
    power: Gain<'b>,
    reference: Parameter<'b, Renal, Concentration<Potassium>>,
    aldosterone: (Gain<'b>, Effect<'b>),
    flow_gain: Gain<'b>,
    flow: Parameter<'b, Renal, Rate<Water>>,
    least: Gain<'b>,
    width: Gain<'b>,
}
impl<'b> PotassiumSecretion<'b> {
    fn declare(rn: &mut FragmentBuilder<'b, Renal>, ports: &RenalPorts<'b>) -> Self {
        let key = ParameterKey::new;
        let most = rn.edge_parameter(key("rn.potassium-secretion"), Admissible::nonnegative());
        let reference = rn.parameter(key("rn.potassium-secretion-reference"), Admissible::positive());
        let flow = rn.parameter(key("rn.potassium-secretion-flow"), Admissible::positive());
        let mut gain = |name, set| rn.parameter::<Dimensionless>(key(name), set);
        Self {
            most,
            power: gain("rn.potassium-secretion-power", Admissible::positive()),
            reference,
            aldosterone: (
                gain(
                    "rn.potassium-secretion-aldosterone-gain",
                    Admissible::nonnegative(),
                ),
                ports.effect::<Aldosterone>(),
            ),
            flow_gain: gain("rn.potassium-secretion-flow-gain", Admissible::nonnegative()),
            flow,
            least: gain("rn.potassium-secretion-flow-least", Admissible::nonnegative()),
            width: gain("rn.potassium-secretion-flow-width", Admissible::positive()),
        }
    }
    fn net<'k>(
        &self,
        k: &mut Kernel<'b, 'k, Renal, ReclaimEdge>,
        transport: &Saturable<'b>,
        sodium: &Reclaim<'b, Sodium>,
        potassium: &Reclaim<'b, Potassium>,
    ) -> Expr<'b, 'k, Renal, Rate<Potassium>> {
        let back = transport.crossing(k, sodium, potassium);
        let (held, water) = (
            k.at_edge(&potassium.to_amount::<Potassium>()),
            k.at_edge(&potassium.to_amount::<Water>()),
        );
        let volume = k.volume(water);
        let ratio = k.divide(held, volume);
        let seen: Expr<'_, '_, _, Concentration<Potassium>> = k.as_dimension(ratio);
        let reference = k.parameter(&self.reference);
        let ratio = k.divide(seen, reference);
        let over = k.as_dimension(ratio);
        let log = k.ln(over);
        let power = k.parameter(&self.power);
        let raised = k.scale(log, power);
        let by_potassium = k.exp(raised);
        let most = k.edge_parameter(&self.most);
        let plain = k.scale(most, by_potassium);
        let (gain, mr) = (
            k.parameter(&self.aldosterone.0),
            k.downstream(&self.aldosterone.1),
        );
        let by = k.scale(gain, mr);
        let term = k.scale(plain, by);
        let by_aldosterone = k.add(plain, term);
        let (delivered, usual) = (k.inflow(), k.parameter(&self.flow));
        let off = k.subtract(delivered, usual);
        let gain = k.parameter(&self.flow_gain);
        let moved = k.scale(off, gain);
        let sum = k.add(usual, moved);
        let ratio = k.divide(sum, usual);
        let by_flow = k.as_dimension(ratio);
        let (least, width) = (k.parameter(&self.least), k.parameter(&self.width));
        let by_flow = k.smooth_max(by_flow, least, width);
        let secreted = k.scale(by_aldosterone, by_flow);
        let gate = transport.plasma_chloride_gate(k, sodium);
        let secreted = k.scale(secreted, gate);
        k.subtract(back, secreted)
    }
}
