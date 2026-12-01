use ng_contract::catalog::{CoreTemperature, Defines, Reads, ShiverDrive, SkinThermoreceptor};
use ng_contract::*;

pub(crate) struct Commands<'b> {
    pub(crate) sudomotor: AlgebraicSlot<'b, Nervous, Dimensionless>,
    pub(crate) constrictor: AlgebraicSlot<'b, Nervous, Dimensionless>,
}

struct Sensed<'b> {
    core: CoreTemperature<Reads<'b, Nervous>>,
    skin: SkinThermoreceptor<'b>,
    set_point: StateSlot<'b, Nervous, Reference<Temperature>>,
    reference: Parameter<'b, Nervous, Reference<Temperature>>,
    width: Parameter<'b, Nervous, Dimensionless>,
}

#[derive(Clone, Copy)]
enum Side {
    Warm,
    Cold,
}

#[derive(Clone, Copy)]
struct Command {
    row: &'static str,
    core_width: &'static str,
    skin_width: &'static str,
    threshold: &'static str,
}

const SUDOMOTOR: Command = Command {
    row: "sudomotor command",
    core_width: "ns.sudomotor-core-width",
    skin_width: "ns.sudomotor-skin-width",
    threshold: "ns.sudomotor-threshold",
};
const CONSTRICTOR: Command = Command {
    row: "constrictor command",
    core_width: "ns.constrictor-core-width",
    skin_width: "ns.constrictor-skin-width",
    threshold: "ns.constrictor-threshold",
};
const SHIVER: Command = Command {
    row: "shiver command",
    core_width: "ns.shiver-core-width",
    skin_width: "ns.shiver-skin-width",
    threshold: "ns.shiver-threshold",
};

/// The core's set point `T_set`, memory that moves toward its target, `dT_set/dt = k_set deviation(T_target, T_set)`,
/// with `T_target = M` until the clock and sleep move it, and three commands, each a weighted sum of the core's and the
/// skin thermoreceptor's deviations against a threshold of its own: warm `smooth_max(e_c / D_c + e_s / D_s - theta, 0,
/// w)` and cold `smooth_max(theta - e_c / D_c - e_s / D_s, 0, w)`, `e_c` the core against the set point and `e_s` the
/// skin against the fixed skin reference (research 12, the rows 'The thermostat' and 'The set point'). The shiver
/// command becomes arrow 87's shiver drive (the row 'Shivering').
pub(crate) fn declare<'b>(
    ns: &mut FragmentBuilder<'b, Nervous>,
    reflex: RateClass,
    slow: RateClass,
) -> Commands<'b> {
    let key = ParameterKey::new;
    let sensed = Sensed {
        core: ns.receive(),
        skin: ns.receive(),
        set_point: ns.set_point::<Temperature>("thermostat set point", Admissible::finite()),
        reference: ns.parameter(key("ns.skin-reference"), Admissible::finite()),
        width: ns.parameter(key("ns.command-width"), Admissible::positive()),
    };
    set_point_rate(ns, &sensed.set_point, slow);
    let sudomotor = command(ns, &sensed, (Side::Warm, SUDOMOTOR), reflex);
    let constrictor = command(ns, &sensed, (Side::Cold, CONSTRICTOR), reflex);
    let shiver = command(ns, &sensed, (Side::Cold, SHIVER), reflex);
    shiver_drive(ns, &shiver, reflex);
    Commands {
        sudomotor,
        constrictor,
    }
}

/// The set point follows the set point's target, `dT_set/dt = k_set deviation(T_target, T_set)`, with
/// `T_target = M + a_1 C + b_1 S + a_2 (C C - S S) + b_2 S C + d s`: `C` and `S` the cosine and sine of the clock's
/// phase, so `C C - S S` is the cosine of twice the phase and `S C` half its sine, and `s` the sleep state (research
/// 12, the row 'The set point'). The clock and sleep move the set point's target and nothing else.
pub(crate) fn set_point_rate<'b>(
    ns: &mut FragmentBuilder<'b, Nervous>,
    set_point: &StateSlot<'b, Nervous, Reference<Temperature>>,
    slow: RateClass,
) {
    let key = ParameterKey::new;
    let [mean, a_1, b_1, a_2, b_2, d] = [
        "ns.thermostat-target",
        "ns.target-day-cosine",
        "ns.target-day-sine",
        "ns.target-half-day-cosine",
        "ns.target-half-day-sine",
        "ns.target-sleep-step",
    ]
    .map(|name| ns.parameter::<Temperature>(key(name), Admissible::finite()));
    let speed = ns.parameter::<Rate<Dimensionless>>(key("ns.thermostat-speed"), Admissible::positive());
    let following = ns.kernel(|mut k| {
        let (cosine, sine) = k.clock();
        let (cosine_squared, sine_squared) = (k.scale(cosine, cosine), k.scale(sine, sine));
        let half_day_cosine = k.subtract(cosine_squared, sine_squared);
        let half_day_sine = k.scale(sine, cosine);
        let asleep = k.asleep();
        let mut target = k.parameter(&mean);
        for (amplitude, by) in [
            (&a_1, cosine),
            (&b_1, sine),
            (&a_2, half_day_cosine),
            (&b_2, half_day_sine),
            (&d, asleep),
        ] {
            let amplitude = k.parameter(amplitude);
            let term = k.scale(amplitude, by);
            target = k.add(target, term);
        }
        let current = k.state(set_point);
        let off = k.deviation(target, current);
        let speed = k.parameter(&speed);
        let product = k.multiply(off, speed);
        let rate = k.as_dimension(product);
        k.finish(rate, ns.every_mode(), slow)
    });
    ns.memory_rate(set_point, following);
}

