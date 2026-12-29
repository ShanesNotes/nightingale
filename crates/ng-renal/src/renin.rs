use ng_contract::catalog::{Defines, ReninSecretion};
use ng_contract::*;

/// Arrow 98's renin secretion, `R = R0 f_md (1 + S_b E_b1) (1 - S_A E_AT1)` with
/// `f_md = 1 + S_md (logistic((x0 - x) / m) - h)` (research 14, the row 'Renin secretion', whose `h` is 0.5). `x` is the
/// sodium concentration the macula densa sees, `E_b1` is norepinephrine's effect at the junction that supplies the
/// glomerular bed, and `E_AT1` is angiotensin II's effect at that bed. The law reads no pressure (research 14, 'Renin
/// reads no pressure directly'). Each `y (1 + S E)` is written `y + y S E`, so the law holds no number.
pub(crate) fn declare<'b>(
    rn: &mut FragmentBuilder<'b, Renal>,
    ports: &RenalPorts<'b>,
    middle: &Parameter<'b, Renal, Dimensionless>,
    class: RateClass,
) {
    let key = ParameterKey::new;
    let most = rn.parameter::<Rate<Renin>>(key("rn.renin-rate"), Admissible::nonnegative());
    let sympathetic =
        rn.parameter::<Dimensionless>(key("rn.renin-sympathetic-gain"), Admissible::nonnegative());
    let angiotensin =
        rn.parameter::<Dimensionless>(key("rn.renin-angiotensin-gain"), Admissible::unit_interval());
    let (beta, at1) = (
        ports.junction_effect::<Norepinephrine>(),
        ports.effect::<AngiotensinII>(),
    );
    let felt = rn.algebraic::<Rate<Renin>>("renin at the juxtaglomerular cells", Admissible::finite());
    let row = rn.kernel(|mut k| {
        let value = k.algebraic(&felt);
        k.finish(value, rn.every_mode(), class)
    });
    let each = rn.site_kernel::<Beds<Glomerulus>, _, _>(|mut k| {
        let most = k.parameter(&most);
        let (gain, nerve) = (k.parameter(&sympathetic), k.at_junction(&beta));
        let by = k.scale(gain, nerve);
        let term = k.scale(most, by);
        let raised = k.add(most, term);
        let (gain, fed_back) = (k.parameter(&angiotensin), k.at_site_in(&at1));
        let by = k.scale(gain, fed_back);
        let term = k.scale(raised, by);
        let value = k.subtract(raised, term);
        k.finish(value, rn.every_mode(), class)
    });
    rn.only_at(&felt, row, each);

    let (sodium, water) = (ports.lumen::<Sodium>(), ports.lumen::<Water>());
    let reach = rn.parameter::<Dimensionless>(key("rn.renin-macula-gain"), Admissible::nonnegative());
    let [set, width] = ["rn.renin-sodium", "rn.renin-width"]
        .map(|name| rn.parameter::<Concentration<Sodium>>(key(name), Admissible::positive()));
    let line: ReninSecretion<Defines<'_, Renal>> = rn.emit();
    let rate = rn.kernel(|mut k| {
        let amount = k.at_landmark(Landmark::MaculaDensa, &sodium);
        let solvent = k.at_landmark(Landmark::MaculaDensa, &water);
        let volume = k.volume(solvent);
        let ratio = k.divide(amount, volume);
        let seen: Expr<'_, '_, _, Concentration<Sodium>> = k.as_dimension(ratio);
        let center = k.parameter(&set);
        let below = k.subtract(center, seen);
        let spread = k.parameter(&width);
        let ratio = k.divide(below, spread);
        let drive = k.as_dimension(ratio);
        let opened = k.logistic(drive);
        let half = k.parameter(middle);
        let shift = k.subtract(opened, half);
        let gain = k.parameter(&reach);
        let moved = k.scale(gain, shift);
        let felt = k.algebraic(&felt);
        let term = k.scale(felt, moved);
        let rate = k.add(felt, term);
        k.finish(rate, rn.every_mode(), class)
    });
    rn.define(&line.renin_secretion, rate);
}
