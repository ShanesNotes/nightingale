use crate::reclaim_water::Fraction;
use ng_contract::*;

/// Urea back from each segment's lumen at a clearance on the lumen's own urea: `J = K c_lumen`, with
/// `K = (V_a / phi_m) smooth_max(r / r^p, r, w) - V_a r`, `r = smooth_max(V / V_a, 0, w)` and `V` the water the segment
/// passes on. Research 13 (row "The kidney's urea reclaim") passes `phi(V) = phi_m smooth_min((V / V_a)^0.5, 1, w)` of
/// the filtered urea. A reclaim kernel reads its water inflow and not the urea filtered, so the law is the clearance
/// under which a steady lumen passes that share, `V / (V + K)`, and the contract takes no literal, so the exponent is
/// the parameter `p`. The smooth maximum is above `r`, so `K` stays above zero while `phi_m` is at most one, and a
/// lumen that holds no urea gives up none.
pub(crate) fn declare<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    water_share: &Fraction<'b>,
    class: RateClass,
) {
    let v2 = ports.effect::<Vasopressin>();
    let urea = ports.reclaim::<Urea>(rn);
    let key = ParameterKey::new;
    let most = rn.edge_parameter::<ReclaimEdge, Dimensionless>(
        key("rn.urea-passed-most"),
        Admissible::unit_interval(),
    );
    let limit =
        rn.edge_parameter::<ReclaimEdge, Rate<Water>>(key("rn.urea-flow-limit"), Admissible::positive());
    let power =
        rn.edge_parameter::<ReclaimEdge, Dimensionless>(key("rn.urea-flow-power"), Admissible::positive());
    let width = rn.edge_parameter::<ReclaimEdge, Dimensionless>(key("rn.urea-width"), Admissible::positive());
    let back = rn.edge_kernel(|mut k| {
        let share = water_share.read(&mut k, &v2);
        let inflow = k.inflow();
        let kept = k.scale(inflow, share);
        let passed = k.subtract(inflow, kept);
        let limit = k.edge_parameter(&limit);
        let ratio = k.divide(passed, limit);
        let ratio = k.as_dimension::<_, Dimensionless>(ratio);
        let (none, width) = (k.zero(), k.edge_parameter(&width));
        let ratio = k.smooth_max(ratio, none, width);
        let log = k.ln(ratio);
        let power = k.edge_parameter(&power);
        let log = k.scale(log, power);
        let root = k.exp(log);
        let below = k.divide(ratio, root);
        let below = k.as_dimension::<_, Dimensionless>(below);
        let reached = k.smooth_max(below, ratio, width);
        let most = k.edge_parameter(&most);
        let scale = k.divide(limit, most);
        let scale = k.as_dimension::<_, Rate<Water>>(scale);
        let arriving = k.scale(scale, reached);
        let through = k.scale(limit, ratio);
        let clearance = k.subtract(arriving, through);
        let (held, water) = (
            k.at_edge(&urea.from_amount::<Urea>()),
            k.at_edge(&urea.from_amount::<Water>()),
        );
        let strength = k.divide(held, water);
        let product = k.multiply(clearance, strength);
        let rate = k.as_dimension::<_, Rate<Urea>>(product);
        k.finish(rate, rn.every_mode(), class)
    });
    rn.transfer_along(&urea, back);
}