fn command<'b>(
    ns: &mut FragmentBuilder<'b, Nervous>,
    sensed: &Sensed<'b>,
    (side, keys): (Side, Command),
    class: RateClass,
) -> AlgebraicSlot<'b, Nervous, Dimensionless> {
    let key = ParameterKey::new;
    let row = ns.algebraic::<Dimensionless>(keys.row, Admissible::nonnegative());
    let core_width = ns.parameter::<Deviation<Temperature>>(key(keys.core_width), Admissible::positive());
    let skin_width = ns.parameter::<Deviation<Temperature>>(key(keys.skin_width), Admissible::positive());
    let threshold = ns.parameter::<Dimensionless>(key(keys.threshold), Admissible::finite());
    let residual = ns.kernel(|mut k| {
        let (core, set_point) = (k.read(&sensed.core.core_temperature), k.state(&sensed.set_point));
        let core_off = k.deviation(core, set_point);
        let (skin, reference) = (sensed.skin.temperature(&mut k), k.parameter(&sensed.reference));
        let skin_off = k.deviation(skin, reference);
        let (core_width, skin_width) = (k.parameter(&core_width), k.parameter(&skin_width));
        let ratio = k.divide(core_off, core_width);
        let from_core: Expr<'_, '_, Nervous, Dimensionless> = k.as_dimension(ratio);
        let ratio = k.divide(skin_off, skin_width);
        let from_skin = k.as_dimension(ratio);
        let load = k.add(from_core, from_skin);
        let threshold = k.parameter(&threshold);
        let past = match side {
            Side::Warm => k.subtract(load, threshold),
            Side::Cold => k.subtract(threshold, load),
        };
        let (zero, width) = (k.zero(), k.parameter(&sensed.width));
        let value = k.smooth_max(past, zero, width);
        let held = k.algebraic(&row);
        let residual = k.subtract(held, value);
        k.finish(residual, ns.every_mode(), class)
    });
    ns.residual(&row, residual);
    row
}

/// Arrow 87's shiver drive from the shiver command `u`, `(m(u) - m(0)) / (c - m(0))` with the cap `c` written as the
/// cap less a smooth maximum, `m(u) = c - smooth_max(c - u, 0, w)`. That is research 12's `smooth_min(u, c, w)`, but in
/// binary64 the smooth maximum's root, `sqrt((c - u)^2 + w^2)`, rounds to no less than the magnitude of `c - u` while
/// the squares neither overflow nor underflow, so the smooth maximum never rounds below zero. At the packet's cap of one
/// and width of 0.1 the drive is zero at a zero command, from zero to at most one for every nonnegative command whose
/// square is finite, to about 1.34e154, and between the shiver fixture's listed commands it rises under one to a
/// command of 1e6. The bound does not hold for every positive cap and width the law accepts: where their squares
/// underflow the form's arithmetic gives drives of 12 and -3 (cap and width 2^-541, commands of 12 and 13 caps,
/// recomputed, not a run), and the shiver fixture's admission refuses that cap and width with
/// `InitializationFailure::NoRank` at the drive's row. Past the square's limit the form is not finite, and the shiver
/// fixture's admission at a command of 1.4e154 fails with `InitializationFailure::Inconsistent` at its shiver command's
/// row. Between neighbouring commands the drive can fall by the root's cancellation, by up to about 6e-11 below 1e6 and
/// 9e-10 from 1e6 to 1e8 (recomputed, not an engine run). Model default: research 12's `smooth_min(u, 1, w)` alone dips
/// below zero for a small command, and in binary64 the offset alone gives one at `u = 2`, no more than one to about
/// 2 + 8e-14, and passes one only past that (recomputed, not a run).
pub(crate) fn shiver_drive<'b>(
    ns: &mut FragmentBuilder<'b, Nervous>,
    command: &AlgebraicSlot<'b, Nervous, Dimensionless>,
    class: RateClass,
) {
    let key = ParameterKey::new;
    let line: ShiverDrive<Defines<'b, Nervous>> = ns.emit();
    let cap = ns.parameter::<Dimensionless>(key("ns.shiver-cap"), Admissible::positive());
    let width = ns.parameter::<Dimensionless>(key("ns.shiver-cap-width"), Admissible::positive());
    let drive = ns.kernel(|mut k| {
        let (command, cap, width) = (k.algebraic(command), k.parameter(&cap), k.parameter(&width));
        let zero = k.zero();
        let gap = k.subtract(cap, command);
        let over = k.smooth_max(gap, zero, width);
        let capped = k.subtract(cap, over);
        let over_at_zero = k.smooth_max(cap, zero, width);
        let at_zero = k.subtract(cap, over_at_zero);
        let raised = k.subtract(capped, at_zero);
        let span = k.subtract(cap, at_zero);
        let share = k.divide(raised, span);
        let value = k.as_dimension(share);
        k.finish(value, ns.every_mode(), class)
    });
    ns.define(&line.shiver_drive, drive);
}
